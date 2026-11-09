//! The HfsDB scraper (`db.hfsplay.fr`, JSON REST API), re-implemented from
//! the behavior of Batocera's `HfsDBScraper.{h,cpp}` (item S13 of the
//! Batocera study).
//!
//! * Authentication: the user's own HfsDB account (`HfsDBUser` /
//!   `HfsDBPass`; Batocera builds its developer login in instead). A token
//!   is requested from `auth/token` (POST, HTTP Basic authentication) and
//!   reused for 30 minutes after its last use; every request then carries
//!   `Authorization: Token <token>`. Without an account the engine is not
//!   listed.
//! * Search: per platform of the system (`games?search=<name>&system=<id>`,
//!   25 results), or the whole base when no platform maps; arcade games
//!   are looked up by their ROM name in the media descriptions
//!   (`games?medias__description=<name>&system_id=29794`, first result
//!   only), and results of console systems are dropped.
//! * Names and descriptions in the UI language, else English; genre,
//!   players, developer, publisher, the first valid release date (world,
//!   US, PAL, Japan); ten media types.
//!
//! # Cost
//!
//! Nothing until the engine is used. Then one token request per 30
//! minutes of use (kept in memory, per thread) and one HTTPS request per
//! platform of the game's system; the answers (25 games with their media
//! lists) are parsed whole, a few hundred kilobytes at most. One game at a
//! time (`max_threads` 1).
//!
//! # Differences from Batocera
//!
//! * The token request does not block (see `scraper_engine`); a refused
//!   account fails the search with `INVALID CREDENTIALS` in manual
//!   searches too (Batocera then shows no result).
//! * Batocera bug fixed: the arcade filter dropped every arcade game, as
//!   the TeknoParrot entry of the platform table carries the arcade system
//!   id; TeknoParrot is treated as arcade.
//! * Batocera bug fixed: the login was posted without URL encoding (a `&`
//!   in a password broke it).
//! * Batocera bug fixed: the media extension was taken from the last `.`
//!   of the whole URL (`.fr/...` for a file without extension); it is the
//!   file name's.

use std::cell::RefCell;

use crate::app::platform_id::PlatformId;
use crate::app::system_data::SystemData;
use crate::core::http_req::{HttpReq, HttpReqOptions};
use crate::core::settings;
use crate::core::system_conf;
use crate::core::utils::{file_system_util, string_util, time_util};

use super::rapid_json::{Document, Value, get_parse_error_en};
use super::scraper::{ScraperRequest, ScraperRequestQueue, ScraperResults, ScraperSearchParams};
use super::scraper_engine::{
    EngineHttpRequest, EngineProcess, EngineResult, FailedRequest, INVALID_CREDENTIALS,
    MediaOptions, MediaSource, ProcessContext, ScraperEngine, TokenCache, TokenRequest, engine_url,
    push_result,
};

use PlatformId::*;

/// The engine.
pub const ENGINE: ScraperEngine = ScraperEngine {
    name: "HfsDB",
    generate: hfsdb_generate_scraper_requests,
    is_available: has_credentials,
    is_supported_platform,
    supported_medias: &[
        MediaSource::Screenshot,
        MediaSource::Box2d,
        MediaSource::Box3d,
        MediaSource::Marquee,
        MediaSource::Wheel,
        MediaSource::TitleShot,
        MediaSource::Video,
        MediaSource::FanArt,
        MediaSource::Manual,
        MediaSource::BoxBack,
    ],
    max_threads: 1,
};

/// The settings holding the user's account.
pub const USER_SETTING: &str = "HfsDBUser";
pub const PASSWORD_SETTING: &str = "HfsDBPass";

const API_URL: &str = "https://db.hfsplay.fr/api/v1/";
const TOKEN_URL: &str = "https://db.hfsplay.fr/api/v1/auth/token";

/// HfsDB's arcade system.
const ARCADE_SYSTEM_ID: &str = "29794";

