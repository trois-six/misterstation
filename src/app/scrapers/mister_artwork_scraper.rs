//! The MiSTer Game Artwork Databases as a scraper (MiSTerStation addition,
//! Degauss parity, the owner's decision of 2026-12-14).
//!
//! The databases (`chipster6502/MiSTer_artwork_pack`, installed by
//! Update_All's *Extra Content > Game Artwork DBs*, by MiSTerStation's
//! OPTIONAL DATABASES > GAME ARTWORK DATABASES, or copied by hand) are
//! plain files: per system folder `docs/<System>/`, a box pack
//! (`Artwork/<key>.jpg`, 2D boxes, 3D boxes or a mix, whichever style is
//! installed), a screenshot pack (`Screenshots/<key>.png`) and a title
//! screen pack (`Titles/<key>.png`), each with `index.tsv` (every known
//! dump: name, CRC-32, size, key), `gameinfo.tsv` (name, year, genre,
//! developer, players) and `synopsis_<lang>.tsv` (the description). This
//! engine resolves a game in them with no network at all, following the
//! format's resolution steps (`PACK_FORMAT.md`): the file name as a key,
//! the name in the index, a trailing `(setname)`, the ROM's CRC-32 and size
//! (hashed only when the names did not find it), the title without tags
//! when it names one game only. Its result is written to the gamelist and
//! the pictures copied to the system's media folders like any scraper's
//! (`file://` URLs read by the media downloads).
//!
//! # Where the databases are
//!
//! `MiSTerArtworkFolder` (SCRAPER > MISTER ARTWORK > DATABASE FOLDER: a
//! folder holding `docs/`, or the `docs` folder itself, or a `file://`
//! URL), else on MiSTer the `docs/` folders of the SD card, then of the
//! USB drives (`/media/usb0` to `/media/usb7`), the first one holding the
//! pack for each system and pack separately (the format's probing order);
//! elsewhere `~/.emulationstation/mister-artwork/docs`.
//!
//! # Cost
//!
//! Nothing until a search with this engine. Then, per system, its TSV
//! tables read once (a few hundred kilobytes to a few megabytes) and kept
//! until the run or the search screen ends; per game, a few `stat`s, the
//! ROM's CRC only when its name is not in the tables (up to 64 MiB read),
//! and the copy of its pictures. No network, no thread but the search's.

use std::collections::HashMap;
use std::io::Read;

use crate::app::genres;
use crate::app::platform_id::PlatformId;
use crate::core::http_req::file_url_path;
use crate::core::settings;
use crate::core::utils::file_system_util;

use super::arcade_db_json_scraper::read_mra_setname;
use super::local_db::{
    DbCache, LocalOutcome, RomIdentity, bare_title, exact_name, file_url, queue_search,
    release_date, rom_identity,
};
use super::scraper::{
    MAX_SCRAPER_RESULTS, PlatformCheck, Scraper, ScraperGenerate, ScraperMediaSource, ScraperQuery,
    ScraperSearchHandle, ThreadCount, always_available,
};
use super::scraper_engine::{EngineResult, MediaOptions};

/// The engine's name (SCRAPE FROM, the `Scraper` setting, `<scrap>`).
pub const NAME: &str = "MiSTer Artwork";

/// Where the databases are, when not in the default places.
pub const FOLDER_SETTING: &str = "MiSTerArtworkFolder";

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
    // the card's reads, one game at a time
    thread_count: ThreadCount::Fixed(1),
    is_available: always_available,
};

/// The three packs of a system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pack {
    /// `Artwork/`: the box (2D, 3D or mix, as installed), JPEG.
    Boxes,
    /// `Screenshots/`, PNG.
    Screenshots,
    /// `Titles/`, PNG.
    Titles,
}

impl Pack {
    pub const ALL: [Self; 3] = [Self::Boxes, Self::Screenshots, Self::Titles];

    /// Its folder in `docs/<System>/`.
    #[must_use]
    pub fn dir(self) -> &'static str {
        match self {
            Self::Boxes => "Artwork",
            Self::Screenshots => "Screenshots",
            Self::Titles => "Titles",
        }
    }

    /// Its pictures' extension.
    #[must_use]
    pub fn ext(self) -> &'static str {
        match self {
            Self::Boxes => ".jpg",
            Self::Screenshots | Self::Titles => ".png",
        }
    }
}

