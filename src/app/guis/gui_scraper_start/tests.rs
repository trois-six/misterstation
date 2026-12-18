use std::time::{Duration, Instant};

use super::*;
use crate::app::guis::gui_settings::test_util::{labels, options};
use crate::app::guis::test_util::{self, A, B, DOWN, Fixture, LEFT, RIGHT, START};
use crate::app::scrapers::scraper::test_util::TestServer;
use crate::app::scrapers::screen_scraper::test_api_url;
use crate::app::system_data::with_system_vector;
use crate::core::gui_component::BasicComponent;

fn top_msg() -> Option<String> {
    let top = window::peek_gui()?;
    let top = top.borrow();
    let msg = top.as_any().downcast_ref::<GuiMsgBox>()?;
    Some(msg.msg().borrow().text().to_owned())
}

fn top_is<T: 'static>() -> bool {
    window::peek_gui().is_some_and(|g| g.borrow().as_any().is::<T>())
}

/// Four systems: two with a platform, one without, one "ignore".
fn systems(fx: &Fixture) -> Vec<SystemDataRef> {
    let systems = vec![
        fx.system(
            "nes",
            &[PlatformId::NintendoEntertainmentSystem],
            &["Zelda.nes", "Metroid.nes"],
        ),
        fx.system("snes", &[PlatformId::SuperNintendo], &["Mario.nes"]),
        fx.system("homebrew", &[], &["Demo.nes"]),
        fx.system("tools", &[PlatformId::PlatformIgnore], &["Tool.nes"]),
    ];
    with_system_vector(|v| v.extend(systems.iter().cloned()));
    systems
}

fn open() -> Rc<RefCell<GuiScraperStart>> {
    // the ViewController's place
    window::push_gui(gui_component::make(BasicComponent::default()));
    let gui = gui_component::make(GuiScraperStart::new());
    window::push_gui(gui.clone());
    window::flush_deferred();
    gui
}

/// Updates the window until `done`, running the posted functions.
fn pump_until(done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        window::update(16);
        window::flush_deferred();
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn rows_and_defaults() {
    let fx = Fixture::new();
    systems(&fx);
    let gui = open();
    {
        let g = gui.borrow();
        // Batocera: the systems the scraper knows, those with a platform
        assert_eq!(
            g.systems(),
            [("NES".to_owned(), true), ("SNES".to_owned(), true)]
        );
        let menu = g.menu().borrow();
        assert_eq!(menu.title().borrow().text(), "SCRAPE NOW");
        let buttons: Vec<String> = menu
            .buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect();
        assert_eq!(buttons, ["START", "BACK"]);
        let size = menu.get_size();
        assert_eq!(
            menu.get_position(),
            crate::core::math::Vec3::new((1280.0 - size.x) / 2.0, 720.0 * 0.15, 0.0)
        );
    }
    let menu = gui.borrow().menu().clone();
    assert_eq!(
        labels(&menu),
        [
            "GAMES TO SCRAPE FOR",
            "IGNORE RECENTLY SCRAPED GAMES",
            "SYSTEMS INCLUDED"
        ]
    );
    // Batocera's defaults: missing any media, not scraped in 15 days
    assert_eq!(
        options::<i32>(&menu, 0),
        (
            vec![
                "ALL".to_owned(),
                "GAMES MISSING ANY MEDIA".to_owned(),
                "GAMES MISSING ALL MEDIA".to_owned()
            ],
            vec![FILTER_MISSING_ANY_MEDIA]
        )
    );
    assert_eq!(options::<i64>(&menu, 1).1, [15]);
    let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    let prompts = gui.borrow_mut().get_help_prompts();
    assert_eq!(
        prompts[prompts.len() - 2..],
        [p("b", "back"), p("start", "close")]
    );

    // B closes, saving the filters
    let cfg = test_util::keyboard();
    test_util::press(&cfg, LEFT); // ALL
    test_util::press(&cfg, B);
    assert_eq!(window::get_gui_stack_size(), 1);
    assert_eq!(settings::get_int("ScraperMediaFilter"), FILTER_ALL);
    drop(gui);

    // START closes everything above the bottom GUI (the ViewController)
    window::push_gui(gui_component::make(GuiScraperStart::new()));
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), 2);
    test_util::press(&cfg, START);
    assert_eq!(window::get_gui_stack_size(), 1);
}

