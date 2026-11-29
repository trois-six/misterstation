use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::sync::mpsc;

use super::*;
use crate::app::scrapers::scraper_engine::test_server::{Reply, Server};
use crate::core::utils::zip::test_zip::{Member, build};
use crate::test_support::TempHome;

/// The test lock and a home folder with `~/.emulationstation/themes`.
struct Env {
    home: TempHome,
}

impl Env {
    fn new() -> Self {
        let home = TempHome::new();
        std::fs::create_dir_all(home.es_dir().join("themes")).unwrap();
        // a previous test's posted work
        let _ = window::take_posted();
        Self { home }
    }

    fn themes(&self) -> std::path::PathBuf {
        self.home.es_dir().join("themes")
    }
}

/// The toasts posted since the last call; runs the posted functions.
fn drain() -> Vec<String> {
    let Some(mut posted) = window::take_posted() else {
        return Vec::new();
    };
    window::process_posted_functions(&mut posted);
    posted.messages.into_iter().map(|(m, _)| m).collect()
}

/// A theme of the test server.
fn theme(server: &str, repo: &str, name: &str) -> BatoceraTheme {
    BatoceraTheme {
        name: name.to_owned(),
        url: format!("{server}/owner/{repo}"),
        ..BatoceraTheme::default()
    }
}

/// A GitHub-like archive of `repo` at `branch`.
fn archive(repo: &str, branch: &str, file: &str, data: &[u8]) -> Vec<u8> {
    let top = format!("{repo}-{branch}/");
    let path = format!("{top}{file}");
    build(&[Member::stored(&top, b""), Member::file(&path, data)])
}

/// What a listener was told.
type Calls = Rc<RefCell<Vec<(ContentType, String, bool)>>>;

/// Records what the listener is told.
fn listen() -> (Rc<ContentInstalledListener>, Calls) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let c = calls.clone();
    let listener: Rc<ContentInstalledListener> = Rc::new(move |kind, name, success| {
        c.borrow_mut().push((kind, name.to_owned(), success));
    });
    register_notify(&listener);
    (listener, calls)
}

#[test]
fn themes_url_defaults_to_batocera_s_list() {
    let _env = Env::new();
    assert_eq!(get_update_url(), "https://updates.batocera.org");
    assert_eq!(get_themes_url(), "https://updates.batocera.org/themes.json");
    system_conf::set("global.updates.url", "http://mirror.local");
    assert_eq!(get_themes_url(), "http://mirror.local/themes.json");
    system_conf::set("global.themes.url", "http://example.local/list.json");
    assert_eq!(get_themes_url(), "http://example.local/list.json");
}

#[test]
fn theme_folders_and_install_folder() {
    let env = Env::new();
    let user = env.themes().to_str().unwrap().to_owned();
    assert_eq!(install_folder(), user);
    assert_eq!(
        theme_folders(),
        vec![user, "/etc/emulationstation/themes".to_owned()]
    );
}

