//! ROM hashing (Batocera's `ApiSystem::getMD5` / `getCRC32`,
//! `FileData::checkCrc32` / `checkMd5`, `ThreadedHasher` and the ROM hash
//! of its ScreenScraper requests, re-implemented from their behavior).
//!
//! * [`get_md5`] / [`get_crc32`]: the MD5 or CRC32 of a ROM file, or of
//!   the only ROM of a zip (or 7z) archive for the systems whose archives
//!   are not the ROM themselves ([`should_extract_hashes_from_archives`]).
//!   Files are streamed through a 64 KiB buffer, never read whole; the
//!   CRC32 covers the first 64 MiB (RetroArch's netplay CRC limit).
//! * [`screen_scraper_rom_query`]: the `&md5=...&crc=...&romtaille=...`
//!   part of a ScreenScraper game search (S30, G-6): the cached MD5 for
//!   ROMs over 1 MiB, otherwise the MD5 of the ROM (of the first file of
//!   an `.m3u` playlist) up to 128 MiB.
//! * [`start`]: a background run hashing a list of games (Batocera's
//!   `ThreadedHasher`), with a progress card, caching each hash in the
//!   game's metadata (`crc32`, `md5`, `cheevosHash`) and in the gamelist
//!   recovery journal.
//! * [`cheevos`]: the RetroAchievements hash of a ROM, by console
//!   ([`CHEEVOS`]).
//!
//! # Threads and cost
//!
//! Nothing here runs by itself: no hashing at startup or on the UI thread.
//! The hashing functions block (callers run them on a worker thread); a
//! run of [`start`] owns `max(1, cores / 2)` worker threads (one on the
//! DE10-Nano) that exit when the queue is empty or [`stop`] is called;
//! results reach the UI thread through `window::UiThread::post`. A paused
//! run ([`pause`]) waits on a condition variable (Batocera polls every
//! 500 ms). Reading is the cost: ~6 s per 128 MB from an SD card; MD5 and
//! CRC32 run at well over the SD card's speed on a Cortex-A9.
//!
//! # Differences from Batocera
//!
//! * Batocera bug fixed: with `fromZipContents`, a `.7z` archive was hashed
//!   as `7zr x -so file | md5sum`, which gives the MD5 of nothing when
//!   `7zr` is missing (as on MiSTer). `7zr`'s output is hashed directly,
//!   and the archive itself when `7zr` cannot run or fails.
//! * Batocera then extracted the `.7z` to a temporary directory with the
//!   same `7zr` to hash its only file; that only runs when the first
//!   command failed, so it would fail again: it is not done.
//! * Zip archives are read by the shared reader (`core::utils::zip`:
//!   stored and deflated entries, ZIP64); like miniz, an entry whose CRC
//!   or size does not match its header gives no hash.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use crate::app::file_data::{FileData, FileDataRef};
use crate::app::gamelist;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::SystemData;
use crate::core::components::async_notification_component::AsyncNotificationHandle;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::tr;
use crate::core::utils::file_system_util;
use crate::core::utils::zip::{Archive, Options};
use crate::core::window::{self, UiThread};

/// The read buffer of the hashing functions (Batocera's MD5 buffer).
const BUFFER_SIZE: usize = 64 * 1024;

/// Retroarch CRC calculations are limited in size. See encoding_crc32.c
/// (`CRC32_BUFFER_SIZE * CRC32_MAX_MB`).
pub const CRC32_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// ScreenScraper: ROMs over this size send their cached MD5 instead of
/// being hashed again (1 MiB).
pub const SCRAPER_CACHED_HASH_MIN_SIZE: u64 = 1024 * 1024;

/// ScreenScraper: the largest ROM hashed (128 MiB).
pub const SCRAPER_HASH_MAX_SIZE: u64 = 131_072 * 1024;

/// `ApiSystem::getSevenZipCommand()` on Linux.
const SEVEN_ZIP_COMMAND: &str = "7zr";

/// The icon of the progress card's title (`ICONINDEX`).
const ICONINDEX: &str = "\u{F002} ";

