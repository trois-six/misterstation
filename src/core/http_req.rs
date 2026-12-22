//! Port of `es-core/src/HttpReq.{h,cpp}`.
//!
//! ES drives libcurl's multi interface from `status()`: nothing happens
//! between two `status()` calls, and `status()` never blocks. Here each
//! request runs on its own background thread (blocking `ureq` client,
//! rustls TLS with bundled Mozilla roots) and `status()` polls its result,
//! which keeps the same non-blocking API and the same observable states.
//!
//! Same transfer options as ES's curl handle: redirects followed (at most
//! 2, http/https only), no `User-Agent` (libcurl sends none by default),
//! no compression, curl's default 300 s connect timeout and no overall
//! timeout (but a read timeout, see [`READ_TIMEOUT`]), and any HTTP status is a success (ES does not set
//! `CURLOPT_FAILONERROR`: a 404 page is `REQ_SUCCESS` with the page as
//! content; `REQ_BAD_STATUS_CODE` / `REQ_INVALID_RESPONSE` are never
//! produced, as in ES). Like curl, a URL without scheme is fetched over
//! http. Error messages are libcurl 7.88's `curl_easy_strerror` texts for
//! the matching `CURLcode`.
//!
//! # Requests with options (Batocera)
//!
//! [`HttpReq::with_options`] adds what Batocera's `HttpReq` offers
//! (feature A11 of the Batocera inventory), re-implemented from its
//! behavior: streaming the body to a file (written to `<file>.tmp`, renamed
//! once complete), POST bodies, request headers, response headers
//! (`Retry-After`), download progress, and HTTP statuses outside 2xx
//! reported as errors ([`Status::HttpError`]). [`HttpReq::new`] keeps ES's
//! behavior exactly: the RetroPie scrapers depend on it.
//!
//! Memory stays bounded: the transfer reads through one fixed buffer, a
//! file download never holds more than that buffer, and an in-memory body
//! larger than [`HttpReqOptions::max_content_size`] (or
//! [`DEFAULT_MAX_CONTENT_SIZE`] for a request without options) fails. A body
//! streamed to a file stops past [`HttpReqOptions::max_file_size`]: an
//! endless one stops there (the default, [`DEFAULT_MAX_FILE_SIZE`], is the
//! largest file FAT32 holds; a caller that knows what it downloads sets
//! less, as the scraper's media and the web images do), and the partial
//! file is removed. Nothing is allocated or spawned until
//! a request is made.
//!
//! Usage:
//! ```no_run
//! use misterstation::core::http_req::{HttpReq, Status};
//!
//! let mut req = HttpReq::new("https://example.com/index.html");
//! // non-blocking: check `status() != InProgress` in some update method
//! while req.status() == Status::InProgress {
//!     std::thread::sleep(std::time::Duration::from_millis(10));
//! }
//! if req.status() != Status::Success {
//!     log::error!("HTTP request error - {}", req.get_error_msg());
//! } else {
//!     let content: &[u8] = req.get_content();
//! }
//! ```

use std::borrow::Cow;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use super::utils::{file_system_util, string_util};

/// `HttpReq::Status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// request is in progress
    InProgress,
    /// request completed successfully, get it with getContent()
    Success,
    /// some error happened, get it with getErrorMsg()
    IoError,
    /// Batocera's `REQ_FILESTREAM_ERROR`: writing the downloaded file
    /// failed (disk full). Only requests streamed to a file report it.
    FilestreamError,
    /// Batocera's `REQ_400_BADREQUEST` ... `REQ_500_INTERNALSERVERERROR`:
    /// the server answered with this status, from 400 to 500 (`429` is
    /// "too many requests", see [`HttpReq::get_retry_after`]). Only
    /// requests made with options report it.
    HttpError(u16),
}

impl std::fmt::Display for Status {
    /// ES streams the enum as its integer value; the HTTP errors show their
    /// status code, as Batocera's enum does.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = match *self {
            Self::InProgress => 0,
            Self::Success => 1,
            Self::IoError => 2,
            Self::FilestreamError => 5,
            Self::HttpError(code) => i32::from(code),
        };
        write!(f, "{value}")
    }
}

/// The longest a transfer may wait for data from the server.
///
/// ES bug fixed: ES sets no read timeout, so a transfer the server stops
/// answering stays `REQ_IN_PROGRESS` forever (the scraper waits forever).
/// Here each read gives up after 60 s of silence (like curl's
/// `CURLOPT_LOW_SPEED_TIME`) with curl's "Timeout was reached". This also
/// bounds the life of the thread, socket and buffer of a dropped
/// `HttpReq`, which would otherwise leak for good on a stalled server.
pub const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Batocera's `HTTP_REQ_USERAGENT`, the default
/// [`HttpReqOptions::user_agent`].
pub const HTTP_REQ_USERAGENT: &str =
    "Mozilla/5.0 (Windows NT x.y; Win64; x64; rv:10.0) Gecko/20100101 Firefox/10.0";

