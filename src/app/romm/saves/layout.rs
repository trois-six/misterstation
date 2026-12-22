//! Where the save and the save states of a game are on a Batocera
//! installation, their hashes as RomM computes them, and how they are
//! packed, placed and backed up.
//!
//! The save follows a table by emulator (RetroArch's `saves/<system>`,
//! MAME's NVRAM folder...), the states follow `es_savestates.cfg`
//! (`app::save_states`). The memory cards and save folders shared between
//! the games of a standalone emulator (Batocera reads them through its
//! `sigil` library) are not handled: such a game syncs its states only.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};

use crate::app::file_data::FileDataRef;
use crate::app::save_states;
use crate::app::save_states::config::SaveStateConfig;
use crate::app::save_states::state::expand_slot;
use crate::core::paths;
use crate::core::utils::zip::{Archive, Options, sanitize_member_path};

/// The most a save or a state may weigh once unpacked: RomM's own limit.
pub const MAX_SIZE: u64 = 512 * 1024 * 1024;
/// The slot of the automatic state.
pub const AUTO: &str = "auto";

/// A row of the table.
struct Rule {
    emulator: &'static str,
    /// Empty: any.
    core: &'static str,
    /// Under `saves`; `{}` is the system.
    folder: &'static str,
    /// Of the files named after the game; none: a folder named after it.
    extensions: &'static [&'static str],
    /// MAME's high scores (`<folder>/<game>.hi`), sent with the save.
    scores: &'static str,
}

const SCORES: &str = "mame/plugins/hiscore";
const RULES: [Rule; 4] = [
    Rule {
        emulator: "libretro",
        core: "mame",
        folder: "{}/mame/nvram",
        extensions: &[],
        scores: SCORES,
    },
    Rule {
        emulator: "libretro",
        core: "",
        folder: "{}",
        extensions: &[
            ".srm", ".sav", ".rtc", ".dsv", ".eep", ".sra", ".fla", ".mpk", ".mcr", ".brm", ".bkr",
            ".bcr", ".flash",
        ],
        scores: "",
    },
    Rule {
        emulator: "melonds",
        core: "",
        folder: "nds",
        extensions: &[".sav"],
        scores: "",
    },
    Rule {
        emulator: "mame",
        core: "",
        folder: "mame/nvram",
        extensions: &[],
        scores: SCORES,
    },
];

/// The cores Batocera names differently from RetroArch, whose names RomM
/// files the states under.
const CORES: [(&str, &str); 14] = [
    ("genesisplusgx", "genesis_plus_gx"),
    ("mupen64plus-next", "mupen64plus_next"),
    ("pce", "mednafen_pce"),
    ("pce_fast", "mednafen_pce_fast"),
    ("pcfx", "mednafen_pcfx"),
    ("vb", "mednafen_vb"),
    ("beetle-saturn", "mednafen_saturn_hw"),
    ("mame078plus", "mame2003_plus"),
    ("imame4all", "mame2000"),
    ("fbalpha", "fbalpha2012"),
    ("pocketsnes", "snes9x2002"),
    ("snes9x_next", "snes9x2010"),
    ("vba-m", "vbam"),
    ("bsnes_hd", "bsnes_hd_beta"),
];

/// Where the save is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavePlace {
    dir: PathBuf,
    /// The name of the game without its extension.
    stem: String,
    extensions: &'static [&'static str],
    /// The high scores: their name in the archive, their file.
    scores: Option<(String, PathBuf)>,
}

impl SavePlace {
    /// A folder named after the game, instead of files.
    fn is_folder(&self) -> bool {
        self.extensions.is_empty()
    }

