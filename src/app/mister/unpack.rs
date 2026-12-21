//! `mister::unpack`: not an ES file (platform layer).
//!
//! Archived games in MiSTer mode (MiSTerStation addition, the owner's
//! decisions of 2026-11-21 to 2026-11-29). Extraction applies only to
//! what MiSTer cannot read directly or cannot read at a usable speed:
//!
//! * **Zip cartridges** (`type="f"` slots): Main_MiSTer reads a member of
//!   a zip in place (`file_io.cpp`, `FileIsZipped`: `<path>.zip/<member>`),
//!   so the MGL names the member through the zip ([`launch_path`]); the
//!   archive is never changed, whatever its size. CHD images and gzipped
//!   UEF tapes are Main's too: not archives here.
//! * **Zipped disc images** (`.cue`/`.chd`/... mounted by a `type="s"`
//!   slot of a CD core): Main reads them from a zip, but every backward
//!   seek inflates the member again from its start (`FileSeek`), which
//!   makes the core unusable.
//! * **7z** (`sevenz-rust2`, the `sevenz` module, feature
//!   `mister-linux-update`, which every MiSTer build has) and **gzip**
//!   (`flate2`, the `gzip` module): Main cannot read them.
//!
//! Those, cartridges and discs alike ([`classify`]): a game of at most
//! [`ram::LIMIT`] bytes is extracted at each launch to a per-launch folder
//! of the tmpfs `/tmp` ([`Scope::Ram`], the [`ram`] module), the archive
//! untouched; a larger one, or an image the core mounts and writes to, is
//! unpacked **in place** on its first launch and replaces the archive
//! ([`Scope::Unpack`], [`unpack`], [`remove_archive`]), so the card never
//! holds two copies.
//!
//! What a disc is: an archive whose members are all disc image files (and
//! a few harmless companions such as `.txt`) with at least one entry point
//! a mounting slot of the system lists; every file is extracted. A
//! cartridge: the member a slot lists, chosen as for a zip
//! ([`pick_member`]). A zip of anything else (an arcade or Neo Geo ROM
//! set, a cartridge, a mixed archive) is kept as it is ([`Scope::Keep`])
//! and launched through the zip.
//!
//! Where (in place): the members go into a folder named after the archive
//! (`Game.zip` → `Game/`), the archive's own layout kept below it, so a
//! cue sheet's relative `FILE` names still resolve, and the cores that key
//! their memory card on the game's folder (PSX, CD-i) keep one card per
//! game ([`migrate_saves`] renames the card Main made for the zip).
//!
//! Safety of an unpack in place (this replaces user data):
//!
//! 1. The central directory is read first: encrypted members, compression
//!    methods Main cannot read either, symbolic links, absolute paths,
//!    `..` components and names that collide on exFAT (case-insensitive)
//!    refuse the archive; the free space is checked against the members'
//!    sizes rounded up to clusters ([`check_space`]).
//! 2. The members are written below a hidden folder next to the archive
//!    (`.unpack-<name>`, never listed by ES nor by Main), created fresh
//!    with `O_EXCL` files, their CRC-32 and size checked while inflating,
//!    synced, then read back from the card and checked again.
//! 3. The folder is renamed into place with `RENAME_NOREPLACE` (an
//!    existing folder is never merged nor replaced), the directory synced.
//! 4. The caller moves the game's data to the new path, then
//!    [`remove_archive`] deletes the archive.
//!
//! On any error or cancel the hidden folder is removed and the archive is
//! untouched. A journal (one line: the hidden folder) covers a power loss:
//! [`cleanup_after_crash`] removes what it names at the next start. A
//! power loss between steps 3 and 4 leaves both the folder and the zip:
//! the next launch of the zip finds the folder holding exactly its members
//! (sizes, then CRC-32 read back) and finishes the job
//! ([`Plan::resume`]).
//!
//! Lean: the central directory and one 1 MiB buffer (plus the inflater's
//! 32 KiB window), filled before each write (MiSTer mounts its card
//! `sync`: few large writes); every 32 MiB the written pages are dropped
//! from the page cache (`fadvise(DONTNEED)`, the archive's pages with
//! them), each file synced at its end, so a 700 MB disc
//! does not fill the RAM Main_MiSTer shares. Nothing runs before such an
//! archive is launched; at start, one failed `open` of the journal and
//! one failed `lstat` of the RAM folder.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::num::NonZeroU64;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::spec::{LaunchMode, MisterSpec};
use super::{MisterError, Result};
use crate::core::utils::file_system_util;
use crate::core::utils::zip::{Archive, Options};

/// Disc images a CD core mounts (when a `type="s"` slot of the system
/// lists them): the entry points of a disc archive.
pub const DISC_ENTRY_EXTENSIONS: [&str; 7] =
    [".cue", ".chd", ".iso", ".cdi", ".gdi", ".ccd", ".toc"];

/// The other files of a disc image (tracks, subchannels, the PSX's
/// LibCrypt `.sbi`, playlists).
const DISC_DATA_EXTENSIONS: [&str; 10] = [
    ".bin", ".img", ".sub", ".raw", ".wav", ".ogg", ".flac", ".mp3", ".sbi", ".m3u",
];

/// Harmless files often shipped with a disc dump.
const COMPANION_EXTENSIONS: [&str; 6] = [".txt", ".nfo", ".diz", ".md5", ".sfv", ".sha1"];

/// How the archives are listed: names as UTF-8 (miniz's bytes, what Main
/// sees), an encrypted member refuses the archive.
const ZIP_OPTIONS: Options = Options {
    cp437_names: false,
    refuse_encrypted: true,
};

/// The hidden folder an archive is unpacked into: `.unpack-<name>`.
const TEMP_PREFIX: &str = ".unpack-";

/// The longest name kept in the hidden folder's name (exFAT names are at
/// most 255 UTF-16 units).
const TEMP_NAME_MAX: usize = 200;

/// The copy buffer, filled before each write: MiSTer mounts its card
/// `sync`, so each `write` waits for the card (and its FAT and folder
/// entry): a few large writes, not many small ones as the inflater hands
/// them out.
const BUFFER_SIZE: usize = 1024 * 1024;

/// The pages written (and read from the archive) are dropped from the page
/// cache this often (on MiSTer's `sync` mount they are clean already;
/// elsewhere `DONTNEED` starts their write-back without waiting for it).
const FLUSH_EVERY: u64 = 32 * 1024 * 1024;

/// Room left on the card besides the members.
const SPACE_MARGIN: u64 = 1024 * 1024;

