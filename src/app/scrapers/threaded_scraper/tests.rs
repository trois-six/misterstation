use std::time::{Duration, Instant};

use super::*;
use crate::app::guis::test_util::{self, Fixture};
use crate::app::platform_id::PlatformId;
use crate::app::scrapers::scraper::test_util::{TestRoute, TestServer};
use crate::app::scrapers::screen_scraper::test_api_url;
use crate::core::settings;

/// Runs the UI thread's posted functions until the run ends.
fn wait_for_run_end() {
    crate::test_support::run_posted_until(|| {
        !is_running() && UI_RUNS.with(|r| r.borrow().is_empty())
    });
}

fn game_xml(base: &str) -> String {
    format!(
        r#"<Data><jeu id="7">
          <noms><nom region="us">Super Zelda</nom></noms>
          <synopsis><synopsis langue="en">A quest.</synopsis></synopsis>
          <medias><media type="box-2D" region="us" format="png">{base}/box.png</media></medias>
        </jeu></Data>"#
    )
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let img = image::DynamicImage::ImageRgba8(image::RgbaImage::new(width, height));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn searches(games: &[FileDataRef]) -> Vec<ScrapeSearch> {
    games
        .iter()
        .map(|g| ScrapeSearch {
            params: ScraperSearchParams {
                system: g.get_system(),
                game: g.clone(),
                name_override: String::new(),
                is_manual_scrape: false,
            },
            overwrite_medias: true,
        })
        .collect()
}

/// The text of the message box on top, if any.
fn top_msg() -> Option<String> {
    let top = window::peek_gui()?;
    let top = top.borrow();
    let msg = top.as_any().downcast_ref::<GuiMsgBox>()?;
    Some(msg.msg().borrow().text().to_owned())
}

#[test]
fn background_scraping_imports_the_first_results() {
    let fx = Fixture::new();
    settings::set_string("ScrapperImageSrc", "box-2D");
    settings::set_string("ScrapperThumbSrc", "");
    settings::set_string("ScrapperLogoSrc", "");
    let system = fx.system(
        "nes",
        &[PlatformId::NintendoEntertainmentSystem],
        &["Zelda.nes", "Unknown.nes"],
    );
    let zelda = test_util::child(system.get_root_folder(), "Zelda");
    let unknown = test_util::child(system.get_root_folder(), "Unknown");
    unknown.metadata.borrow_mut().set("name", "Mine");

    let server = TestServer::start_with(vec![
        TestRoute::ok("/box.png", png(8, 4)),
        TestRoute::ok("/api2/jeuInfos.php?", game_xml("{base}")).times(1),
    ]);
    test_api_url::set(Some(format!("{}/api2", server.base)));

    assert!(!is_running());
    start(searches(&[zelda.clone(), unknown.clone()]));
    assert!(is_running());
    // a second start is ignored
    start(searches(std::slice::from_ref(&zelda)));
    wait_for_run_end();
    test_api_url::set(None);

    let md = zelda.metadata.borrow();
    assert_eq!(md.get("name"), "Super Zelda");
    assert_eq!(md.get("desc"), "A quest.");
    let image = format!("{}/nes/images/Zelda-image.png", fx.roms);
    assert_eq!(md.get("image"), image);
    assert!(std::path::Path::new(&image).exists());
    assert!(md.get_scrape_date("ScreenScraper").is_some());
    drop(md);

    // not found: only the scrape date
    let md = unknown.metadata.borrow();
    assert_eq!(md.get("name"), "Mine");
    assert!(md.get_scrape_date("ScreenScraper").is_some());
    drop(md);

    // the searches went one at a time (one thread without an account)
    let requests = server.requests();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.starts_with("/api2/jeuInfos.php"))
            .count(),
        2
    );
    assert!(!requests.iter().any(|r| r.contains("ssuserInfos")));

    // the run wrote its system's gamelist once, at its end (MiSTerStation,
    // Degauss parity); a second run keeps the first one as a backup
    crate::app::gamelist::wait_for_gamelist_writes();
    let gamelist = system.get_gamelist_path(true);
    let text = std::fs::read_to_string(&gamelist).unwrap();
    assert!(text.contains("<name>Super Zelda</name>"), "{text}");
    let folder = crate::core::utils::file_system_util::get_parent(&gamelist);
    let backups = || {
        std::fs::read_dir(&folder)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| {
                n.starts_with("gamelist.xml.")
                    && std::path::Path::new(n)
                        .extension()
                        .is_some_and(|e| e == "bak")
            })
            .count()
    };
    assert_eq!(backups(), 0);
    let server = TestServer::start_with(vec![
        TestRoute::ok("/box.png", png(8, 4)),
        TestRoute::ok("/api2/jeuInfos.php?", game_xml("{base}")),
    ]);
    test_api_url::set(Some(format!("{}/api2", server.base)));
    unknown.metadata.borrow_mut().set("desc", "edited");
    start(searches(std::slice::from_ref(&unknown)));
    wait_for_run_end();
    test_api_url::set(None);
    crate::app::gamelist::wait_for_gamelist_writes();
    assert_eq!(backups(), 1);
}