/// `hfsdb_platformids` (an `std::map`: sorted by platform; a value may
/// list several ids).
pub const HFSDB_PLATFORMIDS: &[(PlatformId, &str)] = &[
    (Threedo, "82826"),
    (Amiga, "36003"),
    (AmstradCpc, "239404"),
    (AppleIi, "139807"),
    (Arcade, "29794"), // Has special filtering
    (Atari800, "89769"),
    (Atari2600, "84224"),
    (Atari5200, "84223"),
    (Atari7800, "84225"),
    (AtariLynx, "33756"),
    (AtariSt, "82160"),
    (AtariJaguar, "84220"),
    (AtariJaguarCd, "84220"),
    (AtariXe, "240841"),
    (Colecovision, "83499"),
    (Commodore64, "168000"),
    (Xbox, "144719"),
    (Xbox360, "145692"),
    (Msx, "113089"),
    (Neogeo, "29794"),
    (NeogeoCd, "237944"),
    (NeogeoPocket, "33980"),
    (NeogeoPocketColor, "33980"),
    (Nintendo3ds, "148845"),
    (Nintendo64, "32765"),
    (NintendoDs, "98132"),
    (NintendoEntertainmentSystem, "36012"),
    (FairchildChannelf, "35853"),
    (GameBoy, "36022"),
    (GameBoyAdvance, "89234"),
    (GameBoyColor, "89235"),
    (NintendoGamecube, "82825"),
    (NintendoWii, "89530"),
    (NintendoWiiU, "88837"),
    (NintendoVirtualBoy, "36396"),
    (NintendoGameAndWatch, "190542"),
    (NintendoSwitch, "83485"),
    (Pc, "82805"),
    (Sega32x, "33731"),
    (SegaCd, "83493"),
    (SegaDreamcast, "83702"),
    (SegaGameGear, "33807"),
    (SegaGenesis, "33149"),
    (SegaMasterSystem, "82166"),
    (SegaSaturn, "82924"),
    (SegaSg1000, "75225"),
    (Playstation, "82937"),
    (Playstation2, "83494"),
    (Playstation3, "91841"),
    (PlaystationVita, "91844"),
    (PlaystationPortable, "91845"),
    (SuperNintendo, "82351"),
    (Scummvm, "82805"),
    (SharpX1, "248941"),
    (SharpX6800, "239578"),
    (Solarus, "82805"),
    (ThomsonMoto, "183673"),
    (NecPc8801, "240898"),
    (NecPc9801, "240901"),
    (Turbografx16, "30273"),
    (TurbografxCd, "138489"),
    (NecPcfx, "240904"),
    (Wonderswan, "36312"),
    (WonderswanColor, "36345"),
    (ZxSpectrum, "100295"),
    (Zx81Sinclar, "190538"),
    (VideopacOdyssey2, "35882"),
    (Vectrex, "80424"),
    (Trs80ColorComputer, "240922"),
    (Ti99, "240924"),
    (Fmtowns, "238067"),
    (Nintendo64DiskDrive, "33139"),
    (SuperGameBoy, "36022"),
    (SegaChihiro, "75535"),
    (SegaPico, "175183"),
    (Supergrafx, "30443"),
    (Amigacd32, "136126"),
    (Amigacdtv, "35808"),
    (Atomiswave, "29731"),
    (Cavestory, "75768"),
    (Gx4000, "30250"),
    (Moonlight, "82805,84756"), // "Windows"
    (Naomi, "36453"),
    (Satellaview, "190500"),
    (Sufamiturbo, "190497"),
    (VtechSocrates, "240929"),
    (Oricatmos, "240911"),
    (Apple2gs, "240837"),
    (WataraSupervision, "190515"),
    (Vic20, "174662"),
    (SuperCassetteVision, "189145"),
    (Easyrpg, "82805"),
    (CommodorePet, "240850"),
    (CommodorePlus4, "240851"),
    (AcornAtom, "138925"),
    (AcornElectron, "124274"),
    (NokiaNgage, "128704"),
    (Astrocade, "75808"),
    (Archimedes, "137569"),
    (Adam, "240844"),
    (PhilipsCdi, "190532"),
    (SuperNintendoMsu1, "82351"),
    (FujitsuFm7, "240860"),
    (CasioPv1000, "190512"),
    (EntexAdventureVision, "35850"),
    (EmersonArcadia2001, "129592"),
    (HartungGameMaster, "240872"),
    (CreatonicMegaDuck, "239486"),
    (FuntechSuperACan, "240863"),
    (TomyTutor, "240926"),
    (ApfMp1000, "139722"),
    (CamputerLynx, "240842"),
    (EpochGamepocket, "190501"),
    (Gp32, "240869"),
    (BbcMicro, "190502"), // ACORN_BBC_MICRO
    (Teknoparrot, "29794"),
];

