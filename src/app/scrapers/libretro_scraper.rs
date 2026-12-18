//! The Libretro scraper (MiSTerStation addition, Degauss parity, the
//! owner's decision of 2026-12-14): libretro's databases
//! (`libretro/libretro-database`, CC BY-SA 4.0) for the names and
//! metadata, libretro's thumbnails (`libretro-thumbnails`, box art,
//! screenshots, title screens) for the pictures. No account.
//!
//! A system's database (`rdb/<Database>.rdb`, read by `libretro_rdb`) is
//! downloaded the first time a scrape asks for it, to
//! `~/.emulationstation/scrapers/libretro/`, and read from there
//! afterwards; SCRAPER > LIBRETRO > UPDATE THE DATABASES downloads the
//! saved ones again. A local mirror (`LibretroMirror`: a folder or
//! `file://` URL holding `rdb/` and the thumbnails' `<Database>/Named_*/`
//! folders, or the address of a server laid out so) replaces both
//! sources: then nothing is downloaded.
//!
//! A game is found by its file name (the databases' names are No-Intro's
//! and Redump's, as most collections name their files), else by its
//! CRC-32 (the ROM read once, at most 64 MiB, a zip's recorded CRC, the CRC
//! without a copier header too). A manual search also lists the games
//! whose title (without tags) contains the name typed or the file's; the
//! background scraper takes only a name or CRC found (Degauss: a shortened
//! title is never matched without the user). The thumbnails' names are the
//! database's with `&`, `*`, `/`, `:`, the backquote, `<`, `>`, `?`, `\`,
//! `|` and `"` as `_` (libretro's rule).
//!
//! # Network
//!
//! Only when a scrape or UPDATE THE DATABASES asks: the database once per
//! system, then one picture request per media. Without a network the
//! search fails at once with the reason ("Couldn't resolve host name"),
//! and every other game of the system with it (the failure is kept for
//! the run); a picture that cannot be downloaded leaves the game without
//! it.
//!
//! # Cost
//!
//! Nothing until a search with this engine. Then the database of the
//! system scraped in memory until the run (or the search screen) ends: the
//! file (up to 32 MiB, most a few hundred kilobytes) parsed into its
//! records, a few times its size.

use std::collections::HashMap;

use crate::app::genres;
use crate::app::platform_id::PlatformId;
use crate::core::http_req::{HttpReq, HttpReqOptions, Status as HttpStatus, file_url_path};
use crate::core::settings;
use crate::core::utils::file_system_util;

use super::libretro_rdb::{self, Record};
use super::local_db::{
    DbCache, LocalOutcome, bare_title, exact_name, file_url, queue_search, release_date,
    rom_identity,
};
use super::scraper::{
    MAX_SCRAPER_RESULTS, PlatformCheck, Scraper, ScraperGenerate, ScraperMediaSource, ScraperQuery,
    ScraperSearchHandle, ThreadCount, always_available,
};
use super::scraper_engine::{EngineResult, MediaOptions, engine_url};

/// The engine's name.
pub const NAME: &str = "Libretro";

/// The local mirror, when set.
pub const MIRROR_SETTING: &str = "LibretroMirror";

/// The engine.
pub static SCRAPER: Scraper = Scraper {
    name: NAME,
    generate: ScraperGenerate::Query(generate),
    supported_medias: &[
        ScraperMediaSource::Screenshot,
        ScraperMediaSource::TitleShot,
        ScraperMediaSource::Box2d,
    ],
    platforms: PlatformCheck::Ids(knows_platform),
    thread_count: ThreadCount::Fixed(1),
    is_available: always_available,
};

/// libretro-database's databases.
const DATABASE_URL: &str =
    "https://raw.githubusercontent.com/libretro/libretro-database/master/rdb/";

/// libretro's thumbnails server.
const THUMBNAILS_URL: &str = "https://thumbnails.libretro.com/";

