//! Port of `es-app/src/scrapers/Scraper.{h,cpp}`: the scraper search
//! handles, the registry of scraping sources, and the download of the
//! scraped media; with Batocera's scraper core re-implemented from its
//! behavior (features S1-S4, S15-S23 of the Batocera inventory).
//!
//! # Ownership
//!
//! ES's requests hold a reference to the results vector of their search
//! handle (`std::vector<ScraperSearchResult>& mResults`) and the list
//! requests a pointer to its request queue (to push the per-game requests
//! they discover). Here the handle shares both through
//! [`ScraperResults`] and [`ScraperRequestQueue`] (`Rc<RefCell<..>>`); a
//! request holds the queue through a `Weak` link so that the queue (which
//! owns the requests) does not keep itself alive.
//!
//! [`ScraperSearchHandle::update`] takes the front request out of the
//! queue while it is updated (ES keeps a reference to it), so that the
//! request may push new requests into the queue; it is put back at the
//! front when it is still in progress.
//!
//! # Threads
//!
//! The engines read a [`ScraperQuery`], a `Send` copy of what they need of
//! a game and its system, built on the UI thread from the
//! [`ScraperSearchParams`]. A search, a media download and their requests
//! are created and polled on one thread: the UI thread (manual scraping,
//! polled from the GUI's `update`, never blocking) or a background
//! scraper's worker (`threaded_scraper`), which blocks on them through
//! [`ScraperSearchHandle::wait`] / [`MDResolveHandle::wait`] instead of
//! polling. Each HTTP transfer runs on the thread of its `HttpReq`.
//!
//! # Batocera's additions
//!
//! * Engine registry ([`Scraper`]): each engine declares the media it can
//!   give and the platforms it knows; an engine is listed only when it is
//!   built in (ES's developer credentials are kept).
//! * A search stops at the first request (platform) that gives results.
//! * HTTP 429 "too many requests": the request is retried after 15 s (5
//!   times) or after the server's `Retry-After` (once), with a deadline
//!   checked when the request is updated: no thread sleeps on the UI
//!   thread (a worker sleeps until the deadline in `wait`). HTTP 404 is no
//!   result.
//! * Every media type (image, box, logo, video, fan art, title shot,
//!   manual, magazine, map, bezel, cartridge, box back, wheel) saved next
//!   to the ROMs (`<system folder>/images/<rom>-<suffix>.<ext>`,
//!   `videos/`, `manuals/`, `magazines/`), downloaded one after the other,
//!   the extension corrected from the answer's `Content-Type`, existing
//!   files kept when OVERWRITE MEDIAS is off.

use std::cell::{Ref, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::io::Write;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use image::{DynamicImage, ImageFormat, imageops::FilterType};

use crate::app::file_data::FileDataRef;
use crate::app::hasher::{self, RomQueryParams};
use crate::app::meta_data::{GameMetadata, MetaDataList};
use crate::app::platform_id::PlatformId;
use crate::app::system_data::{SystemData, SystemDataRef};
use crate::core::async_handle::{AsyncHandle, AsyncHandleBase, AsyncHandleStatus};
use crate::core::http_req::{HttpReq, HttpReqOptions, Status as HttpStatus};
use crate::core::locale::{n_, tr};
use crate::core::renderer;
use crate::core::settings;
use crate::core::utils::{file_system_util, redact, string_util};

use super::{
    games_db_json_scraper, libretro_scraper, local_db, mister_artwork_scraper, scraper_engine,
    screen_scraper,
};

pub const MAX_SCRAPER_RESULTS: usize = 7;

/// Batocera's `OVERQUOTA_RETRY_DELAY`: the wait before retrying a request
/// answered "429 too many requests" without `Retry-After`.
pub const OVERQUOTA_RETRY_DELAY: Duration = Duration::from_secs(15);

/// Batocera's `OVERQUOTA_RETRY_COUNT`: the tries of such a request.
pub const OVERQUOTA_RETRY_COUNT: u32 = 5;

/// The longest `Retry-After` a request waits for; a longer one gives up
/// the request (no result, as a long wait does in a manual search).
///
/// Batocera bug fixed: Batocera waits for any `Retry-After` (up to 68
/// years, or any date), so a background scrape answered `Retry-After:
/// 86400` slept for a day and could not be stopped.
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(300);

/// The longest a blocking wait sleeps before checking whether its run was
/// stopped ([`set_wait_cancel`]).
const WAIT_SLICE: Duration = Duration::from_millis(250);

thread_local! {
    /// The flag that ends this thread's blocking waits (a background
    /// scraper worker: its run's stop flag).
    static WAIT_CANCEL: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// Ends the blocking waits ([`ScraperSearchHandle::wait`],
/// [`MDResolveHandle::wait`]) of this thread once `flag` is set: they
/// return the handle's status, still in progress.
pub fn set_wait_cancel(flag: Option<Arc<AtomicBool>>) {
    WAIT_CANCEL.with(|c| *c.borrow_mut() = flag);
}

/// A scraper request made on this thread wakes the main loop when it
/// ends ([`HttpReqOptions::wake_ui_when_done`]): the UI thread polls its
/// requests from the main loop, which may be waiting for events. A
/// background worker blocks on its requests instead (it set
/// [`set_wait_cancel`]): its requests wake nothing.
pub(crate) fn wakes_ui() -> bool {
    WAIT_CANCEL.with(|c| c.borrow().is_none())
}

/// The waits of this thread were cancelled.
fn wait_cancelled() -> bool {
    WAIT_CANCEL.with(|c| {
        c.borrow()
            .as_ref()
            .is_some_and(|f| f.load(Ordering::Acquire))
    })
}

/// `struct ScraperSearchParams`.
#[derive(Clone)]
pub struct ScraperSearchParams {
    pub system: SystemDataRef,
    pub game: FileDataRef,

    pub name_override: String,
    /// Batocera's `isManualScrape`: the search of the game's SCRAPE screen
    /// (`ScraperSearchComponent`), not the background scraper's. A `429`
    /// answer is then an error ("Requests limit exceeded") unless its
    /// `Retry-After` is 2 s at most (upstream e0048caf / 8daf3899).
    pub is_manual_scrape: bool,
}

/// What the engines read of a search: a copy of the game's and system's
/// data, built on the UI thread ([`ScraperQuery::new`]) and usable on any
/// thread. MiSTerStation addition (Batocera's engines read the
/// `FileData`, which here lives on the UI thread).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScraperQuery {
    /// The system searched in (`params.system->getName()`).
    pub system_name: String,
    /// Its platforms.
    pub platform_ids: Vec<PlatformId>,
    /// The root folder of the game's own system, where its media are
    /// saved ([`get_save_as_path`]).
    pub media_root: String,
    /// `getFullPath()`.
    pub path: String,
    /// `getFileName()`.
    pub file_name: String,
    /// `getCleanName()`.
    pub clean_name: String,
    /// `getDisplayName()`.
    pub display_name: String,
    /// `nameOverride`.
    pub name_override: String,
    /// What the ROM hash of a ScreenScraper search needs.
    pub rom: RomQueryParams,
    /// The game's media paths, by metadata key (only those set).
    pub media: Vec<(&'static str, String)>,
    /// The screen size, the largest size of the full-screen media
    /// ([`MediaResize::Screen`]).
    pub screen_size: (i32, i32),
    /// MiSTerStation: the search runs without anyone to choose among its
    /// results (the background scraper takes the first): an engine then
    /// gives only the results it is sure of (the local databases list near
    /// names for a manual search only).
    pub unattended: bool,
    /// [`ScraperSearchParams::is_manual_scrape`].
    pub is_manual_scrape: bool,
}

impl ScraperQuery {
    /// The query of a search, from the UI thread.
    pub fn new(params: &ScraperSearchParams) -> Self {
        let game = &params.game;
        let source = game.get_source_file_data();
        let path = game.get_full_path();

        let md = source.metadata.borrow();
        let media = MEDIA_KINDS
            .iter()
            .filter_map(|kind| {
                let value = md.get_opt(kind.key).unwrap_or("");
                (!value.is_empty()).then(|| (kind.key, value.to_owned()))
            })
            .collect();
        let rom = RomQueryParams {
            path: path.clone(),
            cached_md5: md.get("md5").to_owned(),
            cached_crc: md.get("crc32").to_owned(),
            from_zip_contents: hasher::should_extract_hashes_from_archives(&params.system),
            has_content_files: game.has_content_files(),
        };
        drop(md);

        Self {
            system_name: params.system.get_name().to_owned(),
            platform_ids: params.system.get_platform_ids().to_vec(),
            media_root: source.storage_root().to_owned(),
            file_name: game.get_file_name(),
            clean_name: game.get_clean_name(),
            display_name: game.get_display_name(),
            name_override: params.name_override.clone(),
            path,
            rom,
            media,
            screen_size: (renderer::get_screen_width(), renderer::get_screen_height()),
            unattended: false,
            is_manual_scrape: params.is_manual_scrape,
        }
    }

    /// The game's path for the media `key`, `""` when not set.
    pub fn media_path(&self, key: &str) -> &str {
        self.media
            .iter()
            .find(|(k, _)| *k == key)
            .map_or("", |(_, v)| v.as_str())
    }
}

/// Batocera's `struct ScraperSearchItem`: the URL of a media and its file
/// extension (`.png`) when the engine knows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScraperSearchItem {
    pub url: String,
    pub format: String,
}

impl ScraperSearchItem {
    pub fn new(url: impl Into<String>, format: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            format: format.into(),
        }
    }
}

/// `struct ScraperSearchResult`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScraperSearchResult {
    pub mdl: MetaDataList,
    /// The `image` media (Batocera's `urls[MetaDataId::Image]`).
    pub image_url: String,
    /// A small picture of the result shown while choosing it.
    pub thumbnail_url: String,

    /// Needed to pre-set the image type
    pub image_type: String,

    /// Batocera's `scraper`: the engine that gave the result.
    pub scraper: String,
    /// Batocera's `urls`: the other media, by metadata key.
    pub urls: BTreeMap<&'static str, ScraperSearchItem>,
    /// Batocera's `p2k`: the game's pad-to-key profile (ScreenScraper's
    /// `sp2kcfg`, PADTOKEY SETTINGS), written as its `.p2k.cfg`.
    pub p2k: String,
}