/// A system of the databases: its folder (the MiSTer `games/` folder's
/// name), the repository group of its pictures and its title (Update_All's
/// titles, without " Artwork").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackSystem {
    pub folder: &'static str,
    pub group: &'static str,
    pub title: &'static str,
}

const fn sys(folder: &'static str, group: &'static str, title: &'static str) -> PackSystem {
    PackSystem {
        folder,
        group,
        title,
    }
}

/// The published systems (`PACK_FORMAT.md`, 7 October 2026; Update_All
/// `UpdateAll_2026-12-10_22.45.44`), in Update_All's order.
pub const SYSTEMS: &[PackSystem] = &[
    sys("3DO", "misc", "3DO"),
    sys("ATARI5200", "atari", "Atari 5200"),
    sys("ATARI7800", "atari", "Atari 7800"),
    sys("AmigaCD32", "misc", "Amiga CD32"),
    sys("Arcade", "arcade", "Arcade"),
    sys("Atari2600", "atari", "Atari 2600"),
    sys("AtariLynx", "atari", "Atari Lynx"),
    sys("CD-i", "misc", "CD-i"),
    sys("Coleco", "misc", "Coleco"),
    sys("FDS", "nintendo-consoles", "FDS"),
    sys("GAMEBOY", "nintendo-handhelds", "Game Boy"),
    sys("GBA", "nintendo-handhelds", "GBA"),
    sys("GBC", "nintendo-handhelds", "Game Boy Color"),
    sys("GameGear", "sega", "Game Gear"),
    sys("Genesis", "sega", "Genesis"),
    sys("Intellivision", "misc", "Intellivision"),
    sys("Jaguar", "atari", "Jaguar"),
    sys("MegaCD", "sega", "Mega CD"),
    sys("N64", "nintendo-consoles", "N64"),
    sys("NEOGEO", "snk", "Neo Geo"),
    sys("NES", "nintendo-consoles", "NES"),
    sys("NeoGeo-CD", "snk", "Neo Geo CD"),
    sys("NeoGeoPocket", "snk", "Neo Geo Pocket"),
    sys("NeoGeoPocket-Color", "snk", "Neo Geo Pocket Color"),
    sys("ODYSSEY2", "misc", "Odyssey 2"),
    sys("PSX", "sony", "PSX"),
    sys("S32X", "sega", "Sega 32X"),
    sys("SG-1000", "sega", "SG-1000"),
    sys("SMS", "sega", "SMS"),
    sys("SNES", "nintendo-consoles", "SNES"),
    sys("Satellaview", "nintendo-consoles", "Satellaview"),
    sys("Saturn", "sega", "Saturn"),
    sys("SuperGrafx", "nec", "SuperGrafx"),
    sys("TGFX16", "nec", "TurboGrafx-16"),
    sys("TGFX16-CD", "nec", "TurboGrafx-CD"),
    sys("VECTREX", "misc", "Vectrex"),
    sys("VirtualBoy", "nintendo-consoles", "Virtual Boy"),
    sys("WonderSwan", "misc", "WonderSwan"),
    sys("WonderSwanColor", "misc", "WonderSwan Color"),
];