/// The largest database read (the largest, ZX Spectrum's, is 15 MB).
pub const MAX_DATABASE_SIZE: u64 = 32 * 1024 * 1024;

/// The database of a platform (libretro-database's `rdb/` names). Arcade
/// and Neo Geo are left out: their thumbnails are named after MAME's
/// descriptions, not the sets.
#[must_use]
pub fn platform_database(platform: PlatformId) -> Option<&'static str> {
    use PlatformId as P;
    Some(match platform {
        P::Threedo => "The 3DO Company - 3DO",
        P::AmstradCpc => "Amstrad - CPC",
        P::Gx4000 => "Amstrad - GX4000",
        P::Atari2600 => "Atari - 2600",
        P::Atari5200 => "Atari - 5200",
        P::Atari7800 => "Atari - 7800",
        P::Atari800 | P::AtariXe => "Atari - 8-bit Family",
        P::AtariJaguar => "Atari - Jaguar",
        P::AtariJaguarCd => "Atari - Jaguar CD",
        P::AtariLynx => "Atari - Lynx",
        P::AtariSt => "Atari - ST",
        P::Wonderswan => "Bandai - WonderSwan",
        P::WonderswanColor => "Bandai - WonderSwan Color",
        P::Colecovision => "Coleco - ColecoVision",
        P::Commodore64 => "Commodore - 64",
        P::Amiga => "Commodore - Amiga",
        P::Amigacd32 => "Commodore - CD32",
        P::Amigacdtv => "Commodore - CDTV",
        P::CommodorePet => "Commodore - PET",
        P::CommodorePlus4 => "Commodore - Plus-4",
        P::Vic20 => "Commodore - VIC-20",
        P::FairchildChannelf => "Fairchild - Channel F",
        P::Vectrex => "GCE - Vectrex",
        P::VideopacOdyssey2 => "Magnavox - Odyssey2",
        P::Intellivision => "Mattel - Intellivision",
        P::Msx => "Microsoft - MSX",
        P::Msx2 => "Microsoft - MSX2",
        P::Turbografx16 => "NEC - PC Engine - TurboGrafx 16",
        P::TurbografxCd => "NEC - PC Engine CD - TurboGrafx-CD",
        P::Supergrafx => "NEC - PC Engine SuperGrafx",
        P::NecPc8801 => "NEC - PC-88",
        P::NecPc9801 => "NEC - PC-98",
        P::NecPcfx => "NEC - PC-FX",
        P::FamicomDiskSystem => "Nintendo - Family Computer Disk System",
        P::GameBoyAdvance => "Nintendo - Game Boy Advance",
        P::GameBoyColor => "Nintendo - Game Boy Color",
        P::GameBoy | P::SuperGameBoy => "Nintendo - Game Boy",
        P::NintendoGamecube => "Nintendo - GameCube",
        P::Nintendo3ds => "Nintendo - Nintendo 3DS",
        P::Nintendo64 => "Nintendo - Nintendo 64",
        P::Nintendo64DiskDrive => "Nintendo - Nintendo 64DD",
        P::NintendoDs => "Nintendo - Nintendo DS",
        P::NintendoEntertainmentSystem => "Nintendo - Nintendo Entertainment System",
        P::NintendoPokemonMini => "Nintendo - Pokemon Mini",
        P::Satellaview => "Nintendo - Satellaview",
        P::Sufamiturbo => "Nintendo - Sufami Turbo",
        P::SuperNintendo => "Nintendo - Super Nintendo Entertainment System",
        P::NintendoVirtualBoy => "Nintendo - Virtual Boy",
        P::NintendoWii => "Nintendo - Wii",
        P::PhilipsCdi => "Philips - CD-i",
        P::NeogeoCd => "SNK - Neo Geo CD",
        P::NeogeoPocket => "SNK - Neo Geo Pocket",
        P::NeogeoPocketColor => "SNK - Neo Geo Pocket Color",
        P::Sega32x => "Sega - 32X",
        P::SegaDreamcast => "Sega - Dreamcast",
        P::SegaGameGear => "Sega - Game Gear",
        P::SegaMasterSystem => "Sega - Master System - Mark III",
        P::SegaGenesis | P::SegaMegaDrive => "Sega - Mega Drive - Genesis",
        P::SegaCd => "Sega - Mega-CD - Sega CD",
        P::SegaPico => "Sega - PICO",
        P::SegaSg1000 => "Sega - SG-1000",
        P::SegaSaturn => "Sega - Saturn",
        P::ZxSpectrum => "Sinclair - ZX Spectrum",
        P::Zx81Sinclar => "Sinclair - ZX 81",
        P::Playstation => "Sony - PlayStation",
        P::Playstation2 => "Sony - PlayStation 2",
        P::PlaystationPortable => "Sony - PlayStation Portable",
        P::WataraSupervision => "Watara - Supervision",
        _ => return None,
    })
}

