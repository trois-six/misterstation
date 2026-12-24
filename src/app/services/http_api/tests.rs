use super::*;

use std::net::SocketAddr;

use crate::app::guis::test_util::{self, Fixture};
use crate::app::scrapers::rapid_json::Document;
use crate::app::services::http_server::{self, ClientResponse};
use crate::app::system_data::SystemDataRef;
use crate::core::{platform, window};

#[test]
fn the_destructive_refusal_names_the_menu_of_the_switch() {
    let _lock = crate::core::test_lock::lock();
    assert!(forbidden_destructive_text().ends_with("(OTHER SETTINGS)"));
    // Batocera's menu has no OTHER SETTINGS
    crate::core::installation::set_batocera_for_test(true);
    assert!(
        forbidden_destructive_text().ends_with("(SYSTEM SETTINGS > FRONTEND DEVELOPER OPTIONS)")
    );
}

/// The fakes of `ext`: calls logged in the shared GUI test log.
pub(super) mod ext {
    use crate::app::file_data::{FileChangeType, FileDataRef};
    use crate::app::guis::test_util::ext::log;

    pub fn launch(game: &FileDataRef) {
        log(format!("launch {}", game.get_name()));
    }
    pub fn on_file_changed(file: &FileDataRef, change: FileChangeType) {
        log(format!("changed {} {change:?}", file.get_name()));
    }
    pub fn refresh_collection_systems(file: &FileDataRef) {
        log(format!("refresh {}", file.get_name()));
    }
    pub fn update_game_lists() {
        log("update game lists".to_owned());
    }
    pub fn delete_game(file: &FileDataRef) {
        log(format!("delete {}", file.get_name()));
    }
    pub fn open_quit_menu() {
        log("quit menu".to_owned());
    }
    pub fn confirm_switch_screen() {
        log("switch screen".to_owned());
    }
    pub fn storage_event(line: &str) {
        log(format!("storage {line}"));
    }
}

fn request_with(remote: &str, headers: &[(&str, &str)], query: &str) -> Request {
    let mut req = http_server::parse_head(
        format!(
            "GET /systems?{query} HTTP/1.1\r\n{}\r\n",
            headers
                .iter()
                .map(|(n, v)| format!("{n}: {v}\r\n"))
                .collect::<String>()
        )
        .as_bytes(),
    )
    .unwrap();
    req.remote = Some(remote.parse().unwrap());
    req
}

#[test]
fn access_rules() {
    let local = ApiConfig::default();
    let public = ApiConfig {
        public: true,
        token: "abcd-efgh".to_owned(),
        destructive: false,
        local_destructive: false,
    };
    let lan = "192.168.1.20:4000";

    assert_eq!(
        authorize(&request_with("127.0.0.1:1", &[], ""), &local),
        Access::Local
    );
    assert_eq!(
        authorize(&request_with("127.0.0.1:1", &[], ""), &public),
        Access::Local
    );
    assert_eq!(
        authorize(&request_with(lan, &[], ""), &local),
        Access::Denied(403, "403 - Forbidden")
    );
    // public access without a token stays closed
    let no_token = ApiConfig {
        token: String::new(),
        ..public.clone()
    };
    assert!(matches!(
        authorize(&request_with(lan, &[], ""), &no_token),
        Access::Denied(403, _)
    ));
    assert!(matches!(
        authorize(&request_with(lan, &[], ""), &public),
        Access::Denied(401, _)
    ));
    assert_eq!(
        authorize(
            &request_with(lan, &[("Authorization", "Bearer abcd-efgh")], ""),
            &public
        ),
        Access::Token
    );
    assert!(matches!(
        authorize(
            &request_with(lan, &[("Authorization", "Bearer abcd-efgX")], ""),
            &public
        ),
        Access::Denied(401, _)
    ));
    assert_eq!(
        authorize(
            &request_with(lan, &[("Cookie", "a=b; esapitoken=abcd-efgh")], ""),
            &public
        ),
        Access::Token
    );
    assert_eq!(
        authorize(&request_with(lan, &[], "token=abcd-efgh"), &public),
        Access::QueryToken
    );
    assert!(matches!(
        authorize(&request_with(lan, &[], "token=abcd"), &public),
        Access::Denied(401, _)
    ));
}

/// The wait after a wrong token: its whole length, or until the server
/// stops.
#[test]
fn waiting_after_a_wrong_token() {
    let stop = AtomicBool::new(false);
    let start = Instant::now();
    wait_unless_stopping(&stop, Duration::from_millis(120));
    assert!(start.elapsed() >= Duration::from_millis(120));
    stop.store(true, Ordering::Release);
    let start = Instant::now();
    wait_unless_stopping(&stop, Duration::from_secs(60));
    assert!(start.elapsed() < crate::test_support::WAIT);
    assert_eq!(WRONG_TOKEN_DELAY, Duration::from_secs(1));
}

