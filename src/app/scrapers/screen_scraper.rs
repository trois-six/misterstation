//! Port of `es-app/src/scrapers/ScreenScraper.{h,cpp}`: the ScreenScraper
//! (`api2/jeuInfos.php`, XML output) scraper, with Batocera's additions
//! re-implemented from its behavior:
//!
//! * the user's ScreenScraper account (`ScreenScraperUser` /
//!   `ScreenScraperPass`, typed in the scraper menu) sent with every
//!   request (`ssid` / `sspassword`), and the number of games scraped at
//!   once read from it (`ssuserInfos.php`, `<maxthreads>`); ES's developer
//!   credentials are kept;
//! * the ROM's MD5 and size sent with a search by file name (computed by
//!   [`hasher::screen_scraper_rom_query`] on a thread of its own, never
//!   the UI thread), the MD5 kept in the game's metadata;
//! * every media type, each with Batocera's fallback list ("rip list":
//!   screenshot then title screen, 2D box then 3D box, wheel then HD wheel
//!   then marquee...), chosen by the scraper settings.
//!
//! The answer is parsed with the pugixml port
//! ([`pugixml`](crate::core::utils::pugixml)) like ES's `load_string`, and
//! read through the [`xml_writer`](crate::core::utils::xml_writer) tree.
//! The XPath queries ES runs (`//name`, `media[@type='...']`) are written
//! out as tree walks.

use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::app::hasher::{self, RomQuery};
use crate::app::platform_id::{PlatformId, get_platform_name};
use crate::app::system_data::multi_disk;
use crate::core::async_handle::{AsyncHandle, AsyncHandleBase, AsyncHandleStatus};
use crate::core::http_req::HttpReq;
use crate::core::mame_names;
use crate::core::settings;
use crate::core::utils::file_system_util;
use crate::core::utils::pugixml::{PARSE_DEFAULT, XmlDocument, XmlEncoding};
#[cfg(test)]
use crate::core::utils::xml_writer::Node;
use crate::core::utils::xml_writer::{Document, Element};

#[cfg(test)]
use super::scraper::MAX_SCRAPER_RESULTS;
use super::scraper::{
    PlatformCheck, RomMd5, Scraper, ScraperGenerate, ScraperHttpProcess, ScraperHttpRequest,
    ScraperMediaSource, ScraperQuery, ScraperRequest, ScraperRequestQueue, ScraperResults,
    ScraperSearchHandle, ScraperSearchResult, ThreadCount, WeakScraperRequestQueue,
    always_available, remove_html_tags,
};
use super::scraper_engine::engine_url;
use super::screen_scraper_extensions::{
    self, RegionLanguage, ThreadCountRequest, apply_game_metadata, ensure_url, find_media,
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
    // not ES's: the Windows platforms (the `windows` system of the ao486
    // MGL collections, scraped as Batocera scrapes its `windows` system)
    (Windows, 138),   // "PC Windows"
    (Windows3x, 136), // "PC Win3.xx"
    // not ES's nor Batocera's: MiSTerStation's platforms of MiSTer's
    // cores that ScreenScraper has a system for (Zaparoo's map)
    (TandyMc10, 311),
    (ColourGenie, 92),
    (Exl100, 96),
    (JupiterAce, 126),
    (Laser310, 320),
    (P2000t, 287),
    (SharpMz2500, 314),
    (SordM5, 323),
    (PhilipsVg5000, 261),
    (MyVision, 305),
    (PocketChallengeV2, 237),
    (Tamagotchi, 293),
];

/// Batocera 43.1's `screenscraper_platformid_map`, used on a Batocera
/// installation and on a MiSTer (ES's elsewhere): the systems ES's map lacks (Amiga CD32,
/// Amiga CDTV, EasyRPG, GX4000, MSX2, SuperGrafx, Atomiswave, Naomi,
/// Daphne...) are scraped and offered in SYSTEMS INCLUDED, as on Batocera.
/// The duplicate `BBC_MICRO` / `ACORN_BBC_MICRO` entries are one platform
/// here (the same id).
pub const BATOCERA_SCREENSCRAPER_PLATFORMID_MAP: &[(PlatformId, u16)] = &[
    (Threedo, 29),
    (Actionmax, 81),
    (Amiga, 64),
    (AmstradCpc, 65),
    (AppleIi, 86),
    (Arcade, 75),
    (LcdGames, 75),
    (Atari800, 43),
    (Atari2600, 26),
    (Atari5200, 40),
    (Atari7800, 41),
    (AtariJaguar, 27),
    (AtariJaguarCd, 171),
    (AtariLynx, 28),
    (AtariSt, 42),
    // missing Atari XE ?
    (BbcMicro, 37),
    (Colecovision, 48),
    (Commodore64, 66),
    (Intellivision, 115),
    (MacOs, 146),
    (Xbox, 32),
    (Xbox360, 33),
    (Msx, 113),
    (Msx2, 116),
    (Msx2Plus, 117),
    (MsxTurboR, 118),
    (Neogeo, 142),
    (NeogeoPocket, 25),
    (NeogeoPocketColor, 82),
    (Nintendo3ds, 17),
    (Nintendo64, 14),
    (Nintendo64DiskDrive, 122),
    (NintendoDs, 15),
    (FamicomDiskSystem, 106),
    (NintendoEntertainmentSystem, 3),
    (GameBoy, 9),
    (GameBoyAdvance, 12),
    (GameBoyColor, 10),
    (NintendoGamecube, 13),
    (NintendoWii, 16),
    (NintendoWiiU, 18),
    (NintendoSwitch, 225),
    (NintendoVirtualBoy, 11),
    (NintendoGameAndWatch, 52),
    (Pc, 135),
    (NecPc8801, 221),
    (NecPc9801, 208),
    (Scummvm, 123),
    (Sega32x, 19),
    (SegaCd, 20),
    (SegaDreamcast, 23),
    (SegaGameGear, 21),
    (SegaGenesis, 1),
    (SegaMasterSystem, 2),
    (SegaMegaDrive, 1),
    (SegaPico, 250),
    (SegaSaturn, 22),
    (SegaSg1000, 109),
    (SharpX1, 220),
    (SharpX6800, 79),
    (Playstation, 57),
    (Playstation2, 58),
    (Playstation3, 59),
    (Playstation4, 60),
    (PlaystationVita, 62),
    (PlaystationPortable, 61),
    (SuperNintendo, 4),
    (Turbografx16, 31),
    (TurbografxCd, 114),
    (Wonderswan, 45),
    (WonderswanColor, 46),
    (ZxSpectrum, 76),
    (VideopacOdyssey2, 104),
    (Vectrex, 102),
    (Trs80ColorComputer, 144),
    (Tandy, 144),
    (Dragon32, 91),
    (Supergrafx, 105),
    (Gp32, 101),
    (Amigacd32, 130),
    (Amigacdtv, 129),
    (Atomiswave, 53),
    (Cavestory, 135),
    (Gx4000, 87),
    (Lutro, 206),
    (Naomi, 56),
    (NeogeoCd, 70),
    (NecPcfx, 72),
    (NintendoPokemonMini, 211),
    (Prboom, 135),
    (Satellaview, 107),
    (Sufamiturbo, 108),
    (Zx81Sinclar, 77),
    (Tic80, 222),
    (Moonlight, 138), // "PC Windows"
    // not Batocera's: its `windows` name is Moonlight's alias (138)
    (Windows, 138),
    (Windows3x, 136), // "PC Win3.xx"
    // not ES's nor Batocera's: MiSTerStation's platforms of MiSTer's
    // cores that ScreenScraper has a system for (Zaparoo's map)
    (TandyMc10, 311),
    (ColourGenie, 92),
    (Exl100, 96),
    (JupiterAce, 126),
    (Laser310, 320),
    (P2000t, 287),
    (SharpMz2500, 314),
    (SordM5, 323),
    (PhilipsVg5000, 261),
    (MyVision, 305),
    (PocketChallengeV2, 237),
    (Tamagotchi, 293),
    (Model3, 55),
    (Ti99, 205),
    (WataraSupervision, 207),
    // Windows
    (Visualpinball, 198),
    (Futurepinball, 199),
    (Teknoparrot, 269), // Screenscraper now has Teknoparrot platform
    // Misc
    (Vic20, 73),
    (ElektronikaBk, 93),
    (Oricatmos, 131),
    (FairchildChannelf, 80),
    (ThomsonMoto, 141),
    (SamCoupe, 213),
    (Openbor, 214),
    (Uzebox, 216),
    (Apple2gs, 217),
    (Spectravideo, 218),
    (Palmos, 219),
    (Daphne, 49),
    (Solarus, 223),
    (Pico8, 234),
    (CassetteVision, 300),
    (SuperCassetteVision, 67),
    (Easyrpg, 231),
    (Sonic, 0),   // All systems
    (Quake, 135), // DOS PC
    (SuperGameBoy, 127),
    (CommodorePet, 240),
    (CommodorePlus4, 99),
    (AcornAtom, 36),
    (NokiaNgage, 30),
    (BbcMicro, 37),
    (Astrocade, 44),
    (Archimedes, 84),
    (AcornElectron, 85),
    (Adam, 89),
    (PhilipsCdi, 133),
    (SuperNintendoMsu1, 210),
    (Fmtowns, 253),
    (FujitsuFm7, 97),
    (CasioPv1000, 74),
    (CasioLoopy, 98),
    (TigerGamecom, 121),
    (EntexAdventureVision, 78),
    (EmersonArcadia2001, 94),
    (VtechCreativision, 241),
    (VtechVsmile, 120),
    (HartungGameMaster, 103),
    (CreatonicMegaDuck, 90),
    (FuntechSuperACan, 100),
    (CamputerLynx, 88),
    (EpochGamepocket, 95),
    (Wasm4, 262),
    (Vircon32, 272),
    (Gamate, 266),
    (Arduboy, 263),
    (Lowresnx, 244),
    (Vc4000, 281),
];

