//! The HTTP client of the network music sources: JSON requests and the
//! audio streams themselves, on the music thread (or a menu's background
//! call), never on the UI thread.
//!
//! [`HttpReq`](crate::core::http_req::HttpReq) reads whole bodies on a
//! thread of its own; a radio never ends, so the streams have this client:
//! the body is read as it is decoded, and [`Client::interrupt`] (the user
//! skips the track, a game starts) ends a blocked read at once.
//!
//! Every wait is bounded: [`CONNECT_TIMEOUT`] to connect, [`READ_TIMEOUT`]
//! without a byte, [`Request::timeout`] for a whole JSON answer, and a
//! stream trickling less than [`MIN_BYTES`] in [`MIN_BYTES_WINDOW`] counts
//! as dropped. Bodies kept in memory are at most [`MAX_JSON`].
//!
//! Old `SHOUTcast` servers answer `ICY 200 OK` instead of an HTTP status
//! line, which the HTTP client refuses: [`Client::open`] then asks again
//! over a plain socket ([`open_icy`]).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::app::scrapers::rapid_json::Document;
use crate::core::utils::redact;

/// How long a connection (TLS included) may take.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// How long a server may send nothing.
pub const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// The largest JSON answer read.
pub const MAX_JSON: u64 = 4 * 1024 * 1024;
/// A stream slower than this over [`MIN_BYTES_WINDOW`] is dropped (4 kbps:
/// below any audio codec used on the web).
const MIN_BYTES: u64 = 10 * 1024;
const MIN_BYTES_WINDOW: Duration = Duration::from_secs(20);
/// Redirections followed (radio stations often have two or three).
const MAX_REDIRECTS: u32 = 5;
/// 2026-01-01T00:00:00Z: an earlier clock was never set, and no HTTPS
/// certificate can be checked with it.
const CLOCK_PLAUSIBLE_SINCE: u64 = 1_767_225_600;

/// What the servers are told we are.
pub const USER_AGENT: &str = "MiSTerStation";

/// Why a source does not play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamError {
    /// No network, no server, or it stopped answering.
    Offline(String),
    /// The clock is not set, so HTTPS cannot be checked.
    Clock,
    /// The server's certificate is not trusted.
    Certificate,
    /// The account's token is refused (401, 403).
    Unauthorized,
    /// Another HTTP error.
    Http(u16),
    /// The stream is in a format that is not played.
    Unsupported(String),
    /// The answer makes no sense.
    BadReply(String),
    /// The playlist has nothing to play.
    NothingToPlay,
    /// No account is linked.
    NotLinked,
    /// [`Client::interrupt`].
    Interrupted,
}

impl std::fmt::Display for StreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Offline(why) => write!(f, "no answer ({why})"),
            Self::Clock => f.write_str("the clock is not set, HTTPS cannot be used"),
            Self::Certificate => f.write_str("the server's certificate is not trusted"),
            Self::Unauthorized => f.write_str("the account is refused"),
            Self::Http(code) => write!(f, "HTTP error {code}"),
            Self::Unsupported(what) => write!(f, "format not played: {what}"),
            Self::BadReply(what) => write!(f, "unexpected answer: {what}"),
            Self::NothingToPlay => f.write_str("nothing to play"),
            Self::NotLinked => f.write_str("no account linked"),
            Self::Interrupted => f.write_str("interrupted"),
        }
    }
}

pub type Result<T> = std::result::Result<T, StreamError>;

/// Whether the clock can be used to check a certificate.
pub fn clock_usable() -> bool {
    clock_usable_at(SystemTime::now())
}

