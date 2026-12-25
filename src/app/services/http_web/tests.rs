use super::*;

use std::cell::Cell;
use std::net::SocketAddr;

use crate::app::personal_home::{Folder, Home, Item, Target, TargetKind};
use crate::app::services::http_api::tests::send;
use crate::app::services::http_server::ClientResponse;
use crate::app::services::{self, ApiConfig};
use crate::app::views::view_controller::test_util::{Env, load_systems, setup, unload_systems};

/// The fakes of `ext`: the calls counted.
pub(super) mod ext {
    use super::*;
    use crate::app::system_data::SystemData;

    thread_local! {
        pub static SAVERS: Cell<u32> = const { Cell::new(0) };
        pub static HOMES: Cell<u32> = const { Cell::new(0) };
        pub static PROGRESS: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
    }

    pub fn start_screen_saver() {
        SAVERS.set(SAVERS.get() + 1);
    }
    pub fn apply_home() {
        HOMES.set(HOMES.get() + 1);
        collection_system_manager::update_systems_list();
    }
    pub fn reload_collections() {
        collection_system_manager::load_enabled_list_from_settings();
        collection_system_manager::update_systems_list();
    }
    pub fn scraper_progress() -> Option<(usize, usize)> {
        PROGRESS.get()
    }
    pub fn may_have_core_variants(system: &SystemData) -> bool {
        !system.is_collection() && system.get_mister_spec().is_some()
    }
}

const GAMELIST: &str = "<gameList>\
<game><path>./b.nes</path><name>Beta &lt;b&gt;</name><genre>Action</genre><players>1-4</players>\
<releasedate>19910423T000000</releasedate><playcount>3</playcount><lastplayed>20260102T030405</lastplayed>\
<lang>en,fr</lang><rating>0.8</rating></game>\
<game><path>./a.nes</path><name>Alpha</name><genre>Puzzle</genre><favorite>true</favorite>\
<releasedate>19850101T000000</releasedate><kidgame>true</kidgame></game>\
<game><path>./h.nes</path><name>Hidden one</name><hidden>true</hidden></game>\
<game><path>./rpg/c.nes</path><name>Élan</name><genre>Action</genre><playcount>9</playcount></game>\
</gameList>";

struct Web {
    env: Env,
    addr: SocketAddr,
}

impl Web {
    fn new(config: ApiConfig) -> Self {
        let env = setup();
        for file in [
            "nes/a.nes",
            "nes/b.nes",
            "nes/h.nes",
            "nes/rpg/c.nes",
            "snes/9d.nes",
        ] {
            env.write(file, "");
        }
        env.write("nes/gamelist.xml", GAMELIST);
        settings::set_bool("ShowHiddenFiles", false);
        settings::set_string("FolderViewMode", "always");
        settings::set_string("CollectionSystemsCustom", "");
        load_systems(&env, &[("nes", ""), ("snes", "")]);
        let addr = services::start_with(config, 0).unwrap();
        Self { env, addr }
    }

    fn get(&self, target: &str) -> ClientResponse {
        send(self.addr, "GET", target, &[], b"")
    }

    fn post(&self, target: &str, body: &str) -> ClientResponse {
        send(self.addr, "POST", target, &[], body.as_bytes())
    }

    fn json(&self, target: &str) -> Document {
        let r = self.get(target);
        assert_eq!(r.status, 200, "{target}: {}", r.text());
        parse(&format!("{{\"r\":{}}}", r.text())).unwrap()
    }

    /// The names of a list, folders in brackets.
    fn names(&self, query: &str) -> Vec<String> {
        let doc = self.json(&format!("/web/games?{query}"));
        let rows = doc.root().get("r").get("rows");
        (0..rows.size())
            .map(|i| {
                let name = rows.at(i).get("name").get_string().into_owned();
                if *rows.at(i).get("isFolder") == Value::True {
                    format!("[{name}]")
                } else {
                    name
                }
            })
            .collect()
    }