/// The platforms of ES's map Batocera's lacks that a MiSTer keeps (it uses
/// Batocera's map): the Atari XE is ScreenScraper's Atari 8-bit system (43,
/// the Atari 800's), which Batocera's map leaves out ("missing Atari XE
/// ?"). ES's other entry Batocera's lacks, the Z-machine, is not kept: its
/// 21 is the Game Gear.
const MISTER_ES_PLATFORMS: &[(PlatformId, u16)] = &[(AtariXe, 43)];

/// The ScreenScraper system id of `platform`: Batocera 43.1's map on a
/// Batocera installation and on a MiSTer (with [`MISTER_ES_PLATFORMS`]),
/// ES's elsewhere.
fn screenscraper_platform_id(platform: PlatformId) -> Option<u16> {
    let find =
        |map: &[(PlatformId, u16)]| map.iter().find(|(p, _)| *p == platform).map(|(_, id)| *id);
    if crate::core::installation::is_batocera() {
        find(BATOCERA_SCREENSCRAPER_PLATFORMID_MAP)
    } else if crate::app::mister::framebuffer::is_mister() {
        find(BATOCERA_SCREENSCRAPER_PLATFORMID_MAP).or_else(|| find(MISTER_ES_PLATFORMS))
    } else {
        find(SCREENSCRAPER_PLATFORMID_MAP)
    }
}

/// Helper XML parsing method, finding a node-by-name recursively.
///
/// `//name` is an absolute XPath: it searches the whole document of
/// `node`, which is why the document is given here. The first name with a
/// match wins, matches are in document order.
#[cfg(test)]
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
#[cfg(test)]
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

/// The user's ScreenScraper account (`ScreenScraperUser`,
/// `ScreenScraperPass`), when both are set.
pub fn user_account() -> Option<(String, String)> {
    screen_scraper_extensions::user_credentials()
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

    /// `getGameSearchUrl`: `jeuInfos.php` for `game_name`, the user's
    /// account appended (Batocera, `screen_scraper_extensions`).
    pub fn get_game_search_url(&self, game_name: &str) -> String {
        screen_scraper_extensions::game_search_url(self, game_name, false)
    }
}

/// `API_URL_BASE`: Batocera's API host (`api.screenscraper.fr`). Tests
/// point it to a local server.
fn api_url_base() -> String {
    engine_url(screen_scraper_extensions::API_URL_BASE)
}

/// The engines' test server (`scraper_engine::test_server`), set with the
/// API's base URL (`<server>/api2`).
#[cfg(test)]
pub(crate) mod test_api_url {
    use crate::app::scrapers::scraper_engine::test_server;

    pub fn set(url: Option<String>) {
        test_server::set_base(url.map(|u| u.trim_end_matches("/api2").to_owned()));
    }

    pub fn get() -> Option<String> {
        test_server::base().map(|b| b + "/api2")
    }
}

/// Batocera's `ScreenScraperScraper::getSupportedMedias` (the pad-to-key
/// profiles only on a Batocera installation, see
/// [`Scraper::is_media_supported`]).
const SUPPORTED_MEDIAS: &[ScraperMediaSource] = &[
    ScraperMediaSource::Screenshot,
    ScraperMediaSource::Box2d,
    ScraperMediaSource::Box3d,
    ScraperMediaSource::Marquee,
    ScraperMediaSource::TitleShot,
    ScraperMediaSource::Video,
    ScraperMediaSource::FanArt,
    ScraperMediaSource::Map,
    ScraperMediaSource::BoxBack,
    ScraperMediaSource::Wheel,
    ScraperMediaSource::WheelHd,
    ScraperMediaSource::Mix,
    ScraperMediaSource::Manual,
    ScraperMediaSource::Ratings,
    ScraperMediaSource::PadToKey,
    ScraperMediaSource::Bezel169,
    ScraperMediaSource::Region,
];

fn knows_platform(platform: PlatformId) -> bool {
    screenscraper_platform_id(platform).is_some()
}

/// Batocera's `ScreenScraperScraper`.
pub static SCRAPER: Scraper = Scraper {
    name: "ScreenScraper",
    generate: ScraperGenerate::Query(screenscraper_generate_scraper_requests),
    supported_medias: SUPPORTED_MEDIAS,
    platforms: PlatformCheck::Ids(knows_platform),
    thread_count: ThreadCount::Account(get_thread_count),
    is_available: always_available,
};