fn clock_usable_at(now: SystemTime) -> bool {
    now.duration_since(UNIX_EPOCH)
        .is_ok_and(|d| d.as_secs() >= CLOCK_PLAUSIBLE_SINCE)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One request.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    /// `Some`: a POST of this JSON (or form, see [`Request::form`]).
    body: Option<(String, &'static str)>,
    /// The server's certificate is not checked (the user's own server,
    /// when they said so).
    pub insecure: bool,
    /// The headers hold a secret: redirections are not followed, so it is
    /// never sent to another server.
    pub secret: bool,
    /// The time a whole JSON answer may take.
    pub timeout: Duration,
}

/// The URL and headers may hold a token: never shown as they are.
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("url", &redact::url(&self.url))
            .field("insecure", &self.insecure)
            .finish_non_exhaustive()
    }
}

impl Request {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            headers: Vec::new(),
            body: None,
            insecure: false,
            secret: false,
            timeout: Duration::from_secs(15),
        }
    }

    #[must_use]
    pub fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    #[must_use]
    pub fn json(mut self, body: String) -> Self {
        self.body = Some((body, "application/json"));
        self
    }

    #[must_use]
    pub fn form(mut self, body: &str) -> Self {
        self.body = Some((body.to_owned(), "application/x-www-form-urlencoded"));
        self
    }

    #[must_use]
    pub fn within(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

/// What an [`Client::interrupt`] ends.
#[derive(Default)]
struct Current {
    agent: Option<ureq::Agent>,
    socket: Option<TcpStream>,
    /// Counts the interruptions: a request that was running across one
    /// fails with [`StreamError::Interrupted`].
    interruptions: u64,
    /// [`Client::close`]: no request is made any more.
    closed: bool,
}

/// A client: its requests are made one at a time, by one thread, and
/// interrupted by another.
pub struct Client {
    current: Mutex<Current>,
    /// Wakes [`Client::wait`].
    interrupted: Condvar,
    /// [`clock_usable`] (the tests' own clock).
    clock: fn() -> bool,
}

/// An open audio stream.
pub struct Body {
    pub content_type: String,
    /// `icy-metaint`: a title block every this many bytes.
    pub icy_metaint: Option<usize>,
    /// The answer starts at the byte asked for (`206`).
    pub partial: bool,
    pub reader: StreamReader,
}

impl Client {
    pub fn new() -> Arc<Self> {
        Self::with_clock(clock_usable)
    }

    pub(super) fn with_clock(clock: fn() -> bool) -> Arc<Self> {
        Arc::new(Self {
            current: Mutex::default(),
            interrupted: Condvar::new(),
            clock,
        })
    }

    /// HTTPS needs a clock, unless the certificate is not checked.
    fn check_clock(&self, request: &Request) -> Result<()> {
        if request.url.starts_with("https:") && !request.insecure && !(self.clock)() {
            return Err(StreamError::Clock);
        }
        Ok(())
    }

    /// Whether HTTPS can be used.
    pub fn https_usable(&self) -> bool {
        (self.clock)()
    }

    /// Ends the request or stream in progress (any thread); the next
    /// request is made normally.
    pub fn interrupt(&self) {
        let mut current = lock(&self.current);
        current.interruptions += 1;
        let agent = current.agent.take();
        let socket = current.socket.take();
        drop(current);
        self.interrupted.notify_all();
        if let Some(agent) = agent {
            agent.shutdown();
        }
        if let Some(socket) = socket {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    /// Like [`interrupt`](Self::interrupt), for good.
    pub fn close(&self) {
        lock(&self.current).closed = true;
        self.interrupt();
    }

    /// Sleeps, unless interrupted.
    pub fn wait(&self, duration: Duration) -> Result<()> {
        let current = lock(&self.current);
        let before = current.interruptions;
        let (current, _) = self
            .interrupted
            .wait_timeout_while(current, duration, |c| {
                !c.closed && c.interruptions == before
            })
            .unwrap_or_else(PoisonError::into_inner);
        if current.closed || current.interruptions != before {
            return Err(StreamError::Interrupted);
        }
        Ok(())
    }

    fn interruptions(&self) -> u64 {
        lock(&self.current).interruptions
    }

    /// The error to report for `e`, which happened to a request made when
    /// there were `before` interruptions.
    fn error(&self, before: u64, e: StreamError) -> StreamError {
        let current = lock(&self.current);
        if current.closed || current.interruptions != before {
            StreamError::Interrupted
        } else {
            e
        }
    }

    fn agent(&self, before: u64, request: &Request) -> Result<ureq::Agent> {
        let tls = ureq::tls::TlsConfig::builder()
            .disable_verification(request.insecure)
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(if request.secret { 0 } else { MAX_REDIRECTS })
            .max_redirects_will_error(false)
            .user_agent(USER_AGENT)
            .timeout_resolve(Some(CONNECT_TIMEOUT))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(READ_TIMEOUT))
            .timeout_per_read(Some(READ_TIMEOUT))
            .timeout_per_write(Some(READ_TIMEOUT))
            .tls_config(tls)
            .build()
            .into();
        let mut current = lock(&self.current);
        if current.closed || current.interruptions != before {
            return Err(StreamError::Interrupted);
        }
        current.agent = Some(agent.clone());
        Ok(agent)
    }

    fn send(
        agent: &ureq::Agent,
        request: &Request,
        whole: Option<Duration>,
    ) -> std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        if let Some((body, content_type)) = &request.body {
            let mut r = agent
                .post(&request.url)
                .config()
                .timeout_global(whole)
                .build()
                .header("Content-Type", *content_type);
            for (name, value) in &request.headers {
                r = r.header(*name, value.as_str());
            }
            r.send(body.as_bytes())
        } else {
            let mut r = agent
                .get(&request.url)
                .config()
                .timeout_global(whole)
                .build();
            for (name, value) in &request.headers {
                r = r.header(*name, value.as_str());
            }
            r.call()
        }
    }

    /// The JSON answer to `request`; an empty body is `null`.
    pub fn json(&self, request: &Request) -> Result<Document> {
        self.json_and_url(request).map(|(document, _)| document)
    }

    /// The JSON answer and the URL it came from (after the redirections).
    pub fn json_and_url(&self, request: &Request) -> Result<(Document, String)> {
        use ureq::ResponseExt;

        self.check_clock(request)?;
        let before = self.interruptions();
        let agent = self.agent(before, request)?;
        let fail = |e: &ureq::Error| self.error(before, stream_error(e));
        let mut response =
            Self::send(&agent, request, Some(request.timeout)).map_err(|e| fail(&e))?;
        let url = response.get_uri().to_string();
        check_status(response.status().as_u16())?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_JSON)
            .read_to_vec()
            .map_err(|e| fail(&e))?;
        let text = bytes.trim_ascii();
        if text.is_empty() {
            return Ok((Document::parse(b"null"), url));
        }
        let document = Document::parse(text);
        if document.has_parse_error() {
            return Err(StreamError::BadReply("not JSON".to_owned()));
        }
        Ok((document, url))
    }

    /// Opens an audio stream, from the byte `from` when it is not 0.
    pub fn open(&self, request: &Request, from: u64) -> Result<Body> {
        self.check_clock(request)?;
        let before = self.interruptions();
        let agent = self.agent(before, request)?;
        let mut asked = request.clone().header("Icy-MetaData", "1");
        if from > 0 {
            asked = asked.header("Range", format!("bytes={from}-"));
        }
        let response = match Self::send(&agent, &asked, None) {
            Ok(r) => r,
            // not HTTP: an old SHOUTcast server
            Err(ureq::Error::Protocol(_) | ureq::Error::Http(_))
                if request.url.starts_with("http://") && request.headers.is_empty() =>
            {
                return self.open_icy(before, &request.url);
            }
            Err(e) => return Err(self.error(before, stream_error(&e))),
        };
        let status = response.status().as_u16();
        check_status(status)?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .map(|v| String::from_utf8_lossy(v.as_bytes()).trim().to_owned())
        };
        let content_type = header("content-type").unwrap_or_default();
        let icy_metaint = header("icy-metaint").and_then(|v| v.parse().ok());
        let body = response.into_body().into_with_config().limit(u64::MAX);
        Ok(Body {
            content_type,
            icy_metaint,
            partial: status == 206,
            reader: StreamReader::new(Box::new(body.reader())),
        })
    }

    /// The stream of a server answering `ICY 200 OK`, over a plain socket.
    fn open_icy(&self, before: u64, url: &str) -> Result<Body> {
        let offline = |e: io::Error| self.error(before, StreamError::Offline(e.to_string()));
        let bad = || StreamError::BadReply("not an audio stream".to_owned());
        let rest = url.strip_prefix("http://").ok_or_else(bad)?;
        let (authority, path) = rest.find('/').map_or((rest, "/"), |i| rest.split_at(i));
        // (no user name: the request had no header)
        let host = authority.rsplit('@').next().unwrap_or(authority);
        let with_port = if host.rsplit(']').next().is_some_and(|h| h.contains(':')) {
            host.to_owned()
        } else {
            format!("{host}:80")
        };
        let address = with_port
            .to_socket_addrs()
            .map_err(offline)?
            .next()
            .ok_or_else(bad)?;
        let mut socket = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(offline)?;
        socket
            .set_read_timeout(Some(READ_TIMEOUT))
            .map_err(offline)?;
        socket
            .set_write_timeout(Some(READ_TIMEOUT))
            .map_err(offline)?;
        {
            let mut current = lock(&self.current);
            if current.closed || current.interruptions != before {
                return Err(StreamError::Interrupted);
            }
            current.socket = socket.try_clone().ok();
        }
        if path.bytes().any(|c| c <= b' ') {
            return Err(bad());
        }
        socket
            .write_all(
                format!(
                    "GET {path} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: {USER_AGENT}\r\n\
                     Icy-MetaData: 1\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            )
            .map_err(offline)?;

        // the head: 16 KB and 64 lines at most
        let mut reader = BufReader::new(socket);
        let mut head = (&mut reader).take(16 * 1024);
        let mut line = Vec::new();
        head.read_until(b'\n', &mut line).map_err(offline)?;
        let first = String::from_utf8_lossy(&line).into_owned();
        let mut words = first.split_ascii_whitespace();
        if words.next() != Some("ICY") {
            return Err(bad());
        }
        check_status(words.next().and_then(|c| c.parse().ok()).ok_or_else(bad)?)?;
        let (mut content_type, mut icy_metaint) = (String::new(), None);
        let mut ended = false;
        for _ in 0..64 {
            line.clear();
            head.read_until(b'\n', &mut line).map_err(offline)?;
            let text = String::from_utf8_lossy(&line);
            let text = text.trim();
            if text.is_empty() {
                ended = !line.is_empty();
                break;
            }
            if let Some((name, value)) = text.split_once(':') {
                match name.trim().to_ascii_lowercase().as_str() {
                    "content-type" => value.trim().clone_into(&mut content_type),
                    "icy-metaint" => icy_metaint = value.trim().parse().ok(),
                    _ => {}
                }
            }
        }
        if !ended {
            return Err(bad());
        }
        Ok(Body {
            content_type,
            icy_metaint,
            partial: false,
            reader: StreamReader::new(Box::new(reader)),
        })
    }
}

fn check_status(status: u16) -> Result<()> {
    match status {
        200..=299 => Ok(()),
        401 | 403 => Err(StreamError::Unauthorized),
        code => Err(StreamError::Http(code)),
    }
}

/// The kind of a client error. Its text never holds the URL.
fn stream_error(e: &ureq::Error) -> StreamError {
    use ureq::Error as E;
    match e {
        E::Rustls(e) if e.to_string().contains("certificate") => StreamError::Certificate,
        E::Io(e) if e.to_string().contains("invalid peer certificate") => StreamError::Certificate,
        E::HostNotFound => StreamError::Offline("unknown host".to_owned()),
        E::Timeout(_) => StreamError::Offline("timeout".to_owned()),
        E::ConnectionFailed => StreamError::Offline("connection failed".to_owned()),
        E::Io(e) => StreamError::Offline(e.kind().to_string()),
        E::BadUri(_) => StreamError::BadReply("bad address".to_owned()),
        E::BodyExceedsLimit(_) => StreamError::BadReply("answer too large".to_owned()),
        E::Protocol(_) | E::Http(_) => StreamError::BadReply("not HTTP".to_owned()),
        E::Rustls(_) | E::Tls(_) => StreamError::BadReply("TLS error".to_owned()),
        _ => StreamError::BadReply("request failed".to_owned()),
    }
}

/// What the reader of a stream saw, for the thread decoding it: the
/// decoders turn a network error into one of their own.
#[derive(Clone, Default)]
pub struct ReadState {
    bytes: Arc<AtomicU64>,
    error: Arc<Mutex<Option<String>>>,
}

impl ReadState {
    /// Bytes received.
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    /// The error that ended the stream.
    pub fn error(&self) -> Option<String> {
        lock(&self.error).clone()
    }
}

/// The body of a stream: counts its bytes, keeps its error, and fails
/// when the server trickles.
pub struct StreamReader {
    inner: Box<dyn Read + Send>,
    state: ReadState,
    /// Time spent waiting for the server, and bytes received, since the
    /// last [`MIN_BYTES`].
    waited: Duration,
    window_bytes: u64,
}

impl StreamReader {
    pub fn new(inner: Box<dyn Read + Send>) -> Self {
        Self {
            inner,
            state: ReadState::default(),
            waited: Duration::ZERO,
            window_bytes: 0,
        }
    }

    pub fn state(&self) -> ReadState {
        self.state.clone()
    }
}

impl Read for StreamReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // only the time spent waiting for the server counts: the thread
        // sleeps while its buffer is full, and while the music is paused
        let start = Instant::now();
        let result = self.inner.read(buf);
        self.waited += start.elapsed();
        match result {
            Ok(n) => {
                self.state.bytes.fetch_add(n as u64, Ordering::Relaxed);
                self.window_bytes += n as u64;
                if self.window_bytes >= MIN_BYTES {
                    self.waited = Duration::ZERO;
                    self.window_bytes = 0;
                } else if n > 0 && self.waited > MIN_BYTES_WINDOW {
                    *lock(&self.state.error) = Some("too slow".to_owned());
                    return Err(io::ErrorKind::TimedOut.into());
                }
                Ok(n)
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Err(e),
            Err(e) => {
                *lock(&self.state.error) = Some(e.kind().to_string());
                Err(e)
            }
        }
    }
}

/// `application/x-www-form-urlencoded` pairs.
pub fn query(pairs: &[(&str, &str)]) -> String {
    let encode = crate::core::http_req::HttpReq::url_encode;
    pairs
        .iter()
        .map(|(k, v)| format!("{k}={}", encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// The longest name or title kept.
const MAX_TEXT: usize = 200;

/// A name or title a server gives, fit to be shown: one line, no control
/// or text direction character, at most [`MAX_TEXT`] characters.
pub fn clean_text(text: &str) -> String {
    let mut out = String::new();
    let mut count = 0;
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() {
            space = !out.is_empty();
            continue;
        }
        // zero-width and direction controls, private use (the theme fonts
        // draw their icons there)
        if matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFFD}'
            | '\u{E000}'..='\u{F8FF}')
        {
            continue;
        }
        if count >= MAX_TEXT {
            break;
        }
        if std::mem::take(&mut space) {
            out.push(' ');
            count += 1;
        }
        out.push(c);
        count += 1;
    }
    out
}

#[cfg(test)]
mod tests;