#[test]
fn the_system_being_browsed_is_preselected() {
    let fx = Fixture::new();
    systems(&fx);
    CURRENT_SYSTEM.with(|c| *c.borrow_mut() = Some("snes".to_owned()));
    let gui = open();
    assert_eq!(
        gui.borrow().systems(),
        [("NES".to_owned(), false), ("SNES".to_owned(), true)]
    );
    CURRENT_SYSTEM.with(|c| *c.borrow_mut() = None);
}

/// Selects the START button (from the first row) and presses it.
fn press_start(cfg: &InputConfig) {
    for _ in 0..3 {
        test_util::press(cfg, DOWN);
    }
    test_util::press(cfg, A);
}

#[test]
fn start_scrapes_the_filtered_games_in_the_background() {
    let fx = Fixture::new();
    let server = TestServer::start(vec![]);
    test_api_url::set(Some(format!("{}/api2", server.base)));
    let systems = systems(&fx);
    let nes = systems[0].get_root_folder();

    // Zelda has every media the settings ask for (image, box, logo)
    let zelda = test_util::child(nes, "Zelda");
    for key in ["image", "thumbnail", "marquee"] {
        let path = format!("{}/nes/images/Zelda-{key}.png", fx.roms);
        std::fs::create_dir_all(format!("{}/nes/images", fx.roms)).unwrap();
        std::fs::write(&path, "x").unwrap();
        zelda.metadata.borrow_mut().set(key, path);
    }
    // Metroid was scraped yesterday
    let metroid = test_util::child(nes, "Metroid");
    metroid
        .metadata
        .borrow_mut()
        .set_scrape_date("ScreenScraper", time_util::now() - 86400);
    let cfg = test_util::keyboard();

    // NES only: nothing to scrape (missing any media, last 15 days)
    CURRENT_SYSTEM.with(|c| *c.borrow_mut() = Some("nes".to_owned()));
    let _gui = open();
    press_start(&cfg);
    pump_until(|| top_msg().is_some());
    assert_eq!(top_msg().unwrap(), "NO GAMES FIT THAT CRITERIA.");
    test_util::press(&cfg, A);
    assert!(top_is::<GuiScraperStart>());
    test_util::press(&cfg, B);
    assert_eq!(window::get_gui_stack_size(), 1);
    test_util::clear_stack();

    // all games, scraped or not: both NES games
    settings::set_int("ScraperMediaFilter", FILTER_ALL);
    settings::set_int("RecentlyScrappedFilter", 0);
    let _gui = open();
    press_start(&cfg);
    pump_until(|| !top_is::<GuiLoading<Vec<usize>>>());
    // the screen closed, the scraper runs
    assert_eq!(window::get_gui_stack_size(), 1);
    pump_until(|| !threaded_scraper::is_running());
    pump_until(|| {
        zelda
            .metadata
            .borrow()
            .get_scrape_date("ScreenScraper")
            .is_some()
    });
    let searched = server
        .requests()
        .iter()
        .filter(|r| r.starts_with("/api2/jeuInfos.php"))
        .count();
    assert_eq!(searched, 2);
    assert_eq!(settings::get_int("RecentlyScrappedFilter"), 0);
    test_api_url::set(None);
    CURRENT_SYSTEM.with(|c| *c.borrow_mut() = None);
}

