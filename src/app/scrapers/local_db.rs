//! What the scrapers reading a database of their own share (MiSTerStation
//! addition, Degauss parity): the MiSTer Game Artwork Databases
//! (`mister_artwork_scraper`) and Libretro's databases
//! (`libretro_scraper`).
//!
//! * [`LocalSearchRequest`]: a search whose work (reading the database,
//!   hashing the ROM, matching) runs on a short-lived thread of its own,
//!   its results then added to the search on the thread polling it;
//! * [`DbCache`]: the database of the system being scraped, loaded once
//!   for all its games, dropped when the run or the search screen ends
//!   ([`super::scraper::release_local_databases`]);
//! * [`rom_identity`]: the CRC-32 and size of a ROM (the size and CRC a zip
//!   records for its only file), with the CRC without a copier header when
//!   the ROM has one;
//! * names: [`exact_name`], [`bare_title`], and [`file_url`] for the
//!   pictures read from the card.
//!
//! Cost: nothing until a search with one of these engines; then one thread
//! per search, and the database of one system per engine in memory until
//! the run (or the search screen) ends.

use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::core::async_handle::{AsyncHandle, AsyncHandleBase, AsyncHandleStatus};
use crate::core::utils::{file_system_util, time_util};

use super::scraper::{ScraperRequest, ScraperResults, ScraperSearchHandle, wakes_ui};
use super::scraper_engine::{EngineResult, push_result};

/// What the work of a [`LocalSearchRequest`] gives: the results, or the
/// error the search fails with.
pub type LocalOutcome = Result<Vec<EngineResult>, String>;

/// How long a blocked worker waits for the search's thread at once
/// before looking at its run again (stopped meanwhile).
const WAIT_SLICE: Duration = Duration::from_millis(250);

/// A search made on a thread of its own: no network wait, no file read on
/// the thread polling it.
pub struct LocalSearchRequest {
    base: AsyncHandleBase,
    rx: Option<Receiver<LocalOutcome>>,
    ready: Option<LocalOutcome>,
    results: ScraperResults,
}

impl LocalSearchRequest {
    /// Starts `work` on a thread named `name`.
    fn new(
        name: &str,
        results: &ScraperResults,
        work: impl FnOnce() -> LocalOutcome + Send + 'static,
    ) -> Self {
        let mut base = AsyncHandleBase::new();
        base.set_status(AsyncHandleStatus::InProgress);
        let (tx, rx) = std::sync::mpsc::channel();
        // polled by the UI thread: its end wakes the main loop
        let wake = wakes_ui();
        let spawned = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                // a search dropped meanwhile has nobody polling it
                if tx.send(work()).is_ok() && wake {
                    crate::core::power_saver::push_refresh_event();
                }
            });
        let rx = match spawned {
            Ok(_) => Some(rx),
            Err(e) => {
                base.set_error(&format!("Failed to start: {e}"));
                None
            }
        };
        Self {
            base,
            rx,
            ready: None,
            results: results.clone(),
        }
    }

    /// Hands the outcome to the search.
    fn complete(&mut self, outcome: LocalOutcome) {
        self.rx = None;
        match outcome {
            Ok(found) => {
                let mut results = self.results.borrow_mut();
                for result in found {
                    push_result(&mut results, result);
                }
                drop(results);
                self.base.set_status(AsyncHandleStatus::Done);
            }
            Err(error) => self.base.set_error(&error),
        }
    }
}

impl AsyncHandle for LocalSearchRequest {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }

    fn update(&mut self) {
        if let Some(outcome) = self.ready.take() {
            self.complete(outcome);
            return;
        }
        let Some(rx) = &self.rx else {
            return;
        };
        match rx.try_recv() {
            Ok(outcome) => self.complete(outcome),
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                self.base.set_error("Unknown error");
            }
        }
    }
}

impl ScraperRequest for LocalSearchRequest {
    fn wait(&mut self) {
        if self.ready.is_some() {
            return;
        }
        let Some(rx) = &self.rx else {
            return;
        };
        match rx.recv_timeout(WAIT_SLICE) {
            Ok(outcome) => self.ready = Some(outcome),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                self.rx = None;
                self.base.set_error("Unknown error");
            }
        }
    }
}

