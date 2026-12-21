//! The ArcadeDB scraper (`adb.arcadeitalia.net`, JSON), re-implemented
//! from the behavior of Batocera's `ArcadeDBJSONScraper.{h,cpp}` (item S12
//! of the Batocera study).
//!
//! One HTTPS request per game, no account:
//! `service_scraper.php?ajax=query_mame&lang=en&use_parent=1&game_name=<MAME short name>`.
//! The answer gives the title (or the short title with `ScrapeShortTitle`),
//! the history text, year, manufacturer (developer and publisher), genre,
//! players, the flyer, title, in-game and marquee images and a short
//! gameplay video.
//!
//! # MiSTer arcade games
//!
//! ArcadeDB looks games up by their MAME short name, which is the ROM's
//! file name for MAME sets (`sf2.zip`). MiSTer's arcade games are `.mra`
//! files named after the game's long name (`Street Fighter II (World
//! 910522).mra`): for them the query uses the MRA's `<setname>` (`sf2`),
//! read on a worker thread (the file is a few kilobytes), and falls back on
//! the file name when the MRA has none.
//!
//! # Cost
//!
//! One small JSON request per game (a TLS handshake, as for the other
//! engines); nothing at all until the engine is used.

use std::io::Read;

use crate::app::genres;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::SystemData;
use crate::core::http_req::{HttpReq, HttpReqOptions, Status as HttpStatus};
use crate::core::settings;
use crate::core::utils::{file_system_util, string_util, time_util};

use super::games_db_json_scraper::{Throw, get_string_or_throw};
use super::rapid_json::{Document, Value, get_parse_error_en};
use super::scraper::{ScraperRequest, ScraperRequestQueue, ScraperResults, ScraperSearchParams};
use super::scraper_engine::{
    DeferredRequest, EngineHttpRequest, EngineProcess, EngineResult, MediaOptions, MediaSource,
    ProcessContext, ScraperEngine, engine_url, push_result,
};

/// The engine.
pub const ENGINE: ScraperEngine = ScraperEngine {
    name: "ArcadeDB",
    generate: arcadedb_generate_scraper_requests,
    is_available: || true,
    is_supported_platform,
    supported_medias: &[
        MediaSource::Screenshot,
        MediaSource::Box2d,
        MediaSource::Marquee,
        MediaSource::TitleShot,
        MediaSource::Video,
        MediaSource::ShortTitle,
    ],
    max_threads: 1,
};

/// Current version is release 4 let's test for this value in JSON result
pub const ARCADE_DB_RELEASE_VERSION: i32 = 4;

/// The service.
///
/// Batocera bug fixed: Batocera queries the service over plain HTTP, so
/// anyone on the path could rewrite the names, descriptions and media
/// URLs written to the gamelist. The service answers the same API over
/// HTTPS (with HTTPS media URLs).
const API_URL: &str = "https://adb.arcadeitalia.net";

/// The largest MRA file read for its `<setname>`.
const MRA_MAX_SIZE: u64 = 1024 * 1024;

/// `isSupportedPlatform`: arcade, Neo Geo and LCD games systems, except
/// TeknoParrot (PC arcade games ArcadeDB does not know).
pub fn is_supported_platform(system: &SystemData) -> bool {
    if system.get_name() == "teknoparrot" {
        return false;
    }

    system.has_platform_id(PlatformId::Arcade)
        || system.has_platform_id(PlatformId::Neogeo)
        || system.has_platform_id(PlatformId::LcdGames)
}

/// The `game_name` of a name: spaces and dots removed.
fn clean_query_name(name: &str) -> String {
    name.replace([' ', '.'], "")
}

/// The request URL for a game name.
pub fn query_url(name: &str) -> String {
    engine_url(API_URL)
        + "/service_scraper.php?ajax=query_mame&lang=en&use_parent=1&game_name="
        + &HttpReq::url_encode(&clean_query_name(name))
}

