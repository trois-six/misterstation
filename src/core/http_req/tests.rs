use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::Instant;

/// A tiny HTTP/1.1 server: `/redirect/N` redirects N times to `/ok`,
/// `/missing` is a 404 page, `/headers` returns the request headers,
/// `/post` the method, content type and body, `/status/N` answers status
/// N (`/status/N/html` with an HTML page), `/retry/V` is a 429 with
/// `Retry-After: V`, `/bytes/N` is N bytes; anything else returns its path.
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
            let mut content_length = 0;
            let mut content_type = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                let lower = line.to_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    content_length = v.trim().parse().unwrap();
                }
                if let Some(v) = lower.strip_prefix("content-type:") {
                    content_type = v.trim().to_owned();
                }
                headers.push_str(&line);
            }
            let mut body_in = vec![0u8; content_length];
            reader.read_exact(&mut body_in).unwrap();

            let method = request.split(' ').next().unwrap_or("").to_owned();
            let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
            let mut extra = String::new();
            let (status, location, body): (String, Option<String>, Vec<u8>) =
                if let Some(n) = path.strip_prefix("/redirect/") {
                    let n: u32 = n.parse().unwrap();
                    let next = if n > 1 {
                        format!("/redirect/{}", n - 1)
                    } else {
                        "/ok".to_owned()
                    };
                    ("302 Found".into(), Some(next), Vec::new())
                } else if path == "/missing" {
                    ("404 Not Found".into(), None, b"no such page".to_vec())
                } else if path == "/headers" {
                    ("200 OK".into(), None, headers.to_lowercase().into_bytes())
                } else if path == "/post" {
                    let body = format!(
                        "{method} {content_type} {}",
                        String::from_utf8_lossy(&body_in)
                    );
                    ("200 OK".into(), None, body.into_bytes())
                } else if let Some(rest) = path.strip_prefix("/status/") {
                    let (code, html) = match rest.strip_suffix("/html") {
                        Some(code) => (code, true),
                        None => (rest, false),
                    };
                    let body = if html {
                        "<html><head><title>x</title></head><body>\n<h1>Not \
                         here</h1><p>Gone</p>line<br>end</body></html>"
                            .to_owned()
                    } else if code == "418" {
                        String::new()
                    } else {
                        format!("error {code}")
                    };
                    (format!("{code} Status"), None, body.into_bytes())
                } else if let Some(value) = path.strip_prefix("/retry/") {
                    extra = format!(
                        "Retry-After: {}\r\nX-Twice: 1\r\nX-Twice: 2\r\n",
                        value.replace("%20", " ")
                    );
                    ("429 Too Many Requests".into(), None, b"slow down".to_vec())
                } else if let Some(n) = path.strip_prefix("/bytes/") {
                    let n: usize = n.parse().unwrap();
                    let body = (0..n).map(|i| (i % 251) as u8).collect();
                    ("200 OK".into(), None, body)
                } else {
                    ("200 OK".into(), None, path.clone().into_bytes())
                };
            let mut response = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{extra}",
                body.len()
            );
            if let Some(location) = location {
                response += &format!("Location: {location}\r\n");
            }
            response += "\r\n";
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    format!("127.0.0.1:{}", addr.port())
}

fn finish(req: &mut HttpReq) -> Status {
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || req.status()
            != Status::InProgress),
        "the request did not end"
    );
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
    // ES's requests keep no headers and no progress
    assert!(req.get_response_headers().is_empty());
    assert_eq!(req.get_percent(), -1);
    assert_eq!(req.get_position(), -1);
    assert_eq!(req.get_file_path(), "");
    assert_eq!(req.get_url(), format!("http://{host}/hello"));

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
    let (_refusing, port) = crate::test_support::refused_port();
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
    assert_eq!(Status::HttpError(429).to_string(), "429");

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
            perform(&agent, &url, None, &cancel, None),
            Err(Failure::io("Timeout was reached")),
            "{head:?}"
        );
        // not the 60 s of `READ_TIMEOUT`
        assert!(start.elapsed() < crate::test_support::WAIT);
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

