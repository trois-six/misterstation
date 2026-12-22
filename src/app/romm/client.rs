//! The HTTP client of the RomM integration (Batocera's `RommClient`):
//! blocking calls for the worker threads, never for the UI thread.
//!
//! `core::http_req` (one thread per request, texts to post) does not fit:
//! a synchronization makes hundreds of small requests to one server over
//! kept connections, a download is resumed (`Range`) and a save is posted
//! as bytes. Same client library, TLS and roots, and its error texts.
//!
//! * **Quick failures**: 5 s to connect, 30 s without a byte from the
//!   server; a cancelled call ends at the next piece of the body.
//! * **The token stays on the server**: it is only sent to the address the
//!   user set, and a redirection to another host does not carry it.
//! * **HTTPS**: certificates are checked against Mozilla's roots, as for
//!   every other download. A certificate the user made themselves is only
//!   accepted with ALLOW SELF-SIGNED CERTIFICATE (`romm.insecure`, off by
//!   default, named so in the menu): the connection is then encrypted but
//!   the server not authenticated. A refused certificate is an error that
//!   says so ([`Error::Certificate`]), never a silent downgrade. Without a
//!   clock (1970: no RTC, no NTP offline) no certificate looks valid: that
//!   is another error ([`Error::Clock`]), which names the clock.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ureq::config::RedirectAuthHeaders;
use ureq::tls::TlsConfig;

use super::config::Config;
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::core::http_req;
use crate::core::locale::tr;
use crate::core::utils::redact;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// The largest answer kept in memory (a page of games is about 1 MB).
const MAX_ANSWER: u64 = 32 * 1024 * 1024;
/// No clock before 2026 is right (`mister::system::update::clock`).
const MIN_PLAUSIBLE_CLOCK: u64 = 1_767_225_600;

/// Why a call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Cancelled,
    /// No answer: the server is away, too slow, or cut the transfer.
    Unreachable(String),
    /// The server's certificate was refused.
    Certificate,
    /// HTTPS with a clock that is not set.
    Clock,
    /// An HTTP error: its status and what the server says about it.
    Http(u16, String),
    /// The answer is not what RomM answers.
    Invalid,
    /// Writing the file failed.
    Storage(String),
}

impl Error {
    /// The token is no longer accepted.
    pub fn is_unauthorized(&self) -> bool {
        matches!(self, Self::Http(401 | 403, _))
    }

    /// The server does not know the route.
    pub fn is_missing_route(&self) -> bool {
        matches!(self, Self::Http(404 | 405 | 422, _))
    }

    /// Worth asking again, for less: the server is slow or busy.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::Unreachable(_) | Self::Http(408 | 429 | 500..=599, _)
        )
    }

    /// The text shown to the user.
    pub fn message(&self) -> String {
        match self {
            Self::Cancelled => tr("CANCELLED").to_owned(),
            Self::Unreachable(e) => format!("{} ({e})", tr("SERVER UNREACHABLE")),
            Self::Certificate => tr(
                "THE SERVER'S CERTIFICATE WAS REFUSED. IF YOU CREATED IT YOURSELF, TURN ON ALLOW SELF-SIGNED CERTIFICATE.",
            )
            .to_owned(),
            Self::Clock => tr(
                "THE CLOCK IS NOT SET: HTTPS CANNOT BE CHECKED. SET THE DATE, OR USE AN HTTP ADDRESS.",
            )
            .to_owned(),
            Self::Http(401 | 403, _) => {
                tr("AUTHORIZATION REJECTED, PAIR THIS DEVICE AGAIN").to_owned()
            }
            Self::Http(status, detail) if detail.is_empty() => format!("HTTP {status}"),
            Self::Http(status, detail) => format!("HTTP {status}: {detail}"),
            Self::Invalid => tr("INVALID SERVER RESPONSE").to_owned(),
            Self::Storage(e) => e.clone(),
        }
    }
}

/// How an existing part of a download was used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Received {
    /// The bytes in the file.
    pub size: u64,
    /// The bytes that were already there.
    pub resumed: u64,
}

/// A server and the token for it.
#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    base: String,
    token: String,
}