/// The default [`HttpReqOptions::max_content_size`]: 32 MiB.
pub const DEFAULT_MAX_CONTENT_SIZE: u64 = 32 * 1024 * 1024;

/// The default [`HttpReqOptions::max_file_size`]: the largest file FAT32
/// holds (4 GiB - 1), the SD card's file system on MiSTer and most
/// Batocera boards, so nothing that could be saved is refused (theme
/// archives with videos reach a few hundred MB).
pub const DEFAULT_MAX_FILE_SIZE: u64 = u32::MAX as u64;

/// The read buffer of a transfer kept in memory.
const MEMORY_BUFFER_SIZE: usize = 16 * 1024;

/// The read buffer of a transfer streamed to a file (Batocera asks curl for
/// 100 kB): fewer, larger writes to the SD card.
const FILE_BUFFER_SIZE: usize = 64 * 1024;

/// The shared client (ES shares one curl multi handle, and with it the
/// connection cache).
static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| new_agent(READ_TIMEOUT));

/// ES's curl options, with `read_timeout`.
fn new_agent(read_timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        //set curl to handle redirects, max 2
        .max_redirects(2)
        // no CURLOPT_FAILONERROR: every HTTP status is a success
        .http_status_as_error(false)
        // libcurl sends no User-Agent unless asked to
        .user_agent(ureq::config::AutoHeaderValue::None)
        // CURLOPT_CONNECTTIMEOUT default
        .timeout_connect(Some(Duration::from_secs(300)))
        .timeout_per_read(Some(read_timeout))
        .build()
        .into()
}

/// Batocera's `HttpReqOptions`: what a request made with
/// [`HttpReq::with_options`] does. The defaults are Batocera's.
///
/// Batocera's cookie jar (`useCookieManager`, `~/.emulationstation/tmp/
/// cookies.txt` read and written by every request) is not kept: no
/// feature needs it, and it costs two file accesses per request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpReqOptions {
    /// When not empty, the body is streamed to this file instead of memory:
    /// written to `<file>.tmp`, renamed to `<file>` once complete and
    /// successful; the existing file is left untouched otherwise.
    pub output_filename: String,
    /// Request headers, as `"Name: value"` lines.
    pub custom_headers: Vec<String>,
    /// When not empty, the request is a POST with this body (with curl's
    /// `Content-Type: application/x-www-form-urlencoded` unless a custom
    /// header sets one).
    pub data_to_post: String,
    /// The `User-Agent` header; empty sends none.
    pub user_agent: String,
    /// `connectTimeout` (10 s).
    pub connect_timeout: Duration,
    /// MiSTerStation addition: the largest body kept in memory; a larger
    /// one fails with an I/O error. Bodies streamed to a file have
    /// [`Self::max_file_size`] instead (they never stay in memory).
    pub max_content_size: u64,
    /// MiSTerStation addition: the largest body streamed to a file; a
    /// larger one fails with an I/O error and its partial file is
    /// removed.
    pub max_file_size: u64,
    /// MiSTerStation addition: create the folders of `output_filename`
    /// first (on the request's thread, so the UI thread does no I/O).
    pub create_parent_directories: bool,
    /// MiSTerStation addition: once the request ended, its thread ends
    /// the main loop's wait for events (`power_saver::push_refresh_event`),
    /// so that a UI polling [`HttpReq::status`] in its update sees the
    /// result without waiting for an input.
    pub wake_ui_when_done: bool,
    /// MiSTerStation addition: a `file://` URL reads a local file, as
    /// curl does (see [`local_file`]); off, it is refused as any other
    /// scheme the client does not speak. Only the callers naming their own
    /// local sources (the local scraper databases, a mirror folder) turn
    /// it on: a URL a server gives can then never read the card.
    pub allow_local_files: bool,
}

impl Default for HttpReqOptions {
    fn default() -> Self {
        Self {
            output_filename: String::new(),
            custom_headers: Vec::new(),
            data_to_post: String::new(),
            user_agent: HTTP_REQ_USERAGENT.to_owned(),
            connect_timeout: Duration::from_millis(10000),
            max_content_size: DEFAULT_MAX_CONTENT_SIZE,
            max_file_size: DEFAULT_MAX_FILE_SIZE,
            create_parent_directories: false,
            wake_ui_when_done: false,
            allow_local_files: false,
        }
    }
}

impl HttpReqOptions {
    /// `HttpReqOptions(filename)`: the defaults, streamed to `filename`.
    pub fn with_output_file(filename: &str) -> Self {
        Self {
            output_filename: filename.to_owned(),
            ..Self::default()
        }
    }
}

