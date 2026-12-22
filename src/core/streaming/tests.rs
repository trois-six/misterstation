//! A small local server standing for the services, and the tests of the
//! sources from the settings to the audio device's callback.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::*;
use crate::core::audio;
#[cfg(feature = "music")]
use crate::core::audio::AudioStatus;
use crate::core::audio_manager::tests as mixer;

/// A request the server got.
#[derive(Debug, Clone)]
pub(crate) struct Asked {
    /// `GET /path?query`.
    pub line: String,
    /// Lowercase names.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Asked {
    pub fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map_or("", |(_, v)| v)
    }
}

type Answer = dyn Fn(&Asked, &mut TcpStream) + Send + Sync;

/// The server: a thread per connection, stopped with it.
pub(crate) struct Fake {
    pub port: u16,
    asked: Arc<Mutex<Vec<Asked>>>,
    stop: Arc<AtomicBool>,
}

impl Fake {
    pub fn new(answer: impl Fn(&Asked, &mut TcpStream) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let answer: Arc<Answer> = Arc::new(answer);
        let (log, stopped) = (asked.clone(), stop.clone());
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(mut socket) = socket else { continue };
                let (log, answer) = (log.clone(), answer.clone());
                std::thread::spawn(move || {
                    if let Some(request) = read_request(&socket) {
                        log.lock().unwrap().push(request.clone());
                        answer(&request, &mut socket);
                    }
                });
            }
        });
        Self { port, asked, stop }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    /// The request lines.
    pub fn lines(&self) -> Vec<String> {
        self.asked().into_iter().map(|a| a.line).collect()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn read_request(socket: &TcpStream) -> Option<Asked> {
    let mut reader = BufReader::new(socket);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut words = line.split(' ');
    let line = format!("{} {}", words.next()?, words.next()?);
    let (mut headers, mut length) = (Vec::new(), 0);
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let Some((name, value)) = header.trim_end().split_once(':') else {
            break;
        };
        let (name, value) = (name.to_ascii_lowercase(), value.trim().to_owned());
        if name == "content-length" {
            length = value.parse().ok()?;
        }
        headers.push((name, value));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(Asked {
        line,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// A whole answer.
pub(crate) fn answer(socket: &mut TcpStream, status: &str, headers: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = socket.write_all(head.as_bytes());
    let _ = socket.write_all(body);
}

pub(crate) fn json(socket: &mut TcpStream, body: &str) {
    answer(
        socket,
        "200 OK",
        "Content-Type: application/json\r\n",
        body.as_bytes(),
    );
}

/// The start of an endless answer.
pub(crate) fn endless(socket: &mut TcpStream, headers: &str) {
    let _ = socket
        .write_all(format!("HTTP/1.1 200 OK\r\n{headers}Connection: close\r\n\r\n").as_bytes());
}

pub(crate) const TONE_MP3: &[u8] = include_bytes!("../../../tests/fixtures/audio/tone.mp3");

/// Some seconds of MP3.
pub(crate) fn long_mp3() -> Vec<u8> {
    let mut out = Vec::new();
    while out.len() < 200_000 {
        out.extend_from_slice(TONE_MP3);
    }
    out
}

/// Runs the window's posted functions until `done`, 20 s at most.
pub(crate) fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
        window::update(16);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The settings, a fake audio device, no source; the test home's stations.
struct Env {
    _guard: crate::core::test_lock::TestLock,
}

impl Env {
    fn new() -> Self {
        let guard = mixer::setup();
        with(|s| *s = State::default());
        settings::set_bool("audio.bgmusic", true);
        settings::set_bool("audio.display_titles", true);
        settings::set_bool("audio.useFavoriteMusic", false);
        settings::set_string(SOURCE, "");
        audio_manager::resume_music();
        window::update(16);
        window::take_test_toasts();
        Self { _guard: guard }
    }

    /// Plays these stations.
    #[cfg(feature = "music")]
    fn stations(urls: &[String]) {
        use std::fmt::Write;

        let mut text = String::from("#EXTM3U\n");
        for (i, url) in urls.iter().enumerate() {
            writeln!(text, "#EXTINF:-1,Station {i}\n{url}").unwrap();
        }
        let path = stations_file();
        std::fs::create_dir_all(std::path::Path::new(&path).parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        settings::set_string("audio.radio.playlist", "radio:mine");
        settings::set_string(SOURCE, "radio");
        // the best stations are played in a random order, not these
        audio_manager::play_random_music(true);
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        stop();
        with(|s| *s = State::default());
        let _ = std::fs::remove_file(stations_file());
        for service in Service::ALL {
            settings::set_string(service.playlist_key(), "");
        }
        settings::set_string(SOURCE, "");
        settings::set_bool("audio.bgmusic", false);
        audio_manager::deinit();
        audio_manager::resume_music();
        audio::set_device_factory(None);
    }
}

#[cfg(feature = "music")]
fn hears_sound() -> bool {
    audio_manager::get_audio_status() == AudioStatus::Playing
        && mixer::run_callback(16384).iter().any(|&s| s != 0)
}

#[test]
#[cfg(feature = "music")]
fn a_radio_plays_with_its_titles_and_its_controls() {
    let _env = Env::new();
    let server = Fake::new(|asked, socket| {
        assert_eq!(asked.header("icy-metadata"), "1");
        endless(socket, "Content-Type: audio/mpeg\r\nicy-metaint: 8000\r\n");
        for (i, part) in long_mp3().as_chunks::<8000>().0.iter().cycle().enumerate() {
            let mut title = format!("StreamTitle='Song {}';", i / 1000).into_bytes();
            title.resize(32, 0);
            title.insert(0, 2);
            if socket
                .write_all(part)
                .and_then(|()| socket.write_all(&title))
                .is_err()
            {
                return;
            }
        }
    });
    Env::stations(&[server.url("/a"), server.url("/b")]);
    assert!(is_active());
    assert!(info().unwrap().buffering());
    until("sound", hears_sound);
    until("title", || {
        hears_sound();
        info().unwrap().title == "Song 0"
    });
    let now = info().unwrap();
    assert!(now.playing && now.live && !now.paused);
    assert_eq!(now.album, "Station 0");
    assert_eq!(now.service, Some(Service::Radio));
    until("position", || {
        hears_sound();
        info().unwrap().position_ms > 0
    });
    window::update(16);
    let toasts = window::take_test_toasts();
    assert!(toasts.iter().any(|t| t.ends_with("  Song 0")), "{toasts:?}");
    assert_eq!(audio_manager::get_song_name(), "Song 0");

    // the next station
    audio_manager::next_song();
    until("the next station", || {
        hears_sound();
        info().unwrap().album == "Station 1"
    });
    assert!(server.lines().contains(&"GET /b".to_owned()));
    assert_eq!(upcoming(5).len(), 1);

    // a paused radio is left, and joined again
    let connections = server.lines().len();
    audio_manager::toggle_pause();
    assert!(info().unwrap().paused);
    assert!(with(|s| s.output.is_none()));
    assert_eq!(start(true), Started::Stream, "still paused");
    assert_eq!(server.lines().len(), connections);
    audio_manager::toggle_pause();
    until("sound again", hears_sound);
    assert_eq!(server.lines().len(), connections + 1);

    // a game: nothing left, then the same station
    audio_manager::prepare_game_launch();
    audio_manager::deinit();
    assert!(with(|s| s.output.is_none()));
    assert_eq!(audio_manager::get_audio_status(), AudioStatus::Stopped);
    audio_manager::resume_music();
    audio_manager::play_random_music(true);
    until("sound after the game", hears_sound);
    assert_eq!(server.lines().last().unwrap(), "GET /b");
}

#[test]
#[cfg(feature = "music")]
fn a_failed_source_gives_the_music_back_once() {
    let _env = Env::new();
    // a port nobody listens to
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let url = |i: u32| format!("http://127.0.0.1:{port}/{i}");
    Env::stations(&[url(0), url(1), url(2), url(3)]);
    until("the failure", || !is_active());
    until("the message", || {
        window::take_test_toasts() == ["Internet Radio IS NOT ANSWERING"]
    });
    // nothing is tried by itself
    audio_manager::play_random_music(true);
    audio_manager::play_random_music(false);
    assert!(!is_active());
    assert!(with(|s| s.output.is_none()));
    // the user does
    retry();
    audio_manager::play_random_music(true);
    assert!(is_active());
}

#[test]
#[cfg(feature = "music")]
fn stations_that_do_not_play_are_skipped() {
    let _env = Env::new();
    let server = Fake::new(|asked, socket| match asked.line.as_str() {
        "GET /missing" => answer(socket, "404 Not Found", "", b"no"),
        "GET /page" => answer(socket, "200 OK", "", b"<html></html>"),
        "GET /list" => answer(
            socket,
            "200 OK",
            "Content-Type: audio/x-mpegurl\r\n",
            b"# list\nsound\n",
        ),
        _ => {
            endless(socket, "Content-Type: audio/mpeg\r\n");
            for part in long_mp3().chunks(4000).cycle() {
                if socket.write_all(part).is_err() {
                    return;
                }
            }
        }
    });
    Env::stations(&[
        server.url("/missing"),
        server.url("/page"),
        server.url("/list"),
        server.url("/ok"),
    ]);
    until("sound", hears_sound);
    until("the station", || info().unwrap().title == "Station 3");
}

#[test]
fn nothing_happens_without_a_source_or_a_playlist() {
    let _env = Env::new();
    assert_eq!(selected(), None);
    assert_eq!(start(true), Started::Local);
    settings::set_string(SOURCE, "radio");
    assert_eq!(start(true), Started::Local, "no playlist");
    settings::set_string("audio.plex.playlist", "plex:playlist:1");
    settings::set_string(SOURCE, "plex");
    assert_eq!(start(true), Started::Local, "no account");
    settings::set_string(SOURCE, "spotify");
    assert_eq!(selected(), None);
    assert!(info().is_none() && with(|s| s.output.is_none()));
    // the controls do nothing either
    next();
    previous();
    toggle_pause();
    skip_to(3);
    assert!(with(|s| s.output.is_none()));
}

#[test]
fn volumes_follow_the_curve_of_the_music() {
    assert_eq!([0, 1, 50, 100, 128].map(stream_volume), [0, 0, 6, 100, 100]);
}
