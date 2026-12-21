//! MiSTerStation addition (not in ES nor Batocera): the library index, a
//! cache of each system's folder scan and gamelist reading
//! (`SystemData::populate`), owner's decision of 2026-12-14 (lever 8 of
//! the start-up study, `docs/research/startup-large-library.md`). Design
//! and measurements: `docs/porting/library-index.md`.
//!
//! * **A cache only.** Without an index, or with one that does not match
//!   the files, a system is scanned and its gamelist read as before: the
//!   scan stays the reference. A valid index gives the tree the scan would
//!   give, metadata and changed flags included, the log lines it would
//!   write and its effects on the process-wide caches.
//! * **Validity by construction.** The index of a system is made by
//!   running the same `populate` with its inputs recorded
//!   (`core::utils::input_deps`): every folder listing (count and hash of
//!   the entries), every `stat`-like answer, every file read (size and
//!   modification time, compared for equality: no ordering, no clock),
//!   every setting read, the gamelist recovery entries, the arcade
//!   databases; plus the program (version, commit, the binary's size and
//!   time), the home folder, the reporting level, and the system's own
//!   `es_systems.cfg` entry. At start, the index is used only if every one
//!   of them gives the same answer again.
//! * **Built in the background**: a system loaded by its scan (index
//!   missing or stale), or whose files MiSTerStation itself changed (a
//!   gamelist saved, a recovery entry, a game deleted), is queued; one
//!   thread at the lowest priority (`nice` 19) builds the queued systems
//!   one at a time, writes each file atomically, and ends when the queue
//!   is empty (nothing runs while idle). It waits while a game runs.
//! * **Robust**: a file is checked (magic, format, length, CRC-32) before
//!   it is read, and every read is bounds-checked: a damaged, truncated or
//!   foreign file is ignored (the system is scanned) and rebuilt.
//!
//! One file per system: `~/.emulationstation/cache/library/<name>.idx`.

mod codec;
#[cfg(test)]
mod tests;

pub(crate) use codec::{Reader, Writer};

use std::cell::Cell;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use crate::app::file_data::{FileData, FileDataRef, FileType};
use crate::app::meta_data::MetaDataList;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::{SystemData, SystemDataRef, SystemNode};
use crate::core::log::{self as es_log, LogLevel};
use crate::core::resources::resource_manager;
use crate::core::settings;
use crate::core::utils::file_system_util;
use crate::core::utils::input_deps::{self, Dep, Effect, FileSig, FsQuery, SettingGetter};

/// The first bytes of an index file.
const MAGIC: [u8; 8] = *b"MSLIBIX\x01";
/// The version of the payload's layout.
const FORMAT: u64 = 1;
/// The largest index file read (pugixml's bound for a gamelist).
const MAX_FILE_SIZE: u64 = crate::core::utils::pugixml::MAX_FILE_SIZE;
/// The deepest folder nesting stored (deeper: no index for the system).
const MAX_DEPTH: usize = 256;

/// [`Dep::Custom`]: whether the system has gamelist recovery entries
/// (key: the system's name, value `"1"` / `"0"`).
const DEP_RECOVERY: u8 = 1;
/// [`Dep::Custom`]: an arcade database (key: the resource, value: its
/// path, a line break and its signature).
const DEP_RESOURCE: u8 = 2;
/// [`Dep::Custom`]: the scan read the content of game files (multi-game
/// zips, arcade MRAs: key the system's name, value `"1"`). Always valid:
/// such content is read again by UPDATE GAMELISTS, or when a folder the
/// scan listed changes (Degauss's rebuild semantics); its use is to give
/// the system an index even without a gamelist.
const DEP_CONTENT: u8 = 3;
/// [`Effect::Custom`]: the gamelist size the recovery entries of a
/// folder are for (key: the folder, value: the size).
const EFFECT_RECOVERY_SIZE: u8 = 1;

/// The arcade databases the names of an arcade or Neo Geo system's files
/// come from (`mame_names`, read once per process, so recorded by name).
const ARCADE_RESOURCES: [&str; 5] = [
    ":/mamenames.xml",
    ":/mamebioses.xml",
    ":/mamedevices.xml",
    ":/arcaderoms.xml",
    ":/gamesdb.xml",
];

// Switch ------------------------------------------------------------------

/// In test builds the index is off unless a test turns it on (the
/// background builder never runs there: see [`run_queued_now`]).
#[cfg(test)]
static TEST_ENABLED: AtomicBool = AtomicBool::new(false);

