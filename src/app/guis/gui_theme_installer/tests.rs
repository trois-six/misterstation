use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use super::*;
use crate::app::content_installer::wait_idle;
use crate::app::guis::gui_settings::test_util::{
    Env, KEY_A, KEY_B, KEY_DOWN, KEY_RIGHT, labels, top_is, with_top,
};
use crate::app::scrapers::scraper_engine::test_server::{Reply, Server};
use crate::core::components::i_list::IListComponent;
use crate::core::system_conf;
use crate::core::utils::zip::test_zip::{Member, build};

thread_local! {
    /// `is_connected`'s answer in the tests of this thread.
    pub(super) static CONNECTED: Cell<Option<bool>> = const { Cell::new(Some(true)) };
}

/// Updates the window until `done` or a timeout.
fn pump_until(done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "timed out");
        window::update(16);
        window::flush_deferred();
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The menu of the top GUI (a `GuiSettings`).
fn top_menu() -> Rc<RefCell<MenuComponent>> {
    with_top::<GuiSettings, _>(|s| s.menu().clone())
}

fn title(menu: &Rc<RefCell<MenuComponent>>) -> String {
    menu.borrow().title().borrow().text().to_owned()
}

/// A row of the installer.
#[derive(Debug, PartialEq, Eq)]
struct Row {
    name: String,
    icon: &'static str,
    pending: bool,
    preview: bool,
}

/// The installer's rows (`None` for the "No items" row).
fn rows(menu: &Rc<RefCell<MenuComponent>>) -> Vec<Option<Row>> {
    let menu = menu.borrow();
    let list = menu.list().borrow();
    list.ilist()
        .entries
        .iter()
        .map(|e| {
            let c = e.data.elements[0].component.borrow();
            let entry = c.as_any().downcast_ref::<ThemeEntry>()?;
            let (icon, name, _) = entry.texts();
            let icon = [
                ICON_DOWNLOAD,
                ICON_INSTALLED,
                ICON_PENDING,
                ICON_PENDING_CURRENT,
            ]
            .into_iter()
            .find(|i| *i == icon.text())
            .unwrap();
            Some(Row {
                name: name.text().to_owned(),
                icon,
                pending: entry.is_install_pending(),
                preview: e.data.elements.len() == 2,
            })
        })
        .collect()
}

fn row(name: &str, icon: &'static str, pending: bool, preview: bool) -> Option<Row> {
    Some(Row {
        name: name.to_owned(),
        icon,
        pending,
        preview,
    })
}

/// The archive server and the list server (the list names the archive
/// server), the list's URL set.
fn servers(env: &Env) -> (Server, Server) {
    let _ = env;
    let zip = build(&[
        Member::file("es-theme-alpha-master/theme.xml", b"<theme/>"),
        Member::file("es-theme-alpha-master/new.xml", b"new"),
    ]);
    let archives = Server::start(vec![
        (
            "/owner/es-theme-alpha/archive/master.zip",
            vec![Reply::ok(&zip)],
        ),
        ("/alpha.jpg", vec![Reply::status("404 Not Found", b"")]),
    ]);
    let list = format!(
        r#"{{"data": [
            {{"theme": "Alpha_Theme", "theme_url": "{0}/owner/es-theme-alpha", "author": "ann",
              "size": 1, "last_update": "2024-05-01", "up_to_date": 2, "screenshot": "alpha.jpg"}},
            {{"theme": "Beta", "theme_url": "{0}/owner/es-theme-beta", "author": "bob"}}
        ]}}"#,
        archives.base
    );
    let lists = Server::start(vec![("/themes.json", vec![Reply::ok(list.as_bytes())])]);
    system_conf::set("global.themes.url", &format!("{}/themes.json", lists.base));
    (archives, lists)
}

/// Opens the installer and waits for its rows.
fn open_installer() -> Rc<RefCell<MenuComponent>> {
    open();
    window::flush_deferred();
    pump_until(top_is::<GuiSettings>);
    let menu = top_menu();
    assert_eq!(title(&menu), "THEMES DOWNLOADER");
    menu
}

#[test]
fn updates_and_downloads_offers_the_themes() {
    let _env = Env::new();
    let action = crate::app::guis::menu_stubs::updates_and_downloads().expect("shown");
    action();
    window::flush_deferred();
    assert_eq!(title(&top_menu()), "UPDATES & DOWNLOADS");
    assert!(labels(&top_menu()).contains(&"THEMES".to_owned()));
}

#[test]
fn without_network_a_message_says_so() {
    let _env = Env::new();
    CONNECTED.set(Some(false));
    open();
    window::flush_deferred();
    CONNECTED.set(Some(true));
    assert!(top_is::<GuiMsgBox>());
}