fn knows_platform(platform: PlatformId) -> bool {
    platform_database(platform).is_some()
}

// Sources ----------------------------------------------------------------------

/// Where the databases and thumbnails come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A server (libretro's, or a mirror): the databases under
    /// `databases`, saved in `cache`; the thumbnails under `thumbnails`.
    Remote {
        databases: String,
        thumbnails: String,
        cache: String,
    },
    /// A local folder: nothing downloaded.
    Folder(String),
}

/// The folder the downloaded databases are saved in.
#[must_use]
pub fn cache_dir() -> String {
    format!("{}/scrapers/libretro", crate::core::paths::user_es())
}

/// The address of one of libretro's servers; in tests, the test server's
/// (`engine_url`), or an address nothing listens on: no test reaches the
/// network.
fn libretro_url(url: &str) -> String {
    #[cfg(test)]
    if super::scraper_engine::test_server::base().is_none() {
        return "http://127.0.0.1:1/".to_owned();
    }
    engine_url(url)
}

/// The source the settings name (read on the thread starting the search:
/// the tests' server address is that thread's).
#[must_use]
pub fn source() -> Source {
    let mirror = settings::get_string(MIRROR_SETTING);
    let mirror = mirror.trim();
    if mirror.is_empty() {
        return Source::Remote {
            databases: libretro_url(DATABASE_URL),
            thumbnails: libretro_url(THUMBNAILS_URL),
            cache: cache_dir(),
        };
    }
    if let Some(path) = file_url_path(mirror) {
        return Source::Folder(path.trim_end_matches('/').to_owned());
    }
    if mirror.contains("://") {
        let mut base = mirror.to_owned();
        if !base.ends_with('/') {
            base.push('/');
        }
        return Source::Remote {
            databases: format!("{base}rdb/"),
            thumbnails: base,
            cache: cache_dir(),
        };
    }
    Source::Folder(mirror.trim_end_matches('/').to_owned())
}

impl Source {
    /// Where the database `name` is downloaded from, and saved to (`None`:
    /// a local folder).
    fn database_download(&self, name: &str) -> Option<(String, String)> {
        let file = format!("{name}.rdb");
        match self {
            Self::Remote {
                databases, cache, ..
            } => Some((
                format!("{databases}{}", HttpReq::url_encode(&file)),
                format!("{cache}/{file}"),
            )),
            Self::Folder(_) => None,
        }
    }

    /// The URL of a thumbnail (`kind`: `Named_Boxarts`...).
    fn thumbnail(&self, database: &str, kind: &str, game: &str) -> String {
        let file = thumbnail_name(game) + ".png";
        match self {
            Self::Remote { thumbnails, .. } => format!(
                "{thumbnails}{}/{kind}/{}",
                HttpReq::url_encode(database),
                HttpReq::url_encode(&file)
            ),
            Self::Folder(dir) => {
                // a clone of libretro-thumbnails' repositories names the
                // folders with `_` for the spaces
                let spaced = format!("{dir}/{database}");
                let folder = if file_system_util::is_directory(&spaced) {
                    spaced
                } else {
                    format!("{dir}/{}", database.replace(' ', "_"))
                };
                file_url(&format!("{folder}/{kind}/{file}"))
            }
        }
    }
}

