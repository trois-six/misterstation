use super::test_util::*;
use super::*;
use crate::app::platform_id::PlatformId;

/// A request finishing after `left` updates.
struct Fake {
    base: AsyncHandleBase,
    left: u32,
    fail: bool,
    results: ScraperResults,
    queue: Option<WeakScraperRequestQueue>,
    give_result: bool,
}

impl Fake {
    fn new(results: &ScraperResults, left: u32, fail: bool, give_result: bool) -> Self {
        Self {
            base: AsyncHandleBase::new(),
            left,
            fail,
            results: results.clone(),
            queue: None,
            give_result,
        }
    }
}

impl AsyncHandle for Fake {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }
    fn update(&mut self) {
        if self.left > 0 {
            self.left -= 1;
            return;
        }
        if self.fail {
            self.base.set_error("boom");
            return;
        }
        if self.give_result {
            let mut r = ScraperSearchResult::new();
            r.mdl
                .set("name", format!("game {}", self.results.borrow().len()));
            self.results.borrow_mut().push(r);
        }
        self.base.set_status(AsyncHandleStatus::Done);
        // a list request pushes more requests
        if let Some(queue) = self.queue.take().and_then(|q| q.upgrade()) {
            queue
                .borrow_mut()
                .push_back(Box::new(Fake::new(&self.results, 0, false, true)));
        }
    }
}

impl ScraperRequest for Fake {}

#[test]
fn search_handle_states() {
    // no request: done at the first update
    let mut handle = ScraperSearchHandle::new();
    assert_eq!(handle.get_status_string(), "in progress");
    assert_eq!(handle.status(), AsyncHandleStatus::Done);
    assert!(handle.get_results().is_empty());

    // requests run one after the other, pushed requests included
    let mut handle = ScraperSearchHandle::new();
    let results = handle.results().clone();
    let mut list = Fake::new(&results, 1, false, false);
    list.queue = Some(Rc::downgrade(handle.request_queue()));
    handle
        .request_queue()
        .borrow_mut()
        .push_back(Box::new(list));
    assert_eq!(handle.status(), AsyncHandleStatus::InProgress);
    assert_eq!(handle.status(), AsyncHandleStatus::InProgress); // first done, second queued
    assert_eq!(handle.request_queue().borrow().len(), 1);
    assert_eq!(handle.status(), AsyncHandleStatus::Done);
    assert_eq!(handle.get_results().len(), 1);

    // Batocera: the first request with results ends the search
    let mut handle = ScraperSearchHandle::new();
    for give_result in [false, true, true] {
        let results = handle.results().clone();
        handle
            .request_queue()
            .borrow_mut()
            .push_back(Box::new(Fake::new(&results, 0, false, give_result)));
    }
    assert_eq!(handle.status(), AsyncHandleStatus::InProgress);
    assert_eq!(handle.status(), AsyncHandleStatus::Done);
    assert_eq!(handle.get_results().len(), 1);
    assert!(handle.request_queue().borrow().is_empty());

    // an error empties the queue and is propagated
    let mut handle = ScraperSearchHandle::new();
    for fail in [true, false] {
        let results = handle.results().clone();
        handle
            .request_queue()
            .borrow_mut()
            .push_back(Box::new(Fake::new(&results, 0, fail, true)));
    }
    assert_eq!(handle.status(), AsyncHandleStatus::Error);
    assert_eq!(handle.get_status_string(), "boom");
    assert!(handle.request_queue().borrow().is_empty());
    // ES bug fixed: updating it again keeps the error (ES: done)
    assert_eq!(handle.status(), AsyncHandleStatus::Error);
    assert_eq!(handle.get_status_string(), "boom");

    // wait() blocks until done
    let mut handle = ScraperSearchHandle::new();
    let results = handle.results().clone();
    handle
        .request_queue()
        .borrow_mut()
        .push_back(Box::new(Fake::new(&results, 3, false, true)));
    assert_eq!(handle.wait(), AsyncHandleStatus::Done);
    assert_eq!(handle.get_results().len(), 1);
}

#[test]
fn registry_and_settings() {
    let _home = home();
    // Batocera: the engines of scraper_engine after (HfsDB needs an account),
    // then MiSTerStation's local databases
    assert_eq!(
        get_scraper_list(),
        vec![
            "ScreenScraper",
            "TheGamesDB",
            "IGDB",
            "ArcadeDB",
            "MiSTer Artwork",
            "Libretro"
        ]
    );
    assert!(reads_local_files("Libretro") && !reads_local_files("ScreenScraper"));
    assert!(is_valid_configured_scraper());
    assert_eq!(Scraper::get("").unwrap().name, "TheGamesDB");
    assert_eq!(Scraper::get("ScreenScraper").unwrap().name, "ScreenScraper");
    settings::set_string("Scraper", "Mamedb");
    assert!(!is_valid_configured_scraper());
    assert!(Scraper::get("").is_none());

    // an unknown scraper gives a search without requests
    let (system, game) = game(
        "nes",
        &[PlatformId::NintendoEntertainmentSystem],
        "/roms/a.nes",
    );
    let mut handle = start_scraper_search(&params(&system, &game, ""));
    assert!(handle.request_queue().borrow().is_empty());
    assert_eq!(handle.status(), AsyncHandleStatus::Done);
    assert!(handle.get_results().is_empty());
    settings::set_string("Scraper", "TheGamesDB");
}