/// The download progress of a request streamed to a file, shared with its
/// thread.
#[derive(Debug)]
struct Progress {
    /// Bytes written, -1 until the file is open.
    position: AtomicI64,
    /// The `Content-Length`, -1 when unknown.
    total: AtomicI64,
}

/// A completed transfer: the response's HTTP status code, body and (with
/// options only) headers.
#[derive(Debug, PartialEq, Eq)]
struct Reply {
    code: u16,
    content: Vec<u8>,
    headers: Vec<(String, String)>,
}

/// A failed transfer: the status to report and curl's error text.
#[derive(Debug, PartialEq, Eq)]
struct Failure {
    status: Status,
    message: String,
}

impl Failure {
    fn io(message: impl Into<String>) -> Self {
        Self {
            status: Status::IoError,
            message: message.into(),
        }
    }
}

type Outcome = Result<Reply, Failure>;

/// MiSTerStation addition: what the request's thread does with the body of
/// a successful (2xx) answer kept in memory, before it posts the result
/// (and before [`HttpReqOptions::wake_ui_when_done`] wakes the main loop):
/// given the response headers and the body, it returns the content the
/// request then holds, or the status and message the request fails with.
/// The scrapers write their images there, so the UI thread never waits on
/// the card. Not run once the request is dropped.
pub type BodyHandler =
    Box<dyn FnOnce(&[(String, String)], Vec<u8>) -> Result<Vec<u8>, (Status, String)> + Send>;

/// Runs `handler` on the body of a successful `outcome`.
fn handle_body(outcome: Outcome, handler: BodyHandler, cancel: &AtomicBool) -> Outcome {
    match outcome {
        Ok(mut reply) if (200..=299).contains(&reply.code) => {
            if cancel.load(Ordering::Relaxed) {
                return Err(Failure::io(ABORTED));
            }
            let body = std::mem::take(&mut reply.content);
            match handler(&reply.headers, body) {
                Ok(content) => {
                    reply.content = content;
                    Ok(reply)
                }
                Err((status, message)) => Err(Failure { status, message }),
            }
        }
        other => other,
    }
}

/// `class HttpReq`.
pub struct HttpReq {
    status: Status,
    content: Vec<u8>,
    response_code: u16,
    error_msg: String,
    result: Option<Receiver<Outcome>>,
    cancel: Arc<AtomicBool>,

    /// The request was made with options (Batocera's status semantics).
    with_options: bool,
    url: String,
    file_path: String,
    response_headers: Vec<(String, String)>,
    progress: Option<Arc<Progress>>,
}

/// curl's `CURLE_RECV_ERROR` text.
const RECV_ERROR: &str = "Failure when receiving data from the peer";

/// curl's `CURLE_ABORTED_BY_CALLBACK` text.
const ABORTED: &str = "Operation was aborted by an application callback";

/// `curl_easy_strerror` of the `CURLcode` curl would report for `error`.
pub(crate) fn curl_strerror(error: &ureq::Error) -> String {
    use ureq::Error as E;
    let message = match error {
        E::HostNotFound => "Couldn't resolve host name",
        E::ConnectionFailed | E::ConnectProxyFailed(_) => "Couldn't connect to server",
        E::Timeout(_) => "Timeout was reached",
        E::TooManyRedirects => "Number of redirects hit maximum amount",
        E::BadUri(uri) if uri.contains("scheme") => "Unsupported protocol",
        E::BadUri(_) | E::Http(_) | E::RedirectFailed | E::InvalidProxyUrl => {
            "URL using bad/illegal format or missing URL"
        }
        E::Rustls(e) if e.to_string().starts_with("invalid peer certificate") => {
            "SSL peer certificate or SSH remote key was not OK"
        }
        E::Tls(_) | E::Rustls(_) | E::Pem(_) | E::TlsRequired => "SSL connect error",
        E::Protocol(_) | E::LargeResponseHeader(..) => "Weird server reply",
        E::Io(e) => match e.kind() {
            std::io::ErrorKind::ConnectionRefused => "Couldn't connect to server",
            std::io::ErrorKind::TimedOut => "Timeout was reached",
            std::io::ErrorKind::UnexpectedEof => "Transferred a partial file",
            std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::WriteZero => {
                "Failed sending data to the peer"
            }
            _ => RECV_ERROR,
        },
        E::BodyStalled => RECV_ERROR,
        _ => "Unknown error",
    };
    message.to_owned()
}

/// curl guesses http for a URL without `scheme://`.
fn with_scheme(url: &str) -> Cow<'_, str> {
    let has_scheme = url.find("://").is_some_and(|i| {
        i > 0
            && url[..i]
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'-' || c == b'.')
    });
    if has_scheme {
        Cow::Borrowed(url)
    } else {
        Cow::Owned(format!("http://{url}"))
    }
}