/// `generateRequests`.
pub fn arcadedb_generate_scraper_requests(
    params: &ScraperSearchParams,
    requests: &ScraperRequestQueue,
    results: &ScraperResults,
) {
    let manual = params.is_manual_scrape;
    if !params.name_override.is_empty() {
        let request = new_request(results, &query_url(&params.name_override), manual);
        requests.borrow_mut().push_back(Box::new(request));
        return;
    }

    let path = params.game.get_path().to_owned();
    let file_name = string_util::remove_parenthesis(&file_system_util::get_stem(&path));

    if !file_system_util::get_extension(&path).eq_ignore_ascii_case(".mra") {
        let request = new_request(results, &query_url(&file_name), manual);
        requests.borrow_mut().push_back(Box::new(request));
        return;
    }

    // MiSTer: the MAME name is the MRA's <setname>, read off this thread
    let results = results.clone();
    let deferred = DeferredRequest::new(
        requests,
        move || read_mra_setname(&path),
        Box::new(move |setname: Option<String>| {
            let name = setname.unwrap_or(file_name);
            let request = new_request(&results, &query_url(&name), manual);
            vec![Box::new(request) as Box<dyn ScraperRequest>]
        }),
    );
    requests.borrow_mut().push_back(Box::new(deferred));
}

/// The `<setname>` of an MRA file (`<setname>sf2</setname>`), `None` when
/// the file cannot be read or has none.
pub fn read_mra_setname(path: &str) -> Option<String> {
    let mut content = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MRA_MAX_SIZE)
        .read_to_end(&mut content)
        .ok()?;
    mra_setname(&String::from_utf8_lossy(&content))
}

/// The text of the first `<setname>` element of an MRA document.
fn mra_setname(xml: &str) -> Option<String> {
    let mut rest = xml;
    loop {
        let open = rest.find("<setname")?;
        rest = &rest[open + "<setname".len()..];
        // `<setname>` or `<setname attr="...">`, not `<setnames>`
        if rest.starts_with('>') || rest.starts_with(char::is_whitespace) {
            break;
        }
    }
    let start = rest.find('>')? + 1;
    let end = rest[start..].find("</setname>")?;
    let name = rest[start..start + end].trim();
    let name = name
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    (!name.is_empty()).then_some(name)
}

/// `new ArcadeDBJSONRequest(results, url, isManualScrape)`.
fn new_request(
    results: &ScraperResults,
    url: &str,
    manual: bool,
) -> EngineHttpRequest<ArcadeDBJSONRequest> {
    EngineHttpRequest::new(results, url, HttpReqOptions::default(), ArcadeDBJSONRequest)
        .manual(manual)
}

/// `class ArcadeDBJSONRequest`: the processing of an answer.
pub struct ArcadeDBJSONRequest;

/// `getMediaTagNames`: the answer's members holding a media source.
fn get_media_tag_names(image_source: &str) -> &'static [&'static str] {
    match image_source {
        "ss" | "mixrbv2" | "mixrbv1" | "mixrbv" => &["url_image_ingame"],
        "sstitle" => &["url_image_title"],
        "box-2D" | "box-3D" => &["url_image_flyer"],
        "wheel" | "wheel-hd" | "marquee" => &["url_image_marquee"],
        "video" => &["url_video_shortplay", "url_video_shortplay_hd"],
        _ => &[],
    }
}

/// `findMedia`: the first URL of the source's members.
fn find_media(v: &Value, scrape_source: &str) -> String {
    get_media_tag_names(scrape_source)
        .iter()
        .find_map(|key| v.string_member(key))
        .unwrap_or_default()
}