/// Whether the library index is used and built: the `LibraryIndex`
/// setting (on by default, no menu).
#[must_use]
pub fn enabled() -> bool {
    #[cfg(test)]
    if !TEST_ENABLED.load(Ordering::Relaxed) {
        return false;
    }
    settings::get_bool("LibraryIndex")
}

thread_local! {
    /// Set while this thread builds an index: the gamelist code leaves the
    /// process-wide state alone (no wait for the UI's writes, no packing,
    /// recovery sizes recorded instead of set).
    static BUILDING: Cell<bool> = const { Cell::new(false) };
}

/// Whether this thread builds an index (see [`BUILDING`]).
#[must_use]
pub fn building() -> bool {
    BUILDING.with(Cell::get)
}

// Files -------------------------------------------------------------------

/// The folder of the index files.
#[must_use]
pub fn folder() -> String {
    crate::core::paths::user_es() + "/cache/library"
}

/// The file name of `system`'s index: lowercase letters, digits, `-` and
/// `_` kept, any other byte as `%XX` (FAT and exFAT ignore the case and
/// refuse some characters).
fn file_name(system: &str) -> String {
    let mut name = String::with_capacity(system.len() + 4);
    for b in system.bytes() {
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_' {
            name.push(char::from(b));
        } else {
            let _ = write!(name, "%{b:02X}");
        }
    }
    name + ".idx"
}

/// The index file of `system`.
#[must_use]
pub fn path_of(system: &str) -> String {
    folder() + "/" + &file_name(system)
}

// Stamps ------------------------------------------------------------------

/// What the program and the process an index is valid for are: the
/// version and commit, the binary's size and modification time (any new
/// build), the home folder, the installation kind and the reporting level
/// (the log lines kept depend on it).
fn program_stamp() -> String {
    static PROGRAM: OnceLock<String> = OnceLock::new();
    let program = PROGRAM.get_or_init(|| {
        let exe = std::env::current_exe()
            .ok()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| FileSig::of(&m))
            .map_or_else(String::new, |s| {
                format!("{}:{}.{}", s.size, s.mtime, s.mtime_nsec)
            });
        format!(
            "{} {} {exe}",
            crate::app::emulation_station::MISTERSTATION_VERSION_STRING,
            FORMAT
        )
    });
    format!(
        "{program} home={} batocera={} log={}",
        file_system_util::get_home_path(),
        crate::core::installation::is_batocera(),
        es_log::get_reporting_level() as u8
    )
}

// Recording (called from the code a build runs) -----------------------------

/// Records whether `system` has gamelist recovery entries (the gamelist
/// reading replays them).
pub(crate) fn note_recovery(system: &str, present: bool) {
    if input_deps::recording() {
        input_deps::note(Dep::Custom {
            kind: DEP_RECOVERY,
            key: system.to_owned(),
            value: if present { "1" } else { "0" }.to_owned(),
        });
    }
}

/// Records the gamelist size the recovery entries of the folder `dir`
/// are for, which the gamelist reading sets.
pub(crate) fn note_recovery_size(dir: &str, size: u64) {
    input_deps::note_effect(Effect::Custom {
        kind: EFFECT_RECOVERY_SIZE,
        key: dir.to_owned(),
        value: size.to_string(),
    });
}

/// The path and signature of the resource `name`, as [`DEP_RESOURCE`]
/// stores them.
fn resource_state(name: &str) -> String {
    let path = resource_manager::get_resource_path(name);
    let sig = FileSig::of_path(&path).map_or_else(
        || "-".to_owned(),
        |s| format!("{}:{}.{}", s.size, s.mtime, s.mtime_nsec),
    );
    format!("{path}\n{sig}")
}

// Stale systems -------------------------------------------------------------

/// The systems the current loading scanned because their index was
/// missing or stale (filled by the loader's workers).
static STALE: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why an index was not used (logged at debug level).
fn stale(system: &str, why: &str) {
    log::debug!("Library index: \"{system}\" scanned ({why})");
    let mut stale = lock(&STALE);
    if !stale.iter().any(|s| s == system) {
        stale.push(system.to_owned());
    }
}