/// libretro's thumbnail name of a game: `&`, `*`, `/`, `:`, the backquote,
/// `<`, `>`, `?`, `\`, `|` and `"` are `_`.
#[must_use]
pub fn thumbnail_name(game: &str) -> String {
    game.chars()
        .map(|c| if "&*/:`<>?\\|\"".contains(c) { '_' } else { c })
        .collect()
}

// Databases --------------------------------------------------------------------

/// A database, indexed.
#[derive(Debug)]
pub struct Database {
    name: String,
    /// The named records, the hash-only ones merged into them.
    records: Vec<Record>,
    /// [`exact_name`] of a name → its records.
    by_name: HashMap<String, Vec<usize>>,
    /// CRC → its named records.
    by_crc: HashMap<u32, Vec<usize>>,
}

impl Database {
    /// Indexes `records` (the hash-only ones complete the named records of
    /// their CRC).
    #[must_use]
    pub fn new(name: &str, records: Vec<Record>) -> Self {
        let (named, extra): (Vec<Record>, Vec<Record>) =
            records.into_iter().partition(|r| r.name.is_some());
        let mut extra_by_crc: HashMap<u32, Vec<Record>> = HashMap::new();
        for r in extra {
            if let Some(crc) = r.crc {
                extra_by_crc.entry(crc).or_default().push(r);
            }
        }
        let mut db = Self {
            name: name.to_owned(),
            records: named,
            by_name: HashMap::new(),
            by_crc: HashMap::new(),
        };
        for (i, record) in db.records.iter_mut().enumerate() {
            if let Some(crc) = record.crc {
                for other in extra_by_crc.get(&crc).into_iter().flatten() {
                    record.complete_from(other);
                }
                db.by_crc.entry(crc).or_default().push(i);
            }
            let key = exact_name(record.name.as_deref().unwrap_or(""));
            db.by_name.entry(key).or_default().push(i);
        }
        db
    }

    fn named(&self, name: &str) -> &[usize] {
        self.by_name
            .get(&exact_name(name))
            .map_or(&[], Vec::as_slice)
    }

    /// The records whose title without tags contains `text`'s, at most
    /// `max`, in name order.
    fn search(&self, text: &str, max: usize) -> Vec<usize> {
        let wanted = exact_name(&bare_title(text));
        if wanted.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<usize> = (0..self.records.len())
            .filter(|&i| {
                exact_name(&bare_title(self.records[i].name.as_deref().unwrap_or("")))
                    .contains(&wanted)
            })
            .collect();
        found.sort_by(|a, b| self.records[*a].name.cmp(&self.records[*b].name));
        found.truncate(max);
        found
    }
}

/// The database of the system being scraped.
static CACHE: DbCache<Database> = DbCache::new();

/// Forgets the database kept.
pub fn release_cache() {
    CACHE.clear();
}

/// Reads and checks the database file `path`.
fn read_database(path: &str) -> Result<Vec<Record>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
    let mut data = Vec::new();
    file.take(MAX_DATABASE_SIZE + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("{path}: {e}"))?;
    if data.len() as u64 > MAX_DATABASE_SIZE {
        return Err(format!("{path}: too large"));
    }
    libretro_rdb::parse(&data).map_err(|e| format!("{path}: {e}"))
}

