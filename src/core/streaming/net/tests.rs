use super::super::tests::{Fake, answer, endless, json};
use super::*;

fn never() -> bool {
    false
}

#[test]
fn json_answers_and_errors() {
    let server = Fake::new(|asked, socket| match asked.line.as_str() {
        "GET /ok" => json(socket, r#" {"a":[1]} "#),
        "GET /empty" => answer(socket, "204 No Content", "", b""),
        "GET /denied" => answer(socket, "401 Unauthorized", "", b"{}"),
        "GET /gone" => answer(socket, "500 Oops", "", b"{}"),
        "GET /html" => answer(socket, "200 OK", "", b"<html>"),
        "GET /moved" => answer(socket, "302 Found", "Location: /ok\r\n", b""),
        "POST /post" => json(socket, &asked.body),
        _ => {}
    });
    let client = Client::new();
    let get = |path: &str| client.json(&Request::get(server.url(path)));
    assert_eq!(get("/ok").unwrap().root().get("a").size(), 1);
    assert!(!get("/empty").unwrap().root().is_object());
    assert_eq!(get("/denied").unwrap_err(), StreamError::Unauthorized);
    assert_eq!(get("/gone").unwrap_err(), StreamError::Http(500));
    assert!(matches!(
        get("/html").unwrap_err(),
        StreamError::BadReply(_)
    ));
    assert!(get("/closed").is_err());
    let (_, url) = client
        .json_and_url(&Request::get(server.url("/moved")))
        .unwrap();
    assert_eq!(url, server.url("/ok"));
    let post = Request::get(server.url("/post")).json("{\"x\":1}".into());
    assert_eq!(client.json(&post).unwrap().root().get("x").get_int(), 1);

    // a request holding a token is not sent elsewhere
    let mut secret = Request::get(server.url("/moved")).header("X-Plex-Token", "s3cret");
    secret.secret = true;
    assert_eq!(client.json(&secret).unwrap_err(), StreamError::Http(302));
    assert!(!format!("{secret:?}").contains("s3cret"));
    let token = Request::get("http://h/x?X-Plex-Token=s3cret&a=1");
    assert!(!format!("{token:?}").contains("s3cret"));
}

#[test]
fn no_https_without_a_clock() {
    let client = Client::with_clock(never);
    let request = Request::get("https://127.0.0.1:9/");
    assert_eq!(client.json(&request).unwrap_err(), StreamError::Clock);
    assert_eq!(client.open(&request, 0).err(), Some(StreamError::Clock));
    // the user's own server, unchecked: it is tried
    let mut own = request;
    own.insecure = true;
    assert!(matches!(client.json(&own), Err(StreamError::Offline(_))));
    // plain HTTP needs no clock
    let server = Fake::new(|_, socket| json(socket, "[]"));
    assert!(client.json(&Request::get(server.url("/"))).is_ok());

    assert!(!clock_usable_at(UNIX_EPOCH));
    assert!(!clock_usable_at(UNIX_EPOCH - Duration::from_secs(5)));
    assert!(clock_usable_at(
        UNIX_EPOCH + Duration::from_secs(CLOCK_PLAUSIBLE_SINCE)
    ));
}

#[test]
fn an_interruption_ends_a_blocked_request() {
    // a server that never answers, then one that stops in the middle
    let server = Fake::new(|asked, socket| {
        if asked.line == "GET /body" {
            endless(socket, "");
            let _ = socket.write_all(b"abc");
        }
        std::thread::sleep(Duration::from_secs(5));
    });
    let client = Client::new();
    let interrupt = |after| {
        let client = client.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(after));
            client.interrupt();
        })
    };
    let start = Instant::now();
    let thread = interrupt(100);
    let e = client.json(&Request::get(server.url("/"))).unwrap_err();
    assert_eq!(e, StreamError::Interrupted);
    thread.join().unwrap();

    let mut body = client.open(&Request::get(server.url("/body")), 0).unwrap();
    let state = body.reader.state();
    let thread = interrupt(100);
    let mut all = Vec::new();
    let _ = body.reader.read_to_end(&mut all);
    assert_eq!((all.as_slice(), state.bytes()), (&b"abc"[..], 3));
    thread.join().unwrap();
    assert!(start.elapsed() < Duration::from_secs(4));

    client.close();
    assert_eq!(
        client.json(&Request::get(server.url("/"))).unwrap_err(),
        StreamError::Interrupted
    );
    assert_eq!(
        client.wait(Duration::from_secs(9)),
        Err(StreamError::Interrupted)
    );
}

#[test]
fn old_shoutcast_servers() {
    let server = Fake::new(|asked, socket| {
        let _ = match asked.line.as_str() {
            "GET /radio" => socket.write_all(
                b"ICY 200 OK\r\nicy-name:x\r\nContent-Type:audio/mpeg\r\nicy-metaint:16\r\n\r\nsound",
            ),
            "GET /full" => socket.write_all(b"ICY 401 Service Unavailable\r\n\r\n"),
            // no end of the head
            "GET /endless" => socket.write_all(&b"ICY 200 OK\r\na:b\r\n".repeat(5000)),
            _ => socket.write_all(b"SSH-2.0-hello\r\n"),
        };
    });
    let client = Client::new();
    let open = |path: &str| client.open(&Request::get(server.url(path)), 0);
    let mut body = open("/radio").unwrap();
    assert_eq!(body.content_type, "audio/mpeg");
    assert_eq!(body.icy_metaint, Some(16));
    let mut sound = String::new();
    body.reader.read_to_string(&mut sound).unwrap();
    assert_eq!(sound, "sound");
    assert_eq!(open("/full").err(), Some(StreamError::Unauthorized));
    assert!(open("/endless").is_err());
    assert!(open("/ssh").is_err());
}

#[test]
fn a_trickling_server_is_dropped() {
    /// A byte per read, each after a long wait (told, not slept).
    struct Trickle;
    impl Read for Trickle {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            buf[0] = 0;
            Ok(1)
        }
    }
    let mut reader = StreamReader::new(Box::new(Trickle));
    let mut buf = [0; 16];
    assert_eq!(reader.read(&mut buf).unwrap(), 1);
    reader.waited = MIN_BYTES_WINDOW;
    std::thread::sleep(Duration::from_millis(1));
    assert!(reader.read(&mut buf).is_err());
    assert_eq!(reader.state().error().as_deref(), Some("too slow"));
    // enough bytes in that time: the count starts again
    let mut reader = StreamReader::new(Box::new(Trickle));
    reader.waited = MIN_BYTES_WINDOW;
    reader.window_bytes = MIN_BYTES;
    assert!(reader.read(&mut buf).is_ok());
    assert_eq!(reader.waited, Duration::ZERO);
}

#[test]
fn names_are_fit_to_show() {
    assert_eq!(clean_text("  a\r\n\tb \u{0} c "), "a b c");
    assert_eq!(clean_text("\u{202e}evil\u{f028}"), "evil");
    assert_eq!(clean_text(&"é".repeat(500)).chars().count(), MAX_TEXT);
    assert_eq!(query(&[("a", "b c"), ("d", "é&")]), "a=b%20c&d=%C3%A9%26");
}