/// Splits a `"Name: value"` header line (curl's `CURLOPT_HTTPHEADER`
/// format); `None` for a line without a colon or an empty name.
fn split_header(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.split_once(':')?;
    let name = name.trim();
    (!name.is_empty()).then(|| (name, value.trim()))
}

/// Sends the request of `options`: a GET, or a POST of `data_to_post`.
fn send(
    agent: &ureq::Agent,
    url: &str,
    options: &HttpReqOptions,
) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let headers = options
        .custom_headers
        .iter()
        .filter_map(|h| split_header(h));
    let has_content_type = options
        .custom_headers
        .iter()
        .filter_map(|h| split_header(h))
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));

    if options.data_to_post.is_empty() {
        let mut request = agent
            .get(url)
            .config()
            .timeout_connect(Some(options.connect_timeout))
            .build();
        if !options.user_agent.is_empty() {
            request = request.header("User-Agent", options.user_agent.as_str());
        }
        for (name, value) in headers {
            request = request.header(name, value);
        }
        request.call()
    } else {
        let mut request = agent
            .post(url)
            .config()
            .timeout_connect(Some(options.connect_timeout))
            .build();
        if !options.user_agent.is_empty() {
            request = request.header("User-Agent", options.user_agent.as_str());
        }
        // curl's default for CURLOPT_POSTFIELDS
        if !has_content_type {
            request = request.header("Content-Type", "application/x-www-form-urlencoded");
        }
        for (name, value) in headers {
            request = request.header(name, value);
        }
        request.send(options.data_to_post.as_bytes())
    }
}

/// `<file>.tmp`, where a download is written until complete.
fn temp_stream_path(output_filename: &str) -> String {
    format!("{output_filename}.tmp")
}

/// The transfer, on the request's thread.
fn perform(
    agent: &ureq::Agent,
    url: &str,
    options: Option<&HttpReqOptions>,
    cancel: &AtomicBool,
    progress: Option<&Progress>,
) -> Outcome {
    let output = options
        .map(|o| o.output_filename.as_str())
        .filter(|f| !f.is_empty());

    // file stream mode: the file is opened before the request is sent
    let mut file = None;
    if let Some(output) = output {
        if options.is_some_and(|o| o.create_parent_directories) {
            let parent = file_system_util::get_parent(output);
            if !parent.is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        match std::fs::File::create(temp_stream_path(output)) {
            Ok(f) => file = Some(f),
            Err(_) => return Err(Failure::io("IO Error (disk is Readonly ?)")),
        }
        if let Some(progress) = progress {
            progress.position.store(0, Ordering::Relaxed);
        }
    }

    let result = transfer(agent, url, options, cancel, progress, file);
    if let Some(output) = output
        && !matches!(&result, Ok(reply) if (200..=299).contains(&reply.code))
    {
        let _ = std::fs::remove_file(temp_stream_path(output));
    }
    result
}

/// What a transfer reads: the status code, the response headers (kept
/// for the requests made with options), the announced length and the
/// body.
type Opened = (u16, Vec<(String, String)>, Option<u64>, Box<dyn Read>);

/// Sends the request to the server.
fn remote(
    agent: &ureq::Agent,
    url: &str,
    options: Option<&HttpReqOptions>,
) -> Result<Opened, Failure> {
    let url = with_scheme(url);
    let response = match options {
        None => agent.get(url.as_ref()).call(),
        Some(options) => send(agent, &url, options),
    }
    .map_err(|e| Failure::io(curl_strerror(&e)))?;

    let code = response.status().as_u16();
    // the headers are only kept for the requests that can ask for them
    let headers = if options.is_some() {
        response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_owned(),
                    String::from_utf8_lossy(value.as_bytes()).into_owned(),
                )
            })
            .collect()
    } else {
        Vec::new()
    };

    let body = response.into_body();
    let content_length = body.content_length();
    let reader = body.into_with_config().limit(u64::MAX).reader();
    Ok((code, headers, content_length, Box::new(reader)))
}

/// curl's `CURLE_FILE_COULDNT_READ_FILE` text.
const FILE_COULDNT_READ: &str = "Couldn't read a file:// file";

