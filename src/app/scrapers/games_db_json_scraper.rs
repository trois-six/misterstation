//! Port of `es-app/src/scrapers/GamesDBJSONScraper.{h,cpp}`: the
//! TheGamesDB API v1 (JSON) scraper.
//!
//! RapidJSON is replaced by [`rapid_json`](super::rapid_json), which keeps
//! the behavior ES depends on (error texts, `IsInt`, first duplicate
//! member). The C++ exceptions thrown by the `get*OrThrow` helpers are
//! `Err(String)` (the `what()` text).

use std::cell::RefCell;

use crate::app::platform_id::{PlatformId, get_platform_name};
use crate::core::async_handle::AsyncHandleBase;
use crate::core::http_req::HttpReq;
use crate::core::utils::time_util;

use super::games_db_json_scraper_resources::{TheGamesDBJSONRequestResources, gamesdb_api_url};
use super::rapid_json::{Document, Value, get_parse_error_en};
use super::scraper::{
    ScraperHttpProcess, ScraperHttpRequest, ScraperRequestQueue, ScraperResults,
    ScraperSearchParams, ScraperSearchResult, WeakScraperRequestQueue,
};

thread_local! {
    /// The file-scope `resources` instance.
    static RESOURCES: RefCell<TheGamesDBJSONRequestResources> =
        RefCell::new(TheGamesDBJSONRequestResources::new());
}

/// The scraper's `resources`, for the duration of `f`.
pub fn with_resources<R>(f: impl FnOnce(&mut TheGamesDBJSONRequestResources) -> R) -> R {
    RESOURCES.with(|r| f(&mut r.borrow_mut()))
}

use PlatformId::*;

/// `gamesdb_new_platformid_map` (an `std::map`: sorted by platform).
pub const GAMESDB_NEW_PLATFORMID_MAP: &[(PlatformId, &str)] = &[
    (Threedo, "25"),
    (Amiga, "4911"),
    (AmstradCpc, "4914"),
    (AppleIi, "4942"),
    (Arcade, "23"),
    (Atari800, "4943"),
    (Atari2600, "22"),
    (Atari5200, "26"),
    (Atari7800, "27"),
    (AtariJaguar, "28"),
    (AtariJaguarCd, "29"),
    (AtariLynx, "4924"),
    (AtariSt, "4937"),
    (AtariXe, "30"),
    (Colecovision, "31"),
    (Commodore64, "40"),
    (Daphne, "23"),
    (Intellivision, "32"),
    (MacOs, "37"),
    (Xbox, "14"),
    (Xbox360, "15"),
    (Msx, "4929"),
    (Neogeo, "24"),
    (NeogeoCd, "4956"),
    (NeogeoPocket, "4922"),
    (NeogeoPocketColor, "4923"),
    (Nintendo3ds, "4912"),
    (Nintendo64, "3"),
    (NintendoDs, "8"),
    (FamicomDiskSystem, "4936"),
    (NintendoEntertainmentSystem, "7"),
    (NintendoPokemonMini, "4957"),
    (GameBoy, "4"),
    (GameBoyAdvance, "5"),
    (GameBoyColor, "41"),
    (NintendoGamecube, "2"),
    (NintendoWii, "9"),
    (NintendoWiiU, "38"),
    (NintendoVirtualBoy, "4918"),
    (NintendoGameAndWatch, "4950"),
    (NintendoSwitch, "4971"),
    (Pc, "1"),
    (Sega32x, "33"),
    (SegaCd, "21"),
    (SegaDreamcast, "16"),
    (SegaGameGear, "20"),
    (SegaGenesis, "18"),
    (SegaMasterSystem, "35"),
    (SegaMegaDrive, "36"),
    (SegaSaturn, "17"),
    (SegaSg1000, "4949"),
    (SamCoupe, "4979"),
    (Playstation, "10"),
    (Playstation2, "11"),
    (Playstation3, "12"),
    (Playstation4, "4919"),
    (PlaystationVita, "39"),
    (PlaystationPortable, "13"),
    (SuperNintendo, "6"),
    (SharpX1, "4977"),
    (SharpX6800, "4931"),
    (NecPc8801, "4933"),
    (NecPc9801, "4934"),
    (Turbografx16, "34"),   // HuCards only
    (TurbografxCd, "4955"), // CD-ROMs only
    (NecPcfx, "4930"),
    (Wonderswan, "4925"),
    (WonderswanColor, "4926"),
    (ZxSpectrum, "4913"),
    (Zx81Sinclar, "5010"),
    (VideopacOdyssey2, "4927"),
    (Vectrex, "4939"),
    (Trs80ColorComputer, "4941"),
    (Ti99, "4953"),
    (Tandy, "4941"),
    (Fmtowns, "4932"),
];