/// `processGame`.
fn process_game(game: &Value, options: &MediaOptions, short_title: bool) -> Throw<EngineResult> {
    let mut result = EngineResult::new(ENGINE.name);
    let mdl = &mut result.result.mdl;

    match game.string_member("short_title") {
        Some(short) if short_title => mdl.set("name", short),
        _ => mdl.set("name", get_string_or_throw(game, "title")?),
    }

    if let Some(history) = game.string_member("history") {
        mdl.set("desc", history);
    }

    if let Some(year) = game.string_member("year") {
        mdl.set(
            "releasedate",
            time_util::DateTime::from_time(time_util::string_to_time(&year, "%Y")).get_iso_string(),
        );
    }

    if let Some(manufacturer) = game.string_member("manufacturer") {
        mdl.set("developer", manufacturer.clone());
        mdl.set("publisher", manufacturer);
    }

    if let Some(genre) = game.string_member("genre") {
        mdl.set("genre", genre);
        genres::convert_genre_to_genre_ids(mdl);
    }

    if game.get("players").is_int() {
        mdl.set("players", game.get("players").get_int().to_string());
    }

    mdl.set("rating", "-1");

    // Process medias
    let art = find_media(game, &options.image_source);
    if !art.is_empty() {
        result.set_media("image", art, ".png".to_owned());
    }

    if options.wants_thumbnail() {
        let art = find_media(game, &options.thumb_source);
        if !art.is_empty() {
            result.set_media("thumbnail", art, ".png".to_owned());
        }
    }

    if !options.logo_source.is_empty() {
        let art = find_media(game, &options.logo_source);
        if !art.is_empty() {
            result.set_media("marquee", art, ".png".to_owned());
        }
    }

    if options.title_shot {
        let art = find_media(game, "sstitle");
        if !art.is_empty() {
            result.set_media("titleshot", art, ".png".to_owned());
        }
    }

    if options.videos {
        let art = find_media(game, "video");
        if !art.is_empty() {
            result.set_media("video", art, String::new());
        }
    }

    Ok(result)
}

impl EngineProcess for ArcadeDBJSONRequest {
    /// ArcadeDB answers 400 for a name it does not know (upstream
    /// 1917f6e6: no match, where Batocera showed an error).
    fn is_not_found(&self, status: HttpStatus) -> bool {
        matches!(status, HttpStatus::HttpError(400 | 404))
    }