/// The path of a `file://` URL (`file:///a/b%20c` is `/a/b c`; a host
/// other than `localhost` is refused), `None` for another URL.
#[must_use]
pub fn file_url_path(url: &str) -> Option<String> {
    let rest = url
        .get(..7)
        .filter(|scheme| scheme.eq_ignore_ascii_case("file://"))
        .map(|_| &url[7..])?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        match (
            bytes[i],
            bytes.get(i + 1).copied().and_then(hex),
            bytes.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(high), Some(low)) => {
                // two hex digits: below 256
                decoded.push(u8::try_from(high * 16 + low).unwrap_or(b'%'));
                i += 3;
            }
            (b, _, _) => {
                decoded.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(decoded).ok()
}

/// A `file://` URL as `curl` reads it (MiSTerStation: with
/// [`HttpReqOptions::allow_local_files`] only): the file's content as a
/// `200` answer, a missing file as a `404` (so that a local source answers
/// like a server: no such media), anything else that cannot be read as
/// curl's error. `None` for another URL, or when local files are not
/// allowed (the client then refuses the scheme).
fn local_file(url: &str, allowed: bool) -> Option<Result<Opened, Failure>> {
    if !allowed {
        return None;
    }
    let Some(path) = file_url_path(url) else {
        return url
            .get(..7)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file://"))
            .then(|| Err(Failure::io(FILE_COULDNT_READ)));
    };
    let opened = match std::fs::File::open(&path) {
        Ok(file) if file.metadata().is_ok_and(|m| m.is_file()) => {
            let length = file.metadata().ok().map(|m| m.len());
            Ok((200, Vec::new(), length, Box::new(file) as Box<dyn Read>))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((
            404,
            Vec::new(),
            Some(0),
            Box::new(std::io::empty()) as Box<dyn Read>,
        )),
        // a folder, a file that cannot be read
        _ => Err(Failure::io(FILE_COULDNT_READ)),
    };
    Some(opened)
}

/// Sends the request and reads the body into memory or `file`.
fn transfer(
    agent: &ureq::Agent,
    url: &str,
    options: Option<&HttpReqOptions>,
    cancel: &AtomicBool,
    progress: Option<&Progress>,
    file: Option<std::fs::File>,
) -> Outcome {
    let (code, headers, content_length, mut reader) =
        match local_file(url, options.is_some_and(|o| o.allow_local_files)) {
            Some(local) => local?,
            None => remote(agent, url, options)?,
        };

    let read = |reader: &mut dyn Read, buffer: &mut [u8]| loop {
        // the HttpReq was dropped: stop like curl_multi_remove_handle
        if cancel.load(Ordering::Relaxed) {
            return Err(Failure::io(ABORTED));
        }
        match reader.read(buffer) {
            Ok(n) => return Ok(n),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(Failure::io(curl_strerror(&ureq::Error::from(e)))),
        }
    };

    let Some(mut file) = file else {
        // ES bug fixed: ES keeps any body in memory, so an endless body, or a
        // `Content-Length` of a few GB, ran the board out of memory (or
        // aborted on the capacity). The requests made without options are
        // bounded by the default limit of the requests made with options.
        let max = options.map_or(DEFAULT_MAX_CONTENT_SIZE, |o| o.max_content_size);
        if content_length.is_some_and(|len| len > max) {
            return Err(Failure::io("Response too large"));
        }
        // a lying Content-Length costs at most `max`
        let capacity = content_length.unwrap_or(0).min(max);
        let mut content = Vec::with_capacity(usize::try_from(capacity).unwrap_or(0));
        let mut buffer = vec![0u8; MEMORY_BUFFER_SIZE];
        loop {
            let n = read(&mut reader, &mut buffer)?;
            if n == 0 {
                break;
            }
            if content.len() as u64 + n as u64 > max {
                return Err(Failure::io("Response too large"));
            }
            content.extend_from_slice(&buffer[..n]);
        }
        let content = gunzip_unasked(content, &headers, max)?;
        return Ok(Reply {
            code,
            content,
            headers,
        });
    };

    // file stream mode
    // Batocera bug fixed: a body streamed to a file had no limit, so an
    // endless (or huge) answer, from a broken server or a man in the
    // middle, filled the SD card or `/userdata` before failing. It stops
    // at the request's `max_file_size`, generous for what each caller
    // downloads.
    let max = options.map_or(DEFAULT_MAX_FILE_SIZE, |o| o.max_file_size);
    if content_length.is_some_and(|len| len > max) {
        return Err(Failure::io("Response too large"));
    }
    if let Some(progress) = progress {
        let total = content_length.and_then(|len| i64::try_from(len).ok());
        progress.total.store(total.unwrap_or(-1), Ordering::Relaxed);
    }
    let filestream_error = || Failure {
        status: Status::FilestreamError,
        message: "File stream error (disk full ?)".to_owned(),
    };
    let mut buffer = vec![0u8; FILE_BUFFER_SIZE];
    let mut written = 0u64;
    loop {
        let n = read(&mut reader, &mut buffer)?;
        if n == 0 {
            break;
        }
        written += n as u64;
        if written > max {
            return Err(Failure::io("Response too large"));
        }
        file.write_all(&buffer[..n])
            .map_err(|_| filestream_error())?;
        if let Some(progress) = progress {
            progress.position.fetch_add(n as i64, Ordering::Relaxed);
        }
    }

    if (200..=299).contains(&code) {
        let output = options.map_or("", |o| o.output_filename.as_str());
        // durable before it replaces the previous file
        file.sync_all().map_err(|_| filestream_error())?;
        drop(file);
        if std::fs::rename(temp_stream_path(output), output).is_err() {
            return Err(Failure::io("file rename failed"));
        }
        crate::core::utils::file_system_util::note_file_created(output);
    }

    Ok(Reply {
        code,
        content: Vec::new(),
        headers,
    })
}

/// A gzip body the server sent though no compression was asked for
/// (upstream 039a13ec: ArcadeDB ignores the missing `Accept-Encoding`),
/// inflated: its `Content-Encoding` says gzip and it starts with gzip's
/// magic. Left as it is when it does not inflate (Batocera's
/// `getContent`); bounded by `max` like any body (a small body may
/// inflate to gigabytes). Runs on the transfer's thread, once per
/// response; nothing for the other bodies but a header lookup.
fn gunzip_unasked(
    content: Vec<u8>,
    headers: &[(String, String)],
    max: u64,
) -> Result<Vec<u8>, Failure> {
    let gzip = content.starts_with(&[0x1f, 0x8b])
        && headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("content-encoding")
                && value.to_ascii_lowercase().contains("gzip")
        });
    if !gzip {
        return Ok(content);
    }
    let mut inflated = Vec::with_capacity(content.len() * 4);
    let decoder = flate2::read::GzDecoder::new(content.as_slice());
    match decoder
        .take(max.saturating_add(1))
        .read_to_end(&mut inflated)
    {
        Ok(_) if inflated.len() as u64 > max => Err(Failure::io("Response too large")),
        Ok(_) => Ok(inflated),
        Err(_) => Ok(content),
    }
}

