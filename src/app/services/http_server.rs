//! A small HTTP/1.1 server on the standard library: Batocera's
//! `HttpServerThread` runs cpp-httplib with a listener thread and a pool of
//! two workers, started at boot and kept for the life of the process.
//! Not an ES file.
//!
//! Here one thread does everything, and only while the web API is on
//! ([`Server::start`] / [`Server::stop`]): it blocks in `accept`, reads one
//! request, lets the handler answer, closes the connection and goes back
//! to `accept`. No async runtime, no thread pool, no allocation while it
//! waits. Each connection carries one request (`Connection: close`): one
//! thread cannot keep idle keep-alive connections of browsers open
//! without starving the other clients.
//!
//! Limits: a request head of at most [`MAX_HEAD`] bytes; bodies only with
//! a `Content-Length` (no chunked uploads: `411`), read on demand by the
//! handler up to the limit it gives; `Expect: 100-continue` is answered
//! when the handler reads the body. Reads time out after
//! [`READ_TIMEOUT`], writes after [`WRITE_TIMEOUT`]; the whole head must
//! arrive within [`HEAD_DEADLINE`], and a body at [`BODY_MIN_RATE`] (plus
//! [`BODY_GRACE`]), so a client trickling bytes holds the thread for a
//! bounded time too. [`Server::stop`] interrupts the `accept` and any
//! exchange in progress (`shutdown(2)` on both sockets) and joins the
//! thread.
//!
//! [`request`] is the matching minimal client (the Zaparoo calls and the
//! tests).

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The largest request line plus headers.
pub const MAX_HEAD: usize = 16 * 1024;
/// How long a read may wait for the client.
pub const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a write may wait for the client.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the whole request head may take to arrive.
pub const HEAD_DEADLINE: Duration = Duration::from_secs(10);
/// The slowest body accepted, in bytes per second...
pub const BODY_MIN_RATE: usize = 64 * 1024;
/// ...plus this time.
pub const BODY_GRACE: Duration = Duration::from_secs(10);

/// One read from the client, failing with `TimedOut` once `deadline` has
/// passed (each read also waits at most [`READ_TIMEOUT`]).
fn read_before(stream: &mut TcpStream, buf: &mut [u8], deadline: Instant) -> io::Result<usize> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    stream.set_read_timeout(Some(left.min(READ_TIMEOUT)))?;
    match stream.read(buf) {
        // what an expired socket timeout gives on Linux
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Err(io::ErrorKind::TimedOut.into()),
        r => r,
    }
}

/// One parsed request.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// `GET`, `POST`...
    pub method: String,
    /// The path, percent-decoded, without the query.
    pub path: String,
    /// The raw query (after `?`), not decoded.
    pub query: String,
    /// The headers, names in lower case.
    pub headers: Vec<(String, String)>,
    /// The client's address (`None` in unit tests building requests).
    pub remote: Option<SocketAddr>,
    /// `Content-Length` (0 without one).
    pub content_length: usize,
    expects_continue: bool,
}

impl Request {
    /// The value of a header (`name` in lower case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// The decoded value of a query parameter.
    pub fn query_param(&self, name: &str) -> Option<String> {
        self.query.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (percent_decode(k, true) == name).then(|| percent_decode(v, true))
        })
    }

    /// `req.has_param(name) && req.get_param_value(name) == value`.
    pub fn has_param_value(&self, name: &str, value: &str) -> bool {
        self.query_param(name).is_some_and(|v| v == value)
    }

    /// Whether the client is this machine (`127.0.0.0/8` or `::1`).
    pub fn is_loopback(&self) -> bool {
        self.remote.is_some_and(|a| match a.ip() {
            std::net::IpAddr::V4(ip) => ip.is_loopback(),
            std::net::IpAddr::V6(ip) => {
                ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        })
    }
}

/// `%XX` decoding (`+` as a space in queries). Invalid sequences are kept
/// as they are; invalid UTF-8 is replaced.
pub fn percent_decode(s: &str, plus_is_space: bool) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(b[i + 1]), hex(b[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 3;
                        continue;
                    }
                    _ => out.push(b'%'),
                }
            }
            b'+' if plus_is_space => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The reason phrase of a status code.
fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

/// Why the body could not be read.
#[derive(Debug)]
pub enum BodyError {
    /// Larger than the handler accepts.
    TooLarge,
    /// The connection failed or timed out.
    Io(io::Error),
}

/// One request and the connection to answer it on, given to the handler.
pub struct Exchange<'a> {
    pub req: Request,
    stream: &'a mut TcpStream,
    /// Bytes read after the head: the start of the body.
    leftover: Vec<u8>,
    body_consumed: usize,
    responded: bool,
    extra_headers: Vec<(String, String)>,
    stopping: &'a AtomicBool,
    /// When the body must have arrived (set when it is first read).
    body_deadline: Option<Instant>,
}

impl<'a> Exchange<'a> {
    /// Whether the server is stopping: long waits end early.
    pub fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Acquire)
    }

    /// The server's stop flag, for waits made while answering.
    pub fn stop_flag(&self) -> &'a AtomicBool {
        self.stopping
    }

    /// Adds a header to the response.
    pub fn add_header(&mut self, name: &str, value: &str) {
        self.extra_headers.push((name.to_owned(), value.to_owned()));
    }

    fn send_continue(&mut self) -> io::Result<()> {
        if std::mem::take(&mut self.req.expects_continue) {
            self.stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        }
        Ok(())
    }

    /// Reads the whole body, refusing one over `max` bytes (before reading
    /// it).
    pub fn read_body(&mut self, max: usize) -> Result<Vec<u8>, BodyError> {
        if self.req.content_length > max {
            return Err(BodyError::TooLarge);
        }
        let mut body = Vec::with_capacity(self.req.content_length);
        self.copy_body(&mut body, max)?;
        Ok(body)
    }

    /// Copies the body to `out` (streamed, bounded memory), refusing one
    /// over `max` bytes (before reading it).
    pub fn copy_body(&mut self, out: &mut dyn Write, max: usize) -> Result<usize, BodyError> {
        let total = self.req.content_length;
        if total > max {
            return Err(BodyError::TooLarge);
        }
        self.send_continue().map_err(BodyError::Io)?;
        let start = self.body_consumed;
        let mut done = start;
        if done < self.leftover.len() {
            let n = (self.leftover.len() - done).min(total - done);
            out.write_all(&self.leftover[done..done + n])
                .map_err(BodyError::Io)?;
            done += n;
        }
        let deadline = *self.body_deadline.get_or_insert_with(|| {
            Instant::now() + BODY_GRACE + Duration::from_secs((total / BODY_MIN_RATE) as u64)
        });
        let mut buf = [0u8; 8192];
        while done < total {
            if self.stopping() {
                return Err(BodyError::Io(io::ErrorKind::Interrupted.into()));
            }
            let want = (total - done).min(buf.len());
            let n = read_before(self.stream, &mut buf[..want], deadline).map_err(BodyError::Io)?;
            if n == 0 {
                return Err(BodyError::Io(io::ErrorKind::UnexpectedEof.into()));
            }
            out.write_all(&buf[..n]).map_err(BodyError::Io)?;
            done += n;
        }
        self.body_consumed = done;
        Ok(done - start)
    }

    fn head(&mut self, status: u16, content_type: &str, length: Option<u64>) -> Vec<u8> {
        self.responded = true;
        let mut head = format!("HTTP/1.1 {status} {}\r\n", reason(status));
        if !content_type.is_empty() {
            head += &format!("Content-Type: {content_type}\r\n");
        }
        match length {
            Some(len) => head += &format!("Content-Length: {len}\r\n"),
            None => head += "Transfer-Encoding: chunked\r\n",
        }
        for (n, v) in std::mem::take(&mut self.extra_headers) {
            head += &format!("{n}: {v}\r\n");
        }
        head += "Connection: close\r\n\r\n";
        head.into_bytes()
    }

    /// Answers with `body`.
    pub fn respond(&mut self, status: u16, content_type: &str, body: &[u8]) -> io::Result<()> {
        let mut out = self.head(status, content_type, Some(body.len() as u64));
        // one write for small answers
        if body.len() <= 4096 {
            out.extend_from_slice(body);
            return self.stream.write_all(&out);
        }
        self.stream.write_all(&out)?;
        self.stream.write_all(body)
    }

    /// Answers with a text.
    pub fn respond_text(&mut self, status: u16, content_type: &str, text: &str) -> io::Result<()> {
        self.respond(status, content_type, text.as_bytes())
    }

    /// Answers with the content of a file, streamed (bounded memory); `404`
    /// when it cannot be opened.
    pub fn respond_file(&mut self, path: &str, content_type: &str) -> io::Result<()> {
        let file = std::fs::File::open(path).and_then(|f| {
            let meta = f.metadata()?;
            if meta.is_file() {
                Ok((f, meta.len()))
            } else {
                Err(io::ErrorKind::NotFound.into())
            }
        });
        let Ok((mut file, len)) = file else {
            return self.respond_text(404, "text/html", "404 not found");
        };
        // a browser takes the file for what it is said to be, and an SVG
        // opened alone (a theme's, a scraped one) runs no script
        self.add_header("X-Content-Type-Options", "nosniff");
        if content_type == "image/svg+xml" {
            self.add_header(
                "Content-Security-Policy",
                "default-src 'none'; style-src 'unsafe-inline'; sandbox",
            );
        }
        let head = self.head(200, content_type, Some(len));
        self.stream.write_all(&head)?;
        let copied = io::copy(&mut (&mut file).take(len), self.stream)?;
        if copied != len {
            // the file shrank: the client sees a short answer
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(())
    }

    /// Answers with a body produced in parts (`Transfer-Encoding: chunked`):
    /// `next` gives each part, `None` at the end (an empty part is
    /// skipped). An error from `next` ends the answer without its last
    /// chunk, so the client sees it incomplete. Stops early when the
    /// client goes away or the server stops.
    pub fn respond_chunked(
        &mut self,
        status: u16,
        content_type: &str,
        mut next: impl FnMut() -> Option<io::Result<Vec<u8>>>,
    ) -> io::Result<()> {
        let head = self.head(status, content_type, None);
        self.stream.write_all(&head)?;
        while let Some(part) = next() {
            let part = part?;
            if self.stopping() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if part.is_empty() {
                continue;
            }
            self.stream
                .write_all(format!("{:x}\r\n", part.len()).as_bytes())?;
            self.stream.write_all(&part)?;
            self.stream.write_all(b"\r\n")?;
        }
        self.stream.write_all(b"0\r\n\r\n")
    }

    /// `302` to `location`.
    pub fn redirect(&mut self, location: &str) -> io::Result<()> {
        self.add_header("Location", location);
        self.respond(302, "", &[])
    }
}