#[test]
fn the_media_filters() {
    let fx = Fixture::new();
    let dir = format!("{}/x", fx.roms);
    std::fs::create_dir_all(&dir).unwrap();
    let file = format!("{dir}/a.png");
    std::fs::write(&file, "x").unwrap();
    let keys = ["image", "thumbnail"];
    let checks = vec![
        vec![("image", file.clone()), ("thumbnail", file.clone())],
        vec![("image", file.clone())],
        vec![],
    ];

    struct Silent;
    impl GuiLoadingHandler for Silent {
        fn set_text(&self, _text: &str) {}
    }
    let folders = vec![dir.clone()];
    assert_eq!(
        select_by_media(&keys, &folders, FILTER_ALL, &checks, &Silent),
        [0, 1, 2]
    );
    assert_eq!(
        select_by_media(&keys, &folders, FILTER_MISSING_ANY_MEDIA, &checks, &Silent),
        [1, 2]
    );
    assert_eq!(
        select_by_media(&keys, &folders, FILTER_MISSING_ALL_MEDIA, &checks, &Silent),
        [2]
    );
}

#[test]
fn the_scraper_settings_rows() {
    let _fx = Fixture::new();
    let mut s = GuiSettings::new("SCRAPER");
    add_scraper_settings_rows(&mut s);
    let menu = s.menu().clone();
    let rows = labels(&menu);
    for label in [
        "IMAGE SOURCE",
        "BOX SOURCE",
        "LOGO SOURCE",
        "PREFERED REGION",
        "OVERWRITE NAMES",
        "OVERWRITE DESCRIPTIONS",
        "OVERWRITE MEDIAS",
        "VIDEO",
        "FANART",
        "BEZEL (16:9)",
        "BOX BACKSIDE",
        "MAP",
        "MANUAL",
        "INCLUDED SCRAPERS",
        "USERNAME",
        "PASSWORD",
        "CLIENT ID",
        "CLIENT SECRET",
    ] {
        assert!(rows.iter().any(|r| r == label), "{label} in {rows:?}");
    }
    // the accounts: ScreenScraper, IGDB (Batocera's), then HfsDB
    let accounts = rows.iter().position(|r| r == "INCLUDED SCRAPERS").unwrap() + 1;
    assert_eq!(
        rows[accounts..],
        [
            "USERNAME",
            "PASSWORD",
            "CLIENT ID",
            "CLIENT SECRET",
            "USERNAME",
            "PASSWORD"
        ]
    );
    let image = rows.iter().position(|r| r == "IMAGE SOURCE").unwrap();
    let (names, selected) = options::<String>(&menu, image);
    assert_eq!(
        names,
        [
            "SCREENSHOT",
            "TITLE SCREENSHOT",
            "MIX V1",
            "MIX V2",
            "BOX 2D",
            "BOX 3D",
            "FAN ART",
            "NONE"
        ]
    );
    assert_eq!(selected, ["ss"]);
    let included = rows.iter().position(|r| r == "INCLUDED SCRAPERS").unwrap();
    let (engines, ticked) = options::<String>(&menu, included);
    assert_eq!(
        engines,
        [
            "ScreenScraper",
            "TheGamesDB",
            "IGDB",
            "ArcadeDB",
            "MiSTer Artwork",
            "Libretro"
        ]
    );
    // Libretro only when chosen (the owner's decision of 2026-12-18)
    assert_eq!(
        ticked,
        [
            "ScreenScraper",
            "TheGamesDB",
            "IGDB",
            "ArcadeDB",
            "MiSTer Artwork"
        ]
    );

    // saving: the excluded engines; Libretro left as shown changes nothing
    s.save();
    assert_eq!(settings::get_string("DisabledManualScrapers"), "");
    assert_eq!(settings::get_string("EnabledManualScrapers"), "");

    // TheGamesDB: fewer media
    settings::set_string("Scraper", "TheGamesDB");
    let mut s = GuiSettings::new("SCRAPER");
    add_scraper_settings_rows(&mut s);
    let rows = labels(s.menu());
    assert!(!rows.iter().any(|r| r == "VIDEO" || r == "PREFERED REGION"));
    assert!(rows.iter().any(|r| r == "FANART"));
    // ES's SCRAPE RATINGS row stands for COMMUNITY RATING
    assert!(!rows.iter().any(|r| r == "COMMUNITY RATING"));
}