/// MiSTerStation: the scan of `system` read the content of game files
/// (a zip's central directory, an MRA), which only the index saves at the
/// next start: while an index is built it is recorded (the system then
/// gets one, gamelist or not); otherwise the system is queued for a build
/// (a system without a gamelist is not otherwise). Called once per scan.
pub(crate) fn note_content_read(system: &str) {
    if input_deps::recording() {
        input_deps::note(Dep::Custom {
            kind: DEP_CONTENT,
            key: system.to_owned(),
            value: "1".to_owned(),
        });
    } else if enabled() && !building() {
        stale(system, "game files read");
    }
}

// Loading -------------------------------------------------------------------

/// The bytes of the index file at `path` (one open, at most
/// [`MAX_FILE_SIZE`]); `None` when there is none or it cannot be read.
fn read_index(path: &str) -> Option<Vec<u8>> {
    use std::io::Read;

    let mut file = std::fs::File::open(path).ok()?;
    let len = file
        .metadata()
        .ok()
        .filter(std::fs::Metadata::is_file)?
        .len();
    if len > MAX_FILE_SIZE {
        return None;
    }
    let mut bytes = Vec::with_capacity(usize::try_from(len).ok()?);
    file.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The index file `bytes` checked (magic, length, CRC): its payload.
fn payload(bytes: &[u8]) -> Option<&[u8]> {
    let header = bytes.get(..16)?;
    if header[..8] != MAGIC {
        return None;
    }
    let len = u32::from_le_bytes(header[8..12].try_into().ok()?) as usize;
    let crc = u32::from_le_bytes(header[12..16].try_into().ok()?);
    let payload = bytes.get(16..)?;
    (payload.len() == len && crc32fast::hash(payload) == crc).then_some(payload)
}

/// MiSTerStation (library index): fills `root`, the root folder of
/// `system` (just created by `loadSystem`), from the system's index when
/// it is valid: the tree, the log lines and the effects of `populate`,
/// whose result is returned. `None` (nothing changed) when there is no
/// valid index: the caller scans, and the system is queued for a build.
pub(crate) fn load(system: &SystemDataRef, root: &FileDataRef) -> Option<bool> {
    if !enabled() {
        return None;
    }
    let name = system.get_name();
    // UPDATE GAMELISTS: the gamelists are packed while read (a scan
    // always), then indexed again
    if crate::app::gamelist::packing() {
        stale(name, "UPDATE GAMELISTS");
        return None;
    }
    // (as the gamelist reading: a write of this system's gamelist lands
    // first, then the files are compared)
    crate::app::gamelist::wait_for_system_gamelist_writes(system);

    let Some(bytes) = read_index(&path_of(name)) else {
        // a system without a gamelist has no index: the scan reads its
        // folders, which the index would read again, and the index file
        // would be one more read (the gamelist's path is the one the scan
        // asks for next, with the same `exists`)
        if file_system_util::exists(&system.get_gamelist_path(false)) {
            stale(name, "no index");
        }
        return None;
    };
    let Some(payload) = payload(&bytes) else {
        stale(name, "damaged index");
        return None;
    };
    let mut r = Reader::new(payload);
    match check_header(&mut r, system) {
        Ok(()) => {}
        Err(why) => {
            stale(name, why);
            return None;
        }
    }
    let Some(deps) = read_deps(&mut r) else {
        stale(name, "damaged index");
        return None;
    };
    if let Some(why) = changed_input(&deps) {
        stale(name, &why);
        return None;
    }
    let Some(index) = read_rest(&mut r) else {
        stale(name, "damaged index");
        return None;
    };
    if build_tree(&mut r, system, root).is_none() || !r.is_empty() {
        root.forget_children();
        stale(name, "damaged index");
        return None;
    }

    // what the scan did besides its tree
    for effect in &index.effects {
        replay_effect(effect);
    }
    for (level, message) in &index.logs {
        es_log::write_message_again(*level, message);
    }
    log::debug!("Library index: \"{name}\" loaded from its index");
    Some(index.populated)
}

/// Reads the payload's header: the format, the program and the system.
fn check_header(r: &mut Reader<'_>, system: &SystemData) -> Result<(), &'static str> {
    if r.num() != Some(FORMAT) {
        return Err("index of another format");
    }
    if r.str() != Some(program_stamp().as_str()) {
        return Err("index of another program, home or log level");
    }
    if r.str() != Some(system.get_name()) || r.str() != Some(system.index_key().as_str()) {
        return Err("es_systems.cfg entry changed");
    }
    Ok(())
}

/// What an index holds besides its inputs and its tree.
struct Rest {
    effects: Vec<Effect>,
    logs: Vec<(LogLevel, String)>,
    populated: bool,
}

fn read_deps(r: &mut Reader<'_>) -> Option<Vec<Dep>> {
    let count = r.len()?;
    let mut deps = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        deps.push(match r.u8()? {
            0 => Dep::Fs {
                query: FsQuery::from_u8(r.u8()?)?,
                path: r.str()?.to_owned(),
                answer: r.bool()?,
            },
            1 => Dep::Listing {
                path: r.str()?.to_owned(),
                count: r.u32()?,
                hash: r.num()?,
            },
            2 => Dep::DirContent {
                path: r.str()?.to_owned(),
                recursive: r.bool()?,
                count: r.u32()?,
                hash: r.num()?,
            },
            3 => Dep::Canonical {
                path: r.str()?.to_owned(),
                target: r.str()?.to_owned(),
            },
            4 => Dep::File {
                path: r.str()?.to_owned(),
                sig: if r.bool()? {
                    Some(FileSig {
                        size: r.num()?,
                        mtime: r.signed()?,
                        mtime_nsec: r.u32()?,
                    })
                } else {
                    None
                },
            },
            5 => Dep::Setting {
                getter: SettingGetter::from_u8(r.u8()?)?,
                name: r.str()?.to_owned(),
                arg: r.str()?.to_owned(),
                value: r.str()?.to_owned(),
            },
            6 => Dep::Custom {
                kind: r.u8()?,
                key: r.str()?.to_owned(),
                value: r.str()?.to_owned(),
            },
            _ => return None,
        });
    }
    Some(deps)
}

fn read_rest(r: &mut Reader<'_>) -> Option<Rest> {
    let count = r.len()?;
    let mut effects = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        effects.push(match r.u8()? {
            0 => Effect::ExistsCached {
                path: r.str()?.to_owned(),
                answer: r.bool()?,
            },
            1 => Effect::Warm {
                path: r.str()?.to_owned(),
            },
            2 => Effect::Custom {
                kind: r.u8()?,
                key: r.str()?.to_owned(),
                value: r.str()?.to_owned(),
            },
            _ => return None,
        });
    }
    let count = r.len()?;
    let mut logs = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let level = r.u8().filter(|&l| l <= LogLevel::Debug as u8)?;
        logs.push((LogLevel::from_u8(level), r.str()?.to_owned()));
    }
    Some(Rest {
        effects,
        logs,
        populated: r.bool()?,
    })
}