/// The folders a platform's games are looked for in, in order: its own,
/// then its siblings (`PACK_FORMAT.md`, "Shared catalogues": Game Boy and
/// Game Boy Color share their games, the Super Game Boy uses theirs).
fn platform_folders(platform: PlatformId) -> &'static [&'static str] {
    use PlatformId as P;
    match platform {
        P::Threedo => &["3DO"],
        P::Amigacd32 => &["AmigaCD32"],
        P::Arcade => &["Arcade"],
        P::Atari2600 => &["Atari2600"],
        P::Atari5200 => &["ATARI5200"],
        P::Atari7800 => &["ATARI7800"],
        P::AtariLynx => &["AtariLynx"],
        P::PhilipsCdi => &["CD-i"],
        P::Colecovision => &["Coleco"],
        P::FamicomDiskSystem => &["FDS", "NES"],
        P::GameBoy | P::SuperGameBoy => &["GAMEBOY", "GBC"],
        P::GameBoyColor => &["GBC", "GAMEBOY"],
        P::SegaGameGear => &["GameGear"],
        P::GameBoyAdvance => &["GBA"],
        P::SegaGenesis | P::SegaMegaDrive => &["Genesis"],
        P::Intellivision => &["Intellivision"],
        P::AtariJaguar => &["Jaguar"],
        P::SegaCd => &["MegaCD"],
        P::Nintendo64 => &["N64"],
        P::Neogeo => &["NEOGEO"],
        P::NeogeoCd => &["NeoGeo-CD"],
        P::NeogeoPocket => &["NeoGeoPocket"],
        P::NeogeoPocketColor => &["NeoGeoPocket-Color"],
        P::NintendoEntertainmentSystem => &["NES"],
        P::VideopacOdyssey2 => &["ODYSSEY2"],
        P::Playstation => &["PSX"],
        P::Sega32x => &["S32X"],
        P::Satellaview => &["Satellaview"],
        P::SegaSaturn => &["Saturn"],
        P::SegaSg1000 => &["SG-1000"],
        P::SegaMasterSystem => &["SMS"],
        P::SuperNintendo => &["SNES"],
        P::Supergrafx => &["SuperGrafx"],
        P::Turbografx16 => &["TGFX16"],
        P::TurbografxCd => &["TGFX16-CD"],
        P::Vectrex => &["VECTREX"],
        P::NintendoVirtualBoy => &["VirtualBoy"],
        P::Wonderswan => &["WonderSwan"],
        P::WonderswanColor => &["WonderSwanColor"],
        _ => &[],
    }
}

/// `isSupportedPlatform`: a platform the databases have.
fn knows_platform(platform: PlatformId) -> bool {
    !platform_folders(platform).is_empty()
}

/// The folders a game of `platforms` with extension `ext` is looked for
/// in. A `.fds` disk looks in FDS first, then NES: a cartridge never gets
/// the disk's box (the format's rule).
#[must_use]
pub fn folders_for(platforms: &[PlatformId], ext: &str) -> Vec<&'static str> {
    let mut folders: Vec<&'static str> = Vec::new();
    if ext.eq_ignore_ascii_case(".fds") {
        folders.push("FDS");
    }
    for folder in platforms.iter().flat_map(|p| platform_folders(*p)) {
        if !folders.contains(folder) {
            folders.push(folder);
        }
    }
    folders
}

/// The `docs` folders looked in, in order (see the module's documentation).
#[must_use]
pub fn docs_roots() -> Vec<String> {
    let setting = settings::get_string(FOLDER_SETTING);
    let setting = setting.trim();
    if !setting.is_empty() {
        let path = file_url_path(setting).unwrap_or_else(|| setting.to_owned());
        let path = path.trim_end_matches('/').to_owned();
        let docs = format!("{path}/docs");
        return vec![if file_system_util::is_directory(&docs) {
            docs
        } else {
            path
        }];
    }
    if crate::app::mister::framebuffer::is_mister() {
        let mut roots = vec![format!("{}/docs", crate::app::mister::paths::MEDIA_FAT)];
        roots.extend((0..8).map(|i| format!("/media/usb{i}/docs")));
        return roots;
    }
    vec![format!(
        "{}/mister-artwork/docs",
        crate::core::paths::user_es()
    )]
}

// Tables ---------------------------------------------------------------------

/// The largest table read (the arcade index is the largest, a few MB).
const MAX_TABLE_SIZE: u64 = 64 * 1024 * 1024;

/// Reads the TSV table `path`: its rows (comment lines starting with `#`
/// left out), `None` when it is missing.
fn read_table(path: &str) -> Result<Option<String>, String> {
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{path}: {e}")),
    };
    let mut text = Vec::new();
    file.take(MAX_TABLE_SIZE + 1)
        .read_to_end(&mut text)
        .map_err(|e| format!("{path}: {e}"))?;
    if text.len() as u64 > MAX_TABLE_SIZE {
        return Err(format!("{path}: too large"));
    }
    Ok(Some(String::from_utf8_lossy(&text).into_owned()))
}

/// The rows of a table: its tab-separated columns.
fn rows(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.trim_end_matches('\r').split('\t').collect())
}