/// Libretro is asked by a manual search only when ticked or selected (the
/// owner's decision of 2026-12-18); every other engine as in Batocera.
#[test]
fn libretro_joins_manual_searches_only_when_chosen() {
    let _home = home();
    let set = |disabled: &str, enabled: &str, selected: &str| {
        settings::set_string(DISABLED_MANUAL_SCRAPERS, disabled);
        settings::set_string(ENABLED_MANUAL_SCRAPERS, enabled);
        settings::set_string("Scraper", selected);
    };
    // the defaults: MiSTer Artwork in, Libretro out
    set("", "", "ScreenScraper");
    assert!(in_manual_search("ScreenScraper") && in_manual_search("MiSTer Artwork"));
    assert!(!in_manual_search("Libretro"));
    // the selected engine, or ticked
    set("", "", "Libretro");
    assert!(in_manual_search("Libretro"));
    set("", "IGDB;Libretro", "ScreenScraper");
    assert!(in_manual_search("Libretro"));
    // Batocera's exclusions win, as saved before (Libretro named: out)
    set("TheGamesDB;Libretro", "Libretro", "Libretro");
    assert!(!in_manual_search("Libretro") && !in_manual_search("TheGamesDB"));
    set("TheGamesDB", "", "ScreenScraper");
    assert!(!in_manual_search("TheGamesDB") && in_manual_search("IGDB"));
    set("", "", "TheGamesDB");

    let row = |n: &str, shown: bool, now: bool| (n.to_owned(), shown, now);
    // untouched: Batocera's exclusions; Libretro keeps what was saved
    assert_eq!(
        manual_scrapers_to_save(
            &[
                row("ScreenScraper", true, true),
                row("TheGamesDB", true, false),
                row("Libretro", false, false)
            ],
            "Libretro",
            "",
        ),
        ("TheGamesDB;Libretro".to_owned(), String::new())
    );
    assert_eq!(
        manual_scrapers_to_save(&[row("Libretro", true, true)], "", ""),
        (String::new(), String::new())
    );
    // ticked, unticked
    assert_eq!(
        manual_scrapers_to_save(&[row("Libretro", false, true)], "Libretro", "Other"),
        (String::new(), "Other;Libretro".to_owned())
    );
    assert_eq!(
        manual_scrapers_to_save(&[row("Libretro", true, false)], "", "Libretro"),
        ("Libretro".to_owned(), String::new())
    );
}

#[test]
fn queries_copy_the_game() {
    let _home = home();
    let (system, game) = game_in(
        "snes",
        &[PlatformId::SuperNintendo],
        "/roms/snes",
        "/roms/snes/Super Mario World (USA).sfc",
    );
    {
        let mut md = game.metadata.borrow_mut();
        md.set("image", "/roms/snes/images/a.png");
        md.set("fanart", "/roms/snes/images/a-fanart.jpg");
        md.set("md5", "abc");
    }
    let query = ScraperQuery::new(&params(&system, &game, "mario"));
    assert_eq!(query.system_name, "snes");
    assert_eq!(query.platform_ids, [PlatformId::SuperNintendo]);
    assert_eq!(query.media_root, "/roms/snes");
    assert_eq!(query.path, "/roms/snes/Super Mario World (USA).sfc");
    assert_eq!(query.file_name, "Super Mario World (USA).sfc");
    assert_eq!(query.clean_name, "Super Mario World");
    assert_eq!(query.name_override, "mario");
    assert_eq!(query.rom.cached_md5, "abc");
    assert!(query.rom.from_zip_contents);
    assert_eq!(query.media_path("image"), "/roms/snes/images/a.png");
    assert_eq!(query.media_path("fanart"), "/roms/snes/images/a-fanart.jpg");
    assert_eq!(query.media_path("video"), "");
}