fn agent(allow_self_signed: bool, read_timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(3)
        .redirect_auth_headers(RedirectAuthHeaders::SameHost)
        .http_status_as_error(false)
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_per_read(Some(read_timeout))
        .user_agent("MiSTerStation")
        .tls_config(
            TlsConfig::builder()
                .disable_verification(allow_self_signed)
                .build(),
        )
        .build()
        .into()
}

/// Whether HTTPS can trust the clock.
fn clock_is_set() -> bool {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .is_ok_and(|d| d.as_secs() >= MIN_PLAUSIBLE_CLOCK)
}

/// The error of a transfer curl would report as `text`.
fn transport_error(text: String, clock_set: bool) -> Error {
    if text.starts_with("SSL peer certificate") {
        return if clock_set {
            Error::Certificate
        } else {
            Error::Clock
        };
    }
    Error::Unreachable(text)
}

/// `FastAPI`'s `detail`: a text, an object with a `message`, or the list of
/// the refused parameters.
fn error_detail(body: &[u8]) -> String {
    let doc = Document::parse(body);
    let detail = doc.root().get("detail");
    let text = if detail.is_string() {
        detail.get_string().into_owned()
    } else if detail.is_array() {
        detail.at(0).string_member("msg").unwrap_or_default()
    } else {
        ["message", "error", "code"]
            .iter()
            .find_map(|k| detail.string_member(k))
            .unwrap_or_default()
    };
    text.chars().filter(|c| !c.is_control()).take(200).collect()
}

impl Client {
    pub fn new(base: &str, token: &str, allow_self_signed: bool) -> Self {
        Self::with_read_timeout(base, token, allow_self_signed, READ_TIMEOUT)
    }

    fn with_read_timeout(base: &str, token: &str, insecure: bool, timeout: Duration) -> Self {
        Self {
            agent: agent(insecure, timeout),
            base: base.to_owned(),
            token: token.to_owned(),
        }
    }

    /// The client of the paired server.
    pub fn of(config: &Config) -> Self {
        Self::new(
            &config.url,
            &config.credentials.token,
            config.allow_self_signed,
        )
    }

    /// The same, for a question that cannot wait: before a launch.
    pub fn hurried(config: &Config, timeout: Duration) -> Self {
        Self::with_read_timeout(
            &config.url,
            &config.credentials.token,
            config.allow_self_signed,
            timeout,
        )
    }

    /// The address of `path` on the server; another address is left as it
    /// is (and never requested with the token: see [`Self::call`]).
    pub fn url(&self, path: &str) -> String {
        if path.contains("://") {
            path.to_owned()
        } else {
            format!("{}/{}", self.base, path.trim_start_matches('/'))
        }
    }

    fn call(
        &self,
        path: &str,
        body: Option<(&str, &[u8])>,
        range: Option<u64>,
        accept: &str,
    ) -> Result<ureq::http::Response<ureq::Body>, Error> {
        let url = self.url(path);
        // a path the server gave can never send the token elsewhere
        if !url.starts_with(&self.base) {
            return Err(Error::Invalid);
        }
        let bearer = format!("Bearer {}", self.token);
        let answer = match body {
            None => {
                let mut request = self.agent.get(&url).header("Accept", accept);
                if !self.token.is_empty() {
                    request = request.header("Authorization", &bearer);
                }
                if let Some(from) = range {
                    request = request.header("Range", format!("bytes={from}-"));
                }
                request.call()
            }
            Some((content_type, data)) => {
                let mut request = self
                    .agent
                    .post(&url)
                    .header("Accept", accept)
                    .header("Content-Type", content_type);
                if !self.token.is_empty() {
                    request = request.header("Authorization", &bearer);
                }
                request.send(data)
            }
        };
        answer.map_err(|e| {
            let text = http_req::curl_strerror(&e);
            log::warn!("RomM: {}: {text}", redact::url(&url));
            transport_error(text, clock_is_set())
        })
    }

    /// The body of an answer kept in memory; an HTTP error as an error.
    fn text(
        response: ureq::http::Response<ureq::Body>,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, Error> {
        let status = response.status().as_u16();
        let mut reader = response
            .into_body()
            .into_with_config()
            .limit(MAX_ANSWER)
            .reader();
        let mut out = Vec::new();
        let mut buffer = vec![0u8; 32 * 1024];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => out.extend_from_slice(&buffer[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    return Err(Error::Unreachable(http_req::curl_strerror(
                        &ureq::Error::from(e),
                    )));
                }
            }
        }
        if (200..=299).contains(&status) {
            Ok(out)
        } else {
            Err(Error::Http(status, error_detail(&out)))
        }
    }

