//! Port of `es-app/src/scrapers/ScreenScraper.{h,cpp}`: the ScreenScraper
//! (`api2/jeuInfos.php`, XML output) scraper.
//!
//! The answer is parsed with the pugixml port
//! ([`pugixml`](crate::core::utils::pugixml)) like ES's `load_string`, and
//! read through the [`xml_writer`](crate::core::utils::xml_writer) tree.
//! The XPath queries ES runs (`//name`, `media[@type='...']`) are written
//! out as tree walks.

use std::rc::Rc;

use crate::app::platform_id::{PlatformId, get_platform_name};
use crate::core::async_handle::AsyncHandleBase;
use crate::core::http_req::HttpReq;
use crate::core::settings;
use crate::core::utils::pugixml::{PARSE_DEFAULT, XmlDocument, XmlEncoding};
use crate::core::utils::string_util;
use crate::core::utils::time_util;
use crate::core::utils::xml_writer::{Document, Element, Node};

use super::scraper::{
    MAX_SCRAPER_RESULTS, ScraperHttpProcess, ScraperHttpRequest, ScraperRequestQueue,
    ScraperResults, ScraperSearchParams, ScraperSearchResult, WeakScraperRequestQueue,
};

use crate::app::emulation_station::PROGRAM_VERSION_STRING;

use PlatformId::*;

/// `screenscraper_platformid_map` (an `std::map`: sorted by platform).
///
/// List of systems and their IDs from
/// <https://www.screenscraper.fr/api2/systemesListe.php?devid=xxx&devpassword=yyy&softname=zzz&output=XML>
pub const SCREENSCRAPER_PLATFORMID_MAP: &[(PlatformId, u16)] = &[
    (Threedo, 29),
    (Amiga, 64),
    (AmstradCpc, 65),
    (AppleIi, 86),
    (Arcade, 75),
    (Atari800, 43),
    (Atari2600, 26),
    (Atari5200, 40),
    (Atari7800, 41),
    (AtariJaguar, 27),
    (AtariJaguarCd, 171),
    (AtariLynx, 28),
    (AtariSt, 42),
    (AtariXe, 43),
    (BbcMicro, 37),
    (Colecovision, 48),
    (Commodore64, 66),
    (Intellivision, 115),
    (MacOs, 146),
    (Xbox, 32),
    (Xbox360, 33),
    (Msx, 113),
    (Neogeo, 142),
    (NeogeoCd, 70),
    (NeogeoPocket, 25),
    (NeogeoPocketColor, 82),
    (Nintendo3ds, 17),
    (Nintendo64, 14),
    (NintendoDs, 15),
    (FamicomDiskSystem, 106),
    (NintendoEntertainmentSystem, 3),
    (NintendoPokemonMini, 211),
    (FairchildChannelf, 80),
    (GameBoy, 9),
    (GameBoyAdvance, 12),
    (GameBoyColor, 10),
    (NintendoGamecube, 13),
    (NintendoWii, 16),
    (NintendoWiiU, 18),
    (NintendoVirtualBoy, 11),
    (NintendoGameAndWatch, 52),
    (NintendoSwitch, 225),
    (Pc, 135),
    (Openbor, 214),
    (Scummvm, 123),
    (Sega32x, 19),
    (SegaCd, 20),
    (SegaDreamcast, 23),
    (SegaGameGear, 21),
    (SegaGenesis, 1),
    (SegaMasterSystem, 2),
    (SegaMegaDrive, 1),
    (SegaSaturn, 22),
    (SegaSg1000, 109),
    (SamCoupe, 213),
    (SharpX1, 220),
    (SharpX6800, 79),
    (Solarus, 223),
    (Pico8, 234),
    (Tic80, 222),
    (ThomsonMoto, 141),
    (NecPc8801, 221),
    (NecPc9801, 208),
    (Playstation, 57),
    (Playstation2, 58),
    (Playstation3, 59),
    // missing Sony Playstation 4 ?
    (PlaystationVita, 62),
    (PlaystationPortable, 61),
    (SuperNintendo, 4),
    (Turbografx16, 31),
    (TurbografxCd, 114),
    (NecPcfx, 72),
    (Wonderswan, 45),
    (WonderswanColor, 46),
    (ZxSpectrum, 76),
    (Zx81Sinclar, 77),
    (VideopacOdyssey2, 104),
    (Vectrex, 102),
    (Trs80ColorComputer, 144),
    (Tandy, 144),
    (Ti99, 205),
    (Dragon32, 91),
    (Zmachine, 21),
    (Fmtowns, 253),
];