#[test]
fn the_list_is_parsed_as_batocera_reads_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("es-theme-a")).unwrap();
    std::fs::create_dir(dir.path().join("es-theme-b-master")).unwrap();
    std::fs::create_dir(dir.path().join("My Theme")).unwrap();
    std::fs::create_dir(dir.path().join(".tmp")).unwrap();
    std::fs::write(dir.path().join("es-theme-file"), "").unwrap();
    let installed = InstalledThemes::scan(&[dir.path().to_str().unwrap().to_owned()]);

    let json = br#"{"data": [
        {"theme": "a", "theme_url": "https://github.com/o/es-theme-a", "author": "me",
         "last_update": "2024-01-01", "up_to_date": 3, "size": "12", "screenshot": "shots/a.jpg"},
        {"theme": "b", "theme_url": "https://github.com/o/es-theme-b/", "size": 5},
        {"theme": "My Theme", "theme_url": "https://github.com/o/other"},
        {"theme": "file", "theme_url": "https://github.com/o/es-theme-file"},
        {"theme": "tmp", "theme_url": "https://github.com/o/.tmp", "up_to_date": 1.5}
    ]}"#;
    let themes = parse_themes_list(json, "http://host/lists/themes.json", &installed).unwrap();
    assert_eq!(themes.len(), 5);
    assert_eq!(
        themes[0],
        BatoceraTheme {
            name: "a".to_owned(),
            url: "https://github.com/o/es-theme-a".to_owned(),
            author: "me".to_owned(),
            last_update: "2024-01-01".to_owned(),
            up_to_date: 3,
            size: 12,
            image: "http://host/lists/shots/a.jpg".to_owned(),
            is_installed: true,
        }
    );
    assert_eq!(themes[1].folder_name(), "es-theme-b");
    assert!(themes[1].is_installed, "-master folder");
    assert_eq!(themes[1].size, 5);
    assert!(themes[2].is_installed, "folder named after the theme");
    assert!(!themes[3].is_installed, "a file is not a theme");
    assert!(!themes[4].is_installed, "hidden folders are not themes");
    assert_eq!(themes[4].up_to_date, 0);
    assert!(themes[2].image.is_empty());

    assert!(parse_themes_list(b"{oops", "u", &installed).is_err());
    assert!(parse_themes_list(br#"{"data": 3}"#, "u", &installed).is_err());
    assert_eq!(
        parse_themes_list(br#"{"data": []}"#, "u", &installed).unwrap(),
        vec![]
    );
}

#[test]
fn github_repositories_are_asked_to_github_s_api() {
    assert_eq!(
        github_api_url("https://github.com/owner/es-theme-x/").as_deref(),
        Some("https://api.github.com/repos/owner/es-theme-x")
    );
    assert_eq!(github_api_url("https://gitlab.com/owner/x"), None);
    assert_eq!(github_api_url("https://github.com/"), None);
    assert_eq!(
        parse_github_repository(br#"{"name": "x", "size": 2048, "default_branch": "main"}"#),
        (Some("main".to_owned()), 2048 * 1024)
    );
    assert_eq!(parse_github_repository(b"{}"), (None, 0));
    assert_eq!(parse_github_repository(b"rate limited"), (None, 0));
}

#[test]
fn the_list_is_downloaded() {
    let env = Env::new();
    std::fs::create_dir(env.themes().join("es-theme-a")).unwrap();
    let json = br#"{"data": [{"theme": "a", "theme_url": "https://github.com/o/es-theme-a"},
                              {"theme": "b", "theme_url": "https://github.com/o/es-theme-b"}]}"#;
    let server = Server::start(vec![("/themes.json", vec![Reply::ok(json)])]);
    let url = format!("{}/themes.json", server.base);
    let themes = get_themes_list(&url, &theme_folders()).unwrap();
    let names: Vec<_> = themes
        .iter()
        .map(|t| (t.name.as_str(), t.is_installed))
        .collect();
    assert_eq!(names, [("a", true), ("b", false)]);

    let missing = format!("{}/missing.json", server.base);
    assert_eq!(
        get_themes_list(&missing, &theme_folders()).unwrap_err(),
        "HTTP 404"
    );
}

#[test]
fn a_theme_is_downloaded_and_installed_in_the_background() {
    let env = Env::new();
    let zip = archive("es-theme-t", "master", "theme.xml", b"<theme/>");
    let server = Server::start(vec![(
        "/owner/es-theme-t/archive/master.zip",
        vec![Reply::ok(&zip)],
    )]);
    let (_listener, calls) = listen();

    let t = theme(&server.base, "es-theme-t", "T");
    assert!(!is_running());
    assert!(enqueue(ContentType::ThemeInstall, &t));
    wait_idle();
    assert!(!is_running());

    let installed = env.themes().join("es-theme-t");
    assert_eq!(
        std::fs::read(installed.join("theme.xml")).unwrap(),
        b"<theme/>"
    );
    assert!(!env.themes().join(".tmp").exists(), "work files removed");
    assert_eq!(drain(), ["\u{F019} T : THEME INSTALLED SUCCESSFULLY"]);
    assert_eq!(
        *calls.borrow(),
        [(ContentType::ThemeInstall, "T".to_owned(), true)]
    );
    assert!(!is_in_queue(ContentType::ThemeInstall, "T"));
}

#[test]
fn an_update_replaces_the_theme_only_once_complete() {
    let env = Env::new();
    let old = env.themes().join("es-theme-t");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("old.xml"), "old").unwrap();

    let zip = archive("es-theme-t", "master", "new.xml", b"new");
    let server = Server::start(vec![(
        "/owner/es-theme-t/archive/master.zip",
        vec![Reply::ok(&zip)],
    )]);
    let t = theme(&server.base, "es-theme-t", "T");
    let progress = RefCell::new(Vec::new());
    install_theme(
        &t,
        env.themes().to_str().unwrap(),
        &|text: &str, percent: i32| progress.borrow_mut().push((text.to_owned(), percent)),
    )
    .unwrap();
    assert!(!old.join("old.xml").exists());
    assert_eq!(std::fs::read(old.join("new.xml")).unwrap(), b"new");
    assert!(!env.themes().join(".tmp").exists());
    let progress = progress.into_inner();
    assert_eq!(progress[0], ("Downloading T".to_owned(), -1));
    assert!(progress.contains(&("Extracting T".to_owned(), -1)));
    assert_eq!(progress.last(), Some(&("Extracting T".to_owned(), 100)));
}

