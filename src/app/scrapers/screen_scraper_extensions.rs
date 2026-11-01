//! Batocera's additions to the ScreenScraper scraper, re-implemented from
//! the behavior of Batocera's `ScreenScraper.{h,cpp}` (items S5 to S9 and
//! the S30 hook of the Batocera study), as functions the ScreenScraper
//! request (`screen_scraper.rs`) calls:
//!
//! * S5, user account: `ScreenScraperUser` / `ScreenScraperPass` are sent
//!   with every request (`&ssid=...&sspassword=...`); the account's
//!   `<maxthreads>` (`ssuserInfos.php`) is the number of games scraped at
//!   once, fetched by a non-blocking [`ThreadCountRequest`].
//! * S6, queries: `api.screenscraper.fr`; a ROM search sends `romtype`,
//!   `romtaille` and the ROM's MD5 (and cached CRC) ([`generate_requests`],
//!   hashing on a worker thread: the S30 hook); a name typed by the user
//!   searches with `jeuRecherche.php`.
//! * S7, region and language: the ROM's region tags and the UI language
//!   choose the names, descriptions, dates and media
//!   ([`RegionLanguage`]).
//! * S8, PREFERRED REGION (`ScraperRegion`) for media
//!   ([`RegionLanguage::media_languages`], [`find_media`]).
//! * S9, extra metadata: game id, family, genre in the UI language with
//!   genre ids, adult games not for kids, arcade board, players, rating
//!   ([`apply_game_metadata`]).
//!
//! # Cost
//!
//! Nothing runs until ScreenScraper is used. A ROM search hashes the ROM
//! once (up to 128 MiB, ~6 s per 128 MB from an SD card; ROMs over 1 MiB
//! with a cached MD5 are not read again) on a short-lived worker thread,
//! then caches the MD5 in the game's metadata. The account query is one
//! small request when a batch starts. Parsing works on the answer's tree,
//! as before.
//!
//! # Differences from Batocera
//!
//! * Batocera hashes the ROM inside `generateRequests` (on the UI thread
//!   for a manual search) and fetches `<maxthreads>` with a blocking
//!   `HttpReq::wait()`; both run off the polling thread here.
//! * FastScrap (S33, website media URLs with a forged referer) is not
//!   taken: `ensure_url` only completes the URLs.

use crate::app::file_data::FileDataRef;
use crate::app::gamelist;
use crate::app::genres::{self, GENRE_ADULT};
use crate::app::hasher::{self, RomQuery, RomQueryParams};
use crate::app::lang_parser::LangInfo;
use crate::app::meta_data::MetaDataList;
use crate::app::platform_id::{self, PlatformId, get_platform_name};
use crate::app::system_data::multi_disk;
use crate::core::async_handle::{AsyncHandle, AsyncHandleBase, AsyncHandleStatus};
use crate::core::http_req::{HttpReq, HttpReqOptions, Status as HttpStatus};
use crate::core::settings;
use crate::core::system_conf;
use crate::core::utils::xml_writer::{Document, Element};
use crate::core::utils::{file_system_util, string_util, time_util};

use super::scraper::{ScraperRequest, ScraperRequestQueue, ScraperResults, ScraperSearchParams};
use super::scraper_engine::{DeferredRequest, engine_url};
use super::screen_scraper::ScreenScraperConfig;

/// S6: Batocera's `API_URL_BASE` (the API's own host).
pub const API_URL_BASE: &str = "https://api.screenscraper.fr/api2";

/// S5: the settings holding the user's account.
pub const USER_SETTING: &str = "ScreenScraperUser";
pub const PASSWORD_SETTING: &str = "ScreenScraperPass";

// S5: user account -----------------------------------------------------------

/// The user's account, when both fields are set.
pub fn user_credentials() -> Option<(String, String)> {
    let user = settings::get_string_or(USER_SETTING, "");
    let pass = settings::get_string_or(PASSWORD_SETTING, "");
    (!user.is_empty() && !pass.is_empty()).then_some((user, pass))
}

/// The developer login, software name and output of every request
/// (Batocera's `SCREENSCRAPER_DEV_LOGIN` and `VERSIONED_SOFT_NAME`: ES's
/// credentials and software name, kept by the maintainer's decision).
pub fn dev_login_query(config: &ScreenScraperConfig) -> String {
    let scramble = |input: &[u8]| {
        String::from_utf8_lossy(&string_util::scramble_bytes(input, config.api_dev_key))
            .into_owned()
    };
    "devid=".to_owned()
        + &scramble(config.api_dev_u)
        + "&devpassword="
        + &scramble(config.api_dev_p)
        + "&softname="
        + &HttpReq::url_encode(&config.api_soft_name)
        + "&output=xml"
}

/// Adds the user's account to a request URL.
fn append_user_credentials(url: &mut String) {
    if let Some((user, pass)) = user_credentials() {
        url.push_str("&ssid=");
        url.push_str(&HttpReq::url_encode(&user));
        url.push_str("&sspassword=");
        url.push_str(&HttpReq::url_encode(&pass));
    }
}