/// Downloads `url` to `path`, checked before it replaces the file there
/// (blocking: call it off the UI thread).
///
/// # Errors
///
/// The transfer's error, or what is wrong with the answer (then nothing
/// is kept).
pub fn download_database(url: &str, path: &str) -> Result<Vec<Record>, String> {
    let new = format!("{path}.new");
    let options = HttpReqOptions {
        output_filename: new.clone(),
        create_parent_directories: true,
        max_file_size: MAX_DATABASE_SIZE,
        allow_local_files: true,
        ..HttpReqOptions::default()
    };
    let mut req = HttpReq::with_options(url, options);
    req.wait();
    if req.status() != HttpStatus::Success {
        return Err(req.get_error_msg());
    }
    match read_database(&new) {
        Ok(records) => {
            std::fs::rename(&new, path).map_err(|e| format!("{path}: {e}"))?;
            file_system_util::note_file_created(path);
            Ok(records)
        }
        Err(e) => {
            // an invalid answer is not kept
            let _ = std::fs::remove_file(&new);
            Err(e)
        }
    }
}

/// The database `name` from `source`: the saved copy, else downloaded.
fn load_database(source: &Source, name: &str) -> Result<Database, String> {
    let records = match source {
        Source::Folder(dir) => {
            let path = format!("{dir}/rdb/{name}.rdb");
            if !file_system_util::exists(&path) {
                return Err(format!(
                    "THE LIBRETRO DATABASE {} IS NOT IN THE MIRROR {dir}",
                    name.to_uppercase()
                ));
            }
            read_database(&path)?
        }
        Source::Remote { .. } => {
            let (url, path) = source.database_download(name).unwrap_or_default();
            if file_system_util::exists(&path) {
                read_database(&path)?
            } else {
                log::info!(
                    "{NAME}: downloading {}",
                    crate::core::utils::redact::url(&url)
                );
                download_database(&url, &path).map_err(|e| {
                    format!(
                        "THE LIBRETRO DATABASE {} COULD NOT BE DOWNLOADED: {e}",
                        name.to_uppercase()
                    )
                })?
            }
        }
    };
    Ok(Database::new(name, records))
}

