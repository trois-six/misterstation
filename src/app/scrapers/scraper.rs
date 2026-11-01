//! Port of `es-app/src/scrapers/Scraper.{h,cpp}`: the scraper search
//! handles, the registry of scraping sources, and the download of the
//! scraped media.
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

use std::cell::{Ref, RefCell};
use std::collections::VecDeque;
use std::io::Write;
use std::rc::{Rc, Weak};

use image::{DynamicImage, ImageFormat, imageops::FilterType};

use crate::app::file_data::FileDataRef;
use crate::app::meta_data::{GameMetadata, MetaDataList};
use crate::app::system_data::SystemDataRef;
use crate::core::async_handle::{AsyncHandle, AsyncHandleBase, AsyncHandleStatus};
use crate::core::http_req::{HttpReq, Status as HttpStatus};
use crate::core::settings;
use crate::core::utils::file_system_util;

use super::games_db_json_scraper::thegamesdb_generate_json_scraper_requests;
use super::screen_scraper::screenscraper_generate_scraper_requests;

pub const MAX_SCRAPER_RESULTS: usize = 7;

/// `struct ScraperSearchParams`.
#[derive(Clone)]
pub struct ScraperSearchParams {
    pub system: SystemDataRef,
    pub game: FileDataRef,

    pub name_override: String,
}

/// `struct ScraperSearchResult`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScraperSearchResult {
    pub mdl: MetaDataList,
    pub image_url: String,
    pub thumbnail_url: String,

    /// Needed to pre-set the image type
    pub image_type: String,
}

impl ScraperSearchResult {
    /// `ScraperSearchResult() : mdl(GAME_METADATA)`.
    pub fn new() -> Self {
        Self {
            mdl: MetaDataList::new(GameMetadata),
            image_url: String::new(),
            thumbnail_url: String::new(),
            image_type: String::new(),
        }
    }
}

impl Default for ScraperSearchResult {
    fn default() -> Self {
        Self::new()
    }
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

/// `class ScraperRequest`: a scraper search gathers results from
/// (potentially multiple) ScraperRequests. `update()` (from
/// [`AsyncHandle`]) returns "true" once we're done.
pub trait ScraperRequest: AsyncHandle {}

/// The pure virtual `ScraperHttpRequest::process` of a concrete request.
pub trait ScraperHttpProcess {
    /// `process(req, results)`: `handle` is the request's own status
    /// (`setError`); `results` is the shared vector the request writes to
    /// (also handed to the requests a list request creates).
    fn process(&mut self, handle: &mut AsyncHandleBase, req: &HttpReq, results: &ScraperResults);
}

/// `class ScraperHttpRequest`: a single HTTP request that needs to be
/// processed to get the results.
pub struct ScraperHttpRequest<P: ScraperHttpProcess> {
    base: AsyncHandleBase,
    results: ScraperResults,
    req: HttpReq,
    processor: P,
}

impl<P: ScraperHttpProcess> ScraperHttpRequest<P> {
    /// `ScraperHttpRequest(resultsWrite, url)`.
    pub fn new(results_write: &ScraperResults, url: &str, processor: P) -> Self {
        let mut base = AsyncHandleBase::new();
        base.set_status(AsyncHandleStatus::InProgress);
        Self {
            base,
            results: results_write.clone(),
            req: HttpReq::new(url),
            processor,
        }
    }

    /// The concrete request.
    pub fn processor(&self) -> &P {
        &self.processor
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
        let status = self.req.status();
        if status == HttpStatus::Success {
            self.base.set_status(AsyncHandleStatus::Done); // if process() has an error, status will be changed to ASYNC_ERROR
            self.processor
                .process(&mut self.base, &self.req, &self.results);
            return;
        }

        // not ready yet
        if status == HttpStatus::InProgress {
            return;
        }

        // everything else is some sort of error
        log::error!(
            "ScraperHttpRequest network error (status: {status}) - {}",
            self.req.get_error_msg()
        );
        self.base.set_error(&self.req.get_error_msg());
    }
}

impl<P: ScraperHttpProcess> ScraperRequest for ScraperHttpRequest<P> {}

/// `class ScraperSearchHandle`: a request to get a list of results.
pub struct ScraperSearchHandle {
    base: AsyncHandleBase,
    request_queue: ScraperRequestQueue,
    results: ScraperResults,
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
    /// search stays failed (ScreenScraper's "not found" answer, which ES
    /// took for an error, is no result: see `ScreenScraperRequest`).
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
                // propegate error
                self.base.set_error(&req.get_status_string());