#[test]
fn origins_and_hosts() {
    let req = |h: &[(&str, &str)]| request_with("127.0.0.1:1", h, "");
    assert!(!is_cross_origin(&req(&[("Host", "localhost:1234")])));
    assert!(!is_cross_origin(&req(&[
        ("Host", "mister:1234"),
        ("Origin", "http://mister:1234")
    ])));
    assert!(is_cross_origin(&req(&[
        ("Host", "localhost:1234"),
        ("Origin", "http://evil.example")
    ])));
    assert!(is_cross_origin(&req(&[
        ("Host", "localhost:1234"),
        ("Origin", "null")
    ])));
    // no Origin (an <img> of another site's page): the fetch metadata and
    // the referrer
    for (headers, cross) in [
        (&[("Sec-Fetch-Site", "cross-site")][..], true),
        (&[("Sec-Fetch-Site", "same-site")][..], true),
        (&[("Sec-Fetch-Site", "same-origin")][..], false),
        (&[("Sec-Fetch-Site", "none")][..], false),
        (&[("Referer", "https://evil.example/page?x=1")][..], true),
        (
            &[("Referer", "http://localhost:1234/index.html")][..],
            false,
        ),
        (&[("Referer", "http://LOCALHOST:1234")][..], false),
        (&[("Referer", "http://localhost:8080/")][..], true),
    ] {
        let mut h = vec![("Host", "localhost:1234")];
        h.extend_from_slice(headers);
        assert_eq!(is_cross_origin(&req(&h)), cross, "{headers:?}");
    }

    for (host, local) in [
        (None, true),
        (Some("localhost:1234"), true),
        (Some("LOCALHOST"), true),
        (Some("127.0.0.1:1234"), true),
        (Some("[::1]:1234"), true),
        (Some("evil.example:1234"), false),
        (Some("192.168.1.2:1234"), false),
    ] {
        assert_eq!(is_local_host(host), local, "{host:?}");
    }
}

#[test]
fn small_helpers() {
    assert_eq!(mime_type("a/b.PNG"), "image/png");
    assert_eq!(mime_type("x.jpg"), "image/jpeg");
    assert_eq!(mime_type("x.mp4"), "video/mp4");
    assert_eq!(mime_type("x"), "text/plain");

    assert!(is_safe_relative("services/index.html"));
    for bad in ["", "../x", "a/../b", "a//b", "./a", "a\\b", "a/"] {
        assert!(!is_safe_relative(bad), "{bad}");
    }

    let id = file_id("/roms/nes/Zelda.nes");
    assert_eq!(id.len(), 32);
    assert_eq!(
        parse_id(&id).unwrap(),
        md5::compute("/roms/nes/Zelda.nes").0
    );
    assert_eq!(parse_id("zz"), None);
    assert_eq!(parse_id(&"g".repeat(32)), None);

    use ui_side::{media_accepts, media_extension};
    assert_eq!(media_extension("image/jpeg").as_deref(), Some(".jpg"));
    assert_eq!(
        media_extension("image/png; charset=x").as_deref(),
        Some(".png")
    );
    assert_eq!(media_extension("image/svg+xml").as_deref(), Some(".svg"));
    assert_eq!(media_extension("video/quicktime").as_deref(), Some(".mov"));
    assert_eq!(media_extension("application/pdf").as_deref(), Some(".pdf"));
    assert_eq!(media_extension("text/plain"), None);
    assert!(media_accepts("image", ".png"));
    assert!(!media_accepts("image", ".pdf"));
    assert!(media_accepts("video", ".mkv"));
    assert!(!media_accepts("video", ".mov"));
    assert!(media_accepts("manual", ".cbz"));
    assert!(media_accepts("map", ".pdf"));
}

// Through the server ----------------------------------------------------------------

/// Runs `client` on another thread while this one plays the UI thread.
fn run<T: Send + 'static>(
    addr: SocketAddr,
    client: impl FnOnce(SocketAddr) -> T + Send + 'static,
) -> T {
    let handle = std::thread::spawn(move || client(addr));
    while !handle.is_finished() {
        pump();
        std::thread::sleep(Duration::from_millis(1));
    }
    pump();
    handle.join().unwrap()
}

/// One request to the server at `addr`.
pub(in crate::app::services) fn send(
    addr: SocketAddr,
    method: &str,
    target: &str,
    headers: &[&str],
    body: &[u8],
) -> ClientResponse {
    let (method, target) = (method.to_owned(), target.to_owned());
    let headers: Vec<String> = headers.iter().map(|h| (*h).to_owned()).collect();
    let body = body.to_vec();
    run(addr, move |addr| {
        let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
        http_server::request(
            addr,
            &method,
            &target,
            &headers,
            &body,
            http_server::Limits {
                connect: Duration::from_secs(2),
                io: Duration::from_secs(20),
                max_body: 16 << 20,
            },
        )
        .unwrap()
    })
}

struct Api {
    fx: Fixture,
    nes: SystemDataRef,
    addr: SocketAddr,
}

impl Api {
    fn start(config: ApiConfig) -> Self {
        let fx = Fixture::new();
        let nes = fx.system("nes", &[], &["Zelda.nes", "Contra.nes", "sub/Metroid.nes"]);
        crate::app::system_data::with_system_vector(|v| v.push(nes.clone()));
        let addr = crate::app::services::start_with(config, 0).unwrap();
        Self { fx, nes, addr }
    }

    fn path(&self, name: &str) -> String {
        format!("{}/nes/{name}", self.fx.roms)
    }

    fn id(&self, name: &str) -> String {
        file_id(&self.path(name))
    }

    fn send(&self, method: &str, target: &str, headers: &[&str], body: &[u8]) -> ClientResponse {
        send(self.addr, method, target, headers, body)
    }

    fn get(&self, target: &str) -> ClientResponse {
        self.send("GET", target, &[], b"")
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        crate::app::services::stop();
    }
}

