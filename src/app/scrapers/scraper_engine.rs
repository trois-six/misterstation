//! What the scraper engines added from Batocera (ArcadeDB, HfsDB, IGDB,
//! and the ScreenScraper additions) share, re-implemented from the
//! behavior of Batocera's `Scraper.{h,cpp}`:
//!
//! * [`ScraperEngine`]: the description of an engine (name, request
//!   generator, availability, supported platforms and media, threads), for
//!   the scraper registry ([`engines`]);
//! * [`MediaSource`]: Batocera's `Scraper::ScraperMediaSource`;
//! * [`EngineResult`] / [`push_result`]: a result with Batocera's media
//!   URLs (`ScraperSearchResult::urls`), handed to the search results;
//! * [`EngineHttpRequest`]: Batocera's `ScraperHttpRequest` (request
//!   options, `429 Too Many Requests` retried after `Retry-After`, `404`
//!   and I/O errors ending the request without result);
//! * [`TokenRequest`] and [`TokenCache`]: an access token fetched once,
//!   then reused for 30 minutes (Batocera's `ensureToken`), without
//!   blocking the thread that polls the search;
//! * [`DeferredRequest`]: work done on a worker thread (ROM hashing, MRA
//!   reading) before the HTTP requests are made.
//!
//! # Threads and cost
//!
//! Nothing here runs until a search is started: the engines are constant
//! tables, the token caches are empty thread-locals. A search polls its
//! requests from the thread that owns it (the UI thread, or a scraping
//! worker); HTTP transfers run on [`HttpReq`]'s thread, and a deferred
//! request's work on one short-lived thread. A request waiting to retry
//! after a `429` holds no thread: it compares an [`Instant`] when polled.
//!
//! # Differences from Batocera
//!
//! * Batocera fetches the access tokens of HfsDB and IGDB with a blocking
//!   `HttpReq::wait()` inside `generateRequests` (the UI thread, for a
//!   manual search); here the token request is the search's first request
//!   and queues the search requests once it has the token.
//! * Batocera's `ScraperSearchResult` carries a media map (`urls`) and
//!   the engine's name; [`push_result`] is where they reach the search
//!   results (see its documentation).

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread::LocalKey;
use std::time::{Duration, Instant};

use crate::app::system_data::SystemData;
use crate::core::async_handle::{AsyncHandle, AsyncHandleBase, AsyncHandleStatus};
use crate::core::http_req::{HttpReq, HttpReqOptions, Status as HttpStatus};
use crate::core::settings;

use super::scraper::{
    GenerateScraperRequestsFunc, ScraperRequest, ScraperRequestQueue, ScraperResults,
    ScraperSearchResult, WeakScraperRequestQueue, wakes_ui,
};

/// Batocera's `Scraper::ScraperMediaSource`: what an engine can scrape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum MediaSource {
    Screenshot = 1,
    Video = 2,
    Marquee = 3,
    Box2d = 4,
    Box3d = 5,
    FanArt = 6,
    TitleShot = 7,
    Cartridge = 8,
    Map = 9,
    Manual = 10,
    Wheel = 11,
    Mix = 12,
    BoxBack = 13,
    Magazine = 14,
    PadToKey = 15,
    Ratings = 16,
    Bezel169 = 17,
    ShortTitle = 18,
    Region = 19,
    WheelHd = 20,
}

/// A scraping engine (Batocera's `class Scraper` and its entry in
/// `Scraper::scrapers`).
#[derive(Clone, Copy)]
pub struct ScraperEngine {
    /// The name shown and saved in the `Scraper` setting.
    pub name: &'static str,
    /// `generateRequests`.
    pub generate: GenerateScraperRequestsFunc,
    /// Whether the engine is listed: an engine needing an account the
    /// user has not entered is hidden.
    pub is_available: fn() -> bool,
    /// `isSupportedPlatform(system)`.
    pub is_supported_platform: fn(&SystemData) -> bool,
    /// `getSupportedMedias()`.
    pub supported_medias: &'static [MediaSource],
    /// `getThreadCount()`: how many games may be scraped at once (the
    /// service's rules). ScreenScraper's count comes from the user's
    /// account instead, see `screen_scraper_extensions`.
    pub max_threads: u32,
}

impl ScraperEngine {
    /// `isMediaSupported(md)`.
    pub fn is_media_supported(&self, media: MediaSource) -> bool {
        self.supported_medias.contains(&media)
    }
}

impl std::fmt::Debug for ScraperEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScraperEngine")
            .field("name", &self.name)
            .field("supported_medias", &self.supported_medias)
            .field("max_threads", &self.max_threads)
            .finish_non_exhaustive()
    }
}