#[test]
fn the_list_is_shown_with_tabs() {
    let env = Env::new();
    std::fs::create_dir_all(
        env.home
            .path()
            .join(".emulationstation/themes/es-theme-beta"),
    )
    .unwrap();
    let _servers = servers(&env);
    let menu = open_installer();
    assert_eq!(
        menu.borrow().subtitle().as_deref(),
        Some("SELECT THEMES TO INSTALL/REMOVE")
    );
    assert_eq!(
        rows(&menu),
        [
            row("Alpha Theme", ICON_DOWNLOAD, false, true),
            row("Beta", ICON_INSTALLED, false, false),
        ]
    );
    assert_eq!(
        menu.borrow().list().borrow().update_type(),
        UpdateType::Always
    );

    // Installed
    env.press(KEY_RIGHT);
    window::flush_deferred();
    assert_eq!(rows(&menu), [row("Beta", ICON_INSTALLED, false, false)]);
    // Available
    env.press(KEY_RIGHT);
    window::flush_deferred();
    assert_eq!(
        rows(&menu),
        [row("Alpha Theme", ICON_DOWNLOAD, false, true)]
    );
    // B closes
    env.press(KEY_B);
    window::flush_deferred();
    assert!(!top_is::<GuiSettings>());
}

#[test]
fn the_window_has_batocera_s_size_whatever_the_rows() {
    use crate::core::theme_data::environment::{self as env_mod, ThemeEnvironment};
    let env = Env::new();
    let _servers = servers(&env);
    let menu = open_installer();
    // the 1280x720 test screen: min(810, 1152) x 630, centered
    let (sw, sh) = (
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    );
    let expected = Vec2::new((sh * 1.125).min(sw * 0.9), sh * 0.875);
    assert_eq!(menu.borrow().get_size(), expected);
    assert_eq!(
        menu.borrow().get_position(),
        crate::core::math::Vec3::new((sw - expected.x) / 2.0, (sh - expected.y) / 2.0, 0.0)
    );
    // another tab, fewer rows: the same window
    env.press(KEY_RIGHT);
    window::flush_deferred();
    assert_eq!(menu.borrow().get_size(), expected);
    env.press(KEY_B);
    window::flush_deferred();

    // a small output: the whole screen (Batocera's rule, any theme)
    env_mod::set_environment(ThemeEnvironment {
        small_screen: true,
        ..ThemeEnvironment::default()
    });
    assert_eq!(window_size(), Vec2::new(sw, sh));
    env_mod::set_environment(ThemeEnvironment::default());
}

#[test]
fn an_empty_tab_says_no_items() {
    let env = Env::new();
    let _servers = servers(&env);
    let menu = open_installer();
    env.press(KEY_RIGHT);
    window::flush_deferred();
    assert_eq!(rows(&menu), [None]);
    let list = menu.borrow().list().clone();
    let list = list.borrow();
    let text = list.ilist().entries[0].data.elements[0].component.clone();
    assert_eq!(text.borrow().get_value(), "No items");
    assert!(!list.ilist().entries[0].data.selectable);
}

#[test]
fn a_list_that_cannot_be_downloaded_is_an_error() {
    let env = Env::new();
    let lists = Server::start(vec![]);
    system_conf::set("global.themes.url", &format!("{}/themes.json", lists.base));
    let _ = &env;
    open();
    window::flush_deferred();
    pump_until(top_is::<GuiMsgBox>);
}

#[test]
fn installing_queues_the_theme_then_refreshes_the_list() {
    let env = Env::new();
    let _servers = servers(&env);
    let menu = open_installer();

    env.press(KEY_A);
    window::flush_deferred();
    let popup = top_menu();
    assert_eq!(title(&popup), "ALPHA_THEME");
    assert_eq!(labels(&popup), [format!("{ICON_DOWNLOAD} INSTALL")]);

    // keep the worker from finishing before the rows are checked
    let hold = crate::app::content_installer::hold_queue();
    env.press(KEY_A);
    window::flush_deferred();
    assert_eq!(title(&top_menu()), "THEMES DOWNLOADER", "popup closed");
    assert_eq!(
        rows(&menu),
        [
            row("Alpha Theme", ICON_PENDING, true, true),
            row("Beta", ICON_DOWNLOAD, false, false),
        ]
    );
    // a queued theme cannot be chosen again
    env.press(KEY_A);
    window::flush_deferred();
    assert_eq!(title(&top_menu()), "THEMES DOWNLOADER");
    drop(hold);

    wait_idle();
    pump_until(|| rows(&menu)[0].as_ref().is_some_and(|r| !r.pending));
    assert_eq!(
        rows(&menu),
        [
            row("Alpha Theme", ICON_INSTALLED, false, true),
            row("Beta", ICON_DOWNLOAD, false, false),
        ]
    );
    assert!(
        env.home
            .path()
            .join(".emulationstation/themes/es-theme-alpha/theme.xml")
            .exists()
    );
    assert!(crate::app::guis::gui_menu::ext::take_log().is_empty());
}