/// The first input of `deps` that gives another answer now (why the
/// index is stale), `None` when they all give the same one. The folder
/// listings, the dearest, are compared last.
fn changed_input(deps: &[Dep]) -> Option<String> {
    let listing = |d: &&Dep| matches!(d, Dep::Listing { .. } | Dep::DirContent { .. });
    deps.iter()
        .filter(|d| !listing(d))
        .chain(deps.iter().filter(listing))
        .find(|d| !still_valid(d))
        .map(|d| match d {
            Dep::Fs { path, .. }
            | Dep::Listing { path, .. }
            | Dep::DirContent { path, .. }
            | Dep::Canonical { path, .. }
            | Dep::File { path, .. } => format!("\"{path}\" changed"),
            Dep::Setting { name, .. } => format!("setting {name} changed"),
            Dep::Custom { key, .. } => format!("\"{key}\" changed"),
            Dep::Uncacheable => "not cacheable".to_owned(),
        })
}

/// Whether `dep` gives the same answer now.
fn still_valid(dep: &Dep) -> bool {
    match dep {
        Dep::Fs {
            query,
            path,
            answer,
        } => query.ask(path) == *answer,
        Dep::Listing { path, count, hash } => {
            file_system_util::listing_hash(&file_system_util::get_directory_files(path))
                == (*count, *hash)
        }
        Dep::DirContent {
            path,
            recursive,
            count,
            hash,
        } => {
            let content = file_system_util::get_dir_content(path, *recursive);
            input_deps::listing_hash(content.iter().map(|p| (p.as_str(), 0))) == (*count, *hash)
        }
        Dep::Canonical { path, target } => file_system_util::get_canonical_path(path) == *target,
        Dep::File { path, sig } => FileSig::of_path(path) == *sig,
        Dep::Setting {
            getter,
            name,
            arg,
            value,
        } => setting_value(*getter, name, arg) == *value,
        Dep::Custom { kind, key, value } => match *kind {
            DEP_RECOVERY => {
                let present = crate::app::gamelist::has_recovery_entries(key);
                value == if present { "1" } else { "0" }
            }
            DEP_RESOURCE => resource_state(key) == *value,
            DEP_CONTENT => true,
            _ => false,
        },
        Dep::Uncacheable => false,
    }
}