    /// `ArcadeDBJSONRequest::process`.
    fn process(&mut self, ctx: ProcessContext<'_>, body: &[u8]) {
        let doc = Document::parse(body);

        if let Some(code) = doc.get_parse_error() {
            let err = "ArcadeDBJSONRequest - Error parsing JSON. \n\t".to_owned()
                + get_parse_error_en(code);
            ctx.handle.set_error(&err);
            log::error!("{err}");
            return;
        }

        let root = doc.root();
        if !root.get("release").is_int()
            || root.get("release").get_int() < ARCADE_DB_RELEASE_VERSION
        {
            log::warn!("ArcadeDBJSONRequest - Response had wrong format.\n");
            return;
        }

        if !root.get("result").is_array() {
            log::warn!("ArcadeDBJSONRequest - Response had no game data.\n");
            return;
        }

        let games = root.get("result");
        let options = MediaOptions::current();
        let short_title = settings::get_bool("ScrapeShortTitle");
        let mut results = ctx.results.borrow_mut();
        for i in 0..games.size() {
            match process_game(games.at(i), &options, short_title) {
                Ok(result) => push_result(&mut results, result),
                Err(e) => log::error!("Error while processing game: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::scrapers::scraper::ScraperSearchHandle;
    use crate::app::scrapers::scraper::test_util::{finish, game, home, params};
    use crate::app::scrapers::scraper_engine::test_server::{Reply, Server, fixture};
    use crate::core::async_handle::{AsyncHandle, AsyncHandleStatus};

    const QUERY: &str = "/service_scraper.php?ajax=query_mame&lang=en&use_parent=1&game_name=";

    fn search(path: &str, name_override: &str) -> Box<ScraperSearchHandle> {
        let (system, game) = game("arcade", &[PlatformId::Arcade], path);
        let mut handle = Box::new(ScraperSearchHandle::new());
        (ENGINE.generate)(
            &params(&system, &game, name_override),
            handle.request_queue(),
            handle.results(),
        );
        finish(handle.as_mut());
        handle
    }

    #[test]
    fn request_names() {
        let _home = home();
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start(vec![(QUERY, vec![Reply::ok(b"{}")])]);
        let targets =
            || -> Vec<String> { server.requests().iter().map(|r| r.target.clone()).collect() };

        // the file name without parentheses, spaces and dots
        search("/roms/arcade/sf2 (World).zip", "");
        search("/roms/arcade/Mr. Do.zip", "");
        // a name override as typed (minus spaces and dots)
        search("/roms/arcade/x.zip", "Street Fighter II & co.");

        // MiSTer: the MRA's setname
        let mra = dir.path().join("Street Fighter II (World 910522).mra");
        std::fs::write(
            &mra,
            "<misterromdescription>\n<name>Street Fighter II (World 910522)</name>\n\
             <setnames>x</setnames>\n<setname> sf2 </setname>\n<rbf>jtcps1</rbf>\n\
             </misterromdescription>",
        )
        .unwrap();
        search(mra.to_str().unwrap(), "");
        // an MRA without setname, or missing: the file name
        let bare = dir.path().join("Pac-Man (Midway).MRA");
        std::fs::write(&bare, "<misterromdescription/>").unwrap();
        search(bare.to_str().unwrap(), "");
        search("/nowhere/Galaga.mra", "");

        assert_eq!(
            targets(),
            [
                format!("{QUERY}sf2"),
                format!("{QUERY}MrDo"),
                format!("{QUERY}StreetFighterII%26co"),
                format!("{QUERY}sf2"),
                format!("{QUERY}Pac-Man"),
                format!("{QUERY}Galaga"),
            ]
        );
        let request = &server.requests()[0];
        assert_eq!(request.method, "GET");
        assert!(request.body.is_empty());
    }

    #[test]
    fn the_service_is_queried_over_https() {
        // Batocera bug fixed: Batocera used plain HTTP
        assert_eq!(
            query_url("Mr. Do"),
            "https://adb.arcadeitalia.net/service_scraper.php?ajax=query_mame&lang=en\
             &use_parent=1&game_name=MrDo"
        );
    }

    #[test]
    fn mra_setnames() {
        assert_eq!(
            mra_setname("<setname>a&amp;b</setname>").as_deref(),
            Some("a&b")
        );
        assert_eq!(
            mra_setname("<setname same_dir=\"1\">JaguarCD</setname>").as_deref(),
            Some("JaguarCD")
        );
        assert_eq!(mra_setname("<setname></setname>"), None);
        assert_eq!(mra_setname("<setname>open"), None);
        assert_eq!(mra_setname("<setnames>x</setnames>"), None);
    }

    #[test]
    fn response_parsing() {
        let _home = home();
        let _server = Server::start(vec![(
            QUERY,
            vec![Reply::ok(&fixture("arcadedb_sf2.json"))],
        )]);
        settings::set_string("ScrapperImageSrc", "ss");
        settings::set_string("ScrapperThumbSrc", "box-2D");
        settings::set_string("ScrapperLogoSrc", "wheel");
        settings::set_bool("ScrapeTitleShot", true);
        settings::set_bool("ScrapeVideos", true);

        let handle = search("/roms/arcade/sf2.zip", "");
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        let results = handle.get_results();
        // the second game has no title: skipped
        assert_eq!(results.len(), 2);

        let r = &results[0];
        assert_eq!(
            r.mdl.get("name"),
            "Street Fighter II: The World Warrior (World 910522)"
        );
        assert!(r.mdl.get("desc").starts_with("Street Fighter II"));
        assert_eq!(r.mdl.get("releasedate"), "19910101T000000");
        assert_eq!(r.mdl.get("developer"), "Capcom");
        assert_eq!(r.mdl.get("publisher"), "Capcom");
        assert_eq!(r.mdl.get("genre"), "Fighter / Versus");
        assert_eq!(r.mdl.get("players"), "2");
        assert_eq!(r.mdl.get("rating"), "-1");
        assert_eq!(
            r.image_url,
            "http://adb.arcadeitalia.net/media/mame.current/ingames/sf2.png"
        );
        assert_eq!(r.image_type, ".png");

        // no media of the source; players not an int
        let r = &results[1];
        assert_eq!(
            r.mdl.get("name"),
            "Street Fighter II: The World Warrior (USA 910522)"
        );
        assert_eq!(r.mdl.get("players"), "1");
        assert_eq!(r.mdl.get("releasedate"), "not-a-date-time");
        assert_eq!(r.image_url, "");
        drop(results);

        // the short title
        settings::set_bool("ScrapeShortTitle", true);
        let handle = search("/roms/arcade/sf2.zip", "");
        assert_eq!(handle.get_results()[0].mdl.get("name"), "Street Fighter II");
        assert_eq!(
            handle.get_results()[1].mdl.get("name"),
            "Street Fighter II: The World Warrior (USA 910522)"
        );
    }

    #[test]
    fn media_selection() {
        let _home = home();
        let doc = Document::parse(&fixture("arcadedb_sf2.json"));
        let game = doc.root().get("result").at(0);
        let mut options = MediaOptions::current();
        options.image_source = "box-2D".to_owned();
        options.thumb_source = "box-2D".to_owned();
        options.logo_source = "marquee".to_owned();
        options.title_shot = true;
        options.videos = true;
        let r = process_game(game, &options, false).unwrap();
        let url = |m: &str| r.media(m).map(|m| (m.url.as_str(), m.format.as_str()));
        assert_eq!(
            url("image"),
            Some((
                "http://adb.arcadeitalia.net/media/mame.current/flyers/sf2.png",
                ".png"
            ))
        );
        // same source as the image: no thumbnail
        assert_eq!(url("thumbnail"), None);
        assert_eq!(
            url("marquee"),
            Some((
                "http://adb.arcadeitalia.net/media/mame.current/marquees/sf2.png",
                ".png"
            ))
        );
        assert_eq!(
            url("titleshot"),
            Some((
                "http://adb.arcadeitalia.net/media/mame.current/titles/sf2.png",
                ".png"
            ))
        );
        // the short video first
        assert_eq!(
            url("video"),
            Some((
                "http://adb.arcadeitalia.net/media/mame.current/shortplays/sf2.mp4",
                ""
            ))
        );

        options.videos = false;
        options.title_shot = false;
        options.logo_source.clear();
        options.image_source = "fanart".to_owned();
        let r = process_game(game, &options, false).unwrap();
        assert!(r.medias.iter().all(|m| m.metadata == "thumbnail"));
    }

    #[test]
    fn response_errors() {
        let _home = home();
        let cases: [(&[u8], AsyncHandleStatus); 5] = [
            (b"<html>", AsyncHandleStatus::Error),
            (
                br#"{"release":3,"result":[{"title":"a"}]}"#,
                AsyncHandleStatus::Done,
            ),
            (br#"{"result":[{"title":"a"}]}"#, AsyncHandleStatus::Done),
            (br#"{"release":4,"result":{}}"#, AsyncHandleStatus::Done),
            (br#"{"release":4,"result":[]}"#, AsyncHandleStatus::Done),
        ];
        for (body, status) in cases {
            let _server = Server::start(vec![(QUERY, vec![Reply::ok(body)])]);
            let handle = search("/roms/arcade/sf2.zip", "");
            assert_eq!(handle.base().get_status(), status);
            if status == AsyncHandleStatus::Error {
                assert_eq!(
                    handle.base().get_error(),
                    "ArcadeDBJSONRequest - Error parsing JSON. \n\tInvalid value."
                );
            } else {
                assert!(handle.get_results().is_empty());
            }
        }

        // upstream 1917f6e6: a 400 is no match, not an error
        let _server = Server::start(vec![(
            QUERY,
            vec![Reply::status(
                "400 Bad Request",
                b"<html><body>Bad</body></html>",
            )],
        )]);
        let handle = search("/roms/arcade/unknown.zip", "");
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        assert!(handle.get_results().is_empty());
    }

    #[test]
    fn platforms() {
        let _home = home();
        let (arcade, _) = game("arcade", &[PlatformId::Arcade], "/a");
        let (neogeo, _) = game("neogeo", &[PlatformId::Neogeo], "/a");
        let (lcd, _) = game("lcdgames", &[PlatformId::LcdGames], "/a");
        let (tp, _) = game("teknoparrot", &[PlatformId::Arcade], "/a");
        let (snes, _) = game("snes", &[PlatformId::SuperNintendo], "/a");
        assert!(is_supported_platform(&arcade));
        assert!(is_supported_platform(&neogeo));
        assert!(is_supported_platform(&lcd));
        assert!(!is_supported_platform(&tp));
        assert!(!is_supported_platform(&snes));
        assert!(ENGINE.is_media_supported(MediaSource::ShortTitle));
        assert!(!ENGINE.is_media_supported(MediaSource::FanArt));
    }
}