/// Cores whose memory card is named after the game's folder
/// (`psx_mount_save(last_dir)`, `cdi_mount_save(last_dir)`, with the
/// extension kept): `(rbf, save folder)`.
const FOLDER_KEYED_SAVES: [(&str, &str); 2] = [("_Console/PSX", "PSX"), ("_Console/CDi", "CD-i")];

/// Why an archive was not unpacked.
#[derive(Debug)]
pub enum UnpackError {
    /// An I/O operation failed; `context` says what was attempted.
    Io { context: String, source: io::Error },
    /// Not a readable zip, or a member's data does not match its CRC-32
    /// or size.
    Corrupt(String),
    /// Something Main_MiSTer cannot read either (encryption, compression
    /// method, a name that is not UTF-8).
    Unsupported(String),
    /// A member would land outside the game's folder (absolute path, `..`,
    /// symbolic link) or over another member.
    Unsafe(String),
    /// The card has not enough free space.
    NoSpace { needed: u64, available: u64 },
    /// A file or folder with the game's name exists and is not this
    /// archive's content.
    Exists(PathBuf),
    /// The user cancelled.
    Cancelled,
}

impl UnpackError {
    fn io(context: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }

    /// A reading error of the archive: bad data is [`Self::Corrupt`].
    fn read(context: &Path, source: io::Error) -> Self {
        if source.kind() == io::ErrorKind::InvalidData {
            Self::Corrupt(format!("{}: {source}", context.display()))
        } else {
            Self::io(format!("read {}", context.display()), source)
        }
    }
}

impl std::fmt::Display for UnpackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { context, source } => write!(f, "{context}: {source}"),
            Self::Corrupt(why) => write!(f, "corrupt archive: {why}"),
            Self::Unsupported(why) => write!(f, "unsupported archive: {why}"),
            Self::Unsafe(why) => write!(f, "unsafe archive: {why}"),
            Self::NoSpace { needed, available } => write!(
                f,
                "not enough free space: {needed} bytes needed, {available} available"
            ),
            Self::Exists(p) => write!(f, "{} already exists", p.display()),
            Self::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for UnpackError {}

/// One member to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Index in the central directory.
    pub index: usize,
    /// Its checked path in the archive, `/`-separated.
    pub source: String,
    /// Path below the game's folder, `/`-separated, checked: `source`, or
    /// a cartridge's file name in the RAM tier.
    pub path: String,
    pub size: u64,
    pub crc: u32,
    pub dir: bool,
}

/// What [`classify`] decided to unpack, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub archive: PathBuf,
    pub kind: ArchiveKind,
    /// The game's folder: the archive's name without `.zip`, next to it.
    pub dest: PathBuf,
    /// The hidden folder the members are written to first.
    pub temp: PathBuf,
    /// In central directory order (the order of their data).
    pub members: Vec<Member>,
    /// The member to launch (below `dest`).
    pub entry: String,
    /// The bytes to write.
    pub total: u64,
    /// `dest` already holds the members (a power loss after the rename):
    /// only their content is checked.
    pub resume: bool,
}

impl Plan {
    /// The game to launch once unpacked.
    #[must_use]
    pub fn entry_path(&self) -> PathBuf {
        self.dest.join(&self.entry)
    }
}

/// What to do with an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// A zip Main reads at a usable speed (a cartridge, a ROM set):
    /// launched through the zip.
    Keep,
    /// At most [`ram::LIMIT`] bytes: extracted at each launch to a
    /// per-launch folder of `/tmp` ([`ram`]). `temp` and `dest` are
    /// relative to that folder (see [`ram::place`]).
    Ram(Plan),
    /// Larger (or a mounted image the core writes to): unpacked in place.
    Unpack(Plan),
}

/// Where [`unpack`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Extracting,
    /// Reading the written files back.
    Verifying,
}

/// Points of [`unpack_with`] a test may fail at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    TempCreated,
    /// Member `n` (index in [`Plan::members`]) written and synced.
    Written(usize),
    Verified,
    /// Entry `n` of the hidden folder moved into the claimed folder
    /// (without `RENAME_NOREPLACE`, see [`move_into_new_folder`]).
    Moved(usize),
    Renamed,
}

/// The archives a game can be extracted from. CHD images and gzipped UEF
/// tapes are not archives here: Main reads them itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    /// Only with `sevenz-rust2` (feature `mister-linux-update`, which
    /// every MiSTer build has); Main cannot read a 7z at all.
    SevenZip,
    /// One member, named like the archive without `.gz` (the `gzip`
    /// module, `flate2`, in every build); Main reads a gzip only as a UEF
    /// tape.
    Gzip,
}

impl ArchiveKind {
    /// The archive's extension.
    fn extension(self) -> &'static str {
        match self {
            Self::Zip => ".zip",
            Self::SevenZip => ".7z",
            Self::Gzip => ".gz",
        }
    }
}

/// Whether this build reads 7z archives.
pub const READS_7Z: bool = cfg!(feature = "mister-linux-update");

/// The kind of archive `path` is (by its name), among those this build
/// reads.
#[must_use]
pub fn archive_kind(path: &Path) -> Option<ArchiveKind> {
    let name = path.file_name()?.to_str()?;
    [ArchiveKind::Zip, ArchiveKind::SevenZip, ArchiveKind::Gzip]
        .into_iter()
        .filter(|&k| k != ArchiveKind::SevenZip || READS_7Z)
        .find(|k| {
            let ext = k.extension();
            name.len() > ext.len() && name[name.len() - ext.len()..].eq_ignore_ascii_case(ext)
        })
}

/// Whether `path` is a zip archive (by its name).
#[must_use]
pub fn is_zip(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.len() > 4 && n[n.len() - 4..].eq_ignore_ascii_case(".zip"))
}

/// Whether a launch of `path` must first look into the archive (no I/O):
/// a zip of a system whose core mounts disc images, or an archive Main
/// cannot read (a 7z) of any system launched through an MGL. A zip of
/// another system is launched through Main's zip path: Main reads the
/// member itself, nothing to do.
#[must_use]
pub fn may_unpack(spec: &MisterSpec, path: &Path) -> bool {
    spec.mode == LaunchMode::Mgl
        && match archive_kind(path) {
            Some(ArchiveKind::Zip) => spec.mounts_any(&DISC_ENTRY_EXTENSIONS),
            Some(_) => true,
            None => false,
        }
}

/// Where Main_MiSTer's `FileIsZipped` splits `path` into an archive and a
/// member: after the first `.zip`, in any case, anywhere in the path
/// (`strcasestr`). `None`: Main reads `path` as a plain file.
#[must_use]
pub fn main_zip_split(path: &str) -> Option<usize> {
    path.as_bytes()
        .windows(4)
        .position(|w| w.eq_ignore_ascii_case(b".zip"))
        .map(|i| i + 4)
}

