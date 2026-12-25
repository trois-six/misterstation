use std::sync::{Arc, Mutex};

use super::super::testing::{Answer, FakeServer, Home, Request};
use super::*;

/// The library a fake server serves.
#[derive(Default)]
struct Library {
    /// id, platform, file, `updated_at`.
    roms: Vec<(u32, u32, String, String)>,
    /// Platforms whose pages fail.
    broken: Vec<u32>,
    playlists: Vec<(u32, String)>,
    /// What `/api/roms/media` answers, in order, the last one repeated;
    /// none: an older RomM.
    media: Vec<Answer>,
    media_asked: usize,
}

impl Library {
    fn add(&mut self, id: u32, platform: u32, file: &str, second: u32) {
        self.roms.retain(|r| r.0 != id);
        self.roms.push((
            id,
            platform,
            file.to_owned(),
            format!("2026-01-01T00:00:{second:02}+00:00"),
        ));
    }

    fn answer(&mut self, r: &Request) -> Answer {
        match r.path.as_str() {
            "/api/platforms" => {
                let count = |p| self.roms.iter().filter(|r| r.1 == p).count();
                Answer::json(&format!(
                    r#"[{{"id":1,"slug":"nes","fs_slug":"nes","name":"NES","rom_count":{}}},
                    {{"id":2,"slug":"psx","fs_slug":"ps","name":"PSX","rom_count":{}}},
                    {{"id":3,"slug":"ps5","fs_slug":"ps5","name":"PS5","rom_count":4}}]"#,
                    count(1),
                    count(2)
                ))
            }
            "/api/config" => Answer::json(r#"{"PLATFORMS_BINDING":{}}"#),
            "/api/roms" => {
                let platform: Option<u32> = r.param("platform_ids").map(|p| p.parse().unwrap());
                if platform.is_some_and(|p| self.broken.contains(&p)) {
                    return Answer::status(500, "");
                }
                let since = r.param("updated_after").map_or(0, |s| {
                    mapping::epoch(&s.replace("%3A", ":").replace("%2B", "+")).unwrap() + OVERLAP
                });
                let (limit, offset): (usize, usize) = (
                    r.param("limit").unwrap().parse().unwrap(),
                    r.param("offset").unwrap().parse().unwrap(),
                );
                let found: Vec<_> = self
                    .roms
                    .iter()
                    .filter(|r| platform.is_none_or(|p| r.1 == p))
                    .filter(|r| since == 0 || mapping::epoch(&r.3).unwrap() > since)
                    .collect();
                let page: Vec<String> = found
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .map(|(id, platform, file, updated)| {
                        format!(
                            r#"{{"id":{id},"platform_id":{platform},"name":"{file}","full_path":"r/{file}",
                            "updated_at":"{updated}","path_cover_small":"roms/{id}/c.png","fs_name":"{file}",
                            "files":[{{"id":{},"file_name":"{file}","full_path":"r/{file}","file_size_bytes":3}}]}}"#,
                            id + 1000
                        )
                    })
                    .collect();
                Answer::json(&format!(
                    r#"{{"items":[{}],"total":{}}}"#,
                    page.join(","),
                    found.len()
                ))
            }
            "/api/roms/identifiers" => {
                let ids: Vec<String> = self.roms.iter().map(|r| r.0.to_string()).collect();
                Answer::json(&format!("[{}]", ids.join(",")))
            }
            "/api/users/me" => Answer::json(r#"{"id":4}"#),
            "/api/collections" => Answer::json(
                r#"[{"id":1,"name":"Fav","is_favorite":true,"user_id":4,"rom_ids":[1,2,999]},
                {"id":2,"name":"Shared","user_id":5,"owner_username":"bob","rom_ids":[]}]"#,
            ),
            // (an older RomM reads `media` as the number of a game)
            "/api/roms/media" => {
                self.media_asked += 1;
                let last = self.media.len().saturating_sub(1);
                self.media
                    .get(last.min(self.media_asked - 1))
                    .cloned()
                    .unwrap_or_else(|| Answer::status(422, r#"{"detail":[]}"#))
            }
            path => self
                .playlists
                .iter()
                .find(|(id, _)| path.starts_with(&format!("/api/roms/{id}/content/")))
                .map_or(Answer::status(404, "{}"), |(_, text)| {
                    Answer::ok(text.clone().into_bytes())
                }),
        }
    }
}