/// The engines of this layer, in the order of Batocera's
/// `Scraper::scrapers` (after ScreenScraper and TheGamesDB): HfsDB, IGDB,
/// ArcadeDB. The registry lists those whose `is_available()` is true.
pub fn engines() -> [&'static ScraperEngine; 3] {
    [
        &super::hfs_db_scraper::ENGINE,
        &super::igdb_scraper::ENGINE,
        &super::arcade_db_json_scraper::ENGINE,
    ]
}

/// The engine called `name` among [`engines`], if it is available.
pub fn find_engine(name: &str) -> Option<&'static ScraperEngine> {
    engines()
        .into_iter()
        .find(|e| e.name == name && (e.is_available)())
}

// Results ------------------------------------------------------------------

/// Batocera's `ScraperSearchItem`: a media URL and its file extension
/// (`.png`; empty when the URL tells).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaUrl {
    /// The metadata the media is saved to (`image`, `thumbnail`,
    /// `marquee`, `video`, `fanart`, `titleshot`, `manual`, `boxback`...).
    pub metadata: &'static str,
    pub url: String,
    pub format: String,
}

/// A result of an engine: the metadata, the engine's name and the media
/// URLs (Batocera's `ScraperSearchResult(scraperName)` with its `urls`).
#[derive(Debug, Clone)]
pub struct EngineResult {
    pub scraper: &'static str,
    pub result: ScraperSearchResult,
    pub medias: Vec<MediaUrl>,
}

impl EngineResult {
    pub fn new(scraper: &'static str) -> Self {
        Self {
            scraper,
            result: ScraperSearchResult::new(),
            medias: Vec::new(),
        }
    }

    /// `result.urls[metadata] = ScraperSearchItem(url, format)`: replaces
    /// the URL of that metadata.
    pub fn set_media(&mut self, metadata: &'static str, url: String, format: String) {
        match self.medias.iter_mut().find(|m| m.metadata == metadata) {
            Some(m) => {
                m.url = url;
                m.format = format;
            }
            None => self.medias.push(MediaUrl {
                metadata,
                url,
                format,
            }),
        }
    }

    /// The URL set for `metadata`.
    pub fn media(&self, metadata: &str) -> Option<&MediaUrl> {
        self.medias.iter().find(|m| m.metadata == metadata)
    }
}

/// Adds an engine's result to a search's results.
///
/// The result carries the engine's name and every media (`image` as
/// `image_url` / `image_type`, the others in `urls`), downloaded by the
/// scraper core's `MDResolveHandle`.
pub fn push_result(results: &mut Vec<ScraperSearchResult>, engine_result: EngineResult) {
    let EngineResult {
        scraper,
        mut result,
        medias,
    } = engine_result;
    result.scraper = scraper.to_owned();
    for media in medias {
        result.set_url(media.metadata, &media.url, &media.format);
    }
    results.push(result);
}

// Settings -----------------------------------------------------------------

/// The scraping options every engine reads (Batocera's settings), read
/// once per processed response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaOptions {
    /// `ScrapperImageSrc` (`ss`, `sstitle`, `box-2D`...).
    pub image_source: String,
    /// `ScrapperThumbSrc`.
    pub thumb_source: String,
    /// `ScrapperLogoSrc`.
    pub logo_source: String,
    pub title_shot: bool,
    pub videos: bool,
    pub manual: bool,
    pub fanart: bool,
    pub box_back: bool,
}

impl MediaOptions {
    /// The current settings.
    pub fn current() -> Self {
        Self {
            image_source: settings::get_string("ScrapperImageSrc"),
            thumb_source: settings::get_string("ScrapperThumbSrc"),
            logo_source: settings::get_string("ScrapperLogoSrc"),
            title_shot: settings::get_bool("ScrapeTitleShot"),
            videos: settings::get_bool("ScrapeVideos"),
            manual: settings::get_bool("ScrapeManual"),
            fanart: settings::get_bool("ScrapeFanart"),
            box_back: settings::get_bool("ScrapeBoxBack"),
        }
    }

    /// Whether a thumbnail is scraped: a source is set and differs from the
    /// image's.
    pub fn wants_thumbnail(&self) -> bool {
        !self.thumb_source.is_empty() && self.thumb_source != self.image_source
    }
}

// Requests -----------------------------------------------------------------

/// `OVERQUOTA_RETRY_DELAY`: the wait after a `429` without `Retry-After`.
pub const OVERQUOTA_RETRY_DELAY: Duration = Duration::from_millis(15000);
/// `OVERQUOTA_RETRY_COUNT`.
pub const OVERQUOTA_RETRY_COUNT: u32 = 5;
/// A manual search does not wait longer than this for a `Retry-After`.
const MANUAL_MAX_RETRY_DELAY: Duration = Duration::from_millis(5000);