    fn id(&self, file: &str) -> String {
        file_id(&format!("{}/{file}", self.env.roms))
    }
}

impl Drop for Web {
    fn drop(&mut self) {
        services::stop();
        WALK.with_borrow(|w| assert!(w.is_none(), "a list is still held"));
        settings::set_bool("ForceKiosk", false);
        settings::set_bool("ForceKid", false);
        settings::set_bool(personal_home::SETTING, false);
        settings::set_string("CollectionSystemsCustom", "");
        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        collection_system_manager::update_systems_list();
        unload_systems();
    }
}

#[test]
fn lists_and_folders() {
    let web = Web::new(ApiConfig::default());
    assert_eq!(web.names("system=nes"), ["[rpg]", "Alpha", "Beta <b>"]);
    let folder = web.id("nes/rpg");
    let doc = web.json(&format!("/web/games?system=nes&folder={folder}"));
    let list = doc.root().get("r");
    assert_eq!(list.get("title").get_string(), "rpg");
    let crumbs = list.get("crumbs");
    assert_eq!(crumbs.size(), 2);
    assert_eq!(crumbs.at(0).get("name").get_string(), "nes full");
    assert_eq!(crumbs.at(1).get("folder").get_string(), folder);
    let row = list.get("rows").at(0);
    assert_eq!(row.get("name").get_string(), "Élan");
    assert_eq!(row.get("id").get_string(), web.id("nes/rpg/c.nes"));
    assert_eq!(row.get("system").get_string(), "nes");
    assert_eq!(*row.get("played"), Value::True);

    // without folders, as on the screen
    settings::set_string("FolderViewMode", "never");
    assert_eq!(web.names("system=nes"), ["Alpha", "Beta <b>", "Élan"]);

    // the whole library
    assert_eq!(web.names(""), ["9d", "Alpha", "Beta <b>", "Élan"]);

    assert_eq!(web.get("/web/games?system=none").status, 404);
    for folder in [
        "zz",
        "../..",
        "00000000000000000000000000000000",
        &web.id("nes/a.nes"),
    ] {
        assert_eq!(
            web.get(&format!("/web/games?system=nes&folder={folder}"))
                .status,
            404
        );
    }
}

/// A system that is also the group of another (`megadrive` and
/// `sega32x`): its own games are found and launched, the other's once.
#[test]
fn a_system_that_is_a_group_keeps_its_games() {
    let web = Web::new(ApiConfig::default());
    unload_systems();
    load_systems(
        &web.env,
        &[
            ("nes", "<group>nes</group>"),
            ("snes", "<group>nes</group>"),
        ],
    );
    let nes = ui_side::find_system("nes").unwrap();
    assert!(nes.is_group_system() && nes.is_game_system());

    assert_eq!(web.names(""), ["9d", "Alpha", "Beta <b>", "Élan"]);
    crate::app::guis::test_util::ext::take_log();
    for (file, name) in [("nes/a.nes", "Alpha"), ("snes/9d.nes", "9d")] {
        let path = format!("{}/{file}", web.env.roms);
        assert_eq!(web.post("/launch", &path).status, 200, "{file}");
        let log = crate::app::guis::test_util::ext::take_log();
        assert_eq!(log, [format!("launch {name}")]);
    }
}