impl ScraperSearchResult {
    /// `ScraperSearchResult() : mdl(GAME_METADATA)`.
    pub fn new() -> Self {
        Self {
            mdl: MetaDataList::new(GameMetadata),
            image_url: String::new(),
            thumbnail_url: String::new(),
            image_type: String::new(),
            scraper: String::new(),
            urls: BTreeMap::new(),
            p2k: String::new(),
        }
    }

    /// `ScraperSearchResult(scraperName)`.
    pub fn with_scraper(scraper: &str) -> Self {
        Self {
            scraper: scraper.to_owned(),
            ..Self::new()
        }
    }

    /// Sets the URL of the media `key` (`image` is [`image_url`](Self::image_url)).
    pub fn set_url(&mut self, key: &'static str, url: &str, format: &str) {
        if key == "image" {
            self.image_url = url.to_owned();
            self.image_type = format.to_owned();
        } else {
            self.urls.insert(key, ScraperSearchItem::new(url, format));
        }
    }

    /// The URL and format of the media `key`, if any.
    pub fn media_url(&self, key: &str) -> Option<(&str, &str)> {
        if key == "image" {
            return (!self.image_url.is_empty())
                .then_some((self.image_url.as_str(), self.image_type.as_str()));
        }
        self.urls
            .get(key)
            .filter(|i| !i.url.is_empty())
            .map(|i| (i.url.as_str(), i.format.as_str()))
    }

    /// Forgets the URL of the media `key` (downloaded or kept).
    fn clear_url(&mut self, key: &str) {
        if key == "image" {
            self.image_url.clear();
        } else if let Some(item) = self.urls.get_mut(key) {
            item.url.clear();
        }
    }

    /// Batocera's `hasMedia()`: a media is to be downloaded.
    pub fn has_media(&self) -> bool {
        !self.image_url.is_empty() || self.urls.values().any(|i| !i.url.is_empty())
    }
}

impl Default for ScraperSearchResult {
    fn default() -> Self {
        Self::new()
    }
}

/// Batocera's `Scraper::ScraperMediaSource`: what an engine can give
/// (shared with the engines of `scraper_engine`).
pub use super::scraper_engine::MediaSource as ScraperMediaSource;

/// How a downloaded media is sized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaResize {
    /// To `ScraperResizeWidth` x `ScraperResizeHeight` (the list pictures).
    Thumb,
    /// To the screen size (the full-screen pictures). MiSTerStation:
    /// Batocera keeps them at their downloaded size (a 1080p fan art is
    /// 8 MB of texture when shown).
    Screen,
    /// Not resized, streamed to its file (videos, documents, maps).
    None,
}

/// A media a scraper fills: its metadata key, file suffix and folder
/// (Batocera's `getSaveAsPath`), and how it is sized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaKind {
    pub key: &'static str,
    pub suffix: &'static str,
    pub folder: &'static str,
    pub resize: MediaResize,
}

const fn kind(
    key: &'static str,
    suffix: &'static str,
    folder: &'static str,
    resize: MediaResize,
) -> MediaKind {
    MediaKind {
        key,
        suffix,
        folder,
        resize,
    }
}

/// The media a scraper fills, in the order they are downloaded
/// (Batocera's `MetaDataId` order).
///
/// Maps are kept at their size (the map viewer zooms into them), as in
/// Batocera.
pub const MEDIA_KINDS: &[MediaKind] = &[
    kind("image", "image", "images", MediaResize::Thumb),
    kind("video", "video", "videos", MediaResize::None),
    kind("marquee", "marquee", "images", MediaResize::Thumb),
    kind("thumbnail", "thumb", "images", MediaResize::Thumb),
    kind("fanart", "fanart", "images", MediaResize::Screen),
    kind("titleshot", "titleshot", "images", MediaResize::Thumb),
    kind("manual", "manual", "manuals", MediaResize::None),
    kind("magazine", "magazine", "magazines", MediaResize::None),
    kind("map", "map", "images", MediaResize::None),
    kind("bezel", "bezel", "images", MediaResize::Screen),
    kind("cartridge", "cartridge", "images", MediaResize::Thumb),
    kind("boxart", "box", "images", MediaResize::Thumb),
    kind("boxback", "boxback", "images", MediaResize::Screen),
    kind("wheel", "wheel", "images", MediaResize::Thumb),
];

/// The [`MediaKind`] of a metadata key.
pub fn media_kind(key: &str) -> Option<&'static MediaKind> {
    MEDIA_KINDS.iter().find(|k| k.key == key)
}

// So let me explain why I've abstracted this so heavily.
// There are two ways I can think of that you'd want to write a scraper.

// 1. Do some HTTP request(s) -> process it -> return the results
// 2. Do some local filesystem queries (an offline scraper) -> return the results

// The first way needs to be asynchronous while it's waiting for the HTTP request to return.
// The second doesn't.

// It would be nice if we could write it like this:
// search = generate_http_request(searchparams);
// wait_until_done(search);
// ... process search ...
// return results;

// We could do this if we used threads.  Right now ES doesn't because I'm pretty sure I'll fuck it up,
// and I'm not sure of the performance of threads on the Pi (single-core ARM).
// We could also do this if we used coroutines.
// I can't find a really good cross-platform coroutine library (x86/64/ARM Linux + Windows),
// and I don't want to spend more time chasing libraries than just writing it the long way once.

// So, I did it the "long" way.
// ScraperSearchHandle - one logical search, e.g. "search for mario"
// ScraperRequest - encapsulates some sort of asynchronous request that will ultimately return some results
// ScraperHttpRequest - implementation of ScraperRequest that waits on an HttpReq, then processes it with some processing function.

/// The results vector a search handle shares with its requests
/// (`std::vector<ScraperSearchResult>&`).
pub type ScraperResults = Rc<RefCell<Vec<ScraperSearchResult>>>;

/// The request queue of a search handle
/// (`std::queue<std::unique_ptr<ScraperRequest>>`).
pub type ScraperRequestQueue = Rc<RefCell<VecDeque<Box<dyn ScraperRequest>>>>;

/// The link a list request keeps to its queue
/// (`std::queue<...>* mRequestQueue`).
pub type WeakScraperRequestQueue = Weak<RefCell<VecDeque<Box<dyn ScraperRequest>>>>;

/// The MD5 of the ROM a ScreenScraper search computed, for the game's
/// `md5` metadata (Batocera sets it from the search).
pub type RomMd5 = Rc<RefCell<Option<String>>>;

/// `class ScraperRequest`: a scraper search gathers results from
/// (potentially multiple) ScraperRequests. `update()` (from
/// [`AsyncHandle`]) returns "true" once we're done.
pub trait ScraperRequest: AsyncHandle {
    /// Blocks until the request may have progressed (a worker thread
    /// waiting for it; never called on the UI thread).
    fn wait(&mut self) {
        std::thread::sleep(Duration::from_millis(10));
    }

    /// Batocera's `getErrorCode()`: the HTTP status of a failed request.
    fn error_code(&self) -> Option<u16> {
        None
    }
}

/// The pure virtual `ScraperHttpRequest::process` of a concrete request,
/// and Batocera's hooks.
pub trait ScraperHttpProcess {
    /// Batocera's `preProcess(response)`: a request the answer needs
    /// before being processed (Batocera's dependency queue; one here),
    /// given to [`set_dependency`](Self::set_dependency) once done.
    fn pre_process(&mut self, _content: &[u8]) -> Option<String> {
        None
    }

    /// The answer of the [`pre_process`](Self::pre_process) request
    /// (`None` when it failed: the answer is processed without it).
    fn set_dependency(&mut self, _content: Option<Vec<u8>>) {}

    /// MiSTerStation: whether [`process`](Self::process) may run now. The
    /// answer waits (the request staying in progress, polled, never
    /// blocking) until it is: ES blocks inside `process` instead
    /// (TheGamesDB's resources).
    fn is_ready(&mut self) -> bool {
        true
    }

    /// `process(req, results)`: `handle` is the request's own status
    /// (`setError`); `results` is the shared vector the request writes to
    /// (also handed to the requests a list request creates).
    fn process(&mut self, handle: &mut AsyncHandleBase, content: &[u8], results: &ScraperResults);
}

/// What a "429 too many requests" answer leads to
/// ([`OverQuota::on_too_many_requests`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TooManyRequests {
    /// A retry is scheduled.
    Retry,
    /// The request ends without result (Batocera: "Ignore error").
    GiveUp,
    /// A manual search: the request fails with [`REQUESTS_LIMIT_EXCEEDED`].
    LimitExceeded,
}

/// Batocera's error of a manual search the server asks to wait for more
/// than [`MANUAL_MAX_RETRY_DELAY`] (upstream 8daf3899).
pub const REQUESTS_LIMIT_EXCEEDED: &str = n_("Requests limit exceeded");

/// The longest wait a manual search retries after (upstream 8daf3899: 2 s;
/// it was 5 s, and the request then ended silently).
const MANUAL_MAX_RETRY_DELAY: Duration = Duration::from_millis(2000);

/// Batocera's 429 handling of a request: when to retry, how many times.
#[derive(Debug)]
pub(super) struct OverQuota {
    retry_count: u32,
    max_retries: u32,
    delay: Duration,
    /// The retry deadline, while waiting.
    until: Option<Instant>,
}

impl OverQuota {
    pub(super) fn new() -> Self {
        Self {
            retry_count: 0,
            max_retries: OVERQUOTA_RETRY_COUNT,
            delay: OVERQUOTA_RETRY_DELAY,
            until: None,
        }
    }