    fn root(&self) -> PathBuf {
        if self.is_folder() {
            self.dir.join(&self.stem)
        } else {
            self.dir.clone()
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// Where the states are.
#[derive(Debug, Clone)]
pub struct StatePlace {
    config: SaveStateConfig,
    pub dir: PathBuf,
    /// The game's name in their file names.
    rom: String,
}

/// The save and the states of a game with its emulator.
#[derive(Debug, Clone)]
pub struct Layout {
    pub emulator: String,
    pub core: String,
    /// The name RomM files the states under.
    pub bank: String,
    /// Batocera's own name of it when it differs: read, never written.
    pub bank_alias: String,
    pub save: Option<SavePlace>,
    pub states: Option<StatePlace>,
}

fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rfind('.')
        .filter(|i| *i > 0)
        .map_or(name, |i| &name[..i])
}

impl Layout {
    /// The layout of `game`, `None` when neither its save nor its states
    /// have a known place.
    pub fn of(game: &FileDataRef) -> Option<Self> {
        let source = game.get_source_file_data();
        let (emulator, core) = (source.get_emulator(true), source.get_core(true));
        let saves = {
            let p = paths::get();
            if p.saves.is_empty() {
                format!("{}/saves", p.root)
            } else {
                p.saves.clone()
            }
        };
        let system = source.get_system();
        let config = save_states::layout_for(&source, &emulator, &core);
        Self::new(
            system.get_name(),
            source.get_path(),
            &emulator,
            &core,
            &saves,
            config,
        )
    }

    /// [`Self::of`] of the game at `path`.
    pub fn new(
        system: &str,
        path: &str,
        emulator: &str,
        core: &str,
        saves: &str,
        states: Option<SaveStateConfig>,
    ) -> Option<Self> {
        let libretro = emulator == "libretro" && !core.is_empty();
        let bank = if libretro {
            CORES.iter().find(|c| c.0 == core).map_or(core, |c| c.1)
        } else {
            emulator
        };
        if bank.is_empty() {
            return None;
        }
        let stem = stem(path).to_owned();
        let save = RULES
            .iter()
            .find(|r| r.emulator == emulator && (r.core.is_empty() || r.core == core))
            .map(|r| SavePlace {
                dir: Path::new(saves).join(r.folder.replace("{}", system)),
                extensions: r.extensions,
                scores: (!r.scores.is_empty()).then(|| {
                    let file = format!("{stem}.hi");
                    let path = Path::new(saves).join(r.scores).join(&file);
                    (format!("hiscore/{file}"), path)
                }),
                stem: stem.clone(),
            });
        let states = states
            // its states are Zstandard archives, whose hash is their
            // content's: not readable here
            .filter(|c| !c.file.is_empty() && emulator != "pcsx2")
            .map(|config| StatePlace {
                dir: PathBuf::from(config.get_directory(system)),
                rom: if config.nofileextension {
                    stem
                } else {
                    path.rsplit('/').next().unwrap_or(path).to_owned()
                },
                config,
            });
        if save.is_none() && states.is_none() {
            return None;
        }
        Some(Self {
            emulator: emulator.to_owned(),
            core: core.to_owned(),
            bank: bank.to_owned(),
            bank_alias: if libretro && bank != core {
                core.to_owned()
            } else {
                String::new()
            },
            save,
            states,
        })
    }

    /// The file of the state in `slot`, `None` for a name that is no slot.
    pub fn state_file(&self, slot: &str) -> Option<PathBuf> {
        let states = self.states.as_ref()?;
        let c = &states.config;
        let (pattern, slot) = if slot == AUTO {
            (c.autosave.then_some(&c.autosave_file)?, 0)
        } else {
            (&c.file, slot.parse().ok().filter(|n| *n >= 0)?)
        };
        states.file(pattern, slot)
    }

    /// The screenshot of the state in `slot`.
    pub fn screenshot_file(&self, slot: &str) -> Option<PathBuf> {
        let states = self.states.as_ref()?;
        let c = &states.config;
        let (pattern, n) = if slot == AUTO {
            (&c.autosave_image, 0)
        } else {
            (&c.image, slot.parse().ok().filter(|n| *n >= 0)?)
        };
        if pattern.is_empty() {
            let mut name = self.state_file(slot)?.into_os_string();
            name.push(".png");
            return Some(name.into());
        }
        states.file(pattern, n)
    }
}

impl StatePlace {
    fn file(&self, pattern: &str, slot: i32) -> Option<PathBuf> {
        let name = expand_slot(&pattern.replace("{{romfilename}}", &self.rom), slot);
        (!name.is_empty() && !name.contains('/')).then(|| self.dir.join(name))
    }

    /// The slot of `file_name`, `None` when it is not a state of the game.
    fn slot_of(&self, file_name: &str) -> Option<String> {
        let (rom, slot) = match self.config.match_slot_file(file_name) {
            Some((rom, slot)) => (rom, slot.to_string()),
            None => (self.config.match_auto_file(file_name)?, AUTO.to_owned()),
        };
        (rom == self.rom).then_some(slot)
    }
}

/// A state on the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub path: PathBuf,
    pub screenshot: Option<PathBuf>,
    pub hash: String,
}

/// What a game has on the disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Local {
    /// The files of the save: their name in the archive, their path.
    pub files: Vec<(String, PathBuf)>,
    /// RomM's hash of the save, empty without one.
    pub hash: String,
    /// `SINGLE`, `MULTI` or `FOLDER`.
    pub shape: &'static str,
    pub states: BTreeMap<String, State>,
}