#[test]
fn the_local_databases_rows() {
    let _fx = Fixture::new();
    // MiSTer Artwork: where its databases are (off MiSTer: no
    // installation row, the updater is MiSTer's)
    settings::set_string("Scraper", mister_artwork_scraper::NAME);
    let mut s = GuiSettings::new("SCRAPER");
    add_scraper_settings_rows(&mut s);
    let rows = labels(s.menu());
    assert!(rows.iter().any(|r| r == "DATABASE FOLDER"), "{rows:?}");
    assert!(!rows.iter().any(|r| r == "LOCAL MIRROR"));
    let image = rows.iter().position(|r| r == "IMAGE SOURCE").unwrap();
    assert_eq!(
        options::<String>(s.menu(), image).0,
        ["SCREENSHOT", "TITLE SCREENSHOT", "BOX 2D", "NONE"]
    );

    // Libretro: its mirror, and its databases updated on request
    settings::set_string("Scraper", libretro_scraper::NAME);
    let mut s = GuiSettings::new("SCRAPER");
    add_scraper_settings_rows(&mut s);
    let rows = labels(s.menu());
    let mirror = rows.iter().position(|r| r == "LOCAL MIRROR").unwrap();
    assert_eq!(rows[mirror + 1], "UPDATE THE DATABASES");
    assert!(!rows.iter().any(|r| r == "DATABASE FOLDER"));
    // nothing saved yet: nothing to update, no network used
    update_libretro_databases();
    pump_until(|| top_msg().is_some());
    assert!(
        top_msg()
            .unwrap()
            .starts_with("NO LIBRETRO DATABASE TO UPDATE")
    );
}

/// The menu of the top GUI, Batocera's tabbed scraper screen.
fn screen_menu() -> Rc<RefCell<MenuComponent>> {
    let top = window::peek_gui().unwrap();
    let top = top.borrow();
    top.as_any()
        .downcast_ref::<GuiSettings>()
        .expect("the scraper screen")
        .menu()
        .clone()
}

fn buttons(menu: &Rc<RefCell<MenuComponent>>) -> Vec<String> {
    menu.borrow()
        .buttons()
        .iter()
        .map(|b| b.borrow().get_text().to_owned())
        .collect()
}

/// Batocera 43.1's scraper screen: SCRAPE, OPTIONS and ACCOUNTS tabs,
/// each rebuilt when shown; SCRAPE NOW on the first only; BACK and CLOSE
/// in the help bar.
#[test]
fn batocera_s_tabbed_screen() {
    let fx = Fixture::new();
    systems(&fx);
    // the ViewController's place
    window::push_gui(gui_component::make(BasicComponent::default()));
    open_batocera();
    window::flush_deferred();
    let menu = screen_menu();
    assert_eq!(menu.borrow().title().borrow().text(), "SCRAPER");
    assert_eq!(
        labels(&menu),
        [
            "SCRAPE FROM",
            "GAMES TO SCRAPE FOR",
            "IGNORE RECENTLY SCRAPED GAMES",
            "SYSTEMS INCLUDED"
        ]
    );
    assert_eq!(
        options::<String>(&menu, 0).1,
        [settings::get_string("Scraper")]
    );
    assert_eq!(options::<i32>(&menu, 1).1, [FILTER_MISSING_ANY_MEDIA]);
    assert_eq!(options::<i64>(&menu, 2).1, [15]);
    assert_eq!(buttons(&menu), ["SCRAPE NOW", "BACK"]);
    let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    let prompts = window::peek_gui().unwrap().borrow_mut().get_help_prompts();
    assert_eq!(prompts, [p("b", "back"), p("start", "close")]);

    // OPTIONS: the configured scraper's settings, COMMUNITY RATING among
    // them; BACK only
    let cfg = test_util::keyboard();
    test_util::press(&cfg, RIGHT);
    window::flush_deferred();
    let rows = labels(&menu);
    for label in [
        "IMAGE SOURCE",
        "OVERWRITE MEDIAS",
        "COMMUNITY RATING",
        "FANART",
        "INCLUDED SCRAPERS",
    ] {
        assert!(rows.iter().any(|r| r == label), "{label} in {rows:?}");
    }
    assert!(!rows.iter().any(|r| r == "SCRAPE FROM" || r == "CLIENT ID"));
    assert_eq!(buttons(&menu), ["BACK"]);

    // ACCOUNTS
    test_util::press(&cfg, RIGHT);
    window::flush_deferred();
    assert_eq!(
        labels(&menu),
        [
            "USERNAME",
            "PASSWORD",
            "CLIENT ID",
            "CLIENT SECRET",
            "USERNAME",
            "PASSWORD"
        ]
    );

    // back to SCRAPE: built again
    test_util::press(&cfg, LEFT);
    test_util::press(&cfg, LEFT);
    window::flush_deferred();
    assert_eq!(labels(&menu)[0], "SCRAPE FROM");
    assert_eq!(buttons(&menu), ["SCRAPE NOW", "BACK"]);

    // B closes; START closes everything
    test_util::press(&cfg, B);
    assert_eq!(window::get_gui_stack_size(), 1);
    open_batocera();
    window::flush_deferred();
    test_util::press(&cfg, START);
    assert_eq!(window::get_gui_stack_size(), 1);
}