    /// A "429 too many requests" answer, with its `Retry-After`: retried
    /// after that delay (15 s without one), up to [`OVERQUOTA_RETRY_COUNT`]
    /// times in all. Batocera's `retryOn249()` (upstream e0048caf /
    /// 8daf3899): a `manual` search (the SCRAPE screen) fails with
    /// [`REQUESTS_LIMIT_EXCEEDED`] when the wait is over 2 s, so the user
    /// is told instead of waiting (Batocera retried once after a
    /// `Retry-After`; upstream now retries as without one).
    pub(super) fn on_too_many_requests(
        &mut self,
        retry_after: Option<Duration>,
        manual: bool,
    ) -> TooManyRequests {
        self.retry_count += 1;
        if self.retry_count >= self.max_retries {
            return TooManyRequests::GiveUp;
        }

        if let Some(delay) = retry_after {
            self.delay = delay;
        }
        // Error if remaining delay > 2 seconds
        if manual && self.delay > MANUAL_MAX_RETRY_DELAY {
            return TooManyRequests::LimitExceeded;
        }
        // Batocera bug fixed: any delay was waited for
        if self.delay > MAX_RETRY_AFTER {
            log::warn!(
                "REQ_429_TOOMANYREQUESTS : Retry-After of {} seconds, giving up",
                self.delay.as_secs()
            );
            return TooManyRequests::GiveUp;
        }

        log::debug!(
            "REQ_429_TOOMANYREQUESTS : Retrying in {} seconds",
            self.delay.as_millis()
        );
        self.until = Some(Instant::now() + self.delay);
        TooManyRequests::Retry
    }

    /// While a retry is scheduled: `Some(false)` until its deadline, then
    /// `Some(true)` once (retry now). `None` when no retry is scheduled.
    pub(super) fn poll(&mut self) -> Option<bool> {
        let until = self.until?;
        if Instant::now() < until {
            return Some(false);
        }
        self.until = None;
        log::debug!("REQ_429_TOOMANYREQUESTS : Retrying");
        Some(true)
    }

    /// The retry deadline, while waiting.
    #[cfg(test)]
    pub(super) fn retry_at(&self) -> Option<Instant> {
        self.until
    }

    /// Sleeps until the retry deadline, if any, or until the waits of
    /// this thread are cancelled (worker threads only).
    pub(super) fn wait(&self) -> bool {
        let Some(until) = self.until else {
            return false;
        };
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || wait_cancelled() {
                return true;
            }
            std::thread::sleep(left.min(WAIT_SLICE));
        }
    }
}

/// The request options of the scrapers (Batocera's defaults: its user
/// agent, a 10 s connection timeout, HTTP errors reported as such), waking
/// the main loop when the request ends on the UI thread ([`wakes_ui`]).
pub(crate) fn request_options() -> HttpReqOptions {
    HttpReqOptions {
        wake_ui_when_done: wakes_ui(),
        ..HttpReqOptions::default()
    }
}

/// The largest media streamed to a file (videos, manuals, magazines,
/// maps): ScreenScraper's scanned magazines and manuals reach a few
/// hundred MB, its videos tens; an endless answer stops here instead of
/// filling the card ([`HttpReqOptions::max_file_size`]).
const MAX_STREAMED_MEDIA_SIZE: u64 = 1024 * 1024 * 1024;

/// [`request_options`] streaming the body to `path`, its folders created;
/// `local`: a `file://` URL is read ([`reads_local_files`]).
fn streamed_options(path: &str, local: bool) -> HttpReqOptions {
    HttpReqOptions {
        output_filename: path.to_owned(),
        create_parent_directories: true,
        max_file_size: MAX_STREAMED_MEDIA_SIZE,
        allow_local_files: local,
        ..request_options()
    }
}

/// A scraper request ([`request_options`]).
fn request(url: &str) -> HttpReq {
    HttpReq::with_options(url, request_options())
}

/// The HTTP status code of an [`HttpStatus::HttpError`].
fn http_code(status: HttpStatus) -> Option<u16> {
    match status {
        HttpStatus::HttpError(code) => Some(code),
        _ => None,
    }
}

/// `class ScraperHttpRequest`: a single HTTP request that needs to be
/// processed to get the results.
pub struct ScraperHttpRequest<P: ScraperHttpProcess> {
    base: AsyncHandleBase,
    results: ScraperResults,
    /// The URL, until the request starts.
    url: String,
    /// The transfer, started by the first update (MiSTerStation: ES starts
    /// every request of a search at once; started in turn, the requests a
    /// search drops once it has results are never sent).
    req: Option<HttpReq>,
    processor: P,
    over_quota: OverQuota,
    /// Batocera's `mIsManualScrape` (see [`OverQuota::on_too_many_requests`]).
    manual: bool,
    error_code: Option<u16>,
    /// The main answer, while the dependency request runs.
    main_response: Option<Vec<u8>>,
    /// The answer to process, while the processor is not ready
    /// ([`ScraperHttpProcess::is_ready`]).
    ready_wait: Option<Vec<u8>>,
}

impl<P: ScraperHttpProcess> ScraperHttpRequest<P> {
    /// `ScraperHttpRequest(resultsWrite, url)`.
    pub fn new(results_write: &ScraperResults, url: &str, processor: P) -> Self {
        let mut base = AsyncHandleBase::new();
        base.set_status(AsyncHandleStatus::InProgress);
        Self {
            base,
            results: results_write.clone(),
            url: url.to_owned(),
            req: None,
            processor,
            over_quota: OverQuota::new(),
            manual: false,
            error_code: None,
            main_response: None,
            ready_wait: None,
        }
    }

    /// Batocera's `isManualScrape` constructor argument: the request of a
    /// manual search ([`ScraperSearchParams::is_manual_scrape`]).
    #[must_use]
    pub fn manual(mut self, manual: bool) -> Self {
        self.manual = manual;
        self
    }

    /// The concrete request.
    #[cfg(test)]
    pub fn processor(&self) -> &P {
        &self.processor
    }

    /// Starts the request to `url` (main, dependency, retry).
    fn start(&mut self, url: &str) {
        self.url = url.to_owned();
        self.req = Some(request(url));
    }

    /// The answer of the current request (main, or dependency) arrived.
    fn on_success(&mut self) {
        let content = self
            .req
            .as_ref()
            .map(|r| r.get_content().to_vec())
            .unwrap_or_default();

        if self.main_response.is_none() {
            if let Some(url) = self.processor.pre_process(&content) {
                self.main_response = Some(content);
                self.start(&url);
                return;
            }
            self.process_when_ready(content);
            return;
        }

        self.processor.set_dependency(Some(content));
        self.finish_with_dependency();
    }

    /// Processes the main answer once its dependency is done.
    fn finish_with_dependency(&mut self) {
        let main = self.main_response.take().unwrap_or_default();
        self.process_when_ready(main);
    }

    /// Processes `content` now, or keeps it until the processor is ready.
    fn process_when_ready(&mut self, content: Vec<u8>) {
        if !self.processor.is_ready() {
            self.ready_wait = Some(content);
            return;
        }
        self.base.set_status(AsyncHandleStatus::Done); // if process() has an error, status will be changed to ASYNC_ERROR
        self.processor
            .process(&mut self.base, &content, &self.results);
    }
}

impl<P: ScraperHttpProcess> AsyncHandle for ScraperHttpRequest<P> {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }

    /// `ScraperHttpRequest::update`.
    fn update(&mut self) {
        if let Some(content) = self.ready_wait.take() {
            self.process_when_ready(content);
            return;
        }

        match self.over_quota.poll() {
            Some(false) => return,
            Some(true) => {
                let url = self.url.clone();
                self.start(&url);
            }
            None => {}
        }

        if self.req.is_none() {
            let url = self.url.clone();
            self.start(&url);
        }
        let Some(req) = self.req.as_mut() else {
            return;
        };
        let status = req.status();
        let error_msg = req.get_error_msg();
        let retry_after = req.get_retry_after();

        // not ready yet
        if status == HttpStatus::InProgress {
            return;
        }

        if status == HttpStatus::Success {
            self.on_success();
            return;
        }

        // a dependency that failed: the main answer without it
        if self.main_response.is_some() && status != HttpStatus::HttpError(429) {
            log::warn!("ScraperHttpRequest dependency failed (status: {status}) - {error_msg}");
            self.processor.set_dependency(None);
            self.finish_with_dependency();
            return;
        }

        if status == HttpStatus::HttpError(429) {
            match self
                .over_quota
                .on_too_many_requests(retry_after, self.manual)
            {
                TooManyRequests::Retry => {}
                TooManyRequests::LimitExceeded => {
                    self.error_code = Some(429);
                    self.base.set_error(tr(REQUESTS_LIMIT_EXCEEDED));
                }
                // Ignore error
                TooManyRequests::GiveUp if self.main_response.is_some() => {
                    self.processor.set_dependency(None);
                    self.finish_with_dependency();
                }
                TooManyRequests::GiveUp => self.base.set_status(AsyncHandleStatus::Done),
            }
            return;
        }

        // Ignored error: not found is no result (ES bug fixed: ES took a
        // ScreenScraper "not found" page for an answer to parse, failed,
        // and the failure dropped the requests of the other platforms)
        if status == HttpStatus::HttpError(404) {
            self.base.set_status(AsyncHandleStatus::Done);
            return;
        }

        // everything else is some sort of error
        log::error!("ScraperHttpRequest network error (status: {status}) - {error_msg}");
        self.error_code = http_code(status);
        self.base.set_error(&error_msg);
    }
}

impl<P: ScraperHttpProcess> ScraperRequest for ScraperHttpRequest<P> {
    fn wait(&mut self) {
        if self.ready_wait.is_some() {
            std::thread::sleep(Duration::from_millis(10));
            return;
        }
        if !self.over_quota.wait()
            && let Some(req) = &mut self.req
        {
            req.wait();
        }
    }

    fn error_code(&self) -> Option<u16> {
        self.error_code
    }
}

/// `class ScraperSearchHandle`: a request to get a list of results.
pub struct ScraperSearchHandle {
    base: AsyncHandleBase,
    request_queue: ScraperRequestQueue,
    results: ScraperResults,
    error_code: Option<u16>,
    rom_md5: RomMd5,
}

impl Default for ScraperSearchHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl ScraperSearchHandle {
    /// `ScraperSearchHandle()`.
    pub fn new() -> Self {
        let mut base = AsyncHandleBase::new();
        base.set_status(AsyncHandleStatus::InProgress);
        Self {
            base,
            request_queue: Rc::new(RefCell::new(VecDeque::new())),
            results: Rc::new(RefCell::new(Vec::new())),
            error_code: None,
            rom_md5: Rc::new(RefCell::new(None)),
        }
    }