/// What a processor gets with a successful response.
pub struct ProcessContext<'a> {
    /// The request's status (`setError`).
    pub handle: &'a mut AsyncHandleBase,
    /// The search's results.
    pub results: &'a ScraperResults,
    /// The search's queue, to add requests (`None` once the search is
    /// gone).
    pub queue: Option<ScraperRequestQueue>,
    /// `mUrl`.
    pub url: &'a str,
}

/// `ScraperHttpRequest::process` of an engine's request.
pub trait EngineProcess {
    /// Processes the body of a successful response. The request is done
    /// unless this sets an error.
    fn process(&mut self, ctx: ProcessContext<'_>, body: &[u8]);
}

/// Batocera's `ScraperHttpRequest`: one HTTP request (with options),
/// processed by `P` once successful.
///
/// * `429 Too Many Requests`: retried after `Retry-After` (once), else
///   after 15 s (up to 4 times); then the request ends without result.
///   With `retry_on_429` off (a manual search), a `Retry-After` over 5 s
///   ends it at once.
/// * `404` and I/O errors (no network, server errors over 500): the
///   request ends without result (Batocera quirk: the user sees no
///   result, the error is only logged).
/// * Other HTTP errors (`401`, `403`...): the search fails with the
///   server's message, HTML tags removed.
pub struct EngineHttpRequest<P: EngineProcess> {
    base: AsyncHandleBase,
    results: ScraperResults,
    queue: WeakScraperRequestQueue,
    url: String,
    options: HttpReqOptions,
    req: HttpReq,
    retry_count: u32,
    retry_at: Option<Instant>,
    over_quota_retry_delay: Duration,
    over_quota_retry_count: u32,
    retry_on_429: bool,
    processor: P,
}

impl<P: EngineProcess> EngineHttpRequest<P> {
    /// `ScraperHttpRequest(resultsWrite, url, options)`: starts the
    /// request.
    pub fn new(
        queue: &ScraperRequestQueue,
        results: &ScraperResults,
        url: &str,
        mut options: HttpReqOptions,
        processor: P,
    ) -> Self {
        // a request polled by the UI thread wakes the main loop when it ends
        options.wake_ui_when_done |= wakes_ui();
        let mut base = AsyncHandleBase::new();
        base.set_status(AsyncHandleStatus::InProgress);
        Self {
            base,
            results: results.clone(),
            queue: std::rc::Rc::downgrade(queue),
            url: url.to_owned(),
            req: HttpReq::with_options(url, options.clone()),
            options,
            retry_count: 0,
            retry_at: None,
            over_quota_retry_delay: OVERQUOTA_RETRY_DELAY,
            over_quota_retry_count: OVERQUOTA_RETRY_COUNT,
            retry_on_429: true,
            processor,
        }
    }

    /// `retryOn249()` (Batocera's name): whether a long `Retry-After` is
    /// waited for. True by default; HfsDB and IGDB turn it off for manual
    /// searches.
    pub fn with_retry_on_429(mut self, retry: bool) -> Self {
        self.retry_on_429 = retry;
        self
    }

    /// The concrete request.
    pub fn processor(&self) -> &P {
        &self.processor
    }

    /// `mUrl`.
    pub fn url(&self) -> &str {
        &self.url
    }
}

impl<P: EngineProcess> AsyncHandle for EngineHttpRequest<P> {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }

    /// `ScraperHttpRequest::update`.
    fn update(&mut self) {
        if let Some(at) = self.retry_at {
            if Instant::now() >= at {
                self.retry_at = None;
                log::debug!("REQ_429_TOOMANYREQUESTS : Retrying");
                self.req = HttpReq::with_options(&self.url, self.options.clone());
            }
            return;
        }

        let status = self.req.status();

        // not ready yet
        if status == HttpStatus::InProgress {
            return;
        }

        if status == HttpStatus::Success {
            self.base.set_status(AsyncHandleStatus::Done); // if process() has an error, status will be changed to ASYNC_ERROR
            let ctx = ProcessContext {
                handle: &mut self.base,
                results: &self.results,
                queue: self.queue.upgrade(),
                url: &self.url,
            };
            self.processor.process(ctx, self.req.get_content());
            return;
        }

        if status == HttpStatus::HttpError(429) {
            self.retry_count += 1;
            if self.retry_count >= self.over_quota_retry_count {
                self.base.set_status(AsyncHandleStatus::Done); // Ignore error
                return;
            }

            if let Some(delay) = self.req.get_retry_after() {
                self.over_quota_retry_count = 1;
                self.over_quota_retry_delay = delay;

                if !self.retry_on_429 && self.over_quota_retry_delay > MANUAL_MAX_RETRY_DELAY {
                    self.base.set_status(AsyncHandleStatus::Done); // Ignore error if delay > 5 seconds
                    return;
                }
                // Batocera bug fixed: any delay was waited for (see
                // `scraper::MAX_RETRY_AFTER`)
                if self.over_quota_retry_delay > super::scraper::MAX_RETRY_AFTER {
                    log::warn!(
                        "REQ_429_TOOMANYREQUESTS : Retry-After of {} seconds, giving up",
                        self.over_quota_retry_delay.as_secs()
                    );
                    self.base.set_status(AsyncHandleStatus::Done);
                    return;
                }
            }

            self.base.set_status(AsyncHandleStatus::InProgress);
            self.retry_at = Some(Instant::now() + self.over_quota_retry_delay);
            log::debug!(
                "REQ_429_TOOMANYREQUESTS : Retrying in {} seconds",
                self.over_quota_retry_delay.as_secs()
            );
            return;
        }

        // Ignored errors
        if status == HttpStatus::HttpError(404) || status == HttpStatus::IoError {
            self.base.set_status(AsyncHandleStatus::Done);
            return;
        }

        // Blocking errors
        log::error!(
            "ScraperHttpRequest network error (status: {status}) - {}",
            self.req.get_error_msg()
        );
        self.base
            .set_error(&remove_html_tags(&self.req.get_error_msg()));
    }
}