/// Checks that Main reads `path` the way it is meant: `archive_end` is
/// where the zip ends in it (the member after it), `None` for a plain
/// file. A `.zip` elsewhere (`Foo.zip.collection/`, `My.Zip.Game.zip`,
/// a folder called `.zipper`) would make Main open the wrong file.
///
/// # Errors
///
/// [`MisterError::InvalidMgl`] when Main would split `path` elsewhere.
pub fn check_main_path(path: &str, archive_end: Option<usize>) -> Result<()> {
    if main_zip_split(path) == archive_end {
        return Ok(());
    }
    Err(MisterError::InvalidMgl(format!(
        "Main_MiSTer would read \"{path}\" as a zip archive (\".zip\" in a folder or file name): rename it"
    )))
}

/// The lowercase extension of `name` with its dot (`""` when none).
fn extension(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    file.rfind('.')
        .filter(|&i| i > 0)
        .map(|i| file[i..].to_ascii_lowercase())
        .unwrap_or_default()
}

/// A member's checked path below the game's folder (`/`-separated), and
/// whether it is a folder.
fn member_path(name: &str) -> std::result::Result<(String, bool), UnpackError> {
    let unsafe_name = |why: &str| Err(UnpackError::Unsafe(format!("\"{name}\": {why}")));
    if name.contains('\u{FFFD}') || name.contains('\0') {
        return Err(UnpackError::Unsupported(format!(
            "\"{name}\": the name is not UTF-8"
        )));
    }
    if name.starts_with(['/', '\\']) || name.as_bytes().get(1) == Some(&b':') {
        return unsafe_name("absolute path");
    }
    let dir = name.ends_with(['/', '\\']);
    let trimmed = name.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return unsafe_name("empty name");
    }
    let mut out = String::with_capacity(trimmed.len());
    for part in trimmed.split(['/', '\\']) {
        if part.is_empty() || part == "." || part == ".." {
            return unsafe_name("relative component");
        }
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(part);
    }
    Ok((out, dir))
}

/// The archive's name without its extension.
/// The game's name for a gzip is its member's without the extension
/// (`Game.nes.gz` is `Game`, as `Game.zip` holding `Game.nes`).
fn archive_stem(archive: &Path) -> Option<&str> {
    let kind = archive_kind(archive)?;
    let name = archive.file_name()?.to_str()?;
    let mut stem = &name[..name.len().checked_sub(kind.extension().len())?];
    if kind == ArchiveKind::Gzip
        && let Some(i) = stem.rfind('.').filter(|&i| i > 0)
    {
        stem = &stem[..i];
    }
    (!stem.is_empty() && !stem.starts_with('.')).then_some(stem)
}

/// The hidden folder of `stem` in `dir`.
fn temp_dir_for(dir: &Path, stem: &str) -> PathBuf {
    let mut end = stem.len().min(TEMP_NAME_MAX);
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    dir.join(format!("{TEMP_PREFIX}{}", &stem[..end]))
}

fn open_archive(archive: &Path) -> std::result::Result<Archive<File>, UnpackError> {
    let file = File::open(archive)
        .map_err(|e| UnpackError::io(format!("open {}", archive.display()), e))?;
    Archive::open(file, ZIP_OPTIONS).map_err(|e| {
        if e.to_string().contains("encrypted") {
            UnpackError::Unsupported(format!("{}: encrypted members", archive.display()))
        } else {
            UnpackError::read(archive, e)
        }
    })
}

/// A member as listed by the archive's reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    /// As stored (folders end with `/`).
    name: String,
    size: u64,
    crc: u32,
    symlink: bool,
    /// Why the reader cannot extract it.
    unsupported: Option<String>,
}

impl Listed {
    fn is_dir(&self) -> bool {
        self.name.ends_with(['/', '\\'])
    }
}

/// Decides what to do with the archive `archive` of the system of `spec`,
/// with the RAM limit [`ram::LIMIT`]: see [`classify_with`].
///
/// # Errors
///
/// See [`classify_with`].
pub fn classify(spec: &MisterSpec, archive: &Path) -> std::result::Result<Scope, UnpackError> {
    classify_with(spec, archive, ram::LIMIT)
}

/// Decides what to do with `archive`: reads its directory (a few KB) and
/// checks its members (see the module documentation):
///
/// * a zip that is not a disc archive: [`Scope::Keep`], Main reads it;
/// * a disc archive (every file belongs to the disc image), or an archive
///   Main cannot read: the game (every file of a disc; a cartridge's
///   member, chosen as [`launch_path`] does) is extracted in RAM when it
///   holds at most `ram_limit` bytes ([`Scope::Ram`]), else unpacked in
///   place ([`Scope::Unpack`]; also a mounted image other than a disc,
///   which the core writes to).
///
/// # Errors
///
/// The archive cannot be read, holds what this build cannot extract or a
/// member that would land outside the game's folder, nothing the system
/// loads, or the game's folder exists with other content.
pub fn classify_with(
    spec: &MisterSpec,
    archive: &Path,
    ram_limit: u64,
) -> std::result::Result<Scope, UnpackError> {
    let (kind, entries) = list(archive)?;
    classify_entries(spec, archive, kind, &entries, ram_limit)
}

/// The members of `archive`.
fn list(archive: &Path) -> std::result::Result<(ArchiveKind, Vec<Listed>), UnpackError> {
    match archive_kind(archive) {
        Some(ArchiveKind::Zip) => {
            let zip = open_archive(archive)?;
            let entries = zip
                .entries
                .into_iter()
                .map(|e| Listed {
                    unsupported: (e.method != 0 && e.method != 8)
                        .then(|| format!("\"{}\": compression method {}", e.name, e.method)),
                    size: e.size,
                    crc: e.crc,
                    symlink: e.symlink,
                    name: e.name,
                })
                .collect();
            Ok((ArchiveKind::Zip, entries))
        }
        #[cfg(feature = "mister-linux-update")]
        Some(ArchiveKind::SevenZip) => Ok((ArchiveKind::SevenZip, sevenz::list(archive)?)),
        Some(ArchiveKind::Gzip) => Ok((ArchiveKind::Gzip, gzip::list(archive)?)),
        _ => Err(UnpackError::Unsupported(format!(
            "{}: not an archive this build reads",
            archive.display()
        ))),
    }
}