#[test]
fn options_send_headers_user_agent_and_post_bodies() {
    let host = server();
    assert_eq!(
        HttpReqOptions::default(),
        HttpReqOptions {
            output_filename: String::new(),
            custom_headers: Vec::new(),
            data_to_post: String::new(),
            user_agent: HTTP_REQ_USERAGENT.to_owned(),
            connect_timeout: Duration::from_secs(10),
            max_content_size: 32 * 1024 * 1024,
            max_file_size: 4 * 1024 * 1024 * 1024 - 1,
            create_parent_directories: false,
            wake_ui_when_done: false,
            allow_local_files: false,
        }
    );

    // Batocera's user agent, custom headers ("Name: value"; bad lines skipped)
    let options = HttpReqOptions {
        custom_headers: vec![
            "Authorization: Token abc".to_owned(),
            "Referer:https://x/".to_owned(),
            "no colon".to_owned(),
        ],
        ..HttpReqOptions::default()
    };
    let mut req = HttpReq::with_options(&format!("http://{host}/headers"), options);
    assert!(req.wait());
    let headers = req.get_content_string().into_owned();
    assert!(
        headers.contains(&format!(
            "user-agent: {}",
            HTTP_REQ_USERAGENT.to_lowercase()
        )),
        "{headers}"
    );
    assert!(headers.contains("authorization: token abc"), "{headers}");
    assert!(headers.contains("referer: https://x/"), "{headers}");
    assert!(!headers.contains("no colon"), "{headers}");

    // an empty user agent sends none
    let options = HttpReqOptions {
        user_agent: String::new(),
        ..HttpReqOptions::default()
    };
    let mut req = HttpReq::with_options(&format!("http://{host}/headers"), options);
    assert!(req.wait());
    assert!(!req.get_content_string().contains("user-agent"));

    // a POST, form-encoded like curl unless a header says otherwise
    let options = HttpReqOptions {
        data_to_post: "&username=a&password=b".to_owned(),
        ..HttpReqOptions::default()
    };
    let mut req = HttpReq::with_options(&format!("http://{host}/post"), options);
    assert!(req.wait());
    assert_eq!(
        req.get_content_string(),
        "POST application/x-www-form-urlencoded &username=a&password=b"
    );
    let options = HttpReqOptions {
        data_to_post: "{}".to_owned(),
        custom_headers: vec!["Content-Type: application/json".to_owned()],
        ..HttpReqOptions::default()
    };
    let mut req = HttpReq::with_options(&format!("http://{host}/post"), options);
    assert!(req.wait());
    assert_eq!(req.get_content_string(), "POST application/json {}");
    // without data, a GET
    let mut req = HttpReq::with_options(&format!("http://{host}/post"), HttpReqOptions::default());
    assert!(req.wait());
    assert!(req.get_content_string().starts_with("GET "));
}

#[test]
fn options_report_http_errors() {
    let host = server();
    let get = |path: &str| {
        let mut req =
            HttpReq::with_options(&format!("http://{host}{path}"), HttpReqOptions::default());
        req.wait();
        req
    };

    let req = get("/hello");
    assert_eq!(req.status, Status::Success);
    assert_eq!(req.get_error_msg(), "");

    // 400-500: the status code, the page as the message
    let req = get("/status/404");
    assert_eq!(req.status, Status::HttpError(404));
    assert_eq!(req.get_error_msg(), "error 404");
    assert_eq!(req.get_content(), b"error 404");
    assert_eq!(req.get_response_code(), 404);
    // an HTML page: its body as text
    let req = get("/status/403/html");
    assert_eq!(req.status, Status::HttpError(403));
    assert_eq!(
        req.get_error_msg(),
        "HTTP status 403\r\nNot hereGone\r\nline\r\nend"
    );
    // no page
    let req = get("/status/418");
    assert_eq!(req.status, Status::HttpError(418));
    assert_eq!(req.get_error_msg(), "HTTP status 418");
    assert_eq!(get("/status/500").status, Status::HttpError(500));
    // above 500, and outside 400-503: I/O errors
    let req = get("/status/503");
    assert_eq!(req.status, Status::IoError);
    assert_eq!(req.get_error_msg(), "error 503");
    let req = get("/status/504");
    assert_eq!(req.status, Status::IoError);
    assert_eq!(req.get_error_msg(), "HTTP status 504");
    assert_eq!(get("/status/304").status, Status::IoError);
}

