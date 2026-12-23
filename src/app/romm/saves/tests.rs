use std::sync::Arc;

use super::super::snapshot::{Record, SnapshotWriter};
use super::super::sync;
use super::super::testing::{Answer, FakeServer, Home, Request as Asked};
use super::*;
use crate::app::save_states::config::SaveStateConfig;
use crate::app::scrapers::rapid_json::Document;

/// A server that keeps saves: its snapshots, the last one current.
#[derive(Default)]
pub(crate) struct Store {
    snapshots: Vec<String>,
    /// What each file is asked at: `/raw/<n>`.
    files: Vec<Vec<u8>>,
    /// Names of the parts received, by request.
    parts: Vec<Vec<String>>,
    pub(crate) manifests: Vec<String>,
}

fn md5(data: &[u8]) -> String {
    format!("{:x}", md5::compute(data))
}

impl Store {
    pub(crate) fn add(&mut self, device: &str, save: Option<&[u8]>, states: &[(&str, &[u8])]) {
        let mut file = |data: &[u8]| {
            self.files.push(data.to_vec());
            format!(
                r#"{{"content_hash":"{}","download_path":"/raw/{}","file_name":"Zelda (Other).srm","shape":"SINGLE"}}"#,
                md5(data),
                self.files.len() - 1
            )
        };
        let save = save.map_or("null".to_owned(), &mut file);
        let states: Vec<String> = states
            .iter()
            .map(|(slot, data)| format!(r#""{slot}":{}"#, file(data)))
            .collect();
        let id = self.snapshots.len() + 1;
        self.snapshots.push(format!(
            r#"{{"id":{id},"created_at":"2026-10-01T10:00:00Z","device":{{"name":"{device}"}},"is_hardcore":false,"save":{save},"states":{{"snes9x":{{{}}}}}}}"#,
            states.join(",")
        ));
    }

    fn answer(&mut self, r: &Asked) -> Answer {
        if let Some(n) = r.path.strip_prefix("/raw/") {
            return Answer::ok(self.files[n.parse::<usize>().unwrap()].clone());
        }
        if let Some(n) = r.path.strip_prefix("/api/snapshots/") {
            return Answer::json(&self.snapshots[n.parse::<usize>().unwrap() - 1]);
        }
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", "/api/channels") => {
                assert_eq!(r.param("rom_file_id"), Some("70"));
                let current = self.snapshots.last().map_or("null", |s| s);
                Answer::json(&format!(
                    r#"[{{"id":"other","label":"default","is_own":false,"current":null}},
                    {{"id":"c1","label":"default","is_own":true,"current":{current}}}]"#
                ))
            }
            ("POST", "/api/channels") => Answer::json(r#"{"id":"c2"}"#),
            ("POST", "/api/snapshots") => self.receive(r),
            _ => Answer::status(404, r#"{"detail":"Not Found"}"#),
        }
    }

    fn receive(&mut self, r: &Asked) -> Answer {
        let body = r.text();
        let names = body
            .split("form-data; name=\"")
            .skip(1)
            .map(|p| p.split('"').next().unwrap().to_owned())
            .collect();
        self.parts.push(names);
        let manifest = body
            .split("name=\"manifest\"\r\n\r\n")
            .nth(1)
            .and_then(|m| m.split("\r\n").next())
            .unwrap()
            .to_owned();
        let doc = Document::parse(manifest.as_bytes());
        self.manifests.push(manifest);
        let count = self.snapshots.len();
        let id = count + 1;
        let own = doc.root().text("channel_id") == "c2";
        if !own && doc.root().integer("expected_current_id", 0) != i64::try_from(count).unwrap() {
            return Answer::status(
                409,
                &format!(
                    r#"{{"current":{},"branch":{{"id":{id}}}}}"#,
                    self.snapshots[count - 1]
                ),
            );
        }
        let save = doc.root().get("save").text("hash");
        self.snapshots.push(format!(
            r#"{{"id":{id},"save":{{"content_hash":"{save}"}},"states":{{}}}}"#
        ));
        Answer::json(&format!(r#"{{"id":{id}}}"#))
    }
}

pub(crate) struct World {
    home: Home,
    pub(crate) store: Arc<Mutex<Store>>,
    server: FakeServer,
}

impl World {
    pub(crate) fn new() -> Self {
        let home = Home::batocera();
        let store: Arc<Mutex<Store>> = Arc::default();
        let shared = store.clone();
        let server = FakeServer::start(move |r| shared.lock().unwrap().answer(r));
        let world = Self {
            home,
            store,
            server,
        };
        World::pair(&world.server.url);
        world
    }

    pub(crate) fn pair(url: &str) {
        for (key, value) in [
            (config::ENABLED, "1"),
            (config::URL, url),
            (config::SYNC_SAVES, "1"),
        ] {
            system_conf::set(key, value);
        }
        config::save_credentials(&config::Credentials {
            token: "t".into(),
            server: url.into(),
            ..Default::default()
        });
        let mut w = SnapshotWriter::create(&sync::library_file(url, "snes")).unwrap();
        w.push(&Record {
            file: "Zelda.sfc".into(),
            rom_id: 7,
            file_id: 70,
            ..Record::default()
        })
        .unwrap();
        w.finish().unwrap();
    }

    pub(crate) fn job(&self) -> Job {
        let folder = self.home.path("roms/snes");
        let path = format!("{folder}/Zelda.sfc");
        let mut states = SaveStateConfig::retroarch();
        states.directory = self.home.path("saves/snes");
        Job {
            key: Key::for_test("snes", &path, &folder),
            name: "Zelda".into(),
            layout: Layout::new(
                "snes",
                &path,
                "libretro",
                "snes9x",
                &self.home.path("saves"),
                Some(states),
            )
            .unwrap(),
            hardcore: false,
        }
    }

    pub(crate) fn write(&self, name: &str, data: &str) {
        self.home
            .write(&format!("saves/snes/{name}"), data.as_bytes());
    }

    pub(crate) fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.home.path(&format!("saves/snes/{name}"))).ok()
    }

    fn backups() -> usize {
        let dir = format!("{}/save-backups/snes/Zelda", config::config_dir());
        std::fs::read_dir(dir).map_or(0, Iterator::count)
    }

    pub(crate) fn entry(&self) -> Entry {
        ledger::get(&Config::load().url, self.job().key.path())
    }
}

#[test]
fn the_decisions() {
    let entry = |held, print: &str| Entry {
        held,
        held_print: print.into(),
        ..Entry::default()
    };
    let none = entry(0, "");
    let two = entry(2, "a");
    for (entry, current, server, local, expected) in [
        (&none, 0, "", None, Action::Nothing),
        (&none, 0, "", Some("a"), Action::Send),
        (&none, 3, "b", None, Action::Receive),
        (&none, 3, "b", Some("b"), Action::Adopt),
        (&none, 3, "b", Some("a"), Action::Conflict),
        (&two, 2, "a", Some("a"), Action::Nothing),
        (&two, 2, "a", Some("c"), Action::Send),
        // deleted here: filled again
        (&two, 2, "a", None, Action::Receive),
        (&two, 3, "b", Some("a"), Action::Receive),
        (&two, 3, "b", Some("c"), Action::Conflict),
        (&two, 3, "b", Some("b"), Action::Adopt),
    ] {
        assert_eq!(
            decide(entry, current, server, local),
            expected,
            "{} {current} {local:?}",
            entry.held
        );
    }
    let kept = Entry {
        by_choice: true,
        ..two
    };
    assert_eq!(decide(&kept, 3, "b", Some("a")), Action::Nothing);
    assert_eq!(decide(&kept, 3, "b", Some("c")), Action::Send);
}

#[test]
fn a_save_goes_to_the_server_and_comes_back() {
    let w = World::new();
    w.write("Zelda.srm", "one");
    w.write("Zelda.state1", "state");
    w.write("Zelda.state1.png", "shot");
    w.write("Zelda II.srm", "another game");
    let job = w.job();
    after_game(&job);
    {
        let store = w.store.lock().unwrap();
        assert_eq!(
            store.parts,
            [[
                "manifest",
                "save",
                "state:snes9x:1",
                "state:snes9x:1:screenshot"
            ]]
        );
        let m = &store.manifests[0];
        assert!(
            m.starts_with(r#"{"rom_file_id":70,"channel_id":"c1","expected_current_id":null,"#)
        );
        assert!(m.contains(&format!(
            r#""save":{{"hash":"{}","shape":"SINGLE","format":"native"}},"states":{{"snes9x":{{"1":"{}"}}}}"#,
            md5(b"one"),
            md5(b"state")
        )));
    }
    let entry = w.entry();
    assert_eq!((entry.held, entry.dirty, entry.launched), (1, false, false));

    // nothing changed: nothing sent
    after_game(&job);
    assert_eq!(w.store.lock().unwrap().parts.len(), 1);

    // another device played
    w.store
        .lock()
        .unwrap()
        .add("Deck", Some(b"two"), &[("auto", b"auto2")]);
    assert_eq!(before_launch(&job), Check::Ready);
    assert_eq!(w.read("Zelda.srm").as_deref(), Some("two"));
    assert_eq!(w.read("Zelda.state.auto").as_deref(), Some("auto2"));
    assert_eq!(w.read("Zelda.state1"), None);
    assert_eq!(w.read("Zelda.state1.png"), None);
    assert_eq!(w.read("Zelda II.srm").as_deref(), Some("another game"));
    assert_eq!(World::backups(), 1);
    let entry = w.entry();
    assert_eq!((entry.held, entry.launched), (2, true));
    assert_eq!(entry.held_device, "Deck");

    // the game replaces the automatic state without having read it
    assert_eq!(replaced_auto(&job), None);
    w.write("Zelda.state.auto", "mine");
    assert_eq!(replaced_auto(&job).as_deref(), Some("Deck"));
    restore_auto_then_send(&job);
    assert_eq!(w.read("Zelda.state.auto").as_deref(), Some("auto2"));
}

#[test]
fn both_changed() {
    let w = World::new();
    w.write("Zelda.srm", "mine");
    w.store.lock().unwrap().add("Deck", Some(b"theirs"), &[]);
    let job = w.job();
    let Check::Conflict(conflict, date) = before_launch(&job) else {
        panic!("no conflict");
    };
    assert_eq!((conflict.device.as_str(), conflict.current), ("Deck", 1));
    assert!(!date.is_empty());
    // asked again until settled, without the server
    assert!(matches!(before_launch(&job), Check::Conflict(..)));
    assert_eq!(w.read("Zelda.srm").as_deref(), Some("mine"));

    resolve(&job, Choice::Server).unwrap();
    assert_eq!(w.read("Zelda.srm").as_deref(), Some("theirs"));
    assert_eq!(World::backups(), 1);
    assert_eq!(before_launch(&job), Check::Ready);

    // played here from an old one: the server keeps both
    w.write("Zelda.srm", "mine again");
    w.store.lock().unwrap().add("Deck", Some(b"newer"), &[]);
    after_game(&job);
    assert!(w.entry().conflict.is_some_and(|c| c.after_play));
    resolve(&job, Choice::Local).unwrap();
    assert_eq!(w.read("Zelda.srm").as_deref(), Some("mine again"));
    assert!(w.entry().conflict.is_none());

    w.write("Zelda.srm", "third");
    w.store.lock().unwrap().add("Deck", Some(b"fourth"), &[]);
    assert!(matches!(before_launch(&job), Check::Conflict(..)));
    resolve(&job, Choice::Both).unwrap();
    let entry = w.entry();
    assert_eq!(entry.channel, "c2");
    assert_ne!(entry.label, ledger::DEFAULT_CHANNEL);
}

#[test]
fn a_server_that_is_away_or_too_old() {
    let w = World::new();
    w.write("Zelda.srm", "one");
    let away = FakeServer::start(|_| Answer::status(503, ""));
    World::pair(&away.url);
    let job = w.job();
    assert_eq!(before_launch(&job), Check::Offline);
    after_game(&job);
    assert!(w.entry().dirty);
    assert_eq!(ledger::waiting(&away.url), [job.key.path()]);

    let old = FakeServer::start(|_| Answer::status(404, r#"{"detail":"Not Found"}"#));
    World::pair(&old.url);
    assert_eq!(before_launch(&job), Check::Ready);
    after_game(&job);
    assert!(ledger::waiting(&old.url).is_empty());

    let refusing = FakeServer::start(|_| Answer::status(401, ""));
    World::pair(&refusing.url);
    assert!(matches!(before_launch(&job), Check::Failed(_)));
    assert_eq!(w.read("Zelda.srm").as_deref(), Some("one"));
}

#[test]
fn a_damaged_answer_replaces_nothing() {
    let w = World::new();
    w.write("Zelda.srm", "one");
    let job = w.job();
    after_game(&job);
    {
        let mut store = w.store.lock().unwrap();
        store.add("Deck", Some(b"two"), &[("1", b"state")]);
        // the state is not what was announced
        let last = store.files.len() - 1;
        store.files[last] = b"other".to_vec();
    }
    assert!(matches!(before_launch(&job), Check::Failed(_)));
    assert_eq!(w.read("Zelda.srm").as_deref(), Some("one"));
    assert_eq!(w.read("Zelda.state1"), None);
    assert_eq!(w.entry().held, 1);
    let left = std::fs::read_dir(w.home.path("saves/snes"))
        .unwrap()
        .count();
    assert_eq!(left, 1, "a part was left");
}

#[test]
fn five_backups_are_kept_whatever_the_clock_says() {
    let w = World::new();
    w.write("Zelda.srm", "x");
    let job = w.job();
    let root = format!("{}/save-backups/snes/Zelda", config::config_dir());
    for n in 0..8 {
        // (dates far ahead: this clock is behind)
        std::fs::create_dir_all(format!("{root}/2999010{n}-000000")).unwrap();
    }
    let session = Session::new(&job).unwrap();
    session.back_up(&Local::read(&job.layout).unwrap()).unwrap();
    let mut names: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names.len(), BACKUPS);
    assert!(!names[0].starts_with("2999"));
    let copy = format!("{root}/{}/save/Zelda.srm", names[0]);
    assert_eq!(std::fs::read(copy).unwrap(), b"x");
}

#[test]
fn the_ledger_is_batoceras() {
    let _home = Home::batocera();
    let url = "http://nas";
    let mut entry = Entry {
        held: 4,
        held_print: "p".into(),
        conflict: Some(Conflict {
            current: 9,
            device: "Deck \"1\"".into(),
            ..Conflict::default()
        }),
        ..Entry::default()
    };
    ledger::put(url, "/roms/a \"b\".sfc", &entry);
    entry.held = 5;
    ledger::put(url, "/roms/c.sfc", &entry);
    assert_eq!(ledger::get(url, "/roms/a \"b\".sfc").held, 4);
    assert_eq!(ledger::get(url, "/roms/c.sfc"), entry);
    assert_eq!(ledger::get(url, "/roms/none"), Entry::default());
}

#[test]
fn folders_are_sent_as_archives() {
    let home = Home::batocera();
    let layout = |stem: &str| {
        Layout::new(
            "mame",
            &format!("/roms/mame/{stem}.zip"),
            "mame",
            "",
            &home.path("saves"),
            None,
        )
        .unwrap()
    };
    home.write("saves/mame/nvram/sf2/eeprom", b"e");
    home.write("saves/mame/nvram/sf2/sub/x", b"x");
    home.write("saves/mame/nvram/sf2/y.tmp", b"no");
    home.write("saves/mame/plugins/hiscore/sf2.hi", b"99");
    let local = Local::read(&layout("sf2")).unwrap();
    let names: Vec<&str> = local.files.iter().map(|f| &f.0[..]).collect();
    assert_eq!(names, ["eeprom", "hiscore/sf2.hi", "sub/x"]);
    assert_eq!(local.shape, "FOLDER");

    // the archive has the hash announced, and unpacks to the same save
    let part = home.path("saves/part");
    std::fs::write(&part, local.pack().unwrap()).unwrap();
    assert_eq!(layout::content_hash(Path::new(&part)).unwrap(), local.hash);
    let expected = [
        format!("eeprom:{}", md5(b"e")),
        format!("hiscore/sf2.hi:{}", md5(b"99")),
        format!("sub/x:{}", md5(b"x")),
    ];
    assert_eq!(local.hash, md5(expected.join("\n").as_bytes()));
    std::fs::remove_dir_all(home.path("saves/mame")).unwrap();
    let place = layout("sf2").save.unwrap();
    layout::place_save(&place, Path::new(&part), "FOLDER", "sf2.zip").unwrap();
    assert_eq!(Local::read(&layout("sf2")).unwrap().hash, local.hash);
}

#[test]
fn a_hostile_archive_stays_in_its_folder() {
    use crate::core::utils::zip::test_zip::entries;
    let home = Home::batocera();
    let layout = Layout::new("mame", "/r/a.zip", "mame", "", &home.path("saves"), None).unwrap();
    let place = layout.save.unwrap();
    let part = home.write(
        "saves/mame/nvram/part",
        &entries(&[("../../../evil", b"1", true), ("/etc/evil", b"2", false)]),
    );
    layout::place_save(&place, Path::new(&part), "FOLDER", "").unwrap();
    assert!(!Path::new(&home.path("evil")).exists());
    let root = home.path("saves/mame/nvram/a");
    assert!(Path::new(&format!("{root}/evil")).exists());
    assert!(Path::new(&format!("{root}/etc/evil")).exists());
}