struct Bench {
    home: Home,
    server: FakeServer,
    library: Arc<Mutex<Library>>,
    systems: Vec<System>,
    config: Config,
}

impl Bench {
    fn new() -> Self {
        let home = Home::new();
        let library: Arc<Mutex<Library>> = Arc::default();
        let shared = library.clone();
        let server = FakeServer::start(move |r| shared.lock().unwrap().answer(r));
        let system = |name: &str, extensions: &[&str]| System {
            name: name.into(),
            path: home.path(&format!("roms/{name}")),
            extensions: extensions.iter().map(|e| (*e).to_owned()).collect(),
        };
        let systems = vec![system("nes", &[".nes"]), system("psx", &[".chd", ".m3u"])];
        let mut config = Config {
            enabled: true,
            url: server.url.clone(),
            ..Config::default()
        };
        config.credentials.token = "t".into();
        config.credentials.server = server.url.clone();
        Self {
            home,
            server,
            library,
            systems,
            config,
        }
    }

    fn sync(&self, full: bool) -> Result<Summary, Error> {
        self.sync_with(full, &AtomicBool::new(false))
    }

    fn sync_with(&self, full: bool, cancel: &AtomicBool) -> Result<Summary, Error> {
        Sync {
            config: &self.config,
            systems: &self.systems,
            mister: false,
            cancel,
            progress: &|_| {},
            wait: &|| {},
            client: Client::of(&self.config),
        }
        .run(full)
    }

    fn games(&self, system: &str) -> Vec<String> {
        let mut names = Vec::new();
        let _ = snapshot::read(&library_file(&self.config.url, system), |r| {
            if !r.in_playlist {
                names.push(r.file);
            }
        });
        names.sort();
        names
    }
}

#[test]
fn the_library_then_its_changes() {
    let b = Bench::new();
    {
        let mut l = b.library.lock().unwrap();
        for i in 1..=250 {
            l.add(i, 1, &format!("g{i}.nes"), 1);
        }
        l.add(900, 2, "a.chd", 5);
        l.add(901, 2, "a.exe", 5); // not loadable
    }
    let s = b.sync(false).unwrap();
    assert!(s.full && s.failed.is_empty());
    assert_eq!((s.games, s.added, s.updated, s.removed), (251, 251, 0, 0));
    assert!(s.collections_changed);
    assert_eq!(b.games("nes").len(), 250);
    assert_eq!(b.games("psx"), ["a.chd"]);
    let c = collections::read(&b.config.url);
    assert!(c[0].favorite && c[0].mine && !c[1].mine);
    assert_eq!(c[0].games.len(), 2);
    // the platform without a system is never asked for
    assert!(
        !b.server
            .requests()
            .iter()
            .any(|r| r.param("platform_ids") == Some("3"))
    );
    // paged
    let pages = b.server.requests();
    assert_eq!(
        pages
            .iter()
            .filter(|r| r.param("platform_ids") == Some("1"))
            .count(),
        3
    );
    assert_eq!(read_state(&b.config.url).games, 251);

    // one changed, one new, one gone
    {
        let mut l = b.library.lock().unwrap();
        l.add(1, 1, "renamed.nes", 9);
        l.add(300, 1, "new.nes", 9);
        l.roms.retain(|r| r.0 != 2);
    }
    let s = b.sync(false).unwrap();
    assert!(!s.full);
    assert_eq!((s.games, s.added, s.updated, s.removed), (251, 1, 1, 1));
    let games = b.games("nes");
    assert!(games.contains(&"renamed.nes".into()) && games.contains(&"new.nes".into()));
    assert!(!games.contains(&"g1.nes".into()) && !games.contains(&"g2.nes".into()));

    // nothing new: nothing written
    let file = library_file(&b.config.url, "nes");
    let before = std::fs::metadata(&file).unwrap().modified().unwrap();
    let s = b.sync(false).unwrap();
    assert_eq!((s.added, s.updated, s.removed), (0, 0, 0));
    assert_eq!(
        std::fs::metadata(&file).unwrap().modified().unwrap(),
        before
    );
    assert!(b.home.path("").len() > 1);
}