/// The body handler runs on the request's thread, on successful bodies
/// only; its content or its failure is the request's.
#[test]
fn body_handlers_run_on_the_request_thread() {
    let host = server();
    let main = std::thread::current().id();
    let get = |path: &str, fail: bool| {
        let mut req = HttpReq::with_options_then(
            &format!("http://{host}{path}"),
            HttpReqOptions::default(),
            Box::new(move |headers, body| {
                assert_ne!(std::thread::current().id(), main);
                assert!(
                    headers
                        .iter()
                        .any(|(n, _)| n.eq_ignore_ascii_case("content-length"))
                );
                if fail {
                    return Err((Status::FilestreamError, "no room".to_owned()));
                }
                let mut content = b"handled ".to_vec();
                content.extend_from_slice(&body);
                Ok(content)
            }),
        );
        req.wait();
        req
    };

    let req = get("/hello", false);
    assert_eq!(req.status, Status::Success);
    assert_eq!(req.get_content(), b"handled /hello");
    let req = get("/hello", true);
    assert_eq!(req.status, Status::FilestreamError);
    assert_eq!(req.get_error_msg(), "no room");
    // not run on an HTTP error
    let req = get("/status/404", false);
    assert_eq!(req.status, Status::HttpError(404));
    assert_eq!(req.get_content(), b"error 404");
}

#[test]
fn response_headers_and_retry_after() {
    let host = server();
    let get = |path: &str| {
        let mut req =
            HttpReq::with_options(&format!("http://{host}{path}"), HttpReqOptions::default());
        req.wait();
        req
    };

    let req = get("/retry/7");
    assert_eq!(req.status, Status::HttpError(429));
    assert_eq!(req.get_response_header("Retry-After"), Some("7"));
    assert_eq!(req.get_response_header("retry-after"), Some("7"));
    // a repeated header: the last value
    assert_eq!(req.get_response_header("X-Twice"), Some("2"));
    assert_eq!(req.get_response_header("X-Missing"), None);
    assert!(
        req.get_response_headers()
            .iter()
            .any(|(n, v)| n == "content-length" && v == "9")
    );
    assert_eq!(req.get_retry_after(), Some(Duration::from_secs(7)));

    // Batocera's toInteger: text is 0 s
    assert_eq!(get("/retry/soon").get_retry_after(), Some(Duration::ZERO));
    // a date in the past: retry now
    assert_eq!(
        get("/retry/Wed,%2021%20Oct%202015%2007:28:00%20GMT").get_retry_after(),
        Some(Duration::ZERO)
    );
    // no header
    assert_eq!(get("/hello").get_retry_after(), None);

    // Batocera's toInteger: a unit after the number is 0 s too
    assert_eq!(get("/retry/12s").get_retry_after(), Some(Duration::ZERO));
    assert_eq!(get("/retry/-3").get_retry_after(), Some(Duration::ZERO));
    // no `int` overflow
    assert_eq!(
        get("/retry/3000000000").get_retry_after(),
        Some(Duration::from_secs(3_000_000_000))
    );
}

#[test]
fn bodies_in_memory_are_bounded() {
    let host = server();
    let options = |max| HttpReqOptions {
        max_content_size: max,
        ..HttpReqOptions::default()
    };

    let mut req = HttpReq::with_options(&format!("http://{host}/bytes/100000"), options(100_000));
    assert!(req.wait());
    assert_eq!(req.get_content().len(), 100_000);
    assert_eq!(req.get_content()[300], (300 % 251) as u8);

    let mut req = HttpReq::with_options(&format!("http://{host}/bytes/100001"), options(100_000));
    assert!(!req.wait());
    assert_eq!(req.status(), Status::IoError);
    assert_eq!(req.get_error_msg(), "Response too large");
}

#[test]
fn bodies_without_options_are_bounded_too() {
    // ES bug fixed: ES trusted the Content-Length and kept any body
    let agent = new_agent(Duration::from_secs(10));
    let cancel = AtomicBool::new(false);
    let url = stalled_server("HTTP/1.1 200 OK\r\nContent-Length: 3000000000\r\n\r\nxx");
    assert_eq!(
        perform(&agent, &url, None, &cancel, None),
        Err(Failure::io("Response too large"))
    );

    // a body without length stops at the limit
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        let chunk = vec![0u8; 1024 * 1024];
        // endless, until the client hangs up
        while stream.write_all(&chunk).is_ok() {}
    });
    let mut req = HttpReq::new(&format!("http://127.0.0.1:{}/", addr.port()));
    assert!(!req.wait());
    assert_eq!(req.get_error_msg(), "Response too large");
}

fn temp_dir() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_str().unwrap().to_owned();
    (dir, path)
}

