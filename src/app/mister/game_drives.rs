//! `mister::game_drives`: not an ES file (MiSTer platform layer).
//!
//! Game drives, Batocera's merged drives (features Y16-Y19) on MiSTer: in
//! MiSTer mode a system's games are those of its `<path>` (normally
//! `/media/fat/games/<folder>`, on the SD card) and of the same games
//! folder on every merged USB drive and network share, as Main_MiSTer
//! names them (`findPrefixDir` in `file_io.cpp`, with the `folder=` names
//! of the system's `<mister>` element):
//!
//! ```text
//! /media/usb<0..>/<folder>, /media/usb<0..>/games/<folder>   (merged drives)
//! /media/network/<folder>,  /media/network/games/<folder>    (network share)
//! /media/fat/cifs/<folder>, /media/fat/cifs/games/<folder>   (CIFS share)
//! <path>                                                     (the SD card)
//! ```
//!
//! [`Storages::roots_for`] gives a system's folders in that order, which
//! is Main's: when the same game (same path under its games folder) is on
//! several storages, the first one is kept, the copy the core's file
//! browser would open. `<path>` takes the place of the SD card candidate
//! it equals (`/media/fat/games/<folder>`), or comes last. Main's legacy
//! SD folder `/media/fat/<folder>` is not added: the SD card's games are
//! those of `<path>`, as in ES.
//!
//! A USB drive is merged when the user said YES to Batocera's GAME DRIVE
//! DETECTED box: the choice is kept in `~/.emulationstation/`
//! [`CHOICES_FILE`], keyed on the drive's file system id
//! ([`fs_probe`](super::fs_probe)), so it is merged again at the next
//! start; a drive without an id is merged until it is unplugged
//! ([`merge_for_session`]); ejecting a drive forgets its merge
//! ([`forget_merge`], as Batocera's eject). Network shares (NETWORK
//! SHARES, or Main's own `/media/network`) and Main's root drive when
//! Main's storage is USB ([`main_root_usb`]) are always merged.
//!
//! Cost, once per load of the systems in MiSTer mode: one read of
//! `/proc/self/mounts`, of the choices file, one 4 KiB read per mounted
//! USB drive (its id), and two directory listings per merged storage
//! (its top folder and its `games` folder), after which a system's
//! folders are found in memory, without a `stat` per candidate (94
//! systems times 16 candidates would be 1,500 `stat`s). Nothing outside
//! MiSTer mode.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::fs_probe;
use super::mounts::{self, MountEntry};
use super::paths;
use crate::core::test_lock;

/// The choices file, under `~/.emulationstation`.
pub const CHOICES_FILE: &str = "game_drives.cfg";

/// Where the storages are; [`Layout::system`] is MiSTer's, tests use
/// [`Layout::under`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// `/`: the devices (`/dev/sda1`) are read under it.
    pub root: PathBuf,
    /// `/proc`.
    pub proc_dir: PathBuf,
    /// `/media`: `usbN`, `network`.
    pub media: PathBuf,
    /// `/media/fat`: the SD card (`cifs`).
    pub fat: PathBuf,
}

impl Layout {
    /// MiSTer's.
    pub fn system() -> Self {
        Self {
            root: PathBuf::from("/"),
            proc_dir: PathBuf::from("/proc"),
            media: PathBuf::from("/media"),
            fat: PathBuf::from(paths::MEDIA_FAT),
        }
    }

    /// The same layout under `base`.
    #[cfg(test)]
    pub fn under(base: &Path) -> Self {
        Self {
            root: base.to_path_buf(),
            proc_dir: base.join("proc"),
            media: base.join("media"),
            fat: base.join("media/fat"),
        }
    }

    /// Maps an absolute path of the real layout (a mount point, a device)
    /// into this one.
    pub fn map(&self, absolute: &str) -> PathBuf {
        let rest = |prefix: &str| {
            absolute
                .strip_prefix(prefix)
                .filter(|r| r.is_empty() || r.starts_with('/'))
                .map(|r| r.trim_start_matches('/'))
        };
        let join = |base: &Path, r: &str| {
            if r.is_empty() {
                base.to_path_buf()
            } else {
                base.join(r)
            }
        };
        if let Some(r) = rest(paths::MEDIA_FAT) {
            join(&self.fat, r)
        } else if let Some(r) = rest("/media") {
            join(&self.media, r)
        } else if let Some(r) = rest("/proc") {
            join(&self.proc_dir, r)
        } else {
            join(&self.root, absolute.trim_start_matches('/'))
        }
    }