                // empty our queue
                self.request_queue.borrow_mut().clear();

                return;
            }

            // finished this one, see if we have any more
            if status != AsyncHandleStatus::Done {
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

/// `generate_scraper_requests_func`.
pub type GenerateScraperRequestsFunc =
    fn(&ScraperSearchParams, &ScraperRequestQueue, &ScraperResults);

/// `scraper_request_funcs` (an `std::map`: sorted by name).
const SCRAPER_REQUEST_FUNCS: [(&str, GenerateScraperRequestsFunc); 2] = [
    ("ScreenScraper", screenscraper_generate_scraper_requests),
    ("TheGamesDB", thegamesdb_generate_json_scraper_requests),
];

fn find_scraper(name: &str) -> Option<GenerateScraperRequestsFunc> {
    SCRAPER_REQUEST_FUNCS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, f)| *f)
}

/// `startScraperSearch`: will use the current scraper settings to pick the
/// result source.
pub fn start_scraper_search(params: &ScraperSearchParams) -> Box<ScraperSearchHandle> {
    let name = settings::get_string("Scraper");
    let handle = Box::new(ScraperSearchHandle::new());

    // Check if the Scraper in the settings still exists as a registered scraping source.
    match find_scraper(&name) {
        None => {
            log::warn!("Configured scraper ({name}) unavailable, scraping aborted.");
        }
        Some(generate) => generate(params, &handle.request_queue, &handle.results),
    }

    handle
}

/// `getScraperList`: returns a list of valid scraper names.
pub fn get_scraper_list() -> Vec<String> {
    SCRAPER_REQUEST_FUNCS
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect()
}

/// `isValidConfiguredScraper`: returns true if the scraper configured in
/// the settings is still valid.
pub fn is_valid_configured_scraper() -> bool {
    let name = settings::get_string("Scraper");
    find_scraper(&name).is_some()
}

// -------------------------------------------------------------------------

// Meta data asset downloading stuff.

/// What `MDResolveHandle` does once a download is done (the lambda
/// capturing `this` in ES).
type ResolveFunc = Box<dyn FnMut(&mut ScraperSearchResult)>;

/// `class MDResolveHandle`.
pub struct MDResolveHandle {
    base: AsyncHandleBase,
    result: ScraperSearchResult,
    funcs: Vec<(Box<dyn AsyncHandle>, ResolveFunc)>,
}

/// `resolveMetaDataAssets`: resolves all metadata assets that need to be
/// downloaded.
pub fn resolve_meta_data_assets(
    result: &ScraperSearchResult,
    search: &ScraperSearchParams,
) -> Box<MDResolveHandle> {
    Box::new(MDResolveHandle::new(result, search))
}

impl MDResolveHandle {
    /// `MDResolveHandle(result, search)`.
    pub fn new(result: &ScraperSearchResult, search: &ScraperSearchParams) -> Self {
        let mut this = Self {
            base: AsyncHandleBase::new(),
            result: result.clone(),
            funcs: Vec::new(),
        };

        if !result.image_url.is_empty() {
            let mut ext = String::new();

            // If we have a file extension returned by the scraper, then use it.
            // Otherwise, try to guess it by the name of the URL, which point to an image.
            if !result.image_type.is_empty() {
                ext = result.image_type.clone();
            } else if let Some(dot) = result.image_url.rfind('.') {
                // ES quirk: the last '.' of the whole URL, query included
                ext = result.image_url[dot..].to_owned();
            }

            let img_path = get_save_as_path(search, "image", &ext);

            let handle: Box<dyn AsyncHandle> = download_image_async(&result.image_url, &img_path);
            this.funcs.push((
                handle,
                Box::new(move |result: &mut ScraperSearchResult| {
                    result.mdl.set("image", img_path.clone());
                    result.image_url.clear();
                }),
            ));
        }

        this
    }