/// Queues the search `work` (run on a thread named `name`) on `handle`.
pub fn queue_search(
    handle: &ScraperSearchHandle,
    name: &str,
    work: impl FnOnce() -> LocalOutcome + Send + 'static,
) {
    let request = LocalSearchRequest::new(name, handle.results(), work);
    handle
        .request_queue()
        .borrow_mut()
        .push_back(Box::new(request));
}

// Database cache -------------------------------------------------------------

/// The last database an engine loaded (or failed to load), by key: the
/// games of a system are scraped one after the other, each reuses it. A
/// failure is kept too, so that a missing database (no network, nothing
/// installed) fails every game of the system at once instead of being
/// looked for again for each.
pub struct DbCache<T> {
    slot: Mutex<Option<Kept<T>>>,
}

/// What a [`DbCache`] keeps: the key, and its database or failure.
type Kept<T> = (String, Result<Arc<T>, String>);

impl<T> Default for DbCache<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> DbCache<T> {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slot: Mutex::new(None),
        }
    }

    /// The database of `key`, loaded by `load` unless it is the one kept.
    /// The lock is held while loading: two workers wanting it load it once.
    ///
    /// # Errors
    ///
    /// `load`'s error, kept for `key` until another key or [`clear`](Self::clear).
    pub fn get_or_load(
        &self,
        key: &str,
        load: impl FnOnce() -> Result<T, String>,
    ) -> Result<Arc<T>, String> {
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((k, kept)) = slot.as_ref()
            && k == key
        {
            return kept.clone();
        }
        // the previous one goes first: one database in memory at a time
        *slot = None;
        let loaded = load().map(Arc::new);
        *slot = Some((key.to_owned(), loaded.clone()));
        loaded
    }

    /// Forgets the database kept.
    pub fn clear(&self) {
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Whether a database (or a failure) is kept.
    #[cfg(test)]
    pub fn is_loaded(&self) -> bool {
        self.slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }
}

// ROM identity ---------------------------------------------------------------

/// The largest ROM hashed (as `hasher`'s CRC-32): a larger one, a disc
/// image, is identified by its name.
pub const HASH_MAX_SIZE: u64 = 64 * 1024 * 1024;

/// What identifies a ROM's content in the databases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RomIdentity {
    /// Its size, header included.
    pub size: u64,
    pub crc: u32,
    /// Without a copier header (iNES, FDS, Lynx, Atari 7800, the 512
    /// bytes of SNES copiers): the CRC and size the No-Intro catalogues
    /// give for the headerless dumps.
    pub headerless: Option<(u32, u64)>,
}

impl RomIdentity {
    /// Its CRC and size, then the headerless ones.
    pub fn candidates(&self) -> impl Iterator<Item = (u32, u64)> {
        std::iter::once((self.crc, self.size)).chain(self.headerless)
    }
}

/// The extensions never hashed: the game is a descriptor (an MRA, an MGL,
/// a playlist) or a disc image whose dump the catalogues do not hash as a
/// file.
const NOT_HASHED: &[&str] = &[
    ".mra", ".mgl", ".m3u", ".chd", ".iso", ".cso", ".pbp", ".rvz",
];

/// The length of the copier header of a ROM starting with `head` (its
/// first bytes) of `size` bytes and extension `ext` (lower case), if any.
fn header_length(head: &[u8], size: u64, ext: &str) -> Option<u64> {
    let length = if head.starts_with(b"NES\x1a") || head.starts_with(b"FDS\x1a") {
        16
    } else if head.starts_with(b"LYNX") {
        64
    } else if head.get(1..10) == Some(b"ATARI7800".as_slice()) {
        128
    } else if matches!(ext, ".smc" | ".sfc" | ".fig" | ".swc") && size % 1024 == 512 {
        512
    } else {
        return None;
    };
    (size > length).then_some(length)
}