/// What the server calls for each request. It must answer (an exchange
/// left without an answer gets an empty `200`, as cpp-httplib does).
pub type Handler = Arc<dyn Fn(&mut Exchange<'_>) + Send + Sync>;

/// The running server: its thread, and what stops it.
pub struct Server {
    addr: SocketAddr,
    /// A descriptor of the listening socket kept here (`dup`), shut down
    /// to wake the thread's `accept`: it stays open whatever the thread
    /// has closed.
    waker: TcpListener,
    stopping: Arc<AtomicBool>,
    /// The connection being served, shut down by [`Server::stop`].
    current: Arc<Mutex<Option<TcpStream>>>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Binds `addr` and starts the server thread.
    pub fn start(addr: impl ToSocketAddrs, handler: Handler) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        let addr = listener.local_addr()?;
        let waker = listener.try_clone()?;
        let stopping = Arc::new(AtomicBool::new(false));
        let current = Arc::new(Mutex::new(None));
        let thread = {
            let stopping = stopping.clone();
            let current = current.clone();
            std::thread::Builder::new()
                .name("es-webapi".to_owned())
                .spawn(move || run(&listener, &handler, &stopping, &current))?
        };
        log::info!("HttpServer : listening on {addr}");
        Ok(Self {
            addr,
            waker,
            stopping,
            current,
            thread: Some(thread),
        })
    }

    /// The address the server listens on.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stops the server: interrupts `accept` and the exchange in progress,
    /// then joins the thread.
    pub fn stop(mut self) {
        self.stop_and_join();
    }

    fn stop_and_join(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        self.stopping.store(true, Ordering::Release);
        // Not the thread's descriptor: the thread returns as soon as it
        // sees `stopping` and closes it, and another socket may then reuse
        // its number.
        // `self.waker` owns its descriptor, so it is open; shutdown only
        // wakes the blocked accept (EINVAL) on the shared socket, it closes
        // nothing.
        let _ = rustix::net::shutdown(&self.waker, rustix::net::Shutdown::Both);
        if let Some(s) = lock(&self.current).as_ref() {
            let _ = s.shutdown(Shutdown::Both);
        }
        let _ = thread.join();
        log::info!("HttpServer : stopped");
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The server thread.
fn run(
    listener: &TcpListener,
    handler: &Handler,
    stopping: &AtomicBool,
    current: &Mutex<Option<TcpStream>>,
) {
    loop {
        let accepted = listener.accept();
        if stopping.load(Ordering::Acquire) {
            break;
        }
        let (mut stream, remote) = match accepted {
            Ok(c) => c,
            Err(e) => {
                log::warn!("HttpServer : accept failed: {e}");
                // out of descriptors and the like: do not spin
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        *lock(current) = stream.try_clone().ok();
        // the stop request may have come between accept and the line above
        if !stopping.load(Ordering::Acquire) {
            serve(&mut stream, remote, handler, stopping);
        }
        *lock(current) = None;
        if stopping.load(Ordering::Acquire) {
            break;
        }
    }
}

/// Reads the request head, all of it before `deadline`; the bytes read
/// past it are returned too.
fn read_head(stream: &mut TcpStream, deadline: Instant) -> Result<(Vec<u8>, Vec<u8>), u16> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    loop {
        let n = match read_before(stream, &mut chunk, deadline) {
            Ok(0) => return Err(0),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Err(if buf.is_empty() { 0 } else { 408 });
            }
            Err(_) => return Err(0),
        };
        let start = buf.len().saturating_sub(3);
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf[start..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = start + pos + 4;
            let rest = buf.split_off(end);
            return Ok((buf, rest));
        }
        if buf.len() > MAX_HEAD {
            return Err(431);
        }
    }
}

/// Parses a request head (`remote` is set by the caller).
pub fn parse_head(head: &[u8]) -> Result<Request, u16> {
    let text = std::str::from_utf8(head).map_err(|_| 400u16)?;
    let mut lines = text.split("\r\n");
    let line = lines.next().ok_or(400u16)?;
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(400);
    };
    if parts.next().is_some() || !version.starts_with("HTTP/1.") || !target.starts_with('/') {
        return Err(400);
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut req = Request {
        method: method.to_owned(),
        path: percent_decode(path, false),
        query: query.to_owned(),
        ..Request::default()
    };
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (name, value) = line.split_once(':').ok_or(400u16)?;
        req.headers
            .push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
    }
    if req
        .header("transfer-encoding")
        .is_some_and(|v| !v.eq_ignore_ascii_case("identity"))
    {
        return Err(411);
    }
    if let Some(len) = req.header("content-length") {
        req.content_length = len.parse().map_err(|_| 400u16)?;
    }
    req.expects_continue = req
        .header("expect")
        .is_some_and(|v| v.eq_ignore_ascii_case("100-continue"));
    Ok(req)
}

/// One connection: one request, one answer.
fn serve(stream: &mut TcpStream, remote: SocketAddr, handler: &Handler, stopping: &AtomicBool) {
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let _ = stream.set_nodelay(true);

    let parsed = read_head(stream, Instant::now() + HEAD_DEADLINE)
        .and_then(|(head, rest)| Ok((parse_head(&head)?, rest)));
    let (mut req, leftover) = match parsed {
        Ok(p) => p,
        Err(0) => return,
        Err(status) => {
            let msg = format!("{status} {}", reason(status));
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 {msg}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{msg}",
                    msg.len()
                )
                .as_bytes(),
            );
            return;
        }
    };
    req.remote = Some(remote);

    let mut ex = Exchange {
        req,
        stream,
        leftover,
        body_consumed: 0,
        responded: false,
        extra_headers: Vec::new(),
        stopping,
        body_deadline: None,
    };
    handler(&mut ex);
    if !ex.responded {
        let _ = ex.respond(200, "", &[]);
    }
    let unread = ex.req.content_length.saturating_sub(ex.body_consumed);
    finish(ex.stream, unread);
}