fn screenscraper_platform_id(platform: PlatformId) -> Option<u16> {
    SCREENSCRAPER_PLATFORMID_MAP
        .iter()
        .find(|(p, _)| *p == platform)
        .map(|(_, id)| *id)
}

/// Helper XML parsing method, finding a node-by-name recursively.
///
/// `//name` is an absolute XPath: it searches the whole document of
/// `node`, which is why the document is given here. The first name with a
/// match wins, matches are in document order.
pub fn find_node_by_name_re<'a>(doc: &'a Document, node_names: &[&str]) -> Option<&'a Element> {
    fn find<'a>(nodes: &'a [Node], name: &str) -> Option<&'a Element> {
        for element in nodes.iter().filter_map(Node::as_element) {
            if element.name == name {
                return Some(element);
            }
            if let Some(found) = find(&element.children, name) {
                return Some(found);
            }
        }
        None
    }

    for val in node_names {
        if let Some(found) = find(&doc.children, val) {
            return Some(found);
        }
    }

    None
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
    for val in attribute_values {
        for node in node_parent.elements().filter(|e| e.name == node_name) {
            // `attribute(name).value()` is "" when there is none
            if node.attribute(attribute_name).unwrap_or("") == *val {
                return Some(node);
            }
        }
    }

    None
}

/// `node.text().get()`: `""` for a null node.
fn text(node: Option<&Element>) -> &str {
    node.map_or("", Element::text)
}

/// pugixml's `xml_text::as_int()` (`string_to_integer<unsigned int>`):
/// leading white space, sign, decimal or `0x` hexadecimal digits,
/// saturated to the `int` range; 0 without text.
fn pugi_as_int(value: Option<&str>) -> i32 {
    let Some(value) = value else {
        return 0;
    };
    let s = value.as_bytes();
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    let negative = s.get(i) == Some(&b'-');
    if matches!(s.get(i), Some(b'+' | b'-')) {
        i += 1;
    }

    let mut result: u32 = 0;
    let overflow = if s.get(i) == Some(&b'0') && s.get(i + 1).is_some_and(|c| (c | b' ') == b'x') {
        i += 2;
        // since overflow detection relies on length of the sequence skip leading zeros
        while s.get(i) == Some(&b'0') {
            i += 1;
        }
        let start = i;
        while let Some(&c) = s.get(i) {
            let digit = match c {
                b'0'..=b'9' => c - b'0',
                _ if ((c | b' ').wrapping_sub(b'a')) < 6 => (c | b' ') - b'a' + 10,
                _ => break,
            };
            result = result.wrapping_mul(16).wrapping_add(u32::from(digit));
            i += 1;
        }
        i - start > 8
    } else {
        while s.get(i) == Some(&b'0') {
            i += 1;
        }
        let start = i;
        while let Some(&c) = s.get(i) {
            if !c.is_ascii_digit() {
                break;
            }
            result = result.wrapping_mul(10).wrapping_add(u32::from(c - b'0'));
            i += 1;
        }
        let digits = i - start;
        let lead = s.get(start).copied().unwrap_or(0);
        digits >= 10 && !(digits == 10 && (lead < b'4' || (lead == b'4' && result >> 31 != 0)))
    };

    const MINV: u32 = 0x8000_0000;
    const MAXV: u32 = 0x7FFF_FFFF;
    if negative {
        let r = if overflow || result > MINV {
            MINV
        } else {
            0u32.wrapping_sub(result)
        };
        r as i32
    } else {
        (if overflow || result > MAXV {
            MAXV
        } else {
            result
        }) as i32
    }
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

/// `xml_document::load_string(content.c_str())`: UTF-8, up to the first
/// NUL; the document, or pugixml's description of the parse error.
fn load_string(content: &[u8]) -> Result<Document, &'static str> {
    let len = content
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(content.len());
    let mut dom = XmlDocument::new();
    let result = dom.load_buffer_with(&content[..len], PARSE_DEFAULT, XmlEncoding::Utf8);
    if result.ok() {
        Ok(Document::from_dom(&dom))
    } else {
        Err(result.description())
    }
}