/// UPDATE THE DATABASES: downloads again every database saved (blocking),
/// `progress(done, total)` before each. The number updated.
///
/// # Errors
///
/// The first failure (the databases updated before it are kept; the one
/// failing keeps its saved copy).
pub fn update_databases(progress: &dyn Fn(usize, usize)) -> Result<usize, String> {
    let source = source();
    if matches!(source, Source::Folder(_)) {
        return Ok(0);
    }
    let cache = cache_dir();
    let mut names: Vec<String> = std::fs::read_dir(&cache)
        .map(|dir| {
            dir.filter_map(Result::ok)
                .filter_map(|e| {
                    e.file_name()
                        .to_str()
                        .and_then(|n| n.strip_suffix(".rdb"))
                        .map(str::to_owned)
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    release_cache();
    for (i, name) in names.iter().enumerate() {
        progress(i, names.len());
        let Some((url, path)) = source.database_download(name) else {
            continue;
        };
        download_database(&url, &path).map_err(|e| format!("{}: {e}", name.to_uppercase()))?;
    }
    Ok(names.len())
}

// Search -----------------------------------------------------------------------

/// What a search needs, read on the thread starting it.
struct Request {
    database: Option<&'static str>,
    source: Source,
    options: MediaOptions,
    path: String,
    name: String,
    name_override: String,
    from_zip_contents: bool,
    unattended: bool,
}

/// `generateRequests`.
fn generate(query: &ScraperQuery, handle: &ScraperSearchHandle) {
    let request = Request {
        database: query
            .platform_ids
            .iter()
            .find_map(|p| platform_database(*p)),
        source: source(),
        options: MediaOptions::current(),
        path: query.path.clone(),
        name: file_system_util::get_stem(&query.path),
        name_override: query.name_override.clone(),
        from_zip_contents: query.rom.from_zip_contents,
        unattended: query.unattended,
    };
    queue_search(handle, "scraper-libretro", move || search(&request));
}

fn search(request: &Request) -> LocalOutcome {
    let Some(name) = request.database else {
        return Ok(Vec::new());
    };
    let key = format!("{name}|{:?}", request.source);
    let db = CACHE.get_or_load(&key, || load_database(&request.source, name))?;

    let found = find(&db, request);
    Ok(found
        .into_iter()
        .map(|i| make_result(&db, &db.records[i], request))
        .collect())
}

/// The records of the game.
fn find(db: &Database, request: &Request) -> Vec<usize> {
    if !request.name_override.is_empty() {
        let exact = db.named(&request.name_override);
        if !exact.is_empty() {
            return exact.iter().copied().take(MAX_SCRAPER_RESULTS).collect();
        }
        return db.search(&request.name_override, MAX_SCRAPER_RESULTS);
    }

    let by_name = db.named(&request.name);
    if by_name.len() == 1 {
        return by_name.to_vec();
    }
    // several dumps of that name, or none: the ROM's CRC
    if let Some(identity) = rom_identity(&request.path, request.from_zip_contents) {
        let by_crc: Vec<usize> = identity
            .candidates()
            .flat_map(|(crc, size)| {
                db.by_crc
                    .get(&crc)
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(move |&i| db.records[i].size.is_none_or(|s| s == size))
            })
            .collect();
        if let Some(first) = by_crc.first() {
            return vec![*first];
        }
    }
    if request.unattended {
        return Vec::new();
    }
    if !by_name.is_empty() {
        return by_name.iter().copied().take(MAX_SCRAPER_RESULTS).collect();
    }
    db.search(&request.name, MAX_SCRAPER_RESULTS)
}

/// The thumbnail folder of IMAGE SOURCE `source`.
fn thumbnail_kind(source: &str) -> Option<&'static str> {
    match source {
        "ss" => Some("Named_Snaps"),
        "sstitle" => Some("Named_Titles"),
        "box-2D" | "box-3D" | "mixrbv1" | "mixrbv2" => Some("Named_Boxarts"),
        _ => None,
    }
}

fn make_result(db: &Database, record: &Record, request: &Request) -> EngineResult {
    let mut result = EngineResult::new(NAME);
    let game = record.name.as_deref().unwrap_or("");
    let mdl = &mut result.result.mdl;
    // the title without the catalogue's tags, as the other scrapers name
    // games (the region and languages come from the file name)
    mdl.set("name", bare_title(game));
    if let Some(desc) = record
        .description
        .as_deref()
        .filter(|d| *d != game && exact_name(d) != exact_name(&bare_title(game)))
    {
        mdl.set("desc", desc);
    }
    if let Some(publisher) = &record.publisher {
        mdl.set("publisher", publisher.clone());
    }
    if let Some(developer) = &record.developer {
        mdl.set("developer", developer.clone());
    }
    if let Some(date) = release_date(record.year, record.month, record.day) {
        mdl.set("releasedate", date);
    }
    if record.users > 0 {
        mdl.set("players", record.users.to_string());
    }
    if let Some(genre) = &record.genre {
        mdl.set("genre", genre.clone());
        genres::convert_genre_to_genre_ids(mdl);
    }
    mdl.set("rating", "-1");

    let options = &request.options;
    let source = &request.source;
    let image_kind = thumbnail_kind(&options.image_source);
    if let Some(kind) = image_kind {
        let url = source.thumbnail(&db.name, kind, game);
        result.result.thumbnail_url.clone_from(&url);
        result.set_media("image", url, ".png".to_owned());
    }
    if options.wants_thumbnail() && image_kind != Some("Named_Boxarts") {
        let url = source.thumbnail(&db.name, "Named_Boxarts", game);
        if result.result.thumbnail_url.is_empty() {
            result.result.thumbnail_url.clone_from(&url);
        }
        result.set_media("thumbnail", url, ".png".to_owned());
    }
    if options.title_shot && image_kind != Some("Named_Titles") {
        let url = source.thumbnail(&db.name, "Named_Titles", game);
        result.set_media("titleshot", url, ".png".to_owned());
    }
    result
}

#[cfg(test)]
mod tests;
