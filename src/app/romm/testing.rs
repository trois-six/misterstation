//! The tests' home folder and local RomM server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use crate::core::test_lock::{self, TestLock};
use crate::core::utils::file_system_util;
use crate::core::{installation, settings, system_conf};

/// A temporary home folder with default settings, under the lock of the
/// process-wide state.
pub struct Home {
    dir: tempfile::TempDir,
    _lock: TestLock,
}

impl Home {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let lock = test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        file_system_util::set_home_path(dir.path().to_str().unwrap());
        std::fs::create_dir_all(dir.path().join(".emulationstation")).unwrap();
        settings::set_string("LogPath", "");
        Self { dir, _lock: lock }
    }

    /// The same on a Batocera installation.
    pub fn batocera() -> Self {
        let home = Self::new();
        installation::set_batocera_for_test(true);
        std::fs::create_dir_all(home.dir.path().join("configs/emulationstation")).unwrap();
        system_conf::reset_conf();
        home
    }

    pub fn path(&self, name: &str) -> String {
        format!("{}/{name}", self.dir.path().to_str().unwrap())
    }

    /// Writes a file and its folders.
    pub fn write(&self, name: &str, data: &[u8]) -> String {
        let path = self.path(name);
        std::fs::create_dir_all(file_system_util::get_parent(&path)).unwrap();
        std::fs::write(&path, data).unwrap();
        path
    }
}

/// A request the server got.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    /// The path, without the query.
    pub path: String,
    pub query: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// A header (lowercase name), `""` when absent.
    pub fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map_or("", |(_, v)| v.as_str())
    }

    /// The first value of a query parameter.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.query
            .split('&')
            .filter_map(|p| p.split_once('='))
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v)
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// What the server answers.
#[derive(Debug, Clone)]
pub struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    cut: Option<usize>,
    silent: bool,
}

impl Answer {
    pub fn ok(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body,
            cut: None,
            silent: false,
        }
    }

    pub fn json(body: &str) -> Self {
        Self::ok(body.as_bytes().to_vec())
    }

    pub fn status(status: u16, body: &str) -> Self {
        Self {
            status,
            ..Self::json(body)
        }
    }

    /// Never answers (a server that hangs).
    pub fn silence() -> Self {
        Self {
            silent: true,
            ..Self::ok(Vec::new())
        }
    }

    /// The connection is cut after `n` bytes of the body.
    pub fn cut_after(self, n: usize) -> Self {
        Self {
            cut: Some(n),
            ..self
        }
    }

    /// `body`, or the part of it the request's `Range` asks for.
    pub fn ranged(body: Vec<u8>, request: &Request) -> Self {
        let from = request
            .header("range")
            .strip_prefix("bytes=")
            .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
        match from {
            Some(from) if from < body.len() => {
                let range = format!("bytes {from}-{}/{}", body.len() - 1, body.len());
                Self {
                    status: 206,
                    headers: vec![("Content-Range".to_owned(), range)],
                    ..Self::ok(body[from..].to_vec())
                }
            }
            _ => Self::ok(body),
        }
    }
}

/// A local HTTP server answering with a function; its threads end with the
/// test process.
pub struct FakeServer {
    pub url: String,
    log: Arc<Mutex<Vec<Request>>>,
}

impl FakeServer {
    pub fn start(answer: impl Fn(&Request) -> Answer + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let log: Arc<Mutex<Vec<Request>>> = Arc::default();
        let (requests, answer) = (log.clone(), Arc::new(answer));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (requests, answer) = (requests.clone(), answer.clone());
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut stream = stream;
                    while let Some(request) = read_request(&mut reader) {
                        requests.lock().unwrap().push(request.clone());
                        if !write_answer(&mut stream, &answer(&request)) {
                            break;
                        }
                    }
                });
            }
        });
        Self { url, log }
    }

    /// The requests so far.
    pub fn requests(&self) -> Vec<Request> {
        self.log.lock().unwrap().clone()
    }

    /// The paths asked for so far.
    pub fn paths(&self) -> Vec<String> {
        self.requests().into_iter().map(|r| r.path).collect()
    }
}

fn read_request(reader: &mut BufReader<std::net::TcpStream>) -> Option<Request> {
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let mut parts = line.split(' ');
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.to_lowercase(), value.trim().to_owned()));
        }
    }
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let mut request = Request {
        method,
        path: path.to_owned(),
        query: query.to_owned(),
        headers,
        body: Vec::new(),
    };
    let length = request.header("content-length").parse().unwrap_or(0);
    request.body = vec![0; length];
    reader.read_exact(&mut request.body).ok()?;
    Some(request)
}

/// Writes the answer; false when the connection ends with it.
fn write_answer(stream: &mut std::net::TcpStream, answer: &Answer) -> bool {
    if answer.silent {
        std::thread::sleep(std::time::Duration::from_secs(3));
        return false;
    }
    let mut head = format!(
        "HTTP/1.1 {} X\r\nContent-Length: {}\r\n",
        answer.status,
        answer.body.len()
    );
    for (name, value) in &answer.headers {
        head.extend([name, ": ", value, "\r\n"]);
    }
    head.push_str("\r\n");
    let body = answer.cut.map_or(&answer.body[..], |n| &answer.body[..n]);
    stream.write_all(head.as_bytes()).is_ok()
        && stream.write_all(body).is_ok()
        && answer.cut.is_none()
}