#[test]
fn downloads_stream_to_a_temporary_file_then_replace_the_target() {
    let host = server();
    let (_dir, base) = temp_dir();
    let target = format!("{base}/video.mp4");
    std::fs::write(&target, "previous").unwrap();

    let mut req = HttpReq::to_file(&format!("http://{host}/bytes/200000"), &target);
    assert_eq!(req.get_file_path(), target);
    assert!(req.wait());
    assert_eq!(req.status(), Status::Success);
    // not kept in memory
    assert!(req.get_content().is_empty());
    let written = std::fs::read(&target).unwrap();
    assert_eq!(written.len(), 200_000);
    assert_eq!(written[1000], (1000 % 251) as u8);
    assert!(!std::path::Path::new(&format!("{target}.tmp")).exists());
    assert_eq!(req.get_position(), 200_000);
    assert_eq!(req.get_percent(), 100);

    // an HTTP error leaves the previous file untouched and no .tmp
    let mut req = HttpReq::to_file(&format!("http://{host}/status/404"), &target);
    assert!(!req.wait());
    assert_eq!(req.status(), Status::HttpError(404));
    assert_eq!(req.get_error_msg(), "HTTP status 404");
    assert_eq!(std::fs::read(&target).unwrap().len(), 200_000);
    assert!(!std::path::Path::new(&format!("{target}.tmp")).exists());

    // a network error too
    let (_refusing, port) = crate::test_support::refused_port();
    let mut req = HttpReq::to_file(&format!("http://127.0.0.1:{port}/"), &target);
    assert!(!req.wait());
    assert_eq!(req.get_error_msg(), "Couldn't connect to server");
    assert_eq!(std::fs::read(&target).unwrap().len(), 200_000);
    assert!(!std::path::Path::new(&format!("{target}.tmp")).exists());
}

#[test]
fn downloads_into_missing_folders() {
    let host = server();
    let (_dir, base) = temp_dir();
    let target = format!("{base}/a/b/image.png");

    // Batocera's error when the file cannot be created
    let mut req = HttpReq::to_file(&format!("http://{host}/bytes/10"), &target);
    assert!(!req.wait());
    assert_eq!(req.status(), Status::IoError);
    assert_eq!(req.get_error_msg(), "IO Error (disk is Readonly ?)");

    let options = HttpReqOptions {
        create_parent_directories: true,
        ..HttpReqOptions::with_output_file(&target)
    };
    let mut req = HttpReq::with_options(&format!("http://{host}/bytes/10"), options);
    assert!(req.wait());
    assert_eq!(std::fs::read(&target).unwrap().len(), 10);
}

#[test]
fn file_downloads_are_bounded() {
    // Batocera bug fixed: a body streamed to a file had no limit
    let host = server();
    let (_dir, base) = temp_dir();
    let target = format!("{base}/media.bin");
    let options = |max| HttpReqOptions {
        max_file_size: max,
        ..HttpReqOptions::with_output_file(&target)
    };
    let mut req = HttpReq::with_options(&format!("http://{host}/bytes/100000"), options(100_000));
    assert!(req.wait());
    assert_eq!(std::fs::read(&target).unwrap().len(), 100_000);

    // a larger Content-Length fails before anything is written, the file
    // in place is kept
    let mut req = HttpReq::with_options(&format!("http://{host}/bytes/100001"), options(100_000));
    assert!(!req.wait());
    assert_eq!(req.status(), Status::IoError);
    assert_eq!(req.get_error_msg(), "Response too large");
    assert_eq!(std::fs::read(&target).unwrap().len(), 100_000);
    assert!(!std::path::Path::new(&format!("{target}.tmp")).exists());

    // a body without length stops at the limit, its partial file removed
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        let chunk = vec![0u8; 64 * 1024];
        // endless, until the client hangs up
        while stream.write_all(&chunk).is_ok() {}
    });
    let url = format!("http://127.0.0.1:{}/", addr.port());
    let mut req = HttpReq::with_options(&url, options(1024 * 1024));
    assert!(!req.wait());
    assert_eq!(req.get_error_msg(), "Response too large");
    assert_eq!(std::fs::read(&target).unwrap().len(), 100_000);
    assert!(!std::path::Path::new(&format!("{target}.tmp")).exists());
}

#[test]
fn a_cancelled_download_removes_its_temporary_file() {
    // what the thread of a dropped HttpReq does at its next read
    let (_dir, base) = temp_dir();
    let agent = new_agent(Duration::from_millis(200));
    let cancel = AtomicBool::new(true);
    let options = HttpReqOptions::with_output_file(&format!("{base}/big.bin"));
    let host = server();
    assert_eq!(
        perform(
            &agent,
            &format!("http://{host}/bytes/10"),
            Some(&options),
            &cancel,
            None
        ),
        Err(Failure::io(ABORTED))
    );
    assert!(!std::path::Path::new(&format!("{base}/big.bin.tmp")).exists());
    assert!(!std::path::Path::new(&format!("{base}/big.bin")).exists());
}