    /// The layout in use: MiSTer's ([`Layout::system`]; tests set another
    /// with [`set_test_layout`]).
    pub fn current() -> Self {
        #[cfg(test)]
        if let Some(l) = TEST_LAYOUT.with(|t| t.borrow().clone()) {
            return l;
        }
        Self::system()
    }

    /// `/proc/self/mounts`' text ("" when it can't be read).
    pub fn read_mounts(&self) -> String {
        fs::read_to_string(self.proc_dir.join("self/mounts")).unwrap_or_default()
    }
}

#[cfg(test)]
thread_local! {
    static TEST_LAYOUT: std::cell::RefCell<Option<Layout>> = const { std::cell::RefCell::new(None) };
}

/// Tests: makes [`Layout::current`] answer `layout` on this thread.
#[cfg(test)]
pub(crate) fn set_test_layout(layout: Option<Layout>) {
    TEST_LAYOUT.with(|t| *t.borrow_mut() = layout);
}

/// What the user answered for a drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// YES, MERGE DRIVE (also YES, FORMAT & MERGE).
    Merge,
    /// NO, IGNORE FOREVER.
    Ignore,
}

/// The answers kept in [`CHOICES_FILE`], one per drive id:
///
/// ```text
/// # MiSTerStation game drives
/// merge 1234-ABCD
/// ignore 0123456789ABCDEF
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices(BTreeMap<String, Choice>);

impl Choices {
    /// `~/.emulationstation/game_drives.cfg`.
    pub fn default_path() -> String {
        crate::core::paths::user_es() + "/" + CHOICES_FILE
    }

    /// Parses the file's text; unknown lines are skipped.
    pub fn parse(text: &str) -> Self {
        let mut map = BTreeMap::new();
        for line in text.lines().map(str::trim) {
            let Some((word, id)) = line.split_once(char::is_whitespace) else {
                continue;
            };
            let id = id.trim();
            let choice = match word {
                "merge" => Choice::Merge,
                "ignore" => Choice::Ignore,
                _ => continue,
            };
            if !id.is_empty() {
                map.insert(id.to_owned(), choice);
            }
        }
        Self(map)
    }

    /// Reads `path` (none: no choice).
    pub fn load_from(path: &str) -> Self {
        fs::read_to_string(path).map_or_else(|_| Self::default(), |t| Self::parse(&t))
    }

    /// Reads [`Choices::default_path`].
    pub fn load() -> Self {
        Self::load_from(&Self::default_path())
    }

    /// The file's text.
    pub fn to_text(&self) -> String {
        let mut out = String::from("# MiSTerStation game drives: merge or ignore, by drive id\n");
        for (id, choice) in &self.0 {
            let word = match choice {
                Choice::Merge => "merge",
                Choice::Ignore => "ignore",
            };
            out.push_str(word);
            out.push(' ');
            out.push_str(id);
            out.push('\n');
        }
        out
    }

    /// Writes `path` atomically.
    pub fn save_to(&self, path: &str) -> io::Result<()> {
        if let Some(parent) = Path::new(path).parent() {
            fs::create_dir_all(parent)?;
        }
        crate::core::utils::file_system_util::write_file_atomic(path, self.to_text().as_bytes())
    }

    pub fn get(&self, id: &str) -> Option<Choice> {
        self.0.get(id).copied()
    }

    pub fn set(&mut self, id: &str, choice: Choice) {
        self.0.insert(id.to_owned(), choice);
    }

    /// Forgets the choice for `id`; returns what it was.
    pub fn remove(&mut self, id: &str) -> Option<Choice> {
        self.0.remove(id)
    }
}

/// Records `choice` for drive `id` in [`Choices::default_path`] (read,
/// changed, written back).
pub fn remember(id: &str, choice: Choice) -> io::Result<()> {
    let path = Choices::default_path();
    let mut choices = Choices::load_from(&path);
    choices.set(id, choice);
    choices.save_to(&path)
}

/// Batocera's eject (`batocera-storage-manager eject` also removes the
/// drive from the boot configuration): the drive of `source`
/// (`/dev/sda1`) is merged no more, by id and for this session; plugged in
/// again, it is asked about again. A drive ignored for good stays
/// ignored. Returns whether a merge was forgotten.
pub fn forget_merge(layout: &Layout, source: &str) -> io::Result<bool> {
    test_lock::assert_held("game_drives::forget_merge");
    let mut forgotten = {
        let mut merged = session_merged();
        let before = merged.len();
        merged.retain(|s| s != source);
        merged.len() != before
    };
    if let Some(id) = drive_id(layout, source) {
        let path = Choices::default_path();
        let mut choices = Choices::load_from(&path);
        if choices.get(&id) == Some(Choice::Merge) {
            choices.remove(&id);
            choices.save_to(&path)?;
            forgotten = true;
        }
    }
    Ok(forgotten)
}