/// The value of a setting as [`Dep::Setting`] records it.
fn setting_value(getter: SettingGetter, name: &str, arg: &str) -> String {
    match getter {
        SettingGetter::Bool => settings::get_bool(name).to_string(),
        SettingGetter::Int => settings::get_int(name).to_string(),
        SettingGetter::Float => settings::get_float(name).to_bits().to_string(),
        SettingGetter::String => settings::get_string(name),
        SettingGetter::BoolOr => settings::get_bool_or(name, arg == "true").to_string(),
        SettingGetter::IntOr => settings::get_int_or(name, arg.parse().unwrap_or(0)).to_string(),
        SettingGetter::FloatOr => {
            settings::get_float_or(name, f32::from_bits(arg.parse().unwrap_or(0)))
                .to_bits()
                .to_string()
        }
        SettingGetter::StringOr => settings::get_string_or(name, arg),
        SettingGetter::BoolStored => format!("{:?}", settings::get_bool_stored(name)),
        SettingGetter::WithString => settings::with_string(name, |v| format!("{v:?}")),
    }
}

/// Does again what the scan did to process-wide state.
fn replay_effect(effect: &Effect) {
    match effect {
        Effect::ExistsCached { path, answer } => file_system_util::cache_exists(path, *answer),
        Effect::Warm { path } => {
            file_system_util::warm_directory_cache(path);
        }
        Effect::Custom { kind, key, value } => {
            if *kind == EFFECT_RECOVERY_SIZE
                && let Ok(size) = value.parse()
            {
                crate::app::gamelist::set_recovery_size_of_dir(key, size);
            }
        }
    }
}

/// The type of a node's flags (bits 0 and 1).
const NODE_TYPE: u8 = 0b11;
/// A node's flag: the scan listed it.
const NODE_LISTED: u8 = 1 << 2;
/// A node's flag: its path is its parent's, `/` and the name stored.
const NODE_RELATIVE: u8 = 1 << 3;

/// Builds `root`'s tree from the index (its metadata and its children).
fn build_tree(r: &mut Reader<'_>, system: &SystemDataRef, root: &FileDataRef) -> Option<()> {
    if r.str()? != root.get_path() {
        return None;
    }
    // (set once the whole tree is read: a damaged index leaves the root
    // as created)
    let root_metadata = MetaDataList::decode(r)?;
    let env = system.get_system_env_data().clone();
    // (folder, children left to read)
    let mut stack: Vec<(FileDataRef, usize)> = vec![(root.clone(), r.len()?)];
    while let Some((folder, left)) = stack.last_mut() {
        if *left == 0 {
            stack.pop();
            continue;
        }
        *left -= 1;
        let folder = folder.clone();
        let flags = r.u8()?;
        let r#type = match flags & NODE_TYPE {
            1 => FileType::Game,
            2 => FileType::Folder,
            3 => FileType::Placeholder,
            _ => return None,
        };
        let stored = r.str()?;
        let path = if flags & NODE_RELATIVE != 0 {
            if stored.is_empty() || stored.contains('/') {
                return None;
            }
            format!("{}/{stored}", folder.get_path())
        } else {
            stored.to_owned()
        };
        let metadata = MetaDataList::decode(r)?;
        let file = FileData::from_index(
            r#type,
            &path,
            &env,
            system,
            metadata,
            flags & NODE_LISTED != 0,
        );
        folder.add_child(&file);
        if r#type == FileType::Folder {
            if stack.len() >= MAX_DEPTH {
                return None;
            }
            let count = r.len()?;
            stack.push((file, count));
        }
    }
    *root.metadata.borrow_mut() = root_metadata;
    Some(())
}

// Building ------------------------------------------------------------------