// File hashing ----------------------------------------------------------------

/// Streams `reader` through `f`, at most `limit` bytes.
fn stream(mut reader: impl Read, limit: u64, mut f: impl FnMut(&[u8])) -> io::Result<u64> {
    let mut buffer = vec![0u8; BUFFER_SIZE];
    let mut total = 0u64;
    while total < limit {
        let want = usize::try_from((limit - total).min(BUFFER_SIZE as u64)).unwrap_or(BUFFER_SIZE);
        let size = match reader.read(&mut buffer[..want]) {
            Ok(0) => break,
            Ok(size) => size,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        f(&buffer[..size]);
        total += size as u64;
    }
    Ok(total)
}

/// The MD5 of what `reader` yields, lower-case hex.
pub(crate) fn md5_of(reader: impl Read) -> io::Result<String> {
    let mut md5 = md5::Context::new();
    stream(reader, u64::MAX, |chunk| md5.consume(chunk))?;
    Ok(format!("{:x}", md5.finalize()))
}

/// The archive's single ROM (Batocera's `getMD5` / `getCRC32`): the only
/// entry that is neither a folder nor a `.txt` file (case-sensitive), as
/// an index into the archive's entries; `None` when the file is not a
/// readable zip or has no or several such entries.
pub(crate) fn single_rom(path: &str) -> Option<(Archive<File>, usize)> {
    let zip = Archive::open(File::open(path).ok()?, Options::MINIZ).ok()?;
    let mut roms = zip
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| !is_txt(&e.name) && !e.is_dir())
        .map(|(i, _)| i);
    let rom = roms.next()?;
    if roms.next().is_some() {
        return None;
    }
    Some((zip, rom))
}

/// `getExtension(name) == ".txt"` (case-sensitive).
fn is_txt(name: &str) -> bool {
    let file_name = name.rsplit('/').next().unwrap_or(name);
    file_name
        .rfind('.')
        .is_some_and(|dot| &file_name[dot..] == ".txt")
}

/// `Utils::String::toHexString`: `%08X`.
fn crc_hex(crc: u32) -> String {
    format!("{crc:08X}")
}

/// `Utils::FileSystem::getFileMd5(filename)`: the MD5 of a file,
/// lower-case hex; empty when it cannot be opened.
///
/// Batocera quirk: a read error ends the hash (the MD5 of what was read
/// is returned).
pub fn get_file_md5(filename: &str) -> String {
    let Ok(file) = File::open(filename) else {
        return String::new();
    };
    let mut md5 = md5::Context::new();
    let _ = stream(file, u64::MAX, |chunk| md5.consume(chunk));
    format!("{:x}", md5.finalize())
}

/// `Utils::FileSystem::getFileCrc32(filename)`: the CRC32 of the first
/// 64 MiB of a file, `%08X`; empty when it cannot be opened.
pub fn get_file_crc32(filename: &str) -> String {
    let Ok(file) = File::open(filename) else {
        return String::new();
    };
    let mut crc = crc32fast::Hasher::new();
    let _ = stream(file, CRC32_MAX_BYTES, |chunk| crc.update(chunk));
    crc_hex(crc.finalize())
}

/// `SystemData::shouldExtractHashesFromArchives()`: whether the ROM of an
/// archive is hashed rather than the archive. Not for the arcade-like
/// systems, whose archives are the ROM sets.
///
/// Batocera also lists Lutro, Atomiswave and Naomi, which have no
/// platform id in ES's list.
pub fn should_extract_hashes_from_archives(system: &SystemData) -> bool {
    ![
        PlatformId::Arcade,
        PlatformId::Neogeo,
        PlatformId::Daphne,
        PlatformId::SegaDreamcast,
    ]
    .into_iter()
    .any(|id| system.has_platform_id(id))
}

/// The extension of a path, lower-cased (`.zip`), empty when none.
fn lower_extension(path: &str) -> String {
    let ext = file_system_util::get_extension(path);
    if ext == "." {
        return String::new();
    }
    ext.to_ascii_lowercase()
}