#[test]
fn a_failed_download_keeps_the_installed_theme() {
    let env = Env::new();
    let old = env.themes().join("es-theme-t");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("theme.xml"), "old").unwrap();
    let server = Server::start(vec![]);

    let t = theme(&server.base, "es-theme-t", "T");
    assert!(enqueue(ContentType::ThemeInstall, &t));
    wait_idle();
    assert_eq!(std::fs::read(old.join("theme.xml")).unwrap(), b"old");
    assert!(!env.themes().join(".tmp").exists());
    assert_eq!(drain(), ["\u{F019} AN ERROR OCCURRED: HTTP 404"]);
    // GitHub's branch unknown: master, then main
    let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
    assert_eq!(
        targets,
        [
            "/owner/es-theme-t/archive/master.zip",
            "/owner/es-theme-t/archive/main.zip"
        ]
    );
}

#[test]
fn repositories_on_main_are_installed() {
    let env = Env::new();
    let zip = archive("es-theme-t", "main", "theme.xml", b"main");
    let server = Server::start(vec![(
        "/owner/es-theme-t/archive/main.zip",
        vec![Reply::ok(&zip)],
    )]);
    let t = theme(&server.base, "es-theme-t", "T");
    install_theme(&t, env.themes().to_str().unwrap(), &|_: &str, _: i32| {}).unwrap();
    assert_eq!(
        std::fs::read(env.themes().join("es-theme-t/theme.xml")).unwrap(),
        b"main"
    );
}

#[test]
fn an_archive_without_a_theme_folder_is_an_error() {
    let env = Env::new();
    let zip = build(&[
        Member::file("a/theme.xml", b"a"),
        Member::file("b/theme.xml", b"b"),
    ]);
    let server = Server::start(vec![(
        "/owner/es-theme-t/archive/master.zip",
        vec![Reply::ok(&zip)],
    )]);
    let t = theme(&server.base, "es-theme-t", "T");
    assert_eq!(
        install_theme(&t, env.themes().to_str().unwrap(), &|_: &str, _: i32| {}).unwrap_err(),
        "NO THEME FOUND IN THE ARCHIVE"
    );
    assert!(!env.themes().join("es-theme-t").exists());
    assert!(!env.themes().join(".tmp").exists());
}

/// A catalog URL ending in `/..`, `/.` or a dot folder names no folder
/// of the themes' folder: refused before any download, as uninstall
/// refuses it.
#[test]
fn a_theme_url_naming_a_dot_folder_is_refused() {
    let env = Env::new();
    let server = Server::start(vec![]);
    for repo in ["..", ".", ".hidden"] {
        let t = theme(&server.base, repo, "T");
        assert_eq!(
            install_theme(&t, env.themes().to_str().unwrap(), &|_: &str, _: i32| {}).unwrap_err(),
            "INVALID THEME URL",
            "{repo}"
        );
    }
    assert!(server.requests().is_empty());
    assert!(!env.themes().join(".tmp").exists());
}

#[test]
fn a_theme_larger_than_the_free_space_is_not_downloaded() {
    let env = Env::new();
    let server = Server::start(vec![]);
    let mut t = theme(&server.base, "es-theme-t", "T");
    t.size = i32::MAX;
    let err = install_theme(&t, env.themes().to_str().unwrap(), &|_: &str, _: i32| {}).unwrap_err();
    assert!(err.starts_with("NOT ENOUGH FREE SPACE"), "{err}");
    assert!(server.requests().is_empty());
    assert!(!env.themes().join(".tmp").exists());

    assert!(check_free_space("/", 0).is_ok());
    assert!(
        check_free_space("/does/not/exist", u64::MAX).is_ok(),
        "unknown"
    );
}

#[test]
fn a_removal_deletes_the_theme_folder() {
    let env = Env::new();
    let (_listener, calls) = listen();
    for folder in ["es-theme-a-master/x", "Named/x", "es-theme-c/x"] {
        std::fs::create_dir_all(env.themes().join(folder)).unwrap();
    }
    let a = theme("https://github.com", "es-theme-a", "a");
    let named = theme("https://github.com", "es-theme-n", "Named");
    let missing = theme("https://github.com", "es-theme-z", "z");
    assert!(enqueue(ContentType::ThemeUninstall, &a));
    assert!(enqueue(ContentType::ThemeUninstall, &named));
    assert!(enqueue(ContentType::ThemeUninstall, &missing));
    wait_idle();
    assert!(!env.themes().join("es-theme-a-master").exists());
    assert!(!env.themes().join("Named").exists());
    assert!(env.themes().join("es-theme-c").exists());
    assert!(!env.themes().join(".tmp").exists());
    assert_eq!(
        drain(),
        [
            "\u{F019} a : THEME UNINSTALLED SUCCESSFULLY",
            "\u{F019} Named : THEME UNINSTALLED SUCCESSFULLY",
            "\u{F019} AN ERROR OCCURRED: THEME NOT FOUND",
        ]
    );
    assert_eq!(
        calls.borrow().iter().map(|c| c.2).collect::<Vec<_>>(),
        [true, true, false]
    );
}