fn classify_entries(
    spec: &MisterSpec,
    archive: &Path,
    kind: ArchiveKind,
    entries: &[Listed],
    ram_limit: u64,
) -> std::result::Result<Scope, UnpackError> {
    // what the archive is, from the names alone
    let mut disc = false;
    let mut other = false;
    for e in entries.iter().filter(|e| !e.is_dir()) {
        let ext = extension(&e.name);
        let ext = ext.as_str();
        if DISC_ENTRY_EXTENSIONS.contains(&ext) || DISC_DATA_EXTENSIONS.contains(&ext) {
            disc = true;
        } else if !COMPANION_EXTENSIONS.contains(&ext) {
            other = true;
        }
    }
    let mut candidates: Vec<&str> = entries
        .iter()
        .filter(|e| !e.is_dir() && spec.mounts(&e.name, &DISC_ENTRY_EXTENSIONS))
        .map(|e| e.name.as_str())
        .collect();
    // a zip that is not only a disc is Main's to read; an archive Main
    // cannot read holding a disc the system mounts is extracted whole
    let zip = kind == ArchiveKind::Zip;
    if !disc || candidates.is_empty() || (other && zip) {
        if !zip {
            return classify_cartridge(spec, archive, kind, entries, ram_limit);
        }
        if disc && other {
            log::info!(
                "MiSTer: {} holds other files than a disc image: not unpacked",
                archive.display()
            );
        }
        return Ok(Scope::Keep);
    }

    // a disc archive: every member must be safe to write
    let (members, total) = checked_members(entries)?;
    // the entry: the shallowest, then the first by name (disc 1 first)
    candidates.sort_by_key(|n| (n.matches(['/', '\\']).count(), n.to_lowercase()));
    let entry = member_path(candidates[0])?.0;
    // a small disc in RAM, every file of the image in one folder of the
    // archive's name (the folder an unpack in place makes: the PSX and
    // CD-i memory cards keep their name), unless an unpack in place cut
    // after its rename is to be finished
    if total <= ram_limit {
        let stem = archive_stem(archive)
            .ok_or_else(|| UnpackError::Unsupported(format!("{}: no name", archive.display())))?;
        let dest = archive.parent().unwrap_or(Path::new(".")).join(stem);
        let unpacked =
            fs::symlink_metadata(&dest).is_ok_and(|m| m.is_dir()) && holds_members(&dest, &members);
        if !unpacked {
            return ram_plan(archive, kind, members, entry, total, Some(stem));
        }
    }
    in_place(archive, kind, members, entry, total)
}

/// A cartridge in an archive Main cannot read: its member (as
/// [`launch_path`] chooses it) extracted in RAM, or the archive unpacked
/// in place when the member is larger than `ram_limit` or a mounted image
/// the core writes to (a floppy, a hard disk: its changes must last).
fn classify_cartridge(
    spec: &MisterSpec,
    archive: &Path,
    kind: ArchiveKind,
    entries: &[Listed],
    ram_limit: u64,
) -> std::result::Result<Scope, UnpackError> {
    let (members, total) = checked_members(entries)?;
    let member = pick_member(
        spec,
        members.iter().filter(|m| !m.dir).map(|m| m.path.as_str()),
    )
    .ok_or_else(|| {
        UnpackError::Unsupported(format!(
            "{}: no file the {} system loads",
            archive.display(),
            spec.system
        ))
    })?
    .to_owned();
    let Some(chosen) = members.iter().find(|m| m.path == member).cloned() else {
        return Err(UnpackError::Corrupt(format!("\"{member}\" was not listed")));
    };
    if !writes_to(spec, &member) && chosen.size <= ram_limit {
        let name = member.rsplit('/').next().unwrap_or(&member).to_owned();
        let size = chosen.size;
        let one = Member {
            path: name.clone(),
            ..chosen
        };
        return ram_plan(archive, kind, vec![one], name, size, None);
    }
    in_place(archive, kind, members, member, total)
}

/// Whether the core mounts `member` with a `type="s"` slot and it is not
/// part of a disc image: the core writes to it.
fn writes_to(spec: &MisterSpec, member: &str) -> bool {
    let ext = extension(member);
    let ext = ext.as_str();
    spec.select_slot(Path::new(member))
        .is_some_and(|s| s.load_type == super::mgl::LoadType::Mount)
        && !DISC_ENTRY_EXTENSIONS.contains(&ext)
        && !DISC_DATA_EXTENSIONS.contains(&ext)
}

/// Every member checked (see the module documentation), and the bytes of
/// the files.
fn checked_members(entries: &[Listed]) -> std::result::Result<(Vec<Member>, u64), UnpackError> {
    let mut members = Vec::with_capacity(entries.len());
    let mut seen = std::collections::HashMap::new();
    // every folder some member is below: one lookup per file afterwards
    // instead of a scan of `seen` (quadratic in the member count)
    let mut folders = std::collections::HashSet::new();
    let mut total = 0u64;
    for (index, e) in entries.iter().enumerate() {
        if e.symlink {
            return Err(UnpackError::Unsafe(format!(
                "\"{}\": symbolic link",
                e.name
            )));
        }
        if let Some(why) = &e.unsupported {
            return Err(UnpackError::Unsupported(why.clone()));
        }
        let (path, dir) = member_path(&e.name)?;
        // exFAT and FAT compare names without case
        let key = path.to_lowercase();
        if let Some(&was_dir) = seen.get(&key) {
            if !(was_dir && dir) {
                return Err(UnpackError::Unsafe(format!("\"{path}\": duplicate name")));
            }
            continue;
        }
        // a file cannot be the folder of another member (each folder is
        // walked once: the ones above a known folder were checked with it,
        // and a file listed later is checked below)
        let mut parent = key.as_str();
        while let Some(i) = parent.rfind('/') {
            parent = &parent[..i];
            if seen.get(parent) == Some(&false) {
                return Err(UnpackError::Unsafe(format!("\"{path}\": below a file")));
            }
            if !folders.insert(parent.to_owned()) {
                break;
            }
        }
        seen.insert(key, dir);
        if !dir {
            total = total.saturating_add(e.size);
        }
        members.push(Member {
            index,
            source: path.clone(),
            path,
            size: if dir { 0 } else { e.size },
            crc: e.crc,
            dir,
        });
    }
    // a file listed after a member below it
    for m in members.iter().filter(|m| !m.dir) {
        if folders.contains(&m.path.to_lowercase()) {
            return Err(UnpackError::Unsafe(format!("\"{}\": below a file", m.path)));
        }
    }
    Ok((members, total))
}

/// Refuses `launched` when Main would read it as an archive's member.
fn check_launched(launched: &Path) -> std::result::Result<(), UnpackError> {
    if main_zip_split(&launched.to_string_lossy()).is_some() {
        return Err(UnpackError::Unsupported(format!(
            "Main_MiSTer would read \"{}\" as a zip archive (\".zip\" in its name): rename it",
            launched.display()
        )));
    }
    Ok(())
}