    /// `getResult()`: the status must be done.
    pub fn get_result(&self) -> &ScraperSearchResult {
        debug_assert_eq!(self.base.get_status(), AsyncHandleStatus::Done);
        &self.result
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

        let mut i = 0;
        while i < self.funcs.len() {
            let status = self.funcs[i].0.status();
            if status == AsyncHandleStatus::Error {
                let error = self.funcs[i].0.get_status_string();
                self.base.set_error(&error);
                return;
            } else if status == AsyncHandleStatus::Done {
                (self.funcs[i].1)(&mut self.result);
                drop(self.funcs.remove(i));
                continue;
            }
            i += 1;
        }

        if self.funcs.is_empty() {
            self.base.set_status(AsyncHandleStatus::Done);
        }
    }
}

/// `class ImageDownloadHandle`.
pub struct ImageDownloadHandle {
    base: AsyncHandleBase,
    req: HttpReq,
    save_path: String,
    max_width: i32,
    max_height: i32,
}

impl ImageDownloadHandle {
    /// `ImageDownloadHandle(url, path, maxWidth, maxHeight)`.
    pub fn new(url: &str, path: &str, max_width: i32, max_height: i32) -> Self {
        Self {
            base: AsyncHandleBase::new(),
            save_path: path.to_owned(),
            max_width,
            max_height,
            req: HttpReq::new(url),
        }
    }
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
    /// ES quirk: nothing stops a finished handle from running again: each
    /// further `status()` writes and resizes the image again
    /// (`MDResolveHandle` drops its handles once done).
    ///
    /// ES bug fixed: ES truncates the image at `mSavePath` as soon as the
    /// response arrives, before knowing whether it is an image: an error
    /// page, a `NOMEDIA` text or a short write destroyed the existing image
    /// (still referenced by `gamelist.xml`) or left a corrupt orphan file.
    /// The download is written and resized in a temporary file next to it
    /// (see [`temp_download_path`]), which replaces the image only on
    /// success; on failure it is removed and the image is untouched. A
    /// successful download gives the same file as ES.
    fn update(&mut self) {
        if self.req.status() == HttpStatus::InProgress {
            return;
        }

        if self.req.status() != HttpStatus::Success {
            let error = format!("Network error: {}", self.req.get_error_msg());
            self.base.set_error(&error);
            return;
        }

        // download is done, save it to disk
        let tmp_path = temp_download_path(&self.save_path);
        // ES bug fixed: ES tests `stream.bad()`, which a failed open does not
        // set (only failbit), so this error was never reported: the resize
        // then failed on the missing file with a misleading message, or,
        // with nothing to resize, the download "succeeded" without a file.
        let Ok(mut stream) = std::fs::File::create(&tmp_path) else {
            self.base
                .set_error("Failed to open image path to write. Permission error? Disk full?");
            return;
        };

        let content = self.req.get_content();
        let bad = stream.write_all(content).is_err() || stream.flush().is_err();
        drop(stream); // stream.close()
        if bad {
            let _ = std::fs::remove_file(&tmp_path);
            self.base.set_error("Failed to save image. Disk full?");
            return;
        }

        // resize it
        if !resize_image(&tmp_path, self.max_width, self.max_height) {
            let _ = std::fs::remove_file(&tmp_path);
            self.base
                .set_error("Error saving resized image. Out of memory? Disk full?");
            return;
        }

        // replace the image only now that the new one is complete
        let synced = std::fs::File::open(&tmp_path).and_then(|f| f.sync_all());
        if synced
            .and_then(|()| std::fs::rename(&tmp_path, &self.save_path))
            .is_err()
        {
            let _ = std::fs::remove_file(&tmp_path);
            self.base.set_error("Failed to save image. Disk full?");
            return;
        }

        self.base.set_status(AsyncHandleStatus::Done);
    }
}

/// The temporary file an image is downloaded to before it replaces
/// `save_path` (see [`ImageDownloadHandle`]): in the same folder (so that
/// the rename is atomic), `.tmp` inserted before the extension, which
/// stays last because the image type detection falls back on it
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