#[test]
fn fatal_errors_stop_the_run() {
    let fx = Fixture::new();
    let system = fx.system(
        "nes",
        &[PlatformId::NintendoEntertainmentSystem],
        &["A.nes", "B.nes", "C.nes"],
    );
    let games = system.get_root_folder().get_children().clone();
    let server = TestServer::start_with(vec![
        TestRoute::ok("/api2/jeuInfos.php", "Erreur de login").status(403),
    ]);
    test_api_url::set(Some(format!("{}/api2", server.base)));
    start(searches(&games));
    wait_for_run_end();
    test_api_url::set(None);
    assert_eq!(top_msg().unwrap(), "SCRAPE FAILED : Erreur de login");
    // the run stopped at the first game
    assert_eq!(server.requests().len(), 1);
    for game in &games {
        assert!(
            game.metadata
                .borrow()
                .get_scrape_date("ScreenScraper")
                .is_none()
        );
    }
}

#[test]
fn other_errors_skip_the_game_and_stop_ends_the_run() {
    let fx = Fixture::new();
    let system = fx.system(
        "nes",
        &[PlatformId::NintendoEntertainmentSystem],
        &["A.nes", "B.nes"],
    );
    let games = system.get_root_folder().get_children().clone();
    let server = TestServer::start_with(vec![
        TestRoute::ok("/api2/jeuInfos.php", "busy").status(500),
    ]);
    test_api_url::set(Some(format!("{}/api2", server.base)));
    start(searches(&games));
    wait_for_run_end();
    assert!(top_msg().is_none());
    assert_eq!(server.requests().len(), 2);

    // stop: the workers end before their next game
    start(searches(&games));
    stop();
    wait_for_run_end();
    assert!(server.requests().len() <= 3);
    test_api_url::set(None);
    // nothing to stop
    stop();
}

#[test]
fn stop_ends_a_wait_for_a_busy_server() {
    // Batocera bug fixed: a long Retry-After held the worker until then
    let fx = Fixture::new();
    let system = fx.system(
        "nes",
        &[PlatformId::NintendoEntertainmentSystem],
        &["A.nes", "B.nes"],
    );
    let games = system.get_root_folder().get_children().clone();
    let server = TestServer::start_with(vec![
        TestRoute::ok("/api2/jeuInfos.php", "busy")
            .status(429)
            .header("Retry-After", "300"),
    ]);
    test_api_url::set(Some(format!("{}/api2", server.base)));
    start(searches(&games));
    // the worker waits for the retry
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || !server
            .requests()
            .is_empty()),
        "no request"
    );
    std::thread::sleep(Duration::from_millis(50));
    let start = Instant::now();
    stop();
    wait_for_run_end();
    // far below the 300 s retry
    assert!(start.elapsed() < crate::test_support::WAIT);
    test_api_url::set(None);
    // the game was neither retried nor marked scraped
    assert_eq!(server.requests().len(), 1);
    for game in &games {
        assert!(
            game.metadata
                .borrow()
                .get_scrape_date("ScreenScraper")
                .is_none()
        );
    }
}