    fn json(body: &[u8]) -> Result<Value, Error> {
        let doc = Document::parse(body);
        if doc.has_parse_error() {
            return Err(Error::Invalid);
        }
        Ok(doc.root().clone())
    }

    /// `GET path`, a JSON answer.
    pub fn get(&self, path: &str, cancel: &AtomicBool) -> Result<Value, Error> {
        let response = self.call(path, None, None, "application/json")?;
        let body = Self::text(response, cancel)?;
        Self::json(&body)
    }

    /// `POST path` with a JSON body, a JSON answer (`Null` when empty).
    pub fn post(&self, path: &str, body: &str, cancel: &AtomicBool) -> Result<Value, Error> {
        self.post_bytes(path, "application/json", body.as_bytes(), cancel)
    }

    /// `POST path` with any body.
    pub fn post_bytes(
        &self,
        path: &str,
        content_type: &str,
        body: &[u8],
        cancel: &AtomicBool,
    ) -> Result<Value, Error> {
        let response = self.call(path, Some((content_type, body)), None, "application/json")?;
        let body = Self::text(response, cancel)?;
        if body.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        Self::json(&body)
    }

    /// `POST path` whose refusals say something: the status and the answer.
    pub fn post_any(
        &self,
        path: &str,
        content_type: &str,
        body: &[u8],
        cancel: &AtomicBool,
    ) -> Result<(u16, Value), Error> {
        let mut response = self.call(path, Some((content_type, body)), None, "application/json")?;
        let status = response.status().as_u16();
        *response.status_mut() = ureq::http::StatusCode::OK;
        let body = Self::text(response, cancel)?;
        Ok((status, Self::json(&body).unwrap_or(Value::Null)))
    }

    /// `GET path`, a small file kept in memory (at most `max` bytes).
    pub fn get_small_file(
        &self,
        path: &str,
        max: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, Error> {
        let response = self.call(path, None, None, "*/*")?;
        if response
            .body()
            .content_length()
            .is_some_and(|len| len > max as u64)
        {
            return Err(Error::Invalid);
        }
        let body = Self::text(response, cancel)?;
        if body.len() > max {
            return Err(Error::Invalid);
        }
        Ok(body)
    }

    /// `GET path` into `file`, which may hold the beginning of it (an
    /// interrupted download): the rest is asked for, and the file started
    /// again when the server does not send just that. `expected` is the
    /// file's size, 0 when unknown: more than it is refused without being
    /// written, less is a cut transfer ([`Error::Unreachable`]; the part
    /// stays, to be resumed). `max` bounds a file of unknown size.
    pub fn download(
        &self,
        path: &str,
        file: &Path,
        expected: u64,
        max: u64,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Received, Error> {
        let storage = |e: std::io::Error| Error::Storage(format!("{}: {e}", file.display()));
        let mut have = match std::fs::symlink_metadata(file) {
            Ok(m) if m.is_file() => m.len(),
            Ok(_) => return Err(Error::Storage(format!("{}", file.display()))),
            Err(_) => 0,
        };
        if expected > 0 && have > expected {
            have = 0;
        }
        if expected > 0 && have == expected {
            return Ok(Received {
                size: have,
                resumed: have,
            });
        }
        // an unknown size cannot tell a whole file from a part
        if expected == 0 {
            have = 0;
        }

        let response = self.call(path, None, (have > 0).then_some(have), "*/*")?;
        let status = response.status().as_u16();
        let resumes = status == 206
            && response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with(&format!("bytes {have}-")));
        if !(200..=299).contains(&status) || (status == 206 && !resumes) {
            return match Self::text(response, cancel) {
                Err(e) => Err(e),
                Ok(_) => Err(Error::Invalid),
            };
        }
        if !resumes {
            have = 0;
        }
        let limit = if expected > 0 { expected } else { max };
        if response
            .body()
            .content_length()
            .is_some_and(|len| have.saturating_add(len) > limit)
        {
            return Err(Error::Invalid);
        }

        let mut out = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumes)
            .truncate(!resumes)
            .open(file)
            .map_err(storage)?;
        let mut size = have;
        let mut reader = response
            .into_body()
            .into_with_config()
            .limit(u64::MAX)
            .reader();
        let mut buffer = vec![0u8; 64 * 1024];
        progress(size);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let n = match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(Error::Unreachable(http_req::curl_strerror(
                        &ureq::Error::from(e),
                    )));
                }
            };
            if size + n as u64 > limit {
                return Err(Error::Invalid);
            }
            out.write_all(&buffer[..n]).map_err(storage)?;
            size += n as u64;
            progress(size);
        }
        if expected > 0 && size < expected {
            return Err(Error::Unreachable("Transferred a partial file".to_owned()));
        }
        out.sync_all().map_err(storage)?;
        Ok(Received {
            size,
            resumed: have,
        })
    }
}