/// `screenscraper_generate_scraper_requests`: Batocera's
/// `generateRequests` from a [`ScraperQuery`] rather than the game's
/// `FileData` (which lives on the UI thread), so that the background
/// scraper's workers can run it.
///
/// A search by file name first hashes the ROM (on a thread, see
/// [`ScreenScraperRomRequest`]) and sends its MD5 and size with
/// `romtype=rom`; a directory game is searched by its display name. A name
/// typed by the user is searched with `jeuRecherche.php`, `_` and `-` as
/// spaces.
pub fn screenscraper_generate_scraper_requests(query: &ScraperQuery, handle: &ScraperSearchHandle) {
    let requests = handle.request_queue();
    let results = handle.results();

    // Check if the user has overridden the file name
    if !query.name_override.is_empty() {
        let ss_config = ScreenScraperConfig::new();
        // MiSTerStation: `id:<number>` is that game, whatever its system
        // (an arcade game is listed under a sub-system of MAME's): one
        // request, whose answer is taken as it is
        if let Some(id) = screen_scraper_extensions::typed_game_id(&query.name_override) {
            let system = query
                .platform_ids
                .iter()
                .find_map(|p| screenscraper_platform_id(*p));
            let path = screen_scraper_extensions::game_id_url(&ss_config, id, system);
            let request = ScreenScraperRequest::new_list_request(requests, results, &path, query)
                .manual(query.is_manual_scrape);
            requests.borrow_mut().push_back(Box::new(request));
            return;
        }
        let name = query.name_override.replace(['_', '-'], " ");
        let path = screen_scraper_extensions::game_search_url(&ss_config, &name, true);
        push_platform_requests(query, path, requests, results);
        return;
    }

    let request = ScreenScraperRomRequest::new(query, requests, results, handle.rom_md5());
    requests.borrow_mut().push_back(Box::new(request));
}