/// A pack of a system: its folder and `index.tsv`.
#[derive(Debug, Default)]
struct PackIndex {
    /// `docs/<System>/<Pack>`.
    dir: String,
    ext: &'static str,
    /// Dump name (lower case) → key.
    by_name: HashMap<String, String>,
    /// CRC and size → key.
    by_crc: HashMap<(u32, u64), String>,
    /// [`exact_name`] of the title without tags → its key, `None` when
    /// several games have it.
    by_bare: HashMap<String, Option<String>>,
    /// The keys (lower case → as written).
    keys: HashMap<String, String>,
}

impl PackIndex {
    fn load(dir: String, pack: Pack) -> Result<Self, String> {
        let mut index = Self {
            dir,
            ext: pack.ext(),
            ..Self::default()
        };
        // without index.tsv, only the exact key (the format's rule)
        let Some(text) = read_table(&format!("{}/index.tsv", index.dir))? else {
            return Ok(index);
        };
        for row in rows(&text) {
            let [name, crc, size, key, ..] = row[..] else {
                continue;
            };
            if key.is_empty() {
                continue;
            }
            index.by_name.insert(name.to_lowercase(), key.to_owned());
            if let (Ok(crc), Ok(size)) = (u32::from_str_radix(crc, 16), size.parse::<u64>()) {
                index
                    .by_crc
                    .entry((crc, size))
                    .or_insert_with(|| key.to_owned());
            }
            index.add_key(key);
            index.add_bare(name, key);
        }
        Ok(index)
    }

    fn add_key(&mut self, key: &str) {
        self.keys
            .entry(key.to_lowercase())
            .or_insert_with(|| key.to_owned());
        self.add_bare(key, key);
    }

    fn add_bare(&mut self, name: &str, key: &str) {
        let bare = exact_name(&bare_title(name));
        if bare.is_empty() {
            return;
        }
        self.by_bare
            .entry(bare)
            .and_modify(|k| {
                if k.as_deref() != Some(key) {
                    *k = None;
                }
            })
            .or_insert_with(|| Some(key.to_owned()));
    }

    /// The picture of `key`, if it exists.
    fn picture(&self, key: &str) -> Option<String> {
        if key.is_empty() || key.contains('/') {
            return None;
        }
        let path = format!("{}/{key}{}", self.dir, self.ext);
        file_system_util::exists(&path).then_some(path)
    }

    /// The format's resolution steps for the name `name` (the file name
    /// without extension), then the ROM's `identity` (computed only when
    /// the names fail, once for all packs): the key and its picture.
    fn resolve(
        &self,
        name: &str,
        identity: &mut dyn FnMut() -> Option<RomIdentity>,
    ) -> Option<(String, String)> {
        let found = |key: &str| self.picture(key).map(|p| (key.to_owned(), p));
        // 1. exact key as file name
        if let Some(hit) = found(name) {
            return Some(hit);
        }
        // 2. index by name
        if let Some(hit) = self
            .by_name
            .get(&name.to_lowercase())
            .and_then(|k| found(k))
        {
            return Some(hit);
        }
        // 3. a trailing (setname) that is a key
        if let Some(tag) = trailing_tag(name) {
            let key = self.keys.get(&tag.to_lowercase()).cloned().unwrap_or(tag);
            if let Some(hit) = found(&key) {
                return Some(hit);
            }
        }
        // 4. CRC and size
        if !self.by_crc.is_empty()
            && let Some(identity) = identity()
            && let Some(hit) = identity
                .candidates()
                .find_map(|c| self.by_crc.get(&c).and_then(|k| found(k)))
        {
            return Some(hit);
        }
        // 5. the title without tags, when it names one game only
        let bare = exact_name(&bare_title(name));
        self.by_bare
            .get(&bare)
            .and_then(|k| k.as_deref())
            .and_then(found)
    }

    /// The keys whose title without tags contains `text`'s (a manual
    /// search), at most `max`, in name order.
    fn search(&self, text: &str, max: usize) -> Vec<String> {
        let wanted = exact_name(&bare_title(text));
        if wanted.is_empty() {
            return Vec::new();
        }
        let mut keys: Vec<&String> = self
            .keys
            .values()
            .filter(|k| exact_name(&bare_title(k)).contains(&wanted))
            .collect();
        keys.sort();
        keys.into_iter()
            .filter(|k| self.picture(k).is_some())
            .take(max)
            .cloned()
            .collect()
    }
}