fn gamesdb_platform_id(platform: PlatformId) -> Option<&'static str> {
    GAMESDB_NEW_PLATFORMID_MAP
        .iter()
        .find(|(p, _)| *p == platform)
        .map(|(_, id)| *id)
}

/// `thegamesdb_generate_json_scraper_requests`.
pub fn thegamesdb_generate_json_scraper_requests(
    params: &ScraperSearchParams,
    requests: &ScraperRequestQueue,
    results: &ScraperResults,
) {
    let api_key = with_resources(|resources| {
        resources.prepare();
        "apikey=".to_owned() + &resources.get_api_key()
    });
    let mut path = gamesdb_api_url();
    let mut using_game_id = false;
    let mut clean_name = params.name_override.clone();
    if !clean_name.is_empty() && clean_name.as_bytes().starts_with(b"id:") {
        let game_id = &clean_name[3..];
        path += &("/Games/ByGameID?".to_owned()
            + &api_key
            + "&fields=players,publishers,genres,overview,last_updated,rating,\
               platform,coop,youtube,os,processor,ram,hdd,video,sound,alternates&\
               include=boxart&id="
            + &HttpReq::url_encode(game_id));
        using_game_id = true;
    } else {
        if clean_name.is_empty() {
            clean_name = params.game.get_clean_name();
        }
        path += &("/Games/ByGameName?".to_owned()
            + &api_key
            + "&fields=players,publishers,genres,overview,last_updated,rating,\
               platform,coop,youtube,os,processor,ram,hdd,video,sound,alternates&\
               include=boxart&name="
            + &HttpReq::url_encode(&clean_name));
    }

    if using_game_id {
        // if we have the ID already, we don't need the GetGameList request
        let request = TheGamesDBJSONRequest::new_game_request(results, &path);
        requests.borrow_mut().push_back(Box::new(request));
    } else {
        let mut platform_query_param = String::new();
        let platforms = params.system.get_platform_ids();
        if !platforms.is_empty() {
            let mut first = true;
            platform_query_param += "&filter%5Bplatform%5D=";
            for platform in platforms {
                if let Some(id) = gamesdb_platform_id(*platform) {
                    if !first {
                        platform_query_param += ",";
                    }
                    platform_query_param += &HttpReq::url_encode(id);
                    first = false;
                } else {
                    log::warn!(
                        "TheGamesDB scraper warning - no support for platform {}",
                        get_platform_name(*platform)
                    );
                }
            }
            path += &platform_query_param;
        }

        let request = TheGamesDBJSONRequest::new_list_request(requests, results, &path);
        requests.borrow_mut().push_back(Box::new(request));
    }
}

/// `class TheGamesDBJSONRequest`: the processing part of the
/// `ScraperHttpRequest` (see [`ScraperHttpRequest`]).
pub struct TheGamesDBJSONRequest {
    request_queue: Option<WeakScraperRequestQueue>,
}

impl TheGamesDBJSONRequest {
    /// ctor for a GetGameList request
    pub fn new_list_request(
        requests_write: &ScraperRequestQueue,
        results_write: &ScraperResults,
        url: &str,
    ) -> ScraperHttpRequest<Self> {
        ScraperHttpRequest::new(
            results_write,
            url,
            Self {
                request_queue: Some(std::rc::Rc::downgrade(requests_write)),
            },
        )
    }

    /// ctor for a GetGame request
    pub fn new_game_request(results_write: &ScraperResults, url: &str) -> ScraperHttpRequest<Self> {
        ScraperHttpRequest::new(
            results_write,
            url,
            Self {
                request_queue: None,
            },
        )
    }

    /// `isGameRequest`.
    pub fn is_game_request(&self) -> bool {
        self.request_queue.is_none()
    }
}