#[test]
fn results_and_media() {
    let mut r = ScraperSearchResult::with_scraper("ScreenScraper");
    assert!(!r.has_media());
    r.set_url("image", "http://a/i.png", ".png");
    assert_eq!(r.image_url, "http://a/i.png");
    assert_eq!(r.media_url("image"), Some(("http://a/i.png", ".png")));
    r.set_url("video", "http://a/v", "");
    assert_eq!(r.media_url("video"), Some(("http://a/v", "")));
    assert!(r.has_media());
    r.clear_url("image");
    r.clear_url("video");
    assert!(!r.has_media());
    assert_eq!(r.media_url("video"), None);

    assert_eq!(media_kind("thumbnail").unwrap().suffix, "thumb");
    assert_eq!(media_kind("boxart").unwrap().suffix, "box");
    assert_eq!(media_kind("video").unwrap().folder, "videos");
    assert_eq!(media_kind("manual").unwrap().folder, "manuals");
    assert_eq!(media_kind("magazine").unwrap().folder, "magazines");
    assert_eq!(media_kind("fanart").unwrap().resize, MediaResize::Screen);
    assert_eq!(media_kind("map").unwrap().resize, MediaResize::None);
    assert!(media_kind("name").is_none());
}

#[test]
fn url_and_file_helpers() {
    assert_eq!(url_extension("https://x/boxart/1.png"), ".png");
    assert_eq!(
        url_extension("https://x/media.php?gameid=1&media=box-2D"),
        ".php"
    );
    assert_eq!(url_extension("https://x/a?b=c.d"), "");
    assert_eq!(url_extension("https://x.y/a"), "");
    assert_eq!(url_extension("https://x/.hidden"), "");

    assert_eq!(content_type_extension("image/png").as_deref(), Some(".png"));
    assert_eq!(
        content_type_extension("image/jpeg").as_deref(),
        Some(".jpg")
    );
    assert_eq!(
        content_type_extension("Image/SVG+XML; charset=x").as_deref(),
        Some(".svg")
    );
    assert_eq!(content_type_extension("video/mp4").as_deref(), Some(".mp4"));
    assert_eq!(
        content_type_extension("video/quicktime").as_deref(),
        Some(".mov")
    );
    assert_eq!(content_type_extension("application/pdf"), None);
    assert_eq!(content_type_extension("image/"), None);

    assert_eq!(change_extension("/a/b-image.jpg", ".png"), "/a/b-image.png");
    assert_eq!(change_extension("/a.d/b-image", ".png"), "/a.d/b-image.png");

    // ScreenScraper scales the pictures to resize (not the maps)
    let ss = "https://www.screenscraper.fr/api2/mediaJeu.php?gameid=3&media=box-2D(us)";
    assert_eq!(
        sized_media_url(ss, "/r/images/a-image.png", 640, 0),
        format!("{ss}&maxwidth=640")
    );
    assert_eq!(
        sized_media_url(ss, "/r/images/a-image.jpg", 0, 300),
        format!("{ss}&maxheight=300")
    );
    assert_eq!(
        sized_media_url(ss, "/r/images/a-fanart.jpg", 1280, 720),
        format!("{ss}&maxwidth=1280&maxheight=720")
    );
    assert_eq!(sized_media_url(ss, "/r/images/a.jpg", 0, 0), ss);
    assert_eq!(sized_media_url(ss, "/r/videos/a-video.mp4", 640, 0), ss);
    let map = "https://www.screenscraper.fr/media.php?media=map";
    assert_eq!(sized_media_url(map, "/r/images/a-map.png", 640, 0), map);
    assert_eq!(
        sized_media_url("https://cdn/a.png", "/r/images/a-image.png", 640, 0),
        "https://cdn/a.png"
    );

    assert_eq!(
        remove_html_tags("<html><body> Closed <br>today</body></html>"),
        "Closed \ntoday"
    );
}

#[test]
fn over_quota_retries() {
    use TooManyRequests::{GiveUp, LimitExceeded, Retry};
    let mut q = OverQuota::new();
    assert_eq!(q.poll(), None);
    // 15 s, 5 tries
    assert_eq!(q.on_too_many_requests(None, false), Retry);
    assert_eq!(q.poll(), Some(false));
    q.until = Some(Instant::now());
    assert_eq!(q.poll(), Some(true));
    assert_eq!(q.poll(), None);
    for _ in 0..3 {
        assert_eq!(q.on_too_many_requests(None, false), Retry);
    }
    assert_eq!(q.on_too_many_requests(None, false), GiveUp);

    // Retry-After: after that delay, as many tries (upstream e0048caf:
    // Batocera retried once)
    let mut q = OverQuota::new();
    assert_eq!(
        q.on_too_many_requests(Some(Duration::from_secs(2)), false),
        Retry
    );
    assert_eq!(q.delay, Duration::from_secs(2));
    assert_eq!(
        q.on_too_many_requests(Some(Duration::from_secs(2)), false),
        Retry
    );

    // a manual search: a wait over 2 s is an error (upstream 8daf3899),
    // the 15 s without Retry-After included
    let mut q = OverQuota::new();
    assert_eq!(
        q.on_too_many_requests(Some(Duration::from_secs(3)), true),
        LimitExceeded
    );
    let mut q = OverQuota::new();
    assert_eq!(q.on_too_many_requests(None, true), LimitExceeded);
    let mut q = OverQuota::new();
    assert_eq!(
        q.on_too_many_requests(Some(Duration::from_secs(2)), true),
        Retry
    );
    // waiting sleeps until the deadline only
    q.until = Some(Instant::now() + Duration::from_millis(5));
    let start = Instant::now();
    assert!(q.wait());
    assert!(start.elapsed() >= Duration::from_millis(4));
}