/// A RAM tier plan: `members` below `folder` (relative to the per-launch
/// folder), `entry` launched.
fn ram_plan(
    archive: &Path,
    kind: ArchiveKind,
    members: Vec<Member>,
    entry: String,
    total: u64,
    folder: Option<&str>,
) -> std::result::Result<Scope, UnpackError> {
    let rel = folder.map(PathBuf::from).unwrap_or_default();
    check_launched(&rel.join(&entry))?;
    Ok(Scope::Ram(Plan {
        archive: archive.to_path_buf(),
        kind,
        dest: rel.clone(),
        temp: rel,
        members,
        entry,
        total,
        resume: false,
    }))
}

/// The plan of an unpack in place: `members` into a folder of the
/// archive's name next to it, `entry` launched.
fn in_place(
    archive: &Path,
    kind: ArchiveKind,
    members: Vec<Member>,
    entry: String,
    total: u64,
) -> std::result::Result<Scope, UnpackError> {
    let stem = archive_stem(archive)
        .ok_or_else(|| UnpackError::Unsupported(format!("{}: no name", archive.display())))?;
    let dir = archive.parent().unwrap_or(Path::new("."));
    let dest = dir.join(stem);
    check_launched(&dest.join(&entry))?;
    let resume = match fs::symlink_metadata(&dest) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(UnpackError::io(format!("stat {}", dest.display()), e)),
        Ok(md) if md.is_dir() && holds_members(&dest, &members) => true,
        Ok(_) => return Err(UnpackError::Exists(dest)),
    };
    Ok(Scope::Unpack(Plan {
        archive: archive.to_path_buf(),
        kind,
        temp: temp_dir_for(dir, stem),
        dest,
        members,
        entry,
        total,
        resume,
    }))
}

/// Whether `dest` holds every file member with its size (no link).
fn holds_members(dest: &Path, members: &[Member]) -> bool {
    members.iter().filter(|m| !m.dir).all(|m| {
        fs::symlink_metadata(dest.join(&m.path)).is_ok_and(|md| md.is_file() && md.len() == m.size)
    })
}

/// The bytes the members take on a card of `cluster`-byte clusters
/// (each file and folder rounded up), plus a margin.
pub fn space_needed(plan: &Plan, cluster: u64) -> u64 {
    let cluster = cluster.max(512);
    plan.members
        .iter()
        .map(|m| {
            if m.dir {
                cluster
            } else {
                m.size.div_ceil(cluster).saturating_mul(cluster)
            }
        })
        .fold(cluster + SPACE_MARGIN, u64::saturating_add)
}

/// Checks the free space of the archive's file system (`statvfs`) before
/// anything is written; nothing to check when resuming.
///
/// `reserve`: room the caller needs afterwards on the same card (the
/// gamelist rewritten with its previous copy kept, see
/// `gamelist::move_entry`).
///
/// # Errors
///
/// [`UnpackError::NoSpace`], or the file system cannot be queried.
pub fn check_space(plan: &Plan, reserve: u64) -> std::result::Result<(), UnpackError> {
    if plan.resume {
        return Ok(());
    }
    let dir = plan.archive.parent().unwrap_or(Path::new("."));
    let st = rustix::fs::statvfs(dir)
        .map_err(|e| UnpackError::io(format!("statvfs {}", dir.display()), e.into()))?;
    let unit = if st.f_frsize > 0 {
        st.f_frsize
    } else {
        st.f_bsize
    };
    let available = st.f_bavail.saturating_mul(unit);
    space_fits(plan, st.f_bsize.max(unit), available, reserve)
}

/// [`check_space`] with known values.
///
/// # Errors
///
/// [`UnpackError::NoSpace`].
pub fn space_fits(
    plan: &Plan,
    cluster: u64,
    available: u64,
    reserve: u64,
) -> std::result::Result<(), UnpackError> {
    let needed = space_needed(plan, cluster).saturating_add(reserve);
    if needed > available {
        return Err(UnpackError::NoSpace { needed, available });
    }
    Ok(())
}

/// Unpacks `plan` (see the module documentation): returns the game to
/// launch. `progress(phase, done, total)` is called after each chunk;
/// `cancel` is checked before each chunk until the rename. `journal` is
/// the file naming the hidden folder while it exists.
///
/// # Errors
///
/// The unpack failed or was cancelled; the hidden folder is removed and
/// the archive kept.
pub fn unpack(
    plan: &Plan,
    journal: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64, u64),
) -> std::result::Result<PathBuf, UnpackError> {
    unpack_with(plan, journal, cancel, progress, &mut |_| Ok(()))
}

/// [`unpack`], `fault` called at each [`Step`] (an error there is handled
/// like any other; a panic stands for a power loss: nothing is cleaned).
pub(crate) fn unpack_with(
    plan: &Plan,
    journal: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64, u64),
    fault: &mut dyn FnMut(Step) -> std::result::Result<(), UnpackError>,
) -> std::result::Result<PathBuf, UnpackError> {
    let mut buf = vec![0u8; BUFFER_SIZE];
    if plan.resume {
        // the folder is in place: check what it holds against the archive
        return match verify(&plan.dest, plan, cancel, progress, &mut buf) {
            Ok(()) => Ok(plan.entry_path()),
            Err(UnpackError::Corrupt(why)) => {
                log::error!(
                    "MiSTer: {} differs from its archive: {why}",
                    plan.dest.display()
                );
                Err(UnpackError::Exists(plan.dest.clone()))
            }
            Err(e) => Err(e),
        };
    }

    remove_temp(&plan.temp);
    set_journal(journal, Some(&plan.temp), None);
    let result = (|| {
        fs::create_dir(&plan.temp)
            .map_err(|e| UnpackError::io(format!("create {}", plan.temp.display()), e))?;
        fault(Step::TempCreated)?;
        extract(plan, cancel, progress, fault, &mut buf)?;
        verify(&plan.temp, plan, cancel, progress, &mut buf)?;
        fault(Step::Verified)?;
        if cancel.load(Ordering::Relaxed) {
            return Err(UnpackError::Cancelled);
        }
        if !rename_noreplace_syscall(&plan.temp, &plan.dest)? {
            move_into_new_folder(&plan.temp, &plan.dest, journal, fault)?;
        }
        file_system_util::sync_parent(&plan.dest);
        fault(Step::Renamed)
    })();
    if result.is_err() {
        remove_temp(&plan.temp);
    }
    set_journal(journal, None, None);
    result.map(|()| plan.entry_path())
}

