use super::*;

use std::time::Instant;

fn get(addr: SocketAddr, target: &str) -> ClientResponse {
    send(addr, "GET", target, &[], b"")
}

fn send(
    addr: SocketAddr,
    method: &str,
    target: &str,
    headers: &[&str],
    body: &[u8],
) -> ClientResponse {
    request(
        addr,
        method,
        target,
        headers,
        body,
        Limits {
            connect: Duration::from_secs(2),
            io: Duration::from_secs(5),
            max_body: 1 << 20,
        },
    )
    .unwrap()
}

/// A server answering with what it read.
fn echo_server() -> Server {
    let handler: Handler = Arc::new(|ex: &mut Exchange<'_>| match ex.req.path.as_str() {
        "/echo" => {
            let body = ex.read_body(1024).unwrap_or_default();
            let text = format!(
                "{} {} q={} x={} body={}",
                ex.req.method,
                ex.req.path,
                ex.req.query_param("q").unwrap_or_default(),
                ex.req.header("x-test").unwrap_or(""),
                String::from_utf8_lossy(&body)
            );
            ex.respond_text(200, "text/plain", &text).unwrap();
        }
        "/small" => match ex.read_body(4) {
            Err(BodyError::TooLarge) => ex.respond_text(413, "text/plain", "big").unwrap(),
            _ => ex.respond_text(200, "text/plain", "ok").unwrap(),
        },
        "/refuse" => ex.respond_text(403, "text/plain", "no").unwrap(),
        "/chunks" => {
            let mut n = 0;
            ex.respond_chunked(200, "text/plain", || {
                n += 1;
                match n {
                    1 => Some(Ok(b"one,".to_vec())),
                    2 => Some(Ok(Vec::new())),
                    3 => Some(Ok(b"two".to_vec())),
                    _ => None,
                }
            })
            .unwrap();
        }
        "/broken" => {
            let mut n = 0;
            let _ = ex.respond_chunked(200, "text/plain", || {
                n += 1;
                (n == 1)
                    .then(|| Ok(b"part".to_vec()))
                    .or_else(|| Some(Err(io::ErrorKind::Other.into())))
            });
        }
        "/file" => {
            let path = ex.req.query_param("p").unwrap_or_default();
            ex.respond_file(&path, "application/octet-stream").unwrap();
        }
        "/redirect" => ex.redirect("/there").unwrap(),
        _ => {}
    });
    Server::start("127.0.0.1:0", handler).unwrap()
}

#[test]
fn heads_are_parsed() {
    let req = parse_head(
        b"POST /a%20b/c?x=1&y=a+b%21 HTTP/1.1\r\nHost: h\r\nContent-Length: 5\r\nX-Thing:  v \r\n\r\n",
    )
    .unwrap();
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/a b/c");
    assert_eq!(req.query, "x=1&y=a+b%21");
    assert_eq!(req.query_param("y").as_deref(), Some("a b!"));
    assert_eq!(req.query_param("z"), None);
    assert!(req.has_param_value("x", "1"));
    assert_eq!(req.header("x-thing"), Some("v"));
    assert_eq!(req.content_length, 5);

    assert_eq!(parse_head(b"GET\r\n\r\n").unwrap_err(), 400);
    assert_eq!(parse_head(b"GET x HTTP/1.1\r\n\r\n").unwrap_err(), 400);
    assert_eq!(parse_head(b"GET / SPDY/3\r\n\r\n").unwrap_err(), 400);
    assert_eq!(
        parse_head(b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap_err(),
        411
    );
    assert_eq!(
        parse_head(b"POST / HTTP/1.1\r\nContent-Length: x\r\n\r\n").unwrap_err(),
        400
    );
}

#[test]
fn percent_decoding() {
    assert_eq!(percent_decode("a%2Fb%zz%4", false), "a/b%zz%4");
    assert_eq!(percent_decode("a+b", false), "a+b");
    assert_eq!(percent_decode("a+b", true), "a b");
    assert_eq!(percent_decode("%C3%A9", false), "é");
}

#[test]
fn loopback_clients() {
    let mut req = Request::default();
    assert!(!req.is_loopback());
    for (addr, local) in [
        ("127.0.0.1:5", true),
        ("127.3.2.1:5", true),
        ("[::1]:5", true),
        ("[::ffff:127.0.0.1]:5", true),
        ("192.168.1.2:5", false),
        ("[fe80::1]:5", false),
    ] {
        req.remote = Some(addr.parse().unwrap());
        assert_eq!(req.is_loopback(), local, "{addr}");
    }
}

#[test]
fn requests_and_answers() {
    let server = echo_server();
    let addr = server.local_addr();

    let r = send(addr, "POST", "/echo?q=a%20b", &["X-Test: yes"], b"hello");
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), "POST /echo q=a b x=yes body=hello");
    assert_eq!(r.header("connection"), Some("close"));
    assert_eq!(r.header("content-type"), Some("text/plain"));

    let r = send(addr, "POST", "/small", &[], b"too long");
    assert_eq!(r.status, 413);
    // an answer given before the body was read still arrives
    let r = send(addr, "POST", "/refuse", &[], &[b'x'; 100_000]);
    assert_eq!((r.status, r.text().as_str()), (403, "no"));

    let r = get(addr, "/chunks");
    assert_eq!(r.header("transfer-encoding"), Some("chunked"));
    assert_eq!(r.text(), "one,two");

    // an error ends the answer without its last chunk
    let e = request(
        addr,
        "GET",
        "/broken",
        &[],
        b"",
        Limits {
            connect: Duration::from_secs(2),
            io: Duration::from_secs(5),
            max_body: 1024,
        },
    );
    assert!(e.is_err());

    let r = get(addr, "/redirect");
    assert_eq!((r.status, r.header("location")), (302, Some("/there")));

    // nothing answered: an empty 200
    let r = get(addr, "/nothing");
    assert_eq!((r.status, r.body.len()), (200, 0));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.bin");
    let data: Vec<u8> = (0..100_000u32).map(|i| i as u8).collect();
    std::fs::write(&path, &data).unwrap();
    let r = get(addr, &format!("/file?p={}", path.display()));
    assert_eq!(r.header("content-length"), Some("100000"));
    assert_eq!(r.body, data);
    let r = get(addr, "/file?p=/nonexistent/file");
    assert_eq!(r.status, 404);
    let r = get(addr, &format!("/file?p={}", dir.path().display()));
    assert_eq!(r.status, 404);

    server.stop();
}