impl<P: EngineProcess> ScraperRequest for EngineHttpRequest<P> {}

/// A request that failed before it started (Batocera throws from
/// `generateRequests`, which stops a batch scrape with the message).
pub struct FailedRequest {
    base: AsyncHandleBase,
}

impl FailedRequest {
    pub fn new(error: &str) -> Self {
        let mut base = AsyncHandleBase::new();
        base.set_error(error);
        Self { base }
    }
}

impl AsyncHandle for FailedRequest {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }

    fn update(&mut self) {}
}

impl ScraperRequest for FailedRequest {}

/// Batocera's `INVALID CREDENTIALS` error (the token could not be had).
pub const INVALID_CREDENTIALS: &str = "INVALID CREDENTIALS";

/// How long a token is reused after its last use (Batocera: "make Token
/// expire after 30mn").
pub const TOKEN_LIFETIME: Duration = Duration::from_secs(1800);

/// An access token and when it was last used (Batocera's `mToken` and
/// `mTokenDate`), for the credentials it was obtained with.
#[derive(Debug, Default)]
pub struct TokenCache {
    entry: Option<(String, String, Instant)>,
}

impl TokenCache {
    pub const fn new() -> Self {
        Self { entry: None }
    }

    /// The token obtained with `credentials`, if it was used less than 30
    /// minutes ago; using it starts the 30 minutes again (Batocera sets
    /// `mTokenDate` at every search).
    pub fn get(&mut self, credentials: &str) -> Option<String> {
        self.get_at(credentials, Instant::now())
    }

    fn get_at(&mut self, credentials: &str, now: Instant) -> Option<String> {
        match &mut self.entry {
            Some((key, token, date))
                if key == credentials && now.saturating_duration_since(*date) < TOKEN_LIFETIME =>
            {
                *date = now;
                Some(token.clone())
            }
            _ => {
                self.entry = None;
                None
            }
        }
    }

    /// Stores the token obtained with `credentials`.
    pub fn set(&mut self, credentials: &str, token: String) {
        self.entry = Some((credentials.to_owned(), token, Instant::now()));
    }

    /// Forgets the token.
    pub fn clear(&mut self) {
        self.entry = None;
    }
}

/// What a [`TokenRequest`] does with the token: makes the search's
/// requests.
pub type WithToken = Box<dyn FnOnce(&str) -> Vec<Box<dyn ScraperRequest>>>;

/// Fetches an access token (Batocera's `ensureToken`), stores it in its
/// cache, then queues the requests made with it. Any failure (network,
/// refused credentials, no token in the answer) fails the search with
/// [`INVALID_CREDENTIALS`], as Batocera does.
pub struct TokenRequest {
    base: AsyncHandleBase,
    req: HttpReq,
    queue: WeakScraperRequestQueue,
    cache: &'static LocalKey<RefCell<TokenCache>>,
    credentials: String,
    parse: fn(&[u8]) -> Option<String>,
    then: Option<WithToken>,
}

impl TokenRequest {
    pub fn new(
        queue: &ScraperRequestQueue,
        url: &str,
        mut options: HttpReqOptions,
        cache: &'static LocalKey<RefCell<TokenCache>>,
        credentials: String,
        parse: fn(&[u8]) -> Option<String>,
        then: WithToken,
    ) -> Self {
        // a request polled by the UI thread wakes the main loop when it ends
        options.wake_ui_when_done |= wakes_ui();
        let mut base = AsyncHandleBase::new();
        base.set_status(AsyncHandleStatus::InProgress);
        Self {
            base,
            req: HttpReq::with_options(url, options),
            queue: std::rc::Rc::downgrade(queue),
            cache,
            credentials,
            parse,
            then: Some(then),
        }
    }
}