/// `ScreenScraperRequest::ScreenScraperConfig`: settings for the scraper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenScraperConfig {
    // Access to the API
    pub api_dev_u: &'static [u8],
    pub api_dev_p: &'static [u8],
    pub api_dev_key: &'static [u8],
    pub api_url_base: String,
    pub api_soft_name: String,

    /// Which type of image artwork we need. Possible values (not a comprehensive list):
    ///  - ss: in-game screenshot
    ///  - box-3D: 3D boxart
    ///  - box-2D: 2D boxart (default)
    ///  - screenmarque : marquee
    ///  - sstitle: in-game start screenshot
    ///  - steamgrid: Steam artwork
    ///  - wheel: spine
    ///  - support-2D: media showing the 2d boxart on the cart
    ///  - support-3D: media showing the 3d boxart on the cart
    ///
    /// Note that no all games contain values for these, so we default to "box-2D" since it's the most common.
    pub media_name: String,

    /// Which Region to use when selecting the artwork
    /// Applies to: artwork, name of the game, date of release
    pub region: String,

    /// Which Language to use when selecting the textual information
    /// Applies to: description, genre
    pub language: String,
}

const API_DEV_U: &[u8] = &[91, 32, 7, 17];
const API_DEV_P: &[u8] = &[
    108, 28, 54, 55, 83, 43, 91, 44, 30, 22, 41, 12, 0, 108, 38, 29,
];
const API_DEV_KEY: &[u8] = &[
    54, 73, 115, 100, 101, 67, 111, 107, 79, 66, 68, 66, 67, 56, 118, 77, 54, 88, 101, 54,
];

impl Default for ScreenScraperConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl ScreenScraperConfig {
    /// `ScreenScraperConfig()`.
    pub fn new() -> Self {
        Self {
            api_dev_u: API_DEV_U,
            api_dev_p: API_DEV_P,
            api_dev_key: API_DEV_KEY,
            api_url_base: api_url_base(),
            api_soft_name: "Emulationstation ".to_owned() + PROGRAM_VERSION_STRING,
            media_name: "box-2D".to_owned(),
            region: "US".to_owned(),
            language: "EN".to_owned(),
        }
    }

    /// `getGameSearchUrl`.
    pub fn get_game_search_url(&self, game_name: &str) -> String {
        let scramble = |input: &[u8]| {
            String::from_utf8_lossy(&string_util::scramble_bytes(input, self.api_dev_key))
                .into_owned()
        };
        self.api_url_base.clone()
            + "/jeuInfos.php?devid="
            + &scramble(self.api_dev_u)
            + "&devpassword="
            + &scramble(self.api_dev_p)
            + "&softname="
            + &HttpReq::url_encode(&self.api_soft_name)
            + "&output=xml"
            + "&romnom="
            + &HttpReq::url_encode(game_name)
    }
}

/// `API_URL_BASE`. Tests point it to a local server.
fn api_url_base() -> String {
    #[cfg(test)]
    if let Some(url) = test_api_url::get() {
        return url;
    }
    "https://www.screenscraper.fr/api2".to_owned()
}

#[cfg(test)]
pub(crate) mod test_api_url {
    use std::cell::RefCell;