/// The hidden folder and every folder below it, created; returned for
/// [`sync_folders`].
fn create_folders(plan: &Plan) -> std::result::Result<Vec<PathBuf>, UnpackError> {
    let mut folders = vec![plan.temp.clone()];
    for m in &plan.members {
        let path = plan.temp.join(&m.path);
        let folder = if m.dir {
            path
        } else {
            path.parent().unwrap_or(&plan.temp).to_path_buf()
        };
        if !folders.contains(&folder) {
            fs::create_dir_all(&folder)
                .map_err(|e| UnpackError::io(format!("create {}", folder.display()), e))?;
            folders.push(folder);
        }
    }
    Ok(folders)
}

/// The new names, durable before the hidden folder is renamed.
fn sync_folders(folders: &[PathBuf]) -> std::result::Result<(), UnpackError> {
    for folder in folders.iter().rev() {
        File::open(folder)
            .and_then(|d| d.sync_all())
            .map_err(|e| UnpackError::io(format!("sync {}", folder.display()), e))?;
    }
    Ok(())
}

/// Writes the members below the hidden folder, inflated and checked.
fn extract(
    plan: &Plan,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64, u64),
    fault: &mut dyn FnMut(Step) -> std::result::Result<(), UnpackError>,
    buf: &mut [u8],
) -> std::result::Result<(), UnpackError> {
    match plan.kind {
        ArchiveKind::Zip => extract_zip(plan, cancel, progress, fault, buf),
        #[cfg(feature = "mister-linux-update")]
        ArchiveKind::SevenZip => sevenz::extract(plan, cancel, progress, fault, buf),
        #[cfg(not(feature = "mister-linux-update"))]
        ArchiveKind::SevenZip => Err(UnpackError::Unsupported("7z".to_owned())),
        ArchiveKind::Gzip => gzip::extract(plan, cancel, progress, fault, buf),
    }
}

/// [`extract`] of a zip.
fn extract_zip(
    plan: &Plan,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64, u64),
    fault: &mut dyn FnMut(Step) -> std::result::Result<(), UnpackError>,
    buf: &mut [u8],
) -> std::result::Result<(), UnpackError> {
    let folders = create_folders(plan)?;
    let mut zip = open_archive(&plan.archive)?;
    // the archive's pages are dropped with the written ones
    let source = File::open(&plan.archive).ok();
    let mut done = 0u64;
    for (n, m) in plan.members.iter().enumerate().filter(|(_, m)| !m.dir) {
        let path = plan.temp.join(&m.path);
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| UnpackError::io(format!("create {}", path.display()), e))?;
        let write_err = |e| UnpackError::io(format!("write {}", path.display()), e);
        let mut reader = zip
            .open_entry(m.index)
            .map_err(|e| UnpackError::read(&plan.archive, e))?;
        let mut unflushed = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(UnpackError::Cancelled);
            }
            let read = fill(&mut reader, buf).map_err(|e| UnpackError::read(&plan.archive, e))?;
            if read == 0 {
                break;
            }
            out.write_all(&buf[..read]).map_err(write_err)?;
            unflushed += read as u64;
            done += read as u64;
            if unflushed >= FLUSH_EVERY {
                drop_cache(&out);
                if let Some(s) = &source {
                    drop_cache(s);
                }
                unflushed = 0;
            }
            progress(Phase::Extracting, done, plan.total);
        }
        out.sync_all().map_err(write_err)?;
        drop_cache(&out);
        fault(Step::Written(n))?;
    }
    if let Some(s) = &source {
        drop_cache(s);
    }
    sync_folders(&folders)
}

/// Reads `reader` until `buf` is full or the data ends; the bytes read.
fn fill(reader: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Reads the members back from `root` (the card, their pages dropped) and
/// checks their size and CRC-32: [`UnpackError::Corrupt`] on a difference.
fn verify(
    root: &Path,
    plan: &Plan,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64, u64),
    buf: &mut [u8],
) -> std::result::Result<(), UnpackError> {
    let mut done = 0u64;
    for m in plan.members.iter().filter(|m| !m.dir) {
        let path = root.join(&m.path);
        let err = |e| UnpackError::io(format!("read {}", path.display()), e);
        let mut file = File::open(&path).map_err(err)?;
        let mut hasher = crc32fast::Hasher::new();
        let mut size = 0u64;
        let mut unflushed = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(UnpackError::Cancelled);
            }
            let n = fill(&mut file, buf).map_err(err)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            size += n as u64;
            done += n as u64;
            unflushed += n as u64;
            if unflushed >= FLUSH_EVERY {
                drop_cache(&file);
                unflushed = 0;
            }
            progress(Phase::Verifying, done, plan.total);
        }
        drop_cache(&file);
        let crc = hasher.finalize();
        if size != m.size || crc != m.crc {
            return Err(UnpackError::Corrupt(format!(
                "{}: {size} bytes, CRC-32 {crc:08x}; the archive says {} bytes, {:08x}",
                path.display(),
                m.size,
                m.crc
            )));
        }
    }
    Ok(())
}

/// Drops `file`'s clean pages from the page cache (best effort).
fn drop_cache(file: &File) {
    let _ = rustix::fs::fadvise(
        file.as_fd(),
        0,
        None::<NonZeroU64>,
        rustix::fs::Advice::DontNeed,
    );
}

#[cfg(test)]
thread_local! {
    /// Tests: `RENAME_NOREPLACE` is taken as missing (the fallbacks run).
    pub(crate) static NO_RENAME_NOREPLACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `renameat2(from, to, RENAME_NOREPLACE)`: `Ok(true)` when renamed,
/// `Ok(false)` when the file system has no `RENAME_NOREPLACE` (the
/// caller's fallback runs), [`UnpackError::Exists`] when `to` exists.
fn rename_noreplace_syscall(from: &Path, to: &Path) -> std::result::Result<bool, UnpackError> {
    #[cfg(test)]
    if NO_RENAME_NOREPLACE.with(std::cell::Cell::get) {
        return Ok(false);
    }
    match rustix::fs::renameat_with(
        rustix::fs::CWD,
        from,
        rustix::fs::CWD,
        to,
        rustix::fs::RenameFlags::NOREPLACE,
    ) {
        Ok(()) => Ok(true),
        Err(rustix::io::Errno::EXIST | rustix::io::Errno::NOTEMPTY) => {
            Err(UnpackError::Exists(to.to_path_buf()))
        }
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::NOSYS) => Ok(false),
        Err(e) => Err(UnpackError::io(
            format!("rename {} to {}", from.display(), to.display()),
            e.into(),
        )),
    }
}