    /// `getResults()`: the status must not be in progress.
    pub fn get_results(&self) -> Ref<'_, Vec<ScraperSearchResult>> {
        debug_assert_ne!(self.base.get_status(), AsyncHandleStatus::InProgress);
        self.results.borrow()
    }

    /// `mRequestQueue`, for the generate functions.
    pub fn request_queue(&self) -> &ScraperRequestQueue {
        &self.request_queue
    }

    /// `mResults`, for the generate functions.
    pub fn results(&self) -> &ScraperResults {
        &self.results
    }

    /// The ROM MD5 the search computed, for the generate functions.
    pub fn rom_md5(&self) -> &RomMd5 {
        &self.rom_md5
    }

    /// Takes the ROM MD5 the search computed (the game's `md5` metadata).
    pub fn take_rom_md5(&self) -> Option<String> {
        self.rom_md5.borrow_mut().take()
    }

    /// Batocera's `getErrorCode()`: the HTTP status of the failed request.
    pub fn error_code(&self) -> Option<u16> {
        self.error_code
    }

    /// Blocks until the search is done or failed (worker threads only),
    /// waiting on the current request instead of polling. Returns
    /// [`AsyncHandleStatus::InProgress`] when the waits of this thread are
    /// cancelled ([`set_wait_cancel`]).
    pub fn wait(&mut self) -> AsyncHandleStatus {
        loop {
            let status = self.status();
            if status != AsyncHandleStatus::InProgress || wait_cancelled() {
                return status;
            }
            let front = self.request_queue.borrow_mut().pop_front();
            if let Some(mut req) = front {
                req.wait();
                self.request_queue.borrow_mut().push_front(req);
            }
        }
    }
}

impl AsyncHandle for ScraperSearchHandle {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }

    /// `ScraperSearchHandle::update`.
    ///
    /// ES bug fixed: only `ASYNC_DONE` returns early, so updating a handle
    /// that failed (its queue was emptied) turned it into `ASYNC_DONE`;
    /// `ScraperSearchComponent` polls `status()` twice, so every network,
    /// quota or credential error was shown as "NO GAMES FOUND". A failed
    /// search stays failed.
    ///
    /// Batocera: once a request gave results, the requests left (the other
    /// platforms of the system) are dropped.
    fn update(&mut self) {
        let status = self.base.get_status();
        if status == AsyncHandleStatus::Done || status == AsyncHandleStatus::Error {
            return;
        }

        // a request can add more requests to the queue while running,
        // so be careful with references into the queue
        let front = self.request_queue.borrow_mut().pop_front();
        if let Some(mut req) = front {
            let status = req.status();

            if status == AsyncHandleStatus::Error {
                // propagate error
                self.error_code = req.error_code();
                self.base.set_error(&req.get_status_string());

                // empty our queue
                self.request_queue.borrow_mut().clear();

                return;
            }

            if status == AsyncHandleStatus::Done {
                // If we have results, exit, else process the next request
                if !self.results.borrow().is_empty() {
                    self.request_queue.borrow_mut().clear();
                }
            } else {
                // status == ASYNC_IN_PROGRESS: still the front request
                self.request_queue.borrow_mut().push_front(req);
            }
        }

        // we finished without any errors!
        if self.request_queue.borrow().is_empty() {
            self.base.set_status(AsyncHandleStatus::Done);
        }
    }
}

/// `generate_scraper_requests_func` (ES's signature, the engines of
/// `scraper_engine`): fills the request queue and maybe the results. The
/// parameters hold the game and its system: such an engine runs on the UI
/// thread.
pub type GenerateScraperRequestsFunc =
    fn(&ScraperSearchParams, &ScraperRequestQueue, &ScraperResults);

/// The generate function of an engine reading a [`ScraperQuery`]: usable
/// on any thread (the background scraper's workers).
pub type GenerateQueryRequestsFunc = fn(&ScraperQuery, &ScraperSearchHandle);

/// How an engine makes its requests.
#[derive(Clone, Copy)]
pub enum ScraperGenerate {
    /// From a [`ScraperQuery`], on any thread (ScreenScraper, TheGamesDB).
    Query(GenerateQueryRequestsFunc),
    /// From the [`ScraperSearchParams`], on the UI thread (the engines of
    /// `scraper_engine`: HfsDB, IGDB, ArcadeDB).
    Params(GenerateScraperRequestsFunc),
}

/// How an engine tells the systems it knows.
#[derive(Clone, Copy)]
pub enum PlatformCheck {
    /// One of the system's platforms.
    Ids(fn(PlatformId) -> bool),
    /// The system itself (`scraper_engine::ScraperEngine::is_supported_platform`).
    System(fn(&SystemData) -> bool),
}

/// Batocera's `getThreadCount`: how many games may be scraped at once.
#[derive(Clone, Copy)]
pub enum ThreadCount {
    /// A fixed number (the service's rules).
    Fixed(usize),
    /// Asked to the service for the user's account (blocking: a worker
    /// thread calls it); `Err` with the message to show.
    Account(fn() -> Result<usize, String>),
}

/// Batocera's `class Scraper`: a scraping engine.
pub struct Scraper {
    /// The name in the settings and the menus.
    pub name: &'static str,
    /// `generateRequests`.
    pub generate: ScraperGenerate,
    /// `getSupportedMedias`.
    pub supported_medias: &'static [ScraperMediaSource],
    /// `isSupportedPlatform`.
    pub platforms: PlatformCheck,
    /// `getThreadCount`.
    pub thread_count: ThreadCount,
    /// Whether the engine is listed (an engine needing an account the user
    /// has not entered is hidden).
    pub is_available: fn() -> bool,
}

/// [`Scraper::is_available`] of the engines always listed.
pub fn always_available() -> bool {
    true
}

/// `Scraper::scrapers` (Batocera's order), first part: ScreenScraper and
/// TheGamesDB, which keep ES's developer credentials.
pub static SCRAPERS: [&Scraper; 2] = [&screen_scraper::SCRAPER, &games_db_json_scraper::SCRAPER];

/// The engines of `scraper_engine` (HfsDB, IGDB, ArcadeDB), after
/// ScreenScraper and TheGamesDB.
static ENGINE_SCRAPERS: LazyLock<Vec<Scraper>> = LazyLock::new(|| {
    scraper_engine::engines()
        .into_iter()
        .map(|e| Scraper {
            name: e.name,
            generate: ScraperGenerate::Params(e.generate),
            supported_medias: e.supported_medias,
            platforms: PlatformCheck::System(e.is_supported_platform),
            thread_count: ThreadCount::Fixed(e.max_threads.max(1) as usize),
            is_available: e.is_available,
        })
        .collect()
});

/// MiSTerStation's engines reading a database of their own (Degauss
/// parity): the MiSTer Game Artwork Databases and Libretro's, after
/// Batocera's.
pub static LOCAL_SCRAPERS: [&Scraper; 2] =
    [&mister_artwork_scraper::SCRAPER, &libretro_scraper::SCRAPER];

/// `Scraper::scrapers`: the listed engines, in Batocera's order, then
/// MiSTerStation's.
pub fn scrapers() -> impl Iterator<Item = &'static Scraper> {
    SCRAPERS
        .iter()
        .copied()
        .chain(ENGINE_SCRAPERS.iter())
        .chain(LOCAL_SCRAPERS.iter().copied())
        .filter(|s| (s.is_available)())
}

/// Whether the results of the engine `name` may name local files
/// (`file://` URLs of [`LOCAL_SCRAPERS`]): only theirs are read from the
/// card; a URL a server gives never is.
#[must_use]
pub fn reads_local_files(name: &str) -> bool {
    LOCAL_SCRAPERS.iter().any(|s| s.name == name)
}

/// MiSTerStation (the owner's decision of 2026-12-18): the engines a
/// manual search leaves out unless chosen. Libretro's first search of a
/// system downloads that system's database (up to 15 MB), which a manual
/// search should not do on its own; MiSTer Artwork reads the card and is
/// included like Batocera's engines.
pub const MANUAL_OPT_IN: [&str; 1] = [libretro_scraper::NAME];

/// The setting listing the engines of [`MANUAL_OPT_IN`] the user ticked in
/// INCLUDED SCRAPERS (`;`-separated, as Batocera's `DisabledManualScrapers`).
pub const ENABLED_MANUAL_SCRAPERS: &str = "EnabledManualScrapers";

/// Batocera's setting: the engines unticked in INCLUDED SCRAPERS.
pub const DISABLED_MANUAL_SCRAPERS: &str = "DisabledManualScrapers";

/// Whether `list` (`a;b;c`) names `name`.
fn lists(list: &str, name: &str) -> bool {
    list.split(';').any(|n| n == name)
}

/// Whether a manual search asks the engine `name` (INCLUDED SCRAPERS):
///
/// * named in `DisabledManualScrapers` (Batocera's exclusions, read as
///   Batocera reads them): no;
/// * an engine of [`MANUAL_OPT_IN`]: only when named in
///   `EnabledManualScrapers` (ticked) or when it is the engine SCRAPE FROM
///   selects (`Scraper`);
/// * any other engine: yes (Batocera: every engine not excluded).
///
/// A value saved before Libretro was opt-in reads the same for every other
/// engine; Libretro, not named in it (ticked, the former default), is then
/// left out unless it is the selected engine.
#[must_use]
pub fn in_manual_search(name: &str) -> bool {
    if lists(&settings::get_string(DISABLED_MANUAL_SCRAPERS), name) {
        return false;
    }
    !MANUAL_OPT_IN.contains(&name)
        || lists(&settings::get_string(ENABLED_MANUAL_SCRAPERS), name)
        || settings::get_string("Scraper") == name
}