/// MiSTerStation (multi-game zips, `mister::zip_library`): a game inside
/// a zip (`<archive>.zip/<member>`), as an index into the archive's
/// entries, found as Main_MiSTer finds it (ASCII case ignored); `None`
/// for any other path.
fn zip_member(path: &str) -> Option<(Archive<File>, usize)> {
    let (archive, member) = crate::app::mister::zip_library::split_member(path)?;
    let zip = Archive::open(File::open(archive).ok()?, Options::MINIZ).ok()?;
    let rom = zip
        .entries
        .iter()
        .position(|e| !e.is_dir() && e.name.eq_ignore_ascii_case(member))?;
    Some((zip, rom))
}

/// `ApiSystem::getMD5(fileName, fromZipContents)`: the MD5 of a ROM
/// (lower-case hex), empty when it cannot be read. With
/// `from_zip_contents`, a zip holding a single file (`.txt` files and
/// folders aside) gives the MD5 of that file (empty if it cannot be
/// extracted), and a 7z archive the MD5 of `7zr`'s extraction of it
/// (every file, concatenated).
pub fn get_md5(file_name: &str, from_zip_contents: bool) -> String {
    log::debug!("getMD5 >> {file_name}");

    // MiSTerStation: a game inside a multi-game zip, whatever the flag
    if let Some((mut zip, rom)) = zip_member(file_name) {
        return zip.open_entry(rom).and_then(md5_of).unwrap_or_default();
    }

    let ext = lower_extension(file_name);
    if ext == ".zip" && from_zip_contents {
        // `ZipFile::getFileMd5`: empty when the ROM cannot be extracted
        // (encrypted, unknown method, bad CRC or size)
        if let Some((mut zip, rom)) = single_rom(file_name) {
            return zip.open_entry(rom).and_then(md5_of).unwrap_or_default();
        }
    }

    if from_zip_contents
        && ext == ".7z"
        && let Some(md5) = seven_zip_md5(file_name)
    {
        return md5;
    }
    // if there's no file or many files ? get md5 of archive

    let ret = get_file_md5(file_name);

    log::debug!("getMD5 << {ret}");

    ret
}

/// `ApiSystem::getCRC32(fileName, fromZipContents)`: the CRC32 of a ROM
/// (`%08X`), empty when it cannot be read. With `from_zip_contents`, the
/// CRC recorded in a 7z archive (`7zr l -slt`) or the zip header of a zip
/// holding a single file (`.txt` files and folders aside).
pub fn get_crc32(file_name: &str, from_zip_contents: bool) -> String {
    log::debug!("getCRC32 >> {file_name}");

    // MiSTerStation: a game inside a multi-game zip, whatever the flag
    if let Some((zip, rom)) = zip_member(file_name) {
        return crc_hex(zip.entries[rom].crc);
    }

    let ext = lower_extension(file_name);

    if ext == ".7z" && from_zip_contents {
        log::debug!("getCRC32 is using 7z");
        if let Some(crc) = seven_zip_crc32(file_name) {
            return crc;
        }
    } else if ext == ".zip" && from_zip_contents {
        log::debug!("getCRC32 is using ZipFile");
        if let Some((zip, rom)) = single_rom(file_name) {
            return crc_hex(zip.entries[rom].crc);
        }
    }

    log::debug!("getCRC32 is using fileBuffer");
    get_file_crc32(file_name)
}

/// The MD5 of `7zr x -so file` (the archive's files, concatenated);
/// `None` when `7zr` cannot run or fails.
fn seven_zip_md5(file_name: &str) -> Option<String> {
    let mut child = Command::new(SEVEN_ZIP_COMMAND)
        .args(["x", "-so", file_name])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let md5 = md5_of(child.stdout.take()?);
    let status = child.wait().ok()?;
    if !status.success() {
        return None;
    }
    md5.ok()
}

