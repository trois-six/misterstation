use std::sync::atomic::{AtomicU16, Ordering};

use super::super::tests::{Fake, answer, json as answer_json, until};
use super::*;
use crate::core::audio_manager;
use crate::core::settings;
use crate::core::streaming::{self as streaming, Started};

/// The port of the fake Plex daemon, 0 when there is none: every other
/// service is then not installed.
static FAKE_PORT: AtomicU16 = AtomicU16::new(0);
static COMMANDS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub(crate) fn fake_port(service: Service) -> Option<u16> {
    let port = FAKE_PORT.load(Ordering::SeqCst);
    (port != 0 && service == Service::Plex).then_some(port)
}

/// Records a command instead of running it (always: the tests never touch
/// the machine's services).
pub(super) fn note_command(program: &str, args: &[&str]) -> bool {
    COMMANDS
        .lock()
        .unwrap()
        .push(format!("{program} {}", args.join(" ")));
    true
}

const PLAYING: &str = r#"{"username":"me","stopped":false,"paused":false,"context_name":"Mix",
    "track":{"uri":"plex:1","name":"T","artist_names":["A","B"],"album_name":"L",
    "album_cover_url":"http://127.0.0.1:3680/cover/1.jpg","position":2000,"duration":61000}}"#;

#[test]
fn statuses() {
    let parse = |text: &str| parse_status(Document::parse(text.as_bytes()).root());
    let (status, position) = parse(PLAYING);
    assert!(status.linked() && status.playing() && !status.live);
    assert_eq!((status.name().as_str(), position), ("T - A, B", 2000));
    let (status, _) = parse("null");
    assert!(status.reachable && !status.linked());
    let (status, _) = parse(r#"{"username":"me","stopped":true,"unplayable":true,"track":null}"#);
    assert!(status.trouble == Some(Trouble::Unplayable) && !status.playing());
}

/// A daemon in the state `shown`: "stopped" until it is asked to play;
/// "broken" by the test.
fn fake_daemon(shown: Arc<Mutex<&'static str>>) -> Fake {
    Fake::new(move |asked, socket| {
        let mut state = shown.lock().unwrap();
        match asked.line.as_str() {
            "GET /status" => answer_json(
                socket,
                match *state {
                    "stopped" => r#"{"username":"me","stopped":true}"#,
                    "broken" => {
                        r#"{"username":"me","stopped":true,"unplayable":true,"offline":true}"#
                    }
                    "paused" => {
                        r#"{"username":"me","paused":true,"track":{"uri":"plex:1","name":"T"}}"#
                    }
                    _ => PLAYING,
                },
            ),
            "POST /player/play" | "POST /player/resume" => {
                *state = "playing";
                answer_json(socket, "{}");
            }
            "POST /player/pause" => {
                *state = "paused";
                answer_json(socket, "{}");
            }
            "GET /library/playlists?limit=500&offset=0" => answer_json(
                socket,
                r#"{"total":2,"items":[{"uri":"plex:playlist:1","name":"One","length":3}]}"#,
            ),
            "GET /library/playlists?limit=500&offset=1" => answer_json(
                socket,
                r#"{"total":2,"items":[{"uri":"plex:library:2","name":"All"}]}"#,
            ),
            "GET /player/queue?count=5" => answer_json(
                socket,
                r#"{"items":[{"name":"N","artist_names":["A"],"album_cover_url":"c"}]}"#,
            ),
            _ => answer(socket, "404 Not Found", "", b""),
        }
    })
}

/// What the daemon was sent at `path`.
fn bodies(server: &Fake, path: &str) -> Vec<String> {
    let ours = server.asked().into_iter().filter(|a| a.line == path);
    ours.map(|a| a.body).collect()
}

fn a_game_starts_and_ends(server: &Fake) {
    let bodies = |path: &str| bodies(server, path);
    // a game, the music going on at its own volume
    settings::set_bool(streaming::STREAM_IN_GAMES, true);
    settings::set_int(streaming::INGAME_VOLUME, 40);
    audio_manager::prepare_game_launch();
    audio_manager::deinit();
    let game = streaming::game_music().unwrap();
    assert!(game.info().playing);
    until("the volume in games", || {
        bodies("POST /player/volume").last().unwrap() == r#"{"volume":40}"#
    });
    audio_manager::resume_music();
    audio_manager::play_random_music(true);
    assert!(streaming::game_music().is_none());
    until("the volume back", || {
        bodies("POST /player/volume").last().unwrap() == r#"{"volume":100}"#
    });
    // without STREAM IN GAMES it is paused
    settings::set_bool(streaming::STREAM_IN_GAMES, false);
    let pauses = bodies("POST /player/pause").len();
    audio_manager::prepare_game_launch();
    audio_manager::deinit();
    assert!(streaming::game_music().is_none());
    until("the pause for the game", || {
        bodies("POST /player/pause").len() == pauses + 1
    });
    audio_manager::resume_music();
    audio_manager::play_random_music(true);
    until("the music back", || {
        streaming::info().is_some_and(|i| i.playing)
    });
}

/// Takes the fake daemon away at the end of the test, failed or not: the
/// next tests have no service installed.
struct Installed;

impl Drop for Installed {
    fn drop(&mut self) {
        FAKE_PORT.store(0, Ordering::SeqCst);
    }
}

#[test]
fn a_batocera_daemon_plays_the_music() {
    let _guard = audio_manager::tests::setup();
    // (whatever an earlier test left selected)
    settings::set_string(streaming::SOURCE, "");
    let _installed = Installed;
    COMMANDS.lock().unwrap().clear();
    let state = Arc::new(Mutex::new("stopped"));
    let server = fake_daemon(state.clone());
    FAKE_PORT.store(server.port, Ordering::SeqCst);
    settings::set_bool("audio.bgmusic", true);
    settings::set_string("audio.plex.playlist", "plex:playlist:1");
    settings::set_int("MusicVolume", 100);
    audio_manager::resume_music();

    streaming::select_source(Some(Service::Plex));
    until("the music", || {
        streaming::info().is_some_and(|i| i.playing && i.title == "T")
    });
    let info = streaming::info().unwrap();
    assert_eq!(
        (info.context.as_str(), info.artist.as_str()),
        ("Mix", "A, B")
    );
    assert!(info.position_ms >= 2000);
    assert_eq!(
        streaming::account_name(Service::Plex).as_deref(),
        Some("me")
    );
    assert_eq!(audio_manager::get_song_name(), "T - A, B");
    assert_eq!(
        COMMANDS.lock().unwrap().as_slice(),
        [
            "batocera-services enable plex",
            "batocera-services start plex"
        ]
    );
    let bodies = |path: &str| bodies(&server, path);
    assert_eq!(
        bodies("POST /player/play"),
        [r#"{"uri":"plex:playlist:1"}"#]
    );
    until("the volume", || {
        bodies("POST /player/volume") == [r#"{"volume":100}"#]
    });

    let client = Client::new();
    let lists = streaming::playlists(Service::Plex, &client).unwrap();
    assert_eq!(lists.len(), 2);
    assert_eq!(
        queue(Service::Plex, 5),
        [("N".into(), "A".into(), "c".into())]
    );

    audio_manager::toggle_pause();
    until("the pause", || streaming::info().is_some_and(|i| i.paused));
    audio_manager::toggle_pause();
    until("the music again", || {
        streaming::info().is_some_and(|i| i.playing)
    });

    a_game_starts_and_ends(&server);

    // it fails: the local music plays; it comes back by itself
    *state.lock().unwrap() = "broken";
    until("the failure", || !streaming::is_active());
    assert_eq!(streaming::start(true), Started::Local);
    *state.lock().unwrap() = "playing";
    until("the recovery", streaming::is_active);

    // another source: the daemon is stopped for good
    COMMANDS.lock().unwrap().clear();
    streaming::select_source(None);
    until("the commands", || COMMANDS.lock().unwrap().len() == 2);
    assert_eq!(
        COMMANDS.lock().unwrap().as_slice(),
        [
            "batocera-services stop plex",
            "batocera-services disable plex"
        ]
    );
    assert_eq!(streaming::selected(), None);

    settings::set_string("audio.plex.playlist", "");
    settings::set_bool("audio.bgmusic", false);
    settings::set_int(streaming::INGAME_VOLUME, 70);
    audio_manager::deinit();
    audio_manager::resume_music();
    crate::core::audio::set_device_factory(None);
}