/// `rename(from, to)` of a file that never replaces `to` (a memory card):
/// `RENAME_NOREPLACE`, else `to` claimed with `O_EXCL` (which fails on
/// anything there) and `from` renamed over the empty file it made.
fn rename_no_replace(from: &Path, to: &Path) -> std::result::Result<(), UnpackError> {
    if rename_noreplace_syscall(from, to)? {
        return Ok(());
    }
    let err = |e| UnpackError::io(format!("rename {} to {}", from.display(), to.display()), e);
    match OpenOptions::new().write(true).create_new(true).open(to) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            return Err(UnpackError::Exists(to.to_path_buf()));
        }
        Err(e) => return Err(err(e)),
    }
    fs::rename(from, to).map_err(|e| {
        let _ = fs::remove_file(to);
        err(e)
    })
}

/// The hidden folder `from` into `to` where `RENAME_NOREPLACE` is not
/// available: `rename(2)` would replace an empty folder at `to`, and a
/// check before it races with whoever creates one. `to` is claimed with
/// `mkdir` (which fails on anything already there) and named in the
/// journal, then `from`'s entries are moved into it one by one and `from`
/// removed. On an error the claimed folder is removed (the archive still
/// holds everything; the caller removes the hidden folder); after a power
/// loss the journal names both, and [`cleanup_after_crash`] removes them.
fn move_into_new_folder(
    from: &Path,
    to: &Path,
    journal: &Path,
    fault: &mut dyn FnMut(Step) -> std::result::Result<(), UnpackError>,
) -> std::result::Result<(), UnpackError> {
    let err = |what: &str, p: &Path, e| UnpackError::io(format!("{what} {}", p.display()), e);
    match fs::create_dir(to) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            return Err(UnpackError::Exists(to.to_path_buf()));
        }
        Err(e) => return Err(err("create", to, e)),
    }
    set_journal(journal, Some(from), Some(to));
    let moved = (|| {
        let entries: Vec<_> = fs::read_dir(from)
            .map_err(|e| err("list", from, e))?
            .collect::<io::Result<_>>()
            .map_err(|e| err("list", from, e))?;
        for (n, entry) in entries.iter().enumerate() {
            let target = to.join(entry.file_name());
            // a fresh folder: nothing to replace, unless created meanwhile
            if fs::symlink_metadata(&target).is_ok() {
                return Err(UnpackError::Exists(target));
            }
            fs::rename(entry.path(), &target).map_err(|e| err("move", &entry.path(), e))?;
            fault(Step::Moved(n))?;
        }
        File::open(to)
            .and_then(|d| d.sync_all())
            .map_err(|e| err("sync", to, e))?;
        fs::remove_dir(from).map_err(|e| err("remove", from, e))
    })();
    if moved.is_err() {
        // ours, and incomplete: the archive still holds it all
        match fs::remove_dir_all(to) {
            Ok(()) => file_system_util::sync_parent(to),
            Err(e) => log::error!("MiSTer: cannot remove {}: {e}", to.display()),
        }
    }
    moved
}

/// Removes a hidden folder of ours (a link there is removed, never
/// followed).
fn remove_temp(temp: &Path) {
    let is_ours = temp
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with(TEMP_PREFIX));
    if !is_ours {
        return;
    }
    let removed = match fs::symlink_metadata(temp) {
        Err(_) => return,
        Ok(md) if md.is_dir() => fs::remove_dir_all(temp),
        Ok(_) => fs::remove_file(temp),
    };
    match removed {
        Ok(()) => {
            log::info!("MiSTer: removed {}", temp.display());
            file_system_util::sync_parent(temp);
        }
        Err(e) => log::error!("MiSTer: cannot remove {}: {e}", temp.display()),
    }
}

/// The journal's line naming a folder an unpack claimed (without
/// `RENAME_NOREPLACE`), before its path.
const JOURNAL_CLAIMED: &str = "claimed\t";

/// Names the hidden folder (and the folder claimed for the game, see
/// [`move_into_new_folder`]) in the journal, or removes the journal.
fn set_journal(journal: &Path, temp: Option<&Path>, claimed: Option<&Path>) {
    let result = match temp {
        Some(temp) => {
            if let Some(dir) = journal.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let text = match claimed {
                Some(claimed) => format!(
                    "{}\n{JOURNAL_CLAIMED}{}\n",
                    temp.display(),
                    claimed.display()
                ),
                None => format!("{}\n", temp.display()),
            };
            file_system_util::write_file_atomic(&journal.to_string_lossy(), text.as_bytes())
        }
        None => match fs::remove_file(journal) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        },
    };
    if let Err(e) = result {
        // the hidden folder is still removed by the next unpack of the game
        log::warn!("MiSTer: unpack journal {}: {e}", journal.display());
    }
}

/// The journal of the running unpack:
/// `~/.emulationstation/unpack.journal`.
#[must_use]
pub fn journal_path() -> PathBuf {
    PathBuf::from(file_system_util::get_home_path()).join(".emulationstation/unpack.journal")
}

/// At start: removes the hidden folder an unpack interrupted by a power
/// loss or a crash left (named by `journal`), then the journal. One failed
/// `open` when there is none.
pub fn cleanup_after_crash(journal: &Path) {
    let Ok(text) = fs::read_to_string(journal) else {
        return;
    };
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        log::warn!("MiSTer: an unpack was interrupted, cleaning up {line}");
        match line.strip_prefix(JOURNAL_CLAIMED) {
            // a folder the unpack made and was filling: the archive is
            // still there (it is deleted once the journal is)
            Some(claimed) => {
                let claimed = Path::new(claimed);
                if fs::symlink_metadata(claimed).is_ok_and(|m| m.is_dir()) {
                    match fs::remove_dir_all(claimed) {
                        Ok(()) => file_system_util::sync_parent(claimed),
                        Err(e) => log::error!("MiSTer: cannot remove {}: {e}", claimed.display()),
                    }
                }
            }
            None => remove_temp(Path::new(line.trim())),
        }
    }
    set_journal(journal, None, None);
}

/// Deletes the archive once the game's data follows the unpacked game.
///
/// # Errors
///
/// The archive cannot be deleted.
pub fn remove_archive(plan: &Plan) -> io::Result<()> {
    fs::remove_file(&plan.archive)?;
    file_system_util::sync_parent(&plan.archive);
    log::info!(
        "MiSTer: {} replaced by {}",
        plan.archive.display(),
        plan.dest.display()
    );
    Ok(())
}