#[test]
fn bad_requests() {
    let server = echo_server();
    let addr = server.local_addr();

    let raw = |data: &[u8]| {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.write_all(data).unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    };
    assert!(raw(b"NONSENSE\r\n\r\n").starts_with("HTTP/1.1 400 "));
    let mut huge = b"GET / HTTP/1.1\r\nX: ".to_vec();
    huge.extend(std::iter::repeat_n(b'a', MAX_HEAD + 10));
    assert!(raw(&huge).starts_with("HTTP/1.1 431 "));
    assert!(
        raw(b"POST /echo HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n")
            .starts_with("HTTP/1.1 411 ")
    );

    // Expect: 100-continue: the interim answer comes when the body is read
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(b"POST /echo HTTP/1.1\r\nContent-Length: 3\r\nExpect: 100-continue\r\n\r\n")
        .unwrap();
    let mut buf = [0u8; 25];
    s.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"HTTP/1.1 100 Continue\r\n\r\n");
    s.write_all(b"abc").unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let r = parse_response(&out, 1024).unwrap();
    assert_eq!(r.text(), "POST /echo q= x= body=abc");

    server.stop();
}

#[test]
fn stopping_interrupts_a_stalled_client() {
    let server = echo_server();
    let addr = server.local_addr();
    // a client that connects and sends nothing holds the thread in its read
    let _idle = TcpStream::connect(addr).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let start = Instant::now();
    server.stop();
    assert!(start.elapsed() < Duration::from_secs(10));
    // the port is closed
    assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err());
}

/// A client sending its head one byte at a time (slowloris) is cut off
/// at the head's deadline, not after each read's timeout.
#[test]
fn a_trickled_head_ends_at_its_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let client = std::thread::spawn(move || {
        let mut s = TcpStream::connect(addr).unwrap();
        // 300 s of bytes: far beyond the test's bound
        for _ in 0..15_000 {
            if s.write_all(b"G").is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let (mut stream, _) = listener.accept().unwrap();
    let start = Instant::now();
    let r = read_head(&mut stream, Instant::now() + Duration::from_millis(300));
    assert_eq!(r.err(), Some(408));
    assert!(start.elapsed() < crate::test_support::WAIT);
    drop(stream);
    client.join().unwrap();
}

/// The body has a deadline too (its size at the slowest rate, plus a
/// grace time).
#[test]
fn a_trickled_body_ends_at_its_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let client = std::thread::spawn(move || {
        let mut s = TcpStream::connect(addr).unwrap();
        for _ in 0..1500 {
            if s.write_all(b"x").is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let (mut stream, _) = listener.accept().unwrap();
    let stopping = AtomicBool::new(false);
    let mut ex = Exchange {
        req: Request {
            content_length: 100,
            ..Request::default()
        },
        stream: &mut stream,
        leftover: Vec::new(),
        body_consumed: 0,
        responded: false,
        extra_headers: Vec::new(),
        stopping: &stopping,
        body_deadline: Some(Instant::now() + Duration::from_millis(300)),
    };
    let start = Instant::now();
    let r = ex.read_body(1000);
    assert!(
        matches!(&r, Err(BodyError::Io(e)) if e.kind() == io::ErrorKind::TimedOut),
        "{r:?}"
    );
    // read in full, the 100 bytes would have ended in 2 s without an error
    assert!(start.elapsed() < crate::test_support::WAIT);
    drop(stream);
    client.join().unwrap();
}

/// Chunk sizes near `usize::MAX` are refused, not wrapped.
#[test]
fn huge_chunk_sizes_are_refused() {
    let data =
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\nab\r\n0\r\n\r\n";
    assert!(parse_response(data, 1024).is_err());
}

/// Stopping wakes `accept` through the server's own descriptor of the
/// socket, whatever the thread has closed.
#[test]
fn stopping_after_a_served_request() {
    let server = echo_server();
    let addr = server.local_addr();
    assert_eq!(get(addr, "/echo").status, 200);
    let start = Instant::now();
    server.stop();
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err());
}

#[test]
fn dropping_stops_the_server() {
    let server = echo_server();
    let addr = server.local_addr();
    drop(server);
    assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err());
}

#[test]
fn responses_are_parsed() {
    let r = parse_response(
        b"HTTP/1.1 201 Created\r\nX-A: b\r\nContent-Length: 2\r\n\r\nokEXTRA",
        10,
    )
    .unwrap();
    assert_eq!(
        (r.status, r.header("x-a"), r.text().as_str()),
        (201, Some("b"), "ok")
    );
    let r = parse_response(
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3;x=y\r\nabc\r\n1\r\nd\r\n0\r\n\r\n",
        10,
    )
    .unwrap();
    assert_eq!(r.text(), "abcd");
    assert!(parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n", 10).is_ok());
    assert!(parse_response(b"garbage", 10).is_err());
    assert!(
        parse_response(
            b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n0123456789abc",
            10
        )
        .is_err()
    );
}