/// Batocera's status of a completed request made with options: 2xx is a
/// success, 400 to 500 an [`Status::HttpError`], anything else an I/O
/// error; the error text is the server's page (its `<body>` as text when
/// it is HTML) or "HTTP status N".
fn options_status(code: u16, content: &[u8], to_file: bool) -> (Status, Option<String>) {
    if (200..=299).contains(&code) {
        return (Status::Success, None);
    }

    let mut err = String::new();
    let status = if (400..=503).contains(&code) {
        if !to_file {
            let content = String::from_utf8_lossy(content);
            if !content.is_empty() && content.contains("<body") {
                // Parse response HTML & extract body
                let mut body = extract_string(&content, "<body", "</body>");
                body = body.replace('\r', "");
                body = body.replace('\n', "");
                body = body.replace("</p>", "\r\n");
                body = body.replace("<br>", "\r\n");
                body = body.replace("<hr>", "\r\n");
                body = remove_html_tags(&body);

                if !body.is_empty() {
                    err = format!("HTTP status {code}\r\n{body}");
                }
            } else {
                err = content.into_owned();
            }
        }

        if code > 500 {
            Status::IoError
        } else {
            Status::HttpError(code)
        }
    } else {
        Status::IoError
    };

    if err.is_empty() {
        err = format!("HTTP status {code}");
    }
    (status, Some(err))
}

/// Batocera's `extractString(s, start, end, keepDelimiter = true)`: the
/// first `start ... end` span, delimiters included, or "".
fn extract_string(s: &str, start: &str, end: &str) -> String {
    let Some(pos) = s.find(start) else {
        return String::new();
    };
    let Some(stop) = s[pos + start.len()..].find(end) else {
        return String::new();
    };
    s[pos..pos + start.len() + stop + end.len()].to_owned()
}

/// Batocera's `removeHtmlTags`: removes every `<...>`, then trims spaces
/// and tabs.
fn remove_html_tags(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        let Some(end) = rest[start..].find('>') else {
            break;
        };
        text.push_str(&rest[..start]);
        rest = &rest[start + end + 1..];
    }
    text.push_str(rest);
    text.trim_matches([' ', '\t']).to_owned()
}

impl HttpReq {
    /// `urlEncode`: percent-encodes every byte outside
    /// `A-Z a-z 0-9 - _ . ~` as `%XX` (uppercase hex).
    pub fn url_encode(s: &str) -> String {
        const UNRESERVED: &[u8] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.~";
        const HEX: &[u8; 16] = b"0123456789ABCDEF";

        let mut escaped = String::with_capacity(s.len());
        for &c in s.as_bytes() {
            if UNRESERVED.contains(&c) {
                escaped.push(char::from(c));
            } else {
                escaped.push('%');
                escaped.push(char::from(HEX[usize::from(c >> 4)]));
                escaped.push(char::from(HEX[usize::from(c & 0xF)]));
            }
        }
        escaped
    }