/// `ScreenScraperConfig::getGameSearchUrl(gameName, jeuRecherche)`:
/// `jeuInfos.php?...&romnom=<name>`, or `jeuRecherche.php?...&recherche=<name>`
/// for a name typed by the user; then the user's account.
pub fn game_search_url(
    config: &ScreenScraperConfig,
    game_name: &str,
    jeu_recherche: bool,
) -> String {
    let (page, parameter) = if jeu_recherche {
        ("/jeuRecherche.php?", "&recherche=")
    } else {
        ("/jeuInfos.php?", "&romnom=")
    };
    let mut url = engine_url(API_URL_BASE)
        + page
        + &dev_login_query(config)
        + parameter
        + &HttpReq::url_encode(game_name);
    append_user_credentials(&mut url);
    url
}

/// `ScreenScraperConfig::getUserInfoUrl()`.
pub fn user_info_url(config: &ScreenScraperConfig) -> String {
    let mut url = engine_url(API_URL_BASE) + "/ssuserInfos.php?" + &dev_login_query(config);
    append_user_credentials(&mut url);
    url
}

/// `struct ScreenScraperUser`: the account's limits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenScraperUser {
    pub id: String,
    pub max_threads: i32,
    pub requests_today: i32,
    pub requests_ko_today: i32,
    pub max_requests_per_min: i32,
    pub max_requests_per_day: i32,
    pub max_requests_ko_per_day: i32,
}

/// `ScreenScraperRequest::processUserInfo`.
pub fn process_user_info(xmldoc: &Document) -> ScreenScraperUser {
    let mut user = ScreenScraperUser::default();

    let Some(data) = xmldoc.child("Data").and_then(|d| d.child("ssuser")) else {
        return user;
    };

    let int = |name: &str| data.child(name).map(|n| pugi_as_int(n.text()));
    if let Some(id) = data.child("id") {
        user.id = id.text().to_owned();
    }
    user.max_threads = int("maxthreads").unwrap_or(0);
    user.requests_today = int("requeststoday").unwrap_or(0);
    user.requests_ko_today = int("requestskotoday").unwrap_or(0);
    user.max_requests_per_min = int("maxrequestspermin").unwrap_or(0);
    user.max_requests_per_day = int("maxrequestsperday").unwrap_or(0);
    user.max_requests_ko_per_day = int("maxrequestskoperday").unwrap_or(0);
    user
}

/// `ScreenScraperScraper::getThreadCount`, without blocking: the request
/// starts when made; poll `status()`, then read
/// [`get_thread_count`](Self::get_thread_count).
pub struct ThreadCountRequest {
    base: AsyncHandleBase,
    req: HttpReq,
    thread_count: i32,
}

impl ThreadCountRequest {
    /// Asks ScreenScraper for the user's account.
    pub fn new(config: &ScreenScraperConfig) -> Self {
        let mut base = AsyncHandleBase::new();
        base.set_status(AsyncHandleStatus::InProgress);
        Self {
            base,
            req: HttpReq::with_options(&user_info_url(config), HttpReqOptions::default()),
            thread_count: 1,
        }
    }

    /// The account's `<maxthreads>` (1 when it gives none, or no account
    /// is set); -1 when the request failed, the error (the server's
    /// message, `<br>` as line breaks) being the status string.
    pub fn get_thread_count(&self) -> i32 {
        self.thread_count
    }
}

impl AsyncHandle for ThreadCountRequest {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }

    fn update(&mut self) {
        let status = self.req.status();
        if status == HttpStatus::InProgress {
            return;
        }

        if status != HttpStatus::Success {
            let result = self.req.get_error_msg().replace("<br>", "\r\n");
            self.thread_count = -1;
            self.base
                .set_error(result.trim_matches([' ', '\t', '\r', '\n']));
            return;
        }

        if let Ok(doc) = Document::parse(&self.req.get_content_string()) {
            let user_info = process_user_info(&doc);
            if user_info.max_threads > 0 {
                self.thread_count = user_info.max_threads;
            }
        }
        self.base.set_status(AsyncHandleStatus::Done);
    }
}

// S6 and S30: requests --------------------------------------------------------

/// Makes the ScreenScraper request of a URL (`new ScreenScraperRequest(
/// requests, results, url, fileName)`): `screen_scraper.rs`'s request,
/// given the ROM's file name for the region detection.
pub type NewScreenScraperRequest =
    fn(&ScraperRequestQueue, &ScraperResults, &str, &str) -> Box<dyn ScraperRequest>;

/// What the worker learns about the ROM.
struct RomSearch {
    /// The `romnom`: the file name, the display name for a folder game.
    name: String,
    query: RomQuery,
}