/// The index file of the system of `node`, made by running its loading's
/// scan and gamelist reading with every input recorded; `None` when the
/// system is not one `loadConfig` loads, or its result cannot be reused.
pub(crate) fn build(node: &SystemNode) -> Option<Vec<u8>> {
    let stamp = program_stamp();
    // (the system's creation logs nothing a reuse would write again:
    // `loadSystem` logs it before the index is read)
    let (system, _) = es_log::capture_messages(|| SystemData::unpopulated_for_index(node));
    let system = system?;
    let root = system.get_root_folder().clone();

    BUILDING.with(|b| b.set(true));
    let ((populated, logs), recorded) = input_deps::record(|| {
        let result = es_log::capture_messages(|| system.populate_for_index());
        // the arcade databases (read once per process, so maybe not by
        // this system's reading)
        if system.has_platform_id(PlatformId::Arcade) || system.has_platform_id(PlatformId::Neogeo)
        {
            for resource in ARCADE_RESOURCES {
                input_deps::note(Dep::Custom {
                    kind: DEP_RESOURCE,
                    key: resource.to_owned(),
                    value: resource_state(resource),
                });
            }
        }
        result
    });
    BUILDING.with(|b| b.set(false));
    // no index without a gamelist read: what the index saves is its parse
    // (the folders are listed again to check it), and a file more to read;
    // or the reading of game files' content (see `note_content_read`)
    let saves_reads = |d: &Dep| match d {
        Dep::File { path, sig: Some(_) } => path.ends_with("/gamelist.xml"),
        Dep::Custom { kind, .. } => *kind == DEP_CONTENT,
        _ => false,
    };
    if recorded.deps.contains(&Dep::Uncacheable) || !recorded.deps.iter().any(saves_reads) {
        return None;
    }

    let mut w = Writer::default();
    w.num(FORMAT);
    w.str(&stamp);
    w.str(system.get_name());
    w.str(&system.index_key());
    write_deps(&mut w, &recorded.deps);
    write_effects(&mut w, &recorded.effects);
    w.num(logs.len() as u64);
    for (level, message) in &logs {
        w.u8(*level as u8);
        w.str(message);
    }
    w.u8(u8::from(populated));
    w.str(root.get_path());
    root.metadata.borrow().encode(&mut w);
    write_children(&mut w, &root, 0)?;
    drop(system);

    let payload = w.buf;
    let len = u32::try_from(payload.len()).ok()?;
    if u64::from(len) + 16 > MAX_FILE_SIZE {
        return None;
    }
    let mut file = Vec::with_capacity(payload.len() + 16);
    file.extend_from_slice(&MAGIC);
    file.extend_from_slice(&len.to_le_bytes());
    file.extend_from_slice(&crc32fast::hash(&payload).to_le_bytes());
    file.extend_from_slice(&payload);
    Some(file)
}

fn write_deps(w: &mut Writer, deps: &[Dep]) {
    w.num(deps.len() as u64);
    for dep in deps {
        match dep {
            Dep::Fs {
                query,
                path,
                answer,
            } => {
                w.u8(0);
                w.u8(*query as u8);
                w.str(path);
                w.u8(u8::from(*answer));
            }
            Dep::Listing { path, count, hash } => {
                w.u8(1);
                w.str(path);
                w.num(u64::from(*count));
                w.num(*hash);
            }
            Dep::DirContent {
                path,
                recursive,
                count,
                hash,
            } => {
                w.u8(2);
                w.str(path);
                w.u8(u8::from(*recursive));
                w.num(u64::from(*count));
                w.num(*hash);
            }
            Dep::Canonical { path, target } => {
                w.u8(3);
                w.str(path);
                w.str(target);
            }
            Dep::File { path, sig } => {
                w.u8(4);
                w.str(path);
                w.u8(u8::from(sig.is_some()));
                if let Some(sig) = sig {
                    w.num(sig.size);
                    w.signed(sig.mtime);
                    w.num(u64::from(sig.mtime_nsec));
                }
            }
            Dep::Setting {
                getter,
                name,
                arg,
                value,
            } => {
                w.u8(5);
                w.u8(*getter as u8);
                w.str(name);
                w.str(arg);
                w.str(value);
            }
            Dep::Custom { kind, key, value } => {
                w.u8(6);
                w.u8(*kind);
                w.str(key);
                w.str(value);
            }
            // (never written: such a system has no index)
            Dep::Uncacheable => {}
        }
    }
}

fn write_effects(w: &mut Writer, effects: &[Effect]) {
    w.num(effects.len() as u64);
    for effect in effects {
        match effect {
            Effect::ExistsCached { path, answer } => {
                w.u8(0);
                w.str(path);
                w.u8(u8::from(*answer));
            }
            Effect::Warm { path } => {
                w.u8(1);
                w.str(path);
            }
            Effect::Custom { kind, key, value } => {
                w.u8(2);
                w.u8(*kind);
                w.str(key);
                w.str(value);
            }
        }
    }
}