impl AsyncHandle for TokenRequest {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }

    fn update(&mut self) {
        let status = self.req.status();
        if status == HttpStatus::InProgress {
            return;
        }

        let token = if status == HttpStatus::Success {
            (self.parse)(self.req.get_content())
        } else {
            None
        };

        let Some(token) = token else {
            self.cache.with(|c| c.borrow_mut().clear());
            self.base.set_error(INVALID_CREDENTIALS);
            return;
        };

        self.cache
            .with(|c| c.borrow_mut().set(&self.credentials, token.clone()));
        if let (Some(then), Some(queue)) = (self.then.take(), self.queue.upgrade()) {
            let requests = then(&token);
            queue.borrow_mut().extend(requests);
        }
        self.base.set_status(AsyncHandleStatus::Done);
    }
}

impl ScraperRequest for TokenRequest {}

/// What a [`DeferredRequest`] does with the result of its work: makes the
/// search's requests (on the thread polling the search).
pub type ThenRequests<T> = Box<dyn FnOnce(T) -> Vec<Box<dyn ScraperRequest>>>;

/// Work that must not run on the thread polling the search (reading or
/// hashing a ROM) runs on a worker thread; its result then makes the
/// search's requests, queued behind this one.
pub struct DeferredRequest<T: Send + 'static> {
    base: AsyncHandleBase,
    rx: Option<Receiver<T>>,
    queue: WeakScraperRequestQueue,
    then: Option<ThenRequests<T>>,
}

impl<T: Send + 'static> DeferredRequest<T> {
    pub fn new(
        queue: &ScraperRequestQueue,
        work: impl FnOnce() -> T + Send + 'static,
        then: ThenRequests<T>,
    ) -> Self {
        let mut base = AsyncHandleBase::new();
        base.set_status(AsyncHandleStatus::InProgress);
        let (tx, rx) = std::sync::mpsc::channel();
        // polled by the UI thread: its end wakes the main loop
        let wake = wakes_ui();
        let spawned = std::thread::Builder::new()
            .name("scraper-prepare".to_owned())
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
            queue: std::rc::Rc::downgrade(queue),
            then: Some(then),
        }
    }
}

impl<T: Send + 'static> AsyncHandle for DeferredRequest<T> {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }

    fn update(&mut self) {
        let Some(rx) = &self.rx else {
            return;
        };
        let value = match rx.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                self.base.set_error("Unknown error");
                return;
            }
        };
        self.rx = None;
        if let (Some(then), Some(queue)) = (self.then.take(), self.queue.upgrade()) {
            let requests = then(value);
            queue.borrow_mut().extend(requests);
        }
        self.base.set_status(AsyncHandleStatus::Done);
    }
}

impl<T: Send + 'static> ScraperRequest for DeferredRequest<T> {}

// Helpers --------------------------------------------------------------------

/// Batocera's `Utils::String::removeHtmlTags`: removes every `<...>`, then
/// trims spaces, tabs and line breaks.
pub fn remove_html_tags(html: &str) -> String {
    let mut text = html.to_owned();
    let mut start = 0;
    while let Some(found) = text.get(start..).and_then(|t| t.find('<')) {
        let open = start + found;
        match text[open..].find('>') {
            Some(close) => {
                text.replace_range(open..=open + close, "");
                start = open;
            }
            None => break,
        }
    }
    text.trim_matches([' ', '\t', '\r', '\n']).to_owned()
}

/// Standard base64 (RFC 4648) with padding (`httplib`'s
/// `base64_encode`, for HTTP Basic authentication).
pub fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The URL an engine requests: its real address, or in tests the local
/// server ([`test_server::set_base`]) with the same path.
pub fn engine_url(url: &str) -> String {
    #[cfg(test)]
    if let Some(base) = test_server::base() {
        let after_scheme = url.find("://").map_or(0, |i| i + 3);
        let path = url[after_scheme..]
            .find('/')
            .map_or("", |i| &url[after_scheme + i..]);
        return base + path;
    }
    url.to_owned()
}

/// A local HTTP server answering the engines' requests in tests, recording
/// each request (method, target, headers, body).
#[cfg(test)]
pub(crate) mod test_server {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    thread_local! {
        static BASE: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    /// Sends the engines' requests to `base` (or to the real services).
    pub fn set_base(base: Option<String>) {
        BASE.with(|b| *b.borrow_mut() = base);
    }

    pub fn base() -> Option<String> {
        BASE.with(|b| b.borrow().clone())
    }

    /// An answer: status line, extra headers, body.
    #[derive(Debug, Clone)]
    pub struct Reply {
        pub status: &'static str,
        pub headers: Vec<String>,
        pub body: Vec<u8>,
    }