/// `ScreenScraperScraper::generateRequests`.
///
/// A ROM search goes through a [`DeferredRequest`]: the folder check, the
/// ROM's size and MD5 (`hasher::screen_scraper_rom_query`) are done on a
/// worker thread; then the MD5 is stored in the game's `md5` metadata and
/// the requests (one per ScreenScraper platform of the system) are queued.
/// A name typed by the user is searched at once, with `jeuRecherche.php`.
pub fn generate_requests(
    params: &ScraperSearchParams,
    requests: &ScraperRequestQueue,
    results: &ScraperResults,
    platform_id: fn(PlatformId) -> Option<u16>,
    new_request: NewScreenScraperRequest,
) {
    let config = ScreenScraperConfig::new();
    let file_name = params.game.get_file_name();
    let platforms = params.system.get_platform_ids().to_vec();

    // FCA Fix for names override not working on Retropie
    if !params.name_override.is_empty() {
        let name = params.name_override.replace(['_', '-'], " ");
        let path = game_search_url(&config, &name, true);
        let made = platform_requests(
            path,
            &platforms,
            platform_id,
            new_request,
            requests,
            results,
            &file_name,
        );
        requests.borrow_mut().extend(made);
        return;
    }

    let source = params.game.get_source_file_data();
    let rom_params = {
        let metadata = source.metadata.borrow();
        RomQueryParams {
            path: params.game.get_full_path(),
            cached_md5: metadata.get_opt("md5").unwrap_or("").to_owned(),
            cached_crc: metadata.get_opt("crc32").unwrap_or("").to_owned(),
            from_zip_contents: hasher::should_extract_hashes_from_archives(&params.system),
            has_content_files: params.game.has_content_files(),
        }
    };
    let display_name = params.game.get_display_name();
    let worker_file_name = file_name.clone();

    let queue = requests.clone();
    let results = results.clone();
    let deferred = DeferredRequest::new(
        requests,
        move || RomSearch {
            name: if file_system_util::is_directory(&rom_params.path) {
                display_name
            } else {
                worker_file_name
            },
            query: hasher::screen_scraper_rom_query(&rom_params, first_content_file),
        },
        Box::new(move |search: RomSearch| {
            if let Some(md5) = &search.query.computed_md5 {
                store_md5(&source, md5);
            }
            let path = game_search_url(&config, &search.name, false)
                + "&romtype=rom"
                + &search.query.query;
            platform_requests(
                path,
                &platforms,
                platform_id,
                new_request,
                &queue,
                &results,
                &file_name,
            )
        }),
    );
    requests.borrow_mut().push_back(Box::new(deferred));
}

/// The first file of a playlist (Batocera takes the first of its sorted
/// content files).
fn first_content_file(path: &str) -> Option<String> {
    multi_disk::get_content_files(path).into_iter().min()
}

/// `params.game->setMetadata(MetaDataId::Md5, md5)`, saved like the
/// hasher's results.
fn store_md5(game: &FileDataRef, md5: &str) {
    let changed = {
        let mut metadata = game.metadata.borrow_mut();
        let changed = metadata.get_opt("md5") != Some(md5);
        if changed {
            metadata.set("md5", md5.to_owned());
        }
        changed
    };
    if changed {
        gamelist::save_to_gamelist_recovery(game);
    }
}

/// The requests of a search URL: one without platform per platform
/// ScreenScraper does not know, then one per ScreenScraper platform id
/// (sorted, without duplicates).
///
/// ES quirk (kept by Batocera): the URL is not reset between platforms, the
/// second request carries the system ids of the first one too.
fn platform_requests(
    mut path: String,
    platforms: &[PlatformId],
    platform_id: fn(PlatformId) -> Option<u16>,
    new_request: NewScreenScraperRequest,
    queue: &ScraperRequestQueue,
    results: &ScraperResults,
    file_name: &str,
) -> Vec<Box<dyn ScraperRequest>> {
    let mut made = Vec::new();
    let mut p_ids: Vec<u16> = Vec::new();

    // Get the IDs of each platform from the ScreenScraper list
    for platform in platforms {
        match platform_id(*platform) {
            Some(id) => p_ids.push(id),
            None => {
                log::warn!(
                    "ScreenScraper: no support for platform {}",
                    get_platform_name(*platform)
                );
                // Add the scrape request without a platform/system ID
                made.push(new_request(queue, results, &path, file_name));
            }
        }
    }

    // Sort the platform IDs and remove duplicates
    p_ids.sort_unstable();
    p_ids.dedup();

    for platform in p_ids {
        path += "&systemeid=";
        path += &HttpReq::url_encode(&platform.to_string());
        made.push(new_request(queue, results, &path, file_name));
    }
    made
}

/// `ScreenScraperRequest::ensureUrl`: spaces escaped, the server
/// placeholder replaced.
pub fn ensure_url(url: &str) -> String {
    url.replace(' ', "%20")
        .replace("#screenscraperserveur#", "https://www.screenscraper.fr/")
}

// S7 and S8: region and language ---------------------------------------------

/// The region and languages a game's texts and media are chosen with
/// (Batocera's `region`, `language` and `romlang` of `processGame`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionLanguage {
    /// The ROM's region (its tags), else the UI's (`fr_FR` gives `fr`),
    /// else the configuration's (`us`).
    pub region: String,
    /// The UI language (`fr`), `en` when not set.
    pub language: String,
    /// The ROM's language: the UI language when the ROM has it, else the
    /// ROM's only language, else the region.
    pub romlang: String,
}

impl RegionLanguage {
    /// Detects the ROM region of `file_name` (its tags), with the UI
    /// language (`system.language`) and the configuration's region.
    pub fn new(file_name: &str, config_region: &str) -> Self {
        let locale = system_conf::get("system.language");
        Self::with_locale(file_name, config_region, &locale)
    }