fn hfsdb_platform_ids(platform: PlatformId) -> Option<&'static str> {
    HFSDB_PLATFORMIDS
        .iter()
        .find(|(p, _)| *p == platform)
        .map(|(_, ids)| *ids)
}

thread_local! {
    /// `mToken` / `mTokenDate`.
    static TOKEN: RefCell<TokenCache> = const { RefCell::new(TokenCache::new()) };
}

/// The user's account, when both fields are set.
fn credentials() -> Option<(String, String)> {
    let user = settings::get_string_or(USER_SETTING, "");
    let pass = settings::get_string_or(PASSWORD_SETTING, "");
    (!user.is_empty() && !pass.is_empty()).then_some((user, pass))
}

/// Whether the user entered an HfsDB account (the engine is listed).
pub fn has_credentials() -> bool {
    credentials().is_some()
}

/// `isSupportedPlatform`.
pub fn is_supported_platform(system: &SystemData) -> bool {
    system
        .get_platform_ids()
        .iter()
        .any(|p| hfsdb_platform_ids(*p).is_some())
}

/// The search URLs of a game (Batocera's `generateRequests` after the
/// token).
pub fn search_urls(params: &ScraperSearchParams) -> Vec<String> {
    let path = engine_url(API_URL);
    let is_arcade = params.system.has_platform_id(Arcade);

    let mut clean_name = params.name_override.clone();
    if clean_name.is_empty() {
        clean_name =
            string_util::remove_parenthesis(&file_system_util::get_stem(params.game.get_path()));
    }

    let mut urls = Vec::new();
    let mut use_md5 = false;

    if params.name_override.is_empty() && is_arcade {
        urls.push(
            path.clone()
                + "games?medias__description="
                + &HttpReq::url_encode(&clean_name)
                + "&system_id="
                + ARCADE_SYSTEM_ID,
        );
        use_md5 = true;
    }

    if !use_md5 {
        if !is_arcade {
            // Do special post-processing for arcade systems
            for platform in params.system.get_platform_ids() {
                let Some(ids) = hfsdb_platform_ids(*platform) else {
                    continue;
                };
                for platform_id in ids.split(',').filter(|s| !s.is_empty()) {
                    urls.push(
                        path.clone()
                            + "games?search="
                            + &HttpReq::url_encode(&clean_name)
                            + "&system="
                            + &HttpReq::url_encode(platform_id.trim())
                            + "&limit=25",
                    );
                }
            }
        }

        if urls.is_empty() {
            urls.push(path + "games?search=" + &HttpReq::url_encode(&clean_name) + "&limit=25");
        }
    }

    urls
}

/// The `auth/token` request options for an account.
fn token_options(user: &str, pass: &str) -> HttpReqOptions {
    let basic_auth = super::scraper_engine::base64_encode(format!("{user}:{pass}").as_bytes());
    HttpReqOptions {
        data_to_post: "&username=".to_owned()
            + &HttpReq::url_encode(user)
            + "&password="
            + &HttpReq::url_encode(pass),
        custom_headers: vec!["Authorization: Basic ".to_owned() + &basic_auth],
        ..HttpReqOptions::default()
    }
}

/// The token of an `auth/token` answer.
fn parse_token(body: &[u8]) -> Option<String> {
    let doc = Document::parse(body);
    let token = doc.root().find_member("token")?;
    (!doc.has_parse_error() && token.is_string()).then(|| token.get_string().into_owned())
}