/// The members of RomM's answers, tolerant of what is missing or null.
pub trait Json {
    /// A text member, `""` when absent.
    fn text(&self, name: &str) -> String;
    /// A number member (also written as a text), `default` when absent.
    fn number(&self, name: &str, default: f64) -> f64;
    /// A whole number member.
    fn integer(&self, name: &str, default: i64) -> i64;
    /// A positive whole number, 0 otherwise: a size, a count.
    fn count(&self, name: &str) -> u64;
    /// A positive 32-bit identifier, 0 otherwise.
    fn id(&self, name: &str) -> u32;
    fn boolean(&self, name: &str, default: bool) -> bool;
    /// An array of texts, joined.
    fn joined(&self, name: &str, separator: &str) -> String;
    /// The elements of an array.
    fn items(&self) -> &[Value];
}

impl Json for Value {
    fn text(&self, name: &str) -> String {
        self.string_member(name).unwrap_or_default()
    }

    fn number(&self, name: &str, default: f64) -> f64 {
        match self.get(name) {
            Value::Int(i) => f64::from(*i),
            Value::Number(n) => *n,
            v @ Value::String(_) => v.get_string().trim().parse().unwrap_or(default),
            _ => default,
        }
    }

    fn integer(&self, name: &str, default: i64) -> i64 {
        let n = self.number(name, f64::NAN);
        #[allow(clippy::cast_possible_truncation)] // (saturates)
        if n.is_nan() { default } else { n as i64 }
    }

    fn count(&self, name: &str) -> u64 {
        u64::try_from(self.integer(name, 0)).unwrap_or(0)
    }

    fn id(&self, name: &str) -> u32 {
        u32::try_from(self.integer(name, 0)).unwrap_or(0)
    }

    fn boolean(&self, name: &str, default: bool) -> bool {
        match self.get(name) {
            Value::True => true,
            Value::False => false,
            _ => default,
        }
    }

    fn joined(&self, name: &str, separator: &str) -> String {
        let texts: Vec<_> = self
            .get(name)
            .items()
            .iter()
            .filter(|v| v.is_string())
            .map(Value::get_string)
            .collect();
        texts.join(separator)
    }