    impl Reply {
        pub fn ok(body: &[u8]) -> Self {
            Self {
                status: "200 OK",
                headers: Vec::new(),
                body: body.to_vec(),
            }
        }

        pub fn status(status: &'static str, body: &[u8]) -> Self {
            Self {
                status,
                headers: Vec::new(),
                body: body.to_vec(),
            }
        }

        pub fn header(mut self, header: &str) -> Self {
            self.headers.push(header.to_owned());
            self
        }
    }

    /// A recorded request.
    #[derive(Debug, Clone, Default)]
    pub struct Request {
        pub method: String,
        pub target: String,
        /// Header lines as received (`Name: value`).
        pub headers: Vec<String>,
        pub body: String,
    }

    impl Request {
        /// The value of a header (case-insensitive name).
        pub fn header(&self, name: &str) -> Option<&str> {
            self.headers.iter().find_map(|h| {
                let (n, v) = h.split_once(':')?;
                n.trim().eq_ignore_ascii_case(name).then(|| v.trim())
            })
        }
    }

    /// The server: the first route whose prefix matches the target
    /// answers with its replies in turn (the last one repeats); anything
    /// else is a 404.
    pub struct Server {
        pub base: String,
        requests: Arc<Mutex<Vec<Request>>>,
    }

    impl Server {
        pub fn start(routes: Vec<(&str, Vec<Reply>)>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let log = requests.clone();
            let routes: Vec<(String, Vec<Reply>)> =
                routes.into_iter().map(|(p, r)| (p.to_owned(), r)).collect();
            std::thread::spawn(move || {
                let mut served: HashMap<usize, usize> = HashMap::new();
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() {
                        continue;
                    }
                    let mut parts = line.split(' ');
                    let mut request = Request {
                        method: parts.next().unwrap_or("").to_owned(),
                        target: parts.next().unwrap_or("/").to_owned(),
                        ..Request::default()
                    };
                    loop {
                        let mut header = String::new();
                        if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" {
                            break;
                        }
                        request.headers.push(header.trim_end().to_owned());
                    }
                    let length: usize = request
                        .header("Content-Length")
                        .and_then(|l| l.parse().ok())
                        .unwrap_or(0);
                    let mut body = vec![0; length];
                    let _ = reader.read_exact(&mut body);
                    request.body = String::from_utf8_lossy(&body).into_owned();

                    let route = routes
                        .iter()
                        .position(|(prefix, _)| request.target.starts_with(prefix.as_str()));
                    log.lock().unwrap().push(request);
                    let reply = match route {
                        Some(i) => {
                            let n = served.entry(i).or_default();
                            let replies = &routes[i].1;
                            let reply = replies[(*n).min(replies.len() - 1)].clone();
                            *n += 1;
                            reply
                        }
                        None => Reply::status("404 Not Found", b"not found"),
                    };
                    let mut response = format!("HTTP/1.1 {}\r\n", reply.status);
                    for header in &reply.headers {
                        response += header;
                        response += "\r\n";
                    }
                    response += &format!(
                        "Content-Length: {}\r\nConnection: close\r\n\r\n",
                        reply.body.len()
                    );
                    let mut response = response.into_bytes();
                    response.extend_from_slice(&reply.body);
                    let _ = stream.write_all(&response);
                }
            });
            set_base(Some(base.clone()));
            Self { base, requests }
        }