    /// `isUrl`: "the worst guess": not an existing file and contains
    /// `http://`, `https://` or `www.`.
    #[cfg(test)]
    pub fn is_url(s: &str) -> bool {
        //the worst guess
        !s.is_empty()
            && !file_system_util::exists(s)
            && (s.contains("http://") || s.contains("https://") || s.contains("www."))
    }

    /// `HttpReq(url)`: starts the request.
    pub fn new(url: &str) -> Self {
        Self::start(url, None, None)
    }

    /// Batocera's `HttpReq(url, options)`: starts a request made with
    /// `options` (see the module docs).
    pub fn with_options(url: &str, options: HttpReqOptions) -> Self {
        Self::start(url, Some(options), None)
    }

    /// MiSTerStation addition: [`with_options`](Self::with_options) for a
    /// body kept in memory (no `output_filename`), whose thread gives a
    /// successful body to `handler` (see [`BodyHandler`]).
    pub fn with_options_then(url: &str, options: HttpReqOptions, handler: BodyHandler) -> Self {
        debug_assert!(options.output_filename.is_empty());
        Self::start(url, Some(options), Some(handler))
    }

    /// Batocera's `HttpReq(url, outputFilename)`: downloads `url` to
    /// `output_filename` with the default options.
    pub fn to_file(url: &str, output_filename: &str) -> Self {
        Self::with_options(url, HttpReqOptions::with_output_file(output_filename))
    }

    fn start(url: &str, options: Option<HttpReqOptions>, handler: Option<BodyHandler>) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let file_path = options
            .as_ref()
            .map(|o| o.output_filename.clone())
            .unwrap_or_default();
        let progress = (!file_path.is_empty()).then(|| {
            Arc::new(Progress {
                position: AtomicI64::new(-1),
                total: AtomicI64::new(-1),
            })
        });
        let mut req = Self {
            status: Status::InProgress,
            content: Vec::new(),
            response_code: 0,
            error_msg: String::new(),
            result: None,
            cancel: cancel.clone(),
            with_options: options.is_some(),
            url: url.to_owned(),
            file_path,
            response_headers: Vec::new(),
            progress: progress.clone(),
        };

        let (tx, rx) = std::sync::mpsc::channel();
        let url = url.to_owned();
        let spawned = std::thread::Builder::new()
            .name("HttpReq".to_owned())
            .spawn(move || {
                let mut outcome =
                    perform(&AGENT, &url, options.as_ref(), &cancel, progress.as_deref());
                if let Some(handler) = handler {
                    outcome = handle_body(outcome, handler, &cancel);
                }
                let _ = tx.send(outcome);
                // after the result, so that the woken frame sees it; a
                // dropped request has nobody polling it
                if options.as_ref().is_some_and(|o| o.wake_ui_when_done)
                    && !cancel.load(Ordering::Relaxed)
                {
                    crate::core::power_saver::push_refresh_event();
                }
            });

        match spawned {
            Ok(_) => req.result = Some(rx),
            Err(_) => {
                // the equivalent of ES's "curl_easy_init failed"
                req.status = Status::IoError;
                req.on_error("Failed to initialize");
            }
        }