/// `Shock Troopers (set 1) (shocktro)` → `shocktro`.
fn trailing_tag(name: &str) -> Option<String> {
    let inner = name.trim_end().strip_suffix(')')?;
    let open = inner.rfind('(')?;
    let tag = inner[open + 1..].trim();
    (!tag.is_empty() && open > 0).then(|| tag.to_owned())
}

/// A game of `gameinfo.tsv`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Info {
    name: String,
    year: String,
    genre: String,
    developer: String,
    players: String,
}

/// A system folder's packs and metadata.
#[derive(Debug)]
struct FolderDb {
    folder: &'static str,
    packs: Vec<(Pack, PackIndex)>,
    /// `gameinfo.tsv` and the description of the first pack present (each
    /// pack's are keyed by its own keys).
    info: HashMap<String, Info>,
    synopsis: HashMap<String, String>,
}

impl FolderDb {
    fn load(roots: &[String], folder: &'static str, language: &str) -> Result<Self, String> {
        let mut packs = Vec::new();
        for pack in Pack::ALL {
            // the first root holding this pack (the format's probing)
            let dir = roots
                .iter()
                .map(|r| format!("{r}/{folder}/{}", pack.dir()))
                .find(|d| file_system_util::is_directory(d));
            if let Some(dir) = dir {
                packs.push((pack, PackIndex::load(dir, pack)?));
            }
        }
        let mut info = HashMap::new();
        let mut synopsis = HashMap::new();
        if let Some((_, first)) = packs.first() {
            if let Some(text) = read_table(&format!("{}/gameinfo.tsv", first.dir))? {
                for row in rows(&text) {
                    let col = |i: usize| row.get(i).copied().unwrap_or("").to_owned();
                    let key = col(0);
                    if !key.is_empty() {
                        info.insert(
                            key,
                            Info {
                                name: col(1),
                                year: col(2),
                                genre: col(3),
                                developer: col(4),
                                players: col(5),
                            },
                        );
                    }
                }
            }
            // the UI language's, else English (the format: the languages
            // vary by system)
            for lang in [language, "en"] {
                if let Some(text) = read_table(&format!("{}/synopsis_{lang}.tsv", first.dir))? {
                    for row in rows(&text) {
                        if let [key, text, ..] = row[..]
                            && !key.is_empty()
                            && !text.is_empty()
                        {
                            synopsis.insert(key.to_owned(), text.to_owned());
                        }
                    }
                    break;
                }
            }
        }
        Ok(Self {
            folder,
            packs,
            info,
            synopsis,
        })
    }
}

/// The databases of a system: its folders in order.
#[derive(Debug)]
struct SystemDb {
    folders: Vec<FolderDb>,
}

/// The database of the system being scraped.
static CACHE: DbCache<SystemDb> = DbCache::new();

/// Forgets the database kept (the run or the search screen ended).
pub fn release_cache() {
    CACHE.clear();
}

/// The message of a system without any database.
fn not_installed(folders: &[&str], roots: &[String]) -> String {
    format!(
        "NO MISTER ARTWORK DATABASE FOR {} IN {}",
        folders.join(", ").to_uppercase(),
        roots.join(", ").to_uppercase()
    )
}