    /// [`RegionLanguage::new`] for a UI language (`fr_FR`).
    pub fn with_locale(file_name: &str, config_region: &str, locale: &str) -> Self {
        let mut region = config_region.to_lowercase();

        // Detect ROM region
        let info = LangInfo::parse_with(file_name, None, locale);
        if !info.region.is_empty() {
            region = info.region.clone();
        }

        let mut language = locale.to_owned();
        if language.is_empty() {
            language = "en".to_owned();
        } else {
            let short_name_divider = language.find('_');
            if let Some(divider) = short_name_divider {
                if info.region.is_empty() {
                    region = language[divider + 1..].to_lowercase();
                }

                language = language[..divider].to_lowercase();
            }

            // Region fix
            // Batocera quirk: `region` is lower case, `region == "US"` is
            // never true
            if info.region.is_empty() && (short_name_divider.is_some() || region == "US") {
                if language == "es" && region == "mx" {
                    region = "mx".to_owned();
                } else if language == "pt" && region == "br" {
                    region = "br".to_owned();
                } else if [
                    "fr", "es", "ca", "el", "hu", "it", "sv", "uk", "gr", "no", "sw", "nl", "de",
                    "pl",
                ]
                .contains(&language.as_str())
                {
                    region = "eu".to_owned();
                }
            }
        }

        let romlang = if info.languages.contains(&language.as_str()) {
            language.clone()
        } else if info.languages.len() == 1 {
            info.languages[0].to_owned()
        } else {
            region.clone()
        };

        Self {
            region,
            language,
            romlang,
        }
    }

    /// The `region` attributes tried for the name: Name fallback: US,
    /// WOR(LD). A Japanese ROM out of a Japanese UI skips its own
    /// language.
    pub fn name_regions(&self) -> Vec<&str> {
        if self.region == "jp" && self.language != "jp" {
            vec![&self.region, "wor", "us", "ss", "eu", "jp"]
        } else {
            vec![&self.romlang, &self.region, "wor", "us", "ss", "eu", "jp"]
        }
    }

    /// The `langue` attributes tried for the description: Description
    /// fallback language: EN, WOR(LD).
    pub fn synopsis_languages(&self) -> [&str; 3] {
        [&self.language, "en", "wor"]
    }

    /// The `region` attributes tried for the date: Date fallback: WOR(LD),
    /// US, SS, JP, EU.
    pub fn date_regions(&self) -> [&str; 6] {
        [&self.region, "wor", "us", "ss", "eu", "jp"]
    }

    /// S8: the language and region media are looked up with
    /// ([`find_media`]): the ROM's language and region, or, with a
    /// PREFERRED REGION (`ScraperRegion`), that region first, then the
    /// ROM's language. ScraperRegion applies only to medias.
    pub fn media_languages(&self) -> (String, String) {
        let region_override = settings::get_string("ScraperRegion");
        if region_override.is_empty() {
            (self.romlang.clone(), self.region.clone())
        } else {
            (region_override, self.romlang.clone())
        }
    }
}

/// Help XML parsing method, finding an direct child XML node starting from
/// the parent and filtering by an attribute value list.
pub fn find_child_by_attribute_list<'a>(
    node_parent: Option<&'a Element>,
    node_name: &str,
    attribute_name: &str,
    attribute_values: &[&str],
) -> Option<&'a Element> {
    let node_parent = node_parent?;
    attribute_values.iter().find_map(|val| {
        node_parent.elements().find(|node| {
            node.name == node_name && node.attribute(attribute_name).unwrap_or("") == *val
        })
    })
}

/// `findMedia(media_list, mediaNames, language, region)`: the first media
/// of the first type of `media_names` found, by region: the language, the
/// region, then WOR(LD), US, EU, JP, SS, CUS(TOM?) and no region.
pub fn find_media<'a>(
    media_list: &'a Element,
    media_names: &[&str],
    language: &str,
    region: &str,
) -> Option<&'a Element> {
    media_names.iter().find_map(|media| {
        let results: Vec<&Element> = media_list
            .elements_named("media")
            .filter(|m| m.attribute("type") == Some(media))
            .collect();
        [language, region, "wor", "us", "eu", "jp", "ss", "cus", ""]
            .iter()
            .find_map(|r| {
                results
                    .iter()
                    .find(|node| node.attribute("region").unwrap_or("") == *r)
                    .copied()
            })
    })
}

// S9: metadata ----------------------------------------------------------------

/// `node.text().get()`: `""` for a null node.
fn text(node: Option<&Element>) -> &str {
    node.map_or("", Element::text)
}

