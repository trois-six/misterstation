//! The IGDB scraper (`api.igdb.com/v4`, JSON), re-implemented from the
//! behavior of Batocera's `IGDBScraper.{h,cpp}` (item S14 of the Batocera
//! study).
//!
//! * Authentication: the user's own Twitch application (`IGDBClientID` /
//!   `IGDBSecret`, created on dev.twitch.tv): an app access token from
//!   `id.twitch.tv/oauth2/token` (client credentials grant), reused for 30
//!   minutes after its last use. Requests carry `Client-ID` and
//!   `Authorization: Bearer <token>`.
//! * Search: an Apicalypse query POSTed to `/v4/games` (10 games), one per
//!   IGDB platform of the system (`where release_dates.platform = <id>`),
//!   or a single one without platform filter.
//! * Results: name, summary, developer and publisher (the involved
//!   companies), the cover (`thumbnail`), the first screenshot (`image`)
//!   and, with `ScrapeFanart`, the first artwork.
//!
//! The engine is listed even without credentials (as in Batocera): a search
//! then fails with `INVALID CREDENTIALS`.
//!
//! # Cost
//!
//! Nothing until the engine is used. Then one token request per 30 minutes
//! of use, and one HTTPS POST per IGDB platform of the system, answered
//! with up to 10 games (some tens of kilobytes). IGDB allows 4 requests per
//! second: one game at a time (`max_threads` 1), `429` answers are retried.
//! The images are IGDB's originals (`t_original` covers, `t_1080p`
//! artworks): larger downloads, resized after download like every scraped
//! image.
//!
//! # Differences from Batocera
//!
//! * The token request does not block (see `scraper_engine`); missing or
//!   refused credentials fail manual searches too (Batocera shows no
//!   result).
//! * Batocera bug fixed: the query was built as `fields ...; limit 10;
//!   search "<name>";fields ...; limit 10;` (a `+` where a `;` was meant
//!   chained two `+=`); it is `fields ...; search "<name>"; limit 10;`.
//!   A `"` in the name is escaped (it ended the search string).
//! * Batocera bug fixed: the body was sent as a form with a
//!   `ContentType: text/plain` header (missing dash); it is sent as
//!   `Content-Type: text/plain`, and the Twitch secret is URL-encoded.

use std::cell::RefCell;

use crate::app::platform_id::PlatformId;
use crate::app::system_data::SystemData;
use crate::core::http_req::{HttpReq, HttpReqOptions};
use crate::core::settings;
use crate::core::utils::{file_system_util, string_util};

use super::rapid_json::{Document, Value, get_parse_error_en};
use super::scraper::{ScraperRequest, ScraperRequestQueue, ScraperResults, ScraperSearchParams};
use super::scraper_engine::{
    EngineHttpRequest, EngineProcess, EngineResult, FailedRequest, INVALID_CREDENTIALS,
    MediaSource, ProcessContext, ScraperEngine, TokenCache, TokenRequest, engine_url, push_result,
};

use PlatformId::*;

/// The engine.
pub const ENGINE: ScraperEngine = ScraperEngine {
    name: "IGDB",
    generate: igdb_generate_scraper_requests,
    is_available: || true,
    is_supported_platform,
    supported_medias: &[
        MediaSource::Screenshot,
        MediaSource::Box2d,
        MediaSource::FanArt,
    ],
    max_threads: 1,
};

const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";
const GAMES_URL: &str = "https://api.igdb.com/v4/games";
const IMAGE_URL: &str = "https://images.igdb.com/igdb/image/upload/";

/// The fields asked for (Batocera's list; some are not used).
const FIELDS: &str = "fields id, name, platforms.name, genres.name, game_modes.name, \
    multiplayer_modes.offlinemax, release_dates.date, release_dates.region, \
    release_dates.platform, cover.*, screenshots.*, artworks.*, url, summary, \
    aggregated_rating, involved_companies.company.name, involved_companies.developer, \
    involved_companies.publisher ;";