/// The first CRC of `7zr l -slt file`'s listing; `None` when there is
/// none or `7zr` cannot run.
fn seven_zip_crc32(file_name: &str) -> Option<String> {
    let output = Command::new(SEVEN_ZIP_COMMAND)
        .args(["l", "-slt", file_name])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    seven_zip_listing_crc(
        &String::from_utf8_lossy(&output.stdout),
        &file_system_util::get_file_name(file_name),
    )
}

/// The CRC Batocera finds in a `7zr l` listing: the value of the first
/// `CRC = ` line, or the first 8 characters of a line of the plain listing
/// format ending with the archive's file name.
fn seven_zip_listing_crc(listing: &str, file_name: &str) -> Option<String> {
    for all in listing.lines() {
        if let Some(idx) = all.find("CRC = ") {
            return Some(all[idx + 6..].to_owned());
        }
        if all.find(file_name) == all.len().checked_sub(file_name.len())
            && all.len() > 8
            && all.as_bytes().get(9) == Some(&b' ')
        {
            return all.get(..8).map(str::to_owned);
        }
    }
    None
}

// ScreenScraper ROM hash ------------------------------------------------------

/// What [`screen_scraper_rom_query`] needs to know about a game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RomQueryParams {
    /// The game's path (`getFullPath()`).
    pub path: String,
    /// The game's `md5` metadata.
    pub cached_md5: String,
    /// The game's `crc32` metadata.
    pub cached_crc: String,
    /// [`should_extract_hashes_from_archives`] of the game's system.
    pub from_zip_contents: bool,
    /// `hasContentFiles()`: the game is a playlist or disc descriptor of
    /// its system (`.m3u`, `.cue`, `.ccd`, `.gdi` among several
    /// extensions).
    pub has_content_files: bool,
}

/// The ROM part of a ScreenScraper game search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RomQuery {
    /// `&md5=...` (upper-case, when known), `&crc=...` (the cached CRC,
    /// with an MD5 only), then `&romtaille=<size>`.
    pub query: String,
    /// The MD5 just computed (lower-case, as Batocera stores it in the
    /// game's `md5` metadata), if any.
    pub computed_md5: Option<String>,
}

/// The ROM hash and size of a ScreenScraper game search (Batocera's
/// `ScreenScraperRequest` for a game without a name override).
///
/// A ROM over 1 MiB with a cached MD5 sends it. Otherwise the ROM is
/// hashed (blocking: call it on a worker thread), if it is not empty and
/// at most 128 MiB: for an `.m3u` playlist with content files, its first
/// file (`first_content_file`, called only then; Batocera takes the first
/// of its sorted content files) and that file's size.
///
/// Batocera quirk: ROMs of 1 MiB or less are hashed again even when their
/// MD5 is cached.
pub fn screen_scraper_rom_query(
    params: &RomQueryParams,
    first_content_file: impl FnOnce(&str) -> Option<String>,
) -> RomQuery {
    let mut query = String::new();
    let mut computed_md5 = None;

    let mut file_name_to_hash = params.path.clone();
    let mut length = file_size(&file_name_to_hash);

    let upper_crc = |query: &mut String| {
        if !params.cached_crc.is_empty() {
            query.push_str("&crc=");
            query.push_str(&params.cached_crc.to_uppercase());
        }
    };

    if length > SCRAPER_CACHED_HASH_MIN_SIZE && !params.cached_md5.is_empty() {
        query.push_str("&md5=");
        query.push_str(&params.cached_md5.to_uppercase());
        upper_crc(&mut query);
    } else {
        if params.has_content_files
            && lower_extension(&file_name_to_hash) == ".m3u"
            && let Some(first) = first_content_file(&params.path)
        {
            file_name_to_hash = first;
            length = file_size(&file_name_to_hash);
        }

        // Use md5 to search scrapped game
        if length > 0 && length <= SCRAPER_HASH_MAX_SIZE {
            let md5 = get_md5(&file_name_to_hash, params.from_zip_contents);
            if !md5.is_empty() {
                query.push_str("&md5=");
                query.push_str(&md5.to_uppercase());
                upper_crc(&mut query);
                computed_md5 = Some(md5);
            }
        }
    }

    query.push_str("&romtaille=");
    query.push_str(&length.to_string());

    RomQuery {
        query,
        computed_md5,
    }
}