/// The metadata of a `<jeu>` element (Batocera's `processGame` before the
/// media): game id, name, description, genre and genre ids, adult games
/// not for kids, family, release date, developer, publisher, players,
/// arcade board and rating.
pub fn apply_game_metadata(game: &Element, rl: &RegionLanguage, mdl: &mut MetaDataList) {
    mdl.set("id", game.attribute("id").unwrap_or(""));

    // Name fallback: US, WOR(LD). ( Xpath: Data/jeu[0]/noms/nom[*] ).
    mdl.set(
        "name",
        text(find_child_by_attribute_list(
            game.child("noms"),
            "nom",
            "region",
            &rl.name_regions(),
        )),
    );

    // Description fallback language: EN, WOR(LD)
    let description = text(find_child_by_attribute_list(
        game.child("synopsis"),
        "synopsis",
        "langue",
        &rl.synopsis_languages(),
    ));

    if !description.is_empty() {
        mdl.set("desc", decode_xml_string(description));
    }

    // Genre fallback language: EN. ( Xpath: Data/jeu[0]/genres/genre[*] )
    if let Some(genres_node) = game.child("genres") {
        apply_genres(genres_node, &rl.language, mdl);
    }

    if let Some(families) = game.child("familles") {
        let principal = |lang: &str| {
            families.elements_named("famille").find(|n| {
                n.attribute("principale") == Some("1") && n.attribute("langue") == Some(lang)
            })
        };
        let family = principal(&rl.language)
            .or_else(|| principal("en"))
            .or_else(|| families.elements_named("famille").next());
        let family = text(family);
        if !family.is_empty() {
            mdl.set("family", family);
        }
    }

    // Get the date proper. The API returns multiple 'date' children nodes to the 'dates' main child of 'jeu'.
    // Date fallback: WOR(LD), US, SS, JP, EU
    let date = text(find_child_by_attribute_list(
        game.child("dates"),
        "date",
        "region",
        &rl.date_regions(),
    ));

    // Date can be YYYY-MM-DD or just YYYY.
    let format = if date.len() > 4 { "%Y-%m-%d" } else { "%Y" };
    if !date.is_empty() {
        mdl.set(
            "releasedate",
            time_util::DateTime::from_time(time_util::string_to_time(date, format))
                .get_iso_string(),
        );
    }

    // Developer for the game( Xpath: Data/jeu[0]/developpeur )
    let developer = game.child_text("developpeur");
    if !developer.is_empty() {
        mdl.set("developer", developer.replace("&nbsp;", " "));
    }

    // Publisher for the game ( Xpath: Data/jeu[0]/editeur )
    let publisher = game.child_text("editeur");
    if !publisher.is_empty() {
        mdl.set("publisher", publisher.replace("&nbsp;", " "));
    }

    // Players
    mdl.set("players", game.child_text("joueurs"));

    if let Some(id) = game.child("systeme").and_then(|s| s.attribute("id")) {
        let system_id = pugi_as_int(id);
        if let Some((name, _)) = u16::try_from(system_id)
            .ok()
            .and_then(platform_id::get_arcade_system)
        {
            mdl.set("arcadesystemname", name);
        }
    }

    // TODO: Validate rating
    match game.child("note") {
        Some(note) if settings::get_bool("ScrapeRatings") => {
            let rating_val = pugi_as_int(note.text()) as f32 / 20.0f32;
            mdl.set("rating", ostream_float(rating_val));
        }
        _ => mdl.set("rating", "-1"),
    }
}

/// The genre (principal / secondary, in the UI language, else English)
/// and the genre ids (from the English names, most precise genres only).
fn apply_genres(genres_node: &Element, language: &str, mdl: &mut MetaDataList) {
    let mut adult_game = false;

    // Batocera quirk: a set of strings, the ids are sorted as text
    let mut genre_ids: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    let mut genre = String::new();
    let mut subgenre = String::new();

    let all = genres::get();
    for node in genres_node.elements_named("genre") {
        let langue = node.attribute("langue").unwrap_or("");
        let principale = node.attribute("principale").unwrap_or("");

        if langue == "en"
            && let Some(type_genre) = all.from_genre_name(node.text())
        {
            adult_game |= type_genre.id == GENRE_ADULT;

            if type_genre.parent_id != 0 {
                genre_ids.remove(&type_genre.parent_id.to_string());
            }

            let child_exists = all
                .children_of(type_genre)
                .any(|ch| genre_ids.contains(&ch.id.to_string()));

            if !child_exists {
                genre_ids.insert(type_genre.id.to_string());
            }
        }

        if principale == "1" && langue == language {
            genre = node.text().to_owned();
        }

        if principale == "0" && langue == language {
            subgenre = node.text().to_owned();
        }
    }

    if language != "en" {
        for node in genres_node.elements_named("genre") {
            let langue = node.attribute("langue").unwrap_or("");
            let principale = node.attribute("principale").unwrap_or("");

            if genre.is_empty() && principale == "1" && langue == "en" {
                genre = node.text().to_owned();
            }

            if subgenre.is_empty() && principale == "0" && langue == "en" {
                subgenre = node.text().to_owned();
            }
        }
    }

    if let Some(sep) = genre.find('/') {
        genre = genre[..sep]
            .trim_matches([' ', '\t', '\r', '\n'])
            .to_owned();
    }

    if genre.is_empty() || subgenre.contains('/') {
        genre = subgenre;
    } else if !subgenre.is_empty() {
        genre = genre + " / " + &subgenre;
    }

    if !genre.is_empty() {
        mdl.set("genre", genre);
    }

    if genre_ids.is_empty() {
        genres::convert_genre_to_genre_ids(mdl);
    } else {
        let list: Vec<String> = genre_ids.into_iter().collect();
        mdl.set(genres::GENRE_IDS_KEY, list.join(","));
    }

    if adult_game {
        mdl.set("kidgame", "false");
    }
}

/// Batocera's `Utils::String::decodeXmlString`.
fn decode_xml_string(string: &str) -> String {
    string
        .replace("&amp;", "&")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&nbsp;", " ")
        .replace("&#39;", "'")
}