/// The drives merged without an id (Batocera's YES / NO box): their
/// device, until they are unplugged. Process-wide (the drives are looked
/// at on a worker): guarded by the test lock in tests.
static SESSION_MERGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn session_merged() -> std::sync::MutexGuard<'static, Vec<String>> {
    SESSION_MERGED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Merges the drive of `source` (`/dev/sda1`) until it is unplugged.
pub fn merge_for_session(source: &str) {
    test_lock::assert_held("game_drives::merge_for_session");
    let mut merged = session_merged();
    if !merged.iter().any(|s| s == source) {
        merged.push(source.to_owned());
    }
}

/// Whether the drive of `source` was merged for this session.
pub fn is_merged_for_session(source: &str) -> bool {
    test_lock::assert_read("game_drives::is_merged_for_session");
    session_merged().iter().any(|s| s == source)
}

/// Forgets the session merges of the devices not in `mounted` (unplugged).
pub fn forget_unmounted(mounted: &[&str]) {
    test_lock::assert_held("game_drives::forget_unmounted");
    session_merged().retain(|s| mounted.contains(&s.as_str()));
}

/// The session merges, saved and restored by the test lock.
#[cfg(test)]
pub(crate) fn test_state() -> Vec<String> {
    session_merged().clone()
}

#[cfg(test)]
pub(crate) fn restore_test_state(merged: Vec<String>) {
    *session_merged() = merged;
}

/// A USB drive `usbmount` mounted on `/media/usbN`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbMount {
    /// `N`.
    pub index: u32,
    /// `/media/usbN` (real layout).
    pub mount_point: String,
    /// `/dev/sda1`.
    pub source: String,
    pub fs_type: String,
}