/// `Utils::FileSystem::getFileSize`: 0 when the file cannot be read.
fn file_size(path: &str) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

// Background hashing (ThreadedHasher) -----------------------------------------

/// A hash cached in the metadata of games.
#[derive(Debug, Clone, Copy)]
pub struct HashSpec {
    /// The metadata key holding the hash (`crc32`, `md5`...).
    pub key: &'static str,
    /// Whether a game gets this hash, and the parameter of its computation
    /// (on the UI thread, when the run starts): `None` skips the game (the
    /// RetroAchievements hash: the console of the game's system).
    pub param: fn(&FileData) -> Option<u32>,
    /// The hash of a ROM file (on a worker thread): its path,
    /// [`should_extract_hashes_from_archives`] and the game's parameter;
    /// empty when it cannot be computed (the metadata is then left alone).
    pub compute: fn(&str, bool, u32) -> String,
}

/// Every game gets the hash.
fn every_game(_: &FileData) -> Option<u32> {
    Some(0)
}

/// The netplay CRC32 (`FileData::checkCrc32`), stored upper-case.
pub const CRC32: HashSpec = HashSpec {
    key: "crc32",
    param: every_game,
    compute: |path, from_zip, _| get_crc32(path, from_zip).to_uppercase(),
};

/// The MD5 (`FileData::checkMd5`), stored upper-case.
#[cfg(test)]
pub const MD5: HashSpec = HashSpec {
    key: "md5",
    param: every_game,
    compute: |path, from_zip, _| get_md5(path, from_zip).to_uppercase(),
};

/// The RetroAchievements hash (`FileData::checkCheevosHash`), stored
/// upper-case: [`cheevos::get_cheevos_hash`] for the console of the game's
/// system ([`cheevos::game_console`]).
pub const CHEEVOS: HashSpec = HashSpec {
    key: "cheevosHash",
    param: cheevos::game_console,
    compute: |path, from_zip, console| {
        cheevos::get_cheevos_hash(u16::try_from(console).unwrap_or(0), path, from_zip)
            .to_uppercase()
    },
};

/// [`HasherRun::on_game_hashed`].
pub type GameHashedFn = Box<dyn FnMut(&FileDataRef)>;

/// A run of [`start`].
pub struct HasherRun {
    /// The progress card's title (Batocera: `SEARCHING NETPLAY GAMES`,
    /// `SEARCHING RETROACHIEVEMENTS`); the search icon is added.
    pub title: String,
    /// The games to hash, in order (collection entries are hashed as
    /// their source game).
    pub games: Vec<FileDataRef>,
    /// The hashes to compute.
    pub specs: Vec<HashSpec>,
    /// Hash games whose hashes are already cached too.
    pub force: bool,
    /// A toast shown at the end (Batocera, after RetroAchievements
    /// indexing: `INDEXING COMPLETED. UPDATE GAMELISTS TO APPLY
    /// CHANGES.`).
    pub completed_message: Option<String>,
    /// Called on the UI thread after a game got its hashes (Batocera sets
    /// the RetroAchievements game id there).
    pub on_game_hashed: Option<GameHashedFn>,
}

/// One game of a run, as the worker threads see it.
struct Job {
    index: usize,
    path: String,
    from_zip_contents: bool,
    label: String,
    /// Indexes of the specs to compute, with the game's parameter.
    specs: Vec<(usize, u32)>,
}

/// What a run's worker threads share.
struct Shared {
    queue: Mutex<VecDeque<Job>>,
    total: usize,
    specs: Vec<HashSpec>,
    exit: AtomicBool,
    threads: AtomicUsize,
    card: AsyncNotificationHandle,
    ui: UiThread,
    generation: u64,
}