fn load_system(
    folders: &[&'static str],
    roots: &[String],
    language: &str,
) -> Result<SystemDb, String> {
    let mut loaded = Vec::new();
    for folder in folders {
        let db = FolderDb::load(roots, folder, language)?;
        if !db.packs.is_empty() {
            loaded.push(db);
        }
    }
    if loaded.is_empty() {
        return Err(not_installed(folders, roots));
    }
    Ok(SystemDb { folders: loaded })
}

// Search -----------------------------------------------------------------------

/// What a search needs, read on the thread starting it.
struct Request {
    folders: Vec<&'static str>,
    roots: Vec<String>,
    language: String,
    options: MediaOptions,
    path: String,
    name: String,
    name_override: String,
    from_zip_contents: bool,
    unattended: bool,
}

/// `generateRequests`: one search on a thread of its own.
fn generate(query: &ScraperQuery, handle: &ScraperSearchHandle) {
    let ext = file_system_util::get_extension(&query.path);
    let request = Request {
        folders: folders_for(&query.platform_ids, &ext),
        roots: docs_roots(),
        language: super::hfs_db_scraper::ui_language(),
        options: MediaOptions::current(),
        path: query.path.clone(),
        name: file_system_util::get_stem(&query.path),
        name_override: query.name_override.clone(),
        from_zip_contents: query.rom.from_zip_contents,
        unattended: query.unattended,
    };
    queue_search(handle, "scraper-artwork", move || search(&request));
}

/// The search.
fn search(request: &Request) -> LocalOutcome {
    if request.folders.is_empty() {
        return Ok(Vec::new());
    }
    let cache_key = format!(
        "{}|{}|{}",
        request.folders.join(","),
        request.roots.join(","),
        request.language
    );
    let db = CACHE.get_or_load(&cache_key, || {
        load_system(&request.folders, &request.roots, &request.language)
    })?;

    if !request.name_override.is_empty() {
        return Ok(manual_search(&db, request, &request.name_override));
    }

    // MiSTer: an MRA is its <setname> (the arcade keys)
    let mut name = request.name.clone();
    if file_system_util::get_extension(&request.path).eq_ignore_ascii_case(".mra")
        && let Some(setname) = read_mra_setname(&request.path)
    {
        name = setname;
    }

    let mut identity: Option<Option<RomIdentity>> = None;
    let mut hash_once =
        || *identity.get_or_insert_with(|| rom_identity(&request.path, request.from_zip_contents));
    for folder in &db.folders {
        if let Some(result) = resolve_in(folder, &name, &request.options, &mut hash_once) {
            return Ok(vec![result]);
        }
    }
    if request.unattended {
        return Ok(Vec::new());
    }
    // a manual search lists the near names to choose from
    Ok(manual_search(&db, request, &bare_title(&name)))
}

/// The result of the game `name` in `folder`, if a pack knows it.
fn resolve_in(
    folder: &FolderDb,
    name: &str,
    options: &MediaOptions,
    identify: &mut dyn FnMut() -> Option<RomIdentity>,
) -> Option<EngineResult> {
    let mut pictures: Vec<(Pack, String, String)> = Vec::new();
    for (pack, index) in &folder.packs {
        if let Some((key, path)) = index.resolve(name, identify) {
            pictures.push((*pack, key, path));
        }
    }
    let (_, key, _) = pictures.first()?;
    log::debug!("{NAME}: {name} is {key} in {}", folder.folder);
    // the metadata of the first pack's key, its tables being the first's
    let info_key = (pictures[0].0 == folder.packs[0].0).then(|| key.clone());
    Some(make_result(
        folder,
        info_key.as_deref(),
        key,
        &pictures,
        options,
    ))
}

/// A manual search for `text` in every folder: the near names, each with
/// its pictures.
fn manual_search(db: &SystemDb, request: &Request, text: &str) -> Vec<EngineResult> {
    let mut results = Vec::new();
    for folder in &db.folders {
        // an exact name first
        let mut no_hash = || None;
        if let Some(result) = resolve_in(folder, text, &request.options, &mut no_hash) {
            return vec![result];
        }
        let Some((_, first)) = folder.packs.first() else {
            continue;
        };
        for key in first.search(text, MAX_SCRAPER_RESULTS - results.len()) {
            let mut no_hash = || None;
            if let Some(result) = resolve_in(folder, &key, &request.options, &mut no_hash) {
                results.push(result);
            }
        }
        if results.len() >= MAX_SCRAPER_RESULTS {
            break;
        }
    }
    results
}

/// The pack the image is taken from for IMAGE SOURCE `source`, in order.
fn image_packs(source: &str) -> &'static [Pack] {
    match source {
        "ss" => &[Pack::Screenshots, Pack::Titles, Pack::Boxes],
        "sstitle" => &[Pack::Titles, Pack::Screenshots, Pack::Boxes],
        "box-2D" | "box-3D" | "mixrbv1" | "mixrbv2" => {
            &[Pack::Boxes, Pack::Screenshots, Pack::Titles]
        }
        _ => &[],
    }
}