        req
    }

    /// `status()`: process any received data and return the status
    /// afterwards. Never blocks.
    pub fn status(&mut self) -> Status {
        if self.status == Status::InProgress {
            let Some(rx) = &self.result else {
                return self.status;
            };
            match rx.try_recv() {
                Ok(outcome) => self.complete(Some(outcome)),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.complete(None),
            }
        }

        self.status
    }

    /// Batocera's `wait()`: blocks until the request completes (for worker
    /// threads, never the UI thread); true on success.
    pub fn wait(&mut self) -> bool {
        if self.status == Status::InProgress
            && let Some(rx) = &self.result
        {
            let outcome = rx.recv().ok();
            self.complete(outcome);
        }
        self.status == Status::Success
    }

    /// Records the outcome of the transfer (`None`: its thread died).
    fn complete(&mut self, outcome: Option<Outcome>) {
        self.result = None;
        match outcome {
            Some(Ok(reply)) => {
                self.response_code = reply.code;
                self.content = reply.content;
                self.response_headers = reply.headers;
                if self.with_options {
                    let (status, error) =
                        options_status(reply.code, &self.content, !self.file_path.is_empty());
                    self.status = status;
                    if let Some(error) = error {
                        self.on_error(&error);
                    }
                } else {
                    self.status = Status::Success;
                }
            }
            Some(Err(failure)) => {
                self.status = failure.status;
                self.on_error(&failure.message);
            }
            None => {
                self.status = Status::IoError;
                self.on_error("Unknown error");
            }
        }
    }

    /// `getContent()`: the raw bytes of the body (images are binary); see
    /// [`get_content_string`](Self::get_content_string) for text.
    ///
    /// ES expects `REQ_SUCCESS`; a request made with options also keeps
    /// the body of an HTTP error. A body streamed to a file is not kept in
    /// memory: read [`get_file_path`](Self::get_file_path) instead
    /// (Batocera reads the file back into memory).
    pub fn get_content(&self) -> &[u8] {
        debug_assert_ne!(self.status, Status::InProgress);
        &self.content
    }

    /// The content as text (invalid UTF-8 replaced).
    pub fn get_content_string(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(self.get_content())
    }

    /// MiSTerStation addition: the HTTP status code of the response
    /// (curl's `CURLINFO_RESPONSE_CODE`), 0 until the request completed.
    /// With [`new`](Self::new), any status is still a success (see the
    /// module docs); the scrapers use it to tell "not found" from other
    /// answers.
    #[cfg(test)]
    pub fn get_response_code(&self) -> u16 {
        self.response_code
    }

    /// `onError`. Batocera logs the errors of the requests made with
    /// options; ES logs nothing here.
    fn on_error(&mut self, msg: &str) {
        self.error_msg = msg.to_owned();
        if self.with_options {
            log::error!("HttpReq::onError ({}) : {}", self.status, self.error_msg);
        }
    }

    /// `getErrorMsg`.
    pub fn get_error_msg(&self) -> String {
        self.error_msg.clone()
    }

    /// Batocera's `getUrl`.
    pub fn get_url(&self) -> &str {
        &self.url
    }

    /// Batocera's `getFilePath`: the file the body is streamed to, empty
    /// for a body kept in memory.
    #[cfg(test)]
    pub fn get_file_path(&self) -> &str {
        &self.file_path
    }

    /// Batocera's `getPosition`: the bytes written to the file so far, -1
    /// for a body kept in memory or before the file is open.
    pub fn get_position(&self) -> i64 {
        self.progress
            .as_ref()
            .map_or(-1, |p| p.position.load(Ordering::Relaxed))
    }

    /// Batocera's `getPercent`: the download progress of a body streamed
    /// to a file, -1 when the size is unknown or the body is kept in
    /// memory.
    pub fn get_percent(&self) -> i32 {
        let Some(progress) = &self.progress else {
            return -1;
        };
        let total = progress.total.load(Ordering::Relaxed);
        let position = progress.position.load(Ordering::Relaxed);
        if total <= 0 || position < 0 {
            return -1;
        }
        i32::try_from(position * 100 / total).unwrap_or(-1)
    }

    /// Batocera's `getResponseHeaders`: the headers of the final response
    /// of a request made with options, names in lowercase, in the order
    /// received (Batocera also keeps those of the redirects).
    #[cfg(test)]
    pub fn get_response_headers(&self) -> &[(String, String)] {
        &self.response_headers
    }

    /// Batocera's `getResponseHeader`: the value of a response header (the
    /// last one when repeated), `None` when absent.
    ///
    /// Batocera bug fixed: names were compared case-sensitively, so a
    /// lowercase `retry-after` (HTTP/2) was missed.
    pub fn get_response_header(&self, header: &str) -> Option<&str> {
        self.response_headers
            .iter()
            .rev()
            .find(|(name, _)| name.eq_ignore_ascii_case(header))
            .map(|(_, value)| value.as_str())
    }

    /// The delay a `429` (or `503`) response asks for in its `Retry-After`
    /// header, `None` without the header.
    ///
    /// Batocera reads the header with `toInteger` (`"120"` is 120 s, other
    /// text 0 s); an HTTP date, which Batocera read as 0 s (an immediate
    /// retry), is the time left until that date here. Batocera bug fixed:
    /// Batocera narrows the number to an `int` and multiplies it by 1000
    /// (milliseconds) in an `int`, which overflows past 2147483 s; the
    /// 64-bit value is kept here.
    pub fn get_retry_after(&self) -> Option<Duration> {
        let value = self.get_response_header("Retry-After")?.trim();
        if value.is_empty() {
            return None;
        }
        let seconds = match chrono::DateTime::parse_from_rfc2822(value) {
            Ok(date) => (date.timestamp() - chrono::Utc::now().timestamp()).max(0),
            Err(_) => string_util::to_integer_i64(value).max(0),
        };
        Some(Duration::from_secs(seconds as u64))
    }
}

impl Drop for HttpReq {
    /// `~HttpReq()`: abandons a transfer still in progress (its thread
    /// removes the partial `.tmp` file).
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests;