/// `FreeImage_Save(format, image, path)` with the default flags.
fn save_image(image: &DynamicImage, format: ImageFormat, path: &str) -> bool {
    match format {
        // ES quirk: FreeImage_Rescale turns palettized images into 24/32
        // bits images, which its GIF plugin refuses to save.
        ImageFormat::Gif => false,
        // FreeImage's JPEG plugin saves 8 or 24 bits images, quality 75
        // (the `image` encoder's default)
        ImageFormat::Jpeg => {
            let converted;
            let image = match image {
                DynamicImage::ImageLuma8(_) | DynamicImage::ImageRgb8(_) => image,
                _ => {
                    converted = DynamicImage::ImageRgb8(image.to_rgb8());
                    &converted
                }
            };
            image.save_with_format(path, format).is_ok()
        }
        _ => image.save_with_format(path, format).is_ok(),
    }
}

/// `resizeImage`: you can pass 0 for width or height to keep aspect ratio.
/// Will overwrite the image at `path` with the new resized one. Returns
/// true if successful, false otherwise.
///
/// FreeImage is replaced by the `image` crate: same detection order (file
/// content, then file name), same target size, bilinear (triangle) filter,
/// saved in the format it was read in.
pub fn resize_image(path: &str, max_width: i32, max_height: i32) -> bool {
    // nothing to do
    if max_width == 0 && max_height == 0 {
        return true;
    }

    let data = std::fs::read(path).ok();

    //detect the filetype
    let Some(format) = detect_file_type(path, data.as_deref()) else {
        log::error!("Error - could not detect filetype for image \"{path}\"!");
        return false;
    };

    //make sure we can read this filetype first, then load it
    let image = if format.reading_enabled() {
        data.and_then(|d| image::load_from_memory_with_format(&d, format).ok())
    } else {
        log::error!("Error - file format reading not supported for image \"{path}\"!");
        return false;
    };

    let width = image.as_ref().map_or(0.0, |i| i.width() as f32);
    let height = image.as_ref().map_or(0.0, |i| i.height() as f32);

    let (max_width, max_height) = resize_dimensions(width, height, max_width, max_height);

    // FreeImage_Rescale fails without pixels or with an empty target size
    let image_rescaled = match image {
        Some(image) if max_width > 0 && max_height > 0 => {
            Some(image.resize_exact(max_width as u32, max_height as u32, FilterType::Triangle))
        }
        _ => None,
    };

    let Some(image_rescaled) = image_rescaled else {
        log::error!("Could not resize image! (not enough memory? invalid bitdepth?)");
        return false;
    };

    let saved = save_image(&image_rescaled, format, path);

    if !saved {
        log::error!("Failed to save resized image!");
    }

    saved
}