/// The memory card Main made for the game while it was zipped, renamed
/// for the unpacked game when its core names cards after the game's
/// folder (PSX, CD-i: `<zip name>.zip.sav` becomes `<name>.sav`); only
/// for an entry at the archive's root (below a folder of the archive, the
/// card's name does not change). An existing card is never replaced.
/// Returns the new card when one was renamed.
pub fn migrate_saves(spec: &MisterSpec, plan: &Plan, saves_root: &Path) -> Option<PathBuf> {
    if plan.entry.contains('/') {
        return None;
    }
    let rbf = spec
        .select_slot(Path::new(&plan.entry))
        .and_then(|s| s.rbf.clone())
        .or_else(|| spec.rbf.clone())?;
    let core = FOLDER_KEYED_SAVES
        .iter()
        .find(|(r, _)| r.eq_ignore_ascii_case(&rbf))
        .map(|(_, core)| *core)?;
    let archive_name = plan.archive.file_name()?.to_str()?;
    let stem = plan.dest.file_name()?.to_str()?;
    let folder = saves_root.join(core);
    let old = folder.join(format!("{archive_name}.sav"));
    let new = folder.join(format!("{stem}.sav"));
    if !fs::symlink_metadata(&old).is_ok_and(|m| m.is_file()) {
        return None;
    }
    match rename_no_replace(&old, &new) {
        Ok(()) => {
            file_system_util::sync_parent(&new);
            log::info!(
                "MiSTer: memory card {} renamed {}",
                old.display(),
                new.display()
            );
            Some(new)
        }
        Err(UnpackError::Exists(_)) => {
            log::warn!(
                "MiSTer: {} kept: {} exists (the unpacked game uses the latter)",
                old.display(),
                new.display()
            );
            None
        }
        Err(e) => {
            log::error!("MiSTer: memory card {}: {e}", old.display());
            None
        }
    }
}

/// The member a system loads from an archive holding `files` (checked
/// paths): the shallowest one a `<slot>` lists, first by name, else (with
/// a default slot) the first file.
fn pick_member<'a>(spec: &MisterSpec, files: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut files: Vec<&str> = files.collect();
    files.sort_by_key(|n| (n.matches('/').count(), n.to_lowercase()));
    files
        .iter()
        .find(|n| spec.has_slot_for(n))
        .or_else(|| files.first().filter(|_| spec.default_slot.is_some()))
        .copied()
}

/// The files of a listing, as checked paths (links and refused names
/// left out).
fn listed_files(entries: impl Iterator<Item = (String, bool, bool)>) -> Vec<String> {
    entries
        .filter(|(_, dir, link)| !dir && !link)
        .filter_map(|(name, _, _)| member_path(&name).ok().map(|(p, _)| p))
        .collect()
}

/// The path to give Main for `rom`:
///
/// * the game the current launch extracted from `rom` in RAM
///   ([`ram::entry_for`]);
/// * a zip of a system loading files, through the member to load
///   (`<rom>.zip/<member>`, the form Main's `FileIsZipped` reads; see
///   [`pick_member`]); reads the zip's central directory. A member the
///   core mounts and writes to (not part of a disc image) is refused:
///   Main would mount it from the zip, read only;
/// * a zip of a system loading ROM sets (Neo Geo, see
///   [`super::romsets`]): the zip itself, the set Main loads;
/// * an archive Main cannot read (a 7z, a gzip) is refused: it is extracted when
///   it is launched from the game list;
/// * other paths as they are.
///
/// A path Main would split elsewhere than at the zip's end
/// ([`main_zip_split`]) is refused.
///
/// # Errors
///
/// The path is refused, or the zip cannot be read.
pub fn launch_path(spec: &MisterSpec, rom: &Path) -> Result<PathBuf> {
    if let Some(entry) = ram::entry_for(rom) {
        check_main_path(&entry.to_string_lossy(), None)?;
        return Ok(entry);
    }
    let text = rom.to_string_lossy();
    if spec.mode != LaunchMode::Direct && archive_kind(rom).is_some_and(|k| k != ArchiveKind::Zip) {
        return Err(MisterError::InvalidMgl(format!(
            "\"{text}\" is extracted when it is launched from the game list"
        )));
    }
    // a game of a multi-game zip (`zip_library`): its path through the
    // zip, checked as the scan lists it (the archive reopened: a member
    // gone or renamed since is reported before Main is asked)
    if let Some((archive, member)) = super::zip_library::split_member(&text)
        && Path::new(archive).is_file()
    {
        super::zip_library::check_member(archive, member).map_err(|why| {
            MisterError::InvalidMgl(format!("\"{member}\" in \"{archive}\": {why}"))
        })?;
        if writes_to(spec, member) {
            return Err(MisterError::InvalidMgl(format!(
                "Main_MiSTer would mount \"{member}\" from \"{archive}\", read only: unzip it"
            )));
        }
        return Ok(rom.to_path_buf());
    }
    let zip_end = is_zip(rom).then_some(text.len());
    // a ROM set (Neo Geo): the zip is the game, Main reads the set's files
    // in it (`neogeo_romset_tx`)
    if spec.mode == LaunchMode::Direct || zip_end.is_none() || spec.lists_romsets() {
        check_main_path(&text, zip_end)?;
        return Ok(rom.to_path_buf());
    }
    check_main_path(&text, Some(text.len()))?;
    let file =
        File::open(rom).map_err(|e| MisterError::io(format!("open {}", rom.display()), e))?;
    let zip = Archive::open(file, ZIP_OPTIONS)
        .map_err(|e| MisterError::io(format!("read {}", rom.display()), e))?;
    let files = listed_files(
        zip.entries
            .iter()
            .map(|e| (e.name.clone(), e.is_dir(), e.symlink)),
    );
    let member =
        pick_member(spec, files.iter().map(String::as_str)).ok_or_else(|| MisterError::NoSlot {
            system: spec.system.clone(),
            path: rom.to_path_buf(),
        })?;
    if writes_to(spec, member) {
        return Err(MisterError::InvalidMgl(format!(
            "Main_MiSTer would mount \"{member}\" from \"{text}\", read only: unzip it"
        )));
    }
    Ok(rom.join(member))
}

/// The path that plans `rom`'s launch without extracting it (the core and
/// its save-state folder, see `save_states`): for an archive Main cannot
/// read, its member through the archive (`<rom>/<member>`, never given to
/// Main); else `rom`. Reads the archive's headers.
#[must_use]
pub fn planning_path(spec: &MisterSpec, rom: &Path) -> PathBuf {
    if spec.mode != LaunchMode::Mgl || !archive_kind(rom).is_some_and(|k| k != ArchiveKind::Zip) {
        return rom.to_path_buf();
    }
    let member = list(rom).ok().and_then(|(_, entries)| {
        let files = listed_files(
            entries
                .iter()
                .map(|e| (e.name.clone(), e.is_dir(), e.symlink)),
        );
        pick_member(spec, files.iter().map(String::as_str)).map(str::to_owned)
    });
    member.map_or_else(|| rom.to_path_buf(), |m| rom.join(m))
}

mod gzip;
pub mod ram;
#[cfg(feature = "mister-linux-update")]
mod sevenz;
#[cfg(test)]
mod tests;