        pub fn requests(&self) -> Vec<Request> {
            self.requests.lock().unwrap().clone()
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            set_base(None);
        }
    }

    /// A fixture of `tests/fixtures/scrapers/`.
    pub fn fixture(name: &str) -> Vec<u8> {
        let path = format!(
            "{}/tests/fixtures/scrapers/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::test_server::{Reply, Server};
    use super::*;
    use crate::app::scrapers::scraper::test_util::finish;
    use std::rc::Rc;

    /// Records the bodies it is given.
    struct Echo;

    impl EngineProcess for Echo {
        fn process(&mut self, ctx: ProcessContext<'_>, body: &[u8]) {
            if body == b"fail" {
                ctx.handle.set_error("failed");
                return;
            }
            let mut r = EngineResult::new("Echo");
            r.result
                .mdl
                .set("name", String::from_utf8_lossy(body).into_owned());
            push_result(&mut ctx.results.borrow_mut(), r);
        }
    }

    fn run(server: &Server, path: &str, retry_on_429: bool) -> (AsyncHandleBase, Vec<String>) {
        let queue = ScraperRequestQueue::default();
        let results = ScraperResults::default();
        let mut req = EngineHttpRequest::new(
            &queue,
            &results,
            &format!("{}{path}", server.base),
            HttpReqOptions::default(),
            Echo,
        )
        .with_retry_on_429(retry_on_429);
        finish(&mut req);
        let names = results
            .borrow()
            .iter()
            .map(|r| r.mdl.get("name").to_owned())
            .collect();
        (req.base().clone(), names)
    }

    #[test]
    fn http_request_statuses() {
        let server = Server::start(vec![
            ("/ok", vec![Reply::ok(b"game")]),
            ("/fail", vec![Reply::ok(b"fail")]),
            (
                "/denied",
                vec![Reply::status(
                    "403 Forbidden",
                    b"<html><body><p>Bad <b>login</b></p></body></html>",
                )],
            ),
            ("/down", vec![Reply::status("503 Service Unavailable", b"")]),
            (
                "/busy",
                vec![
                    Reply::status("429 Too Many Requests", b"").header("Retry-After: 0"),
                    Reply::ok(b"later"),
                ],
            ),
            (
                "/always-busy",
                vec![Reply::status("429 Too Many Requests", b"").header("Retry-After: 0")],
            ),
            (
                "/slow",
                vec![Reply::status("429 Too Many Requests", b"").header("Retry-After: 60")],
            ),
        ]);

        let (base, names) = run(&server, "/ok", true);
        assert_eq!(base.get_status(), AsyncHandleStatus::Done);
        assert_eq!(names, ["game"]);

        // the processor's error
        let (base, names) = run(&server, "/fail", true);
        assert_eq!(base.get_status(), AsyncHandleStatus::Error);
        assert_eq!(base.get_error(), "failed");
        assert!(names.is_empty());

        // 404 and server errors: done without result
        for path in ["/missing", "/down"] {
            let (base, names) = run(&server, path, true);
            assert_eq!(base.get_status(), AsyncHandleStatus::Done, "{path}");
            assert!(names.is_empty());
        }

        // other HTTP errors fail with the page's text
        let (base, _) = run(&server, "/denied", true);
        assert_eq!(base.get_status(), AsyncHandleStatus::Error);
        assert_eq!(base.get_error(), "HTTP status 403\r\nBad login");

        // 429: retried after Retry-After
        let (base, names) = run(&server, "/busy", true);
        assert_eq!(base.get_status(), AsyncHandleStatus::Done);
        assert_eq!(names, ["later"]);
        // with Retry-After, a single retry, then nothing
        let (base, names) = run(&server, "/always-busy", true);
        assert_eq!(base.get_status(), AsyncHandleStatus::Done);
        assert!(names.is_empty());
        let count = |p: &str| server.requests().iter().filter(|r| r.target == p).count();
        assert_eq!(count("/always-busy"), 2);
        // a manual search does not wait 60 s
        let (base, _) = run(&server, "/slow", false);
        assert_eq!(base.get_status(), AsyncHandleStatus::Done);
        assert_eq!(count("/slow"), 1);
    }

    #[test]
    fn retry_waits_without_blocking() {
        let server = Server::start(vec![(
            "/slow",
            vec![Reply::status("429 Too Many Requests", b"").header("Retry-After: 60")],
        )]);
        let queue = ScraperRequestQueue::default();
        let results = ScraperResults::default();
        let mut req = EngineHttpRequest::new(
            &queue,
            &results,
            &format!("{}/slow", server.base),
            HttpReqOptions::default(),
            Echo,
        );
        let start = Instant::now();
        while req.retry_at.is_none() {
            assert_eq!(req.status(), AsyncHandleStatus::InProgress);
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(2));
        }
        // polling returns at once while waiting
        let poll = Instant::now();
        for _ in 0..100 {
            assert_eq!(req.status(), AsyncHandleStatus::InProgress);
        }
        assert!(poll.elapsed() < Duration::from_secs(1));
        assert!(req.retry_at.unwrap() > Instant::now() + Duration::from_secs(50));
    }

    #[test]
    fn very_long_retry_waits_give_up() {
        // Batocera bug fixed: a day-long Retry-After was waited for
        let server = Server::start(vec![(
            "/slow",
            vec![Reply::status("429 Too Many Requests", b"").header("Retry-After: 301")],
        )]);
        let queue = ScraperRequestQueue::default();
        let results = ScraperResults::default();
        let mut req = EngineHttpRequest::new(
            &queue,
            &results,
            &format!("{}/slow", server.base),
            HttpReqOptions::default(),
            Echo,
        );
        let start = Instant::now();
        while req.status() == AsyncHandleStatus::InProgress {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(req.status(), AsyncHandleStatus::Done);
        assert!(req.retry_at.is_none());
    }

    #[test]
    fn token_cache_expiry() {
        let mut cache = TokenCache::new();
        assert_eq!(cache.get("a"), None);
        cache.set("a", "tok".to_owned());
        assert_eq!(cache.get("a").as_deref(), Some("tok"));
        // other credentials: no token, and the old one is forgotten
        assert_eq!(cache.get("b"), None);
        assert_eq!(cache.get("a"), None);

        cache.set("a", "tok".to_owned());
        let set_at = cache.entry.as_ref().unwrap().2;
        // each use restarts the 30 minutes
        let later = set_at + Duration::from_secs(1700);
        assert!(cache.get_at("a", later).is_some());
        assert!(
            cache
                .get_at("a", later + Duration::from_secs(1700))
                .is_some()
        );
        assert!(
            cache
                .get_at("a", later + Duration::from_secs(1700 + 1800))
                .is_none()
        );
    }

    thread_local! {
        static TEST_TOKENS: RefCell<TokenCache> = const { RefCell::new(TokenCache::new()) };
    }

    fn parse_token(body: &[u8]) -> Option<String> {
        let s = std::str::from_utf8(body).ok()?;
        s.strip_prefix("token=").map(str::to_owned)
    }

    #[test]
    fn token_request() {
        let server = Server::start(vec![
            ("/good", vec![Reply::ok(b"token=abc")]),
            ("/bad", vec![Reply::ok(b"nope")]),
        ]);
        let queue = ScraperRequestQueue::default();
        let results = ScraperResults::default();
        let made = Rc::new(RefCell::new(String::new()));
        let made2 = made.clone();
        let mut req = TokenRequest::new(
            &queue,
            &format!("{}/good", server.base),
            HttpReqOptions::default(),
            &TEST_TOKENS,
            "creds".to_owned(),
            parse_token,
            Box::new(move |token| {
                *made2.borrow_mut() = token.to_owned();
                vec![Box::new(FailedRequest::new("next")) as Box<dyn ScraperRequest>]
            }),
        );
        assert_eq!(finish(&mut req), AsyncHandleStatus::Done);
        assert_eq!(*made.borrow(), "abc");
        assert_eq!(queue.borrow().len(), 1);
        assert_eq!(
            TEST_TOKENS.with(|c| c.borrow_mut().get("creds")).as_deref(),
            Some("abc")
        );

        let mut req = TokenRequest::new(
            &queue,
            &format!("{}/bad", server.base),
            HttpReqOptions::default(),
            &TEST_TOKENS,
            "creds".to_owned(),
            parse_token,
            Box::new(|_| Vec::new()),
        );
        assert_eq!(finish(&mut req), AsyncHandleStatus::Error);
        assert_eq!(req.base().get_error(), INVALID_CREDENTIALS);
        assert_eq!(TEST_TOKENS.with(|c| c.borrow_mut().get("creds")), None);
        drop(results);
    }

    #[test]
    fn deferred_request() {
        let queue = ScraperRequestQueue::default();
        let mut req = DeferredRequest::new(
            &queue,
            || 41 + 1,
            Box::new(|v: i32| {
                vec![Box::new(FailedRequest::new(&v.to_string())) as Box<dyn ScraperRequest>]
            }),
        );
        assert_eq!(finish(&mut req), AsyncHandleStatus::Done);
        let mut queued = queue.borrow_mut().pop_front().unwrap();
        assert_eq!(queued.base().get_error(), "42");
        assert_eq!(queued.status(), AsyncHandleStatus::Error);
    }

    #[test]
    fn media_results() {
        let mut r = EngineResult::new("X");
        r.set_media("image", "a".to_owned(), ".png".to_owned());
        r.set_media("image", "b".to_owned(), String::new());
        r.set_media("video", "v".to_owned(), String::new());
        assert_eq!(r.medias.len(), 2);
        assert_eq!(r.media("image").unwrap().url, "b");
        let mut results = Vec::new();
        push_result(&mut results, r);
        assert_eq!(results[0].image_url, "b");
        assert_eq!(results[0].image_type, "");
    }

    #[test]
    fn helpers() {
        assert_eq!(remove_html_tags(" <p>a <b>b</b></p>\t"), "a b");
        assert_eq!(remove_html_tags("a < b"), "a < b");
        assert_eq!(remove_html_tags(""), "");
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"user:p@ss"), "dXNlcjpwQHNz");
        assert_eq!(
            engine_url("https://api.igdb.com/v4/games"),
            "https://api.igdb.com/v4/games"
        );
        test_server::set_base(Some("http://h:1".to_owned()));
        assert_eq!(
            engine_url("https://api.igdb.com/v4/games"),
            "http://h:1/v4/games"
        );
        assert_eq!(engine_url("http://adb.arcadeitalia.net"), "http://h:1");
        test_server::set_base(None);
    }

    #[test]
    fn engine_list() {
        let names: Vec<_> = engines().iter().map(|e| e.name).collect();
        assert_eq!(names, ["HfsDB", "IGDB", "ArcadeDB"]);
        for engine in engines() {
            assert!(engine.max_threads >= 1);
            assert!(!engine.supported_medias.is_empty());
        }
    }
}