    thread_local! {
        static URL: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    pub fn set(url: Option<String>) {
        URL.with(|u| *u.borrow_mut() = url);
    }

    pub fn get() -> Option<String> {
        URL.with(|u| u.borrow().clone())
    }
}

/// `screenscraper_generate_scraper_requests`.
pub fn screenscraper_generate_scraper_requests(
    params: &ScraperSearchParams,
    requests: &ScraperRequestQueue,
    results: &ScraperResults,
) {
    let ss_config = ScreenScraperConfig::new();

    // Check if the user has overridden the file name
    let mut path = ss_config.get_game_search_url(&if params.name_override.is_empty() {
        params.game.get_file_name()
    } else {
        params.name_override.clone()
    });

    let platforms = params.system.get_platform_ids();
    let mut p_ids: Vec<u16> = Vec::new();

    // Get the IDs of each platform from the ScreenScraper list
    for platform in platforms {
        if let Some(id) = screenscraper_platform_id(*platform) {
            p_ids.push(id);
        } else {
            log::warn!(
                "ScreenScraper: no support for platform {}",
                get_platform_name(*platform)
            );
            // Add the scrape request without a platform/system ID
            let request = ScreenScraperRequest::new_list_request(requests, results, &path);
            requests.borrow_mut().push_back(Box::new(request));
        }
    }

    // Sort the platform IDs and remove duplicates
    p_ids.sort_unstable();
    p_ids.dedup();

    for platform in &p_ids {
        // ES quirk: `path` is not reset, the request of the second platform
        // carries the system ids of the first one too
        path += "&systemeid=";
        path += &HttpReq::url_encode(&platform.to_string());
        let request = ScreenScraperRequest::new_list_request(requests, results, &path);
        requests.borrow_mut().push_back(Box::new(request));
    }
}

/// `class ScreenScraperRequest`: the processing part of the
/// `ScraperHttpRequest` (see [`ScraperHttpRequest`]).
///
/// ES also declares a `static const ScreenScraperConfig configuration`
/// member that it never defines nor uses.
pub struct ScreenScraperRequest {
    request_queue: Option<WeakScraperRequestQueue>,
}

impl ScreenScraperRequest {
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
                request_queue: Some(Rc::downgrade(requests_write)),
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

    /// `processGame`.
    pub fn process_game(&self, xmldoc: &Document, out_results: &mut Vec<ScraperSearchResult>) {
        let data = xmldoc.child("Data");
        let game = data.and_then(|d| d.child("jeu"));

        let Some(game) = game else {
            return;
        };

        let mut result = ScraperSearchResult::new();
        let ss_config = ScreenScraperConfig::new();

        let region = string_util::to_lower(&ss_config.region);
        let language = string_util::to_lower(&ss_config.language);

        // Name fallback: US, WOR(LD). ( Xpath: Data/jeu[0]/noms/nom[*] ).
        result.mdl.set(
            "name",
            text(find_child_by_attribute_list(
                game.child("noms"),
                "nom",
                "region",
                &[&region, "wor", "us", "ss", "eu", "jp"],
            )),
        );

        // Description fallback language: EN, WOR(LD)
        let description = text(find_child_by_attribute_list(
            game.child("synopsis"),
            "synopsis",
            "langue",
            &[&language, "en", "wor"],
        ));

        if !description.is_empty() {
            result
                .mdl
                .set("desc", string_util::replace(description, "&nbsp;", " "));
        }

        // Genre fallback language: EN. ( Xpath: Data/jeu[0]/genres/genre[*] )
        result.mdl.set(
            "genre",
            text(find_child_by_attribute_list(
                game.child("genres"),
                "genre",
                "langue",
                &[&language, "en"],
            )),
        );
        log::debug!("Genre: {}", result.mdl.get("genre"));

        // Get the date proper. The API returns multiple 'date' children nodes to the 'dates' main child of 'jeu'.
        // Date fallback: WOR(LD), US, SS, JP, EU
        let date = text(find_child_by_attribute_list(
            game.child("dates"),
            "date",
            "region",
            &[&region, "wor", "us", "ss", "jp", "eu"],
        ));
        log::debug!("Release Date (unparsed): {date}");

        // Date can be YYYY-MM-DD or just YYYY.
        if date.len() > 4 {
            result.mdl.set(
                "releasedate",
                time_util::DateTime::from_time(time_util::string_to_time(date, "%Y-%m-%d"))
                    .get_iso_string(),
            );
        } else if !date.is_empty() {
            result.mdl.set(
                "releasedate",
                time_util::DateTime::from_time(time_util::string_to_time(date, "%Y"))
                    .get_iso_string(),
            );
        }

        log::debug!("Release Date (parsed): {}", result.mdl.get("releasedate"));

        // Developer for the game( Xpath: Data/jeu[0]/developpeur )
        let developer = game.child_text("developpeur");
        if !developer.is_empty() {
            result
                .mdl
                .set("developer", string_util::replace(developer, "&nbsp;", " "));
        }

        // Publisher for the game ( Xpath: Data/jeu[0]/editeur )
        let publisher = game.child_text("editeur");
        if !publisher.is_empty() {
            result
                .mdl
                .set("publisher", string_util::replace(publisher, "&nbsp;", " "));
        }

        // Players
        result.mdl.set("players", game.child_text("joueurs"));

        // TODO: Validate rating
        if settings::get_bool("ScrapeRatings") {
            if let Some(note) = game.child("note") {
                let rating_val = pugi_as_int(Some(note.text())) as f32 / 20.0f32;
                result.mdl.set("rating", ostream_float(rating_val));
            }
        }

        // Media super-node
        let media_list = game.child("medias");

        if let Some(media_list) = media_list {
            let mut art: Option<&Element> = None;

            // Do an XPath query for media[type='$media_type'], then filter by region
            // We need to do this because any child of 'medias' has the form
            // <media type="..." region="..." format="...">
            // and we need to find the right media for the region.
            let results: Vec<&Element> = media_list
                .elements_named("media")
                .filter(|m| m.attribute("type") == Some(ss_config.media_name.as_str()))
                .collect();

            if !results.is_empty() {
                // Region fallback: WOR(LD), US, CUS(TOM?), JP, EU
                for r in [region.as_str(), "wor", "us", "cus", "jp", "eu"] {
                    if art.is_some() {
                        break;
                    }

                    for node in &results {
                        if node.attribute("region").unwrap_or("") == r {
                            art = Some(node);
                            break;
                        }
                    }
                }
            } // results

            if let Some(art) = art {
                // Sending a 'softname' containing space will make the image URLs returned by the API also contain the space.
                //  Escape any spaces in the URL here
                result.image_url = string_util::replace(art.text(), " ", "%20");

                // Get the media type returned by ScreenScraper
                let media_type = art.attribute("format").unwrap_or("");
                if !media_type.is_empty() {
                    result.image_type = ".".to_owned() + media_type;
                }

                // Ask for the same image, but with a smaller size, for the thumbnail displayed during scraping
                result.thumbnail_url = result.image_url.clone() + "&maxheight=250";
            } else {
                log::debug!(
                    "Failed to find media XML node with name={}",
                    ss_config.media_name
                );
            }
        }

        out_results.push(result);
    }