/// INCLUDED SCRAPERS saved: `rows` are the engines listed, each with its
/// tick when the menu opened and now. Returns `DisabledManualScrapers` and
/// `EnabledManualScrapers` from their previous values `disabled` and
/// `enabled`:
///
/// * an engine not in [`MANUAL_OPT_IN`] is excluded when unticked (Batocera:
///   the exclusions are the unticked engines of the list);
/// * an opt-in engine whose tick did not change keeps what was saved (so
///   that it still follows SCRAPE FROM when never chosen); ticked, it is
///   named in `EnabledManualScrapers`; unticked, in `DisabledManualScrapers`
///   (left out even when selected).
#[must_use]
pub fn manual_scrapers_to_save(
    rows: &[(String, bool, bool)],
    disabled: &str,
    enabled: &str,
) -> (String, String) {
    let mut new_disabled: Vec<&str> = Vec::new();
    let mut new_enabled: Vec<&str> = enabled
        .split(';')
        .filter(|n| !n.is_empty() && !rows.iter().any(|(r, _, _)| r == n))
        .collect();
    for (name, shown, ticked) in rows {
        let name = name.as_str();
        if !MANUAL_OPT_IN.contains(&name) {
            if !ticked {
                new_disabled.push(name);
            }
            continue;
        }
        let (off, on) = if shown == ticked {
            (lists(disabled, name), lists(enabled, name))
        } else {
            (!ticked, *ticked)
        };
        if off {
            new_disabled.push(name);
        }
        if on {
            new_enabled.push(name);
        }
    }
    (new_disabled.join(";"), new_enabled.join(";"))
}

/// Forgets the databases [`LOCAL_SCRAPERS`] keep for the system being
/// scraped: called when a background run ends and when the manual search
/// screen closes, so that nothing stays in memory once scraping is over.
pub fn release_local_databases() {
    mister_artwork_scraper::release_cache();
    libretro_scraper::release_cache();
}

impl Scraper {
    /// `Scraper::getScraper(name)`: the engine `name`, the configured one
    /// (`Scraper` setting) when empty.
    pub fn get(name: &str) -> Option<&'static Scraper> {
        let name = if name.is_empty() {
            settings::get_string("Scraper")
        } else {
            name.to_owned()
        };
        scrapers().find(|s| s.name == name)
    }

    /// `isSupportedPlatform(system)`.
    pub fn is_supported_platform(&self, system: &SystemData) -> bool {
        match self.platforms {
            PlatformCheck::Ids(knows) => system.get_platform_ids().iter().any(|p| knows(*p)),
            PlatformCheck::System(supports) => supports(system),
        }
    }

    /// Whether a search can run off the UI thread (from a
    /// [`ScraperQuery`]).
    pub fn runs_on_any_thread(&self) -> bool {
        matches!(self.generate, ScraperGenerate::Query(_))
    }

    /// `isMediaSupported`. The pad-to-key profiles only on a Batocera
    /// installation, whose `batocera-evmapy` reads them (elsewhere the
    /// game's key mappings are not used).
    pub fn is_media_supported(&self, media: ScraperMediaSource) -> bool {
        self.supported_medias.contains(&media)
            && (media != ScraperMediaSource::PadToKey || crate::core::installation::is_batocera())
    }

    /// `search(params)` from a query: a new search, on any thread. An
    /// engine needing the parameters ([`ScraperGenerate::Params`]) gives
    /// an empty search: use [`search_params`](Self::search_params).
    pub fn search(&self, query: &ScraperQuery) -> Box<ScraperSearchHandle> {
        let handle = Box::new(ScraperSearchHandle::new());
        match self.generate {
            ScraperGenerate::Query(generate) => generate(query, &handle),
            ScraperGenerate::Params(_) => {
                log::error!("{}: a search needs the UI thread", self.name);
            }
        }
        handle
    }

    /// `search(params)`: a new search (on the UI thread).
    pub fn search_params(&self, params: &ScraperSearchParams) -> Box<ScraperSearchHandle> {
        match self.generate {
            ScraperGenerate::Query(_) => self.search(&ScraperQuery::new(params)),
            ScraperGenerate::Params(generate) => {
                let handle = Box::new(ScraperSearchHandle::new());
                generate(params, handle.request_queue(), handle.results());
                handle
            }
        }
    }

    /// `getThreadCount`.
    pub fn get_thread_count(&self) -> Result<usize, String> {
        match self.thread_count {
            ThreadCount::Fixed(count) => Ok(count),
            ThreadCount::Account(ask) => ask(),
        }
    }

    /// The media checks of `hasMissingMedia` / `hasAnyMedia`: the
    /// metadata key of each media the settings ask this engine for.
    pub fn wanted_media(&self) -> Vec<&'static str> {
        use ScraperMediaSource as M;
        let any = |medias: &[M]| medias.iter().any(|m| self.is_media_supported(*m));
        let mut keys = Vec::new();
        if any(&[
            M::Screenshot,
            M::Box2d,
            M::Box3d,
            M::Mix,
            M::TitleShot,
            M::FanArt,
        ]) && !settings::get_string("ScrapperImageSrc").is_empty()
        {
            keys.push("image");
        }
        if any(&[M::Box2d, M::Box3d]) && !settings::get_string("ScrapperThumbSrc").is_empty() {
            keys.push("thumbnail");
        }
        if any(&[M::Wheel, M::Marquee]) && !settings::get_string("ScrapperLogoSrc").is_empty() {
            keys.push("marquee");
        }
        let switches = [
            (M::Manual, "ScrapeManual", "manual"),
            (M::Map, "ScrapeMap", "map"),
            (M::FanArt, "ScrapeFanart", "fanart"),
            (M::Video, "ScrapeVideos", "video"),
            (M::BoxBack, "ScrapeBoxBack", "boxback"),
            (M::TitleShot, "ScrapeTitleShot", "titleshot"),
            (M::Cartridge, "ScrapeCartridge", "cartridge"),
            (M::Bezel169, "ScrapeBezel", "bezel"),
        ];
        for (media, setting, key) in switches {
            if self.is_media_supported(media) && settings::get_bool(setting) {
                keys.push(key);
            }
        }
        keys
    }

    /// `hasMissingMedia(file)`: a media the settings ask for is not set or
    /// its file is missing. `media(key)` gives the game's path.
    #[cfg(test)]
    pub fn has_missing_media(&self, media: &dyn Fn(&str) -> String) -> bool {
        has_missing_media(&self.wanted_media(), media)
    }

    /// `hasAnyMedia(file)`: a media the settings ask for exists.
    #[cfg(test)]
    pub fn has_any_media(&self, media: &dyn Fn(&str) -> String) -> bool {
        has_any_media(&self.wanted_media(), media)
    }
}

/// [`Scraper::has_missing_media`] for the media `keys` (see
/// [`Scraper::wanted_media`]).
pub fn has_missing_media(keys: &[&str], media: &dyn Fn(&str) -> String) -> bool {
    keys.iter().any(|key| {
        let path = media(key);
        path.is_empty() || !file_system_util::exists(&path)
    })
}

/// [`Scraper::has_any_media`] for the media `keys`.
pub fn has_any_media(keys: &[&str], media: &dyn Fn(&str) -> String) -> bool {
    keys.iter().any(|key| {
        let path = media(key);
        !path.is_empty() && file_system_util::exists(&path)
    })
}

/// `startScraperSearch`: will use the current scraper settings to pick the
/// result source.
pub fn start_scraper_search(params: &ScraperSearchParams) -> Box<ScraperSearchHandle> {
    let name = settings::get_string("Scraper");

    // Check if the Scraper in the settings still exists as a registered scraping source.
    match Scraper::get(&name) {
        None => {
            log::warn!("Configured scraper ({name}) unavailable, scraping aborted.");
            Box::new(ScraperSearchHandle::new())
        }
        Some(scraper) => scraper.search_params(params),
    }
}

/// `getScraperList`: returns a list of valid scraper names.
pub fn get_scraper_list() -> Vec<String> {
    scrapers().map(|s| s.name.to_owned()).collect()
}

/// `isValidConfiguredScraper`: returns true if the scraper configured in
/// the settings is still valid.
pub fn is_valid_configured_scraper() -> bool {
    Scraper::get("").is_some()
}

// -------------------------------------------------------------------------

// Meta data asset downloading stuff.

/// A media to download.
#[derive(Debug, Clone)]
struct MediaDownload {
    key: &'static str,
    url: String,
    path: String,
    resize: MediaResize,
}

/// `class MDResolveHandle`: downloads the media of a result, one after the
/// other (Batocera), and sets their paths in the result's metadata.
pub struct MDResolveHandle {
    base: AsyncHandleBase,
    result: ScraperSearchResult,
    pending: VecDeque<MediaDownload>,
    current: Option<(MediaDownload, Box<ImageDownloadHandle>)>,
    current_item: String,
    max_size: (i32, i32),
    screen_size: (i32, i32),
    error_code: Option<u16>,
    /// The result's engine reads local files ([`reads_local_files`]).
    local: bool,
}

/// `resolveMetaDataAssets`: resolves all metadata assets that need to be
/// downloaded.
pub fn resolve_meta_data_assets(
    result: &ScraperSearchResult,
    search: &ScraperSearchParams,
) -> Box<MDResolveHandle> {
    Box::new(MDResolveHandle::new(result, search))
}

/// The extension of a URL's file (`.png`), `""` when it has none: the
/// query and fragment are ignored.
///
/// ES quirk fixed: ES took everything from the URL's last `.` (query
/// included), so an image without type was saved as
/// `Mario-image.php?gameid=1&media=box-2D`.
pub fn url_extension(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let name = path.rsplit('/').next().unwrap_or("");
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[dot..].to_owned(),
        _ => String::new(),
    }
}

/// A media extension a scraper may give: `.` and 1 to 8 ASCII letters or
/// digits (`.png`, `.mp4`).
pub fn is_plain_extension(ext: &str) -> bool {
    ext.strip_prefix('.')
        .is_some_and(|e| (1..=8).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric()))
}

impl MDResolveHandle {
    /// `MDResolveHandle(result, search)`: every media of the result, the
    /// existing ones replaced (manual scraping).
    pub fn new(result: &ScraperSearchResult, search: &ScraperSearchParams) -> Self {
        Self::from_query(result, &ScraperQuery::new(search), true)
    }