/// The number of `/media/usbN`, if `mount_point` is one.
fn usb_index(mount_point: &str) -> Option<u32> {
    let n = mount_point.strip_prefix("/media/usb")?;
    (!n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
        .then(|| n.parse().ok())
        .flatten()
}

/// The USB drives of a `/proc/self/mounts` text, by `N`.
pub fn usb_mounts(mounts_text: &str) -> Vec<UsbMount> {
    let entries = mounts::parse_mounts(mounts_text);
    let mut out: Vec<UsbMount> = entries
        .iter()
        .enumerate()
        .filter(|(i, _)| mounts::is_visible(&entries, *i))
        .filter_map(|(_, m)| {
            Some(UsbMount {
                index: usb_index(&m.mount_point)?,
                mount_point: m.mount_point.clone(),
                source: m.source.clone(),
                fs_type: m.fs_type.clone(),
            })
        })
        .collect();
    out.sort_by_key(|m| m.index);
    out
}

/// Number of USB drives Main considers for its root (`isUSBMounted`).
const MAIN_ROOT_USB_COUNT: u32 = 4;

/// Main_MiSTer's root when it is a USB drive: `config/device.bin` on the
/// SD card is not 0 and one of `/media/usb0..3` is mounted with another
/// file system than ext2/3/4 (`FindStorage`, `isUSBMounted`, which takes
/// the first). That drive is Main's `/media/fat`: always merged, never
/// asked about, never offered to format. Its mount point, from a
/// `/proc/self/mounts` text.
pub fn main_root_usb(layout: &Layout, mounts_text: &str) -> Option<String> {
    let data = fs::read(layout.fat.join("config/device.bin")).ok()?;
    let mut device = [0u8; 4];
    let n = data.len().min(4);
    device[..n].copy_from_slice(&data[..n]);
    if i32::from_le_bytes(device) == 0 {
        return None;
    }
    usb_mounts(mounts_text)
        .into_iter()
        .find(|u| u.index < MAIN_ROOT_USB_COUNT && !u.fs_type.starts_with("ext"))
        .map(|u| u.mount_point)
}

/// The id of the file system on `source` (`/dev/sda1`), as the choices
/// are keyed; `None` when it has none or can't be read.
pub fn drive_id(layout: &Layout, source: &str) -> Option<String> {
    if !source.starts_with("/dev/") {
        return None;
    }
    match fs_probe::probe(&layout.map(source)) {
        Ok(Some(info)) if !info.uuid.is_empty() => Some(info.uuid),
        Ok(_) => None,
        Err(e) => {
            log::warn!("MiSTer: cannot read the id of {source}: {e}");
            None
        }
    }
}

/// Whether file names on a file system of type `fs_type` match without
/// case (the FAT family, NTFS, SMB shares).
fn case_insensitive(fs_type: &str) -> bool {
    matches!(
        fs_type,
        "vfat" | "msdos" | "exfat" | "ntfs" | "ntfs3" | "fuseblk" | "cifs" | "smb3"
    )
}

/// The file system type of the mount holding `path` (real layout).
fn fs_type_of(entries: &[MountEntry], path: &str) -> String {
    entries
        .iter()
        .filter(|m| {
            m.mount_point == "/"
                || path == m.mount_point
                || path
                    .strip_prefix(m.mount_point.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        })
        .max_by_key(|m| m.mount_point.len())
        .map_or_else(String::new, |m| m.fs_type.clone())
}

/// The folders (and links to folders) of `dir`, by name.
fn list_folders(dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.flatten()
        .filter(|e| {
            e.file_type().is_ok_and(|t| {
                t.is_dir() || (t.is_symlink() && fs::metadata(e.path()).is_ok_and(|m| m.is_dir()))
            })
        })
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// A merged storage, listed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Listing {
    /// Its top folder (`/media/usb0`), as the games' paths start.
    path: String,
    insensitive: bool,
    /// The folders of its top folder.
    top: Vec<String>,
    /// The name of its `games` folder and its folders.
    games: Option<(String, Vec<String>)>,
}

impl Listing {
    fn read(path: String, dir: &Path, insensitive: bool) -> Option<Self> {
        if !dir.is_dir() {
            return None;
        }
        let top = list_folders(dir);
        let games = find(&top, "games", insensitive).map(|name| {
            let sub = list_folders(&dir.join(name));
            (name.to_owned(), sub)
        });
        Some(Self {
            path,
            insensitive,
            top,
            games,
        })
    }

    /// `<storage>/<folder>` then `<storage>/games/<folder>`, when they
    /// exist.
    fn candidates(&self, folder: &str) -> impl Iterator<Item = String> + '_ {
        let direct =
            find(&self.top, folder, self.insensitive).map(|name| format!("{}/{name}", self.path));
        let in_games = self.games.as_ref().and_then(|(games, sub)| {
            find(sub, folder, self.insensitive).map(|name| format!("{}/{games}/{name}", self.path))
        });
        direct.into_iter().chain(in_games)
    }
}

/// The entry of `names` that is `name` (exactly, else without case on a
/// case-insensitive file system).
fn find<'a>(names: &'a [String], name: &str, insensitive: bool) -> Option<&'a str> {
    names
        .iter()
        .find(|n| *n == name)
        .or_else(|| {
            insensitive
                .then(|| names.iter().find(|n| n.eq_ignore_ascii_case(name)))
                .flatten()
        })
        .map(String::as_str)
}

/// The merged USB drives of a mount table (`choices`, or this session).
/// Main's root drive ([`main_root_usb`]) whatever the choices.
/// `main_root`: [`main_root_usb`], read once by the caller.
fn merged_usb_with(
    layout: &Layout,
    choices: &Choices,
    mounts_text: &str,
    main_root: Option<&str>,
) -> Vec<UsbMount> {
    usb_mounts(mounts_text)
        .into_iter()
        .filter(|usb| {
            main_root == Some(usb.mount_point.as_str())
                || match drive_id(layout, &usb.source) {
                    Some(id) => choices.get(&id) == Some(Choice::Merge),
                    None => is_merged_for_session(&usb.source),
                }
        })
        .collect()
}

/// The network shares' mount points Main looks in.
const SHARE_MOUNT_POINTS: [&str; 2] = ["/media/network", "/media/fat/cifs"];

/// The merged storages mounted now, as `mount point<TAB>source` keys: the
/// merged USB drives, and what is mounted on the shares' mount points.
/// The lists are reloaded when they change ([`loaded_keys`]).
pub fn merged_keys(layout: &Layout, choices: &Choices, mounts_text: &str) -> Vec<String> {
    let main_root = main_root_usb(layout, mounts_text);
    merged_keys_with(layout, choices, mounts_text, main_root.as_deref())
}