/// Ends the connection. A body left unread (an answer given before it,
/// a refusal) is drained when small, so the client gets the answer rather
/// than a reset.
fn finish(stream: &mut TcpStream, unread: usize) {
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Write);
    if unread > 0 && unread <= 1024 * 1024 {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        let _ = io::copy(&mut stream.take(unread as u64 + 1), &mut io::sink());
    }
}

// The client -------------------------------------------------------------------

/// An answer received by [`request`].
#[derive(Debug, Clone, Default)]
pub struct ClientResponse {
    pub status: u16,
    /// Header names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl ClientResponse {
    /// The value of a header (`name` in lower case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// The body as text.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// The waits and size limits of [`request`].
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The connection wait.
    pub connect: Duration,
    /// Each read and write wait.
    pub io: Duration,
    /// The largest body accepted.
    pub max_body: usize,
}

/// Sends one HTTP/1.1 request to `addr` and reads the whole answer (at
/// most `limits.max_body` bytes of body). `headers` are extra header lines
/// (`"Name: value"`; a `Host` header replaces the default one). Plain
/// HTTP only: used for local services.
pub fn request(
    addr: SocketAddr,
    method: &str,
    target: &str,
    headers: &[&str],
    body: &[u8],
    limits: Limits,
) -> io::Result<ClientResponse> {
    let Limits {
        connect: connect_timeout,
        io: timeout,
        max_body,
    } = limits;
    let mut stream = TcpStream::connect_timeout(&addr, connect_timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let mut head = format!("{method} {target} HTTP/1.1\r\nConnection: close\r\n");
    if !headers
        .iter()
        .any(|h| h.get(..5).is_some_and(|n| n.eq_ignore_ascii_case("host:")))
    {
        head += &format!("Host: {addr}\r\n");
    }
    for h in headers {
        head += h;
        head += "\r\n";
    }
    if !body.is_empty() || method == "POST" {
        head += &format!("Content-Length: {}\r\n", body.len());
    }
    head += "\r\n";
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;

    let mut data = Vec::new();
    stream
        .take((MAX_HEAD + max_body + 64 * 1024) as u64)
        .read_to_end(&mut data)?;
    parse_response(&data, max_body)
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

/// Parses a whole answer (head and body, chunked or not).
pub fn parse_response(data: &[u8], max_body: usize) -> io::Result<ClientResponse> {
    let end = data
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| invalid("no header end"))?;
    let head = std::str::from_utf8(&data[..end]).map_err(|_| invalid("head"))?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| invalid("status line"))?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let mut response = ClientResponse {
        status,
        headers,
        body: Vec::new(),
    };
    let raw = &data[end + 4..];
    let chunked = response
        .header("transfer-encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("chunked"));
    if chunked {
        let mut rest = raw;
        loop {
            let line_end = rest
                .windows(2)
                .position(|w| w == b"\r\n")
                .ok_or_else(|| invalid("chunk size"))?;
            let size_text = std::str::from_utf8(&rest[..line_end]).map_err(|_| invalid("chunk"))?;
            let size_text = size_text.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size_text, 16).map_err(|_| invalid("chunk size"))?;
            rest = &rest[line_end + 2..];
            if size == 0 {
                break;
            }
            // overflow-checked: the sizes come from the server
            let fits = size.checked_add(2).is_some_and(|n| rest.len() >= n)
                && response
                    .body
                    .len()
                    .checked_add(size)
                    .is_some_and(|n| n <= max_body);
            if !fits {
                return Err(invalid("chunk data"));
            }
            response.body.extend_from_slice(&rest[..size]);
            rest = &rest[size + 2..];
        }
    } else {
        let len = response
            .header("content-length")
            .and_then(|l| l.parse::<usize>().ok())
            .unwrap_or(raw.len())
            .min(raw.len());
        if len > max_body {
            return Err(invalid("body too large"));
        }
        response.body = raw[..len].to_vec();
    }
    Ok(response)
}

#[cfg(test)]
mod tests;