    /// `processList`. Currently not used in this module.
    pub fn process_list(&self, xmldoc: &Document, results: &ScraperResults) {
        debug_assert!(self.request_queue.is_some());

        log::debug!("Processing a list of results");

        let data = xmldoc.child("Data");
        let first = data.and_then(|d| d.child("jeu"));

        if first.is_none() {
            log::debug!("Found nothing");
        }

        let ss_config = ScreenScraperConfig::new();

        let Some(queue) = self.request_queue.as_ref().and_then(|q| q.upgrade()) else {
            return;
        };

        // limit the number of results per platform, not in total.
        // otherwise if the first platform returns >= 7 games
        // but the second platform contains the relevant game,
        // the relevant result would not be shown.
        let games = data
            .into_iter()
            .flat_map(|d| d.elements_named("jeu"))
            .take(MAX_SCRAPER_RESULTS);
        for game in games {
            let id = game.child_text("id");
            let name = game.child_text("nom");
            let platform_id = game.child_text("systemeid");
            let path =
                ss_config.get_game_search_url(name) + "&systemeid=" + platform_id + "&gameid=" + id;

            let request = ScreenScraperRequest::new_game_request(results, &path);
            queue.borrow_mut().push_back(Box::new(request));
        }
    }
}

impl ScraperHttpProcess for ScreenScraperRequest {
    /// `ScreenScraperRequest::process`.
    fn process(&mut self, handle: &mut AsyncHandleBase, req: &HttpReq, results: &ScraperResults) {
        // assert(req->status() == HttpReq::REQ_SUCCESS): get_content checks it

        // ES bug fixed: ScreenScraper answers an unknown game with an HTTP
        // 404 and a plain text body ("Erreur : Rom/Iso/Dossier non trouvée
        // !"), which ES parses as XML: the request failed with "Error
        // parsing XML", and the error emptied the search's queue, so the
        // requests of the other platforms never ran. A 404 is a request
        // done without result.
        if req.get_response_code() == 404 {
            return;
        }

        let doc = match load_string(req.get_content()) {
            Ok(doc) => doc,
            Err(description) => {
                let err = format!("ScreenScraperRequest - Error parsing XML.\n{description}");
                handle.set_error(&err);
                log::error!("{err}");

                return;
            }
        };

        self.process_game(&doc, &mut results.borrow_mut());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::scrapers::scraper::test_util::{TestServer, finish, game, home, params};
    use crate::app::scrapers::scraper::{ScraperSearchHandle, start_scraper_search};
    use crate::core::async_handle::{AsyncHandle, AsyncHandleStatus};

    fn devid() -> String {
        String::from_utf8(string_util::scramble_bytes(API_DEV_U, API_DEV_KEY)).unwrap()
    }

    fn devpassword() -> String {
        String::from_utf8(string_util::scramble_bytes(API_DEV_P, API_DEV_KEY)).unwrap()
    }

    const SONIC: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Data>
  <header><APIversion>2.0</APIversion><success>true</success></header>
  <jeu id="3" romid="12345" notgame="false">
    <noms>
      <nom region="ss">Sonic The Hedgehog (SS)</nom>
      <nom region="us">Sonic The Hedgehog</nom>
      <nom region="jp">Sonic</nom>
    </noms>
    <systeme id="1">Megadrive</systeme>
    <editeur id="2">SEGA&amp;nbsp;Enterprises</editeur>
    <developpeur id="3">Sonic&amp;nbsp;Team</developpeur>
    <joueurs>1</joueurs>
    <note>18</note>
    <synopsis>
      <synopsis langue="fr">Le h&#233;risson.</synopsis>
      <synopsis langue="en">Sonic&amp;nbsp;is fast.</synopsis>
    </synopsis>
    <dates>
      <date region="jp">1991-07-26</date>
      <date region="us">1991-06-23</date>
    </dates>
    <genres>
      <genre id="7" langue="fr">Plateforme</genre>
      <genre id="7" langue="en">Platform</genre>
    </genres>
    <medias>
      <media type="ss" region="wor" format="png">https://www.screenscraper.fr/ss.png</media>
      <media type="box-2D" region="jp" format="png">https://www.screenscraper.fr/box-jp.png</media>
      <media type="box-2D" region="us" format="jpg">https://www.screenscraper.fr/api2/mediaJeu.php?softname=Emulationstation 2.12.0rp-dev&amp;gameid=3&amp;media=box-2D(us)</media>
    </medias>
  </jeu>
</Data>"#;

    const MINIMAL: &str = r#"<Data><jeu id="9">
      <noms><nom region="eu">Euro Name</nom><nom region="jp">JP Name</nom></noms>
      <dates><date region="eu">1994</date></dates>
      <genres><genre langue="fr">Course</genre></genres>
      <medias><media type="box-2D" region="eu">https://x/box eu.png</media>
              <media type="box-3D" region="us" format="png">https://x/3d.png</media></medias>
    </jeu></Data>"#;

    fn search(
        server: &TestServer,
        name_override: &str,
        platforms: &[PlatformId],
    ) -> Box<ScraperSearchHandle> {
        test_api_url::set(Some(format!("{}/api2", server.base)));
        settings::set_string("Scraper", "ScreenScraper");
        let (system, game) = game(
            "megadrive",
            platforms,
            "/roms/megadrive/Sonic (USA, Europe).md",
        );
        let mut handle = start_scraper_search(&params(&system, &game, name_override));
        finish(handle.as_mut());
        handle
    }

    #[test]
    fn request_urls() {
        let _home = home();
        let server = TestServer::start(vec![("/api2/jeuInfos.php".to_owned(), SONIC.into())]);
        let base = format!(
            "/api2/jeuInfos.php?devid={}&devpassword={}&softname=Emulationstation%202.12.0rp-dev&output=xml",
            devid(),
            devpassword()
        );
        assert!(devid().bytes().all(|c| c.is_ascii_alphanumeric()));
        assert!(devpassword().bytes().all(|c| c.is_ascii_alphanumeric()));

        // the file name (not the clean name); platforms sorted, deduplicated
        let handle = search(
            &server,
            "",
            &[
                PlatformId::SegaMegaDrive,
                PlatformId::SegaGenesis,
                PlatformId::Sega32x,
            ],
        );
        assert_eq!(handle.get_results().len(), 2);
        let mut requests = server.requests();
        requests.sort();
        assert_eq!(
            requests,
            vec![
                format!("{base}&romnom=Sonic%20%28USA%2C%20Europe%29.md&systemeid=1"),
                // ES quirk: the ids accumulate
                format!("{base}&romnom=Sonic%20%28USA%2C%20Europe%29.md&systemeid=1&systemeid=19"),
            ]
        );
        drop(handle);

        // unsupported platforms: one request without id each
        let server = TestServer::start(vec![("/api2/jeuInfos.php".to_owned(), SONIC.into())]);
        let handle = search(
            &server,
            "Sonic 2",
            &[
                PlatformId::Daphne,
                PlatformId::Playstation4,
                PlatformId::SegaCd,
            ],
        );
        assert_eq!(handle.get_results().len(), 3);
        let mut requests = server.requests();
        requests.sort();
        assert_eq!(
            requests,
            vec![
                format!("{base}&romnom=Sonic%202"),
                format!("{base}&romnom=Sonic%202"),
                format!("{base}&romnom=Sonic%202&systemeid=20"),
            ]
        );

        // no platform: no request
        let server = TestServer::start(vec![]);
        let handle = search(&server, "", &[]);
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        assert!(handle.get_results().is_empty());
        assert!(server.requests().is_empty());
        test_api_url::set(None);
        settings::set_string("Scraper", "TheGamesDB");
    }

    fn parse(xml: &str) -> Vec<ScraperSearchResult> {
        let doc = load_string(xml.as_bytes()).unwrap();
        let mut results = Vec::new();
        ScreenScraperRequest {
            request_queue: None,
        }
        .process_game(&doc, &mut results);
        results
    }

    #[test]
    fn response_parsing() {
        let _home = home();
        let results = parse(SONIC);
        assert_eq!(results.len(), 1);
        let r = &results[0];
        assert_eq!(r.mdl.get("name"), "Sonic The Hedgehog");
        assert_eq!(r.mdl.get("desc"), "Sonic is fast.");
        assert_eq!(r.mdl.get("genre"), "Platform");
        assert_eq!(r.mdl.get("releasedate"), "19910623T000000");
        assert_eq!(r.mdl.get("developer"), "Sonic Team");
        assert_eq!(r.mdl.get("publisher"), "SEGA Enterprises");
        assert_eq!(r.mdl.get("players"), "1");
        assert_eq!(r.mdl.get("rating"), "0.9");
        assert_eq!(
            r.image_url,
            "https://www.screenscraper.fr/api2/mediaJeu.php?softname=Emulationstation%202.12.0rp-dev&gameid=3&media=box-2D(us)"
        );
        assert_eq!(r.image_type, ".jpg");
        assert_eq!(r.thumbnail_url, r.image_url.clone() + "&maxheight=250");

        settings::set_bool("ScrapeRatings", false);
        assert_eq!(parse(SONIC)[0].mdl.get("rating"), "0");
        settings::set_bool("ScrapeRatings", true);

        // fallbacks: region order, year only, missing fields
        let r = &parse(MINIMAL)[0];
        assert_eq!(r.mdl.get("name"), "Euro Name");
        assert_eq!(r.mdl.get("desc"), "");
        assert_eq!(r.mdl.get("genre"), "");
        assert_eq!(r.mdl.get("releasedate"), "19940101T000000");
        assert_eq!(r.mdl.get("developer"), "unknown");
        assert_eq!(r.mdl.get("publisher"), "unknown");
        // ES quirk: no players element gives an empty value
        assert_eq!(r.mdl.get("players"), "");
        assert_eq!(r.mdl.get("rating"), "0");
        assert_eq!(r.image_url, "https://x/box%20eu.png");
        assert_eq!(r.image_type, "");

        // no media of the type
        let r = &parse(&MINIMAL.replace("box-2D", "wheel"))[0];
        assert!(r.image_url.is_empty() && r.thumbnail_url.is_empty());

        // no game
        assert!(parse("<Data><header/></Data>").is_empty());
        assert!(parse("<Other><jeu/></Other>").is_empty());
    }

    #[test]
    fn not_found_is_no_result_and_the_next_platform_is_tried() {
        let _home = home();
        let base = format!(
            "/api2/jeuInfos.php?devid={}&devpassword={}&softname=Emulationstation%202.12.0rp-dev&output=xml",
            devid(),
            devpassword()
        );
        // only the second platform's request finds the game, the first one
        // gets the test server's 404
        let server = TestServer::start(vec![(
            format!("{base}&romnom=Sonic%20%28USA%2C%20Europe%29.md&systemeid=1&systemeid=19"),
            SONIC.into(),
        )]);
        let handle = search(
            &server,
            "",
            &[PlatformId::SegaMegaDrive, PlatformId::Sega32x],
        );
        // ES bug fixed: ES fails on the 404 ("Error parsing XML") and drops
        // the second request
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        assert_eq!(handle.get_results().len(), 1);
        assert_eq!(server.requests().len(), 2);

        // not found anywhere: done, no result
        let server = TestServer::start(vec![]);
        let handle = search(&server, "", &[PlatformId::SegaMegaDrive]);
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        assert!(handle.get_results().is_empty());
        test_api_url::set(None);
        settings::set_string("Scraper", "TheGamesDB");
    }

    #[test]
    fn response_errors() {
        let _home = home();
        // other plain text answers (quota, credentials...) are errors
        let server = TestServer::start(vec![(
            "/api2/jeuInfos.php".to_owned(),
            "API closed for non-members".into(),
        )]);
        let handle = search(&server, "", &[PlatformId::SegaMegaDrive]);
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Error);
        assert_eq!(
            handle.get_status_string(),
            "ScreenScraperRequest - Error parsing XML.\nNo document element found"
        );
        test_api_url::set(None);
        settings::set_string("Scraper", "TheGamesDB");

        assert_eq!(load_string(b"").unwrap_err(), "No document element found");
        assert_eq!(
            load_string(b"<Data><jeu>").unwrap_err(),
            "Start-end tags mismatch"
        );
        assert_eq!(
            load_string(b"<Data></Jeu>").unwrap_err(),
            "Start-end tags mismatch"
        );
    }