/// `igdb_platformids` (an `std::map`: sorted by platform; a value may list
/// several ids).
pub const IGDB_PLATFORMIDS: &[(PlatformId, &str)] = &[
    (Threedo, "50"),
    (Amiga, "16"),
    (AmstradCpc, "25"),
    (AppleIi, "75"),
    (Arcade, "52"), // Has special filtering
    (Atari800, "89769"),
    (Atari2600, "59"),
    (Atari5200, "66"),
    (Atari7800, "60"),
    (AtariLynx, "61"),
    (AtariSt, "63"),
    (AtariJaguar, "62"),
    (AtariJaguarCd, "410"),
    (AtariXe, "65"),
    (BbcMicro, "69"), // ACORN_BBC_MICRO
    (Colecovision, "68"),
    (Commodore64, "15"),
    (Xbox, "11"),
    (Xbox360, "12"),
    (Msx, "27"),
    (Neogeo, "79"),
    (NeogeoCd, "136"),
    (NeogeoPocket, "119"),
    (NeogeoPocketColor, "120"),
    (Nintendo3ds, "37"),
    (Nintendo64, "4"),
    (NintendoDs, "20"),
    (NintendoEntertainmentSystem, "18"),
    (FairchildChannelf, "127"),
    (GameBoy, "33"),
    (GameBoyAdvance, "24"),
    (GameBoyColor, "22"),
    (NintendoGamecube, "21"),
    (NintendoWii, "5"),
    (NintendoWiiU, "41"),
    (NintendoVirtualBoy, "87"),
    (NintendoGameAndWatch, "307"),
    (NintendoSwitch, "130"),
    (Pc, "13"),
    (Sega32x, "30"),
    (SegaCd, "78"),
    (SegaDreamcast, "23"),
    (SegaGameGear, "35"),
    (SegaGenesis, "29"),
    (SegaMasterSystem, "64"),
    (SegaSaturn, "32"),
    (SegaSg1000, "84"),
    (Playstation, "131"),
    (Playstation2, "8"),
    (Playstation3, "9"),
    (PlaystationVita, "46"),
    (PlaystationPortable, "38"),
    (SuperNintendo, "19"),
    (Scummvm, "6"),
    (SharpX1, "77"),
    (SharpX6800, "121"),
    (ThomsonMoto, "156"),
    (NecPc8801, "125"),
    (NecPc9801, "149"),
    (Turbografx16, "86"),
    (TurbografxCd, "150"),
    (NecPcfx, "274"),
    (Wonderswan, "57"),
    (WonderswanColor, "123"),
    (ZxSpectrum, "2"),
    (Zx81Sinclar, "373"),
    (VideopacOdyssey2, "133"),
    (Vectrex, "70"),
    (Trs80ColorComputer, "126"),
    (Ti99, "129"),
    (Fmtowns, "118"),
    (Nintendo64DiskDrive, "4"),
    (SegaChihiro, "52"),
    (SegaPico, "339"),
    (Supergrafx, "128"),
    (Amigacd32, "114"),
    (Amigacdtv, "158"),
    (Atomiswave, "52"),
    (Gx4000, "25"),
    (Moonlight, "13,6"), // "Windows"
    (Satellaview, "306"),
    (Apple2gs, "115"),
    (WataraSupervision, "415"),
    (Vic20, "71"),
    (SuperCassetteVision, "376"),
    (CommodorePet, "90"),
    (CommodorePlus4, "94"),
    (AcornAtom, "116"),
    (AcornElectron, "134"),
    (Archimedes, "116"),
    (Adam, "68"),
    (PhilipsCdi, "117"),
    (SuperNintendoMsu1, "19"),
    (FujitsuFm7, "152"),
    (Astrocade, "91"),
    (Teknoparrot, "52"),
];

fn igdb_platform_ids(platform: PlatformId) -> Option<&'static str> {
    IGDB_PLATFORMIDS
        .iter()
        .find(|(p, _)| *p == platform)
        .map(|(_, ids)| *ids)
}

thread_local! {
    /// `mToken` / `mTokenDate`.
    static TOKEN: RefCell<TokenCache> = const { RefCell::new(TokenCache::new()) };
}

/// `isSupportedPlatform`.
pub fn is_supported_platform(system: &SystemData) -> bool {
    system
        .get_platform_ids()
        .iter()
        .any(|p| igdb_platform_ids(*p).is_some())
}

/// The Apicalypse query of a game name, without platform filter.
pub fn search_query(name: &str) -> String {
    let name = name.replace('\\', "\\\\").replace('"', "\\\"");
    FIELDS.to_owned() + " search \"" + &name + "\"; limit 10;"
}