/// A server whose first answer waits for the test.
fn held_server(body: Vec<u8>) -> (String, mpsc::Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        for (n, stream) in listener.incoming().enumerate() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
            }
            if n == 0 {
                let _ = rx.recv();
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    (base, tx)
}

#[test]
fn the_queue_takes_each_item_once_and_ends_when_empty() {
    let env = Env::new();
    let zip = archive("es-theme-t", "master", "theme.xml", b"x");
    let (base, release) = held_server(zip);
    let a = BatoceraTheme {
        name: "A".to_owned(),
        url: format!("{base}/o/es-theme-t"),
        ..BatoceraTheme::default()
    };
    let b = BatoceraTheme {
        name: "B".to_owned(),
        ..a.clone()
    };

    assert!(enqueue(ContentType::ThemeInstall, &a));
    // the worker is on A's download
    while queue().processing.is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(is_running());
    assert!(is_in_queue(ContentType::ThemeInstall, "A"));
    assert!(!is_in_queue(ContentType::ThemeUninstall, "A"));
    assert!(!enqueue(ContentType::ThemeInstall, &a), "in progress");
    assert!(enqueue(ContentType::ThemeInstall, &b));
    assert!(!enqueue(ContentType::ThemeInstall, &b), "queued");
    {
        let q = queue();
        assert_eq!((q.current, q.queue_size), (1, 2));
    }

    release.send(()).unwrap();
    wait_idle();
    assert!(!is_running());
    assert!(!is_in_queue(ContentType::ThemeInstall, "B"));
    assert_eq!(
        drain(),
        [
            "\u{F019} A : THEME INSTALLED SUCCESSFULLY",
            "\u{F019} B : THEME INSTALLED SUCCESSFULLY",
        ]
    );
    assert!(env.themes().join("es-theme-t/theme.xml").exists());
    {
        let q = queue();
        assert!(q.card.is_none() && q.ui.is_none() && q.queue.is_empty());
    }
}

#[test]
fn dropped_listeners_are_not_called() {
    let _env = Env::new();
    let (listener, calls) = listen();
    on_content_installed(ContentType::ThemeInstall, "x", true);
    assert_eq!(calls.borrow().len(), 1);
    drop(listener);
    on_content_installed(ContentType::ThemeInstall, "x", true);
    assert_eq!(calls.borrow().len(), 1);
}

#[test]
fn progress_lines_set_the_text_and_the_bar() {
    assert_eq!(
        parse_progress_line("12 of 600 MB downloaded ... >>> 2%"),
        ("12 of 600 MB downloaded ...".to_owned(), 2)
    );
    assert_eq!(
        parse_progress_line("[1.2MiB] - 'pack' >>>45"),
        ("[1.2MiB] - 'pack'".to_owned(), 45)
    );
    assert_eq!(
        parse_progress_line("Extracting files ..."),
        ("Extracting files ...".to_owned(), -1)
    );
}

#[test]
fn bezels_and_packages_run_batocera_s_scripts() {
    use crate::app::api_system::runner as fake;
    let _env = Env::new();
    fake::reset();
    fake::share();
    fake::set_output(
        "batocera-es-thebezelproject install 'snes'",
        &["Downloading >>> 50%", "done"],
        0,
    );
    fake::set_output("batocera-store install 'pack'", &["Download error!"], 1);
    let (_listener, calls) = listen();

    assert!(enqueue_script(ContentType::BezelInstall, "snes"));
    wait_idle();
    assert!(enqueue_script(ContentType::StoreInstall, "pack"));
    wait_idle();
    assert_eq!(
        drain(),
        [
            "\u{F019} snes : BEZELS INSTALLED SUCCESSFULLY",
            "\u{F019} AN ERROR OCCURRED: Download error!",
        ]
    );
    assert_eq!(
        *calls.borrow(),
        [
            (ContentType::BezelInstall, "snes".to_owned(), true),
            (ContentType::StoreInstall, "pack".to_owned(), false),
        ]
    );
    assert_eq!(
        fake::take_commands(),
        [
            "batocera-es-thebezelproject install 'snes'",
            "batocera-store install 'pack'",
        ]
    );
    fake::reset();
}