#[test]
fn a_failed_platform_keeps_its_games() {
    let b = Bench::new();
    {
        let mut l = b.library.lock().unwrap();
        l.add(1, 1, "a.nes", 1);
        l.add(2, 2, "b.chd", 1);
    }
    b.sync(false).unwrap();
    b.library.lock().unwrap().broken.push(2);
    b.library.lock().unwrap().add(3, 1, "c.nes", 2);
    let s = b.sync(true).unwrap();
    assert_eq!(s.failed, ["PSX"]);
    assert_eq!((s.games, s.removed), (3, 0));
    assert_eq!(b.games("psx"), ["b.chd"]);
    // the next one reads everything
    b.library.lock().unwrap().broken.clear();
    assert!(b.sync(false).unwrap().full);
    assert!(!b.sync(false).unwrap().full);

    // all of them: an error, nothing lost
    b.library.lock().unwrap().broken.extend([1, 2]);
    assert!(matches!(b.sync(true), Err(Error::Http(500, _))));
    assert_eq!(b.games("psx"), ["b.chd"]);
    assert_eq!(b.games("nes"), ["a.nes", "c.nes"]);
}

#[test]
fn a_cancelled_synchronization_changes_nothing() {
    let b = Bench::new();
    b.library.lock().unwrap().add(1, 1, "a.nes", 1);
    b.sync(false).unwrap();
    b.library.lock().unwrap().add(2, 1, "b.nes", 2);
    let cancel = AtomicBool::new(false);
    let sync = Sync {
        config: &b.config,
        systems: &b.systems,
        mister: false,
        cancel: &cancel,
        progress: &|_| cancel.store(true, Ordering::Relaxed),
        wait: &|| {},
        client: Client::of(&b.config),
    };
    assert_eq!(sync.run(true), Err(Error::Cancelled));
    assert_eq!(b.games("nes"), ["a.nes"]);
    let files = std::fs::read_dir(library_dir(&b.config.url)).unwrap();
    assert_eq!(files.count(), 1);
}