// The helpers of ES's anonymous namespace.

type Throw<T> = Result<T, String>;

fn get_string_or_throw(v: &Value, key: &str) -> Throw<String> {
    if !v.has_member(key) || !v.get(key).is_string() {
        return Err(format!(
            "rapidjson internal assertion failure: missing or non string key:{key}"
        ));
    }
    Ok(v.get(key).get_string().into_owned())
}

fn get_int_or_throw_key(v: &Value, key: &str) -> Throw<i32> {
    if !v.has_member(key) || !v.get(key).is_int() {
        return Err(format!(
            "rapidjson internal assertion failure: missing or non int key:{key}"
        ));
    }
    Ok(v.get(key).get_int())
}

fn get_int_or_throw(v: &Value) -> Throw<i32> {
    if !v.is_int() {
        return Err("rapidjson internal assertion failure: not an int".to_owned());
    }
    Ok(v.get_int())
}

fn get_boxart_image(v: &Value) -> Throw<String> {
    if !v.is_array() || v.size() == 0 {
        return Ok(String::new());
    }
    for i in 0..v.size() {
        let im = v.at(i);
        let r#type = get_string_or_throw(im, "type")?;
        let side = get_string_or_throw(im, "side")?;
        if r#type == "boxart" && side == "front" {
            return get_string_or_throw(im, "filename");
        }
    }
    get_string_or_throw(v.at(0), "filename")
}

/// `getDeveloperString` / `getPublisherString` / `getGenreString`: the
/// names of the known ids, joined with `", "`.
fn get_names_string(v: &Value, map: &std::collections::HashMap<i32, String>) -> Throw<String> {
    if !v.is_array() {
        return Ok(String::new());
    }
    let mut out = String::new();
    let mut first = true;
    for i in 0..v.size() {
        let Some(name) = map.get(&get_int_or_throw(v.at(i))?) else {
            continue;
        };
        if !first {
            out += ", ";
        }
        out += name;
        first = false;
    }
    Ok(out)
}

fn get_developer_string(v: &Value, resources: &TheGamesDBJSONRequestResources) -> Throw<String> {
    get_names_string(v, &resources.gamesdb_new_developers_map)
}

fn get_publisher_string(v: &Value, resources: &TheGamesDBJSONRequestResources) -> Throw<String> {
    get_names_string(v, &resources.gamesdb_new_publishers_map)
}

fn get_genre_string(v: &Value, resources: &TheGamesDBJSONRequestResources) -> Throw<String> {
    get_names_string(v, &resources.gamesdb_new_genres_map)
}

fn process_game(
    game: &Value,
    boxart: &Value,
    results: &mut Vec<ScraperSearchResult>,
    resources: &TheGamesDBJSONRequestResources,
) -> Throw<()> {
    let base_image_url_thumb = get_string_or_throw(boxart.get("base_url"), "thumb")?;
    let base_image_url_large = get_string_or_throw(boxart.get("base_url"), "large")?;

    let mut result = ScraperSearchResult::new();

    result
        .mdl
        .set("name", get_string_or_throw(game, "game_title")?);
    if game.has_member("overview") && game.get("overview").is_string() {
        result
            .mdl
            .set("desc", game.get("overview").get_string().into_owned());
    }
    if game.has_member("release_date") && game.get("release_date").is_string() {
        result.mdl.set(
            "releasedate",
            time_util::DateTime::from_time(time_util::string_to_time(
                &game.get("release_date").get_string(),
                "%Y-%m-%d",
            ))
            .get_iso_string(),
        );
    }
    if game.has_member("developers") && game.get("developers").is_array() {
        result.mdl.set(
            "developer",
            get_developer_string(game.get("developers"), resources)?,
        );
    }
    if game.has_member("publishers") && game.get("publishers").is_array() {
        result.mdl.set(
            "publisher",
            get_publisher_string(game.get("publishers"), resources)?,
        );
    }
    if game.has_member("genres") && game.get("genres").is_array() {
        result
            .mdl
            .set("genre", get_genre_string(game.get("genres"), resources)?);
    }
    if game.has_member("players") && game.get("players").is_int() {
        result
            .mdl
            .set("players", game.get("players").get_int().to_string());
    }

    if boxart.has_member("data") && boxart.get("data").is_object() {
        let id = get_int_or_throw_key(game, "id")?.to_string();
        if boxart.get("data").has_member(&id) {
            let image = get_boxart_image(boxart.get("data").get(&id))?;
            // ES bug fixed: an empty boxart list ("no image") gave the base
            // URLs + "/", whose download fails: accepting the result failed
            // (and stopped a batch scrape on an error box). No image now.
            if !image.is_empty() {
                result.thumbnail_url = base_image_url_thumb + "/" + &image;
                result.image_url = base_image_url_large + "/" + &image;
            }
        }
    }

    results.push(result);
    Ok(())
}