/// Batocera's SCRAPE tab: SCRAPE NOW scrapes the filtered games and
/// closes the screen; the filters are saved.
#[test]
fn batocera_s_scrape_now() {
    let fx = Fixture::new();
    let server = TestServer::start(vec![]);
    test_api_url::set(Some(format!("{}/api2", server.base)));
    systems(&fx);
    settings::set_int("ScraperMediaFilter", FILTER_ALL);
    settings::set_int("RecentlyScrappedFilter", 0);
    CURRENT_SYSTEM.with(|c| *c.borrow_mut() = Some("nes".to_owned()));
    window::push_gui(gui_component::make(BasicComponent::default()));
    open_batocera();
    window::flush_deferred();
    let cfg = test_util::keyboard();
    // the SCRAPE NOW button, below the four rows
    for _ in 0..4 {
        test_util::press(&cfg, DOWN);
    }
    test_util::press(&cfg, A);
    pump_until(|| !top_is::<GuiLoading<Vec<usize>>>());
    assert_eq!(window::get_gui_stack_size(), 1);
    pump_until(|| !threaded_scraper::is_running());
    let searched = server
        .requests()
        .iter()
        .filter(|r| r.starts_with("/api2/jeuInfos.php"))
        .count();
    assert_eq!(searched, 2);
    assert_eq!(settings::get_int("ScraperMediaFilter"), FILTER_ALL);
    test_api_url::set(None);
    CURRENT_SYSTEM.with(|c| *c.borrow_mut() = None);
}

/// Batocera: the box source can't be the picture the image source takes
/// (BOX 2D leaves BOX SOURCE while the image is BOX 2D, and comes back).
#[test]
fn the_box_source_leaves_out_the_image_source() {
    let _fx = Fixture::new();
    settings::set_string("ScrapperImageSrc", "mixrbv2");
    let mut s = GuiSettings::new("SCRAPER");
    add_scraper_settings_rows(&mut s);
    let menu = s.menu().clone();
    window::push_gui(gui_component::make(s));
    window::flush_deferred();
    let rows = labels(&menu);
    assert_eq!(rows[0], "IMAGE SOURCE");
    assert_eq!(rows[1], "BOX SOURCE");
    let cfg = test_util::keyboard();
    // MIX V2 -> BOX 2D
    test_util::press(&cfg, RIGHT);
    assert_eq!(options::<String>(&menu, 0).1, ["box-2D"]);
    assert_eq!(options::<String>(&menu, 1).0, ["NONE", "BOX 3D"]);
    // BOX 2D -> BOX 3D: BOX 2D back (last), BOX 3D out
    test_util::press(&cfg, RIGHT);
    assert_eq!(options::<String>(&menu, 1).0, ["NONE", "BOX 2D"]);
    test_util::clear_stack();
}