/// The queries of a search: one per IGDB platform of the system, or one
/// without filter.
pub fn search_queries(params: &ScraperSearchParams) -> Vec<String> {
    let mut clean_name = params.name_override.clone();
    if clean_name.is_empty() {
        clean_name =
            string_util::remove_parenthesis(&file_system_util::get_stem(params.game.get_path()));
    }
    let data = search_query(&clean_name);

    let mut queries = Vec::new();
    for platform in params.system.get_platform_ids() {
        let Some(ids) = igdb_platform_ids(*platform) else {
            continue;
        };
        for platform_id in ids.split(',').filter(|s| !s.is_empty()) {
            queries.push(data.clone() + " where release_dates.platform = " + platform_id + ";");
        }
    }

    if queries.is_empty() {
        queries.push(data);
    }
    queries
}

/// The Twitch token of an `oauth2/token` answer.
fn parse_token(body: &[u8]) -> Option<String> {
    let doc = Document::parse(body);
    let token = doc.root().find_member("access_token")?;
    (!doc.has_parse_error() && token.is_string()).then(|| token.get_string().into_owned())
}

/// `generateRequests`.
pub fn igdb_generate_scraper_requests(
    params: &ScraperSearchParams,
    requests: &ScraperRequestQueue,
    results: &ScraperResults,
) {
    let client_id = settings::get_string("IGDBClientID");
    let secret = settings::get_string("IGDBSecret");
    if client_id.is_empty() || secret.is_empty() {
        requests
            .borrow_mut()
            .push_back(Box::new(FailedRequest::new(INVALID_CREDENTIALS)));
        return;
    }
    let key = format!("{client_id}:{secret}");

    let queries = search_queries(params);
    let queue = requests.clone();
    let results = results.clone();
    let url = engine_url(GAMES_URL);
    let header_client_id = client_id.clone();
    let make = move |token: &str| -> Vec<Box<dyn ScraperRequest>> {
        queries
            .into_iter()
            .map(|query| {
                let options = HttpReqOptions {
                    custom_headers: vec![
                        "Client-ID: ".to_owned() + &header_client_id,
                        "Authorization: Bearer ".to_owned() + token,
                        "Content-Type: text/plain".to_owned(),
                        "Accept: application/json".to_owned(),
                    ],
                    data_to_post: query,
                    ..HttpReqOptions::default()
                };
                let request = EngineHttpRequest::new(&queue, &results, &url, options, IGDBRequest);
                Box::new(request) as Box<dyn ScraperRequest>
            })
            .collect()
    };

    if let Some(token) = TOKEN.with(|t| t.borrow_mut().get(&key)) {
        let made = make(&token);
        requests.borrow_mut().extend(made);
        return;
    }

    let options = HttpReqOptions {
        custom_headers: vec!["Content-Type: application/x-www-form-urlencoded".to_owned()],
        data_to_post: "client_id=".to_owned()
            + &HttpReq::url_encode(&client_id)
            + "&client_secret="
            + &HttpReq::url_encode(&secret)
            + "&grant_type=client_credentials",
        ..HttpReqOptions::default()
    };
    let request = TokenRequest::new(
        requests,
        &engine_url(TOKEN_URL),
        options,
        &TOKEN,
        key,
        parse_token,
        Box::new(make),
    );
    requests.borrow_mut().push_back(Box::new(request));
}

/// `class IGDBRequest`: the processing of a search answer.
pub struct IGDBRequest;

fn string_member(v: &Value, key: &str) -> Option<String> {
    let value = v.find_member(key)?;
    value.is_string().then(|| value.get_string().into_owned())
}

/// The `image_id` of the first entry of an image list that has one.
fn first_image_id(list: &Value) -> Option<String> {
    (0..list.size()).find_map(|i| string_member(list.at(i), "image_id"))
}

/// `processIgdbGame`.
fn process_game(game: &Value, fanart: bool) -> EngineResult {
    let mut result = EngineResult::new(ENGINE.name);
    let mdl = &mut result.result.mdl;

    if let Some(name) = string_member(game, "name") {
        mdl.set("name", name);
    }

    if let Some(summary) = string_member(game, "summary") {
        mdl.set("desc", summary);
    }

    mdl.set("rating", "-1");

    let companies = game.get("involved_companies");
    for i in 0..companies.size() {
        let involved_company = companies.at(i);
        let Some(company_name) = string_member(involved_company.get("company"), "name") else {
            continue;
        };
        if company_name.is_empty() {
            continue;
        }

        if *involved_company.get("developer") == Value::True {
            mdl.set("developer", company_name.clone());
        }

        if *involved_company.get("publisher") == Value::True {
            mdl.set("publisher", company_name);
        }
    }

    if let Some(cover) = string_member(game.get("cover"), "image_id") {
        result.set_media(
            "thumbnail",
            IMAGE_URL.to_owned() + "t_original/" + &cover + ".jpg",
            String::new(),
        );
    }

    if let Some(screenshot) = first_image_id(game.get("screenshots")) {
        result.set_media(
            "image",
            IMAGE_URL.to_owned() + "t_screenshot_huge/" + &screenshot + ".jpg",
            String::new(),
        );
    }

    if fanart && let Some(artwork) = first_image_id(game.get("artworks")) {
        result.set_media(
            "fanart",
            IMAGE_URL.to_owned() + "t_1080p/" + &artwork + ".jpg",
            String::new(),
        );
    }

    result
}