impl ScraperHttpProcess for TheGamesDBJSONRequest {
    /// `TheGamesDBJSONRequest::process`.
    fn process(&mut self, handle: &mut AsyncHandleBase, req: &HttpReq, results: &ScraperResults) {
        // assert(req->status() == HttpReq::REQ_SUCCESS): get_content checks it

        let doc = Document::parse(req.get_content());

        if let Some(code) = doc.get_parse_error() {
            let err = "TheGamesDBJSONRequest - Error parsing JSON. \n\t".to_owned()
                + get_parse_error_en(code);
            handle.set_error(&err);
            log::error!("{err}");
            return;
        }

        let root = doc.root();
        if !root.has_member("data")
            || !root.get("data").has_member("games")
            || !root.get("data").get("games").is_array()
        {
            let warn = "TheGamesDBJSONRequest - Response had no game data.\n";
            log::warn!("{warn}");
            return;
        }
        let games = root.get("data").get("games");

        if !root.has_member("include") || !root.get("include").has_member("boxart") {
            let warn = "TheGamesDBJSONRequest - Response had no include boxart data.\n";
            log::warn!("{warn}");
            return;
        }

        let boxart = root.get("include").get("boxart");

        if !boxart.has_member("base_url") || !boxart.has_member("data") || !boxart.is_object() {
            let warn = "TheGamesDBJSONRequest - Response include had no usable boxart data.\n";
            log::warn!("{warn}");
            return;
        }

        let mut results = results.borrow_mut();
        with_resources(|resources| {
            resources.ensure_resources();

            for i in 0..games.size() {
                let v = games.at(i);
                if let Err(e) = process_game(v, boxart, &mut results, resources) {
                    log::error!("Error while processing game: {e}");
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::scrapers::games_db_json_scraper_resources::test_api_url;
    use crate::app::scrapers::games_db_json_scraper_resources::tests::resource_routes;
    use crate::app::scrapers::scraper::test_util::{TestServer, finish, game, home, params};
    use crate::app::scrapers::scraper::{ScraperSearchHandle, start_scraper_search};
    use crate::core::async_handle::{AsyncHandle, AsyncHandleStatus};

    const KEY: &str = "445fcbc3f32bb2474bc27016b99eb963d318ee3a608212c543b9a79de1041600";
    const FIELDS: &str = "fields=players,publishers,genres,overview,last_updated,rating,platform,coop,youtube,os,processor,ram,hdd,video,sound,alternates&include=boxart";

    fn games_by_name() -> Vec<u8> {
        br#"{"code":200,"status":"Success","data":{"count":3,"games":[
          {"id":140,"game_title":"Super Mario World","release_date":"1990-11-21","platform":6,
           "players":2,"overview":"Mario's off on his biggest adventure ever.","last_updated":"2019-01-01 00:00:00",
           "rating":"E - Everyone","coop":"No","youtube":null,"developers":[1,99],"genres":[15,1],
           "publishers":[3]},
          {"id":141,"game_title":"Super Mario World 2","platform":6,"developers":["x"]},
          {"id":142,"game_title":"Super Mario All-Stars","platform":6,"players":null,
           "developers":null,"genres":[2]},
          {"id":143,"platform":6}
        ]},"include":{"boxart":{"base_url":{"original":"https://cdn.thegamesdb.net/images/original/",
          "small":"https://cdn.thegamesdb.net/images/small/","thumb":"https://cdn.thegamesdb.net/images/thumb/",
          "cropped_center_thumb":"https://cdn.thegamesdb.net/images/cropped_center_thumb/",
          "medium":"https://cdn.thegamesdb.net/images/medium/","large":"https://cdn.thegamesdb.net/images/large/"},
          "data":{"140":[{"id":1,"type":"boxart","side":"back","filename":"boxart/back/140-1.jpg","resolution":null},
                         {"id":2,"type":"boxart","side":"front","filename":"boxart/front/140-1.jpg","resolution":null}],
                  "142":[{"id":3,"type":"boxart","side":"back","filename":"boxart/back/142-1.jpg"}]}},
          "platform":{"6":{"id":6,"name":"Super Nintendo (SNES)","alias":"super-nintendo-snes"}}},
          "pages":{"previous":null,"current":"...","next":null},"remaining_monthly_allowance":2995}"#
            .to_vec()
    }

    fn search(
        server: &TestServer,
        name_override: &str,
        platforms: &[PlatformId],
        path: &str,
    ) -> Box<ScraperSearchHandle> {
        test_api_url::set(Some(format!("{}/v1", server.base)));
        let (system, game) = game("snes", platforms, path);
        let mut handle = start_scraper_search(&params(&system, &game, name_override));
        finish(handle.as_mut());
        handle
    }

    #[test]
    fn request_urls() {
        let _home = home();
        let server = TestServer::start(resource_routes());

        // the clean name, the mapped platforms (unknown ones skipped)
        let handle = search(
            &server,
            "",
            &[
                PlatformId::SuperNintendo,
                PlatformId::Scummvm,
                PlatformId::Arcade,
            ],
            "/roms/snes/Super Mario World (USA) [!].sfc",
        );
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Error);
        let requests = server.requests();
        let game_request = requests
            .iter()
            .find(|r| r.starts_with("/v1/Games"))
            .unwrap()
            .clone();
        assert_eq!(
            game_request,
            format!(
                "/v1/Games/ByGameName?apikey={KEY}&{FIELDS}&name=Super%20Mario%20World&filter%5Bplatform%5D=6,23"
            )
        );

        // an id
        search(
            &server,
            "id:140 &",
            &[PlatformId::SuperNintendo],
            "/roms/snes/a.sfc",
        );
        assert_eq!(
            server.requests().last().unwrap(),
            &format!("/v1/Games/ByGameID?apikey={KEY}&{FIELDS}&id=140%20%26")
        );

        // the override; no platform; a platform without id keeps an empty filter
        search(&server, "Zelda: Link", &[], "/roms/snes/a.sfc");
        assert_eq!(
            server.requests().last().unwrap(),
            &format!("/v1/Games/ByGameName?apikey={KEY}&{FIELDS}&name=Zelda%3A%20Link")
        );
        search(&server, "x", &[PlatformId::Scummvm], "/roms/snes/a.sfc");
        assert_eq!(
            server.requests().last().unwrap(),
            &format!("/v1/Games/ByGameName?apikey={KEY}&{FIELDS}&name=x&filter%5Bplatform%5D=")
        );
        test_api_url::set(None);
    }

    #[test]
    fn response_parsing() {
        let _home = home();
        let mut routes = resource_routes();
        routes.push(("/v1/Games/ByGameName".to_owned(), games_by_name()));
        let server = TestServer::start(routes);

        let handle = search(
            &server,
            "",
            &[PlatformId::SuperNintendo],
            "/roms/snes/Super Mario.sfc",
        );
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        let results = handle.get_results();
        // game 141 has a non-int developer, 143 no title: skipped
        assert_eq!(results.len(), 2);

        let r = &results[0];
        assert_eq!(r.mdl.get("name"), "Super Mario World");
        assert_eq!(
            r.mdl.get("desc"),
            "Mario's off on his biggest adventure ever."
        );
        assert_eq!(r.mdl.get("releasedate"), "19901121T000000");
        // unknown ids are skipped
        assert_eq!(r.mdl.get("developer"), "Nintendo EAD");
        assert_eq!(r.mdl.get("publisher"), "Nintendo");
        assert_eq!(r.mdl.get("genre"), "Platform, Action");
        assert_eq!(r.mdl.get("players"), "2");
        // the rating is not scraped
        assert_eq!(r.mdl.get("rating"), "0");
        assert_eq!(
            r.image_url,
            "https://cdn.thegamesdb.net/images/large//boxart/front/140-1.jpg"
        );
        assert_eq!(
            r.thumbnail_url,
            "https://cdn.thegamesdb.net/images/thumb//boxart/front/140-1.jpg"
        );
        assert!(r.image_type.is_empty());

        // missing fields keep their defaults; no front: the first image
        let r = &results[1];
        assert_eq!(r.mdl.get("name"), "Super Mario All-Stars");
        assert_eq!(r.mdl.get("desc"), "");
        assert_eq!(r.mdl.get("releasedate"), "not-a-date-time");
        assert_eq!(r.mdl.get("developer"), "unknown");
        assert_eq!(r.mdl.get("publisher"), "unknown");
        assert_eq!(r.mdl.get("genre"), "Adventure");
        assert_eq!(r.mdl.get("players"), "1");
        assert_eq!(
            r.image_url,
            "https://cdn.thegamesdb.net/images/large//boxart/back/142-1.jpg"
        );
        drop(results);
        test_api_url::set(None);
    }

    fn process(content: &[u8]) -> (AsyncHandleBase, Vec<ScraperSearchResult>) {
        let server = TestServer::start(vec![("/".to_owned(), content.to_vec())]);
        let results = ScraperResults::default();
        let mut req = TheGamesDBJSONRequest::new_game_request(&results, &server.base);
        assert!(req.processor().is_game_request());
        finish(&mut req);
        let base = req.base().clone();
        drop(req);
        let results = std::rc::Rc::try_unwrap(results).ok().unwrap().into_inner();
        (base, results)
    }

    #[test]
    fn response_errors() {
        let _home = home();
        // resources already cached: no download
        with_resources(|r| {
            r.gamesdb_new_developers_map.insert(1, "a".to_owned());
            r.gamesdb_new_publishers_map.insert(1, "b".to_owned());
            r.gamesdb_new_genres_map.insert(1, "c".to_owned());
        });

        let (base, results) = process(b"<html>Cloudflare</html>");
        assert_eq!(base.get_status(), AsyncHandleStatus::Error);
        assert_eq!(
            base.get_error(),
            "TheGamesDBJSONRequest - Error parsing JSON. \n\tInvalid value."
        );
        assert!(results.is_empty());

        // no data, no include, no usable boxart: done without results
        for content in [
            &br#"{"code":403,"status":"Invalid API key"}"#[..],
            br#"{"data":{"games":{}}}"#,
            br#"{"data":{"games":[{"id":1,"game_title":"a"}]}}"#,
            br#"{"data":{"games":[{"id":1,"game_title":"a"}]},"include":{"boxart":{"data":{}}}}"#,
            br#"{"data":{"games":[{"id":1,"game_title":"a"}]},"include":{"boxart":[]}}"#,
        ] {
            let (base, results) = process(content);
            assert_eq!(base.get_status(), AsyncHandleStatus::Done);
            assert!(results.is_empty());
        }

        // a base_url without thumb fails every game
        let (base, results) = process(
            br#"{"data":{"games":[{"id":1,"game_title":"a"}]},"include":{"boxart":{"base_url":{"large":"l"},"data":{}}}}"#,
        );
        assert_eq!(base.get_status(), AsyncHandleStatus::Done);
        assert!(results.is_empty());

        // ES bug fixed: an empty image list gives no image (ES: the base
        // URLs); a players number that is not an int keeps the default
        let (_, results) = process(
            br#"{"data":{"games":[{"id":1,"game_title":"a","players":1.0}]},"include":{"boxart":{"base_url":{"thumb":"t","large":"l"},"data":{"1":[]}}}}"#,
        );
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].mdl.get("players"), "1");
        assert_eq!(results[0].image_url, "");
        assert_eq!(results[0].thumbnail_url, "");
    }

    #[test]
    fn platform_table() {
        assert_eq!(GAMESDB_NEW_PLATFORMID_MAP.len(), 76);
        assert_eq!(gamesdb_platform_id(Tandy), Some("4941"));
        assert_eq!(gamesdb_platform_id(Daphne), Some("23"));
        assert_eq!(gamesdb_platform_id(Scummvm), None);
        assert_eq!(gamesdb_platform_id(BbcMicro), None);
    }
}