/// What the main loop does with posted work.
fn pump() {
    if let Some(mut posted) = window::take_posted() {
        window::process_posted_functions(&mut posted);
        for (message, _) in posted.messages.drain(..) {
            test_util::ext::log(format!("toast {message}"));
        }
    }
    window::flush_deferred();
}

fn parse(r: &ClientResponse) -> Document {
    let doc = Document::parse(&r.body);
    assert!(!doc.has_parse_error(), "{}", r.text());
    doc
}

#[test]
fn reading_the_library() {
    let api = Api::start(ApiConfig::default());

    let r = api.get("/caps");
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("application/json"));
    let caps = parse(&r);
    assert_eq!(
        caps.root().get("Version").get_string(),
        PROGRAM_VERSION_STRING
    );
    assert!(matches!(
        caps.root().get("GameSelectedOnLaunch"),
        crate::app::scrapers::rapid_json::Value::True
    ));

    let r = api.get("/systems");
    let systems = parse(&r);
    assert_eq!(systems.root().size(), 1);
    let nes = systems.root().at(0);
    assert_eq!(nes.get("name").get_string(), "nes");
    assert_eq!(nes.get("fullname").get_string(), "NES");
    assert_eq!(nes.get("visible").get_string(), "true");
    assert_eq!(nes.get("collection").get_string(), "false");
    assert_eq!(nes.get("totalGames").get_int(), 3);
    assert_eq!(nes.get("extensions").size(), 2);

    assert_eq!(
        parse(&api.get("/systems/nes"))
            .root()
            .get("name")
            .get_string(),
        "nes"
    );
    assert_eq!(api.get("/systems/snes").status, 404);
    assert_eq!(api.get("/systems/snes/games").status, 404);
    assert_eq!(api.get("/systems/nes/logo").status, 404);

    let r = api.get("/systems/nes/games");
    assert_eq!(r.header("transfer-encoding"), Some("chunked"));
    let games = parse(&r);
    let mut names: Vec<String> = (0..games.root().size())
        .map(|i| games.root().at(i).get("name").get_string().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["Contra", "Metroid", "Zelda"]);
    let zelda = (0..3)
        .map(|i| games.root().at(i))
        .find(|g| g.get("name").get_string() == "Zelda")
        .unwrap();
    assert_eq!(zelda.get("id").get_string(), api.id("Zelda.nes"));
    assert_eq!(zelda.get("path").get_string(), api.path("Zelda.nes"));
    assert_eq!(zelda.get("systemName").get_string(), "nes");
    assert_eq!(zelda.get("favorite").get_string(), "false");
    assert!(!zelda.has_member("image"));
    assert_eq!(ui_side::open_streams(), 0);

    let r = api.get(&format!("/systems/nes/games/{}", api.id("Zelda.nes")));
    assert_eq!(parse(&r).root().get("name").get_string(), "Zelda");
    assert_eq!(api.get("/systems/nes/games/0123").status, 404);
    assert_eq!(
        api.get(&format!("/systems/nes/games/{}", file_id("/x")))
            .status,
        404
    );

    let r = api.get("/runningGame");
    assert_eq!(
        (r.status, r.text().as_str()),
        (201, "{\"msg\":\"NO GAME RUNNING\"}")
    );
    let r = api.get("/isIdle");
    assert_eq!((r.status, r.text().as_str()), (200, "[ true ]"));
}

#[test]
fn a_large_list_comes_in_parts() {
    let fx = Fixture::new();
    let files: Vec<String> = (0..400)
        .map(|i| format!("Game number {i:03}.nes"))
        .collect();
    let refs: Vec<&str> = files.iter().map(String::as_str).collect();
    let nes = fx.system("nes", &[], &refs);
    crate::app::system_data::with_system_vector(|v| v.push(nes.clone()));

    let id = ui_side::open_games("nes").unwrap();
    let mut parts = Vec::new();
    loop {
        let (part, last) = ui_side::next_games(id).unwrap();
        parts.push(part);
        if last {
            break;
        }
    }
    assert!(parts.len() > 2, "{} parts", parts.len());
    assert!(parts.iter().all(|p| p.len() < GAMES_PART_SIZE + 4096));
    let doc = Document::parse(&parts.concat());
    assert_eq!(doc.root().size(), 400);
    assert_eq!(ui_side::open_streams(), 0);

    // a list given up is dropped
    let id = ui_side::open_games("nes").unwrap();
    ui_side::next_games(id).unwrap();
    assert_eq!(ui_side::open_streams(), 1);
    ui_side::close_games(id);
    assert_eq!(ui_side::open_streams(), 0);
    assert!(ui_side::next_games(id).is_none());
}