/// The requests of the platforms of the system, for the search URL `path`.
fn push_platform_requests(
    query: &ScraperQuery,
    mut path: String,
    requests: &ScraperRequestQueue,
    results: &ScraperResults,
) {
    let mut p_ids: Vec<u16> = Vec::new();

    // Get the IDs of each platform from the ScreenScraper list
    for platform in &query.platform_ids {
        if let Some(id) = screenscraper_platform_id(*platform) {
            p_ids.push(id);
        } else {
            log::warn!(
                "ScreenScraper: no support for platform {}",
                get_platform_name(*platform)
            );
            // Add the scrape request without a platform/system ID
            let request = ScreenScraperRequest::new_list_request(requests, results, &path, query)
                .manual(query.is_manual_scrape);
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
        let request = ScreenScraperRequest::new_list_request(requests, results, &path, query)
            .manual(query.is_manual_scrape);
        requests.borrow_mut().push_back(Box::new(request));
    }
}

/// The name searched for and the ROM part of the URL, computed on the hash
/// thread.
type RomSearch = (String, RomQuery);

/// Batocera's ROM hashing at the start of a ScreenScraper search
/// (`generateRequests` hashed on the caller's thread; Batocera's manual
/// search moved it to a thread, its background scraper ran it on its
/// worker): a request that hashes the ROM on a thread of its own, then
/// queues the platform requests with the MD5 and the size.
///
/// Cost: one short-lived thread per search by file name, reading the ROM
/// (up to 128 MiB) unless its MD5 is cached (ROMs over 1 MiB).
pub struct ScreenScraperRomRequest {
    base: AsyncHandleBase,
    receiver: Option<Receiver<RomSearch>>,
    query: ScraperQuery,
    requests: WeakScraperRequestQueue,
    results: ScraperResults,
    rom_md5: RomMd5,
}

/// What the hash thread computes: the name searched (a directory game is
/// searched by its display name, Batocera) and the ROM query.
fn rom_search(query: &ScraperQuery) -> RomSearch {
    if file_system_util::is_directory(&query.path) {
        // a directory is not hashed (Batocera's hash of it fails)
        let rom = RomQuery {
            query: "&romtaille=0".to_owned(),
            computed_md5: None,
        };
        return (query.display_name.clone(), rom);
    }
    let rom = hasher::screen_scraper_rom_query(&query.rom, |path| {
        multi_disk::get_content_files(path).into_iter().next()
    });
    (query.file_name.clone(), rom)
}

impl ScreenScraperRomRequest {
    fn new(
        query: &ScraperQuery,
        requests: &ScraperRequestQueue,
        results: &ScraperResults,
        rom_md5: &RomMd5,
    ) -> Self {
        let (sender, receiver) = std::sync::mpsc::channel();
        let thread_query = query.clone();
        let spawned = std::thread::Builder::new()
            .name("rom-hash".to_owned())
            .spawn(move || {
                let _ = sender.send(rom_search(&thread_query));
            });
        if let Err(e) = &spawned {
            log::error!("Game Hash failed : {e}");
        }

        let mut base = AsyncHandleBase::new();
        base.set_status(AsyncHandleStatus::InProgress);
        Self {
            base,
            receiver: spawned.is_ok().then_some(receiver),
            query: query.clone(),
            requests: Rc::downgrade(requests),
            results: results.clone(),
            rom_md5: rom_md5.clone(),
        }
    }

    /// The hash is known: queues the platform requests.
    fn complete(&mut self, search: Option<RomSearch>) {
        self.receiver = None;
        let (name, rom) = search.unwrap_or_else(|| {
            (
                self.query.file_name.clone(),
                RomQuery {
                    query: "&romtaille=0".to_owned(),
                    computed_md5: None,
                },
            )
        });
        if let Some(md5) = rom.computed_md5 {
            *self.rom_md5.borrow_mut() = Some(md5);
        }

        let ss_config = ScreenScraperConfig::new();
        let path = ss_config.get_game_search_url(&name) + "&romtype=rom" + &rom.query;
        if let Some(requests) = self.requests.upgrade() {
            push_platform_requests(&self.query, path, &requests, &self.results);
        }
        self.base.set_status(AsyncHandleStatus::Done);
    }
}

impl AsyncHandle for ScreenScraperRomRequest {
    fn base(&self) -> &AsyncHandleBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AsyncHandleBase {
        &mut self.base
    }

    fn update(&mut self) {
        let Some(receiver) = &self.receiver else {
            if self.base.get_status() == AsyncHandleStatus::InProgress {
                self.complete(None);
            }
            return;
        };
        match receiver.try_recv() {
            Ok(search) => self.complete(Some(search)),
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.complete(None),
        }
    }
}

impl ScraperRequest for ScreenScraperRomRequest {
    fn wait(&mut self) {
        if let Some(receiver) = &self.receiver {
            let search = receiver.recv().ok();
            self.complete(search);
        }
    }
}

/// `class ScreenScraperRequest`: the processing part of the
/// `ScraperHttpRequest` (see [`ScraperHttpRequest`]).
///
/// ES also declares a `static const ScreenScraperConfig configuration`
/// member that it never defines nor uses.
pub struct ScreenScraperRequest {
    request_queue: Option<WeakScraperRequestQueue>,
    /// The ROM's file name, for its region (Batocera's `mFileName`).
    file_name: String,
    /// A game of an arcade or Neo Geo system (Batocera's `mIsArcade`).
    is_arcade: bool,
}

/// Batocera's `getRipList(imageSource)`: the media types tried, in order,
/// for a source setting.
pub fn get_rip_list(image_source: &str) -> Vec<&str> {
    const WHEEL: [&str; 6] = [
        "wheel",
        "wheel-hd",
        "wheel-steel",
        "wheel-carbon",
        "screenmarqueesmall",
        "screenmarquee",
    ];
    match image_source {
        "ss" => vec!["ss", "sstitle"],
        "sstitle" => vec!["sstitle", "ss"],
        "mixrbv1" | "mixrbv" => vec!["mixrbv1", "mixrbv2"],
        "mixrbv2" => vec!["mixrbv2", "mixrbv1"],
        "box-2D" => vec!["box-2D", "box-3D"],
        "box-3D" => vec!["box-3D", "box-2D"],
        "wheel" => WHEEL.to_vec(),
        "wheel-hd" => {
            let mut list = WHEEL.to_vec();
            list.swap(0, 1);
            list
        }
        "marquee" => vec![
            "screenmarqueesmall",
            "screenmarquee",
            "wheel",
            "wheel-hd",
            "wheel-steel",
            "wheel-carbon",
        ],
        "video" => vec!["video-normalized", "video"],
        "" => Vec::new(),
        _ => vec![image_source],
    }
}

impl ScreenScraperRequest {
    /// ctor for a GetGameList request
    pub fn new_list_request(
        requests_write: &ScraperRequestQueue,
        results_write: &ScraperResults,
        url: &str,
        query: &ScraperQuery,
    ) -> ScraperHttpRequest<Self> {
        ScraperHttpRequest::new(
            results_write,
            url,
            Self {
                request_queue: Some(Rc::downgrade(requests_write)),
                file_name: query.file_name.clone(),
                is_arcade: query
                    .platform_ids
                    .iter()
                    .any(|p| matches!(p, Arcade | Neogeo)),
            },
        )
    }

    /// ctor for a GetGame request
    #[cfg(test)]
    pub fn new_game_request(
        results_write: &ScraperResults,
        url: &str,
        file_name: &str,
    ) -> ScraperHttpRequest<Self> {
        ScraperHttpRequest::new(
            results_write,
            url,
            Self {
                request_queue: None,
                file_name: file_name.to_owned(),
                is_arcade: false,
            },
        )
    }

    /// `isGameRequest`.
    pub fn is_game_request(&self) -> bool {
        self.request_queue.is_none()
    }

    /// `processGame`: one result per `jeu` of the answer (Batocera reads
    /// `Data/jeux/jeu` lists too).
    pub fn process_game(&self, xmldoc: &Document, out_results: &mut Vec<ScraperSearchResult>) {
        let Some(mut data) = xmldoc.child("Data") else {
            return;
        };
        if let Some(jeux) = data.child("jeux") {
            data = jeux;
        }

        for game in data.elements_named("jeu") {
            out_results.push(self.process_one_game(game));
        }
    }

    fn process_one_game(&self, game: &Element) -> ScraperSearchResult {
        let mut result = ScraperSearchResult::with_scraper("ScreenScraper");
        let ss_config = ScreenScraperConfig::new();

        // Batocera: the region from the ROM's tags and the UI language
        let rl = RegionLanguage::new(&self.file_name, &ss_config.region);
        apply_game_metadata(game, &rl, &mut result.mdl);

        // Batocera: the versions of an arcade game are told apart by what
        // the set's name has in parentheses
        if self.is_arcade {
            let stem = file_system_util::get_stem(&self.file_name);
            let full_name = mame_names::get_real_name(&stem);
            let name = result.mdl.get("name").to_owned();
            if let Some(tags) = full_name.find('(').map(|i| &full_name[i..])
                && !name.is_empty()
                && !name.contains('(')
            {
                result.mdl.set("name", format!("{name} {tags}"));
            }
        }

        // Batocera: the game's pad-to-key profile (PADTOKEY SETTINGS)
        if settings::get_bool("ScrapePadToKey")
            && let Some(p2k) = game.child("sp2kcfg")
        {
            result.p2k = p2k.text().to_owned();
        }

        // Media super-node
        let Some(media_list) = game.child("medias") else {
            return result;
        };

        // ScraperRegion applies only to medias -> searched first
        let (romlang, region) = rl.media_languages();

        let mut set_media = |key: &'static str, rip_list: &[&str]| match find_media(
            media_list, rip_list, &romlang, &region,
        ) {
            Some(art) => {
                let format = art
                    .attribute("format")
                    .map(|f| ".".to_owned() + f)
                    .unwrap_or_default();
                result.set_url(key, &ensure_url(art.text()), &format);
            }
            None => log::debug!("Failed to find media XML node for {key}"),
        };

        let image_source = settings::get_string("ScrapperImageSrc");
        set_media("image", &get_rip_list(&image_source));

        let thumb_source = settings::get_string("ScrapperThumbSrc");
        if !thumb_source.is_empty() && thumb_source != image_source {
            set_media("thumbnail", &get_rip_list(&thumb_source));
        }

        let logo_source = settings::get_string("ScrapperLogoSrc");
        if !logo_source.is_empty() {
            set_media("marquee", &get_rip_list(&logo_source));
        }

        let switches: [(&str, &'static str, &str); 7] = [
            ("ScrapeVideos", "video", "video"),
            ("ScrapeFanart", "fanart", "fanart"),
            ("ScrapeBoxBack", "boxback", "box-2D-back"),
            ("ScrapeManual", "manual", "manuel"),
            ("ScrapeMap", "map", "maps"),
            ("ScrapeTitleShot", "titleshot", "sstitle"),
            ("ScrapeBezel", "bezel", "bezel-16-9"),
        ];
        for (setting, key, source) in switches {
            if settings::get_bool(setting) {
                set_media(key, &get_rip_list(source));
            }
        }

        // Ask for the same image, but with a smaller size, for the thumbnail
        // displayed during scraping (the box when there is one)
        let preview = result
            .media_url("thumbnail")
            .or_else(|| result.media_url("image"))
            .map(|(url, _)| url.to_owned());
        if let Some(preview) = preview {
            result.thumbnail_url = preview + "&maxheight=250";
        }

        result
    }

    /// `processList`. Currently not used in this module.
    #[cfg(test)]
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

            let request = ScreenScraperRequest::new_game_request(results, &path, &self.file_name);
            queue.borrow_mut().push_back(Box::new(request));
        }
    }
}

impl ScraperHttpProcess for ScreenScraperRequest {
    /// `ScreenScraperRequest::process`.
    ///
    /// Batocera: an HTML page is an error (its text); an answer that is not
    /// XML is no result (ScreenScraper reports its errors with HTTP
    /// statuses, see `ScraperHttpRequest`).
    fn process(&mut self, handle: &mut AsyncHandleBase, content: &[u8], results: &ScraperResults) {
        if content.is_empty() {
            return;
        }

        if content.starts_with(b"<html") {
            handle.set_error(&remove_html_tags(&String::from_utf8_lossy(content)));
            return;
        }

        let doc = match load_string(content) {
            Ok(doc) => doc,
            Err(description) => {
                // Don't consider it an error -> Request is a success. Simply : Game is not found
                log::warn!("ScreenScraperRequest - Error parsing XML.\n{description}");
                return;
            }
        };

        self.process_game(&doc, &mut results.borrow_mut());
    }
}

