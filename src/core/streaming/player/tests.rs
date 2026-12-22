use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

use super::super::provider::Source;
use super::super::tests::{Fake, TONE_MP3, answer, endless, long_mp3};
use super::*;

fn track(url: String, live: bool) -> Track {
    Track {
        id: url.clone(),
        title: url.clone(),
        artist: String::new(),
        album: String::new(),
        cover: String::new(),
        duration_ms: 0,
        live,
        source: Source::Url(url),
    }
}

/// Runs a player on `tracks`; its events, without the UI thread.
fn run(tracks: Vec<Track>) -> (Arc<Shared>, Receiver<Event>, std::thread::JoinHandle<()>) {
    let shared = Arc::new(Shared {
        client: Client::new(),
        ring: Arc::default(),
        jump: Mutex::new(None),
    });
    let (tx, rx) = channel();
    let worker = Worker {
        shared: shared.clone(),
        post: Box::new(move |e| {
            let _ = tx.send(e);
        }),
        queue: Queue {
            service: Service::Radio,
            playlist: String::new(),
            tracks: Some(Arc::new(tracks)),
            index: 0,
            wait_for_network: false,
        },
        ready: false,
    };
    let thread = std::thread::spawn(move || worker.run());
    (shared, rx, thread)
}

/// Plays until the player fails or `enough` marks were heard; the marks.
fn listen(
    shared: &Shared,
    rx: &Receiver<Event>,
    enough: usize,
) -> (Vec<Mark>, Option<StreamError>) {
    let mut marks = Vec::new();
    let mut chunk = vec![0; 44100];
    let start = std::time::Instant::now();
    loop {
        shared.ring.fill(&mut chunk);
        marks.extend(shared.ring.take_marks().into_iter().map(|(_, m)| m));
        if marks.len() >= enough {
            return (marks, None);
        }
        if let Ok(Event::Failed(e)) = rx.try_recv() {
            return (marks, Some(e));
        }
        assert!(start.elapsed() < Duration::from_secs(30), "{marks:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn starts(marks: &[Mark]) -> Vec<(usize, bool)> {
    marks
        .iter()
        .filter_map(|m| match m {
            Mark::Track { index, position_ms } => Some((*index, *position_ms > 0)),
            Mark::Title(_) => None,
        })
        .collect()
}

fn end(shared: &Shared, thread: std::thread::JoinHandle<()>) {
    shared.ring.close();
    shared.client.close();
    thread.join().unwrap();
}

#[test]
fn tracks_follow_each_other_in_a_loop() {
    let server = Fake::new(|_, socket| answer(socket, "200 OK", "", &long_mp3()));
    let (shared, rx, thread) = run(vec![
        track(server.url("/1"), false),
        track(server.url("/2"), false),
    ]);
    let (marks, error) = listen(&shared, &rx, 3);
    assert_eq!(error, None);
    assert_eq!(starts(&marks), [(0, false), (1, false), (0, false)]);
    end(&shared, thread);
}

#[test]
fn a_dropped_track_goes_on_where_it_was_once() {
    // the first answer stops in the middle, the second gives the rest
    let server = Fake::new(|asked, socket| {
        let data = long_mp3();
        let head = |socket: &mut std::net::TcpStream, status, len| {
            let _ = write!(
                socket,
                "HTTP/1.1 {status}\r\nContent-Type: audio/mpeg\r\nContent-Length: {len}\r\n\r\n"
            );
        };
        if let Some(range) = asked.header("range").strip_prefix("bytes=") {
            let from: usize = range.trim_end_matches('-').parse().unwrap();
            head(socket, "206 Partial Content", data.len() - from);
            let _ = socket.write_all(&data[from..]);
        } else {
            head(socket, "200 OK", data.len());
            let _ = socket.write_all(&data[..data.len() / 2]);
        }
    });
    let (shared, rx, thread) = run(vec![track(server.url("/1"), false)]);
    let (marks, error) = listen(&shared, &rx, 2);
    assert_eq!((starts(&marks), error), (vec![(0, false), (0, true)], None));
    let ranges: Vec<_> = server
        .asked()
        .iter()
        .map(|a| a.header("range").to_owned())
        .collect();
    assert_eq!(
        &ranges[..2],
        ["", &format!("bytes={}-", long_mp3().len() / 2)]
    );
    end(&shared, thread);
}

#[test]
fn a_radio_that_keeps_dropping_gives_up() {
    let server = Fake::new(|_, socket| {
        endless(socket, "Content-Type: audio/mpeg\r\n");
        let _ = socket.write_all(&long_mp3());
    });
    let (shared, rx, thread) = run(vec![
        track(server.url("/1"), true),
        track(server.url("/2"), true),
    ]);
    let (marks, error) = listen(&shared, &rx, 99);
    assert!(matches!(error, Some(StreamError::Offline(_))), "{error:?}");
    // one more try, not another station
    assert_eq!(server.lines(), ["GET /1", "GET /1"]);
    assert_eq!(starts(&marks)[0], (0, false));
    end(&shared, thread);
}

#[test]
fn failures_are_bounded() {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let server = Fake::new(move |_, socket| {
        count.fetch_add(1, Ordering::SeqCst);
        answer(socket, "404 Not Found", "", b"");
    });
    let list = |n: usize| {
        (0..n)
            .map(|i| track(server.url(&format!("/{i}")), false))
            .collect::<Vec<_>>()
    };
    for (tracks, tries) in [(30, MAX_FAILURES), (2, 2)] {
        asked.store(0, Ordering::SeqCst);
        let (shared, rx, thread) = run(list(tracks));
        assert_eq!(listen(&shared, &rx, 1).1, Some(StreamError::Http(404)));
        thread.join().unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), tries);
    }
}

#[test]
fn a_playlist_of_nothing_does_not_spin() {
    let server = Fake::new(|_, socket| answer(socket, "200 OK", "", &TONE_MP3[..2000]));
    let (shared, rx, thread) = run(vec![track(server.url("/1"), false)]);
    let (_, error) = listen(&shared, &rx, 99);
    assert_eq!(error, Some(StreamError::NothingToPlay));
    assert_eq!(server.lines().len(), MAX_FAILURES);
    end(&shared, thread);
}

#[test]
fn an_account_refused_stops_at_once() {
    let server = Fake::new(|_, socket| answer(socket, "401 Unauthorized", "", b""));
    let tracks = vec![
        track(server.url("/1"), false),
        track(server.url("/2"), false),
        track(server.url("/3"), false),
    ];
    let (shared, rx, thread) = run(tracks);
    assert_eq!(listen(&shared, &rx, 1).1, Some(StreamError::Unauthorized));
    assert_eq!(server.lines().len(), 1);
    end(&shared, thread);
}

#[test]
fn a_jump_or_a_stop_ends_a_silent_server() {
    let server = Fake::new(|asked, socket| {
        endless(socket, "Content-Type: audio/mpeg\r\n");
        if asked.line == "GET /1" {
            // nothing comes
            std::thread::sleep(Duration::from_secs(30));
        }
        while socket.write_all(&long_mp3()).is_ok() {}
    });
    let (shared, rx, thread) = run(vec![
        track(server.url("/1"), true),
        track(server.url("/2"), true),
    ]);
    while server.lines().is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(50));
    let session = Session { shared };
    let start = std::time::Instant::now();
    session.jump(1);
    let (marks, error) = listen(&session.shared, &rx, 1);
    assert_eq!((starts(&marks), error), (vec![(1, false)], None));
    drop(session);
    thread.join().unwrap();
    assert!(start.elapsed() < Duration::from_secs(8));
}