#[test]
fn the_theme_in_use_is_updated_not_removed_and_reloaded() {
    let env = Env::new();
    let themes = env.home.path().join(".emulationstation/themes");
    std::fs::create_dir_all(themes.join("es-theme-alpha")).unwrap();
    std::fs::create_dir_all(themes.join("es-theme-beta")).unwrap();
    settings::set_string("ThemeSet", "es-theme-alpha");
    let _servers = servers(&env);
    let menu = open_installer();
    {
        let menu = menu.borrow();
        let list = menu.list().borrow();
        let c = list.ilist().entries[0].data.elements[0].component.clone();
        let c = c.borrow();
        let entry = c.as_any().downcast_ref::<ThemeEntry>().unwrap();
        assert!(entry.is_current_theme());
        assert!(
            entry
                .texts()
                .2
                .text()
                .starts_with("\u{f05A}  CURRENT THEME  ")
        );
    }

    // an installed theme not in use: UPDATE and REMOVE
    env.press(KEY_DOWN);
    env.press(KEY_A);
    window::flush_deferred();
    assert_eq!(
        labels(&top_menu()),
        [
            format!("{ICON_DOWNLOAD} UPDATE"),
            format!("{ICON_REMOVE} REMOVE")
        ]
    );
    env.press(KEY_DOWN);
    env.press(KEY_A);
    window::flush_deferred();
    wait_idle();
    pump_until(|| {
        rows(&menu)[1]
            .as_ref()
            .is_some_and(|r| r.icon == ICON_DOWNLOAD)
    });
    assert!(!themes.join("es-theme-beta").exists());
    assert!(crate::app::guis::gui_menu::ext::take_log().is_empty());

    // the theme in use: UPDATE only, and the views reloaded after it
    let mut up = 0;
    while menu.borrow().get_cursor_index() != 0 {
        env.press(crate::core::backend::keycodes::SDLK_UP);
        up += 1;
        assert!(up < 5);
    }
    env.press(KEY_A);
    window::flush_deferred();
    assert_eq!(labels(&top_menu()), [format!("{ICON_DOWNLOAD} UPDATE")]);
    env.press(KEY_A);
    window::flush_deferred();
    wait_idle();
    pump_until(|| !crate::app::guis::gui_menu::ext::take_log().is_empty());
    assert!(themes.join("es-theme-alpha/new.xml").exists());
}

#[test]
fn details_follow_batocera_s_layout() {
    let t = BatoceraTheme {
        name: "x".to_owned(),
        url: "https://github.com/o/es-theme-x".to_owned(),
        author: "ann".to_owned(),
        last_update: "2024-05-01".to_owned(),
        up_to_date: 2,
        size: 12,
        ..BatoceraTheme::default()
    };
    assert_eq!(
        details_text(&t, false, false),
        "\u{f007}  ann  \u{f019}  12Mb\n\u{f073}  2024-05-01  \u{f006} \u{f006} \n\u{f0AC}  https://github.com/o/es-theme-x"
    );
    let bare = BatoceraTheme {
        author: "bob".to_owned(),
        url: "u".to_owned(),
        ..BatoceraTheme::default()
    };
    assert_eq!(
        details_text(&bare, false, false),
        "\u{f007}  bob\n\u{f0AC}  u"
    );
    assert_eq!(
        details_text(&bare, true, false),
        "\u{f05A}  CURRENT THEME  \u{f007}  bob\n\u{f0AC}  u"
    );
    assert_eq!(
        details_text(&bare, false, true),
        "CURRENTLY IN DOWNLOAD QUEUE"
    );
    assert_eq!(
        details_text(&bare, true, true),
        "\u{f05A}  CURRENT THEME  \u{f007}  bob\n\u{f0AC}  u"
    );
}

#[test]
fn rows_and_previews_are_sized_as_batocera_s() {
    let _env = Env::new();
    // 1280x720: the row is 13.2 % of the screen high at least
    let h = item_height();
    assert!(h >= 720.0 * 0.132);
    assert_eq!(
        preview_width_ratio(h, 648.0),
        (h / 648.0 * 1.7777).min(0.24)
    );
    assert_eq!(preview_width_ratio(1000.0, 648.0), 0.24);
    let b = PreviewBox::new("http://127.0.0.1:9/x.jpg", 648.0, h);
    let ratio = preview_width_ratio(h, 648.0);
    assert!((b.get_size().x - 648.0 * (ratio + 0.002)).abs() < 0.01);
    assert_eq!(b.get_size().y, h);
    assert!(b.image().is_loading(), "downloaded when drawn");
}