#[test]
fn a_running_game() {
    let api = Api::start(ApiConfig::default());
    let zelda = test_util::child(api.nes.get_root_folder(), "Zelda");

    crate::app::services::on_game_start(&zelda);
    let r = api.get("/runningGame");
    assert_eq!(r.status, 200);
    let game = parse(&r);
    assert_eq!(game.root().get("name").get_string(), "Zelda");
    assert_eq!(game.root().get("path").get_string(), api.path("Zelda.nes"));

    // the UI thread waits for the game: no wait here (this thread runs
    // the UI queue, so a route that went through it would answer)
    let start = Instant::now();
    let r = api.get("/systems");
    assert_eq!((r.status, r.header("retry-after")), (503, Some("5")));
    assert!(start.elapsed() < crate::test_support::WAIT);
    assert_eq!(api.get("/isIdle").status, 201);
    // emukill outside MiSTer ends the game's processes: none here
    assert_eq!(api.get("/emukill").status, 200);

    // a client polling with the content's tag gets no body
    let tag = r_tag(&api.get("/runningGame"));
    let r = api.send(
        "GET",
        "/runningGame",
        &[&format!("If-None-Match: {tag}")],
        b"",
    );
    assert_eq!((r.status, r.body.len()), (304, 0));
    assert_eq!(r_tag(&r), tag);
    // a game without save states nor achievements
    for (route, body) in [
        ("/runningGame/savestates", "[]"),
        ("/runningGame/achievements", "[]"),
        ("/runningGame/achievements/summary", ""),
    ] {
        let r = api.get(route);
        assert_eq!((r.status, r.text().as_str()), (200, body), "{route}");
    }
    let r = api.send("POST", "/runningGame/savestates/load", &[], b"1");
    assert_eq!(
        (r.status, r.text().as_str()),
        (404, r#"{"msg":"NO SUCH STATE"}"#)
    );

    crate::app::services::on_game_end();
    assert_eq!(api.get("/runningGame").status, 201);
    assert_eq!(api.get("/systems").status, 200);
}

fn r_tag(r: &ClientResponse) -> String {
    r.header("etag").unwrap().to_owned()
}

/// The children of `pid` (from `/proc`).
fn children_of(pid: i32) -> Vec<i32> {
    let parent = pid.to_string();
    std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .filter(|&child| {
            std::fs::read_to_string(format!("/proc/{child}/stat")).is_ok_and(|stat| {
                stat.rfind(')').is_some_and(|end| {
                    stat[end + 1..].split_whitespace().nth(1) == Some(parent.as_str())
                })
            })
        })
        .collect()
}

/// Quality review L8: `/emukill` ends the game's shell and what it
/// started, not the frontend's other processes (the hasher's `7zr`,
/// scripts).
#[test]
fn emukill_ends_the_game_alone() {
    let _lock = crate::core::test_lock::lock();
    let mut other = std::process::Command::new("sleep")
        .arg("300")
        .spawn()
        .unwrap();
    let game = std::thread::spawn(|| platform::run_game_command("sleep 300; exit 0"));
    // the game's shell and its sleep
    let mut shell = 0;
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            platform::game_process().is_some_and(|pid| {
                shell = pid;
                !children_of(pid).is_empty()
            })
        }),
        "the game did not start"
    );
    let sleep = children_of(shell)[0];

    let start = Instant::now();
    emu_kill();
    let status = game.join().unwrap();
    // far below the game's 300 s
    assert!(start.elapsed() < crate::test_support::WAIT);
    assert!(libc::WIFSIGNALED(status) || libc::WEXITSTATUS(status) != 0);
    assert_eq!(platform::game_process(), None);
    // the game's sleep ended too (reaped by init once its shell is gone)
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            !std::path::Path::new(&format!("/proc/{sleep}")).exists()
        }),
        "the game's child survived"
    );
    // the frontend's other process is untouched
    assert!(other.try_wait().unwrap().is_none());
    other.kill().unwrap();
    other.wait().unwrap();
    // no game: nothing to end
    emu_kill();
}

#[test]
fn storage_events_on_a_batocera_installation() {
    let api = Api::start(ApiConfig::default());
    test_util::ext::take_log();
    let event = b"REQUEST_MERGE:sda1:SanDisk Ultra:29.8G:/media/GAMES:4C530001";

    // elsewhere (MiSTer watches its drives itself): not served
    assert_eq!(api.send("POST", "/storage/event", &[], event).status, 404);
    assert!(test_util::ext::take_log().is_empty());

    crate::core::installation::set_batocera_for_test(true);
    let r = api.send("POST", "/storage/event", &[], event);
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("text/plain"));
    assert_eq!(r.text(), "OK");
    assert_eq!(
        test_util::ext::take_log(),
        ["storage REQUEST_MERGE:sda1:SanDisk Ultra:29.8G:/media/GAMES:4C530001"]
    );
    let r = api.send("POST", "/storage/event", &[], b"");
    assert_eq!(r.status, 400);
    assert_eq!(r.header("content-type"), Some("text/plain"));
    assert_eq!(r.text(), "400 bad request - body is missing");
    assert_eq!(api.get("/storage/event").status, 404);
    assert!(test_util::ext::take_log().is_empty());
}