/// The result: the game's metadata and its pictures as the settings ask.
fn make_result(
    folder: &FolderDb,
    info_key: Option<&str>,
    key: &str,
    pictures: &[(Pack, String, String)],
    options: &MediaOptions,
) -> EngineResult {
    let mut result = EngineResult::new(NAME);
    let info = info_key.and_then(|k| folder.info.get(k));
    let mdl = &mut result.result.mdl;
    let name = info
        .map(|i| i.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| bare_title(key));
    mdl.set("name", name);
    if let Some(desc) = info_key.and_then(|k| folder.synopsis.get(k)) {
        mdl.set("desc", desc.clone());
    }
    if let Some(info) = info {
        if let Some(date) = info
            .year
            .get(..4)
            .and_then(|y| y.parse().ok())
            .and_then(|y| release_date(y, 0, 0))
        {
            mdl.set("releasedate", date);
        }
        if !info.developer.is_empty() {
            mdl.set("developer", info.developer.clone());
        }
        if !info.players.is_empty() {
            mdl.set("players", info.players.clone());
        }
        if !info.genre.is_empty() {
            mdl.set("genre", info.genre.clone());
            genres::convert_genre_to_genre_ids(mdl);
        }
    }
    mdl.set("rating", "-1");

    let picture = |pack: Pack| {
        pictures
            .iter()
            .find(|(p, _, _)| *p == pack)
            .map(|(_, _, path)| path.as_str())
    };
    let mut image_pack = None;
    if let Some((pack, path)) = image_packs(&options.image_source)
        .iter()
        .find_map(|p| picture(*p).map(|path| (*p, path)))
    {
        image_pack = Some(pack);
        result.set_media("image", file_url(path), pack.ext().to_owned());
        result.result.thumbnail_url = file_url(path);
    }
    if options.wants_thumbnail()
        && image_pack != Some(Pack::Boxes)
        && let Some(path) = picture(Pack::Boxes)
    {
        result.set_media("thumbnail", file_url(path), ".jpg".to_owned());
        if result.result.thumbnail_url.is_empty() {
            result.result.thumbnail_url = file_url(path);
        }
    }
    if options.title_shot
        && let Some(path) = picture(Pack::Titles)
    {
        result.set_media("titleshot", file_url(path), ".png".to_owned());
    }
    result
}

// Installation (MiSTer: Downloader's databases) ---------------------------------

/// The box styles (Update_All's `CHIPSTER6502_ARTWORK_STYLES`): 2D boxes
/// (the default), 3D boxes, the screenshot inside a TV frame.
pub const BOX_STYLES: [&str; 3] = ["box2d", "box3d", "mixrbv2"];

/// The Downloader database of a system's pack (Update_All's sections):
/// `[chipster6502/artworkdb-<system>]` (`-screenshots`, `-titles`) and its
/// `db_url` in the given box `style` (the screenshots' and titles' have
/// their own: `snap`, `title`).
#[must_use]
pub fn database(system: &PackSystem, pack: Pack, style: &str) -> (String, String) {
    let lower = system.folder.to_lowercase();
    let (suffix, style) = match pack {
        Pack::Boxes => ("", style),
        Pack::Screenshots => ("-screenshots", "snap"),
        Pack::Titles => ("-titles", "title"),
    };
    (
        format!("chipster6502/artworkdb-{lower}{suffix}"),
        format!(
            "https://raw.githubusercontent.com/chipster6502/artworkdb-{}/db/{lower}_{style}.json.zip",
            system.group
        ),
    )
}

/// The box style of a box database's `db_url` (Update_All's
/// `chipster6502_artwork_style_from_db_url`: the default when none).
#[must_use]
pub fn style_of(db_url: &str) -> &'static str {
    let lower = db_url.to_lowercase();
    let lower = lower.split('?').next().unwrap_or("");
    BOX_STYLES
        .iter()
        .find(|s| lower.ends_with(&format!("_{s}.json.zip")))
        .copied()
        .unwrap_or(BOX_STYLES[0])
}

#[cfg(test)]
mod tests;