#[test]
fn searches_filters_and_orders() {
    let web = Web::new(ApiConfig::default());
    for (query, names) in [
        ("search=ALP", &["Alpha"][..]),
        ("search=b+%3Cb", &["Beta <b>"]),
        ("search=nothing", &[]),
        ("genre=action", &["Beta <b>", "Élan"]),
        ("genre=Action&search=beta", &["Beta <b>"]),
        ("year=1991", &["Beta <b>"]),
        ("year=1980s", &["Alpha"]),
        ("players=3", &["Beta <b>"]),
        ("players=4%2B", &["Beta <b>"]),
        ("players=5%2B", &[]),
        ("lang=fr", &["Beta <b>"]),
        ("lang=e", &[]),
        ("favorites=1", &["Alpha"]),
        (
            "played=yes&sort=playcount&order=desc",
            &["Élan", "Beta <b>"],
        ),
        (
            "played=yes&sort=lastplayed&order=desc",
            &["Beta <b>", "Élan"],
        ),
        ("played=no", &["9d", "Alpha"]),
        ("system=nes&hidden=1", &["Hidden one"]),
        ("sort=name&offset=1&limit=2", &["Alpha", "Beta <b>"]),
        ("offset=99", &[]),
        ("limit=0", &["9d"]),
        ("offset=-1&limit=x", &["9d", "Alpha", "Beta <b>", "Élan"]),
    ] {
        assert_eq!(web.names(query), names, "{query}");
    }

    let doc = web.json("/web/games?limit=1");
    let list = doc.root().get("r");
    assert_eq!(list.get("page").get("total").get_int(), 4);
    let letters = list.get("letters");
    let letters: Vec<_> = (0..letters.size())
        .map(|i| {
            let l = letters.at(i);
            (
                l.get("letter").get_string().into_owned(),
                l.get("offset").get_int(),
            )
        })
        .collect();
    let expected = [("#", 0), ("A", 1), ("B", 2), ("É", 3)];
    assert_eq!(letters, expected.map(|(l, o)| (l.to_owned(), o)));
    // no letters in another order
    let doc = web.json("/web/games?sort=rating&order=desc");
    assert_eq!(doc.root().get("r").get("letters").size(), 0);

    let doc = web.json("/web/random?genre=puzzle");
    let rows = doc.root().get("r").get("rows");
    assert_eq!(
        (rows.size(), rows.at(0).get("name").get_string().as_ref()),
        (1, "Alpha")
    );
    // never a folder
    for _ in 0..8 {
        let doc = web.json("/web/random?system=nes");
        assert!(!doc.root().get("r").get("rows").at(0).has_member("isFolder"));
    }
    assert_eq!(
        web.get("/web/random?search=nothing").text(),
        "{\"rows\":[]}"
    );

    let doc = web.json("/web/facets?system=nes");
    let facets = doc.root().get("r");
    let genre = facets.get("genre");
    assert_eq!(genre.size(), 2);
    assert_eq!(genre.at(0).get("value").get_string(), "Action");
    assert_eq!(genre.at(0).get("games").get_int(), 2);
    assert_eq!(facets.get("lang").size(), 2);
    assert_eq!(facets.get("year").at(0).get("value").get_string(), "1980s");
    assert_eq!(facets.get("developer").size(), 0);
}

/// More games than one page and than one visit's rows: every one listed
/// once.
#[test]
fn a_large_list_comes_in_pages() {
    let web = Web::new(ApiConfig::default());
    for i in 0..450 {
        web.env.write(&format!("snes/g{i:03}.nes"), "");
    }
    unload_systems();
    load_systems(&web.env, &[("nes", ""), ("snes", "")]);
    let mut all = Vec::new();
    for page in 0..4 {
        all.extend(web.names(&format!(
            "system=snes&limit=1000&offset={}",
            page * MAX_LIMIT
        )));
    }
    assert_eq!(all.len(), 451);
    assert_eq!(
        (all[0].as_str(), all[1].as_str(), all[450].as_str()),
        ("9d", "g000", "g449")
    );
}