/// Batocera's `ScreenScraperScraper::getThreadCount`: how many games the
/// user's account may scrape at once (`<maxthreads>`, asked with the
/// non-blocking `ThreadCountRequest` of `screen_scraper_extensions`, which
/// the calling worker thread waits for); one without an account
/// (MiSTerStation: Batocera asks the server for the developer account
/// too) or when the answer says nothing.
pub fn get_thread_count() -> Result<usize, String> {
    if user_account().is_none() {
        return Ok(1);
    }

    let mut req = ThreadCountRequest::new(&ScreenScraperConfig::new());
    while req.status() == AsyncHandleStatus::InProgress {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    match req.get_thread_count() {
        count if count > 0 => Ok(count as usize),
        count if count < 0 => Err(req.get_status_string()),
        _ => Ok(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::scrapers::scraper::start_scraper_search;
    use crate::app::scrapers::scraper::test_util::{
        TestRoute, TestServer, finish, game, game_in, home, params,
    };
    use crate::app::scrapers::screen_scraper_extensions::process_user_info;
    use crate::core::async_handle::{AsyncHandle, AsyncHandleStatus};
    use crate::core::utils::string_util;

    fn devid() -> String {
        String::from_utf8(string_util::scramble_bytes(API_DEV_U, API_DEV_KEY)).unwrap()
    }

    fn devpassword() -> String {
        String::from_utf8(string_util::scramble_bytes(API_DEV_P, API_DEV_KEY)).unwrap()
    }

    fn base() -> String {
        format!(
            "/api2/jeuInfos.php?devid={}&devpassword={}&softname=Emulationstation%202.12.0rp-dev&output=xml",
            devid(),
            devpassword()
        )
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
      <genre id="7" langue="en" principale="1">Platform</genre>
    </genres>
    <medias>
      <media type="ss" region="wor" format="png">https://www.screenscraper.fr/ss.png</media>
      <media type="box-2D" region="jp" format="png">https://www.screenscraper.fr/box-jp.png</media>
      <media type="box-2D" region="us" format="jpg">https://www.screenscraper.fr/api2/mediaJeu.php?softname=Emulationstation 2.12.0rp-dev&amp;gameid=3&amp;media=box-2D(us)</media>
      <media type="wheel-hd" region="eu" format="png">#screenscraperserveur#wheel-hd.png</media>
      <media type="video" region="" format="mp4">https://www.screenscraper.fr/video.mp4</media>
      <media type="video-normalized" format="mp4">https://www.screenscraper.fr/video-n.mp4</media>
      <media type="fanart" format="jpg">https://www.screenscraper.fr/fanart.jpg</media>
      <media type="manuel" region="eu" format="pdf">https://www.screenscraper.fr/manual.pdf</media>
      <media type="manuel" region="us" format="pdf">https://www.screenscraper.fr/manual-us.pdf</media>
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
        search_path(
            server,
            name_override,
            platforms,
            "/roms/megadrive/Sonic (USA, Europe).md",
        )
    }

    fn search_path(
        server: &TestServer,
        name_override: &str,
        platforms: &[PlatformId],
        path: &str,
    ) -> Box<ScraperSearchHandle> {
        test_api_url::set(Some(format!("{}/api2", server.base)));
        settings::set_string("Scraper", "ScreenScraper");
        let (system, game) = game("megadrive", platforms, path);
        let mut handle = start_scraper_search(&params(&system, &game, name_override));
        finish(handle.as_mut());
        handle
    }

    fn done() {
        test_api_url::set(None);
        settings::set_string("Scraper", "TheGamesDB");
    }

    #[test]
    fn request_urls() {
        let _home = home();
        let base = base();
        let recherche = base.replace("jeuInfos.php", "jeuRecherche.php");
        let rom = "&romtype=rom&romtaille=0";
        assert!(devid().bytes().all(|c| c.is_ascii_alphanumeric()));
        assert!(devpassword().bytes().all(|c| c.is_ascii_alphanumeric()));

        // the file name (not the clean name), the ROM's size; platforms
        // sorted, deduplicated; Batocera: the first platform with results
        // ends the search
        let server = TestServer::start(vec![("/api2/jeuInfos.php".to_owned(), SONIC.into())]);
        let handle = search(
            &server,
            "",
            &[
                PlatformId::SegaMegaDrive,
                PlatformId::SegaGenesis,
                PlatformId::Sega32x,
            ],
        );
        assert_eq!(handle.get_results().len(), 1);
        assert_eq!(
            server.requests(),
            vec![format!(
                "{base}&romnom=Sonic%20%28USA%2C%20Europe%29.md{rom}&systemeid=1"
            )]
        );
        // a missing ROM has no hash
        assert_eq!(handle.take_rom_md5(), None);
        drop(handle);

        // nothing found: every platform is tried
        let server = TestServer::start(vec![]);
        let handle = search(
            &server,
            "",
            &[
                PlatformId::SegaMegaDrive,
                PlatformId::SegaGenesis,
                PlatformId::Sega32x,
            ],
        );
        assert!(handle.get_results().is_empty());
        assert_eq!(
            server.requests(),
            vec![
                format!("{base}&romnom=Sonic%20%28USA%2C%20Europe%29.md{rom}&systemeid=1"),
                // ES quirk: the ids accumulate
                format!(
                    "{base}&romnom=Sonic%20%28USA%2C%20Europe%29.md{rom}&systemeid=1&systemeid=19"
                ),
            ]
        );

        // unsupported platforms: one request without id each; Batocera: a
        // name override is searched with jeuRecherche, without ROM
        let server = TestServer::start(vec![]);
        let handle = search(
            &server,
            "Sonic 2",
            &[
                PlatformId::Daphne,
                PlatformId::Playstation4,
                PlatformId::SegaCd,
            ],
        );
        assert!(handle.get_results().is_empty());
        let mut requests = server.requests();
        requests.sort();
        assert_eq!(
            requests,
            vec![
                format!("{recherche}&recherche=Sonic%202"),
                format!("{recherche}&recherche=Sonic%202"),
                format!("{recherche}&recherche=Sonic%202&systemeid=20"),
            ]
        );

        // no platform: no request
        let server = TestServer::start(vec![]);
        let handle = search(&server, "", &[]);
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        assert!(handle.get_results().is_empty());
        assert!(server.requests().is_empty());

        // the user's account
        settings::set_string("ScreenScraperUser", "me & you");
        settings::set_string("ScreenScraperPass", "secret");
        let server = TestServer::start(vec![]);
        search(&server, "Sonic", &[PlatformId::SegaMegaDrive]);
        assert_eq!(
            server.requests(),
            vec![format!(
                "{recherche}&recherche=Sonic&ssid=me%20%26%20you&sspassword=secret&systemeid=1"
            )]
        );
        // only with both
        settings::set_string("ScreenScraperPass", "");
        assert_eq!(user_account(), None);
        done();
    }

    #[test]
    fn the_rom_hash_and_size_are_sent() {
        let _home = home();
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("Sonic.md");
        std::fs::write(&rom, b"SEGA GENESIS").unwrap();
        let server = TestServer::start(vec![]);
        let handle = search_path(
            &server,
            "",
            &[PlatformId::SegaMegaDrive],
            rom.to_str().unwrap(),
        );
        let md5 = hasher::get_md5(rom.to_str().unwrap(), true);
        assert_eq!(md5.len(), 32);
        assert_eq!(
            server.requests(),
            vec![format!(
                "{}&romnom=Sonic.md&romtype=rom&md5={}&romtaille=12&systemeid=1",
                base(),
                md5.to_uppercase()
            )]
        );
        assert_eq!(handle.take_rom_md5(), Some(md5));

        // a directory game is searched by its display name
        let folder = dir.path().join("Sonic CD");
        std::fs::create_dir(&folder).unwrap();
        let server = TestServer::start(vec![]);
        search_path(
            &server,
            "",
            &[PlatformId::SegaMegaDrive],
            folder.to_str().unwrap(),
        );
        let requests = server.requests();
        assert!(
            requests[0].contains("&romnom=Sonic%20CD&romtype=rom&romtaille="),
            "{requests:?}"
        );
        done();
    }

    /// A name typed by the user: `_` and `-` read as spaces, searched with
    /// `jeuRecherche.php`, and the ROM is not hashed.
    #[test]
    fn a_typed_name_is_searched_without_hashing_the_rom() {
        let _home = home();
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("x.md");
        std::fs::write(&rom, b"SEGA").unwrap();
        let server = TestServer::start(vec![]);
        let handle = search_path(
            &server,
            "Sonic_the-Hedgehog",
            &[PlatformId::SegaGenesis],
            rom.to_str().unwrap(),
        );
        assert_eq!(
            server.requests(),
            vec![format!(
                "{}&recherche=Sonic%20the%20Hedgehog&systemeid=1",
                base().replace("jeuInfos.php", "jeuRecherche.php")
            )]
        );
        assert_eq!(handle.take_rom_md5(), None);
        done();
    }

    /// `id:` and a number typed as the name: that game, in one request;
    /// anything else is a name.
    #[test]
    fn a_typed_game_number_is_looked_up() {
        let _home = home();
        let run = |name: &str, platforms: &[PlatformId]| {
            let server = TestServer::start(vec![]);
            search(&server, name, platforms);
            server.requests()
        };
        for name in ["id:114416", " ID: 114416 "] {
            assert_eq!(
                run(name, &[PlatformId::Commodore64]),
                [format!("{}&gameid=114416&systemeid=66", base())],
                "{name:?}"
            );
        }
        // an arcade game: MAME's number, one request for several platforms
        assert_eq!(
            run("id:40160", &[PlatformId::Arcade, PlatformId::Neogeo]),
            [format!("{}&gameid=40160&systemeid=75", base())]
        );
        for name in [
            "id:",
            "id:0",
            "id:+5",
            "id:12a",
            "id:99999999999",
            "Id Software",
        ] {
            let requests = run(name, &[PlatformId::Commodore64]);
            assert!(
                requests.len() == 1 && requests[0].contains("/jeuRecherche.php?"),
                "{name}: {requests:?}"
            );
        }
        done();
    }

    fn parse(xml: &str) -> Vec<ScraperSearchResult> {
        let doc = load_string(xml.as_bytes()).unwrap();
        let mut results = Vec::new();
        ScreenScraperRequest {
            request_queue: None,
            file_name: "Sonic (USA, Europe).md".to_owned(),
            is_arcade: false,
        }
        .process_game(&doc, &mut results);
        results
    }

    /// PADTOKEY SETTINGS: the game's `sp2kcfg` is the result's pad-to-key
    /// profile, unless the switch is off.
    #[test]
    fn pad_to_key_profiles_are_taken() {
        let _home = home();
        let xml = r#"<Data><jeu id="5"><noms><nom region="wor">Doom</nom></noms>
            <sp2kcfg>0:start = KEY_ENTER</sp2kcfg></jeu></Data>"#;
        assert_eq!(parse(xml)[0].p2k, "0:start = KEY_ENTER");
        assert_eq!(parse(SONIC)[0].p2k, "");
        settings::set_bool("ScrapePadToKey", false);
        assert_eq!(parse(xml)[0].p2k, "");
        settings::set_bool("ScrapePadToKey", true);

        crate::core::installation::set_batocera_for_test(true);
        let on_batocera = SCRAPER.is_media_supported(ScraperMediaSource::PadToKey);
        crate::core::installation::set_batocera_for_test(false);
        assert!(on_batocera);
    }

    /// Batocera: the versions of an arcade game are told apart by what
    /// MAME's name has in parentheses.
    #[test]
    fn arcade_names_keep_the_version() {
        let _home = home();
        let name_of = |file: &str, name: &str, is_arcade: bool| {
            let xml = format!(
                r#"<Data><jeu id="5"><noms><nom region="wor">{name}</nom></noms></jeu></Data>"#
            );
            let doc = load_string(xml.as_bytes()).unwrap();
            let mut results = Vec::new();
            ScreenScraperRequest {
                request_queue: None,
                file_name: file.to_owned(),
                is_arcade,
            }
            .process_game(&doc, &mut results);
            results[0].mdl.get("name").to_owned()
        };
        let full = mame_names::get_real_name("10yardj");
        let tags = &full[full.find('(').unwrap()..];
        assert_eq!(
            name_of("10yardj.zip", "10-Yard Fight", true),
            format!("10-Yard Fight {tags}")
        );
        assert_eq!(name_of("10yardj.zip", "10-Yard (x)", true), "10-Yard (x)");
        assert_eq!(
            name_of("10yardj.zip", "10-Yard Fight", false),
            "10-Yard Fight"
        );
        assert_eq!(name_of("unknown.zip", "Some Game", true), "Some Game");
    }

    #[test]
    fn response_parsing() {
        let _home = home();
        settings::set_string("ScrapperImageSrc", "box-2D");
        settings::set_string("ScrapperThumbSrc", "");
        settings::set_string("ScrapperLogoSrc", "");
        let results = parse(SONIC);
        assert_eq!(results.len(), 1);
        let r = &results[0];
        assert_eq!(r.scraper, "ScreenScraper");
        assert_eq!(r.mdl.get("id"), "3");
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
        assert!(r.urls.is_empty());

        // Batocera: -1 is no rating
        settings::set_bool("ScrapeRatings", false);
        assert_eq!(parse(SONIC)[0].mdl.get("rating"), "-1");
        settings::set_bool("ScrapeRatings", true);

        // fallbacks: region order, year only, missing fields
        let r = &parse(MINIMAL)[0];
        assert_eq!(r.mdl.get("name"), "Euro Name");
        assert_eq!(r.mdl.get("desc"), "");
        // Batocera: no principal genre, none set
        assert_eq!(r.mdl.get("genre"), "unknown");
        assert_eq!(r.mdl.get("releasedate"), "19940101T000000");
        assert_eq!(r.mdl.get("developer"), "unknown");
        assert_eq!(r.mdl.get("publisher"), "unknown");
        // ES quirk: no players element gives an empty value
        assert_eq!(r.mdl.get("players"), "");
        assert_eq!(r.mdl.get("rating"), "-1");
        assert_eq!(r.image_url, "https://x/box%20eu.png");
        assert_eq!(r.image_type, "");

        // Batocera's rip list: no 2D box, the 3D one
        let r = &parse(&MINIMAL.replace("box-2D", "wheel"))[0];
        assert_eq!(r.image_url, "https://x/3d.png");
        // no media of the type
        let r = &parse(&MINIMAL.replace("box-", "wheel-"))[0];
        assert!(r.image_url.is_empty() && r.thumbnail_url.is_empty());
        assert!(!r.has_media());

        // no game
        assert!(parse("<Data><header/></Data>").is_empty());
        assert!(parse("<Other><jeu/></Other>").is_empty());
        // a list of games
        assert_eq!(
            parse("<Data><jeux><jeu id='1'/><jeu id='2'/></jeux></Data>").len(),
            2
        );
    }

    #[test]
    fn media_follow_the_scraper_settings() {
        let _home = home();
        // Batocera's defaults: screenshot, 2D box, wheel
        let r = &parse(SONIC)[0];
        assert_eq!(r.image_url, "https://www.screenscraper.fr/ss.png");
        assert_eq!(r.image_type, ".png");
        assert_eq!(
            r.media_url("thumbnail").unwrap().0,
            "https://www.screenscraper.fr/api2/mediaJeu.php?softname=Emulationstation%202.12.0rp-dev&gameid=3&media=box-2D(us)"
        );
        // the wheel is missing: the HD wheel, the server placeholder replaced
        assert_eq!(
            r.media_url("marquee"),
            Some(("https://www.screenscraper.fr/wheel-hd.png", ".png"))
        );
        // the preview is the box
        assert!(r.thumbnail_url.contains("media=box-2D(us)&maxheight=250"));
        assert_eq!(r.media_url("video"), None);

        settings::set_bool("ScrapeVideos", true);
        settings::set_bool("ScrapeFanart", true);
        settings::set_bool("ScrapeManual", true);
        settings::set_bool("ScrapeMap", true);
        let r = &parse(SONIC)[0];
        // the normalized video first
        assert_eq!(
            r.media_url("video"),
            Some(("https://www.screenscraper.fr/video-n.mp4", ".mp4"))
        );
        // no region attribute matches the empty region
        assert_eq!(
            r.media_url("fanart"),
            Some(("https://www.screenscraper.fr/fanart.jpg", ".jpg"))
        );
        // the US manual before the European one
        assert_eq!(
            r.media_url("manual"),
            Some(("https://www.screenscraper.fr/manual-us.pdf", ".pdf"))
        );
        assert_eq!(r.media_url("map"), None);
        assert!(r.has_media());

        // PREFERRED REGION
        settings::set_string("ScraperRegion", "eu");
        let r = &parse(SONIC)[0];
        assert_eq!(
            r.media_url("manual"),
            Some(("https://www.screenscraper.fr/manual.pdf", ".pdf"))
        );

        // no image source, the box source equal to the image source
        settings::set_string("ScrapperImageSrc", "");
        settings::set_string("ScrapperLogoSrc", "");
        let r = &parse(SONIC)[0];
        assert!(r.image_url.is_empty());
        assert!(r.media_url("marquee").is_none());
        settings::set_string("ScrapperImageSrc", "box-2D");
        let r = &parse(SONIC)[0];
        assert!(r.media_url("thumbnail").is_none());
    }

    #[test]
    fn rip_lists() {
        assert_eq!(get_rip_list("ss"), ["ss", "sstitle"]);
        assert_eq!(get_rip_list("mixrbv"), ["mixrbv1", "mixrbv2"]);
        assert_eq!(get_rip_list("box-3D"), ["box-3D", "box-2D"]);
        assert_eq!(get_rip_list("wheel-hd")[..2], ["wheel-hd", "wheel"]);
        assert_eq!(get_rip_list("marquee")[0], "screenmarqueesmall");
        assert_eq!(get_rip_list("video"), ["video-normalized", "video"]);
        assert_eq!(get_rip_list("fanart"), ["fanart"]);
        assert!(get_rip_list("").is_empty());
        assert_eq!(
            ensure_url("#screenscraperserveur#a b.png"),
            "https://www.screenscraper.fr/a%20b.png"
        );
    }

    #[test]
    fn not_found_is_no_result_and_the_next_platform_is_tried() {
        let _home = home();
        // only the second platform's request finds the game, the first one
        // gets the test server's 404
        let server = TestServer::start(vec![(
            format!(
                "{}&romnom=Sonic%20%28USA%2C%20Europe%29.md&romtype=rom&romtaille=0&systemeid=1&systemeid=19",
                base()
            ),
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
        done();
    }

    #[test]
    fn response_errors() {
        let _home = home();
        // Batocera: a plain text answer is no result
        let server = TestServer::start(vec![(
            "/api2/jeuInfos.php".to_owned(),
            "Erreur : Rom/Iso/Dossier non trouvée !".into(),
        )]);
        let handle = search(&server, "", &[PlatformId::SegaMegaDrive]);
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        assert!(handle.get_results().is_empty());

        // an HTML page is an error, its text the message
        let server = TestServer::start(vec![(
            "/api2/jeuInfos.php".to_owned(),
            "<html><body>Site closed<br>for maintenance</body></html>".into(),
        )]);
        let handle = search(&server, "", &[PlatformId::SegaMegaDrive]);
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Error);
        assert_eq!(handle.get_status_string(), "Site closed\nfor maintenance");

        // HTTP errors (quota, credentials...) are errors with their status
        let server = TestServer::start_with(vec![
            TestRoute::ok(
                "/api2/jeuInfos.php",
                "Erreur de login : Vérifier vos identifiants !",
            )
            .status(403),
        ]);
        let handle = search(&server, "", &[PlatformId::SegaMegaDrive]);
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Error);
        assert_eq!(handle.error_code(), Some(403));
        assert_eq!(
            handle.get_status_string(),
            "Erreur de login : Vérifier vos identifiants !"
        );
        done();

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
    fn too_many_requests_are_retried_after_the_delay_asked() {
        let _home = home();
        let server = TestServer::start_with(vec![
            TestRoute::ok("/api2/jeu", "")
                .status(429)
                .header("Retry-After", "0")
                .times(1),
            TestRoute::ok("/api2/jeu", SONIC),
        ]);
        let handle = search(&server, "Sonic", &[PlatformId::SegaMegaDrive]);
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        assert_eq!(handle.get_results().len(), 1);
        assert_eq!(server.requests().len(), 2);

        // with Retry-After, retried up to 4 times (upstream e0048caf:
        // Batocera retried once): then no result
        let server = TestServer::start_with(vec![
            TestRoute::ok("/api2/jeu", "")
                .status(429)
                .header("Retry-After", "0"),
        ]);
        let handle = search(&server, "Sonic", &[PlatformId::SegaMegaDrive]);
        assert_eq!(handle.base().get_status(), AsyncHandleStatus::Done);
        assert!(handle.get_results().is_empty());
        assert_eq!(server.requests().len(), 5);
        done();
    }

    #[test]
    fn thread_count_from_the_users_account() {
        let _home = home();
        let server = TestServer::start_with(vec![
            TestRoute::ok(
                "/api2/ssuserInfos.php",
                "<Data><ssuser><id>me</id><maxthreads>4</maxthreads></ssuser></Data>",
            )
            .times(1),
            TestRoute::ok("/api2/ssuserInfos.php", "<Data><ssuser/></Data>").times(1),
            TestRoute::ok("/api2/ssuserInfos.php", "Erreur de login<br>Vérifiez").status(403),
        ]);
        test_api_url::set(Some(format!("{}/api2", server.base)));
        // anonymous: one, without asking
        assert_eq!(get_thread_count(), Ok(1));
        assert!(server.requests().is_empty());

        settings::set_string("ScreenScraperUser", "me");
        settings::set_string("ScreenScraperPass", "pw");
        assert_eq!(get_thread_count(), Ok(4));
        assert_eq!(
            server.requests()[0],
            format!(
                "/api2/ssuserInfos.php?devid={}&devpassword={}&softname=Emulationstation%202.12.0rp-dev&output=xml&ssid=me&sspassword=pw",
                devid(),
                devpassword()
            )
        );
        assert_eq!(get_thread_count(), Ok(1));
        assert_eq!(
            get_thread_count(),
            Err("Erreur de login\r\nVérifiez".to_owned())
        );
        done();

        let doc =
            load_string(b"<Data><ssuser><id>x</id><maxthreads>2</maxthreads></ssuser></Data>")
                .unwrap();
        assert_eq!(process_user_info(&doc).max_threads, 2);
    }

    #[test]
    fn list_requests() {
        let _home = home();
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
            file_name: String::new(),
            is_arcade: false,
        };
        assert!(!list.is_game_request());
        list.process_list(&doc, handle.results());
        assert_eq!(handle.request_queue().borrow().len(), MAX_SCRAPER_RESULTS);
        test_api_url::set(None);
    }

    #[test]
    fn engine() {
        let _home = home();
        let (both, _) = game_in("x", &[PlatformId::Daphne, PlatformId::SegaCd], "/r", "/r/a");
        let (daphne, _) = game_in("y", &[PlatformId::Daphne], "/r", "/r/a");
        assert!(SCRAPER.is_supported_platform(&both));
        assert!(!SCRAPER.is_supported_platform(&daphne));
        assert!(SCRAPER.is_media_supported(ScraperMediaSource::Video));
        // the pad-to-key profiles only on a Batocera installation
        assert!(!SCRAPER.is_media_supported(ScraperMediaSource::PadToKey));
        // what the settings ask for (Batocera's defaults: image, box, logo)
        assert_eq!(SCRAPER.wanted_media(), ["image", "thumbnail", "marquee"]);
        settings::set_bool("ScrapeVideos", true);
        assert_eq!(
            SCRAPER.wanted_media(),
            ["image", "thumbnail", "marquee", "video"]
        );
        let (_s, g) = game_in("md", &[PlatformId::SegaMegaDrive], "/roms", "/roms/a.md");
        drop(g);
    }

    #[test]
    fn helpers() {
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

        let _lock = crate::core::test_lock::lock();
        assert_eq!(SCREENSCRAPER_PLATFORMID_MAP.len(), 98);
        assert_eq!(screenscraper_platform_id(Zmachine), Some(21));
        // the Windows platforms, apart from DOS's 135
        assert_eq!(screenscraper_platform_id(Windows), Some(138));
        assert_eq!(screenscraper_platform_id(Windows3x), Some(136));
        assert_eq!(screenscraper_platform_id(Pc), Some(135));
        assert_eq!(screenscraper_platform_id(Playstation4), None);
        // MiSTerStation's platforms ScreenScraper has (both maps)
        assert_eq!(screenscraper_platform_id(SordM5), Some(323));
        assert_eq!(screenscraper_platform_id(PocketChallengeV2), Some(237));
        assert_eq!(screenscraper_platform_id(SgiIndy), None);
    }

    /// On a Batocera installation, Batocera 43.1's map: its Amiga CD32,
    /// Amiga CDTV, EasyRPG, GX4000, MSX2 and SuperGrafx systems are
    /// scrapable (59 SYSTEMS INCLUDED instead of 53).
    #[test]
    fn batocera_installations_use_batocera_s_platform_map() {
        let _lock = crate::core::test_lock::lock();
        crate::core::installation::set_batocera_for_test(true);
        let ids: Vec<_> = [
            Amigacd32, Amigacdtv, Easyrpg, Gx4000, Msx2, Supergrafx, Zmachine, AtariXe, Windows,
            Windows3x,
        ]
        .into_iter()
        .map(screenscraper_platform_id)
        .collect();
        crate::core::installation::set_batocera_for_test(false);
        assert_eq!(
            ids,
            [
                Some(130),
                Some(129),
                Some(231),
                Some(87),
                Some(116),
                Some(105),
                None,
                None,
                Some(138),
                Some(136)
            ]
        );
        assert_eq!(BATOCERA_SCREENSCRAPER_PLATFORMID_MAP.len(), 166);
        assert_eq!(screenscraper_platform_id(Amigacd32), None);
    }

    /// On a MiSTer, Batocera's map: the systems ES's map lacks (Gamate,
    /// SuperGrafx, Atom, FM-7, N-Gage...) are searched with their system
    /// id; the MiSTer machines' ids and the Atari XE stay, the Z-machine's
    /// wrong 21 goes.
    #[test]
    fn mister_uses_batocera_s_platform_map() {
        let _lock = crate::core::test_lock::lock();
        let on_mister = |platforms: &mut dyn Iterator<Item = PlatformId>| -> Vec<Option<u16>> {
            crate::app::mister::framebuffer::set_test_is_mister(Some(true));
            let ids = platforms.map(screenscraper_platform_id).collect();
            crate::app::mister::framebuffer::set_test_is_mister(None);
            ids
        };
        let ids = on_mister(
            &mut [
                Gamate,
                Supergrafx,
                AcornAtom,
                FujitsuFm7,
                NokiaNgage,
                PhilipsCdi,
                SordM5,
                PocketChallengeV2,
                AtariXe,
                Zmachine,
                Windows,
                SegaMegaDrive,
            ]
            .into_iter(),
        );
        assert_eq!(
            ids,
            [
                Some(266),
                Some(105),
                Some(36),
                Some(97),
                Some(30),
                Some(133),
                Some(323),
                Some(237),
                Some(43),
                None,
                Some(138),
                Some(1)
            ]
        );
        // every platform of ES's map but the Z-machine keeps its id
        let ids = on_mister(&mut SCREENSCRAPER_PLATFORMID_MAP.iter().map(|(p, _)| *p));
        let changed: Vec<_> = SCREENSCRAPER_PLATFORMID_MAP
            .iter()
            .zip(ids)
            .filter(|((_, id), on)| *on != Some(*id))
            .map(|((p, _), _)| *p)
            .collect();
        assert_eq!(changed, [Zmachine]);
        // elsewhere ES's map
        assert_eq!(screenscraper_platform_id(Gamate), None);
        assert_eq!(screenscraper_platform_id(Zmachine), Some(21));
    }
}
