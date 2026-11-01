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
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use super::utils::file_system_util;

/// `HttpReq::Status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    /// request is in progress
    InProgress = 0,
    /// request completed successfully, get it with getContent()
    Success = 1,
    /// some error happened, get it with getErrorMsg()
    IoError = 2,
    /// some invalid HTTP response status code happened (non-200)
    BadStatusCode = 3,
    /// the HTTP response was invalid
    InvalidResponse = 4,
}

impl std::fmt::Display for Status {
    /// ES streams the enum as its integer value.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", *self as i32)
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

/// The response's HTTP status code and body, or curl's error text.
type Outcome = Result<(u16, Vec<u8>), String>;

/// `class HttpReq`.
pub struct HttpReq {
    status: Status,
    content: Vec<u8>,
    response_code: u16,
    error_msg: String,
    result: Option<Receiver<Outcome>>,
    cancel: Arc<AtomicBool>,
}

/// curl's `CURLE_RECV_ERROR` text.
const RECV_ERROR: &str = "Failure when receiving data from the peer";

/// `curl_easy_strerror` of the `CURLcode` curl would report for `error`.
fn curl_strerror(error: &ureq::Error) -> String {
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

/// The transfer, on the request's thread.
fn perform(agent: &ureq::Agent, url: &str, cancel: &AtomicBool) -> Outcome {
    let response = agent
        .get(with_scheme(url).as_ref())
        .call()
        .map_err(|e| curl_strerror(&e))?;
    let code = response.status().as_u16();
    let mut reader = response
        .into_body()
        .into_with_config()
        .limit(u64::MAX)
        .reader();

    let mut content = Vec::new();
    let mut buffer = vec![0u8; 16 * 1024];
    loop {
        // the HttpReq was dropped: stop like curl_multi_remove_handle
        if cancel.load(Ordering::Relaxed) {
            return Err("Operation was aborted by an application callback".to_owned());
        }
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => content.extend_from_slice(&buffer[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(curl_strerror(&ureq::Error::from(e))),
        }
    }
    Ok((code, content))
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
    pub fn is_url(s: &str) -> bool {
        //the worst guess
        !s.is_empty()
            && !file_system_util::exists(s)
            && (s.contains("http://") || s.contains("https://") || s.contains("www."))
    }

    /// `HttpReq(url)`: starts the request.
    pub fn new(url: &str) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut req = Self {
            status: Status::InProgress,
            content: Vec::new(),
            response_code: 0,
            error_msg: String::new(),
            result: None,
            cancel: cancel.clone(),
        };

        let (tx, rx) = std::sync::mpsc::channel();
        let url = url.to_owned();
        let spawned = std::thread::Builder::new()
            .name("HttpReq".to_owned())
            .spawn(move || {
                let _ = tx.send(perform(&AGENT, &url, &cancel));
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
                Ok(Ok((code, content))) => {
                    self.response_code = code;
                    self.content = content;
                    self.status = Status::Success;
                    self.result = None;
                }
                Ok(Err(msg)) => {
                    self.status = Status::IoError;
                    self.on_error(&msg);
                    self.result = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.status = Status::IoError;
                    self.on_error("Unknown error");
                    self.result = None;
                }
            }
        }

        self.status
    }

    /// `getContent()`: mStatus must be REQ_SUCCESS. The raw bytes (images
    /// are binary); see [`get_content_string`](Self::get_content_string)
    /// for text.
    pub fn get_content(&self) -> &[u8] {
        debug_assert_eq!(self.status, Status::Success);
        &self.content
    }

    /// The content as text (invalid UTF-8 replaced).
    pub fn get_content_string(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(self.get_content())
    }

    /// MiSTerStation addition: the HTTP status code of the response
    /// (curl's `CURLINFO_RESPONSE_CODE`), 0 until the request succeeded.
    /// Any status is still a success (see the module docs); the scrapers
    /// use it to tell "not found" from other answers.
    pub fn get_response_code(&self) -> u16 {
        self.response_code
    }

    /// `onError`.
    fn on_error(&mut self, msg: &str) {
        self.error_msg = msg.to_owned();
    }

    /// `getErrorMsg`.
    pub fn get_error_msg(&self) -> String {
        self.error_msg.clone()
    }
}

impl Drop for HttpReq {
    /// `~HttpReq()`: abandons a transfer still in progress.
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::Instant;

    /// A tiny HTTP/1.1 server: `/redirect/N` redirects N times to `/ok`,
    /// `/missing` is a 404 page, anything else returns its path.
    fn server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                let mut headers = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    headers.push_str(&line);
                }
                let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
                let (status, location, body) = if let Some(n) = path.strip_prefix("/redirect/") {
                    let n: u32 = n.parse().unwrap();
                    let next = if n > 1 {
                        format!("/redirect/{}", n - 1)
                    } else {
                        "/ok".to_owned()
                    };
                    ("302 Found", Some(next), String::new())
                } else if path == "/missing" {
                    ("404 Not Found", None, "no such page".to_owned())
                } else if path == "/headers" {
                    ("200 OK", None, headers.to_lowercase())
                } else {
                    ("200 OK", None, path.clone())
                };
                let mut response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                if let Some(location) = location {
                    response += &format!("Location: {location}\r\n");
                }
                response += "\r\n";
                response += &body;
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("127.0.0.1:{}", addr.port())
    }