#[test]
fn kiosk_and_kid_modes() {
    let web = Web::new(ApiConfig::default());
    let game = format!("\"system\":\"nes\",\"id\":\"{}\"", web.id("nes/b.nes"));
    let entry = |collection: &str, is_in| {
        format!("{{\"collection\":\"{collection}\",{game},\"in\":{is_in}}}")
    };

    settings::set_bool("ForceKiosk", true);
    assert!(web.names("system=nes&hidden=1").is_empty());
    for (route, body) in [
        ("collections", "Mine"),
        ("home", "{}"),
        ("cores", "{}"),
        ("scraper", "{\"systems\":[\"nes\"]}"),
        ("scraper/stop", ""),
    ] {
        assert_eq!(
            web.post(&format!("/web/{route}"), body).status,
            403,
            "{route}"
        );
    }
    assert_eq!(
        web.post("/web/collections/entry", &entry("Mine", true))
            .status,
        403
    );
    assert_eq!(
        web.post("/web/collections/entry", &entry("favorites", true))
            .status,
        200
    );
    assert_eq!(web.names("favorites=1"), ["Alpha", "Beta <b>"]);

    settings::set_bool("ForceKiosk", false);
    settings::set_bool("ForceKid", true);
    // a folder without a game for kids is not listed
    assert_eq!(web.names("system=nes"), ["Alpha"]);
    assert_eq!(web.names(""), ["Alpha"]);
    assert_eq!(
        web.post("/web/collections/entry", &entry("favorites", false))
            .status,
        403
    );
    let state = web.json("/web/state");
    assert_eq!(*state.root().get("r").get("edit"), Value::False);
    assert_eq!(*state.root().get("r").get("favorites"), Value::False);
}

#[test]
fn collections_and_favorites() {
    let web = Web::new(ApiConfig {
        destructive: true,
        ..ApiConfig::default()
    });
    let id = web.id("nes/b.nes");
    let entry = |collection: &str, is_in: &str| {
        format!(
            "{{\"collection\":\"{collection}\",\"system\":\"nes\",\"id\":\"{id}\",\"in\":{is_in}}}"
        )
    };
    let put = |collection: &str, is_in: &str| {
        web.post("/web/collections/entry", &entry(collection, is_in))
            .status
    };
    // asked twice: marked once
    assert_eq!(
        (put("favorites", "true"), put("favorites", "true")),
        (200, 200)
    );
    assert_eq!(web.names("favorites=1"), ["Alpha", "Beta <b>"]);
    assert_eq!(put("favorites", "false"), 200);
    assert_eq!(web.names("favorites=1"), ["Alpha"]);

    // a name that is a path is made plain, inside the collections' folder
    let r = web.post("/web/collections", "../../Mine");
    assert_eq!((r.status, r.text().as_ref()), (200, "{\"name\":\"Mine\"}"));
    let file = collection_system_manager::get_custom_collection_config_path("Mine");
    assert!(std::path::Path::new(&file).exists());
    assert_eq!(web.post("/web/collections", "  ").status, 400);
    assert_eq!(
        web.post("/web/collections", &"a".repeat(MAX_NAME + 1))
            .status,
        400
    );

    assert_eq!(put("Mine", "true"), 200);
    let held = |is_in| format!("[{{\"name\":\"Mine\",\"dynamic\":false,\"in\":{is_in}}}]");
    let asked = format!("/web/collections?system=nes&id={id}");
    assert_eq!(web.get(&asked).text(), held(true));
    assert_eq!(web.names("system=Mine"), ["Beta <b> [NES]"]);
    assert!(std::fs::read_to_string(&file).unwrap().contains("b.nes"));
    assert_eq!(put("Mine", "false"), 200);
    assert_eq!(web.get(&asked).text(), held(false));

    assert_eq!((put("Other", "true"), put("Mine", "\"yes\"")), (404, 400));
    assert_eq!(web.post("/web/collections/entry", "[]").status, 400);
    assert_eq!(web.get("/web/collections?system=nes&id=zz").status, 404);

    // (not a file of that name elsewhere, nor an automatic collection)
    for name in ["../Mine", "favorites", "Other"] {
        assert_eq!(
            web.post("/web/collections/delete", name).status,
            404,
            "{name}"
        );
    }
    assert_eq!(web.post("/web/collections/delete", "Mine").status, 200);
    assert!(!std::path::Path::new(&file).exists());
    assert_eq!(web.get("/web/collections").text(), "[]");
}