/// [`merged_keys`] with Main's root drive already known.
fn merged_keys_with(
    layout: &Layout,
    choices: &Choices,
    mounts_text: &str,
    main_root: Option<&str>,
) -> Vec<String> {
    let entries = mounts::parse_mounts(mounts_text);
    let mut keys: Vec<String> = merged_usb_with(layout, choices, mounts_text, main_root)
        .iter()
        .map(|u| format!("{}\t{}", u.mount_point, u.source))
        .collect();
    keys.extend(
        entries
            .iter()
            .enumerate()
            .filter(|(i, m)| {
                SHARE_MOUNT_POINTS.contains(&m.mount_point.as_str())
                    && mounts::is_visible(&entries, *i)
            })
            .map(|(_, m)| format!("{}\t{}", m.mount_point, m.source)),
    );
    keys
}

/// What the systems were last loaded with: the merged storages' keys
/// ([`merged_keys`]) and the games folder names of every system with a
/// `<mister>` element (each system's, in `es_systems.cfg`'s order).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Loaded {
    pub keys: Vec<String>,
    pub folders: Vec<Vec<String>>,
}

static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

/// Records what the systems were loaded with (`SystemData::load_config`).
pub fn set_loaded(loaded: Loaded) {
    *LOADED.lock().unwrap_or_else(PoisonError::into_inner) = Some(loaded);
}

/// What the systems were last loaded with, in MiSTer mode.
pub fn loaded() -> Option<Loaded> {
    LOADED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Replaces the keys of [`loaded`] (a reload is on its way).
pub fn set_loaded_keys(keys: Vec<String>) {
    if let Some(l) = LOADED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
    {
        l.keys = keys;
    }
}

/// The merged storages at one time (see the module docs), to find the
/// systems' folders in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Storages {
    listings: Vec<Listing>,
    /// `/media/fat`, as `<path>` is compared with its candidates.
    fat: String,
    /// [`merged_keys`] at the time of the scan.
    keys: Vec<String>,
    /// Main's root when it is a USB drive ([`main_root_usb`]), as the
    /// storages are listed.
    main_root: Option<String>,
}

impl Storages {
    /// Lists the merged storages now: the USB drives `choices` (or this
    /// session) merged, then `/media/network` and `/media/fat/cifs` when
    /// they are folders.
    pub fn scan(layout: &Layout, choices: &Choices) -> Self {
        let text = layout.read_mounts();
        let entries = mounts::parse_mounts(&text);
        let main_root = main_root_usb(layout, &text);
        let mut listings = Vec::new();
        for usb in merged_usb_with(layout, choices, &text, main_root.as_deref()) {
            let insensitive = case_insensitive(&usb.fs_type);
            listings.extend(Listing::read(
                path_text(&layout.map(&usb.mount_point)),
                &layout.map(&usb.mount_point),
                insensitive,
            ));
        }
        for real in SHARE_MOUNT_POINTS {
            let dir = layout.map(real);
            let insensitive = case_insensitive(&fs_type_of(&entries, real));
            listings.extend(Listing::read(path_text(&dir), &dir, insensitive));
        }
        Self {
            listings,
            fat: path_text(&layout.fat),
            keys: merged_keys_with(layout, choices, &text, main_root.as_deref()),
            main_root: main_root.map(|r| path_text(&layout.map(&r))),
        }
    }

    /// Main's root drive when Main's storage is USB (its mount point, as
    /// the storages are listed), else `None` (the SD card): where Main's
    /// Cores menu and favorites are (`getRootDir()`).
    #[must_use]
    pub fn main_root(&self) -> Option<&str> {
        self.main_root.as_deref()
    }

    /// The SD card's folder (`/media/fat`), as the storages are listed.
    #[must_use]
    pub fn fat(&self) -> &str {
        &self.fat
    }

    /// The merged storages' keys ([`merged_keys`]) at the time of the scan.
    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    /// Whether no storage is merged (systems keep their `<path>` alone).
    pub fn is_empty(&self) -> bool {
        self.listings.is_empty()
    }