#[test]
fn a_server_that_is_away_or_refuses() {
    let b = Bench::new();
    b.library.lock().unwrap().add(1, 1, "a.nes", 1);
    b.sync(false).unwrap();
    let mut away = Config {
        url: "http://127.0.0.1:1".into(),
        ..b.config.clone()
    };
    let run = |config: &Config| {
        Sync {
            config,
            systems: &b.systems,
            mister: false,
            cancel: &AtomicBool::new(false),
            progress: &|_| {},
            wait: &|| {},
            client: Client::of(config),
        }
        .run(false)
    };
    assert!(matches!(run(&away), Err(Error::Unreachable(_))));
    let refusing = FakeServer::start(|_| Answer::status(401, r#"{"detail":"no"}"#));
    away.url.clone_from(&refusing.url);
    let e = run(&away).unwrap_err();
    assert_eq!(
        e.message(),
        "AUTHORIZATION REJECTED, PAIR THIS DEVICE AGAIN"
    );
    assert_eq!(refusing.requests().len(), 1);
    assert_eq!(b.games("nes"), ["a.nes"]);
}

#[test]
fn a_playlist_of_the_server_is_one_game() {
    let b = Bench::new();
    {
        let mut l = b.library.lock().unwrap();
        l.add(1, 2, "G (Disc 1).chd", 1);
        l.add(2, 2, "G (Disc 2).chd", 1);
        l.add(3, 2, "G.m3u", 1);
        l.add(4, 2, "Broken.m3u", 1);
        l.playlists = vec![
            (3, "#EXTM3U\r\nG (Disc 1).chd\r\ng (disc 2).chd\r\n".into()),
            (4, "missing.chd\n".into()),
        ];
    }
    b.sync(false).unwrap();
    assert_eq!(b.games("psx"), ["G.m3u"]);
    let r = snapshot::find(&library_file(&b.config.url, "psx"), "G.m3u").unwrap();
    assert_eq!((r.kind, r.size, r.parts.len()), (Kind::Loose, 6, 2));
    assert_eq!((r.parts[1].rom_id, r.parts[1].id), (2, 1002));

    // a disc goes away: the other is a game of its own again
    b.library.lock().unwrap().roms.retain(|r| r.0 != 2);
    b.sync(false).unwrap();
    assert_eq!(b.games("psx"), ["G (Disc 1).chd"]);
}

/// A game of the answer to `/api/roms/media`, with its cover or not.
fn listed(id: u32, cover: bool) -> String {
    let media = if cover {
        format!(
            r#"{{"type":"cover_small","source":"romm","size_bytes":{id}5,"format":"png","disc":null,
            "path":"/assets/romm/resources/roms/{id}/c.png","shadowed":false}}"#
        )
    } else {
        String::new()
    };
    format!(r#"{{"rom_id":{id},"total_bytes":0,"media":[{media}]}}"#)
}

impl Bench {
    /// The size and address of the cover of a game of the NES.
    fn cover(&self, file: &str) -> Option<(u64, String)> {
        let r = snapshot::find(&library_file(&self.config.url, "nes"), file).unwrap();
        r.media(0).map(|m| (m.size, m.url.clone()))
    }

    fn media_requests(&self) -> Vec<Request> {
        let all = self.server.requests().into_iter();
        all.filter(|r| r.path == "/api/roms/media").collect()
    }
}

#[test]
fn the_server_says_which_media_it_has() {
    let b = Bench::new();
    {
        let mut l = b.library.lock().unwrap();
        for i in 1..=3 {
            l.add(i, 1, &format!("g{i}.nes"), 1);
        }
        // the first has its cover, the second lost it, the third is not
        // described
        let text = format!(
            r#"{{"items":[{},{},{{"rom_id":3,"media":7}}],"total":3}}"#,
            listed(1, true),
            listed(2, false)
        );
        l.media = vec![Answer::json(&text)];
    }
    b.sync(false).unwrap();
    let at = |id: u32| format!("/assets/romm/resources/roms/{id}/c.png");
    assert_eq!(b.cover("g1.nes"), Some((15, at(1))));
    assert_eq!(b.cover("g2.nes"), None);
    assert_eq!(b.cover("g3.nes"), Some((0, at(3))));
    let asked = b.media_requests();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].query,
        "include_shadowed=true&limit=3&rom_ids=1&rom_ids=2&rom_ids=3"
    );
    assert_eq!(asked[0].header("authorization"), "Bearer t");
}

#[test]
fn an_older_server_is_asked_once_for_its_media() {
    let b = Bench::new();
    {
        let mut l = b.library.lock().unwrap();
        for i in 1..=250 {
            l.add(i, 1, &format!("g{i}.nes"), 1);
        }
        l.add(900, 2, "a.chd", 1);
    }
    b.sync(false).unwrap();
    assert_eq!(b.media_requests().len(), 1);
    assert!(b.cover("g250.nes").is_some_and(|c| c.0 == 0));

    // an update that turns into a full synchronization: once too
    {
        let mut l = b.library.lock().unwrap();
        let count = u32::try_from(MAX_CHANGES).unwrap() + 1;
        for i in 1..=count {
            l.add(i, 1, &format!("g{i}.nes"), 9);
        }
    }
    assert!(b.sync(false).unwrap().full);
    assert_eq!(b.media_requests().len(), 2);
}

#[test]
fn media_lists_that_fail_do_not_stop_the_library() {
    let b = Bench::new();
    {
        let mut l = b.library.lock().unwrap();
        for i in 1..=600 {
            l.add(i, 1, &format!("g{i}.nes"), 1);
        }
        // one failure is not an older server
        let text = format!(r#"{{"items":[{}]}}"#, listed(101, true));
        l.media = vec![
            Answer::status(500, ""),
            Answer::json(&text),
            Answer::json("[1,"),
            Answer::json(r#"{"items":{"rom_id":1}}"#),
        ];
    }
    let s = b.sync(false).unwrap();
    assert_eq!((s.games, s.failed.len()), (600, 0));
    // the 500, the second page, the two malformed ones, then no more
    assert_eq!(b.media_requests().len(), 4);
    assert!(b.cover("g1.nes").is_some_and(|c| c.0 == 0));
    assert!(b.cover("g101.nes").is_some_and(|c| c.0 == 1015));
    assert_eq!(b.cover("g102.nes"), None);
    assert!(b.cover("g600.nes").is_some_and(|c| c.0 == 0));
}