/// `generateRequests`.
pub fn hfsdb_generate_scraper_requests(
    params: &ScraperSearchParams,
    requests: &ScraperRequestQueue,
    results: &ScraperResults,
) {
    let Some((user, pass)) = credentials() else {
        requests
            .borrow_mut()
            .push_back(Box::new(FailedRequest::new(INVALID_CREDENTIALS)));
        return;
    };
    let key = format!("{user}:{pass}");

    let urls = search_urls(params);
    let is_arcade = params.system.has_platform_id(Arcade);
    let queue = requests.clone();
    let results = results.clone();
    let make = move |token: &str| -> Vec<Box<dyn ScraperRequest>> {
        let options = HttpReqOptions {
            custom_headers: vec!["Authorization: Token ".to_owned() + token],
            ..HttpReqOptions::default()
        };
        urls.iter()
            .map(|url| {
                let request = EngineHttpRequest::new(
                    &queue,
                    &results,
                    url,
                    options.clone(),
                    HfsDBRequest { is_arcade },
                );
                Box::new(request) as Box<dyn ScraperRequest>
            })
            .collect()
    };

    if let Some(token) = TOKEN.with(|t| t.borrow_mut().get(&key)) {
        let made = make(&token);
        requests.borrow_mut().extend(made);
        return;
    }

    let request = TokenRequest::new(
        requests,
        &engine_url(TOKEN_URL),
        token_options(&user, &pass),
        &TOKEN,
        key,
        parse_token,
        Box::new(make),
    );
    requests.borrow_mut().push_back(Box::new(request));
}

/// `class HfsDBRequest`: the processing of a search answer.
pub struct HfsDBRequest {
    is_arcade: bool,
}

fn string_member(v: &Value, key: &str) -> Option<String> {
    let value = v.find_member(key)?;
    value.is_string().then(|| value.get_string().into_owned())
}

/// `getMediaTagNames`: `type` or `type/subtype` of the media of a source.
fn get_media_tag_names(image_source: &str) -> &'static [&'static str] {
    match image_source {
        "ss" | "mixrbv2" | "mixrbv1" | "mixrbv" => {
            &["screenshot/in game", "screenshot/title", "screenshot"]
        }
        "sstitle" => &["screenshot/title", "screenshot/in game", "screenshot"],
        "box-2D" => &["cover2d/front", "cover2d", "artwork/Flyer", "cover3d"],
        "box-3D" => &["cover3d", "cover2d/front"],
        "wheel" | "wheel-hd" => &["logo"],
        "marquee" => &["wheel", "artwork/Marquee"],
        "video" => &["video"],
        "manual" => &["manual"],
        "fanart" => &["wallpaper", "artwork"],
        "box-2D-back" => &["cover2d/back"],
        _ => &[],
    }
}

/// `findMedia`: the file of the first media matching a tag of the
/// source, in tag order. A subtype matches the media's `<type>type`
/// metadata or its description.
fn find_media(v: &Value, scrape_source: &str) -> String {
    let medias = v.get("medias");
    if !medias.is_array() {
        return String::new();
    }

    for tag in get_media_tag_names(scrape_source) {
        let (tag_name, tag_type) = tag.split_once('/').unwrap_or((tag, ""));

        for i in 0..medias.size() {
            let media = medias.at(i);
            let (Some(media_type), Some(file)) =
                (string_member(media, "type"), string_member(media, "file"))
            else {
                continue;
            };

            if tag_name != media_type {
                continue;
            }

            if tag_type.is_empty() {
                return file;
            }

            let metadatas = media.get("metadata");
            let wanted_name = tag_name.to_owned() + "type";
            for j in 0..metadatas.size() {
                let metadata = metadatas.at(j);
                if let (Some(name), Some(value)) = (
                    string_member(metadata, "name"),
                    string_member(metadata, "value"),
                ) && name == wanted_name
                    && value == tag_type
                {
                    return file;
                }
            }

            if string_member(media, "description").as_deref() == Some(tag_type) {
                return file;
            }
        }
    }

    String::new()
}

/// The extension of a media URL's file name (`.png`), empty when it has
/// none.
fn url_extension(url: &str) -> String {
    let file = url.rsplit('/').next().unwrap_or(url);
    let file = file.split(['?', '#']).next().unwrap_or(file);
    file.rfind('.')
        .map_or_else(String::new, |dot| file[dot..].to_owned())
}

/// The UI language (`fr` of `fr_FR`; `en` when not set).
fn ui_language() -> String {
    let language = system_conf::get("system.language");
    if language.is_empty() {
        return "en".to_owned();
    }
    match language.find('_') {
        Some(divider) => language[..divider].to_lowercase(),
        None => language,
    }
}