#[test]
fn over_quota_waits_are_bounded_and_can_be_stopped() {
    // Batocera bug fixed: any Retry-After was waited for
    let mut q = OverQuota::new();
    assert_eq!(
        q.on_too_many_requests(Some(MAX_RETRY_AFTER), false),
        TooManyRequests::Retry
    );
    let mut q = OverQuota::new();
    assert_eq!(
        q.on_too_many_requests(Some(MAX_RETRY_AFTER + Duration::from_secs(1)), false),
        TooManyRequests::GiveUp
    );
    assert_eq!(q.until, None);

    // a stopped run ends the wait
    let stop = Arc::new(AtomicBool::new(false));
    set_wait_cancel(Some(stop.clone()));
    let mut q = OverQuota::new();
    assert_eq!(
        q.on_too_many_requests(Some(MAX_RETRY_AFTER), false),
        TooManyRequests::Retry
    );
    let stopper = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            stop.store(true, Ordering::Release);
        })
    };
    let start = Instant::now();
    assert!(q.wait());
    // far below MAX_RETRY_AFTER
    assert!(start.elapsed() < crate::test_support::WAIT);
    stopper.join().unwrap();
    set_wait_cancel(None);
    assert!(!wait_cancelled());
}

/// The requests polled by the UI thread wake the main loop when they end;
/// a background worker's, which it blocks on, do not.
#[test]
fn ui_thread_requests_wake_the_main_loop() {
    assert!(request_options().wake_ui_when_done);
    std::thread::spawn(|| {
        set_wait_cancel(Some(Arc::new(AtomicBool::new(false))));
        assert!(!request_options().wake_ui_when_done);
    })
    .join()
    .unwrap();
}

/// A request with a dependency: the answer is the dependency's path.
struct Dependent {
    base: String,
    dependency: Option<Option<Vec<u8>>>,
    processed: Rc<RefCell<Vec<String>>>,
}

impl ScraperHttpProcess for Dependent {
    fn pre_process(&mut self, content: &[u8]) -> Option<String> {
        Some(format!("{}{}", self.base, String::from_utf8_lossy(content)))
    }
    fn set_dependency(&mut self, content: Option<Vec<u8>>) {
        self.dependency = Some(content);
    }
    fn process(&mut self, _: &mut AsyncHandleBase, content: &[u8], _: &ScraperResults) {
        let dependency = match &self.dependency {
            Some(Some(d)) => String::from_utf8_lossy(d).into_owned(),
            Some(None) => "failed".to_owned(),
            None => "none".to_owned(),
        };
        self.processed.borrow_mut().push(format!(
            "{} + {dependency}",
            String::from_utf8_lossy(content)
        ));
    }
}

#[test]
fn requests_with_a_dependency() {
    let server = TestServer::start_with(vec![
        TestRoute::ok("/main", "/dep"),
        TestRoute::ok("/other", "/missing"),
        TestRoute::ok("/dep", "images"),
    ]);
    let results = ScraperResults::default();
    for (path, expected) in [("/main", "/dep + images"), ("/other", "/missing + failed")] {
        let processed = Rc::new(RefCell::new(Vec::new()));
        let mut req = ScraperHttpRequest::new(
            &results,
            &format!("{}{path}", server.base),
            Dependent {
                base: server.base.clone(),
                dependency: None,
                processed: processed.clone(),
            },
        );
        assert_eq!(finish(&mut req), AsyncHandleStatus::Done);
        assert_eq!(processed.borrow().as_slice(), [expected]);
    }
}

/// A request whose processor is ready after `polls` checks.
struct Slow {
    polls: Rc<RefCell<u32>>,
    processed: Rc<RefCell<Vec<String>>>,
}

impl ScraperHttpProcess for Slow {
    fn is_ready(&mut self) -> bool {
        let mut polls = self.polls.borrow_mut();
        *polls = polls.saturating_sub(1);
        *polls == 0
    }
    fn process(&mut self, _: &mut AsyncHandleBase, content: &[u8], _: &ScraperResults) {
        self.processed
            .borrow_mut()
            .push(String::from_utf8_lossy(content).into_owned());
    }
}