/// The leftovers of other programs, and this one's.
fn is_leftover(name: &str) -> bool {
    let temporary = Path::new(name)
        .extension()
        .is_some_and(|e| e == "tmp" || e == "romm-part");
    temporary || name.contains(".sync-conflict-")
}

fn has_content(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// The files under `dir`, by their path in it.
fn files_under(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        // (a link is not followed: it could loop)
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if kind.is_dir() {
            files_under(&entry.path(), &format!("{prefix}{name}/"), out);
        } else if kind.is_file() && !is_leftover(&name) {
            out.push((format!("{prefix}{name}"), entry.path()));
        }
    }
}

impl Local {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.states.is_empty()
    }

    pub fn has_save(&self) -> bool {
        !self.files.is_empty()
    }

    /// Reads and hashes the save and the states.
    pub fn read(layout: &Layout) -> std::io::Result<Self> {
        let mut local = Self::default();
        if let Some(place) = &layout.save {
            if place.is_folder() {
                files_under(&place.root(), "", &mut local.files);
            } else {
                for e in place.extensions {
                    let name = format!("{}{e}", place.stem);
                    let path = place.dir.join(&name);
                    if has_content(&path) {
                        local.files.push((name, path));
                    }
                }
            }
            if let Some((name, path)) = &place.scores
                && has_content(path)
            {
                local.files.push((name.clone(), path.clone()));
            }
            local.files.sort();
            (local.shape, local.hash) = match &local.files[..] {
                [] => ("", String::new()),
                [(_, file)] if !place.is_folder() => ("SINGLE", content_hash(file)?),
                files => (
                    if place.is_folder() { "FOLDER" } else { "MULTI" },
                    files_hash(files)?,
                ),
            };
        }
        if let Some(place) = &layout.states {
            for entry in std::fs::read_dir(&place.dir)
                .into_iter()
                .flatten()
                .flatten()
            {
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let path = entry.path();
                if name.starts_with('.') || is_leftover(&name) {
                    continue;
                }
                let Some(slot) = place.slot_of(&name).filter(|_| has_content(&path)) else {
                    continue;
                };
                let hash = content_hash(&path)?;
                let mut beside = path.clone().into_os_string();
                beside.push(".png");
                let screenshot = [layout.screenshot_file(&slot), Some(beside.into())]
                    .into_iter()
                    .flatten()
                    .find(|p| p.is_file());
                local.states.insert(
                    slot,
                    State {
                        path,
                        screenshot,
                        hash,
                    },
                );
            }
        }
        Ok(local)
    }

    /// What the save and the states are, in one hash.
    pub fn print(&self) -> String {
        print_of(
            &self.hash,
            self.states.iter().map(|(s, f)| (&s[..], &f.hash[..])),
        )
    }

    /// The hash of the automatic state, empty without one.
    pub fn auto_hash(&self) -> &str {
        self.states.get(AUTO).map_or("", |s| &s.hash)
    }

    /// Every file.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        let states = self
            .states
            .values()
            .flat_map(|s| std::iter::once(&s.path).chain(&s.screenshot));
        self.files.iter().map(|f| &f.1).chain(states).map(|p| &**p)
    }

    /// The save as it is sent: the file, or an archive of the files.
    pub fn pack(&self) -> std::io::Result<Vec<u8>> {
        if self.shape == "SINGLE" {
            read_file(&self.files[0].1)
        } else {
            write_zip(&self.files)
        }
    }

    /// Copies every file into the new folder `dir`.
    pub fn back_up(&self, dir: &Path) -> std::io::Result<()> {
        for (name, path) in &self.files {
            let to = dir.join("save").join(name);
            std::fs::create_dir_all(to.parent().unwrap_or(dir))?;
            std::fs::copy(path, to)?;
        }
        for path in self.paths().skip(self.files.len()) {
            std::fs::create_dir_all(dir.join("states"))?;
            if let Some(name) = path.file_name() {
                std::fs::copy(path, dir.join("states").join(name))?;
            }
        }
        Ok(())
    }
}

