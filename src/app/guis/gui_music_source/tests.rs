use super::*;
use crate::app::guis::gui_settings::test_util::*;
use crate::core::settings;
use crate::core::streaming::tests::{Fake, json, until};

fn rows() -> Vec<String> {
    with_top(|s: &LiveSettings| labels(s.settings.menu()))
}

fn reset() {
    PAIRING.set(None);
    streaming::stop();
    settings::set_string(streaming::SOURCE, "");
    for service in ["radio", "jellyfin"] {
        settings::set_string(&format!("audio.{service}.playlist"), "");
    }
}

#[test]
#[cfg(feature = "music")]
fn the_music_group_has_the_sources() {
    let _env = Env::new();
    let mut s = GuiSettings::new("SOUND SETTINGS");
    add_source_rows(&mut s);
    assert_eq!(
        labels(s.menu()),
        [
            "MUSIC SOURCE",
            "INTERNET RADIO",
            "PLEX",
            "JELLYFIN",
            "AUDIUS",
            "MUSIC PLAYER"
        ]
    );
    let (sources, _) = options::<String>(s.menu(), 0);
    assert_eq!(
        sources,
        [
            "LOCAL FILES",
            "INTERNET RADIO",
            "PLEX",
            "JELLYFIN",
            "AUDIUS"
        ]
    );
}

#[test]
fn a_radio_page_then_its_stations() {
    let env = Env::new();
    settings::set_bool("audio.bgmusic", false);
    open_service_page(Service::Radio);
    // (a row with a description has no plain label)
    assert_eq!(rows(), ["PLAYLIST", ""]);
    go_to_row(&env, 0);
    env.press(KEY_A);
    // the lists need no network
    until("the playlists", top_is::<GuiSettings>);
    let lists = with_top(|s: &GuiSettings| labels(s.menu()));
    assert_eq!(lists[0], "VIDEO GAME MUSIC");
    go_to_row(&env, 1);
    env.press(KEY_A);
    window::update(16);
    assert_eq!(Service::Radio.playlist(), "radio:genre:Chiptune");
    assert!(top_is::<LiveSettings>());
    reset();
}

#[test]
fn pairing_with_a_typed_server_and_password() {
    let env = Env::new();
    settings::set_bool("audio.bgmusic", false);
    let server = Fake::new(|asked, socket| match asked.line.as_str() {
        "GET /System/Info/Public" => json(socket, "{}"),
        "GET /QuickConnect/Enabled" => json(socket, "false"),
        "POST /Users/AuthenticateByName" => json(
            socket,
            r#"{"AccessToken":"t0ken","User":{"Id":"u","Name":"Someone"}}"#,
        ),
        _ => json(socket, r#"{"Items":[]}"#),
    });
    // a server is known, so none is searched on the network
    let mut account = Account::default();
    account.set("server", "http://127.0.0.1:1");
    account.save(Service::Jellyfin).unwrap();

    open_pairing(Service::Jellyfin);
    until("no answer", || {
        rows().first().is_some_and(|r| r.contains("DID NOT ANSWER"))
    });
    assert_eq!(rows()[1], "ENTER THE SERVER'S ADDRESS");
    let address = Box::leak(format!("127.0.0.1:{}", server.port).into_boxed_str());
    TYPED.set(vec![address]);
    go_to_row(&env, 1);
    env.press(KEY_A);
    until("the login", || {
        rows()
            .get(1)
            .is_some_and(|r| r == "SIGN IN WITH A PASSWORD")
    });
    TYPED.set(vec!["me", "pw"]);
    go_to_row(&env, 1);
    env.press(KEY_A);
    until("the end", || {
        window::peek_gui().is_none() || !top_is::<LiveSettings>()
    });
    assert_eq!(
        streaming::account_name(Service::Jellyfin).as_deref(),
        Some("Someone")
    );
    assert!(PAIRING.with_borrow(Option::is_none));

    // linked: the page says so, and forgets it
    open_service_page(Service::Jellyfin);
    assert_eq!(
        rows(),
        [
            "LINKED AS",
            "UNLINK ACCOUNT",
            "ACCEPT ANY CERTIFICATE",
            "PLAYLIST"
        ]
    );
    streaming::unlink(Service::Jellyfin);
    window::update(16);
    assert_eq!(rows(), ["LINK ACCOUNT", "ACCEPT ANY CERTIFICATE"]);
    // the switch is kept
    go_to_row(&env, 1);
    env.press(KEY_A);
    window::update(16);
    assert_eq!(Account::load(Service::Jellyfin).get("insecure"), "1");
    reset();
}

#[test]
fn closing_the_pairing_ends_it() {
    let env = Env::new();
    let mut account = Account::default();
    account.set("server", "http://127.0.0.1:1");
    account.save(Service::Jellyfin).unwrap();
    open_pairing(Service::Jellyfin);
    let client = PAIRING.with_borrow(|p| p.as_ref().unwrap().client.clone());
    env.press(KEY_B);
    window::update(16);
    assert!(PAIRING.with_borrow(Option::is_none));
    assert_eq!(
        client.wait(std::time::Duration::ZERO),
        Err(StreamError::Interrupted)
    );
    reset();
}

#[test]
fn the_player_without_music() {
    let env = Env::new();
    settings::set_bool("audio.bgmusic", false);
    open_music_player();
    let shown = rows();
    assert_eq!(
        now_playing(&audio_manager::music_info()),
        ("NOTHING IS PLAYING".to_owned(), "LOCAL FILES".to_owned())
    );
    let radio = streaming::Info {
        service: Some(Service::Radio),
        title: "Song".to_owned(),
        album: "Station".to_owned(),
        paused: true,
        ..streaming::Info::default()
    };
    assert_eq!(
        now_playing(&radio),
        (
            "Song".to_owned(),
            "PAUSED - Station - Internet Radio".to_owned()
        )
    );
    assert_eq!(shown[1..4], ["PLAY", "NEXT TRACK", "PREVIOUS TRACK"]);
    assert_eq!(shown.last().unwrap(), "MUSIC VOLUME");
    for _ in 1..4 {
        go_to_row(&env, 1);
        env.press(KEY_A);
    }
    assert!(top_is::<LiveSettings>());
    reset();
}