/// The identity of the ROM at `path` (blocking: call it off the UI
/// thread). With `from_zip_contents`, a zip holding one file (`.txt` files
/// aside) is that file, as its central directory records it (nothing is
/// decompressed); without, or with several files, a zip is not hashed (an
/// arcade ROM set). `None`: not hashed (see [`NOT_HASHED`], over
/// [`HASH_MAX_SIZE`], empty, unreadable).
#[must_use]
pub fn rom_identity(path: &str, from_zip_contents: bool) -> Option<RomIdentity> {
    use std::io::Read;

    let ext = file_system_util::get_extension(path).to_ascii_lowercase();
    if NOT_HASHED.contains(&ext.as_str()) {
        return None;
    }
    if ext == ".zip" || ext == ".7z" {
        if ext == ".7z" || !from_zip_contents {
            return None;
        }
        let (zip, rom) = crate::app::hasher::single_rom(path)?;
        let entry = &zip.entries[rom];
        return Some(RomIdentity {
            size: entry.size,
            crc: entry.crc,
            headerless: None,
        });
    }

    let mut file = std::fs::File::open(path).ok()?;
    let size = file
        .metadata()
        .ok()
        .filter(std::fs::Metadata::is_file)?
        .len();
    if size == 0 || size > HASH_MAX_SIZE {
        return None;
    }
    let mut buffer = vec![0u8; 64 * 1024];
    let mut header = crc32fast::Hasher::new();
    let mut body = crc32fast::Hasher::new();
    let mut header_len = None;
    let mut read = 0u64;
    loop {
        let n = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        let mut chunk = &buffer[..n];
        if read == 0 {
            header_len = header_length(chunk, size, &ext);
            if let Some(h) = header_len {
                // (the headers are shorter than one read)
                let h = usize::try_from(h).unwrap_or(0).min(chunk.len());
                header.update(&chunk[..h]);
                chunk = &chunk[h..];
            }
        }
        body.update(chunk);
        read += n as u64;
    }
    let body_crc = body.clone().finalize();
    let crc = match header_len {
        Some(_) => {
            header.combine(&body);
            header.finalize()
        }
        None => body_crc,
    };
    Some(RomIdentity {
        size: read,
        crc,
        headerless: header_len.map(|h| (body_crc, read - h)),
    })
}

// Names ----------------------------------------------------------------------

/// A name compared without case, spaces or punctuation: its letters and
/// digits, lower-cased (`"Q*Bert's Qubes"` is `qbertsqubes`).
#[must_use]
pub fn exact_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// A name without its `(...)` and `[...]` tags, trimmed
/// (`"F-18 Hornet (NTSC) [!]"` is `"F-18 Hornet"`).
#[must_use]
pub fn bare_title(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut depth = 0usize;
    for c in name.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The `file://` URL of the local file `path`, read by the media
/// downloads (`HttpReqOptions::allow_local_files`): `%`, `?` and `#`
/// escaped, so that the URL's path is the whole file name.
#[must_use]
pub fn file_url(path: &str) -> String {
    let mut url = String::with_capacity(path.len() + 7);
    url.push_str("file://");
    for c in path.chars() {
        match c {
            '%' => url.push_str("%25"),
            '?' => url.push_str("%3F"),
            '#' => url.push_str("%23"),
            _ => url.push(c),
        }
    }
    url
}

/// Whether `url` names a local file (see [`file_url`]).
#[must_use]
pub fn is_file_url(url: &str) -> bool {
    url.get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("file://"))
}

/// The `releasedate` of a year, month and day (0: unknown), as the other
/// scrapers write it (`19911121T000000`; a year alone is its 1st of
/// January, as ArcadeDB's).
#[must_use]
pub fn release_date(year: u32, month: u32, day: u32) -> Option<String> {
    if !(1..=9999).contains(&year) {
        return None;
    }
    let month = if (1..=12).contains(&month) { month } else { 1 };
    let day = if (1..=31).contains(&day) { day } else { 1 };
    let text = format!("{year:04}{month:02}{day:02}");
    let date = time_util::DateTime::from_time(time_util::string_to_time(&text, "%Y%m%d"));
    Some(date.get_iso_string().to_owned())
}

#[cfg(test)]
mod tests;