    fn finish(req: &mut HttpReq) -> Status {
        let start = Instant::now();
        while req.status() == Status::InProgress {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        req.status()
    }

    #[test]
    fn requests() {
        let host = server();

        let mut req = HttpReq::new(&format!("http://{host}/hello"));
        assert_eq!(req.get_response_code(), 0);
        assert_eq!(finish(&mut req), Status::Success);
        assert_eq!(req.get_content(), b"/hello");
        assert_eq!(req.get_response_code(), 200);

        // no scheme: http, like curl
        let mut req = HttpReq::new(&format!("{host}/plain"));
        assert_eq!(finish(&mut req), Status::Success);
        assert_eq!(req.get_content_string(), "/plain");

        // ES quirk: an error page is a success
        let mut req = HttpReq::new(&format!("http://{host}/missing"));
        assert_eq!(finish(&mut req), Status::Success);
        assert_eq!(req.get_content(), b"no such page");
        assert_eq!(req.get_response_code(), 404);

        // no User-Agent, no compression
        let mut req = HttpReq::new(&format!("http://{host}/headers"));
        assert_eq!(finish(&mut req), Status::Success);
        let headers = req.get_content_string().into_owned();
        assert!(!headers.contains("user-agent"), "{headers}");
        assert!(!headers.contains("accept-encoding"), "{headers}");

        let mut req = HttpReq::new(&format!("http://{host}/redirect/2"));
        assert_eq!(finish(&mut req), Status::Success);
        assert_eq!(req.get_content(), b"/ok");

        let mut req = HttpReq::new(&format!("http://{host}/redirect/3"));
        assert_eq!(finish(&mut req), Status::IoError);
        assert_eq!(
            req.get_error_msg(),
            "Number of redirects hit maximum amount"
        );
    }

    #[test]
    fn errors() {
        // a port nobody listens on
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut req = HttpReq::new(&format!("http://127.0.0.1:{port}/"));
        assert_eq!(finish(&mut req), Status::IoError);
        assert_eq!(req.get_error_msg(), "Couldn't connect to server");

        let mut req = HttpReq::new("http://bad host/");
        assert_eq!(finish(&mut req), Status::IoError);
        assert_eq!(
            req.get_error_msg(),
            "URL using bad/illegal format or missing URL"
        );
        assert_eq!(Status::IoError.to_string(), "2");

        // dropping a request in progress is fine
        drop(HttpReq::new(&format!("http://127.0.0.1:{port}/")));
    }

    /// A server that accepts connections, sends `head` (if any), then
    /// never answers again.
    fn stalled_server(head: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut open = Vec::new();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let _ = stream.write_all(head.as_bytes());
                open.push(stream);
            }
        });
        format!("http://127.0.0.1:{}/", addr.port())
    }

    #[test]
    fn stalled_transfers_time_out() {
        // ES bug fixed: ES waits forever for a silent server
        let agent = new_agent(Duration::from_millis(200));
        let cancel = AtomicBool::new(false);
        for head in ["", "HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npartial"] {
            let url = stalled_server(head);
            let start = Instant::now();
            assert_eq!(
                perform(&agent, &url, &cancel),
                Err("Timeout was reached".to_owned()),
                "{head:?}"
            );
            assert!(start.elapsed() < Duration::from_secs(10));
        }
        assert_eq!(READ_TIMEOUT, Duration::from_secs(60));
    }

    #[test]
    fn encoding_and_url_guess() {
        assert_eq!(
            HttpReq::url_encode("Super Mario (USA)!~._-"),
            "Super%20Mario%20%28USA%29%21~._-"
        );
        assert_eq!(HttpReq::url_encode("é/&"), "%C3%A9%2F%26");
        assert!(HttpReq::is_url("https://a.b/c.png"));
        assert!(HttpReq::is_url("see www.x.org"));
        assert!(!HttpReq::is_url("/roms/snes/a.png"));
        assert!(!HttpReq::is_url(""));
    }
}