/// Writes the children of `folder`, depth first; `None` past
/// [`MAX_DEPTH`].
fn write_children(w: &mut Writer, folder: &FileData, depth: usize) -> Option<()> {
    if depth >= MAX_DEPTH {
        return None;
    }
    let children = folder.get_children();
    w.num(children.len() as u64);
    for child in children.iter() {
        let r#type = child.get_type();
        let path = child.get_path();
        let name = path
            .strip_prefix(folder.get_path())
            .and_then(|rest| rest.strip_prefix('/'))
            .filter(|name| !name.is_empty() && !name.contains('/'));
        let mut flags = r#type as u8;
        if child.is_listed() {
            flags |= NODE_LISTED;
        }
        if name.is_some() {
            flags |= NODE_RELATIVE;
        }
        w.u8(flags);
        w.str(name.unwrap_or(path));
        child.metadata.borrow().encode(w);
        if r#type == FileType::Folder {
            write_children(w, child, depth + 1)?;
        }
    }
    Some(())
}

// The builder -----------------------------------------------------------------

/// The background builder's state.
struct Builder {
    /// The `<system>` entries of the last loading, in file order.
    nodes: Vec<SystemNode>,
    /// The systems to build, in order, each once.
    queue: Vec<String>,
    /// A builder thread runs.
    running: bool,
    /// A game runs: no build starts.
    paused: bool,
    /// The files of systems no longer configured are to be removed.
    clean: bool,
}

static BUILDER: Mutex<Builder> = Mutex::new(Builder {
    nodes: Vec::new(),
    queue: Vec::new(),
    running: false,
    paused: false,
    clean: false,
});

/// After `loadConfig`: the systems it scanned because their index was
/// missing or stale are queued, and the files of systems no longer
/// configured will be removed.
pub(crate) fn after_load(nodes: &[SystemNode]) {
    let stale = std::mem::take(&mut *lock(&STALE));
    if !enabled() {
        return;
    }
    let mut b = lock(&BUILDER);
    b.nodes = nodes.to_vec();
    b.clean = true;
    for name in stale {
        if !b.queue.contains(&name) {
            b.queue.push(name);
        }
    }
    note_pending(&b);
}

/// MiSTerStation changed the files of `system` (a gamelist saved, a
/// recovery entry written or removed, a game deleted): its index is
/// built again in the background.
pub fn touched(system: &str) {
    if !enabled() {
        return;
    }
    let mut b = lock(&BUILDER);
    if b.nodes.iter().any(|n| n.name() == system) && !b.queue.iter().any(|s| s == system) {
        b.queue.push(system.to_owned());
    }
    note_pending(&b);
}

/// A game starts: no build starts until [`resume`] (one in progress
/// finishes).
pub fn pause() {
    lock(&BUILDER).paused = true;
}

/// The game ended: the queued builds go on.
pub fn resume() {
    let mut b = lock(&BUILDER);
    b.paused = false;
    note_pending(&b);
}

/// Whether the builder has work and no thread runs: [`ui_idle`] starts it.
static PENDING: AtomicBool = AtomicBool::new(false);

/// How many frames in a row must leave the screen unchanged before the
/// builder starts (half a second at 60 Hz): it never competes with the
/// start-up's last steps, the return from a game, a transition or a scroll.
const IDLE_FRAMES_BEFORE_BUILD: u32 = 30;

thread_local! {
    /// The frames in a row that left the screen unchanged (main thread).
    static IDLE_FRAMES: Cell<u32> = const { Cell::new(0) };
}

/// Records whether the builder has work to start.
fn note_pending(b: &Builder) {
    PENDING.store(
        !b.running && !b.paused && (!b.queue.is_empty() || b.clean),
        Ordering::Relaxed,
    );
}

/// The main loop's frame: `unchanged` when it left the display as it was
/// (not drawn, or drawn without a change: the screen rests, whatever
/// redraws a still part of it now and then). After
/// [`IDLE_FRAMES_BEFORE_BUILD`] such frames in a row, the builder starts
/// if it has work. One atomic load when it has none.
pub fn ui_idle(unchanged: bool) {
    if !PENDING.load(Ordering::Relaxed) {
        return;
    }
    let frames = if unchanged {
        IDLE_FRAMES.with(Cell::get) + 1
    } else {
        0
    };
    if frames < IDLE_FRAMES_BEFORE_BUILD {
        IDLE_FRAMES.with(|f| f.set(frames));
        return;
    }
    IDLE_FRAMES.with(|f| f.set(0));
    spawn_if_needed(&mut lock(&BUILDER));
}