#[test]
fn deleting_a_collection_needs_the_opt_in() {
    let web = Web::new(ApiConfig::default());
    assert_eq!(web.post("/web/collections", "Mine").status, 200);
    let r = web.post("/web/collections/delete", "Mine");
    assert_eq!(r.status, 403);
    assert!(r.text().contains("destructive"), "{}", r.text());
    assert_eq!(
        web.get("/web/collections").text(),
        "[{\"name\":\"Mine\",\"dynamic\":false}]"
    );
}

#[test]
fn the_personal_home() {
    let web = Web::new(ApiConfig::default());
    let off = web.json("/web/home");
    assert_eq!(*off.root().get("r").get("enabled"), Value::False);
    assert_eq!(web.post("/web/home", "{}").status, 409);

    settings::set_bool(personal_home::SETTING, true);
    collection_system_manager::update_systems_list();
    let revision = || {
        let home = web.json("/web/home");
        home.root()
            .get("r")
            .get("revision")
            .get_string()
            .into_owned()
    };
    let path = format!("{}/nes/b.nes", web.env.roms);
    let body = |revision: &str, folders: &str, rows: &str| {
        format!("{{\"revision\":\"{revision}\",\"rows\":[{rows}],\"folders\":[{folders}]}}")
    };
    let rows = "{\"system\":\"Mine\"},{\"system\":\"snes\",\"hidden\":true},{\"system\":\"nes\",\"hidden\":false},{\"system\":\"gone\"}";
    let folder = format!(
        "{{\"name\":\"Mine\",\"items\":[{{\"kind\":\"game\",\"system\":\"nes\",\"path\":\"{path}\",\"label\":\"b\"}},\
         {{\"folder\":{{\"name\":\"In\",\"items\":[{{\"kind\":\"system\",\"system\":\"snes\",\"label\":\"s\"}}]}}}}]}}"
    );
    let first = revision();
    assert_eq!(
        web.post("/web/home", &body(&first, &folder, rows)).status,
        200
    );
    assert_eq!(ext::HOMES.replace(0), 1);
    let saved = personal_home::home();
    let target = |kind, system: &str, path: &str, label: &str| {
        Item::Target(Target {
            kind,
            system: system.to_owned(),
            path: path.to_owned(),
            label: label.to_owned(),
        })
    };
    let expected = Home {
        rows: vec![
            personal_home::Row {
                system: "Mine".to_owned(),
                hidden: false,
            },
            personal_home::Row {
                system: "snes".to_owned(),
                hidden: true,
            },
            personal_home::Row {
                system: "nes".to_owned(),
                hidden: false,
            },
        ],
        folders: vec![Folder {
            name: "Mine".to_owned(),
            items: vec![
                target(TargetKind::Game, "nes", &path, "b"),
                Item::Folder(Folder {
                    name: "In".to_owned(),
                    items: vec![target(TargetKind::System, "snes", "", "s")],
                }),
            ],
        }],
    };
    assert_eq!(saved, expected);

    // shown as a list; its shortcuts open what they name
    assert_eq!(web.names("system=Mine"), ["Beta <b> [NES]", "[In]"]);
    let inner = web.json("/web/games?system=Mine");
    let id = inner
        .root()
        .get("r")
        .get("rows")
        .at(1)
        .get("id")
        .get_string()
        .into_owned();
    let inner = web.json(&format!("/web/games?system=Mine&folder={id}"));
    let row = inner.root().get("r").get("rows").at(0);
    assert_eq!(row.get("opens").get_string(), "snes");

    // changed since it was read: nothing is overwritten
    assert_eq!(web.post("/web/home", &body(&first, "", rows)).status, 409);
    let deep = "{\"name\":\"1\",\"items\":[{\"folder\":{\"name\":\"2\",\"items\":[{\"folder\":{\"name\":\"3\",\"items\":[{\"folder\":{\"name\":\"4\"}}]}}]}}]}";
    for (folders, rows) in [
        (deep, rows),
        ("{\"name\":\"a/b\"}", rows),
        ("{\"name\":\"..\"}", rows),
        ("{\"name\":\"\"}", rows),
        ("{\"name\":\"snes\"}", rows),
        ("{\"name\":\"A\"},{\"name\":\"A\"}", rows),
        ("{\"name\":\"A\",\"items\":[{\"kind\":\"file\"}]}", rows),
        // nothing would be shown
        ("", "{\"system\":\"nes\",\"hidden\":true}"),
    ] {
        let r = web.post("/web/home", &body(&revision(), folders, rows));
        assert_eq!(r.status, 400, "{folders} {rows}: {}", r.text());
    }
    assert_eq!(personal_home::home(), expected);
    let _ = std::fs::remove_file(personal_home::path());
}