    /// The folders of a system whose `<path>` is `start_path` (expanded,
    /// generic) and whose games folder names are `folders`, in Main's
    /// order (see the module docs), `start_path` included; empty when the
    /// system has only `start_path`.
    pub fn roots_for(&self, start_path: &str, folders: &[String]) -> Vec<String> {
        if self.listings.is_empty() || folders.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<String> = Vec::new();
        let push = |out: &mut Vec<String>, p: String| {
            if !out.contains(&p) {
                out.push(p);
            }
        };
        let mut primary_placed = false;
        for folder in folders {
            for listing in &self.listings {
                for candidate in listing.candidates(folder) {
                    if candidate != start_path {
                        push(&mut out, candidate);
                    }
                }
            }
            // the SD card's place: `<path>` when it is Main's folder
            for candidate in [
                format!("{}/{folder}", self.fat),
                format!("{}/games/{folder}", self.fat),
            ] {
                if !primary_placed && candidate.eq_ignore_ascii_case(start_path) {
                    push(&mut out, start_path.to_owned());
                    primary_placed = true;
                }
            }
        }
        if !primary_placed {
            push(&mut out, start_path.to_owned());
        }
        if out.len() <= 1 {
            return Vec::new();
        }
        out
    }
}

/// The folders of a system ([`Storages::roots_for`]'s `roots`, empty for
/// `start_path` alone) with the folders beside `start_path` that have one
/// of the names `aliases` and exist (`<mister alias=...>`), last. One
/// `stat` per alias.
#[must_use]
pub fn with_aliases(mut roots: Vec<String>, start_path: &str, aliases: &[String]) -> Vec<String> {
    let Some((parent, own)) = start_path.trim_end_matches('/').rsplit_once('/') else {
        return roots;
    };
    for alias in aliases.iter().filter(|a| !a.eq_ignore_ascii_case(own)) {
        let folder = format!("{parent}/{alias}");
        if roots.contains(&folder) || !Path::new(&folder).is_dir() {
            continue;
        }
        if roots.is_empty() {
            roots.push(start_path.to_owned());
        }
        roots.push(folder);
    }
    roots
}

fn path_text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Whether the drive mounted on `mount_dir` has a games folder of MiSTer's
/// layout: `games`, or one of `folders`, at its top (the names compared
/// without case: `usbmount`'s file systems mostly ignore it).
pub fn has_games_folder(mount_dir: &Path, folders: &[String]) -> bool {
    list_folders(mount_dir).iter().any(|name| {
        name.eq_ignore_ascii_case("games") || folders.iter().any(|f| f.eq_ignore_ascii_case(name))
    })
}