    #[test]
    fn list_requests() {
        let server = TestServer::start(vec![]);
        test_api_url::set(Some(server.base.clone()));
        let mut xml = String::from("<Data>");
        for i in 0..9 {
            xml += &format!("<jeu><id>{i}</id><nom>Game {i}</nom><systemeid>1</systemeid></jeu>");
        }
        xml += "</Data>";
        let doc = load_string(xml.as_bytes()).unwrap();

        let handle = ScraperSearchHandle::new();
        let list = ScreenScraperRequest {
            request_queue: Some(Rc::downgrade(handle.request_queue())),
        };
        assert!(!list.is_game_request());
        list.process_list(&doc, handle.results());
        assert_eq!(handle.request_queue().borrow().len(), MAX_SCRAPER_RESULTS);
        test_api_url::set(None);
    }

    #[test]
    fn helpers() {
        assert_eq!(pugi_as_int(None), 0);
        assert_eq!(pugi_as_int(Some(" 18")), 18);
        assert_eq!(pugi_as_int(Some("-7x")), -7);
        assert_eq!(pugi_as_int(Some("0x1F")), 31);
        assert_eq!(pugi_as_int(Some("abc")), 0);
        assert_eq!(pugi_as_int(Some("99999999999")), i32::MAX);
        assert_eq!(pugi_as_int(Some("-99999999999")), i32::MIN);
        assert_eq!(pugi_as_int(Some("2147483648")), i32::MAX);
        assert_eq!(pugi_as_int(Some("-2147483648")), i32::MIN);
        assert_eq!(ostream_float(18.0 / 20.0), "0.9");
        assert_eq!(ostream_float(1.0), "1");
        assert_eq!(ostream_float(17.0 / 20.0), "0.85");

        let doc = load_string(b"<a><b><c id='1'/></b><c id='2'/><d/></a>").unwrap();
        assert_eq!(
            find_node_by_name_re(&doc, &["x", "c"])
                .unwrap()
                .attribute("id"),
            Some("1")
        );
        assert!(find_node_by_name_re(&doc, &["x"]).is_none());
        let a = doc.child("a");
        assert_eq!(
            find_child_by_attribute_list(a, "c", "id", &["3", "2"])
                .unwrap()
                .attribute("id"),
            Some("2")
        );
        assert!(find_child_by_attribute_list(None, "c", "id", &["2"]).is_none());

        assert_eq!(SCREENSCRAPER_PLATFORMID_MAP.len(), 84);
        assert_eq!(screenscraper_platform_id(Zmachine), Some(21));
        assert_eq!(screenscraper_platform_id(Playstation4), None);
    }
}