/// `batocera-controlcenter` asks the frontend first: 409, and it starts
/// its own program.
#[cfg(not(feature = "mister-system"))]
#[test]
fn the_control_center_shows_only_in_front() {
    let api = Api::start(ApiConfig::default());
    assert_eq!(api.get("/controlcenter").status, 404);

    crate::core::installation::set_batocera_for_test(true);
    // (nothing shows here: no controlcenter.xml on the test machine)
    let r = api.get("/controlcenter");
    assert_eq!(r.status, 409);
    assert_eq!(r.text(), r#"{"msg":"NOT IN FRONT"}"#);
}

#[test]
fn remote_control() {
    let api = Api::start(ApiConfig::default());
    test_util::ext::take_log();

    let r = api.send("POST", "/launch", &[], api.path("Zelda.nes").as_bytes());
    assert_eq!(r.status, 200);
    assert_eq!(test_util::ext::take_log(), ["launch Zelda"]);
    let r = api.send(
        "POST",
        "/launch",
        &[],
        format!("{}\n", api.path("sub/Metroid.nes")).as_bytes(),
    );
    assert_eq!(r.status, 200);
    assert_eq!(test_util::ext::take_log(), ["launch Metroid"]);
    assert_eq!(api.send("POST", "/launch", &[], b"/nope.nes").status, 404);
    assert_eq!(api.send("POST", "/launch", &[], b"").status, 400);

    assert_eq!(api.send("POST", "/notify", &[], b"Hello").status, 200);
    assert_eq!(test_util::ext::take_log(), ["toast Hello"]);

    assert_eq!(api.send("POST", "/messagebox", &[], b"Boo").status, 200);
    assert!(window::peek_gui().is_some());
    test_util::clear_stack();

    assert_eq!(api.send("POST", "/input", &[], b"nothing").status, 400);

    assert_eq!(api.get("/reloadgames").status, 200);
    assert_eq!(test_util::ext::take_log(), ["update game lists"]);
    // RomM: no server is paired
    assert_eq!(api.get("/romm_sync").status, 503);

    // destructive requests are refused by default
    assert_eq!(api.get("/quit").status, 403);
    assert_eq!(api.get("/restart").status, 403);
    assert!(!platform::take_pushed_quit_event());
    // asking on screen is not destructive
    // (Batocera's QUIT menu)
    assert_eq!(api.get("/quit?confirm=menu").status, 200);
    assert_eq!(test_util::ext::take_log(), ["quit menu"]);
    assert!(!platform::take_pushed_quit_event());

    // a page of another site, or reaching 127.0.0.1 by another name
    let r = api.send(
        "POST",
        "/launch",
        &["Origin: http://evil.example"],
        api.path("Zelda.nes").as_bytes(),
    );
    assert_eq!(r.status, 403);
    let r = api.send("GET", "/systems", &["Host: evil.example:1234"], b"");
    assert_eq!(r.status, 403);
    assert!(test_util::ext::take_log().is_empty());
}

#[test]
fn destructive_requests_when_allowed() {
    let api = Api::start(ApiConfig {
        destructive: true,
        ..ApiConfig::default()
    });
    assert_eq!(api.get("/quit").status, 200);
    assert!(platform::take_pushed_quit_event());
    assert_eq!(platform::get_quit_mode(), platform::QuitMode::Quit);
    assert_eq!(api.get("/restart").status, 200);
    assert!(platform::take_pushed_quit_event());
    assert_eq!(platform::get_quit_mode(), platform::QuitMode::Reboot);

    test_util::ext::take_log();
    let xml = "<gameList><game><path>./Contra.nes</path></game><game><path>./Nope.nes</path></game></gameList>";
    let r = api.send("POST", "/removegames/nes", &[], xml.as_bytes());
    assert_eq!(r.status, 200);
    assert_eq!(test_util::ext::take_log(), ["delete Contra"]);
    let r = api.send("POST", "/removegames/nes", &[], b"<gameList/>");
    assert_eq!(r.status, 204);
    assert_eq!(
        api.send("POST", "/removegames/snes", &[], xml.as_bytes())
            .status,
        404
    );
}

/// A Batocera installation (owner's decision of 2026-11-11): Batocera's
/// own services (`S31emulationstation suspend`, `batocera-shutdown`,
/// `batocera-switch-screen-checker`, `batocera-pacman-batoexec`...) get
/// every route from this machine, as from Batocera's ES; the network
/// still needs the opt-in.
#[test]
fn every_route_for_local_clients_on_a_batocera_installation() {
    let local = ApiConfig {
        local_destructive: true,
        ..ApiConfig::default()
    };
    assert!(local.allows_destructive(true));
    assert!(!local.allows_destructive(false));
    assert!(!ApiConfig::default().allows_destructive(true));
    let opted_in = ApiConfig {
        destructive: true,
        ..ApiConfig::default()
    };
    assert!(opted_in.allows_destructive(false));

    let api = Api::start(local);
    test_util::ext::take_log();
    // S31emulationstation suspend, batocera-switch-screen-checker
    assert_eq!(api.get("/quit").status, 200);
    assert!(platform::take_pushed_quit_event());
    assert_eq!(platform::get_quit_mode(), platform::QuitMode::Quit);
    assert_eq!(api.get("/restart").status, 200);
    assert!(platform::take_pushed_quit_event());
    assert_eq!(platform::get_quit_mode(), platform::QuitMode::Reboot);
    // batocera-shutdown (power button)
    assert_eq!(api.get("/quit?confirm=menu").status, 200);
    assert_eq!(test_util::ext::take_log(), ["quit menu"]);
    assert!(!platform::take_pushed_quit_event());
    // batocera-pacman-batoexec
    let xml = "<gameList><game><path>./Contra.nes</path></game></gameList>";
    let r = api.send("POST", "/removegames/nes", &[], xml.as_bytes());
    assert_eq!(r.status, 200);
    assert_eq!(test_util::ext::take_log(), ["delete Contra"]);
    // batocera-storage-manager, the control center
    assert_eq!(api.get("/isIdle").status, 200);
    assert_eq!(api.get("/runningGame").status, 201);
    assert_eq!(api.get("/reloadgames").status, 200);
    assert_eq!(api.send("POST", "/notify", &[], b"USB").status, 200);
    assert_eq!(
        test_util::ext::take_log(),
        ["update game lists", "toast USB"]
    );
}

#[test]
fn switching_the_screen_is_asked_on_screen() {
    // not destructive: the user answers
    let api = Api::start(ApiConfig::default());
    test_util::ext::take_log();
    assert_eq!(api.get("/quit?confirm=switchscreen").status, 200);
    assert_eq!(test_util::ext::take_log(), ["switch screen"]);
    assert!(!platform::take_pushed_quit_event());
}

#[test]
fn removing_games_needs_the_opt_in() {
    let api = Api::start(ApiConfig::default());
    let xml = "<gameList><game><path>./Contra.nes</path></game></gameList>";
    assert_eq!(
        api.send("POST", "/removegames/nes", &[], xml.as_bytes())
            .status,
        403
    );
    assert!(std::path::Path::new(&api.path("Contra.nes")).exists());
}

#[test]
fn writing_metadata_and_media() {
    let api = Api::start(ApiConfig::default());
    let zelda = test_util::child(api.nes.get_root_folder(), "Zelda");
    let target = format!("/systems/nes/games/{}", api.id("Zelda.nes"));
    test_util::ext::take_log();

    let json = r#"{"desc":"A \"quest\"","scraperId":"42","image":"/etc/passwd","rating":0.5}"#;
    let r = api.send(
        "POST",
        &target,
        &["Content-Type: application/json"],
        json.as_bytes(),
    );
    assert_eq!(r.status, 200);
    {
        let md = zelda.metadata.borrow();
        assert_eq!(md.get("desc"), "A \"quest\"");
        assert_eq!(md.get("id"), "42");
        // media paths and non-strings are not taken
        assert_eq!(md.get("image"), "");
        assert_eq!(md.get("rating"), "0");
    }
    assert_eq!(
        test_util::ext::take_log(),
        ["refresh Zelda", "changed Zelda FileMetadataChanged"]
    );
    // the same again: nothing changes, still a success
    assert_eq!(api.send("POST", &target, &[], json.as_bytes()).status, 200);
    assert!(test_util::ext::take_log().is_empty());
    assert_eq!(api.send("POST", &target, &[], b"{nope").status, 400);
    assert_eq!(api.send("POST", &target, &[], b"").status, 400);
    assert_eq!(
        api.send(
            "POST",
            "/systems/nes/games/00000000000000000000000000000000",
            &[],
            json.as_bytes()
        )
        .status,
        404
    );

    let r = api.get(&target);
    let game = parse(&r);
    assert_eq!(game.root().get("scraperId").get_string(), "42");

    // a media
    let png = b"\x89PNG\r\n\x1a\nfake image";
    let media = format!("{target}/media/image");
    let r = api.send("POST", &media, &["Content-Type: image/png"], png);
    assert_eq!(r.status, 200, "{}", r.text());
    let saved = format!("{}/nes/images/Zelda-image.png", api.fx.roms);
    assert_eq!(std::fs::read(&saved).unwrap(), png);
    assert!(!std::path::Path::new(&format!("{saved}.tmp")).exists());
    assert_eq!(zelda.metadata.borrow().get("image"), saved);
    let r = api.get(&media);
    assert_eq!(
        (r.status, r.header("content-type")),
        (200, Some("image/png"))
    );
    assert_eq!(r.body, png);
    let r = api.get(&target);
    assert_eq!(parse(&r).root().get("image").get_string(), media.clone());
    let r = api.get(&format!("{target}?localpaths=true"));
    assert_eq!(parse(&r).root().get("image").get_string(), saved);

    // refused: wrong type for the media, not a media, no type, no body
    assert_eq!(
        api.send("POST", &media, &["Content-Type: text/plain"], png)
            .status,
        404
    );
    assert_eq!(
        api.send("POST", &media, &["Content-Type: application/pdf"], png)
            .status,
        404
    );
    let desc = format!("{target}/media/desc");
    assert_eq!(
        api.send("POST", &desc, &["Content-Type: image/png"], png)
            .status,
        404
    );
    assert_eq!(api.send("POST", &media, &[], png).status, 400);
    assert_eq!(
        api.send("POST", &media, &["Content-Type: image/png"], b"")
            .status,
        400
    );
    assert_eq!(api.get(&format!("{target}/media/video")).status, 404);
    assert_eq!(api.get(&desc).status, 404);

    // Batocera bug fixed: a media path naming another kind of file (from
    // a gamelist) is not served
    let secret = api.path("secret.cfg");
    std::fs::write(&secret, "password=1").unwrap();
    zelda.metadata.borrow_mut().set("image", &secret);
    assert_eq!(api.get(&media).status, 404);
    zelda.metadata.borrow_mut().set("manual", &saved);
    assert_eq!(api.get(&format!("{target}/media/manual")).status, 200);
    zelda.metadata.borrow_mut().set("video", &saved);
    assert_eq!(api.get(&format!("{target}/media/video")).status, 404);
}

#[test]
fn served_media_extensions() {
    use ui_side::media_serves;
    assert!(media_serves("image", "/r/a.JPEG"));
    assert!(media_serves("marquee", "/r/a.svg"));
    assert!(!media_serves("image", "/etc/shadow"));
    assert!(!media_serves("image", "/r/a.mp4"));
    assert!(media_serves("video", "/r/a.mov"));
    assert!(!media_serves("video", "/r/a.png"));
    assert!(media_serves("manual", "/r/a.pdf"));
    assert!(media_serves("map", "/r/a.png"));
    assert!(!media_serves("manual", "/r/batocera.conf"));
}

#[test]
fn adding_games() {
    let api = Api::start(ApiConfig::default());
    std::fs::write(api.path("New.nes"), "").unwrap();
    std::fs::create_dir_all(api.path("more")).unwrap();
    std::fs::write(api.path("more/Deep.nes"), "").unwrap();
    test_util::ext::take_log();

    let xml = "<gameList>\
        <game><path>./Contra.nes</path><name>Contra Force</name><genre>Shooter</genre></game>\
        <game><path>./New.nes</path><desc>new</desc></game>\
        <game><path>./more/Deep.nes</path></game>\
        <game><path>./Missing.nes</path></game>\
        <game><path>./New.txt</path></game>\
        </gameList>";
    let r = api.send("POST", "/addgames/nes", &[], xml.as_bytes());
    assert_eq!(r.status, 200);
    let root = api.nes.get_root_folder();
    let contra = test_util::child(root, "Contra Force");
    assert_eq!(contra.metadata.borrow().get("genre"), "Shooter");
    let new = test_util::child(root, "New");
    assert_eq!(new.metadata.borrow().get("desc"), "new");
    let more = test_util::child(root, "more");
    test_util::child(&more, "Deep");
    assert!(!test_util::names(root).contains(&"Missing".to_owned()));
    assert_eq!(
        test_util::ext::take_log(),
        ["changed NES FileMetadataChanged"]
    );

    assert_eq!(
        api.send("POST", "/addgames/nes", &[], b"<gameList/>")
            .status,
        204
    );
    assert_eq!(
        api.send("POST", "/addgames/nes", &[], b"not xml").status,
        204
    );
    assert_eq!(
        api.send("POST", "/addgames/snes", &[], xml.as_bytes())
            .status,
        404
    );
}

#[test]
fn adding_games_to_a_system_not_loaded() {
    let api = Api::start(ApiConfig::default());
    let snes = format!("{}/snes", api.fx.roms);
    std::fs::create_dir_all(&snes).unwrap();
    std::fs::write(format!("{snes}/Mario.sfc"), "").unwrap();
    let es = format!("{}/.emulationstation", api.fx.home);
    // es_systems.cfg names the system, an overlay adds its extension
    std::fs::write(
        format!("{es}/es_systems.cfg"),
        format!(
            "<systemList><system><name>snes</name><fullname>Super Nintendo</fullname>\
             <path>{snes}</path><extension>.smc</extension><command>emu %ROM%</command>\
             </system></systemList>"
        ),
    )
    .unwrap();
    std::fs::write(
        format!("{es}/es_systems_more.cfg"),
        "<systemList><system><name>snes</name><extension>.smc, .sfc</extension>\
         </system></systemList>",
    )
    .unwrap();
    test_util::ext::take_log();

    let xml = "<gameList><game><path>./Mario.sfc</path><name>Super Mario World</name>\
               </game></gameList>";
    // the name is matched without case, as Batocera
    let r = api.send("POST", "/addgames/SNES", &[], xml.as_bytes());
    assert_eq!(
        (r.status, r.text().as_str()),
        (201, "201 Game added. System not updated")
    );
    // written to the system's gamelist; the game lists are reloaded
    let gamelist = std::fs::read_to_string(format!("{snes}/gamelist.xml")).unwrap();
    assert!(gamelist.contains("<name>Super Mario World</name>"));
    assert_eq!(test_util::ext::take_log(), ["update game lists"]);
    // the system was loaded for the request only
    assert!(
        crate::app::system_data::system_vector()
            .iter()
            .all(|s| s.get_name() != "snes")
    );

    // nothing added
    let missing = "<gameList><game><path>./Zelda.sfc</path></game></gameList>";
    assert_eq!(
        api.send("POST", "/addgames/snes", &[], missing.as_bytes())
            .status,
        204
    );
    assert!(test_util::ext::take_log().is_empty());
    // a system no file names
    assert_eq!(
        api.send("POST", "/addgames/gba", &[], xml.as_bytes())
            .status,
        404
    );
}

#[test]
fn files_and_pages() {
    let api = Api::start(ApiConfig::default());
    let r = api.get("/");
    assert_eq!((r.status, r.header("location")), (302, Some("/index.html")));
    // the repository's resources (the tests run from its root)
    let r = api.get("/index.html");
    assert_eq!(r.status, 200);
    assert!(r.text().contains("app.js"));
    let r = api.get("/main.css");
    assert_eq!(
        (r.status, r.header("content-type")),
        (200, Some("text/css"))
    );
    let r = api.get("/resources/arrow.svg");
    assert_eq!(
        (r.status, r.header("content-type")),
        (200, Some("image/svg+xml"))
    );
    assert_eq!(
        api.get("/favicon.png").header("content-type"),
        Some("image/png")
    );
    assert_eq!(api.get("/resources/../Cargo.toml").status, 404);
    assert_eq!(api.get("/resources/%2e%2e/Cargo.toml").status, 404);
    assert_eq!(api.get("/../Cargo.toml").status, 404);
    assert_eq!(api.get("/nothing.html").status, 404);
    assert_eq!(api.send("DELETE", "/systems", &[], b"").status, 404);
}

#[test]
fn a_busy_ui_thread_gives_503() {
    let _fx = Fixture::new();
    let ui = window::ui_thread();
    let stopping = AtomicBool::new(false);
    let ran = Arc::new(AtomicBool::new(false));
    // nobody runs the UI queue: given up on, the function never runs
    let r = {
        let ran = ran.clone();
        let start = Instant::now();
        let r = std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                stopping.store(true, Ordering::Release);
            });
            on_ui(&ui, &stopping, move || ran.store(true, Ordering::Release))
        });
        // given up on when the server stopped, not at the UI deadline
        assert!(start.elapsed() < UI_TIMEOUT);
        r
    };
    assert!(r.is_none());
    pump();
    assert!(!ran.load(Ordering::Acquire));
}