/// `ThreadedHasher::mInstance`: the running run, if any.
static INSTANCE: Mutex<Option<Arc<Shared>>> = Mutex::new(None);
/// `ThreadedHasher::mPaused`.
static PAUSED: Mutex<bool> = Mutex::new(false);
static PAUSE_CHANGED: Condvar = Condvar::new();

/// The UI-thread side of a run, until the UI thread has applied its last
/// results (a new run may start as soon as the workers of the previous
/// one are done, before that).
struct UiRun {
    generation: u64,
    games: Vec<FileDataRef>,
    on_game_hashed: Option<GameHashedFn>,
    completed_message: Option<String>,
}

thread_local! {
    static UI_RUNS: RefCell<Vec<UiRun>> = const { RefCell::new(Vec::new()) };
    static GENERATION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn instance() -> std::sync::MutexGuard<'static, Option<Arc<Shared>>> {
    INSTANCE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `ThreadedHasher::isRunning()`.
pub fn is_running() -> bool {
    instance().is_some()
}

/// `ThreadedHasher::pause()`: the workers stop before their next game.
#[cfg(test)]
pub fn pause() {
    *PAUSED.lock().unwrap_or_else(PoisonError::into_inner) = true;
}

/// `ThreadedHasher::resume()`.
#[cfg(test)]
pub fn resume() {
    *PAUSED.lock().unwrap_or_else(PoisonError::into_inner) = false;
    PAUSE_CHANGED.notify_all();
}

/// `ThreadedHasher::stop()`: the workers end after their current game.
pub fn stop() {
    if let Some(shared) = instance().as_ref() {
        shared.exit.store(true, Ordering::Release);
    }
    // wake paused workers so that they see the request
    PAUSE_CHANGED.notify_all();
}

/// `ThreadedHasher::checkCloseIfRunning()`: when a run is going, asks
/// whether to stop it and returns `false`; `true` otherwise.
pub fn check_close_if_running() -> bool {
    if !is_running() {
        return true;
    }
    window::push_gui(gui_component::make(GuiMsgBox::yes_no(
        tr("GAME HASHING IS RUNNING. DO YOU WANT TO STOP IT?"),
        stop,
    )));
    false
}

/// `ThreadedHasher::start(...)`: hashes `run.games` in the background
/// (games already hashed are skipped unless `run.force`). With a run
/// going, asks whether to stop it (nothing when `silent`); with nothing to
/// hash, says so (nothing when `silent`). To be called on the UI thread.
pub fn start(run: HasherRun, silent: bool) {
    if is_running() {
        if silent {
            return;
        }
        if !check_close_if_running() {
            return;
        }
    }

    let mut queue = VecDeque::new();
    let mut games = Vec::new();
    for game in run.games {
        let game = game.get_source_file_data();
        let specs: Vec<(usize, u32)> = {
            let metadata = game.metadata.borrow();
            (0..run.specs.len())
                .filter(|&i| run.force || metadata.get(run.specs[i].key).is_empty())
                .filter_map(|i| (run.specs[i].param)(&game).map(|param| (i, param)))
                .collect()
        };
        if specs.is_empty() {
            continue;
        }
        queue.push_back(Job {
            index: games.len(),
            path: game.get_path().to_owned(),
            from_zip_contents: should_extract_hashes_from_archives(&game.get_system()),
            label: format!("[{}] {}", game.get_system_name(), game.get_name()),
            specs,
        });
        games.push(game);
    }

    if queue.is_empty() {
        if !silent {
            window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                "NO GAMES FIT THAT CRITERIA.",
            ))));
        }
        return;
    }

    let generation = GENERATION.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    UI_RUNS.with(|r| {
        r.borrow_mut().push(UiRun {
            generation,
            games,
            on_game_hashed: run.on_game_hashed,
            completed_message: run.completed_message,
        });
    });

    let ui = window::ui_thread();
    let card = ui.create_async_notification(true);
    card.update_title(&format!("{ICONINDEX}{}", run.title));

    let num_threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get() / 2)
        .max(1);

    let shared = Arc::new(Shared {
        total: queue.len(),
        queue: Mutex::new(queue),
        specs: run.specs,
        exit: AtomicBool::new(false),
        threads: AtomicUsize::new(num_threads),
        card,
        ui,
        generation,
    });
    *instance() = Some(shared.clone());

    for _ in 0..num_threads {
        let worker = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("hasher".to_owned())
            .spawn(move || run_worker(&worker));
        if let Err(e) = spawned {
            log::error!("Game Hash failed : {e}");
            // the thread that did not start is done
            finish_thread(&shared);
        }
    }
}