    /// Batocera's `MDResolveHandle(result, search)` with
    /// `search.overWriteMedias`: with OVERWRITE MEDIAS (`ScrapeOverWrite`)
    /// off or `overwrite_medias` false, a media whose file exists (the
    /// game's, or the one it would be saved to) is kept instead of
    /// downloaded.
    pub fn from_query(
        result: &ScraperSearchResult,
        query: &ScraperQuery,
        overwrite_medias: bool,
    ) -> Self {
        let overwrite = settings::get_bool("ScrapeOverWrite") && overwrite_medias;

        let mut this = Self {
            base: AsyncHandleBase::new(),
            result: result.clone(),
            pending: VecDeque::new(),
            current: None,
            current_item: String::new(),
            max_size: (
                settings::get_int("ScraperResizeWidth"),
                settings::get_int("ScraperResizeHeight"),
            ),
            screen_size: query.screen_size,
            error_code: None,
            local: reads_local_files(&result.scraper),
        };

        for kind in MEDIA_KINDS {
            let Some((url, format)) = result.media_url(kind.key) else {
                continue;
            };

            if !overwrite {
                let current = query.media_path(kind.key);
                if !current.is_empty() && file_system_util::exists(current) {
                    this.result.mdl.set(kind.key, current);
                    this.result.clear_url(kind.key);
                    continue;
                }
            }

            // If we have a file extension returned by the scraper, then use it.
            // Otherwise, try to guess it by the name of the URL, which point to an image.
            // ES bug fixed: ES used the server's format as is, so a format
            // such as `png/../../x` made the file name a path out of the
            // media folder; only a plain extension is taken.
            let ext = if !is_plain_extension(format) {
                url_extension(url)
            } else {
                format.to_owned()
            };

            let path = get_save_as_path(query, kind, &ext);

            if !overwrite && file_system_util::exists(&path) {
                this.result.mdl.set(kind.key, path);
                this.result.clear_url(kind.key);
                continue;
            }

            this.pending.push_back(MediaDownload {
                key: kind.key,
                url: url.to_owned(),
                path,
                resize: kind.resize,
            });
        }

        this.start_next();
        this
    }

    /// Starts the next download, done when none is left.
    fn start_next(&mut self) {
        let Some(next) = self.pending.pop_front() else {
            self.current = None;
            self.base.set_status(AsyncHandleStatus::Done);
            return;
        };

        log::debug!(
            "downloadImageAsync : {} -> {}",
            redact::url(&next.url),
            next.path
        );
        let local = self.local && local_db::is_file_url(&next.url);
        let handle = match next.resize {
            MediaResize::Thumb => {
                ImageDownloadHandle::in_memory(&next.url, &next.path, self.max_size, false, local)
            }
            MediaResize::Screen => {
                ImageDownloadHandle::in_memory(&next.url, &next.path, self.screen_size, true, local)
            }
            MediaResize::None => ImageDownloadHandle::streamed_from(&next.url, &next.path, local),
        };
        self.current_item = next.key.to_owned();
        self.current = Some((next, Box::new(handle)));
    }

    /// `getResult()`.
    pub fn get_result(&self) -> &ScraperSearchResult {
        &self.result
    }

    /// Batocera's `getCurrentItem()`: the media being downloaded (its
    /// metadata key).
    pub fn get_current_item(&self) -> &str {
        &self.current_item
    }

    /// Batocera's `getErrorCode()`.
    pub fn error_code(&self) -> Option<u16> {
        self.error_code
    }

    /// Blocks until every download is done or one failed (worker threads
    /// only). Returns [`AsyncHandleStatus::InProgress`] when the waits of
    /// this thread are cancelled ([`set_wait_cancel`]).
    pub fn wait(&mut self) -> AsyncHandleStatus {
        loop {
            let status = self.status();
            if status != AsyncHandleStatus::InProgress || wait_cancelled() {
                return status;
            }
            if let Some((_, handle)) = &mut self.current {
                handle.wait();
            }
        }
    }
}

impl AsyncHandle for MDResolveHandle {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }

    /// `MDResolveHandle::update`.
    fn update(&mut self) {
        let status = self.base.get_status();
        if status == AsyncHandleStatus::Done || status == AsyncHandleStatus::Error {
            return;
        }

        let Some((download, handle)) = &mut self.current else {
            self.base.set_status(AsyncHandleStatus::Done);
            return;
        };

        match handle.status() {
            AsyncHandleStatus::InProgress => {}
            AsyncHandleStatus::Error => {
                self.error_code = handle.error_code();
                let error = handle.get_status_string();
                self.base.set_error(&error);
                self.current = None;
                self.pending.clear();
            }
            AsyncHandleStatus::Done => {
                let file = handle.get_image_file_name().to_owned();
                let key = download.key;
                if !file.is_empty() {
                    self.result.mdl.set(key, file);
                }
                self.result.clear_url(key);
                self.start_next();
            }
        }
    }
}

/// `class ImageDownloadHandle`: downloads a media to a file. An image to
/// resize is kept in memory, resized there and written once; anything
/// else streams to the file.
pub struct ImageDownloadHandle {
    base: AsyncHandleBase,
    req: HttpReq,
    save_path: String,
    max_width: i32,
    max_height: i32,
    /// The answer streams to `save_path` (not resized).
    streamed: bool,
    /// The picture fits within the maximum, its aspect ratio kept (ES
    /// stretches it to the maximum when both sides are given).
    fit: bool,
    over_quota: OverQuota,
    error_code: Option<u16>,
    /// A `file://` URL is read (a local engine's picture).
    local: bool,
}

/// Batocera's ScreenScraper media URL tweak (B12): an image to be resized
/// to a width (or height) is asked at that size, so the server scales it
/// (`&maxwidth=W`, or `&maxheight=H`; both for a box). Maps are left at
/// their size.
fn sized_media_url(url: &str, path: &str, max_width: i32, max_height: i32) -> String {
    let lower = path.to_ascii_lowercase();
    if !url.contains("screenscraper")
        || !(lower.ends_with(".jpg") || lower.ends_with(".png"))
        || url.contains("media=map")
    {
        return url.to_owned();
    }

    let separator = if url.contains('?') { '&' } else { '?' };
    match (max_width > 0, max_height > 0) {
        (true, true) => format!("{url}{separator}maxwidth={max_width}&maxheight={max_height}"),
        (true, false) => format!("{url}{separator}maxwidth={max_width}"),
        (false, true) => format!("{url}{separator}maxheight={max_height}"),
        (false, false) => url.to_owned(),
    }
}

/// Batocera's file extension of a `Content-Type` (S22): `image/x` is
/// `.x` (`.jpg` for `jpeg`, `.svg` for `svg+xml`), `video/x` is `.x`
/// (`.mov` for `quicktime`). Parameters (`; charset=...`) are ignored.
pub fn content_type_extension(content_type: &str) -> Option<String> {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if let Some(sub) = mime.strip_prefix("image/") {
        return match sub {
            "" => None,
            "jpeg" => Some(".jpg".to_owned()),
            "svg+xml" => Some(".svg".to_owned()),
            _ => Some(format!(".{sub}")),
        };
    }
    if let Some(sub) = mime.strip_prefix("video/") {
        return match sub {
            "" => None,
            "quicktime" => Some(".mov".to_owned()),
            _ => Some(format!(".{sub}")),
        };
    }
    None
}

/// `path` with its extension replaced (`changeExtension`).
fn change_extension(path: &str, extension: &str) -> String {
    let name_start = path.rfind('/').map_or(0, |i| i + 1);
    match path[name_start..].rfind('.') {
        Some(dot) if dot > 0 => format!("{}{extension}", &path[..name_start + dot]),
        _ => format!("{path}{extension}"),
    }
}

/// The extensions of the images [`ImageDownloadHandle`] resizes.
fn is_resizable_image(path: &str) -> bool {
    let ext = url_extension(path).to_ascii_lowercase();
    matches!(ext.as_str(), ".jpg" | ".jpeg" | ".png" | ".bmp" | ".gif")
}

impl ImageDownloadHandle {
    /// `ImageDownloadHandle(url, path, maxWidth, maxHeight)`: an image,
    /// resized to fit `max_width` x `max_height` (0: keep the aspect
    /// ratio; both 0: not resized).
    #[cfg(test)]
    pub fn new(url: &str, path: &str, max_width: i32, max_height: i32) -> Self {
        Self::in_memory(url, path, (max_width, max_height), false, false)
    }

    /// A picture shrunk to fit within `max_width` x `max_height`, its
    /// aspect ratio kept (the full-screen media).
    #[cfg(test)]
    pub fn fitted(url: &str, path: &str, max_width: i32, max_height: i32) -> Self {
        Self::in_memory(url, path, (max_width, max_height), true, false)
    }

    /// An image kept in memory, resized and written by the request's
    /// thread (see [`image_request`]).
    /// (`local`: a `file://` URL is read.)
    fn in_memory(url: &str, path: &str, max: (i32, i32), fit: bool, local: bool) -> Self {
        let (max_width, max_height) = max;
        let url = sized_media_url(url, path, max_width, max_height);
        Self {
            base: AsyncHandleBase::new(),
            save_path: path.to_owned(),
            max_width,
            max_height,
            req: image_request(&url, path, (max_width, max_height), fit, local),
            streamed: false,
            fit,
            over_quota: OverQuota::new(),
            error_code: None,
            local,
        }
    }

    /// A media streamed to `path` as it arrives (videos, documents): never
    /// held in memory, written to `<path>.tmp` and renamed once complete.
    #[cfg(test)]
    pub fn streamed(url: &str, path: &str) -> Self {
        Self::streamed_from(url, path, false)
    }

    /// [`streamed`](Self::streamed); `local`: a `file://` URL is read.
    fn streamed_from(url: &str, path: &str, local: bool) -> Self {
        Self {
            base: AsyncHandleBase::new(),
            save_path: path.to_owned(),
            max_width: 0,
            max_height: 0,
            req: HttpReq::with_options(url, streamed_options(path, local)),
            streamed: true,
            fit: false,
            over_quota: OverQuota::new(),
            error_code: None,
            local,
        }
    }

    fn restart(&mut self) {
        let url = self.req.get_url().to_owned();
        self.req = if self.streamed {
            HttpReq::with_options(&url, streamed_options(&self.save_path, self.local))
        } else {
            image_request(
                &url,
                &self.save_path,
                (self.max_width, self.max_height),
                self.fit,
                self.local,
            )
        };
    }