    fn items(&self) -> &[Value] {
        match self {
            Value::Array(a) => a,
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Answer, FakeServer};
    use super::*;

    static GO: AtomicBool = AtomicBool::new(false);

    #[test]
    fn the_token_and_json_answers() {
        let server = FakeServer::start(|r| {
            assert_eq!(r.header("authorization"), "Bearer tok");
            match r.path.as_str() {
                "/api/x" => Answer::json(r#"{"a":[1,"2"],"s":5000000000}"#),
                "/api/y" => Answer::status(400, r#"{"detail":"bad thing"}"#),
                "/api/z" => Answer::status(422, r#"{"detail":[{"msg":"no such"}]}"#),
                "/api/w" => Answer::status(401, "{}"),
                "/api/v" => Answer::ok(b"<html>".to_vec()),
                _ => Answer::status(404, ""),
            }
        });
        let c = Client::new(&server.url, "tok", false);
        let v = c.get("/api/x", &GO).unwrap();
        assert_eq!(v.count("s"), 5_000_000_000);
        assert_eq!(v.get("a").items().len(), 2);
        assert_eq!(v.id("s"), 0);
        assert_eq!(
            c.get("/api/y", &GO),
            Err(Error::Http(400, "bad thing".into()))
        );
        assert_eq!(
            c.get("/api/z", &GO),
            Err(Error::Http(422, "no such".into()))
        );
        assert!(c.get("/api/w", &GO).unwrap_err().is_unauthorized());
        assert_eq!(c.get("/api/v", &GO), Err(Error::Invalid));
        assert!(c.get("/nothing", &GO).unwrap_err().is_missing_route());
        // the token never leaves for another address
        assert_eq!(c.get("http://127.0.0.1:1/x", &GO), Err(Error::Invalid));
    }

    #[test]
    fn a_server_that_is_away_fails_at_once() {
        let c = Client::new("http://127.0.0.1:1", "", false);
        let start = std::time::Instant::now();
        let e = c.get("/api/heartbeat", &GO).unwrap_err();
        assert!(
            matches!(e, Error::Unreachable(_)) && e.is_transient(),
            "{e:?}"
        );
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_silent_server_times_out() {
        let server = FakeServer::start(|_| Answer::silence());
        let c = Client::with_read_timeout(&server.url, "", false, Duration::from_millis(200));
        let e = c.get("/api/heartbeat", &GO).unwrap_err();
        assert_eq!(e, Error::Unreachable("Timeout was reached".into()));
    }

    #[test]
    fn a_clock_at_1970_is_named() {
        let refused = "SSL peer certificate or SSH remote key was not OK".to_owned();
        assert_eq!(transport_error(refused.clone(), false), Error::Clock);
        assert_eq!(transport_error(refused, true), Error::Certificate);
        assert_eq!(
            transport_error(http_req::curl_strerror(&ureq::Error::HostNotFound), false),
            Error::Unreachable("Couldn't resolve host name".into())
        );
        assert!(clock_is_set());
    }

    #[test]
    fn downloads_resume_and_are_checked() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let content = data.clone();
        let server = FakeServer::start(move |r| match r.path.as_str() {
            "/cut" => Answer::ok(content.clone()).cut_after(120_000),
            "/norange" => Answer::ok(content.clone()),
            "/file" => Answer::ranged(content.clone(), r),
            _ => Answer::status(404, r#"{"detail":"gone"}"#),
        });
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f.rommpart");
        let c = Client::new(&server.url, "", false);
        let get = |path: &str, expected: u64| {
            c.download(path, &file, expected, 1 << 20, &GO, &mut |_| {})
        };
        let size = data.len() as u64;

        // cut: an error, the part kept
        assert!(matches!(get("/cut", size), Err(Error::Unreachable(_))));
        let part = std::fs::metadata(&file).unwrap().len();
        assert!(part > 0 && part <= 120_000);
        // resumed
        let r = get("/file", size).unwrap();
        assert_eq!((r.size, r.resumed), (size, part));
        assert_eq!(std::fs::read(&file).unwrap(), data);
        // already whole: nothing asked for
        let asked = server.requests().len();
        assert_eq!(get("/file", size).unwrap().resumed, size);
        assert_eq!(server.requests().len(), asked);

        // a server without ranges starts again
        std::fs::write(&file, &data[..1000]).unwrap();
        assert_eq!(get("/norange", size).unwrap().resumed, 0);
        assert_eq!(std::fs::read(&file).unwrap(), data);

        // larger than announced: refused before anything is written
        std::fs::remove_file(&file).unwrap();
        assert_eq!(get("/file", 100), Err(Error::Invalid));
        assert!(!file.exists());
        assert_eq!(get("/none", 100), Err(Error::Http(404, "gone".into())));

        // a link is never written through
        let target = dir.path().join("target");
        std::fs::write(&target, b"mine").unwrap();
        std::os::unix::fs::symlink(&target, &file).unwrap();
        assert!(matches!(get("/file", size), Err(Error::Storage(_))));
        assert_eq!(std::fs::read(&target).unwrap(), b"mine");
    }

    #[test]
    fn cancelling_stops_a_download() {
        let server = FakeServer::start(|_| Answer::ok(vec![0; 500_000]));
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let r = Client::new(&server.url, "", false).download(
            "/f",
            &dir.path().join("f"),
            500_000,
            0,
            &cancel,
            &mut |_| cancel.store(true, Ordering::Relaxed),
        );
        assert_eq!(r, Err(Error::Cancelled));
    }
}