/// `getSaveAsPath`: about the same as
/// `"~/.emulationstation/downloaded_images/[system_name]/[game_name]-[suffix][extension]"`.
/// Will create the "downloaded_images" and "subdirectory" directories if
/// they do not exist.
pub fn get_save_as_path(params: &ScraperSearchParams, suffix: &str, extension: &str) -> String {
    let subdirectory = params.system.get_name().to_owned();
    let name = file_system_util::get_stem(params.game.get_path()) + "-" + suffix;

    let mut path = file_system_util::get_home_path() + "/.emulationstation/downloaded_images/";

    if !file_system_util::exists(&path) {
        file_system_util::create_directory(&path);
    }

    path += &subdirectory;
    path += "/";

    if !file_system_util::exists(&path) {
        file_system_util::create_directory(&path);
    }

    path += &name;
    path += extension;
    path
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
    use crate::core::utils::file_system_util::{set_home_path, test_home_lock};

    use super::ScraperSearchParams;

    /// A local HTTP/1.1 server: the first route whose prefix matches the
    /// request target (path and query) answers; anything else is a 404.
    pub struct TestServer {
        pub base: String,
        pub requests: Arc<Mutex<Vec<String>>>,
    }

    impl TestServer {
        pub fn start(routes: Vec<(String, Vec<u8>)>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let log = requests.clone();
            std::thread::spawn(move || {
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
                    let (status, body) = routes
                        .iter()
                        .find(|(prefix, _)| target.starts_with(prefix.as_str()))
                        .map_or(("404 Not Found", b"not found".to_vec()), |(_, b)| {
                            ("200 OK", b.clone())
                        });
                    let mut response = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .into_bytes();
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
        _lock: crate::core::test_lock::TestLock,
        _dir: tempfile::TempDir,
        pub home: String,
    }

    pub fn home() -> Home {
        let lock = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_str().unwrap().to_owned();
        std::fs::create_dir_all(format!("{home}/.emulationstation")).unwrap();
        set_home_path(&home);
        settings::set_bool("LocalArt", false);
        settings::set_bool("ScrapeRatings", true);
        settings::set_string("Scraper", "TheGamesDB");
        settings::set_int("ScraperResizeWidth", 400);
        settings::set_int("ScraperResizeHeight", 0);
        Home {
            _lock: lock,
            _dir: dir,
            home,
        }
    }

    /// A system (built as a collection: no ROM folder scan) and one of its
    /// games.
    pub fn game(
        system: &str,
        platforms: &[PlatformId],
        path: &str,
    ) -> (SystemDataRef, FileDataRef) {
        let env = Rc::new(SystemEnvironmentData {
            start_path: "/roms".to_owned(),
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::*;
    use super::*;
    use crate::app::platform_id::PlatformId;

    /// A request finishing after `left` updates.
    struct Fake {
        base: AsyncHandleBase,
        left: u32,
        fail: bool,
        results: ScraperResults,
        queue: Option<WeakScraperRequestQueue>,
    }

    impl AsyncHandle for Fake {
        fn base(&self) -> &AsyncHandleBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut AsyncHandleBase {
            &mut self.base
        }
        fn update(&mut self) {
            if self.left > 0 {
                self.left -= 1;
                return;
            }
            if self.fail {
                self.base.set_error("boom");
                return;
            }
            let mut r = ScraperSearchResult::new();
            r.mdl
                .set("name", format!("game {}", self.results.borrow().len()));
            self.results.borrow_mut().push(r);
            self.base.set_status(AsyncHandleStatus::Done);
            // a list request pushes more requests
            if let Some(queue) = self.queue.take().and_then(|q| q.upgrade()) {
                queue.borrow_mut().push_back(Box::new(Fake {
                    base: AsyncHandleBase::new(),
                    left: 0,
                    fail: false,
                    results: self.results.clone(),
                    queue: None,
                }));
            }
        }
    }

    impl ScraperRequest for Fake {}

    #[test]
    fn search_handle_states() {
        // no request: done at the first update
        let mut handle = ScraperSearchHandle::new();
        assert_eq!(handle.get_status_string(), "in progress");
        assert_eq!(handle.status(), AsyncHandleStatus::Done);
        assert!(handle.get_results().is_empty());

        // requests run one after the other, pushed requests included
        let mut handle = ScraperSearchHandle::new();
        let results = handle.results().clone();
        let queue = Rc::downgrade(handle.request_queue());
        handle
            .request_queue()
            .borrow_mut()
            .push_back(Box::new(Fake {
                base: AsyncHandleBase::new(),
                left: 1,
                fail: false,
                results: results.clone(),
                queue: Some(queue),
            }));
        assert_eq!(handle.status(), AsyncHandleStatus::InProgress);
        assert_eq!(handle.status(), AsyncHandleStatus::InProgress); // first done, second queued
        assert_eq!(handle.request_queue().borrow().len(), 1);
        assert_eq!(handle.status(), AsyncHandleStatus::Done);
        assert_eq!(handle.get_results().len(), 2);
        assert_eq!(handle.get_results()[1].mdl.get("name"), "game 1");

        // an error empties the queue and is propagated
        let mut handle = ScraperSearchHandle::new();
        for fail in [true, false] {
            let results = handle.results().clone();
            handle
                .request_queue()
                .borrow_mut()
                .push_back(Box::new(Fake {
                    base: AsyncHandleBase::new(),
                    left: 0,
                    fail,
                    results,
                    queue: None,
                }));
        }
        assert_eq!(handle.status(), AsyncHandleStatus::Error);
        assert_eq!(handle.get_status_string(), "boom");
        assert!(handle.request_queue().borrow().is_empty());
        // ES bug fixed: updating it again keeps the error (ES: done)
        assert_eq!(handle.status(), AsyncHandleStatus::Error);
        assert_eq!(handle.get_status_string(), "boom");
    }

    #[test]
    fn registry_and_settings() {
        let _home = home();
        assert_eq!(get_scraper_list(), vec!["ScreenScraper", "TheGamesDB"]);
        assert!(is_valid_configured_scraper());
        settings::set_string("Scraper", "Mamedb");
        assert!(!is_valid_configured_scraper());

        // an unknown scraper gives a search without requests
        let (system, game) = game(
            "nes",
            &[PlatformId::NintendoEntertainmentSystem],
            "/roms/a.nes",
        );
        let mut handle = start_scraper_search(&params(&system, &game, ""));
        assert!(handle.request_queue().borrow().is_empty());
        assert_eq!(handle.status(), AsyncHandleStatus::Done);
        assert!(handle.get_results().is_empty());
        settings::set_string("Scraper", "TheGamesDB");
    }

    #[test]
    fn temporary_download_paths_keep_the_extension_last() {
        assert_eq!(
            temp_download_path("/h/snes/Mario (USA)-image.png"),
            "/h/snes/Mario (USA)-image.tmp.png"
        );
        assert_eq!(
            temp_download_path("/h/snes/a-image.php?gameid=1&media=box-2D"),
            "/h/snes/a-image.tmp.php?gameid=1&media=box-2D"
        );
        assert_eq!(
            temp_download_path("/h.d/snes/a-image"),
            "/h.d/snes/a-image.tmp"
        );
        assert_eq!(temp_download_path("/h/.png"), "/h/.png.tmp");
    }

    #[test]
    fn resize_dimensions_like_es() {
        assert_eq!(resize_dimensions(640.0, 480.0, 400, 0), (400, 300));
        assert_eq!(resize_dimensions(300.0, 427.0, 400, 0), (400, 569));
        assert_eq!(resize_dimensions(640.0, 480.0, 0, 100), (133, 100));
        assert_eq!(resize_dimensions(640.0, 480.0, 50, 60), (50, 60));
        // float arithmetic then truncation: (400 / 3) * 7 = 933.3333
        assert_eq!(resize_dimensions(3.0, 7.0, 400, 0), (400, 933));
        // too wide: zero height
        assert_eq!(resize_dimensions(1000.0, 1.0, 400, 0), (400, 0));
    }

    /// The size of an image file, whatever its extension.
    fn dims(path: &str) -> (u32, u32) {
        let img = image::load_from_memory(&std::fs::read(path).unwrap()).unwrap();
        (img.width(), img.height())
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            width,
            height,
            image::Rgba([10, 20, 30, 255]),
        ));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn resize_image_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a-image.png");
        let path = path.to_str().unwrap();

        std::fs::write(path, png(64, 32)).unwrap();
        assert!(resize_image(path, 0, 0));
        assert!(resize_image(path, 400, 0));
        let img = image::open(path).unwrap();
        assert_eq!((img.width(), img.height()), (400, 200));

        // content detection wins over the extension
        let jpg = dir.path().join("b-image.jpg");
        let jpg = jpg.to_str().unwrap();
        std::fs::write(jpg, png(10, 20)).unwrap();
        assert!(resize_image(jpg, 0, 30));
        assert_eq!(
            image::guess_format(&std::fs::read(jpg).unwrap()).unwrap(),
            ImageFormat::Png
        );
        assert_eq!(dims(jpg), (15, 30));

        // JPEG stays JPEG
        let mut out = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(image::RgbImage::new(20, 10))
            .write_to(&mut out, ImageFormat::Jpeg)
            .unwrap();
        std::fs::write(jpg, out.into_inner()).unwrap();
        assert!(resize_image(jpg, 40, 0));
        assert_eq!(
            image::guess_format(&std::fs::read(jpg).unwrap()).unwrap(),
            ImageFormat::Jpeg
        );
        assert_eq!(dims(jpg), (40, 20));

        // unknown type, undecodable data, empty target
        let txt = dir.path().join("c-image");
        let txt = txt.to_str().unwrap();
        std::fs::write(txt, "<html>").unwrap();
        assert!(!resize_image(txt, 400, 0));
        std::fs::write(jpg, "<html>").unwrap();
        assert!(!resize_image(jpg, 400, 0));
        std::fs::write(path, png(1000, 1)).unwrap();
        assert!(!resize_image(path, 400, 0));
        assert!(!resize_image(
            &format!("{}/missing.png", dir.path().display()),
            400,
            0
        ));
    }

    #[test]
    fn save_as_path_and_downloads() {
        let home = home();
        let (system, game) = game(
            "snes",
            &[PlatformId::SuperNintendo],
            "/roms/snes/Mario (USA).sfc",
        );
        let search = params(&system, &game, "");

        let path = get_save_as_path(&search, "image", ".jpg");
        assert_eq!(
            path,
            format!(
                "{}/.emulationstation/downloaded_images/snes/Mario (USA)-image.jpg",
                home.home
            )
        );
        assert!(file_system_util::is_directory(&format!(
            "{}/.emulationstation/downloaded_images/snes",
            home.home
        )));

        let server = TestServer::start(vec![
            ("/boxart/1.png".to_owned(), png(80, 40)),
            ("/media.php".to_owned(), png(10, 10)),
        ]);

        // no image: done at once, result untouched
        let result = ScraperSearchResult::new();
        let mut handle = resolve_meta_data_assets(&result, &search);
        assert_eq!(handle.status(), AsyncHandleStatus::Done);
        assert_eq!(handle.get_result(), &result);

        // extension from the URL
        let mut result = ScraperSearchResult::new();
        result.image_url = format!("{}/boxart/1.png", server.base);
        let mut handle = resolve_meta_data_assets(&result, &search);
        assert_eq!(finish(handle.as_mut()), AsyncHandleStatus::Done);
        let expected = format!(
            "{}/.emulationstation/downloaded_images/snes/Mario (USA)-image.png",
            home.home
        );
        assert_eq!(handle.get_result().mdl.get("image"), expected);
        assert!(handle.get_result().image_url.is_empty());
        assert_eq!(dims(&expected), (400, 200));

        // extension from the scraper; ScraperResizeHeight
        settings::set_int("ScraperResizeWidth", 0);
        settings::set_int("ScraperResizeHeight", 20);
        let mut result = ScraperSearchResult::new();
        result.image_url = format!("{}/media.php?gameid=1&media=box-2D", server.base);
        result.image_type = ".png".to_owned();
        let mut handle = resolve_meta_data_assets(&result, &search);
        assert_eq!(finish(handle.as_mut()), AsyncHandleStatus::Done);
        assert_eq!(dims(&expected), (20, 20));

        // ES quirk: without type, the extension is what follows the URL's last dot
        result.image_type.clear();
        let mut handle = resolve_meta_data_assets(&result, &search);
        assert_eq!(finish(handle.as_mut()), AsyncHandleStatus::Done);
        assert_eq!(
            handle.get_result().mdl.get("image"),
            format!(
                "{}/.emulationstation/downloaded_images/snes/Mario (USA)-image.php?gameid=1&media=box-2D",
                home.home
            )
        );

        // a 404 page is downloaded, then fails to resize
        let before = std::fs::read(&expected).unwrap();
        let mut result = ScraperSearchResult::new();
        result.image_url = format!("{}/nothing.png", server.base);
        let mut handle = resolve_meta_data_assets(&result, &search);
        assert_eq!(finish(handle.as_mut()), AsyncHandleStatus::Error);
        assert_eq!(
            handle.get_status_string(),
            "Error saving resized image. Out of memory? Disk full?"
        );
        // ES bug fixed: the existing image is untouched, no file is left
        assert_eq!(std::fs::read(&expected).unwrap(), before);
        let dir = format!("{}/.emulationstation/downloaded_images/snes", home.home);
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        assert_eq!(
            files,
            [
                "Mario (USA)-image.php?gameid=1&media=box-2D",
                "Mario (USA)-image.png"
            ]
        );

        // ES bug fixed: a path that cannot be written is reported
        let mut download = download_image_async(
            &format!("{}/boxart/1.png", server.base),
            &format!("{dir}/missing/a-image.png"),
        );
        assert_eq!(finish(download.as_mut()), AsyncHandleStatus::Error);
        assert_eq!(
            download.get_status_string(),
            "Failed to open image path to write. Permission error? Disk full?"
        );

        // network error
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut download =
            download_image_async(&format!("http://127.0.0.1:{port}/a.png"), &expected);
        assert_eq!(finish(download.as_mut()), AsyncHandleStatus::Error);
        assert_eq!(
            download.get_status_string(),
            "Network error: Couldn't connect to server"
        );
        settings::set_int("ScraperResizeWidth", 400);
        settings::set_int("ScraperResizeHeight", 0);
    }
}
