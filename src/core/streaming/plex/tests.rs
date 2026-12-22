use super::super::tests::{Fake, answer, json};
use super::*;
use crate::core::utils::file_system_util as fs;

#[test]
fn servers_in_order() {
    let resources = Document::parse(
        br#"[{"provides":"player","clientIdentifier":"p","connections":[{"uri":"http://p"}]},
            {"provides":"server","clientIdentifier":"shared","accessToken":"st","owned":false,
             "connections":[{"uri":"https://shared:1","local":true}]},
            {"provides":"server","clientIdentifier":"mine","owned":true,"connections":[
              {"uri":"https://relay:1","relay":true},
              {"uri":"https://far:1"},
              {"uri":"https://near:1/","local":true,"address":"192.168.1.2","port":32400},
              {"uri":"ftp://x","local":true}]},
            {"provides":"server","clientIdentifier":"bad id","connections":[{"uri":"http://b"}]}]"#,
    );
    let servers = parse_servers(resources.root(), "tok");
    let list: Vec<_> = servers
        .iter()
        .map(|s| (s.id.as_str(), s.token.as_str(), s.url.as_str()))
        .collect();
    assert_eq!(
        list,
        [
            ("mine", "tok", "https://near:1"),
            ("mine", "tok", "http://192.168.1.2:32400"),
            ("mine", "tok", "https://far:1"),
            ("mine", "tok", "https://relay:1"),
            ("shared", "st", "https://shared:1"),
        ]
    );
    let mut account = Account::default();
    save_servers(&mut account, &servers);
    assert!(saved_servers(&account) == servers);
}

#[test]
fn tracks_play_as_they_are_or_converted() {
    let track = |media: &str| {
        parse_track(
            Document::parse(
                format!(
                    r#"{{"ratingKey":"7","title":"T","grandparentTitle":"A","parentTitle":"L",
                        "duration":61000,"thumb":"/t","Media":[{media}]}}"#
                )
                .as_bytes(),
            )
            .root(),
        )
    };
    let path = |t: Track| match t.source {
        Source::Server(path) => path,
        Source::Url(_) => unreachable!(),
    };
    let part = r#""Part":[{"key":"/library/parts/1/file.x"}]"#;
    let mp3 = track(&format!(
        r#"{{"container":"mp3","audioCodec":"mp3",{part}}}"#
    ))
    .unwrap();
    assert_eq!((mp3.name().as_str(), mp3.duration_ms), ("T - A", 61000));
    assert_eq!(mp3.cover, "");
    assert_eq!(path(mp3), "/library/parts/1/file.x");
    let aac = path(
        track(&format!(
            r#"{{"container":"mp4","audioCodec":"aac",{part}}}"#
        ))
        .unwrap(),
    );
    assert!(
        aac.starts_with("/music/:/transcode/universal/start.mp3?path=%2Flibrary%2Fmetadata%2F7&")
    );
    // no file, or an address somewhere else
    assert!(track(r#"{"container":"mp3"}"#).is_none());
    assert!(track(r#"{"Part":[{"key":"//evil/x"}]}"#).is_none());
    assert!(track(r#"{"Part":[{"key":"http://evil/x"}]}"#).is_none());
}

#[test]
fn a_server_on_the_local_network_without_the_internet() {
    let _guard = fs::test_home_lock();
    let server = Fake::new(|asked, socket| {
        let path = asked.line.strip_prefix("GET ").unwrap();
        if path == "/identity" {
            assert_eq!(asked.header("x-plex-token"), "", "not known yet");
            return json(socket, r#"{"MediaContainer":{"machineIdentifier":"mine"}}"#);
        }
        if asked.header("x-plex-token") != "s3cret" {
            return answer(socket, "401 Unauthorized", "", b"");
        }
        json(
            socket,
            match path.split('?').next().unwrap() {
                "/playlists" => {
                    r#"{"MediaContainer":{"Metadata":[
                        {"ratingKey":"1","title":"One","leafCount":2},
                        {"ratingKey":"2","title":"Empty","leafCount":0},
                        {"ratingKey":"3","title":"Smart","leafCount":9,"smart":true}]}}"#
                }
                "/playlists/3/items" => r#"{"MediaContainer":{"size":0}}"#,
                "/library/sections" => {
                    r#"{"MediaContainer":{"Directory":[
                        {"key":"5","type":"artist","title":"Music"},
                        {"key":"6","type":"movie","title":"Films"}]}}"#
                }
                "/playlists/1/items" => {
                    r#"{"MediaContainer":{"Metadata":[{"ratingKey":"9","title":"T",
                        "Media":[{"container":"mp3","audioCodec":"mp3","Part":[{"key":"/p/9.mp3"}]}]}]}}"#
                }
                _ => "{}",
            },
        );
    });
    let mut account = Account::default();
    account.client_id();
    account.set("token", "account-token");
    // another machine at an address the server had: never given the token
    let impostor = Fake::new(|asked, socket| {
        assert_eq!(asked.header("x-plex-token"), "");
        json(
            socket,
            r#"{"MediaContainer":{"machineIdentifier":"other"}}"#,
        );
    });
    let at = |url: String| Server {
        url,
        token: "s3cret".into(),
        id: "mine".into(),
    };
    save_servers(&mut account, &[at(impostor.url("")), at(server.url(""))]);
    account.save(Service::Plex).unwrap();

    let client = Client::new();
    let lists = playlists(&client).unwrap();
    let names: Vec<_> = lists
        .iter()
        .map(|l| (l.uri.as_str(), l.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("plex:playlist:1", "One"),
            ("plex:library:5", "Music (shuffle)")
        ]
    );
    let found = tracks(&client, "plex:playlist:1").unwrap();
    assert_eq!(found.len(), 1);
    let request = provider::stream(Service::Plex, &found[0]).unwrap();
    assert_eq!(request.url, server.url("/p/9.mp3"), "no token in it");
    assert!(request.secret);
    assert!(
        request
            .headers
            .contains(&("X-Plex-Token", "s3cret".to_owned()))
    );
    assert_eq!(impostor.lines(), ["GET /identity", "GET /identity"]);

    super::super::account::unlink(Service::Plex).unwrap();
    assert_eq!(playlists(&client).unwrap_err(), StreamError::NotLinked);
    assert!(stream("/x").is_err());
}