/// Whether `system_id` is the system of a platform that is not arcade (the
/// arcade search drops those games).
fn is_console_system(system_id: i32) -> bool {
    HFSDB_PLATFORMIDS.iter().any(|(platform, ids)| {
        // Batocera bug fixed: TeknoParrot shares the arcade id
        !matches!(platform, Arcade | Neogeo | Model3 | Teknoparrot)
            // Batocera bug fixed: Batocera reads the whole list with
            // `toInteger`, which gives 0 for a list ("82805,84756"); each
            // id is compared, as the search splits the list
            && ids
                .split(',')
                .any(|id| string_util::to_integer(id) == system_id)
    })
}

/// `processGame`: the result of a game, `None` when it is skipped.
fn process_game(
    game: &Value,
    arcade_game: bool,
    language: &str,
    options: &MediaOptions,
) -> Option<EngineResult> {
    // Special post-processing filtering for ARCADE systems
    if arcade_game {
        let system = game.get("system");
        if system.get("id").is_int() && is_console_system(system.get("id").get_int()) {
            return None;
        }
    }

    let mut result = EngineResult::new(ENGINE.name);
    let mdl = &mut result.result.mdl;

    let langs = [language, "en"];
    if let Some(name) = langs
        .iter()
        .find_map(|lang| string_member(game, &format!("name_{lang}")))
    {
        mdl.set("name", name);
    }

    if let Some(desc) = langs
        .iter()
        .find_map(|lang| string_member(game, &format!("description_{lang}")))
    {
        mdl.set("desc", desc);
    }

    let metadatas = game.get("metadata");
    for i in 0..metadatas.size() {
        let metadata = metadatas.at(i);
        let (Some(name), Some(value)) = (
            string_member(metadata, "name"),
            string_member(metadata, "value"),
        ) else {
            continue;
        };
        if value.is_empty() {
            continue;
        }

        match name.as_str() {
            "genre" => mdl.set("genre", value),
            "players" => {
                let value = value
                    .replace(" joueurs", "")
                    .replace(" joueur", "")
                    .replace("+ de ", "");
                mdl.set("players", value);
            }
            "editor" | "manufacturer" => mdl.set("publisher", value),
            "developer" => mdl.set("developer", value),
            "system" | "language" => {}
            _ => log::debug!("unknown metadata : {name} = {value}"),
        }
    }

    for release in [
        "released_at_WORLD",
        "released_at_US",
        "released_at_PAL",
        "released_at_JPN",
    ] {
        let Some(date) = string_member(game, release) else {
            continue;
        };
        let date =
            time_util::DateTime::from_time(time_util::string_to_time(&date, "%Y-%m-%dT%H:%M:%S"));
        if date.get_time() != time_util::NOT_A_DATE_TIME {
            mdl.set("releasedate", date.get_iso_string());
            break;
        }
    }

    mdl.set("rating", "-1");

    // Process medias
    let mut media = |metadata: &'static str, source: &str, with_format: bool| {
        let art = find_media(game, source);
        if !art.is_empty() {
            let format = if with_format {
                url_extension(&art)
            } else {
                String::new()
            };
            result.set_media(metadata, art, format);
        }
    };

    media("image", &options.image_source, true);
    if options.wants_thumbnail() {
        media("thumbnail", &options.thumb_source, true);
    }
    if !options.logo_source.is_empty() {
        media("marquee", &options.logo_source, true);
    }
    if options.title_shot {
        media("titleshot", "sstitle", true);
    }
    if options.videos {
        media("video", "video", false);
    }
    if options.manual {
        media("manual", "manual", false);
    }
    if options.fanart {
        media("fanart", "fanart", true);
    }
    if options.box_back {
        media("boxback", "box-2D-back", false);
    }

    if result.result.mdl.get("desc").is_empty() && result.medias.is_empty() {
        return None;
    }

    Some(result)
}