impl EngineProcess for IGDBRequest {
    /// `IGDBRequest::process`.
    fn process(&mut self, ctx: ProcessContext<'_>, body: &[u8]) {
        let doc = Document::parse(body);

        if let Some(code) = doc.get_parse_error() {
            let err =
                "IGDBRequest - Error parsing JSON. \n\t".to_owned() + get_parse_error_en(code);
            ctx.handle.set_error(&err);
            log::error!("{err}");
            return;
        }

        let root = doc.root();
        if !root.is_array() || root.size() == 0 {
            log::warn!("IGDBRequest - Response is not valid.\n");
            return;
        }

        let fanart = settings::get_bool("ScrapeFanart");
        let mut results = ctx.results.borrow_mut();
        for i in 0..root.size() {
            push_result(&mut results, process_game(root.at(i), fanart));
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

    fn search(platforms: &[PlatformId], path: &str, name: &str) -> Box<ScraperSearchHandle> {
        let (system, game) = game("x", platforms, path);
        let mut handle = Box::new(ScraperSearchHandle::new());
        (ENGINE.generate)(
            &params(&system, &game, name),
            handle.request_queue(),
            handle.results(),
        );
        finish(handle.as_mut());
        handle
    }

    fn login() {
        settings::set_string("IGDBClientID", "cid");
        settings::set_string("IGDBSecret", "s+cret");
        TOKEN.with(|t| t.borrow_mut().clear());
    }

    #[test]
    fn credentials_and_token() {
        let _home = home();
        TOKEN.with(|t| t.borrow_mut().clear());
        // listed without credentials, but a search fails
        assert!((ENGINE.is_available)());
        let handle = search(&[SuperNintendo], "/roms/snes/Zelda.sfc", "");
        assert_eq!(handle.base().get_error(), INVALID_CREDENTIALS);

        login();
        let server = Server::start(vec![
            (
                "/oauth2/token",
                vec![Reply::ok(
                    br#"{"access_token":"tok","expires_in":5000000,"token_type":"bearer"}"#,
                )],
            ),
            ("/v4/games", vec![Reply::ok(b"[]")]),
        ]);
        let handle = search(&[SuperNintendo], "/roms/snes/Zelda (USA).sfc", "");
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        search(&[SuperNintendo], "/roms/snes/Mario.sfc", "");

        let requests = server.requests();
        assert_eq!(requests.len(), 3);
        let token = &requests[0];
        assert_eq!(token.method, "POST");
        assert_eq!(token.target, "/oauth2/token");
        assert_eq!(
            token.body,
            "client_id=cid&client_secret=s%2Bcret&grant_type=client_credentials"
        );
        let games = &requests[1];
        assert_eq!(games.method, "POST");
        assert_eq!(games.target, "/v4/games");
        assert_eq!(games.header("Client-ID"), Some("cid"));
        assert_eq!(games.header("Authorization"), Some("Bearer tok"));
        assert_eq!(games.header("Content-Type"), Some("text/plain"));
        assert_eq!(games.header("Accept"), Some("application/json"));
        assert_eq!(
            games.body,
            FIELDS.to_owned() + " search \"Zelda\"; limit 10; where release_dates.platform = 19;"
        );
        // the token is reused
        assert_eq!(requests[2].target, "/v4/games");
        assert!(requests[2].body.contains("search \"Mario\";"));

        // a refused secret
        TOKEN.with(|t| t.borrow_mut().clear());
        let _server = Server::start(vec![(
            "/oauth2/token",
            vec![Reply::status(
                "400 Bad Request",
                br#"{"status":400,"message":"invalid client secret"}"#,
            )],
        )]);
        let handle = search(&[SuperNintendo], "/roms/snes/Zelda.sfc", "");
        assert_eq!(handle.base().get_error(), INVALID_CREDENTIALS);
    }

    #[test]
    fn queries() {
        let _home = home();
        let queries = |platforms: &[PlatformId], name: &str| {
            let (system, game) = game("x", platforms, "/roms/x/Doom (v1.9).wad");
            search_queries(&params(&system, &game, name))
        };
        let base = FIELDS.to_owned() + " search \"Doom\"; limit 10;";
        // one per platform id
        assert_eq!(
            queries(&[Moonlight, Zmachine], ""),
            [
                base.clone() + " where release_dates.platform = 13;",
                base.clone() + " where release_dates.platform = 6;",
            ]
        );
        // none known: no filter
        assert_eq!(queries(&[Zmachine], ""), std::slice::from_ref(&base));
        assert_eq!(queries(&[], ""), [base]);
        // the name override, quotes escaped
        assert_eq!(
            queries(&[], "Say \"hi\""),
            [FIELDS.to_owned() + " search \"Say \\\"hi\\\"\"; limit 10;"]
        );
    }

    #[test]
    fn response_parsing() {
        let _home = home();
        login();
        settings::set_bool("ScrapeFanart", true);
        let _server = Server::start(vec![
            ("/oauth2/token", vec![Reply::ok(br#"{"access_token":"t"}"#)]),
            ("/v4/games", vec![Reply::ok(&fixture("igdb_games.json"))]),
        ]);
        let handle = search(&[SuperNintendo], "/roms/snes/Zelda.sfc", "");
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        let results = handle.get_results();
        assert_eq!(results.len(), 2);

        let r = &results[0];
        assert_eq!(r.mdl.get("name"), "The Legend of Zelda: A Link to the Past");
        assert_eq!(r.mdl.get("desc"), "Link sets out to save Hyrule.");
        assert_eq!(r.mdl.get("developer"), "Nintendo EAD");
        assert_eq!(r.mdl.get("publisher"), "Nintendo");
        assert_eq!(r.mdl.get("rating"), "-1");
        // the first screenshot with an id
        assert_eq!(
            r.image_url,
            "https://images.igdb.com/igdb/image/upload/t_screenshot_huge/sc2.jpg"
        );
        assert_eq!(r.image_type, "");

        // only a name
        let r = &results[1];
        assert_eq!(r.mdl.get("name"), "Zelda Classic");
        assert_eq!(r.mdl.get("developer"), "unknown");
        assert_eq!(r.image_url, "");
    }

    #[test]
    fn media_selection() {
        let doc = Document::parse(&fixture("igdb_games.json"));
        let game = doc.root().at(0);
        let r = process_game(game, true);
        let url = |m: &str| r.media(m).map(|m| m.url.as_str());
        assert_eq!(
            url("thumbnail"),
            Some("https://images.igdb.com/igdb/image/upload/t_original/co1.jpg")
        );
        assert_eq!(
            url("fanart"),
            Some("https://images.igdb.com/igdb/image/upload/t_1080p/ar1.jpg")
        );
        let r = process_game(game, false);
        assert!(r.media("fanart").is_none());
        assert_eq!(r.medias.len(), 2);
    }

    #[test]
    fn response_errors() {
        let _home = home();
        login();
        let cases: [(&[u8], AsyncHandleStatus); 3] = [
            (b"<html>", AsyncHandleStatus::Error),
            (br#"{"message":"x"}"#, AsyncHandleStatus::Done),
            (b"[]", AsyncHandleStatus::Done),
        ];
        for (body, status) in cases {
            let _server = Server::start(vec![
                ("/oauth2/token", vec![Reply::ok(br#"{"access_token":"t"}"#)]),
                ("/v4/games", vec![Reply::ok(body)]),
            ]);
            let handle = search(&[SuperNintendo], "/roms/snes/Zelda.sfc", "");
            assert_eq!(handle.base().get_status(), status);
            if status == AsyncHandleStatus::Error {
                assert_eq!(
                    handle.base().get_error(),
                    "IGDBRequest - Error parsing JSON. \n\tInvalid value."
                );
            } else {
                assert!(handle.get_results().is_empty());
            }
        }
    }

    #[test]
    fn platforms() {
        let _home = home();
        assert_eq!(igdb_platform_ids(Moonlight), Some("13,6"));
        assert_eq!(igdb_platform_ids(BbcMicro), Some("69"));
        let (snes, _) = game("snes", &[SuperNintendo], "/a");
        let (z, _) = game("z", &[Zmachine], "/a");
        assert!(is_supported_platform(&snes));
        assert!(!is_supported_platform(&z));
    }
}