/// The main loop waits for an event because the screen rests (the power
/// saver's standby, where frames stop and [`ui_idle`] is not called): the
/// builder starts if it has work. One atomic load when it has none.
pub fn ui_rests() {
    if PENDING.load(Ordering::Relaxed) {
        IDLE_FRAMES.with(|f| f.set(0));
        spawn_if_needed(&mut lock(&BUILDER));
    }
}

/// Starts the builder thread when there is work and none runs (never in
/// test builds: see [`run_queued_now`]).
fn spawn_if_needed(b: &mut Builder) {
    let work = !b.queue.is_empty() || b.clean;
    if b.running || b.paused || !work || cfg!(test) {
        note_pending(b);
        return;
    }
    b.running = true;
    note_pending(b);
    let spawned = std::thread::Builder::new()
        .name("library-index".into())
        .spawn(|| {
            // the lowest priority (and the lowest best-effort I/O priority,
            // which follows it): the frames keep both cores
            let _ = rustix::process::setpriority_process(None, 19);
            run_queued();
        });
    if spawned.is_err() {
        b.running = false;
    }
}

/// The builder's loop: builds the queued systems one at a time until the
/// queue is empty or a game starts.
fn run_queued() {
    loop {
        let (node, clean, names) = {
            let mut b = lock(&BUILDER);
            if b.paused || (b.queue.is_empty() && !b.clean) {
                b.running = false;
                note_pending(&b);
                return;
            }
            let clean = std::mem::take(&mut b.clean);
            let names: Vec<String> = b.nodes.iter().map(|n| n.name().to_owned()).collect();
            let node = if b.queue.is_empty() {
                None
            } else {
                let name = b.queue.remove(0);
                b.nodes.iter().find(|n| n.name() == name).cloned()
            };
            (node, clean, names)
        };
        if clean {
            remove_unused_files(&names);
        }
        if let Some(node) = node {
            write_index(&node);
        }
    }
}

/// Builds and writes the index of `node`'s system (an index that cannot
/// be made is removed).
fn write_index(node: &SystemNode) {
    let path = path_of(node.name());
    match build(node) {
        Some(bytes) => {
            let written = std::fs::create_dir_all(folder())
                .and_then(|()| file_system_util::write_file_atomic(&path, &bytes));
            if let Err(e) = written {
                log::warn!("Library index: could not write \"{path}\": {e}");
            }
        }
        None => {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Removes the index files of the systems not in `names`.
fn remove_unused_files(names: &[String]) {
    let keep: std::collections::HashSet<String> = names.iter().map(|n| file_name(n)).collect();
    let Ok(dir) = std::fs::read_dir(folder()) else {
        return;
    };
    for entry in dir.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !keep.contains(name.as_ref()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Test builds: runs the queued builds on this thread (the builder thread
/// never starts there).
#[cfg(test)]
pub(crate) fn run_queued_now() {
    let mut b = lock(&BUILDER);
    if b.running {
        return;
    }
    b.running = true;
    drop(b);
    run_queued();
}

/// Test builds: turns the index on for the calling test (off again when
/// the guard is dropped), with an empty builder state.
#[cfg(test)]
pub(crate) struct TestEnable;

#[cfg(test)]
impl TestEnable {
    pub(crate) fn new() -> Self {
        assert!(crate::core::test_lock::held());
        TEST_ENABLED.store(true, Ordering::Relaxed);
        lock(&STALE).clear();
        let mut b = lock(&BUILDER);
        b.nodes.clear();
        b.queue.clear();
        b.paused = false;
        b.clean = false;
        Self
    }
}

#[cfg(test)]
impl Drop for TestEnable {
    fn drop(&mut self) {
        TEST_ENABLED.store(false, Ordering::Relaxed);
        lock(&STALE).clear();
        let mut b = lock(&BUILDER);
        b.nodes.clear();
        b.queue.clear();
        b.clean = false;
    }
}

/// The systems queued for a build (tests).
#[cfg(test)]
pub(crate) fn queued() -> Vec<String> {
    lock(&BUILDER).queue.clone()
}