#[test]
#[cfg(feature = "music")]
fn the_music_and_its_sources() {
    use crate::core::settings;
    use crate::core::streaming::{self, Service, account::Account};

    let api = Api::start(ApiConfig::default());
    settings::set_bool("audio.bgmusic", false);
    let mut account = Account::default();
    account.set("token", "s3cret");
    account.set("server", "http://127.0.0.1:1");
    account.set("name", "Someone");
    account.save(Service::Jellyfin).unwrap();

    let r = api.get("/music");
    assert_eq!(r.status, 200);
    let doc = parse(&r);
    assert_eq!(doc.root().get("source").get_string(), "");
    assert!(r.text().contains(r#""playing":false"#), "{}", r.text());

    assert_eq!(parse(&api.get("/music/sources")).root().size(), 5);
    let post = |path: &str, body: &str| api.send("POST", path, &[], body.as_bytes()).status;
    assert_eq!(post("/music/source", "spotify"), 400);
    assert_eq!(post("/music/source", "jellyfin"), 200);
    assert_eq!(streaming::selected(), Some(Service::Jellyfin));
    assert_eq!(post("/music/playlist", "jellyfin:playlist:p"), 200);
    assert_eq!(Service::Jellyfin.playlist(), "jellyfin:playlist:p");
    assert_eq!(post("/music/volume", "40"), 200);
    assert_eq!(post("/music/volume", "+5"), 200);
    assert_eq!(settings::get_int("MusicVolume"), 45);
    assert_eq!(post("/music/volume", "loud"), 400);
    assert_eq!(post("/music/ingamevolume", "30"), 200);
    assert_eq!(settings::get_int(streaming::INGAME_VOLUME), 30);
    for action in ["toggle", "next", "previous"] {
        assert_eq!(post(&format!("/music/{action}"), ""), 200);
    }
    assert_eq!(post("/music/skipto", "x"), 400);
    assert_eq!(post("/music/nothing", ""), 404);
    assert_eq!(api.get("/music/cover").status, 404);

    // nothing of the account in the answers, nor in the settings
    for path in [
        "/music",
        "/music/queue",
        "/music/sources",
        "/music/playlists",
    ] {
        let r = api.get(path);
        assert_eq!(r.status, 200, "{path}");
        assert!(!r.text().contains("s3cret"), "{path}");
        assert!(!r.text().contains("127.0.0.1"), "{path}");
    }

    assert_eq!(post("/music/source", "local"), 200);
    assert_eq!(streaming::selected(), None);
    streaming::unlink(Service::Jellyfin);
    settings::set_string("audio.jellyfin.playlist", "");
}

/// The network's clients through the whole handler: the web page's routes
/// have the rules of all others.
#[test]
fn the_web_page_and_its_routes_need_the_token() {
    let _fx = Fixture::new();
    let page = |headers: &[(&str, &str)], path: &str| {
        let mut req = request_with("192.168.1.20:4000", headers, "");
        path.clone_into(&mut req.path);
        req
    };
    let public = ApiConfig {
        public: true,
        token: "abcd-efgh-ijkl".to_owned(),
        ..ApiConfig::default()
    };
    for path in ["/web/games", "/web/home", "/app.js", "/index.html"] {
        assert!(matches!(
            authorize(&page(&[], path), &public),
            Access::Denied(401, _)
        ));
        assert!(matches!(
            authorize(&page(&[], path), &ApiConfig::default()),
            Access::Denied(403, _)
        ));
    }
    // a browser opening the page is asked for the token, a script is not
    let browser = [("Accept", "text/html,application/xhtml+xml")];
    assert!(opens_the_page(&page(&browser, "/")));
    assert!(opens_the_page(&page(&browser, "/index.html")));
    assert!(!opens_the_page(&page(&browser, "/web/state")));
    assert!(!opens_the_page(&page(&[("Accept", "*/*")], "/")));
    assert!(!opens_the_page(&page(&[], "/")));
    assert!(!SIGN_IN.contains("http://") && !SIGN_IN.contains("https://"));
}

/// The cookie lasts as long as the browser's session, or 30 days when its
/// user asks for it.
#[test]
fn staying_signed_in() {
    let session = token_cookie("abcd-efgh-ijkl", false);
    assert_eq!(
        session,
        "esapitoken=abcd-efgh-ijkl; Path=/; HttpOnly; SameSite=Strict"
    );
    assert_eq!(
        token_cookie("abcd-efgh-ijkl", true),
        format!("{session}; Max-Age=2592000")
    );
    // unticked unless the user ticks it
    assert!(SIGN_IN.contains(r#"<input type="checkbox" name="stay" value="1">"#));
}

/// The page asks nothing of another server, and puts no data in as HTML.
#[test]
fn the_page_is_self_contained() {
    let _lock = crate::core::test_lock::lock();
    for file in ["index.html", "app.js", "main.css"] {
        let path = format!("{}/resources/services/{file}", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(path).unwrap();
        for bad in [
            "http://",
            "https://",
            "url(",
            "@import",
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "document.write",
            "eval(",
        ] {
            assert!(!text.contains(bad), "{bad} in {file}");
        }
    }
}