    /// Batocera's `getImageFileName()`: the file written (its extension
    /// may differ from the one asked, see [`content_type_extension`]),
    /// `""` when nothing was written (not found, not an image).
    pub fn get_image_file_name(&self) -> &str {
        &self.save_path
    }

    /// Batocera's `getErrorCode()`.
    pub fn error_code(&self) -> Option<u16> {
        self.error_code
    }

    /// Blocks until the download progressed (worker threads only).
    pub fn wait(&mut self) {
        if !self.over_quota.wait() {
            self.req.wait();
        }
    }

    /// The download succeeded: the file is written.
    fn finish(&mut self) {
        if !self.streamed {
            // written by the request's thread: its path, or nothing (not
            // an image)
            self.save_path = String::from_utf8_lossy(self.req.get_content()).into_owned();
            self.base.set_status(AsyncHandleStatus::Done);
            return;
        }

        let final_path = final_media_path(
            &self.save_path,
            self.req.get_response_header("Content-Type"),
        );
        if final_path != self.save_path && std::fs::rename(&self.save_path, &final_path).is_ok() {
            self.save_path = final_path;
        }
        file_system_util::note_file_created(&self.save_path);
        self.base.set_status(AsyncHandleStatus::Done);
    }
}

/// The path a media downloaded for `save_path` is saved to: its extension
/// replaced by the one of the response's `Content-Type` when they differ.
fn final_media_path(save_path: &str, content_type: Option<&str>) -> String {
    let ext = url_extension(save_path).to_ascii_lowercase();
    // Make sure extension is the good one, according to the response 'Content-Type'
    match content_type.and_then(content_type_extension) {
        Some(true_ext) if true_ext != ext => change_extension(save_path, &true_ext),
        _ => save_path.to_owned(),
    }
}

/// The request of an image kept in memory: its thread resizes the image
/// and writes it ([`save_image`]), its content is then the path written.
fn image_request(url: &str, save_path: &str, max: (i32, i32), fit: bool, local: bool) -> HttpReq {
    let save_path = save_path.to_owned();
    let log_url = redact::url(url).into_owned();
    HttpReq::with_options_then(
        url,
        HttpReqOptions {
            allow_local_files: local,
            ..request_options()
        },
        Box::new(move |headers, data| {
            let content_type = headers
                .iter()
                .rev()
                .find(|(name, _)| name.eq_ignore_ascii_case("Content-Type"))
                .map(|(_, value)| value.as_str());
            save_image(&save_path, content_type, &data, max, fit)
                .map(|written| {
                    written.unwrap_or_else(|error| {
                        log::warn!("Scraper: {error} ({log_url})");
                        String::new()
                    })
                })
                .map(String::into_bytes)
                .map_err(|error| (HttpStatus::FilestreamError, error.to_owned()))
        }),
    )
}

/// Saves the image `data` downloaded for `save_path`, on the request's
/// thread: resized to `max` (fitted within it with `fit`) and written to
/// its final path ([`final_media_path`]). `Ok(Ok(path))` the file written,
/// `Ok(Err(reason))` nothing written because `data` is not an image,
/// `Err` ES's text of a failed write.
///
/// MiSTerStation: the resize and the write (temporary file, sync, rename)
/// run on the download's thread, not in the UI's update (quality review
/// L16): the UI never waits on the card, and a written image is still
/// durable before it replaces the previous one.
fn save_image(
    save_path: &str,
    content_type: Option<&str>,
    data: &[u8],
    max: (i32, i32),
    fit: bool,
) -> Result<Result<String, String>, &'static str> {
    let final_path = final_media_path(save_path, content_type);
    let (max_width, max_height) = if fit {
        fit_within(data, max.0, max.1)
    } else {
        max
    };
    let resized = if is_resizable_image(&final_path) {
        match resize_image_data(data, &final_path, max_width, max_height) {
            Ok(resized) => resized,
            // not an image: nothing is written, the result gets no media
            // of this type (Batocera saves the answer as is)
            Err(error) => return Ok(Err(error)),
        }
    } else {
        None
    };
    let bytes = resized.as_deref().unwrap_or(data);

    write_file_replacing(&final_path, bytes)?;
    file_system_util::note_file_created(&final_path);
    Ok(Ok(final_path))
}

/// The maximum of [`resize_image_data`] that fits the picture `data`
/// within `max_width` x `max_height` keeping its aspect ratio: the width
/// or the height, the other one 0. Read from the picture's header only.
fn fit_within(data: &[u8], max_width: i32, max_height: i32) -> (i32, i32) {
    if max_width <= 0 || max_height <= 0 {
        return (max_width.max(0), max_height.max(0));
    }
    let dims = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()
        .and_then(|r| r.into_dimensions().ok());
    match dims {
        Some((w, h)) if w > 0 && h > 0 => {
            if u64::from(w) * max_height as u64 > u64::from(h) * max_width as u64 {
                (max_width, 0)
            } else {
                (0, max_height)
            }
        }
        _ => (max_width, max_height),
    }
}

/// Writes `bytes` to a temporary file next to `path` (see
/// [`temp_download_path`]) and renames it over `path` once complete: a
/// failure leaves `path` untouched. The error is ES's text.
fn write_file_replacing(path: &str, bytes: &[u8]) -> Result<(), &'static str> {
    let parent = file_system_util::get_parent(path);
    if !parent.is_empty() && !file_system_util::exists(&parent) {
        file_system_util::create_directory(&parent);
    }

    let tmp_path = temp_download_path(path);
    // ES bug fixed: ES tests `stream.bad()`, which a failed open does not
    // set (only failbit), so this error was never reported.
    let Ok(mut stream) = std::fs::File::create(&tmp_path) else {
        return Err("Failed to open image path to write. Permission error? Disk full?");
    };

    let written = stream
        .write_all(bytes)
        .and_then(|()| stream.flush())
        .and_then(|()| stream.sync_all());
    drop(stream); // stream.close()
    if written
        .and_then(|()| std::fs::rename(&tmp_path, path))
        .is_err()
    {
        let _ = std::fs::remove_file(&tmp_path);
        return Err("Failed to save image. Disk full?");
    }
    Ok(())
}

impl AsyncHandle for ImageDownloadHandle {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }

    /// `ImageDownloadHandle::update`.
    ///
    /// ES bug fixed: ES truncates the image at `mSavePath` as soon as the
    /// response arrives, before knowing whether it is an image: an error
    /// page or a short write destroyed the existing image. The file is
    /// replaced only by a complete, valid download.
    fn update(&mut self) {
        if self.base.get_status() != AsyncHandleStatus::InProgress {
            return;
        }

        match self.over_quota.poll() {
            Some(false) => return,
            Some(true) => self.restart(),
            None => {}
        }

        let status = self.req.status();
        match status {
            HttpStatus::InProgress => {}
            HttpStatus::Success => self.finish(),
            // the image could not be written (see `save_image`)
            HttpStatus::FilestreamError if !self.streamed => {
                self.base.set_error(&self.req.get_error_msg());
            }
            HttpStatus::HttpError(429) => {
                if self
                    .over_quota
                    .on_too_many_requests(self.req.get_retry_after(), false)
                    != TooManyRequests::Retry
                {
                    // Ignore error
                    self.save_path.clear();
                    self.base.set_status(AsyncHandleStatus::Done);
                }
            }
            HttpStatus::HttpError(404) => {
                // Ignored error: no such media
                self.save_path.clear();
                self.base.set_status(AsyncHandleStatus::Done);
            }
            _ => {
                self.error_code = http_code(status);
                let error = format!("Network error: {}", self.req.get_error_msg());
                self.base.set_error(&error);
            }
        }
    }
}

/// The temporary file an image is written to before it replaces
/// `save_path` (see [`ImageDownloadHandle`]): in the same folder (so that
/// the rename is atomic), `.tmp` inserted before the extension
/// (`Mario-image.png` -> `Mario-image.tmp.png`).
fn temp_download_path(save_path: &str) -> String {
    let name_start = save_path.rfind('/').map_or(0, |i| i + 1);
    match save_path[name_start..].rfind('.') {
        Some(dot) if dot > 0 => {
            let dot = name_start + dot;
            format!("{}.tmp{}", &save_path[..dot], &save_path[dot..])
        }
        _ => format!("{save_path}.tmp"),
    }
}

/// `downloadImageAsync`: will resize according to
/// `Settings::getInt("ScraperResizeWidth")` and
/// `Settings::getInt("ScraperResizeHeight")`.
#[cfg(test)]
pub fn download_image_async(url: &str, save_as: &str) -> Box<ImageDownloadHandle> {
    Box::new(ImageDownloadHandle::new(
        url,
        save_as,
        settings::get_int("ScraperResizeWidth"),
        settings::get_int("ScraperResizeHeight"),
    ))
}

/// The target size of [`resize_image`] for a `width` x `height` image: a
/// zero maximum keeps the aspect ratio (computed in `float`, truncated by
/// the `(int)` cast like ES).
pub fn resize_dimensions(width: f32, height: f32, max_width: i32, max_height: i32) -> (i32, i32) {
    let mut max_width = max_width;
    let mut max_height = max_height;
    if max_width == 0 {
        max_width = ((max_height as f32 / height) * width) as i32;
    } else if max_height == 0 {
        max_height = ((max_width as f32 / width) * height) as i32;
    }
    (max_width, max_height)
}

/// `FreeImage_GetFileType(path)`, then `FreeImage_GetFIFFromFilename(path)`.
fn detect_file_type(path: &str, data: Option<&[u8]>) -> Option<ImageFormat> {
    data.and_then(|d| image::guess_format(d).ok())
        .or_else(|| ImageFormat::from_path(path).ok())
}

/// The largest decoded image [`resize_image_data`] accepts (64 MiB, a
/// 4096 x 4096 RGBA picture): a larger one is refused rather than risking
/// the memory of a small board.
const MAX_DECODED_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