/// pugixml's `xml_text::as_int()`: leading white space, sign, decimal or
/// `0x` hexadecimal digits, saturated to the `int` range; 0 without digits.
fn pugi_as_int(value: &str) -> i32 {
    let s = value.trim_start_matches([' ', '\t', '\r', '\n']);
    let (negative, s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let (radix, digits) = match s.get(..2) {
        Some("0x" | "0X") => (16, &s[2..]),
        _ => (10, s),
    };
    let end = digits
        .find(|c: char| !c.is_digit(radix))
        .unwrap_or(digits.len());
    let digits = digits[..end].trim_start_matches('0');
    let magnitude = if digits.is_empty() {
        0
    } else {
        i64::from_str_radix(digits, radix).unwrap_or(i64::MAX)
    };
    let value = if negative { -magnitude } else { magnitude };
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// `std::stringstream << float` (default precision 6, `%g`).
fn ostream_float(value: f32) -> String {
    let mut buf = [0u8; 64];
    // SAFETY: the buffer is writable for its length and the format string
    // takes exactly one double.
    let len = unsafe {
        libc::snprintf(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%g".as_ptr(),
            f64::from(value),
        )
    };
    let len = usize::try_from(len).unwrap_or(0).min(buf.len() - 1);
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::scrapers::scraper::test_util::{finish, game, home, params};
    use crate::app::scrapers::scraper::{ScraperSearchHandle, ScraperSearchResult};
    use crate::app::scrapers::scraper_engine::FailedRequest;
    use crate::app::scrapers::scraper_engine::test_server::{Reply, Server, fixture};

    const DEV: &str = "devid=xxx&devpassword=yyy&softname=Soft%201.0&output=xml";

    fn config() -> ScreenScraperConfig {
        // "xxx" / "yyy" scrambled with key "kkk"
        ScreenScraperConfig {
            api_dev_u: &[b'x' ^ b'k', b'x' ^ b'k', b'x' ^ b'k'],
            api_dev_p: &[b'y' ^ b'k', b'y' ^ b'k', b'y' ^ b'k'],
            api_dev_key: b"kkk",
            api_soft_name: "Soft 1.0".to_owned(),
            ..ScreenScraperConfig::new()
        }
    }

    #[test]
    fn urls_and_account() {
        let _home = home();
        let config = config();
        assert_eq!(dev_login_query(&config), DEV);
        assert_eq!(
            game_search_url(&config, "Sonic (Europe).md", false),
            format!(
                "https://api.screenscraper.fr/api2/jeuInfos.php?{DEV}&romnom=Sonic%20%28Europe%29.md"
            )
        );
        assert_eq!(
            game_search_url(&config, "Sonic", true),
            format!("https://api.screenscraper.fr/api2/jeuRecherche.php?{DEV}&recherche=Sonic")
        );
        // the account, when both fields are set
        settings::set_string(USER_SETTING, "me");
        assert_eq!(user_credentials(), None);
        settings::set_string(PASSWORD_SETTING, "p&ss");
        assert_eq!(
            user_info_url(&config),
            format!(
                "https://api.screenscraper.fr/api2/ssuserInfos.php?{DEV}&ssid=me&sspassword=p%26ss"
            )
        );
        assert!(
            game_search_url(&config, "x", false).ends_with("&romnom=x&ssid=me&sspassword=p%26ss")
        );
    }

    #[test]
    fn user_info() {
        let doc =
            Document::parse(&String::from_utf8(fixture("screenscraper_ssuserinfos.xml")).unwrap())
                .unwrap();
        let user = process_user_info(&doc);
        assert_eq!(
            user,
            ScreenScraperUser {
                id: "me".to_owned(),
                max_threads: 4,
                requests_today: 120,
                requests_ko_today: 3,
                max_requests_per_min: 256,
                max_requests_per_day: 20000,
                max_requests_ko_per_day: 2000,
            }
        );
        let empty = Document::parse("<Data/>").unwrap();
        assert_eq!(process_user_info(&empty), ScreenScraperUser::default());
    }

    #[test]
    fn thread_count() {
        let _home = home();
        let config = config();
        let run = |reply: Reply| {
            let _server = Server::start(vec![("/api2/ssuserInfos.php", vec![reply])]);
            let mut req = ThreadCountRequest::new(&config);
            let status = finish(&mut req);
            (
                status,
                req.get_thread_count(),
                req.base().get_error().to_owned(),
            )
        };
        let (status, count, _) = run(Reply::ok(&fixture("screenscraper_ssuserinfos.xml")));
        assert_eq!((status, count), (AsyncHandleStatus::Done, 4));
        // no maxthreads, not XML: one thread
        let (_, count, _) = run(Reply::ok(b"<Data><ssuser><id>x</id></ssuser></Data>"));
        assert_eq!(count, 1);
        let (_, count, _) = run(Reply::ok(b"Erreur de login"));
        assert_eq!(count, 1);
        // an error: -1 and the server's message
        let (status, count, error) = run(Reply::status(
            "403 Forbidden",
            b"Erreur de login : Verifier vos identifiants !<br>",
        ));
        assert_eq!((status, count), (AsyncHandleStatus::Error, -1));
        assert_eq!(error, "Erreur de login : Verifier vos identifiants !");
    }

    fn request_maker(
        queue: &ScraperRequestQueue,
        results: &ScraperResults,
        url: &str,
        file_name: &str,
    ) -> Box<dyn ScraperRequest> {
        // records the URL and file name as a result
        let _ = queue;
        let mut r = ScraperSearchResult::new();
        r.mdl.set("name", file_name.to_owned());
        r.image_url = url.to_owned();
        results.borrow_mut().push(r);
        Box::new(FailedRequest::new("made"))
    }

    fn platform_id(p: PlatformId) -> Option<u16> {
        match p {
            PlatformId::SegaGenesis | PlatformId::SegaMegaDrive => Some(1),
            PlatformId::SegaMasterSystem => Some(2),
            _ => None,
        }
    }

    /// Runs `generate_requests`; the URLs made, in order.
    fn generated(
        system: &crate::app::system_data::SystemDataRef,
        game: &FileDataRef,
        name: &str,
    ) -> Vec<(String, String)> {
        let handle = ScraperSearchHandle::new();
        generate_requests(
            &params(system, game, name),
            handle.request_queue(),
            handle.results(),
            platform_id,
            request_maker,
        );
        // wait for the deferred work, without running the made requests
        let start = std::time::Instant::now();
        loop {
            let front = handle.request_queue().borrow_mut().pop_front();
            let Some(mut req) = front else { break };
            if req.status() == AsyncHandleStatus::InProgress {
                handle.request_queue().borrow_mut().push_front(req);
                assert!(start.elapsed() < std::time::Duration::from_secs(30));
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        handle
            .results()
            .borrow()
            .iter()
            .map(|r| (r.image_url.clone(), r.mdl.get("name").to_owned()))
            .collect()
    }

    #[test]
    fn rom_requests_hash_off_thread() {
        let _home = home();
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("Sonic (Europe).md");
        std::fs::write(&rom, b"SEGA").unwrap();
        let rom = rom.to_str().unwrap().to_owned();
        let (system, game) = game(
            "megadrive",
            &[
                PlatformId::SegaGenesis,
                PlatformId::SegaMegaDrive,
                PlatformId::Zmachine,
                PlatformId::SegaMasterSystem,
            ],
            &rom,
        );
        let made = generated(&system, &game, "");
        let base = format!(
            "https://api.screenscraper.fr/api2/jeuInfos.php?{}&romnom=Sonic%20%28Europe%29.md&romtype=rom&md5={}&romtaille=4",
            dev_login_query(&ScreenScraperConfig::new()),
            hasher::get_md5(&rom, true).to_uppercase(),
        );
        assert_eq!(
            made,
            [
                (base.clone(), "Sonic (Europe).md".to_owned()),
                (
                    format!("{base}&systemeid=1"),
                    "Sonic (Europe).md".to_owned()
                ),
                (
                    format!("{base}&systemeid=1&systemeid=2"),
                    "Sonic (Europe).md".to_owned()
                ),
            ]
        );
        // the MD5 is cached in the game's metadata
        assert_eq!(
            game.metadata.borrow().get("md5"),
            hasher::get_md5(&rom, true)
        );
    }

    #[test]
    fn name_override_requests() {
        let _home = home();
        let (system, game) = game(
            "megadrive",
            &[PlatformId::SegaGenesis],
            "/roms/megadrive/x.md",
        );
        let made = generated(&system, &game, "Sonic_the-Hedgehog");
        assert_eq!(
            made,
            [(
                format!(
                    "https://api.screenscraper.fr/api2/jeuRecherche.php?{}&recherche=Sonic%20the%20Hedgehog&systemeid=1",
                    dev_login_query(&ScreenScraperConfig::new())
                ),
                "x.md".to_owned()
            )]
        );
        assert_eq!(game.metadata.borrow().get_opt("md5"), None);
    }

    #[test]
    fn region_and_language() {
        let rl = |file: &str, locale: &str| RegionLanguage::with_locale(file, "US", locale);
        let v = |r: &str, l: &str, rl: &str| RegionLanguage {
            region: r.to_owned(),
            language: l.to_owned(),
            romlang: rl.to_owned(),
        };
        // no tag: the UI's region and language
        assert_eq!(rl("Sonic.md", "en_US"), v("us", "en", "us"));
        assert_eq!(rl("Sonic.md", ""), v("us", "en", "us"));
        // European languages: Europe
        assert_eq!(rl("Sonic.md", "fr_FR"), v("eu", "fr", "eu"));
        assert_eq!(rl("Sonic.md", "pt_BR"), v("br", "pt", "br"));
        assert_eq!(rl("Sonic.md", "es_MX"), v("mx", "es", "mx"));
        // a language without region keeps the configuration's region
        assert_eq!(rl("Sonic.md", "fr"), v("us", "fr", "us"));
        // the ROM's tags
        assert_eq!(rl("Sonic (Japan).md", "fr_FR"), v("jp", "fr", "jp"));
        assert_eq!(
            rl("Sonic (Europe) (En,Fr,De).md", "fr_FR"),
            v("eu", "fr", "fr")
        );
        assert_eq!(rl("Sonic (France).md", "en_US"), v("eu", "en", "fr"));

        let jp = rl("Sonic (Japan).md", "en_US");
        assert_eq!(jp.name_regions(), ["jp", "wor", "us", "ss", "eu", "jp"]);
        let fr = rl("Sonic (Europe) (En,Fr,De).md", "fr_FR");
        assert_eq!(
            fr.name_regions(),
            ["fr", "eu", "wor", "us", "ss", "eu", "jp"]
        );
        assert_eq!(fr.synopsis_languages(), ["fr", "en", "wor"]);
        assert_eq!(fr.date_regions(), ["eu", "wor", "us", "ss", "eu", "jp"]);
    }

    #[test]
    fn preferred_media_region() {
        let _home = home();
        let rl = RegionLanguage::with_locale("Sonic (Europe) (En,Fr,De).md", "US", "fr_FR");
        assert_eq!(rl.media_languages(), ("fr".to_owned(), "eu".to_owned()));
        settings::set_string("ScraperRegion", "jp");
        assert_eq!(rl.media_languages(), ("jp".to_owned(), "fr".to_owned()));

        let doc = jeu_infos();
        let medias = doc
            .child("Data")
            .unwrap()
            .child("jeu")
            .unwrap()
            .child("medias")
            .unwrap();
        let url = |names: &[&str], (l, r): (String, String)| {
            find_media(medias, names, &l, &r).map(|m| ensure_url(m.text()))
        };
        // the preferred region first
        assert_eq!(
            url(&["box-2D"], rl.media_languages()).as_deref(),
            Some("https://www.screenscraper.fr/medias/box-2D(jp).png")
        );
        settings::set_string("ScraperRegion", "");
        assert_eq!(
            url(&["box-2D"], rl.media_languages()).as_deref(),
            Some("https://www.screenscraper.fr/medias/box-2D(eu).png")
        );
        // the fallback regions; the next type when none
        assert_eq!(
            url(&["ss"], ("de".into(), "kr".into())).as_deref(),
            Some("https://www.screenscraper.fr/medias/ss(wor).png")
        );
        assert_eq!(
            url(&["wheel", "wheel-hd"], ("de".into(), "kr".into())).as_deref(),
            Some("https://www.screenscraper.fr/medias/wheel%20hd.png")
        );
        assert_eq!(url(&["fanart"], ("de".into(), "kr".into())), None);
    }

    fn jeu_infos() -> Document {
        Document::parse(&String::from_utf8(fixture("screenscraper_jeuinfos.xml")).unwrap()).unwrap()
    }

    #[test]
    fn game_metadata() {
        let _home = home();
        settings::set_bool("ScrapeRatings", true);
        let doc = jeu_infos();
        let jeu = doc.child("Data").unwrap().child("jeu").unwrap();

        let mut result = ScraperSearchResult::new();
        let rl = RegionLanguage::with_locale("Sonic (Europe) (En,Fr,De).md", "US", "fr_FR");
        apply_game_metadata(jeu, &rl, &mut result.mdl);
        let mdl = &result.mdl;
        assert_eq!(mdl.get("id"), "1234");
        assert_eq!(mdl.get("name"), "Sonic le hérisson");
        assert_eq!(mdl.get("desc"), "Sonic & \"Tails\" contre Robotnik.");
        // the French principal genre and sub-genre
        assert_eq!(mdl.get("genre"), "Plates-formes / Course");
        assert_eq!(mdl.get("family"), "Sonic FR");
        assert_eq!(mdl.get("releasedate"), "19910623T000000");
        assert_eq!(mdl.get("developer"), "Sonic Team");
        assert_eq!(mdl.get("publisher"), "Sega Europe");
        assert_eq!(mdl.get("players"), "1-2");
        assert_eq!(mdl.get("rating"), "0.85");
        assert_eq!(mdl.get("arcadesystemname"), "cps1");
        // adult: not a kid game
        assert_eq!(mdl.get("kidgame"), "false");
        // the ids of the English names (a sub-genre replaces its parent)
        let ids = mdl.get(genres::GENRE_IDS_KEY).to_owned();
        assert!(!ids.is_empty());
        assert!(ids.split(',').any(|id| id == GENRE_ADULT.to_string()));

        // English UI, US ROM; no rating setting
        settings::set_bool("ScrapeRatings", false);
        let mut result = ScraperSearchResult::new();
        let rl = RegionLanguage::with_locale("Sonic (USA).md", "US", "en_US");
        apply_game_metadata(jeu, &rl, &mut result.mdl);
        let mdl = &result.mdl;
        assert_eq!(mdl.get("name"), "Sonic the Hedgehog");
        assert_eq!(mdl.get("desc"), "Sonic versus Robotnik.");
        // the last secondary genre
        assert_eq!(mdl.get("genre"), "Platform / Adult");
        assert_eq!(mdl.get("family"), "Sonic");
        assert_eq!(mdl.get("releasedate"), "19910623T000000");
        assert_eq!(mdl.get("rating"), "-1");

        // a bare game
        let doc = Document::parse("<Data><jeu><noms><nom region=\"jp\">x</nom></noms><dates><date region=\"us\">1993</date></dates></jeu></Data>").unwrap();
        let jeu = doc.child("Data").unwrap().child("jeu").unwrap();
        let mut result = ScraperSearchResult::new();
        apply_game_metadata(jeu, &rl, &mut result.mdl);
        assert_eq!(result.mdl.get("id"), "");
        assert_eq!(result.mdl.get("name"), "x");
        assert_eq!(result.mdl.get("releasedate"), "19930101T000000");
        assert_eq!(result.mdl.get("players"), "");
        assert_eq!(result.mdl.get("genre"), "unknown");
    }

    #[test]
    fn helpers() {
        assert_eq!(pugi_as_int(" 17"), 17);
        assert_eq!(pugi_as_int("-3x"), -3);
        assert_eq!(pugi_as_int("0x10"), 16);
        assert_eq!(pugi_as_int("99999999999"), i32::MAX);
        assert_eq!(pugi_as_int(""), 0);
        assert_eq!(ostream_float(17.0 / 20.0), "0.85");
        assert_eq!(ostream_float(20.0 / 20.0), "1");
        assert_eq!(decode_xml_string("a&amp;b&#39;c&nbsp;d"), "a&b'c d");
        assert_eq!(
            ensure_url("#screenscraperserveur#a b"),
            "https://www.screenscraper.fr/a%20b"
        );
    }
}