#[test]
fn answers_wait_for_their_processor_without_blocking() {
    // ES bug fixed: TheGamesDB's process slept until its resources came
    let server = TestServer::start_with(vec![TestRoute::ok("/main", "answer")]);
    let results = ScraperResults::default();
    let polls = Rc::new(RefCell::new(5));
    let processed = Rc::new(RefCell::new(Vec::new()));
    let mut req = ScraperHttpRequest::new(
        &results,
        &format!("{}/main", server.base),
        Slow {
            polls: polls.clone(),
            processed: processed.clone(),
        },
    );
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            assert_eq!(req.status(), AsyncHandleStatus::InProgress);
            *polls.borrow() != 5
        }),
        "no answer"
    );
    // the answer is there, the processor is not ready: still in progress
    for _ in 0..3 {
        assert_eq!(req.status(), AsyncHandleStatus::InProgress);
        assert!(processed.borrow().is_empty());
    }
    assert_eq!(req.status(), AsyncHandleStatus::Done);
    assert_eq!(processed.borrow().as_slice(), ["answer"]);
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn temporary_download_paths_keep_the_extension_last() {
    assert_eq!(
        temp_download_path("/h/snes/Mario (USA)-image.png"),
        "/h/snes/Mario (USA)-image.tmp.png"
    );
    assert_eq!(
        temp_download_path("/h.d/snes/a-image"),
        "/h.d/snes/a-image.tmp"
    );
    assert_eq!(temp_download_path("/h/.png"), "/h/.png.tmp");
}

#[test]
fn resize_dimensions_like_es() {
    assert_eq!(resize_dimensions(640.0, 480.0, 400, 0), (400, 300));
    assert_eq!(resize_dimensions(300.0, 427.0, 400, 0), (400, 569));
    assert_eq!(resize_dimensions(640.0, 480.0, 0, 100), (133, 100));
    assert_eq!(resize_dimensions(640.0, 480.0, 50, 60), (50, 60));
    // float arithmetic then truncation: (400 / 3) * 7 = 933.3333
    assert_eq!(resize_dimensions(3.0, 7.0, 400, 0), (400, 933));
    // too wide: zero height
    assert_eq!(resize_dimensions(1000.0, 1.0, 400, 0), (400, 0));
}

/// The size of an image file, whatever its extension.
fn dims(path: &str) -> (u32, u32) {
    let img = image::load_from_memory(&std::fs::read(path).unwrap()).unwrap();
    (img.width(), img.height())
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        width,
        height,
        image::Rgba([10, 20, 30, 255]),
    ));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

#[test]
fn resize_image_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a-image.png");
    let path = path.to_str().unwrap();

    std::fs::write(path, png(800, 400)).unwrap();
    assert!(resize_image(path, 0, 0));
    assert!(resize_image(path, 400, 0));
    assert_eq!(dims(path), (400, 200));
    // Batocera: never enlarged
    assert!(resize_image(path, 1000, 0));
    assert_eq!(dims(path), (400, 200));

    // content detection wins over the extension
    let jpg = dir.path().join("b-image.jpg");
    let jpg = jpg.to_str().unwrap();
    std::fs::write(jpg, png(20, 40)).unwrap();
    assert!(resize_image(jpg, 0, 30));
    assert_eq!(
        image::guess_format(&std::fs::read(jpg).unwrap()).unwrap(),
        ImageFormat::Png
    );
    assert_eq!(dims(jpg), (15, 30));

    // JPEG stays JPEG
    let mut out = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image::RgbImage::new(80, 40))
        .write_to(&mut out, ImageFormat::Jpeg)
        .unwrap();
    std::fs::write(jpg, out.into_inner()).unwrap();
    assert!(resize_image(jpg, 40, 0));
    assert_eq!(
        image::guess_format(&std::fs::read(jpg).unwrap()).unwrap(),
        ImageFormat::Jpeg
    );
    assert_eq!(dims(jpg), (40, 20));

    // unknown type, undecodable data, missing file
    let txt = dir.path().join("c-image");
    let txt = txt.to_str().unwrap();
    std::fs::write(txt, "<html>").unwrap();
    assert!(!resize_image(txt, 400, 0));
    std::fs::write(jpg, "<html>").unwrap();
    assert!(!resize_image(jpg, 400, 0));
    assert!(!resize_image(
        &format!("{}/missing.png", dir.path().display()),
        400,
        0
    ));

    // from memory: nothing to do, resized, too wide (empty target: kept)
    assert_eq!(resize_image_data(&png(10, 10), "a.png", 20, 0), Ok(None));
    let resized = resize_image_data(&png(40, 20), "a.png", 20, 0)
        .unwrap()
        .unwrap();
    let img = image::load_from_memory(&resized).unwrap();
    assert_eq!((img.width(), img.height()), (20, 10));
    assert_eq!(resize_image_data(&png(1000, 1), "a.png", 400, 0), Ok(None));
    assert!(resize_image_data(b"<html>", "a.png", 400, 0).is_err());
}