/// The hash of a save and its states: the same for the ones of a snapshot
/// and the files it was made from.
pub fn print_of<'a>(save: &str, states: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let mut text = format!("save:{save}");
    for (slot, hash) in states {
        let _ = write!(text, "|{slot}:{hash}");
    }
    format!("{:x}", md5::compute(text))
}

/// A whole file, within the size sent.
pub fn read_file(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?
        .take(MAX_SIZE + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_SIZE {
        return Err(too_large(path));
    }
    Ok(data)
}

fn too_large(path: &Path) -> std::io::Error {
    std::io::Error::other(format!("{} is too large", path.display()))
}

fn md5_of(mut reader: impl Read) -> std::io::Result<String> {
    let mut sum = md5::Context::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(format!("{:x}", sum.finalize())),
            Ok(n) => sum.consume(&buffer[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// The MD5 of the `name:md5` lines, by name: RomM's hash of an archive.
fn lines_hash(mut lines: Vec<(String, String)>) -> String {
    lines.sort();
    let lines: Vec<String> = lines.iter().map(|(n, h)| format!("{n}:{h}")).collect();
    format!("{:x}", md5::compute(lines.join("\n")))
}

fn files_hash(files: &[(String, PathBuf)]) -> std::io::Result<String> {
    let mut lines = Vec::with_capacity(files.len());
    let mut total = 0;
    for (name, path) in files {
        let file = File::open(path)?;
        total += file.metadata()?.len();
        if total > MAX_SIZE {
            return Err(too_large(path));
        }
        lines.push((name.clone(), md5_of(file)?));
    }
    Ok(lines_hash(lines))
}

/// RomM's hash of a file: its MD5, or the one of its content for a ZIP
/// archive (some emulators' states are).
pub fn content_hash(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    if file.metadata()?.len() > MAX_SIZE {
        return Err(too_large(path));
    }
    let mut magic = [0; 4];
    if file.read_exact(&mut magic).is_ok()
        && magic == *b"PK\x03\x04"
        && let Some(hash) = zip_hash(path)
    {
        return Ok(hash);
    }
    md5_of(File::open(path)?)
}

/// `None` when the archive cannot be read: hashed as a file, then.
fn zip_hash(path: &Path) -> Option<String> {
    let mut zip = Archive::open(File::open(path).ok()?, Options::PYTHON).ok()?;
    if zip.total_size() > MAX_SIZE {
        return None;
    }
    let mut lines = Vec::new();
    for i in 0..zip.entries.len() {
        if !zip.entries[i].is_dir() {
            let name = zip.entries[i].name.clone();
            lines.push((name, md5_of(zip.open_entry_max(i, MAX_SIZE).ok()?).ok()?));
        }
    }
    Some(lines_hash(lines))
}

/// An archive of `files`, not compressed, with a fixed date: the same
/// files give the same archive.
fn write_zip(files: &[(String, PathBuf)]) -> std::io::Result<Vec<u8>> {
    /// 1 January 1980, midnight.
    const DATE: [u8; 4] = [0, 0, 0x21, 0];
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (name, path) in files {
        let data = read_file(path)?;
        if (out.len() + data.len()) as u64 > MAX_SIZE {
            return Err(too_large(path));
        }
        let at = u32::try_from(out.len()).map_err(std::io::Error::other)?;
        let size = u32::try_from(data.len()).map_err(std::io::Error::other)?;
        let length = u16::try_from(name.len()).map_err(std::io::Error::other)?;
        // version 2.0, UTF-8 names, stored
        let mut common = vec![20, 0, 0, 8, 0, 0];
        common.extend(DATE);
        common.extend(crc32fast::hash(&data).to_le_bytes());
        common.extend(size.to_le_bytes());
        common.extend(size.to_le_bytes());
        common.extend(length.to_le_bytes());
        common.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend(name.as_bytes());
        out.write_all(&data)?;
        directory.extend(b"PK\x01\x02\x14\x00");
        directory.extend(&common);
        // comment, disk, attributes
        directory.extend([0; 10]);
        directory.extend(at.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let count = u16::try_from(files.len()).map_err(std::io::Error::other)?;
    let at = u32::try_from(out.len()).map_err(std::io::Error::other)?;
    let size = u32::try_from(directory.len()).map_err(std::io::Error::other)?;
    out.extend(&directory);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    Ok(out)
}

/// A file being received, removed unless it was put in its place.
pub struct Part(pub PathBuf);

impl Part {
    /// In the folder of `target`.
    pub fn beside(target: &Path) -> Self {
        let name = format!(".romm-{:016x}.romm-part", rand::random::<u64>());
        Self(target.with_file_name(name))
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Puts the save received in `part` (in the save's folder) in its place;
/// `server_name` gives a single file its extension.
pub fn place_save(
    place: &SavePlace,
    part: &Path,
    shape: &str,
    server_name: &str,
) -> std::io::Result<()> {
    let known = |name: &str| {
        let e = super::super::names::extension(name).to_ascii_lowercase();
        place.extensions.iter().find(|x| **x == e).copied()
    };
    if shape.is_empty() || shape == "SINGLE" {
        let extension = known(server_name)
            .or_else(|| place.extensions.first().copied())
            .ok_or_else(|| std::io::Error::other("the save is not a folder"))?;
        return std::fs::rename(part, place.dir.join(format!("{}{extension}", place.stem)));
    }

    let mut zip = Archive::open(File::open(part)?, Options::PYTHON)?;
    if zip.total_size() > MAX_SIZE {
        return Err(too_large(part));
    }
    // every member, before anything is replaced
    let mut placed: Vec<(Part, PathBuf)> = Vec::new();
    for i in 0..zip.entries.len() {
        let name = zip.entries[i].name.clone();
        if zip.entries[i].is_dir() {
            continue;
        }
        let target = match &place.scores {
            Some((n, path)) if *n == name => path.clone(),
            _ if place.is_folder() => {
                let Some(name) = sanitize_member_path(&name) else {
                    continue;
                };
                place.root().join(name)
            }
            // renamed after this game
            _ => match known(&name) {
                Some(e) => place.dir.join(format!("{}{e}", place.stem)),
                None => continue,
            },
        };
        let parent = target.parent().unwrap_or(&place.dir);
        std::fs::create_dir_all(parent)?;
        let file = Part::beside(&target);
        let mut out = File::create(&file.0)?;
        std::io::copy(&mut zip.open_entry_max(i, MAX_SIZE)?, &mut out)?;
        out.sync_all()?;
        placed.push((file, target));
    }
    for (file, target) in placed {
        std::fs::rename(&file.0, target)?;
    }
    Ok(())
}