#[test]
fn applying_a_result() {
    let fx = Fixture::new();
    let system = fx.system(
        "nes",
        &[PlatformId::NintendoEntertainmentSystem],
        &["Metroid.nes"],
    );
    let game = test_util::child(system.get_root_folder(), "Metroid");
    game.metadata.borrow_mut().set("favorite", "true");

    let mut result = ScraperSearchResult::with_scraper("TheGamesDB");
    result.mdl.set("name", "Metroid (Scraped)");
    result.mdl.set("rating", "-1");
    apply_scraped_result(
        &game,
        "ScreenScraper",
        Some(&result),
        Some("abc".to_owned()),
    );
    let md = game.metadata.borrow();
    assert_eq!(md.get("name"), "Metroid (Scraped)");
    assert_eq!(md.get("favorite"), "true");
    assert_eq!(md.get("md5"), "abc");
    // the date of the engine that gave the result
    assert!(md.get_scrape_date("TheGamesDB").is_some());
    assert!(md.get_scrape_date("ScreenScraper").is_none());
    drop(md);

    // a result without name: the date only
    let empty = ScraperSearchResult::new();
    apply_scraped_result(&game, "ScreenScraper", Some(&empty), None);
    assert_eq!(game.metadata.borrow().get("name"), "Metroid (Scraped)");
    assert!(
        game.metadata
            .borrow()
            .get_scrape_date("ScreenScraper")
            .is_some()
    );

    assert!(is_fatal_error(Some(403)));
    assert!(is_fatal_error(Some(430)));
    assert!(is_fatal_error(Some(DISK_ERROR)));
    assert!(!is_fatal_error(Some(500)));
    assert!(!is_fatal_error(None));
}

/// A request in progress is polled without waking the main loop: it may
/// wait for events between two looks; the request's end wakes it.
#[test]
fn engines_of_the_ui_thread_let_the_main_loop_wait() {
    use std::io::{Read, Write};
    let fx = Fixture::new();
    settings::set_string("Scraper", "ArcadeDB");
    let system = fx.system("mame", &[PlatformId::Arcade], &["sf2.zip"]);
    let games = system.get_root_folder().get_children().clone();
    // a server answering when told to
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (answer, release) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let _ = s.read(&mut buf);
        release.recv().unwrap();
        let body = r#"{"release":4,"result":[]}"#;
        let _ = s.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        );
    });
    test_api_url::set(Some(format!("{base}/api2")));
    start(searches(&games));
    // the power saver on only while the step polls: a wake-up pushed then
    // would show (the wake descriptor is shared with the other tests)
    settings::set_string("PowerSaverMode", "instant");
    power_saver::set_state(true);
    let on = power_saver::get_state();
    // still in progress: posted again, quietly
    let mut polls = Vec::new();
    for _ in 0..3 {
        let Some(mut posted) = window::take_posted() else {
            polls.push(None);
            continue;
        };
        window::process_posted_functions(&mut posted);
        polls.push(Some(power_saver::take_refresh_event()));
    }
    // the request's end wakes the main loop by itself (UI_POLL_MS is only
    // a safety net)
    answer.send(()).unwrap();
    let woken =
        crate::test_support::wait_until(crate::test_support::WAIT, power_saver::take_refresh_event);
    power_saver::set_state(false);
    settings::set_string("PowerSaverMode", "disabled");
    // (the run ends before the checks, so a failure leaves none behind)
    wait_for_run_end();
    test_api_url::set(None);
    server.join().unwrap();
    assert!(on);
    assert_eq!(polls, [Some(false); 3]);
    assert!(woken);
}

#[test]
fn engines_of_the_ui_thread_scrape_one_game_at_a_time() {
    let fx = Fixture::new();
    settings::set_string("Scraper", "ArcadeDB");
    let system = fx.system("mame", &[PlatformId::Arcade], &["sf2.zip", "dkong.zip"]);
    let games = system.get_root_folder().get_children().clone();
    let server = TestServer::start_with(vec![
        TestRoute::ok(
            "/service_scraper.php?ajax=query_mame&lang=en&use_parent=1&game_name=sf2",
            r#"{"release":4,"result":[{"index":0,"game_name":"sf2","title":"Street Fighter II","history":"A fight."}]}"#,
        ),
        TestRoute::ok("/service_scraper.php", r#"{"release":4,"result":[]}"#),
    ]);
    test_api_url::set(Some(format!("{}/api2", server.base)));
    start(searches(&games));
    assert!(is_running());
    wait_for_run_end();
    test_api_url::set(None);

    let by_path = |name: &str| {
        games
            .iter()
            .find(|g| g.get_path().ends_with(name))
            .unwrap()
            .clone()
    };
    let sf2 = by_path("sf2.zip");
    assert_eq!(sf2.metadata.borrow().get("name"), "Street Fighter II");
    assert!(sf2.metadata.borrow().get_scrape_date("ArcadeDB").is_some());
    // not found: its name kept, the date set
    let dkong = by_path("dkong.zip");
    assert_eq!(
        dkong.metadata.borrow().get("name"),
        "Donkey Kong (US set 1)"
    );
    assert!(
        dkong
            .metadata
            .borrow()
            .get_scrape_date("ArcadeDB")
            .is_some()
    );
    assert_eq!(server.requests().len(), 2);
}
