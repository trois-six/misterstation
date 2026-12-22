use std::sync::atomic::{AtomicUsize, Ordering};

use super::super::tests::{Fake, answer, json};
use super::*;
use crate::core::utils::file_system_util as fs;

#[test]
fn addresses() {
    for (typed, url) in [
        ("nas", "http://nas:8096"),
        (" nas:80/ ", "http://nas:80"),
        ("nas/jellyfin", "http://nas:8096/jellyfin"),
        ("[fe80::1]", "http://[fe80::1]:8096"),
        ("[fe80::1]:81", "http://[fe80::1]:81"),
        ("https://h/jellyfin/web/", "https://h/jellyfin"),
        ("", ""),
    ] {
        assert_eq!(normalize(typed), url);
    }
}

fn server(quick_connect: &'static str) -> Fake {
    let polls = AtomicUsize::new(0);
    Fake::new(move |asked, socket| {
        let path = asked.line.split('?').next().unwrap();
        let known = asked.header("authorization").contains("Token=\"t0ken\"");
        let signed = r#"{"AccessToken":"t0ken","User":{"Id":"u1","Name":"Someone"}}"#;
        match path {
            "GET /System/Info/Public" => json(socket, r#"{"ServerName":"x"}"#),
            "GET /QuickConnect/Enabled" => json(socket, quick_connect),
            // before Jellyfin 10.9
            "POST /QuickConnect/Initiate" => answer(socket, "405 Not Allowed", "", b""),
            "GET /QuickConnect/Initiate" => json(socket, r#"{"Secret":"s","Code":"123456"}"#),
            "GET /QuickConnect/Connect" => json(
                socket,
                if polls.fetch_add(1, Ordering::SeqCst) == 0 {
                    r#"{"Authenticated":false}"#
                } else {
                    r#"{"Authenticated":true}"#
                },
            ),
            "POST /Users/AuthenticateWithQuickConnect" if asked.body == r#"{"Secret":"s"}"# => {
                json(socket, signed);
            }
            "POST /Users/AuthenticateByName"
                if asked.body == r#"{"Username":"me","Pw":"a\"b"}"# =>
            {
                json(socket, signed);
            }
            "GET /Items" if known => json(
                socket,
                r#"{"Items":[{"Id":"p","Name":"P","MediaType":"Audio","ChildCount":2},
                    {"Id":"v","Name":"V","MediaType":"Video","ChildCount":2}]}"#,
            ),
            "GET /UserViews" if known => json(
                socket,
                r#"{"Items":[{"Id":"m","Name":"Music","CollectionType":"music"}]}"#,
            ),
            "GET /Playlists/p/Items" if known => json(
                socket,
                r#"{"Items":[{"Id":"1","Type":"Audio","Name":"T","Artists":["A","B"],
                    "RunTimeTicks":610000000,"MediaSources":[{"Container":"flac"}]},
                    {"Id":"2","Type":"Audio","Name":"U","AlbumArtist":"C",
                     "MediaSources":[{"Container":"m4a"}]},
                    {"Id":"3","Type":"Folder"}]}"#,
            ),
            _ => answer(socket, "401 Unauthorized", "", b""),
        }
    })
}

fn details(server: &Fake) -> Details {
    Details {
        server: format!("127.0.0.1:{}", server.port),
        ..Details::default()
    }
}

#[test]
fn quick_connect_then_the_library() {
    let _guard = fs::test_home_lock();
    let server = server("true");
    let client = Client::new();
    let mut shown = Vec::new();
    let done = pair(&client, &details(&server), &mut |s| shown.push(s)).unwrap();
    assert_eq!(done, Step::Linked("Someone".into()));
    assert_eq!(
        shown,
        [Step::Code {
            url: server.url("/web/#/quickconnect"),
            code: "123456".into()
        }]
    );
    let lists = playlists(&client).unwrap();
    let names: Vec<_> = lists
        .iter()
        .map(|l| (l.uri.as_str(), l.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("jellyfin:playlist:p", "P"),
            ("jellyfin:library:m", "Music (shuffle)")
        ]
    );
    let mut found = tracks(&client, "jellyfin:playlist:p").unwrap();
    found.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(found.len(), 2);
    assert_eq!(
        (found[0].name().as_str(), found[0].duration_ms),
        ("T - A, B", 61_000)
    );
    let url = |t: &Track| {
        stream(match &t.source {
            Source::Server(p) => p,
            Source::Url(_) => unreachable!(),
        })
        .unwrap()
    };
    let direct = url(&found[0]);
    assert_eq!(direct.url, server.url("/Audio/1/stream?static=true"));
    assert!(direct.secret && !direct.url.contains("t0ken"));
    assert!(
        url(&found[1])
            .url
            .contains("/Audio/2/universal?Container=mp3&")
    );
    super::super::account::unlink(Service::Jellyfin).unwrap();
}

#[test]
fn a_name_and_a_password() {
    let _guard = fs::test_home_lock();
    let server = server("false");
    let client = Client::new();
    let mut none = |_| panic!("no code");
    assert_eq!(
        pair(&client, &details(&server), &mut none),
        Ok(Step::Login("QUICK CONNECT IS OFF ON THIS SERVER".into()))
    );
    // the server is known now
    let login = |password: &str| Details {
        username: "me".into(),
        password: password.into(),
        ..Details::default()
    };
    assert_eq!(
        pair(&client, &login("wrong"), &mut none),
        Ok(Step::Login("WRONG USER NAME OR PASSWORD".into()))
    );
    assert_eq!(
        pair(&client, &login("a\"b"), &mut none),
        Ok(Step::Linked("Someone".into()))
    );
    // a server that is gone
    let gone = Details {
        server: "127.0.0.1:1".into(),
        ..Details::default()
    };
    assert_eq!(
        pair(&client, &gone, &mut none),
        Ok(Step::Server("THE SERVER DID NOT ANSWER".into()))
    );
    std::fs::remove_file(format!(
        "{}/music-sources/jellyfin.cfg",
        crate::core::paths::get().user_emulation_station
    ))
    .unwrap();
}