#[test]
fn the_scraper() {
    let web = Web::new(ApiConfig::default());
    ext::PROGRESS.set(Some((2, 5)));
    let state = web.json("/web/state");
    let state = state.root().get("r");
    assert_eq!(
        (
            state.get("scraped").get_int(),
            state.get("toScrape").get_int()
        ),
        (2, 5)
    );
    ext::PROGRESS.set(None);
    assert!(!web.json("/web/state").root().get("r").has_member("scraped"));

    for (body, status) in [
        ("{\"systems\":[\"none\"]}", 404),
        ("{\"systems\":[]}", 404),
        ("{}", 404),
        ("{\"system\":\"nes\",\"id\":\"zz\"}", 404),
        ("nope", 400),
    ] {
        assert_eq!(web.post("/web/scraper", body).status, status, "{body}");
    }
    settings::set_string("Scraper", "no such scraper");
    let r = web.post("/web/scraper", "{\"systems\":[\"nes\"]}");
    settings::set_string("Scraper", "ScreenScraper");
    assert_eq!(r.status, 409);
    assert!(TO_SCRAPE.with_borrow(Vec::is_empty));
}

#[test]
fn the_other_routes_and_limits() {
    let web = Web::new(ApiConfig::default());
    assert_eq!(web.post("/web/screensaver", "").status, 200);
    assert_eq!(ext::SAVERS.replace(0), 1);
    let r = web.post("/web/logout", "");
    let cookie = r.header("set-cookie").unwrap_or_default();
    assert!(
        cookie.starts_with("esapitoken=;") && cookie.contains("Max-Age=0"),
        "{cookie}"
    );
    // no core to choose off a MiSTer
    assert_eq!(
        web.get("/web/cores?system=nes").text(),
        "{\"current\":\"\",\"choices\":[]}"
    );
    assert_eq!(
        web.post("/web/cores", "{\"system\":\"nes\",\"core\":\"x\"}")
            .status,
        404
    );
    assert_eq!(web.get("/web/cores?system=none").status, 404);

    // a GET (a link, a picture) changes nothing
    for route in [
        "screensaver",
        "scraper",
        "scraper/stop",
        "logout",
        "collections/delete",
        "collections/entry",
    ] {
        assert_eq!(web.get(&format!("/web/{route}")).status, 404, "{route}");
    }
    assert_eq!(web.get("/web").status, 404);
    assert_eq!(web.get("/web/../../etc/passwd").status, 404);
    // too large, missing
    for (route, max) in [
        ("collections", MAX_BODY),
        ("scraper", MAX_BODY),
        ("home", MAX_HOME_BODY),
    ] {
        let route = format!("/web/{route}");
        assert_eq!(
            web.post(&route, &"a".repeat(max + 1)).status,
            413,
            "{route}"
        );
        assert_eq!(web.post(&route, "").status, 400, "{route}");
    }
    // another site's page
    let foreign = send(
        web.addr,
        "POST",
        "/web/screensaver",
        &["Origin: http://evil.example"],
        b"",
    );
    assert_eq!((foreign.status, ext::SAVERS.get()), (403, 0));

    let r = web.get("/index.html");
    assert!(
        r.header("content-security-policy")
            .is_some_and(|p| p.contains("default-src 'self'"))
    );
    let r = web.get("/app.js");
    assert_eq!(
        (r.status, r.header("content-type")),
        (200, Some("application/javascript"))
    );
}