impl EngineProcess for HfsDBRequest {
    /// `HfsDBRequest::process`.
    fn process(&mut self, ctx: ProcessContext<'_>, body: &[u8]) {
        let doc = Document::parse(body);

        if let Some(code) = doc.get_parse_error() {
            let err =
                "HfsDBRequest - Error parsing JSON. \n\t".to_owned() + get_parse_error_en(code);
            ctx.handle.set_error(&err);
            log::error!("{err}");
            return;
        }

        let root = doc.root();
        if !root.get("count").is_int() || root.get("count").get_int() <= 0 {
            log::warn!("HfsDBRequest - Response had no game data.\n");
            return;
        }

        if !root.get("results").is_array() {
            log::warn!("HfsDBRequest - Response results is not an array.\n");
            return;
        }

        let games = root.get("results");
        let language = ui_language();
        let options = MediaOptions::current();
        let first_only = ctx.url.contains("medias__description=");
        let mut results = ctx.results.borrow_mut();
        for i in 0..games.size() {
            if let Some(result) = process_game(games.at(i), self.is_arcade, &language, &options) {
                push_result(&mut results, result);
            }

            if first_only {
                break;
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

    fn search(system: &str, platforms: &[PlatformId], path: &str) -> Box<ScraperSearchHandle> {
        let (system, game) = game(system, platforms, path);
        let mut handle = Box::new(ScraperSearchHandle::new());
        (ENGINE.generate)(
            &params(&system, &game, ""),
            handle.request_queue(),
            handle.results(),
        );
        finish(handle.as_mut());
        handle
    }

    fn login() {
        settings::set_string(USER_SETTING, "me");
        settings::set_string(PASSWORD_SETTING, "p&ss");
        TOKEN.with(|t| t.borrow_mut().clear());
    }

    #[test]
    fn credentials_and_token() {
        let _home = home();
        TOKEN.with(|t| t.borrow_mut().clear());
        // no account: hidden, and a search fails
        assert!(!(ENGINE.is_available)());
        let handle = search("snes", &[SuperNintendo], "/roms/snes/Zelda.sfc");
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Error);
        assert_eq!(handle.base().get_error(), INVALID_CREDENTIALS);

        login();
        assert!((ENGINE.is_available)());
        let server = Server::start(vec![
            ("/api/v1/auth/token", vec![Reply::ok(br#"{"token":"t0k"}"#)]),
            (
                "/api/v1/games",
                vec![Reply::ok(br#"{"count":0,"results":[]}"#)],
            ),
        ]);
        let handle = search("snes", &[SuperNintendo], "/roms/snes/Zelda (USA).sfc");
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        // the token is reused by the next search
        search("snes", &[SuperNintendo], "/roms/snes/Mario.sfc");

        let requests = server.requests();
        assert_eq!(requests.len(), 3);
        let token = &requests[0];
        assert_eq!(token.method, "POST");
        assert_eq!(token.target, "/api/v1/auth/token");
        assert_eq!(token.body, "&username=me&password=p%26ss");
        assert_eq!(token.header("Authorization"), Some("Basic bWU6cCZzcw=="));
        assert_eq!(
            token.header("Content-Type"),
            Some("application/x-www-form-urlencoded")
        );
        assert_eq!(requests[1].method, "GET");
        assert_eq!(
            requests[1].target,
            "/api/v1/games?search=Zelda&system=82351&limit=25"
        );
        assert_eq!(requests[1].header("Authorization"), Some("Token t0k"));
        assert_eq!(
            requests[2].target,
            "/api/v1/games?search=Mario&system=82351&limit=25"
        );

        // another account asks for a new token
        settings::set_string(USER_SETTING, "other");
        search("snes", &[SuperNintendo], "/roms/snes/Mario.sfc");
        assert_eq!(server.requests()[3].target, "/api/v1/auth/token");
    }

    #[test]
    fn refused_login() {
        let _home = home();
        login();
        for reply in [
            Reply::status("401 Unauthorized", br#"{"detail":"Invalid credentials"}"#),
            Reply::ok(br#"{"non_field_errors":["Unable to log in"]}"#),
        ] {
            let _server = Server::start(vec![("/api/v1/auth/token", vec![reply])]);
            let handle = search("snes", &[SuperNintendo], "/roms/snes/Zelda.sfc");
            assert_eq!(handle.base().get_status(), AsyncHandleStatus::Error);
            assert_eq!(handle.base().get_error(), INVALID_CREDENTIALS);
        }
    }

    #[test]
    fn request_urls() {
        let _home = home();
        let url = |system: &str, platforms: &[PlatformId], path: &str, name: &str| {
            let (system, game) = game(system, platforms, path);
            search_urls(&params(&system, &game, name))
        };
        let base = "https://db.hfsplay.fr/api/v1/";

        // one request per platform id
        assert_eq!(
            url(
                "pc",
                &[Moonlight, Scummvm],
                "/roms/pc/Monkey Island [CD].exe",
                ""
            ),
            [
                format!("{base}games?search=Monkey%20Island&system=82805&limit=25"),
                format!("{base}games?search=Monkey%20Island&system=84756&limit=25"),
                format!("{base}games?search=Monkey%20Island&system=82805&limit=25"),
            ]
        );
        // no platform known: the whole base
        assert_eq!(
            url("x", &[Zmachine], "/roms/x/Zork.z5", ""),
            [format!("{base}games?search=Zork&limit=25")]
        );
        // arcade: by the ROM name in the media descriptions
        assert_eq!(
            url("arcade", &[Arcade], "/roms/arcade/sf2.zip", ""),
            [format!(
                "{base}games?medias__description=sf2&system_id=29794"
            )]
        );
        // arcade with a name: the whole base
        assert_eq!(
            url(
                "arcade",
                &[Arcade],
                "/roms/arcade/sf2.zip",
                "Street Fighter"
            ),
            [format!("{base}games?search=Street%20Fighter&limit=25")]
        );
    }

    #[test]
    fn response_parsing() {
        let _home = home();
        login();
        settings::set_string("Language", "fr_FR");
        settings::set_string("ScrapperImageSrc", "ss");
        settings::set_string("ScrapperThumbSrc", "box-2D");
        settings::set_string("ScrapperLogoSrc", "wheel");
        settings::set_bool("ScrapeVideos", true);
        settings::set_bool("ScrapeManual", true);
        settings::set_bool("ScrapeFanart", true);
        settings::set_bool("ScrapeBoxBack", true);
        settings::set_bool("ScrapeTitleShot", true);
        let _server = Server::start(vec![
            ("/api/v1/auth/token", vec![Reply::ok(br#"{"token":"t"}"#)]),
            (
                "/api/v1/games",
                vec![Reply::ok(&fixture("hfsdb_search.json"))],
            ),
        ]);

        let handle = search("snes", &[SuperNintendo], "/roms/snes/Zelda.sfc");
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        let results = handle.get_results();
        // the third game has no description and no media: skipped
        assert_eq!(results.len(), 2);

        let r = &results[0];
        assert_eq!(r.mdl.get("name"), "Zelda : A Link to the Past");
        assert_eq!(r.mdl.get("desc"), "Link doit sauver Hyrule.");
        assert_eq!(r.mdl.get("genre"), "Action-RPG");
        assert_eq!(r.mdl.get("players"), "1");
        assert_eq!(r.mdl.get("publisher"), "Nintendo");
        assert_eq!(r.mdl.get("developer"), "Nintendo EAD");
        // the first valid date (world has none, US is invalid text)
        assert_eq!(r.mdl.get("releasedate"), "19920413T000000");
        assert_eq!(r.mdl.get("rating"), "-1");
        assert_eq!(
            r.image_url,
            "https://db.hfsplay.fr/media/games/zelda/screenshot-ingame.png"
        );
        assert_eq!(r.image_type, ".png");

        // English fallback; "+ de 2 joueurs"
        let r = &results[1];
        assert_eq!(r.mdl.get("name"), "Zelda II");
        assert_eq!(r.mdl.get("desc"), "");
        assert_eq!(r.mdl.get("players"), "2");
        assert_eq!(r.mdl.get("publisher"), "Capcom");
        assert_eq!(r.image_url, "");
    }

    #[test]
    fn media_selection() {
        let _home = home();
        let doc = Document::parse(&fixture("hfsdb_search.json"));
        let game = doc.root().get("results").at(0);
        let mut options = MediaOptions::current();
        options.image_source = "sstitle".to_owned();
        options.thumb_source = "box-2D".to_owned();
        options.logo_source = "marquee".to_owned();
        options.title_shot = true;
        options.videos = true;
        options.manual = true;
        options.fanart = true;
        options.box_back = true;
        let r = process_game(game, false, "en", &options).unwrap();
        let url = |m: &str| r.media(m).map(|m| (m.url.as_str(), m.format.as_str()));
        let base = "https://db.hfsplay.fr/media/games/zelda/";
        // the subtype from the media's metadata
        assert_eq!(
            url("image"),
            Some((&*format!("{base}screenshot-title.jpg"), ".jpg"))
        );
        assert_eq!(url("titleshot"), url("image"));
        // the subtype from the description
        assert_eq!(
            url("thumbnail"),
            Some((&*format!("{base}cover-front.png"), ".png"))
        );
        // "wheel" first, else the marquee artwork
        assert_eq!(url("marquee"), Some((&*format!("{base}marquee"), "")));
        assert_eq!(url("video"), Some((&*format!("{base}video.mp4"), "")));
        assert_eq!(url("manual"), Some((&*format!("{base}manual.pdf"), "")));
        assert_eq!(
            url("fanart"),
            Some((&*format!("{base}wallpaper.jpg?v=2"), ".jpg"))
        );
        assert_eq!(
            url("boxback"),
            Some((&*format!("{base}cover-back.png"), ""))
        );
        // English name
        assert_eq!(
            r.result.mdl.get("name"),
            "The Legend of Zelda: A Link to the Past"
        );
    }

    #[test]
    fn arcade_filter() {
        let _home = home();
        login();
        let _server = Server::start(vec![
            ("/api/v1/auth/token", vec![Reply::ok(br#"{"token":"t"}"#)]),
            (
                "/api/v1/games",
                vec![Reply::ok(&fixture("hfsdb_arcade.json"))],
            ),
        ]);
        let handle = search("arcade", &[Arcade], "/roms/arcade/sf2.zip");
        let results = handle.get_results();
        // only the first game is taken
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].mdl.get("name"), "Street Fighter II");

        // the games of console systems are dropped
        let doc = Document::parse(&fixture("hfsdb_arcade.json"));
        let console = doc.root().get("results").at(1);
        let options = MediaOptions::current();
        assert!(process_game(console, true, "en", &options).is_none());
        assert!(process_game(console, false, "en", &options).is_some());

        assert!(is_console_system(82351));
        assert!(!is_console_system(29794));
        assert!(!is_console_system(1));
    }

    #[test]
    fn response_errors() {
        let _home = home();
        login();
        let cases: [(&[u8], AsyncHandleStatus); 4] = [
            (b"<html>", AsyncHandleStatus::Error),
            (
                br#"{"count":0,"results":[{"name_en":"a","description_en":"b"}]}"#,
                AsyncHandleStatus::Done,
            ),
            (
                br#"{"results":[{"name_en":"a","description_en":"b"}]}"#,
                AsyncHandleStatus::Done,
            ),
            (br#"{"count":1,"results":{}}"#, AsyncHandleStatus::Done),
        ];
        for (body, status) in cases {
            let _server = Server::start(vec![
                ("/api/v1/auth/token", vec![Reply::ok(br#"{"token":"t"}"#)]),
                ("/api/v1/games", vec![Reply::ok(body)]),
            ]);
            let handle = search("snes", &[SuperNintendo], "/roms/snes/Zelda.sfc");
            assert_eq!(handle.base().get_status(), status);
            if status == AsyncHandleStatus::Error {
                assert_eq!(
                    handle.base().get_error(),
                    "HfsDBRequest - Error parsing JSON. \n\tInvalid value."
                );
            } else {
                assert!(handle.get_results().is_empty());
            }
        }
    }

    #[test]
    fn helpers() {
        let _home = home();
        assert_eq!(url_extension("https://a.b/c/d.png"), ".png");
        assert_eq!(url_extension("https://a.b/c/d"), "");
        assert_eq!(url_extension("https://a.b/c/d.jpg?x=1.5"), ".jpg");
        assert!(is_console_system(84756), "each id of a list");
        assert_eq!(hfsdb_platform_ids(Moonlight), Some("82805,84756"));
        assert_eq!(hfsdb_platform_ids(Zmachine), None);
        let (snes, _) = game("snes", &[SuperNintendo], "/a");
        let (z, _) = game("z", &[Zmachine], "/a");
        assert!(is_supported_platform(&snes));
        assert!(!is_supported_platform(&z));
    }
}