/// `ThreadedHasher::run()`: a worker thread.
fn run_worker(shared: &Arc<Shared>) {
    loop {
        if shared.exit.load(Ordering::Acquire) {
            break;
        }
        let job = {
            let mut queue = shared.queue.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(job) = queue.pop_front() else {
                break;
            };
            // updateUI: the percent of games taken, this one included
            let left = queue.len() + 1;
            let percent = 100 - (left * 100 / shared.total);
            shared.card.update_text(&job.label, "");
            shared
                .card
                .update_percent(i32::try_from(percent).unwrap_or(100));
            job
        };

        log::debug!("Hashing {}", job.label);

        {
            let mut paused = PAUSED.lock().unwrap_or_else(PoisonError::into_inner);
            while *paused && !shared.exit.load(Ordering::Acquire) {
                paused = PAUSE_CHANGED
                    .wait(paused)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }

        let results: Vec<(&'static str, String)> = job
            .specs
            .iter()
            .map(|&(i, param)| {
                let spec = shared.specs[i];
                log::debug!("Check {} : {}", spec.key, job.label);
                (
                    spec.key,
                    (spec.compute)(&job.path, job.from_zip_contents, param),
                )
            })
            .collect();

        let generation = shared.generation;
        let index = job.index;
        shared
            .ui
            .post(move || apply_results(generation, index, &results));
    }

    finish_thread(shared);
}

/// The end of a worker thread; the last one ends the run
/// (`~ThreadedHasher`).
fn finish_thread(shared: &Arc<Shared>) {
    if shared.threads.fetch_sub(1, Ordering::AcqRel) != 1 {
        return;
    }
    {
        let mut instance = instance();
        if instance.as_ref().is_some_and(|i| Arc::ptr_eq(i, shared)) {
            *instance = None;
        }
    }
    shared.card.close();
    let generation = shared.generation;
    shared.ui.post(move || end_run(generation));
}

/// Stores a game's hashes (UI thread).
fn apply_results(generation: u64, index: usize, results: &[(&'static str, String)]) {
    let (game, mut callback) = match UI_RUNS.with(|r| {
        let mut r = r.borrow_mut();
        let run = r.iter_mut().find(|run| run.generation == generation)?;
        Some((run.games.get(index)?.clone(), run.on_game_hashed.take()))
    }) {
        Some(found) => found,
        None => return,
    };

    let mut changed = false;
    {
        let mut metadata = game.metadata.borrow_mut();
        for (key, value) in results {
            if !value.is_empty() && metadata.get(key) != value.as_str() {
                metadata.set(key, value.clone());
                changed = true;
            }
        }
    }
    if changed {
        gamelist::save_to_gamelist_recovery(&game);
    }

    if let Some(f) = callback.as_mut() {
        f(&game);
    }
    // give the callback back
    UI_RUNS.with(|r| {
        if let Some(run) = r
            .borrow_mut()
            .iter_mut()
            .find(|run| run.generation == generation)
            && run.on_game_hashed.is_none()
        {
            run.on_game_hashed = callback;
        }
    });
}

/// The end of a run (UI thread): its toast, if any.
fn end_run(generation: u64) {
    let run = UI_RUNS.with(|r| {
        let mut r = r.borrow_mut();
        let i = r.iter().position(|run| run.generation == generation)?;
        Some(r.remove(i))
    });
    if let Some(message) = run.and_then(|run| run.completed_message) {
        window::display_notification_message(&format!("{ICONINDEX}{message}"), -1);
    }
}

pub mod cheevos;

#[cfg(test)]
mod tests;