/// `FreeImage_Save(format, image, path)` with the default flags, to
/// memory.
fn encode_image(image: &DynamicImage, format: ImageFormat) -> Option<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    let ok = match format {
        // ES quirk: FreeImage_Rescale turns palettized images into 24/32
        // bits images, which its GIF plugin refuses to save.
        ImageFormat::Gif => false,
        // FreeImage's JPEG plugin saves 8 or 24 bits images, quality 75
        // (the `image` encoder's default)
        ImageFormat::Jpeg => match image {
            DynamicImage::ImageLuma8(_) | DynamicImage::ImageRgb8(_) => {
                image.write_to(&mut out, format).is_ok()
            }
            _ => DynamicImage::ImageRgb8(image.to_rgb8())
                .write_to(&mut out, format)
                .is_ok(),
        },
        _ => image.write_to(&mut out, format).is_ok(),
    };
    ok.then(|| out.into_inner())
}

/// Batocera's `resizeImage` on an image in memory (B12: no file is read
/// back): `Ok(None)` when there is nothing to do (no maximum, an empty
/// image, an image already within the maximum, or a format that cannot be
/// written back: the downloaded file is kept as is), `Ok(Some(data))` the
/// resized image in its format, `Err` when `data` is not a readable image.
///
/// FreeImage is replaced by the `image` crate: same detection order (file
/// content, then file name), same target size, bilinear (triangle)
/// filter, saved in the format it was read in. Batocera never enlarges an
/// image (ES did).
pub fn resize_image_data(
    data: &[u8],
    name: &str,
    max_width: i32,
    max_height: i32,
) -> Result<Option<Vec<u8>>, String> {
    // nothing to do
    if max_width == 0 && max_height == 0 {
        return Ok(None);
    }

    //detect the filetype
    let Some(format) = detect_file_type(name, Some(data)) else {
        return Err(format!("could not detect filetype for image \"{name}\""));
    };

    //make sure we can read this filetype first, then load it
    if !format.reading_enabled() {
        return Err(format!(
            "file format reading not supported for image \"{name}\""
        ));
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODED_IMAGE_BYTES);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|e| format!("could not read image \"{name}\": {e}"))?;

    let width = image.width() as f32;
    let height = image.height() as f32;
    if width == 0.0 || height == 0.0 {
        return Ok(None);
    }

    let (max_width, max_height) = resize_dimensions(width, height, max_width, max_height);

    if width <= max_width as f32 && height <= max_height as f32 {
        return Ok(None);
    }

    // FreeImage_Rescale fails with an empty target size
    if max_width <= 0 || max_height <= 0 {
        log::error!("Could not resize image! (not enough memory? invalid bitdepth?)");
        return Ok(None);
    }

    let image_rescaled =
        image.resize_exact(max_width as u32, max_height as u32, FilterType::Triangle);
    drop(image);

    match encode_image(&image_rescaled, format) {
        Some(encoded) => Ok(Some(encoded)),
        None => {
            log::error!("Failed to save resized image!");
            Ok(None)
        }
    }
}

/// `resizeImage`: you can pass 0 for width or height to keep aspect ratio.
/// Will overwrite the image at `path` with the new resized one. Returns
/// true if successful, false otherwise. See [`resize_image_data`].
#[cfg(test)]
pub fn resize_image(path: &str, max_width: i32, max_height: i32) -> bool {
    // nothing to do
    if max_width == 0 && max_height == 0 {
        return true;
    }

    let Ok(data) = std::fs::read(path) else {
        log::error!("Error - could not detect filetype for image \"{path}\"!");
        return false;
    };

    match resize_image_data(&data, path, max_width, max_height) {
        Ok(None) => true,
        Ok(Some(resized)) => write_file_replacing(path, &resized).is_ok(),
        Err(error) => {
            log::error!("Error - {error}!");
            false
        }
    }
}

/// Batocera's `getSaveAsPath(game, metadataId, extension)`:
/// `"<system folder>/<media folder>/<rom name>-<suffix><extension>"`
/// (`images/`, `videos/`, `manuals/`, `magazines/`), the media folder
/// created when missing. RetroPie saved its single image to
/// `~/.emulationstation/downloaded_images/<system>/`.
pub fn get_save_as_path(query: &ScraperQuery, kind: &MediaKind, extension: &str) -> String {
    let name = file_system_util::get_stem(&query.path) + "-" + kind.suffix;

    let mut path = query.media_root.clone() + "/" + kind.folder + "/";

    if !file_system_util::exists(&path) {
        file_system_util::create_directory(&path);
    }

    path += &name;
    path += extension;
    path
}

/// `Utils::String::removeHtmlTags`: the text of an HTML answer (tags
/// removed, `<br>` as line breaks), trimmed.
pub fn remove_html_tags(html: &str) -> String {
    let html = string_util::replace(html, "<br>", "\n");
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.trim().to_owned()
}

/// Helpers shared by the scraper tests: a local HTTP server serving
/// fixtures, a temporary home, and a game of a system.
#[cfg(test)]
pub(crate) mod test_util {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use crate::app::file_data::{FileData, FileDataRef, FileType};
    use crate::app::platform_id::PlatformId;
    use crate::app::system_data::{SystemData, SystemDataRef, SystemEnvironmentData};
    use crate::core::async_handle::{AsyncHandle, AsyncHandleStatus};
    use crate::core::settings;
    use crate::test_support::TempHome;

    use super::ScraperSearchParams;

    /// A route of a [`TestServer`].
    #[derive(Clone)]
    pub struct TestRoute {
        /// Answers the requests whose target (path and query) starts with this.
        pub prefix: String,
        pub status: u16,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
        /// Answers this many requests, then lets the next routes answer.
        pub times: Option<usize>,
    }

    impl TestRoute {
        pub fn ok(prefix: &str, body: impl Into<Vec<u8>>) -> Self {
            Self {
                prefix: prefix.to_owned(),
                status: 200,
                headers: Vec::new(),
                body: body.into(),
                times: None,
            }
        }

        pub fn status(mut self, status: u16) -> Self {
            self.status = status;
            self
        }

        pub fn header(mut self, name: &str, value: &str) -> Self {
            self.headers.push((name.to_owned(), value.to_owned()));
            self
        }

        pub fn times(mut self, times: usize) -> Self {
            self.times = Some(times);
            self
        }
    }

    /// A local HTTP/1.1 server: the first route whose prefix matches the
    /// request target (path and query) answers; anything else is a 404.
    /// `{base}` in a body is replaced with the server's address.
    pub struct TestServer {
        pub base: String,
        pub requests: Arc<Mutex<Vec<String>>>,
    }

    impl TestServer {
        pub fn start(routes: Vec<(String, Vec<u8>)>) -> Self {
            Self::start_with(
                routes
                    .into_iter()
                    .map(|(prefix, body)| TestRoute::ok(&prefix, body))
                    .collect(),
            )
        }

        pub fn start_with(routes: Vec<TestRoute>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let log = requests.clone();
            let routes: Vec<TestRoute> = routes
                .into_iter()
                .map(|mut r| {
                    if let Ok(text) = std::str::from_utf8(&r.body)
                        && text.contains("{base}")
                    {
                        r.body = text.replace("{base}", &base).into_bytes();
                    }
                    r
                })
                .collect();
            std::thread::spawn(move || {
                let mut routes = routes;
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut request = String::new();
                    if reader.read_line(&mut request).is_err() {
                        continue;
                    }
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                    }
                    let target = request.split(' ').nth(1).unwrap_or("/").to_owned();
                    log.lock().unwrap().push(target.clone());
                    let route = routes
                        .iter_mut()
                        .find(|r| target.starts_with(r.prefix.as_str()) && r.times != Some(0));
                    let (status, headers, body) = match route {
                        Some(r) => {
                            if let Some(t) = &mut r.times {
                                *t -= 1;
                            }
                            (r.status, r.headers.clone(), r.body.clone())
                        }
                        None => (404, Vec::new(), b"not found".to_vec()),
                    };
                    let reason = match status {
                        200 => "OK",
                        404 => "Not Found",
                        429 => "Too Many Requests",
                        _ => "Status",
                    };
                    let mut response = format!("HTTP/1.1 {status} {reason}\r\n");
                    for (name, value) in &headers {
                        response += &format!("{name}: {value}\r\n");
                    }
                    response += &format!(
                        "Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let mut response = response.into_bytes();
                    response.extend_from_slice(&body);
                    let _ = stream.write_all(&response);
                }
            });
            Self { base, requests }
        }

        pub fn requests(&self) -> Vec<String> {
            self.requests.lock().unwrap().clone()
        }
    }

    /// Polls `handle.status()` until it is not in progress.
    pub fn finish(handle: &mut dyn AsyncHandle) -> AsyncHandleStatus {
        let start = Instant::now();
        loop {
            let status = handle.status();
            if status != AsyncHandleStatus::InProgress {
                return status;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// A temporary home (the process-wide home path and settings are
    /// locked for the duration of the test).
    pub struct Home {
        _dir: TempHome,
        pub home: String,
    }

    pub fn home() -> Home {
        let dir = TempHome::new();
        let home = dir.path_str().to_owned();
        settings::set_bool("LocalArt", false);
        settings::set_bool("ScrapeRatings", true);
        settings::set_string("Scraper", "TheGamesDB");
        settings::set_int("ScraperResizeWidth", 400);
        settings::set_int("ScraperResizeHeight", 0);
        Home { _dir: dir, home }
    }

    /// A system (built as a collection: no ROM folder scan) and one of its
    /// games.
    pub fn game(
        system: &str,
        platforms: &[PlatformId],
        path: &str,
    ) -> (SystemDataRef, FileDataRef) {
        game_in(system, platforms, "/roms", path)
    }

    /// [`game`] with the system's folder `root`.
    pub fn game_in(
        system: &str,
        platforms: &[PlatformId],
        root: &str,
        path: &str,
    ) -> (SystemDataRef, FileDataRef) {
        let env = Rc::new(SystemEnvironmentData {
            start_path: root.to_owned(),
            platform_ids: platforms.to_vec(),
            ..SystemEnvironmentData::default()
        });
        let system = SystemData::new(system, system, env.clone(), system, true);
        let game = FileData::new(FileType::Game, path, &env, &system);
        (system, game)
    }

    pub fn params(
        system: &SystemDataRef,
        game: &FileDataRef,
        name_override: &str,
    ) -> ScraperSearchParams {
        ScraperSearchParams {
            system: system.clone(),
            game: game.clone(),
            name_override: name_override.to_owned(),
            is_manual_scrape: false,
        }
    }
}

#[cfg(test)]
mod tests;