/// Whether `path` is `root` or inside it.
pub fn is_within(path: &str, root: &str) -> bool {
    path.strip_prefix(root)
        .is_some_and(|r| r.is_empty() || r.starts_with('/') || root.ends_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_are_listed_beside_the_path_when_they_exist() {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().to_str().unwrap();
        let start = format!("{base}/Apple-Lisa");
        let lisa = format!("{base}/LISA");
        let aliases = ["LISA".to_owned()];
        assert!(with_aliases(Vec::new(), &start, &aliases).is_empty());
        mkdir(Path::new(&lisa));
        assert!(with_aliases(Vec::new(), &start, &[]).is_empty());
        // (the path itself may not exist)
        assert_eq!(
            with_aliases(Vec::new(), &start, &aliases),
            [start.clone(), lisa.clone()]
        );
        let usb = "/media/usb0/games/LISA".to_owned();
        assert_eq!(
            with_aliases(vec![usb.clone(), start.clone()], &start, &aliases),
            [usb, start.clone(), lisa.clone()]
        );
        // its own name, or a folder already there
        assert!(with_aliases(Vec::new(), &lisa, &["lisa".to_owned()]).is_empty());
        let both = vec![start.clone(), lisa];
        assert_eq!(with_aliases(both.clone(), &start, &aliases), both);
    }

    fn mkdir(p: &Path) {
        fs::create_dir_all(p).unwrap();
    }

    /// A fake MiSTer: SD card, two USB drives (`sda1` merged, `sdb1` not),
    /// a CIFS share.
    fn fake() -> (tempfile::TempDir, Layout) {
        let t = tempfile::tempdir().unwrap();
        let l = Layout::under(t.path());
        mkdir(&l.proc_dir.join("self"));
        fs::write(
            l.proc_dir.join("self/mounts"),
            "/dev/mmcblk0p1 /media/fat exfat rw 0 0\n\
             /dev/sda1 /media/usb0 exfat rw 0 0\n\
             /dev/sdb1 /media/usb1 vfat rw 0 0\n\
             //nas/games /media/fat/cifs cifs rw 0 0\n",
        )
        .unwrap();
        mkdir(&l.root.join("dev"));
        for (dev, serial) in [("sda1", 0x1111_2222u32), ("sdb1", 0x3333_4444)] {
            let mut b = vec![0u8; 4096];
            b[3..11].copy_from_slice(b"EXFAT   ");
            b[100..104].copy_from_slice(&serial.to_le_bytes());
            fs::write(l.root.join("dev").join(dev), b).unwrap();
        }
        (t, l)
    }

    fn merged() -> Choices {
        Choices::parse("merge 1111-2222\nignore 3333-4444\n")
    }

    #[test]
    fn choices_round_trip() {
        let c = Choices::parse("# x\nmerge A-B\n\nignore  C \nbogus D\nmerge\n");
        assert_eq!(c.get("A-B"), Some(Choice::Merge));
        assert_eq!(c.get("C"), Some(Choice::Ignore));
        assert_eq!(c.get("D"), None);
        assert_eq!(Choices::parse(&c.to_text()), c);

        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("sub/game_drives.cfg");
        let p = p.to_str().unwrap();
        assert_eq!(Choices::load_from(p), Choices::default());
        let mut c = Choices::default();
        c.set("1234-5678", Choice::Merge);
        c.set("1234-5678", Choice::Ignore);
        c.save_to(p).unwrap();
        assert_eq!(Choices::load_from(p).get("1234-5678"), Some(Choice::Ignore));
    }

    #[test]
    fn usb_mounts_and_ids() {
        let (_t, l) = fake();
        let usb = usb_mounts(&l.read_mounts());
        assert_eq!(usb.iter().map(|u| u.index).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(drive_id(&l, "/dev/sda1").as_deref(), Some("1111-2222"));
        assert_eq!(drive_id(&l, "/dev/missing"), None);
        assert_eq!(drive_id(&l, "//nas/x"), None);
        assert_eq!(usb_index("/media/usb12"), Some(12));
        assert_eq!(usb_index("/media/usb"), None);
        assert_eq!(usb_index("/media/usbx"), None);
    }

    #[test]
    fn union_in_mains_order() {
        let (_t, l) = fake();
        let fat = path_text(&l.fat);
        let usb0 = path_text(&l.media.join("usb0"));
        mkdir(&l.media.join("usb0/games/NES"));
        mkdir(&l.media.join("usb0/NES"));
        mkdir(&l.media.join("usb0/games/snes")); // exFAT: any case
        mkdir(&l.media.join("usb1/games/NES")); // ignored drive
        mkdir(&l.fat.join("cifs/games/NES"));
        mkdir(&l.fat.join("games/NES"));
        fs::write(l.media.join("usb0/games/GBA"), b"").unwrap(); // a file

        let s = Storages::scan(&l, &merged());
        assert_eq!(
            s.keys(),
            ["/media/usb0\t/dev/sda1", "/media/fat/cifs\t//nas/games"]
        );
        let nes = s.roots_for(&format!("{fat}/games/NES"), &["NES".into()]);
        assert_eq!(
            nes,
            [
                format!("{usb0}/NES"),
                format!("{usb0}/games/NES"),
                format!("{fat}/cifs/games/NES"),
                format!("{fat}/games/NES"),
            ]
        );
        // the folder as named on the drive
        assert_eq!(
            s.roots_for(&format!("{fat}/games/SNES"), &["SNES".into()])[0],
            format!("{usb0}/games/snes")
        );
        // nowhere else: the system keeps its <path> alone
        assert!(
            s.roots_for(&format!("{fat}/games/GBA"), &["GBA".into()])
                .is_empty()
        );
        // no folder names: no union
        assert!(s.roots_for(&format!("{fat}/games/NES"), &[]).is_empty());
        // a <path> elsewhere comes last
        assert_eq!(
            s.roots_for("/roms/nes", &["NES".into()]).last().unwrap(),
            "/roms/nes"
        );
        // several names: each name's storages in order
        mkdir(&l.media.join("usb0/games/FDS"));
        let s = Storages::scan(&l, &merged());
        let r = s.roots_for(&format!("{fat}/games/NES"), &["NES".into(), "FDS".into()]);
        assert_eq!(r[3], format!("{fat}/games/NES"));
        assert_eq!(r[4], format!("{usb0}/games/FDS"));
    }

    #[test]
    fn session_merges_and_no_storage() {
        // the session merges are process-wide
        let _lock = crate::core::test_lock::lock();
        let (_t, l) = fake();
        mkdir(&l.media.join("usb1/games/NES"));
        let fat = path_text(&l.fat);
        // sdb1 ignored for good: not merged even for the session
        merge_for_session("/dev/sdb1");
        let s = Storages::scan(&l, &merged());
        assert_eq!(
            s.roots_for(&format!("{fat}/games/NES"), &["NES".into()]),
            Vec::<String>::new()
        );
        forget_unmounted(&[]);
        assert!(!is_merged_for_session("/dev/sdb1"));
        // a drive without an id: merged for the session
        fs::write(l.root.join("dev/sdb1"), vec![0u8; 4096]).unwrap();
        merge_for_session("/dev/sdb1");
        let s = Storages::scan(&l, &Choices::default());
        assert_eq!(
            s.roots_for(&format!("{fat}/games/NES"), &["NES".into()])
                .len(),
            2
        );
        forget_unmounted(&[]);
        assert!(Storages::default().is_empty());
    }

    #[test]
    fn mains_usb_root_is_always_merged() {
        let (_t, l) = fake();
        let fat = path_text(&l.fat);
        let usb1 = path_text(&l.media.join("usb1"));
        mkdir(&l.media.join("usb1/games/NES"));
        let text = l.read_mounts();
        // device.bin absent or 0: no USB root
        assert_eq!(main_root_usb(&l, &text), None);
        mkdir(&l.fat.join("config"));
        fs::write(l.fat.join("config/device.bin"), 0i32.to_le_bytes()).unwrap();
        assert_eq!(main_root_usb(&l, &text), None);
        // Main's storage on USB: the first of usb0..3 not ext2/3/4
        fs::write(l.fat.join("config/device.bin"), 1i32.to_le_bytes()).unwrap();
        assert_eq!(main_root_usb(&l, &text).as_deref(), Some("/media/usb0"));
        let ext = "/dev/sda1 /media/usb0 ext4 rw 0 0\n/dev/sdb1 /media/usb1 vfat rw 0 0\n";
        assert_eq!(main_root_usb(&l, ext).as_deref(), Some("/media/usb1"));
        let far = "/dev/sdb1 /media/usb4 vfat rw 0 0\n";
        assert_eq!(main_root_usb(&l, far), None);
        // both drives ignored for good: usb1 (sdb1) is merged anyway as
        // Main's root
        fs::write(l.proc_dir.join("self/mounts"), ext).unwrap();
        let s = Storages::scan(&l, &Choices::parse("ignore 1111-2222\nignore 3333-4444"));
        assert_eq!(s.keys(), ["/media/usb1\t/dev/sdb1"]);
        // where Main's Cores menu and favorites are
        assert_eq!(s.main_root(), Some(usb1.as_str()));
        assert_eq!(s.fat(), fat);
        assert_eq!(
            s.roots_for(&format!("{fat}/games/NES"), &["NES".into()]),
            [format!("{usb1}/games/NES"), format!("{fat}/games/NES")]
        );
    }

    #[test]
    fn eject_forgets_the_merge() {
        let _lock = crate::core::test_lock::lock();
        let (_t, l) = fake();
        let home = tempfile::tempdir().unwrap();
        crate::core::utils::file_system_util::set_home_path(home.path().to_str().unwrap());
        remember("1111-2222", Choice::Merge).unwrap();
        remember("3333-4444", Choice::Ignore).unwrap();
        assert!(forget_merge(&l, "/dev/sda1").unwrap());
        assert_eq!(Choices::load().get("1111-2222"), None);
        // an ignored drive stays ignored
        assert!(!forget_merge(&l, "/dev/sdb1").unwrap());
        assert_eq!(Choices::load().get("3333-4444"), Some(Choice::Ignore));
        // a drive merged for the session only
        fs::write(l.root.join("dev/sdb1"), vec![0u8; 4096]).unwrap();
        merge_for_session("/dev/sdb1");
        assert!(forget_merge(&l, "/dev/sdb1").unwrap());
        assert!(!is_merged_for_session("/dev/sdb1"));
        crate::core::utils::file_system_util::set_home_path("");
    }

    #[test]
    fn games_folder_layouts() {
        let t = tempfile::tempdir().unwrap();
        assert!(!has_games_folder(t.path(), &["NES".into()]));
        mkdir(&t.path().join("Nes"));
        assert!(has_games_folder(t.path(), &["NES".into()]));
        let u = tempfile::tempdir().unwrap();
        mkdir(&u.path().join("GAMES"));
        assert!(has_games_folder(u.path(), &[]));
        assert!(is_within("/a/b", "/a"));
        assert!(is_within("/a", "/a"));
        assert!(!is_within("/ab", "/a"));
    }
}