#[test]
fn html_helpers() {
    assert_eq!(
        extract_string("a<body x>b</body>c</body>", "<body", "</body>"),
        "<body x>b</body>"
    );
    assert_eq!(extract_string("<body>no end", "<body", "</body>"), "");
    assert_eq!(extract_string("none", "<body", "</body>"), "");
    assert_eq!(
        remove_html_tags(" <b>bold</b> and <i>it</i> "),
        "bold and it"
    );
    assert_eq!(remove_html_tags("a < b"), "a < b");
    assert_eq!(split_header(" X-A :  v:w "), Some(("X-A", "v:w")));
    assert_eq!(split_header(": v"), None);
}

#[test]
fn local_files_only_when_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("50% #1.png");
    std::fs::write(&path, b"PNGDATA").unwrap();
    let url = format!(
        "file://{}",
        path.to_str()
            .unwrap()
            .replace('%', "%25")
            .replace('#', "%23")
    );
    let allowed = || HttpReqOptions {
        allow_local_files: true,
        ..HttpReqOptions::default()
    };

    // read in memory
    let mut req = HttpReq::with_options(&url, allowed());
    assert_eq!(finish(&mut req), Status::Success);
    assert_eq!(req.get_content(), b"PNGDATA");

    // streamed to a file
    let out = dir.path().join("copy.png");
    let mut req = HttpReq::with_options(
        &url,
        HttpReqOptions {
            output_filename: out.to_str().unwrap().to_owned(),
            ..allowed()
        },
    );
    assert_eq!(finish(&mut req), Status::Success);
    assert_eq!(std::fs::read(&out).unwrap(), b"PNGDATA");

    // a missing file answers like a server: no such file
    let missing = format!("file://{}/missing.png", dir.path().display());
    let mut req = HttpReq::with_options(&missing, allowed());
    assert_eq!(finish(&mut req), Status::HttpError(404));

    // a folder, a host: curl's error
    let folder = format!("file://{}", dir.path().display());
    let mut req = HttpReq::with_options(&folder, allowed());
    assert_eq!(finish(&mut req), Status::IoError);
    assert_eq!(req.get_error_msg(), "Couldn't read a file:// file");
    let mut req = HttpReq::with_options("file://server/share/a.png", allowed());
    assert_eq!(finish(&mut req), Status::IoError);

    // not allowed: refused as an unknown scheme, the file is not read
    let mut req = HttpReq::with_options(&url, HttpReqOptions::default());
    assert_eq!(finish(&mut req), Status::IoError);
    assert!(req.get_content().is_empty());
    let mut req = HttpReq::new(&url);
    assert_eq!(finish(&mut req), Status::IoError);
}

#[test]
fn file_url_paths() {
    assert_eq!(file_url_path("file:///a/b%20c").as_deref(), Some("/a/b c"));
    assert_eq!(file_url_path("FILE://localhost/a").as_deref(), Some("/a"));
    assert_eq!(file_url_path("file:///a%2").as_deref(), Some("/a%2"));
    assert_eq!(file_url_path("file:///%C3%A9").as_deref(), Some("/\u{e9}"));
    assert_eq!(file_url_path("file:///%FF"), None);
    assert_eq!(file_url_path("file://host/a"), None);
    assert_eq!(file_url_path("https://a/b"), None);
    assert_eq!(file_url_path("file:"), None);
}

#[test]
fn gzip_bodies_sent_unasked_are_inflated() {
    use flate2::write::GzEncoder;
    let gz = |data: &[u8]| {
        let mut enc = GzEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    };
    let gzip = vec![("Content-Encoding".to_owned(), "gzip".to_owned())];
    let inflate = |content: Vec<u8>, headers: &[(String, String)], max: u64| {
        gunzip_unasked(content, headers, max).map_err(|f| f.message)
    };
    // upstream 039a13ec: ArcadeDB's answers
    let body = br#"{"result":[]}"#;
    assert_eq!(inflate(gz(body), &gzip, 1000).unwrap(), body);
    // not said to be gzip, or not gzip: as it is
    assert_eq!(inflate(gz(body), &[], 1000).unwrap(), gz(body));
    assert_eq!(inflate(body.to_vec(), &gzip, 1000).unwrap(), body);
    // broken: as it is
    let mut broken = gz(body);
    broken.truncate(12);
    assert_eq!(inflate(broken.clone(), &gzip, 1000).unwrap(), broken);
    // bounded like any body
    let big = gz(&[b'x'; 5000]);
    assert_eq!(inflate(big, &gzip, 4999).unwrap_err(), "Response too large");
}