#[test]
fn save_as_paths() {
    let _home = home();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let query = ScraperQuery {
        media_root: root.to_owned(),
        path: format!("{root}/sub/Mario (USA).sfc"),
        ..ScraperQuery::default()
    };
    let path = get_save_as_path(&query, media_kind("image").unwrap(), ".jpg");
    assert_eq!(path, format!("{root}/images/Mario (USA)-image.jpg"));
    assert!(file_system_util::is_directory(&format!("{root}/images")));
    assert_eq!(
        get_save_as_path(&query, media_kind("video").unwrap(), ".mp4"),
        format!("{root}/videos/Mario (USA)-video.mp4")
    );
    assert_eq!(
        get_save_as_path(&query, media_kind("thumbnail").unwrap(), ".png"),
        format!("{root}/images/Mario (USA)-thumb.png")
    );
    assert_eq!(
        get_save_as_path(&query, media_kind("manual").unwrap(), ".pdf"),
        format!("{root}/manuals/Mario (USA)-manual.pdf")
    );
}

/// A query for a game of a temporary system folder.
fn query_in(root: &str) -> ScraperQuery {
    ScraperQuery {
        media_root: root.to_owned(),
        path: format!("{root}/Mario (USA).sfc"),
        screen_size: (100, 50),
        ..ScraperQuery::default()
    }
}

#[test]
fn media_downloads() {
    let _home = home();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap().to_owned();
    let server = TestServer::start_with(vec![
        TestRoute::ok("/box.png", png(800, 400)),
        // a JPEG name, a PNG answer
        TestRoute::ok("/logo.jpg", png(10, 10)).header("Content-Type", "image/png"),
        TestRoute::ok("/fanart.png", png(400, 400)),
        TestRoute::ok("/video", b"MP4 DATA".to_vec()).header("Content-Type", "video/mp4"),
        TestRoute::ok("/page.png", b"<html>".to_vec()),
    ]);
    let query = query_in(&root);

    // nothing to download: done at once
    let result = ScraperSearchResult::new();
    let mut handle = MDResolveHandle::from_query(&result, &query, true);
    assert_eq!(handle.status(), AsyncHandleStatus::Done);
    assert_eq!(handle.get_result(), &result);

    let mut result = ScraperSearchResult::with_scraper("ScreenScraper");
    result.set_url("image", &format!("{}/box.png", server.base), "");
    result.set_url("marquee", &format!("{}/logo.jpg", server.base), ".jpg");
    result.set_url("fanart", &format!("{}/fanart.png", server.base), ".png");
    result.set_url("video", &format!("{}/video", server.base), "");
    // not found: no media
    result.set_url("titleshot", &format!("{}/none.png", server.base), ".png");
    // not an image: no media
    result.set_url("boxback", &format!("{}/page.png", server.base), ".png");
    let mut handle = MDResolveHandle::from_query(&result, &query, true);
    assert_eq!(handle.get_current_item(), "image");
    assert_eq!(handle.wait(), AsyncHandleStatus::Done);
    let r = handle.get_result();
    assert!(!r.has_media());

    // resized to ScraperResizeWidth
    let image = format!("{root}/images/Mario (USA)-image.png");
    assert_eq!(r.mdl.get("image"), image);
    assert_eq!(dims(&image), (400, 200));
    // the extension of the Content-Type
    let marquee = format!("{root}/images/Mario (USA)-marquee.png");
    assert_eq!(r.mdl.get("marquee"), marquee);
    assert_eq!(dims(&marquee), (10, 10));
    // resized to the screen
    let fanart = format!("{root}/images/Mario (USA)-fanart.png");
    assert_eq!(r.mdl.get("fanart"), fanart);
    assert_eq!(dims(&fanart), (50, 50));
    // streamed
    let video = format!("{root}/videos/Mario (USA)-video.mp4");
    assert_eq!(r.mdl.get("video"), video);
    assert_eq!(std::fs::read(&video).unwrap(), b"MP4 DATA");
    assert_eq!(r.mdl.get("titleshot"), "");
    assert_eq!(r.mdl.get("boxback"), "");
    // the files are known to exist (cached answers updated)
    assert!(file_system_util::exists(&video));
    let mut files: Vec<String> = std::fs::read_dir(format!("{root}/images"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(
        files,
        [
            "Mario (USA)-fanart.png",
            "Mario (USA)-image.png",
            "Mario (USA)-marquee.png"
        ]
    );

    // OVERWRITE MEDIAS off: the files that exist are kept
    let before = std::fs::read(&image).unwrap();
    let mut query = query.clone();
    query.media = vec![("fanart", fanart.clone())];
    settings::set_bool("ScrapeOverWrite", false);
    let mut result = ScraperSearchResult::new();
    result.set_url("image", &format!("{}/fanart.png", server.base), ".png");
    result.set_url("fanart", &format!("{}/box.png", server.base), ".png");
    let mut handle = MDResolveHandle::from_query(&result, &query, true);
    assert_eq!(handle.status(), AsyncHandleStatus::Done);
    assert_eq!(handle.get_result().mdl.get("image"), image);
    assert_eq!(handle.get_result().mdl.get("fanart"), fanart);
    assert_eq!(std::fs::read(&image).unwrap(), before);
    settings::set_bool("ScrapeOverWrite", true);
    // or when the search asks to keep them
    let mut handle = MDResolveHandle::from_query(&result, &query, false);
    assert_eq!(handle.status(), AsyncHandleStatus::Done);

    // network error
    let (_refusing, port) = crate::test_support::refused_port();
    let mut result = ScraperSearchResult::new();
    result.set_url("image", &format!("http://127.0.0.1:{port}/a.png"), ".png");
    let mut handle = MDResolveHandle::from_query(&result, &query, true);
    assert_eq!(finish(handle.as_mut_dyn()), AsyncHandleStatus::Error);
    assert_eq!(
        handle.get_status_string(),
        "Network error: Couldn't connect to server"
    );
    // the image is untouched
    assert_eq!(std::fs::read(&image).unwrap(), before);
}

#[test]
fn server_formats_are_plain_extensions() {
    // ES bug fixed: the server's format was used as is
    assert!(is_plain_extension(".png"));
    assert!(is_plain_extension(".JPEG"));
    assert!(is_plain_extension(".12345678"));
    assert!(!is_plain_extension(""));
    assert!(!is_plain_extension("."));
    assert!(!is_plain_extension("png"));
    assert!(!is_plain_extension(".123456789"));
    assert!(!is_plain_extension(".png/../../x"));
    assert!(!is_plain_extension(".p g"));
    assert!(!is_plain_extension(".pñg"));

    let _home = home();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap().to_owned();
    let server = TestServer::start_with(vec![TestRoute::ok("/box.png", png(4, 4))]);
    let mut result = ScraperSearchResult::new();
    let url = format!("{}/box.png", server.base);
    result.set_url("image", &url, ".png/../../x");
    let mut handle = MDResolveHandle::from_query(&result, &query_in(&root), true);
    assert_eq!(finish(handle.as_mut_dyn()), AsyncHandleStatus::Done);
    // the URL's extension instead
    assert_eq!(
        handle.get_result().mdl.get("image"),
        format!("{root}/images/Mario (USA)-image.png")
    );
    assert!(!dir.path().join("x").exists());
}

#[test]
fn downloads_wait_after_too_many_requests() {
    let _home = home();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap().to_owned();
    let server = TestServer::start_with(vec![
        TestRoute::ok("/a.png", "")
            .status(429)
            .header("Retry-After", "0")
            .times(1),
        TestRoute::ok("/a.png", png(4, 4)),
    ]);
    let mut result = ScraperSearchResult::new();
    result.set_url("image", &format!("{}/a.png", server.base), ".png");
    let mut handle = MDResolveHandle::from_query(&result, &query_in(&root), true);
    assert_eq!(finish(handle.as_mut_dyn()), AsyncHandleStatus::Done);
    assert_eq!(
        handle.get_result().mdl.get("image"),
        format!("{root}/images/Mario (USA)-image.png")
    );
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn resolving_from_search_params() {
    let _home = home();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap().to_owned();
    let (system, game) = game_in(
        "snes",
        &[PlatformId::SuperNintendo],
        &root,
        &format!("{root}/Mario.sfc"),
    );
    let server = TestServer::start(vec![("/boxart/1.png".to_owned(), png(80, 40))]);
    let mut result = ScraperSearchResult::new();
    result.image_url = format!("{}/boxart/1.png", server.base);
    let mut handle = resolve_meta_data_assets(&result, &params(&system, &game, ""));
    assert_eq!(finish(handle.as_mut_dyn()), AsyncHandleStatus::Done);
    let expected = format!("{root}/images/Mario-image.png");
    assert_eq!(handle.get_result().mdl.get("image"), expected);
    assert!(handle.get_result().image_url.is_empty());
    // smaller than ScraperResizeWidth: kept as is
    assert_eq!(dims(&expected), (80, 40));

    // ES's download handle
    let target = format!("{root}/images/x.png");
    let mut download = download_image_async(&result.image_url, &target);
    assert_eq!(finish(download.as_mut()), AsyncHandleStatus::Done);
    assert_eq!(download.get_image_file_name(), target);
    // ES bug fixed: a path that cannot be written is reported
    std::fs::write(format!("{root}/Mario.sfc"), "rom").unwrap();
    let mut download =
        download_image_async(&result.image_url, &format!("{root}/Mario.sfc/a-image.png"));
    assert_eq!(finish(download.as_mut()), AsyncHandleStatus::Error);
    assert_eq!(
        download.get_status_string(),
        "Failed to open image path to write. Permission error? Disk full?"
    );
}

/// Quality review L16: an image is resized and written (temporary file,
/// sync, rename) by its download's thread, never in the UI's update.
#[test]
fn images_are_written_by_the_download_thread() {
    let _home = home();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap().to_owned();
    let server = TestServer::start_with(vec![
        TestRoute::ok("/a.jpg", png(80, 40)).header("Content-Type", "image/png"),
        TestRoute::ok("/page.png", b"<html>".to_vec()),
    ]);

    let mut download = ImageDownloadHandle::new(
        &format!("{}/a.jpg", server.base),
        &format!("{root}/a.jpg"),
        40,
        0,
    );
    // the request ended: the file is there before any update
    assert!(download.req.wait());
    let written = format!("{root}/a.png");
    assert_eq!(dims(&written), (40, 20));
    assert!(!dir.path().join("a.tmp.png").exists());
    assert_eq!(download.status(), AsyncHandleStatus::Done);
    assert_eq!(download.get_image_file_name(), written);
    assert!(file_system_util::exists(&written));

    // not an image: nothing written, no media
    let mut download = ImageDownloadHandle::new(
        &format!("{}/page.png", server.base),
        &format!("{root}/b.png"),
        40,
        0,
    );
    assert!(download.req.wait());
    assert_eq!(download.status(), AsyncHandleStatus::Done);
    assert_eq!(download.get_image_file_name(), "");
    assert!(!dir.path().join("b.png").exists());

    // a failed write fails the request with ES's text
    std::fs::write(format!("{root}/file"), "x").unwrap();
    let mut download = ImageDownloadHandle::new(
        &format!("{}/a.jpg", server.base),
        &format!("{root}/file/c.png"),
        0,
        0,
    );
    assert!(!download.req.wait());
    assert_eq!(download.status(), AsyncHandleStatus::Error);
    assert_eq!(
        download.get_status_string(),
        "Failed to open image path to write. Permission error? Disk full?"
    );
}

#[test]
fn missing_and_any_media() {
    let _home = home();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.png");
    std::fs::write(&file, "x").unwrap();
    let file = file.to_str().unwrap().to_owned();
    let missing = format!("{}/none.png", dir.path().display());

    let media = |image: String, thumb: String| {
        move |key: &str| match key {
            "image" => image.clone(),
            "thumbnail" => thumb.clone(),
            _ => String::new(),
        }
    };
    let keys = ["image", "thumbnail"];
    assert!(has_missing_media(
        &keys,
        &media(file.clone(), String::new())
    ));
    assert!(has_missing_media(
        &keys,
        &media(file.clone(), missing.clone())
    ));
    assert!(!has_missing_media(
        &keys,
        &media(file.clone(), file.clone())
    ));
    assert!(has_any_media(&keys, &media(String::new(), file.clone())));
    assert!(!has_any_media(
        &keys,
        &media(missing.clone(), String::new())
    ));

    // the engine and the settings choose the keys
    let scraper = Scraper::get("TheGamesDB").unwrap();
    assert_eq!(scraper.wanted_media(), ["image", "thumbnail", "marquee"]);
    settings::set_string("ScrapperLogoSrc", "");
    settings::set_bool("ScrapeVideos", true); // TheGamesDB has none
    settings::set_bool("ScrapeFanart", true);
    assert_eq!(scraper.wanted_media(), ["image", "thumbnail", "fanart"]);
    assert!(scraper.has_missing_media(&media(file.clone(), file.clone())));
    assert!(scraper.has_any_media(&media(file.clone(), String::new())));
}

/// `&mut dyn AsyncHandle` of a boxed handle.
trait AsDyn {
    fn as_mut_dyn(&mut self) -> &mut dyn AsyncHandle;
}

impl AsDyn for Box<MDResolveHandle> {
    fn as_mut_dyn(&mut self) -> &mut dyn AsyncHandle {
        self.as_mut()
    }
}

impl AsDyn for MDResolveHandle {
    fn as_mut_dyn(&mut self) -> &mut dyn AsyncHandle {
        self
    }
}
