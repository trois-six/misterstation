//! Port of `es-app/src/MetaData.{h,cpp}`: the metadata declarations of
//! games and folders (`gamelist.xml` tags) and `MetaDataList`, the values
//! of one file.
//!
//! Storage: ES keeps a `std::map<std::string, std::string>` per file. Every
//! list holds exactly the keys of its declaration list (the constructor and
//! `createFromXML` set all of them), so the values are stored here by
//! position in the declaration list: a value equal to its default is not
//! stored (the declaration's string is read), the others follow each other
//! in a single buffer (one allocation per game, instead of a map node and
//! a string per key in ES), and a key is looked up with a `match`: same
//! behavior, a fraction of the memory and allocations for thousands of
//! games. A key outside the declarations (ES's `set` accepts any key) is
//! kept in a small side list. Both are shared by the copies of a list
//! (copy on write): the metadata of a collection entry, ES's copy of its
//! source's (`CollectionFileData`), costs no allocation and no memory
//! until one of them changes.
//!
//! MiSTerStation addition, Batocera's metadata (see "Extended metadata"
//! in `docs/porting/app-data.md`): the keys Batocera adds (`fanart`,
//! `manual`, `md5`, `gametime`, `id="..."`, `<scrap>`...) and, in
//! folders, the game keys ES does not declare for folders, are read from
//! and written to `gamelist.xml` like ES's keys, but stored sparsely in
//! that same side list: only the keys a file actually has take memory, so
//! a game without them costs what it costs without the addition, and an
//! ES-only gamelist is written byte for byte as ES writes it.

use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

use crate::core::locale::n_;
use crate::core::utils::c_num::atoi;
use crate::core::utils::pugixml::XmlNode;
use crate::core::utils::string_util::to_integer;
use crate::core::utils::xml_writer::Element;
use crate::core::utils::{file_system_util, time_util};

/// `enum MetaDataType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaDataType {
    //generic types
    MdString,
    MdInt,
    MdFloat,
    MdBool,

    //specialized types
    MdMultilineString,
    MdPath,
    MdRating,
    MdDate,
    MdTime, //used for lastplayed
}

use MetaDataType::*;

/// How a declared key is stored in `gamelist.xml`. ES's keys are all
/// child elements; Batocera adds an attribute (`id`) and a key computed
/// in memory only (`genres`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XmlForm {
    /// `<key>value</key>`.
    Element,
    /// `<game key="value">`.
    Attribute,
    /// Never read from nor written to `gamelist.xml`.
    InMemory,
}

/// `struct MetaDataDecl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaDataDecl {
    pub key: &'static str,
    pub r#type: MetaDataType,
    pub default_value: String,
    /// if true: ignore in scraping and hide in metadata edits for this key
    pub is_statistic: bool,
    /// displayed as this in editors
    pub display_name: &'static str,
    /// phrase displayed in editors when prompted to enter value (currently only for strings)
    pub display_prompt: &'static str,
    /// How the key is stored in `gamelist.xml` (all of ES's: elements).
    pub xml: XmlForm,
}

impl MetaDataDecl {
    /// Whether the value is the path of a media of the game: every path
    /// but the ones naming another game (`parent`, `defaultversion`).
    #[must_use]
    pub fn is_media(&self) -> bool {
        self.r#type == MdPath && !matches!(self.key, "parent" | "defaultversion")
    }
}

/// `enum MetaDataListType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaDataListType {
    GameMetadata,
    FolderMetadata,
}

pub use MetaDataListType::{FolderMetadata, GameMetadata};

fn decl(
    key: &'static str,
    r#type: MetaDataType,
    default_value: &str,
    is_statistic: bool,
    display_name: &'static str,
    display_prompt: &'static str,
) -> MetaDataDecl {
    MetaDataDecl {
        key,
        r#type,
        default_value: default_value.to_owned(),
        is_statistic,
        display_name,
        display_prompt,
        xml: XmlForm::Element,
    }
}

/// `gameDecls` / `gameMDD`.
#[rustfmt::skip]
static GAME_MDD: LazyLock<Vec<MetaDataDecl>> = LazyLock::new(|| {
    vec![
        // key,         type,                   default,            statistic,  name in GuiMetaDataEd,  prompt in GuiMetaDataEd
        decl("name",        MdString,              "",                 false,      n_("name"),                 n_("enter game name")),
        decl("sortname",    MdString,              "",                 false,      n_("sortname"),             n_("enter game sort name")),
        decl("desc",        MdMultilineString,     "",                 false,      n_("description"),          n_("enter description")),
        decl("image",       MdPath,                "",                 false,      n_("image"),                n_("enter path to image")),
        decl("video",       MdPath,                "",                 false,      n_("video"),                n_("enter path to video")),
        decl("marquee",     MdPath,                "",                 false,      n_("marquee"),              n_("enter path to marquee")),
        decl("thumbnail",   MdPath,                "",                 false,      n_("thumbnail"),            n_("enter path to thumbnail")),
        decl("rating",      MdRating,              "0",                false,      n_("rating"),               n_("enter rating")),
        decl("releasedate", MdDate,                "not-a-date-time",  false,      n_("release date"),         n_("enter release date")),
        decl("developer",   MdString,              "unknown",          false,      n_("developer"),            n_("enter game developer")),
        decl("publisher",   MdString,              "unknown",          false,      n_("publisher"),            n_("enter game publisher")),
        decl("genre",       MdString,              "unknown",          false,      n_("genre"),                n_("enter game genre")),
        decl("players",     MdInt,                 "1",                false,      n_("players"),              n_("enter number of players")),
        decl("favorite",    MdBool,                "false",            false,      n_("favorite"),             n_("enter favorite off/on")),
        decl("hidden",      MdBool,                "false",            false,      n_("hidden"),               n_("enter hidden off/on")),
        decl("kidgame",     MdBool,                "false",            false,      n_("kidgame"),              n_("enter kidgame off/on")),
        decl("playcount",   MdInt,                 "0",                true,       n_("play count"),           n_("enter number of times played")),
        decl("lastplayed",  MdTime,                "0",                true,       n_("last played"),          n_("enter last played date")),
    ]
});

/// `blankDate()`.
fn blank_date() -> String {
    // blank date (1970-01-02) is used to render "" (see DateTimeComponent.cpp) for
    // folder metadata when no date is provided (=default case)
    time_util::time_to_string(time_util::blank_date(), "%Y%m%d")
}

/// `folderDecls` / `folderMDD`.
#[rustfmt::skip]
static FOLDER_MDD: LazyLock<Vec<MetaDataDecl>> = LazyLock::new(|| {
    vec![
        decl("name",        MdString,              "",                 false,      n_("name"),                 n_("enter game name")),
        decl("sortname",    MdString,              "",                 false,      n_("sortname"),             n_("enter game sort name")),
        decl("desc",        MdMultilineString,     "",                 false,      n_("description"),          n_("enter description")),
        decl("image",       MdPath,                "",                 false,      n_("image"),                n_("enter path to image")),
        decl("thumbnail",   MdPath,                "",                 false,      n_("thumbnail"),            n_("enter path to thumbnail")),
        decl("video",       MdPath,                "",                 false,      n_("video"),                n_("enter path to video")),
        decl("marquee",     MdPath,                "",                 false,      n_("marquee"),              n_("enter path to marquee")),
        decl("rating",      MdRating,              "0",                false,      n_("rating"),               n_("enter rating")),
        decl("releasedate", MdDate,                &blank_date(),      true,       n_("release date"),         n_("enter release date")),
        decl("developer",   MdString,              "",                 false,      n_("developer"),            n_("enter game developer")),
        decl("publisher",   MdString,              "",                 false,      n_("publisher"),            n_("enter game publisher")),
        decl("genre",       MdString,              "",                 false,      n_("genre"),                n_("enter game genre")),
        decl("players",     MdInt,                 "",                 false,      n_("players"),              n_("enter number of players")),
    ]
});

/// `getMDDByType`.
pub fn get_mdd_by_type(r#type: MetaDataListType) -> &'static [MetaDataDecl] {
    match r#type {
        GameMetadata => &GAME_MDD,
        FolderMetadata => &FOLDER_MDD,
    }
}

/// The position of `key` in [`get_mdd_by_type`]`(type)`: one `match` on
/// the key (compiled to a few length and byte comparisons) instead of
/// comparing it with every key in turn; a test checks it against the
/// declarations.
fn decl_index(r#type: MetaDataListType, key: &str) -> Option<usize> {
    let game = match key {
        "name" => 0,
        "sortname" => 1,
        "desc" => 2,
        "image" => 3,
        "video" => 4,
        "marquee" => 5,
        "thumbnail" => 6,
        "rating" => 7,
        "releasedate" => 8,
        "developer" => 9,
        "publisher" => 10,
        "genre" => 11,
        "players" => 12,
        "favorite" => 13,
        "hidden" => 14,
        "kidgame" => 15,
        "playcount" => 16,
        "lastplayed" => 17,
        _ => return None,
    };
    match r#type {
        GameMetadata => Some(game),
        // ES quirk: thumbnail comes before video and marquee in folders
        FolderMetadata => match game {
            4 | 5 => Some(game + 1),
            6 => Some(4),
            0..=12 => Some(game),
            _ => None,
        },
    }
}

/// Batocera 43.1's default of one of ES's keys, where it may differ from
/// ES's game or folder default (Batocera has one table for games and
/// folders: `rating` `0.000000`, `releasedate` `not-a-date-time`, empty
/// `developer`, `publisher`, `genre` and `players`). `None`: Batocera's
/// default is ES's.
fn batocera_default(key: &str) -> Option<&'static str> {
    match key {
        "rating" => Some("0.000000"),
        "releasedate" => Some("not-a-date-time"),
        "developer" | "publisher" | "genre" | "players" => Some(""),
        _ => None,
    }
}

// Extended metadata (Batocera) ---------------------------------------------------

/// The keys Batocera adds to ES's game declarations, in Batocera's order.
/// Games and folders both accept them (Batocera has a single table for
/// both); they are stored only when set, see [`get_sparse_mdd_by_type`].
///
/// * `emulator` / `core`: the per-game emulator and core; Batocera reads
///   and writes them everywhere and hides them from the editor outside
///   Windows (statistic).
/// * `cartridge`, `boxart`, `wheel`, `mix`: media the scrapers do not
///   fill (statistic).
/// * `genres`: the genre ids, computed in memory; a `<genres>` element
///   found in a gamelist is kept as an unknown element.
/// * `parent` / `defaultversion`: the game this one is a version of, and
///   the version standing for a game (`file_data::versions`): paths of
///   games, not of media ([`MetaDataDecl::is_media`]).
/// * `id`: the scraper's game id, the `id="..."` attribute of the entry.
#[rustfmt::skip]
static EXTENDED_MDD: LazyLock<Vec<MetaDataDecl>> = LazyLock::new(|| {
    let with = |d: MetaDataDecl, xml: XmlForm| MetaDataDecl { xml, ..d };
    vec![
        // key,                     type,       default, statistic, name in editors,        prompt in editors
        decl("tags",                MdString,   "",      false,     n_("tags"),                  n_("tags")),
        decl("emulator",            MdString,   "",      true,      n_("emulator"),              n_("emulator")),
        decl("core",                MdString,   "",      true,      n_("core"),                  n_("core")),
        decl("fanart",              MdPath,     "",      false,     n_("fan art"),               n_("enter path to fan art")),
        decl("titleshot",           MdPath,     "",      false,     n_("title shot"),            n_("enter path to title shot")),
        decl("manual",              MdPath,     "",      false,     n_("manual"),                n_("enter path to manual")),
        decl("magazine",            MdPath,     "",      false,     n_("magazine"),              n_("enter path to magazine")),
        decl("map",                 MdPath,     "",      false,     n_("map"),                   n_("enter path to map")),
        decl("bezel",               MdPath,     "",      false,     n_("bezel (16:9)"),          n_("enter path to bezel (16:9)")),
        decl("cartridge",           MdPath,     "",      true,      n_("cartridge"),             n_("enter path to cartridge")),
        decl("boxart",              MdPath,     "",      true,      n_("alt boxart"),            n_("enter path to alt boxart")),
        decl("boxback",             MdPath,     "",      false,     n_("box backside"),          n_("enter path to box background")),
        decl("wheel",               MdPath,     "",      true,      n_("wheel"),                 n_("enter path to wheel")),
        decl("mix",                 MdPath,     "",      true,      n_("mix"),                   n_("enter path to mix")),
        decl("family",              MdString,   "",      false,     n_("game family"),           n_("this game's game family")),
        with(decl("genres",         MdString,   "",      false,     n_("genres"),                n_("enter game genres")), XmlForm::InMemory),
        decl("arcadesystemname",    MdString,   "",      false,     n_("arcade system"),         n_("this game's arcade system")),
        decl("crc32",               MdString,   "",      true,      n_("crc32"),                 n_("crc32 checksum")),
        decl("md5",                 MdString,   "",      true,      n_("md5"),                   n_("md5 checksum")),
        decl("gametime",            MdInt,      "0",     true,      n_("game time"),             n_("how long the game has been played in total (seconds)")),
        decl("lang",                MdString,   "",      false,     n_("languages"),             n_("this game's languages")),
        decl("region",              MdString,   "",      false,     n_("region"),                n_("this game's region")),
        decl("cheevosHash",         MdString,   "",      true,      n_("cheevos hash"),          n_("cheevos checksum")),
        decl("cheevosId",           MdInt,      "",      true,      n_("cheevos game id"),       n_("cheevos game id")),
        with(decl("id",             MdInt,      "",      true,      n_("screenscraper game id"), n_("screenscraper game id")), XmlForm::Attribute),
        decl("multidisk",           MdString,   "",      true,      n_("multidisk"),             n_("multidisk")),
        decl("parent",              MdPath,     "",      false,     n_("parent game"),           n_("enter path to parent game")),
        decl("defaultversion",      MdPath,     "",      true,      n_("default version"),       n_("version launched for this game")),
    ]
});

/// The keys Batocera adds (see [`get_sparse_mdd_by_type`] for the keys a
/// list accepts).
pub fn get_extended_mdd() -> &'static [MetaDataDecl] {
    &EXTENDED_MDD
}

/// The scrapers whose last scrape date is kept, as `<scrap name="..."
/// date="..."/>` elements (Batocera's `KnowScrapersIds`), in the order the
/// elements are written.
pub const KNOWN_SCRAPERS: [&str; 4] = ["ScreenScraper", "TheGamesDB", "HfsDB", "ArcadeDB"];

/// The format of `<scrap date="...">` (`DateTime::getIsoString`).
const SCRAPE_DATE_FORMAT: &str = "%Y%m%dT%H%M%S";

/// The element holding a scrape date.
const SCRAP_TAG: &str = "scrap";

/// The pre-`crc32` element Batocera migrates (`MetaDataList::migrate`).
const HASH_TAG: &str = "hash";

/// Sparse keys of games: Batocera's.
static GAME_SPARSE_MDD: LazyLock<Vec<&'static MetaDataDecl>> =
    LazyLock::new(|| EXTENDED_MDD.iter().collect());

/// Sparse keys of folders: the game keys ES does not declare for folders
/// (`favorite`, `hidden`, `kidgame`, `playcount`, `lastplayed`, with their
/// game defaults), then Batocera's.
static FOLDER_SPARSE_MDD: LazyLock<Vec<&'static MetaDataDecl>> = LazyLock::new(|| {
    GAME_MDD
        .iter()
        .filter(|d| !FOLDER_MDD.iter().any(|f| f.key == d.key))
        .chain(EXTENDED_MDD.iter())
        .collect()
});

/// The keys a list of this type accepts besides [`get_mdd_by_type`]'s,
/// stored only when set, in the order they are written.
pub fn get_sparse_mdd_by_type(r#type: MetaDataListType) -> &'static [&'static MetaDataDecl] {
    match r#type {
        GameMetadata => &GAME_SPARSE_MDD,
        FolderMetadata => &FOLDER_SPARSE_MDD,
    }
}

/// Whether `date` has the shape of [`SCRAPE_DATE_FORMAT`] (`YYYYMMDDTHHMMSS`).
/// Batocera keeps a date whose parsed time is not 0; ES's parser turns
/// any text into some time, so the shape is checked first.
fn is_iso_date(date: &str) -> bool {
    let b = date.as_bytes();
    b.len() == 15 && b[8] == b'T' && b[..8].iter().chain(&b[9..]).all(u8::is_ascii_digit)
}

/// Batocera's `IS_TRIMCHAR`.
fn is_trim_char(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// Batocera's `set` trims a value that both starts and ends with a space,
/// tab or line break.
fn trim_sparse_value(value: &str) -> &str {
    match (value.chars().next(), value.chars().next_back()) {
        (Some(f), Some(l)) if is_trim_char(f) && is_trim_char(l) => {
            value.trim_matches(is_trim_char)
        }
        _ => value,
    }
}

/// `FileData::parsePlayersRange` (Batocera; for player filters and
/// collections, ES's `players` key and default are unchanged): `players`
/// as a `(min, max)` range. `"1-4"` is `(1, 4)`, `"2+"` is `(2, 99999)`, a
/// single number `n` is `(1, n)`; `None` when empty. A part that is not a
/// number counts as 0 (Batocera's `toInteger`).
pub fn parse_players_range(players: &str) -> Option<(i32, i32)> {
    if players.is_empty() {
        return None;
    }

    let key = players.replace('+', "-99999");
    let (min, max) = match key.rfind('-') {
        Some(split) => (to_integer(&key[..split]), &key[split + 1..]),
        None => (1, key.as_str()),
    };
    Some((min, to_integer(max)))
}

/// What an entry of [`MetaDataList`]'s side list holds.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ExtraKey {
    /// A key of [`get_sparse_mdd_by_type`], by index.
    Sparse(u8),
    /// The scrape date of a [`KNOWN_SCRAPERS`] entry, by index.
    Scrap(u8),
    /// A key nobody declares (ES's `set` accepts any key; never written).
    Other(Box<str>),
}

/// An entry of [`MetaDataList`]'s side list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Extra {
    key: ExtraKey,
    value: Box<str>,
}

/// The value of `key` in a side list.
fn find_extra<'a>(list: &'a [Extra], key: &ExtraKey) -> Option<&'a str> {
    list.iter().find(|e| e.key == *key).map(|e| &*e.value)
}

/// Sets the value of `key` in a side list, appending it if new.
fn put_extra(list: &mut Vec<Extra>, key: ExtraKey, value: &str) {
    match list.iter_mut().find(|e| e.key == key) {
        Some(e) => e.value = value.into(),
        None => list.push(Extra {
            key,
            value: value.into(),
        }),
    }
}

/// A side list as stored: `None` when empty (nothing allocated), else one
/// slice shared by the copies of the list (copy on write, like
/// [`Values`]'s string).
fn freeze_extra(list: Vec<Extra>) -> Option<Arc<[Extra]>> {
    (!list.is_empty()).then(|| Arc::from(list))
}

/// A sparse value of declaration `decl` read from a gamelist into a side
/// list (`relative_to`: the folder relative paths start from).
fn load_sparse(
    list: &mut Vec<Extra>,
    decl: &MetaDataDecl,
    key: ExtraKey,
    value: &str,
    relative_to: &str,
) {
    let value = trim_sparse_value(value);
    if value.is_empty() || value == decl.default_value {
        return;
    }
    if decl.r#type == MdPath {
        let value = file_system_util::resolve_relative_path(value, relative_to, true, true);
        put_extra(list, key, &value);
    } else {
        put_extra(list, key, value);
    }
}

thread_local! {
    /// The buffer [`Values::build`] assembles a list's values in before
    /// the one exact-size allocation of their `Arc<str>`.
    static BUILD: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The most keys a declaration list has (games: 18, folders: 13).
const MAX_KEYS: usize = 18;

/// The bytes of an end offset in [`Values`]'s storage.
const END_BYTES: usize = 4;

/// The values of ES's keys of a list (`mMap`), by position in the
/// declaration list: a value equal to its key's default is not stored
/// (the declaration's string is read instead), the others follow each
/// other in one buffer, followed by where each of them ends. One
/// allocation per list, none for a list holding only defaults.
///
/// The buffer is shared by the copies of a list (copy on write): a copy
/// (the metadata of a collection entry, `CollectionFileData`, and its
/// `refreshMetadata`) allocates nothing, and a change builds a new buffer
/// for the list changed only, so each copy keeps ES's value semantics.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Values {
    /// Bit `i`: the `i`-th key has a value of its own (not its default).
    own: u32,
    /// The values of their own end to end, in declaration order, then
    /// where each of them ends in that text ([`END_BYTES`] bytes each,
    /// little endian), last value first: the `k`-th value of its own ends
    /// at the `k`-th offset from the end of the buffer, so it is found
    /// without counting the values. `None` when no key has a value of its
    /// own.
    data: Option<Arc<str>>,
}

impl Values {
    /// The values `values` gives in declaration order, `None` for a
    /// default.
    fn from_values<'a>(values: impl Iterator<Item = Option<&'a str>>) -> Self {
        let mut parts = [""; MAX_KEYS];
        let mut own = 0;
        for (i, value) in values.take(MAX_KEYS).enumerate() {
            if let Some(value) = value {
                parts[i] = value;
                own |= 1 << i;
            }
        }
        Self::build(own, &parts).expect("the values of a list stay below 4 GB")
    }

    /// The values `parts` of the keys of `own` (the others are ignored),
    /// in one allocation; `None` when they reach 4 GB.
    fn build(own: u32, parts: &[&str; MAX_KEYS]) -> Option<Self> {
        if own == 0 {
            return Some(Self::default());
        }
        let own_parts = || {
            parts
                .iter()
                .enumerate()
                .filter(move |(i, _)| own & (1 << i) != 0)
                .map(|(_, &part)| part)
        };
        let count = own.count_ones() as usize;
        let text: usize = own_parts().map(str::len).sum();
        // 28-bit offsets (four 7-bit ASCII bytes keep the buffer UTF-8)
        if text >= 1 << 28 {
            return None;
        }
        let len = text + count * END_BYTES;
        BUILD.with_borrow_mut(|buf| {
            buf.clear();
            buf.reserve(len);
            let mut ends = [0u32; MAX_KEYS];
            for (k, part) in own_parts().enumerate() {
                buf.push_str(part);
                ends[k] = buf.len() as u32;
            }
            // the k-th value's end at the k-th slot from the end
            for &e in ends[..count].iter().rev() {
                for shift in [0, 7, 14, 21] {
                    buf.push(char::from(((e >> shift) & 0x7F) as u8));
                }
            }
            debug_assert_eq!(buf.len(), len);
            Some(Self {
                own,
                data: Some(Arc::from(buf.as_str())),
            })
        })
    }

    /// Where the `k`-th value of its own ends in the text of `data`.
    fn end(data: &str, k: usize) -> usize {
        let at = data.len() - (k + 1) * END_BYTES;
        let b = &data.as_bytes()[at..at + END_BYTES];
        (u32::from(b[0]) | u32::from(b[1]) << 7 | u32::from(b[2]) << 14 | u32::from(b[3]) << 21)
            as usize
    }
    /// The values of their own, end to end.
    #[cfg(test)]
    fn text(&self) -> &str {
        let data = self.data.as_deref().unwrap_or_default();
        let text = data.len() - self.own.count_ones() as usize * END_BYTES;
        &data[..text]
    }

    /// The value of the `i`-th key, `None` when it is its default.
    fn get(&self, i: usize) -> Option<&str> {
        if self.own & (1 << i) == 0 {
            return None;
        }
        let data = self.data.as_deref()?;
        // the values of their own before this one
        let k = (self.own & ((1 << i) - 1)).count_ones() as usize;
        let start = if k == 0 { 0 } else { Self::end(data, k - 1) };
        let value = &data[start..Self::end(data, k)];
        // a `str` slice: two O(1) boundary checks, no UTF-8 scan
        Some(value)
    }

    /// Sets (or, `None`, clears) the value of the `i`-th key. The values
    /// are moved into a buffer of the new size (the copies sharing the old
    /// buffer keep it).
    fn set(&mut self, i: usize, value: Option<&str>) {
        let mut parts = [""; MAX_KEYS];
        for (j, part) in parts.iter_mut().enumerate() {
            if let Some(v) = self.get(j) {
                *part = v;
            }
        }
        let own = match value {
            Some(value) => {
                parts[i] = value;
                self.own | 1 << i
            }
            None => self.own & !(1 << i),
        };
        // the values of a list stay below 4 GB
        if let Some(values) = Self::build(own, &parts) {
            *self = values;
        }
    }
}

/// `class MetaDataList`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaDataList {
    r#type: MetaDataListType,
    /// `mMap`, in the order of [`get_mdd`](Self::get_mdd).
    values: Values,
    /// The sparse keys that are set (Batocera's keys, the game keys of a
    /// folder), the scrape dates and the undeclared keys, in the order
    /// they were set. `None` (unallocated) for an ES-only entry; shared
    /// by the copies of the list (copy on write).
    extra: Option<Arc<[Extra]>>,
    was_changed: bool,
}

impl MetaDataList {
    /// `createFromXML(type, node, relativeTo)`: `node` is a `<game>` or
    /// `<folder>` element of a gamelist.
    ///
    /// ES looks up each declared key with `node.child(key)`; one pass
    /// over the children gives the same values (the first element of each
    /// name), and also reads the sparse keys (Batocera's `loadFromXML`:
    /// values equal to the default are not stored, `<scrap>` elements of
    /// known scrapers with a valid date, the `id` attribute) and migrates
    /// `<hash>` to `crc32` (`migrate`).
    pub fn create_from_xml(r#type: MetaDataListType, node: XmlNode<'_>, relative_to: &str) -> Self {
        Self::create_from_xml_as(r#type, node, relative_to, false)
    }

    /// [`create_from_xml`](Self::create_from_xml), with `batocera` (a
    /// Batocera installation) Batocera's `loadFromXML` rule for ES's keys
    /// too: a value is left out only when it is Batocera's default, so a
    /// value that is ES's default but not Batocera's (`<rating>0</rating>`,
    /// `<players>1</players>`, `<developer>unknown</developer>`...) is kept
    /// as a value of its own, and written back when the entry is rewritten,
    /// as Batocera does ([`batocera_default`]).
    pub fn create_from_xml_as(
        r#type: MetaDataListType,
        node: XmlNode<'_>,
        relative_to: &str,
        batocera: bool,
    ) -> Self {
        let mut mdl = MetaDataList::new(r#type);

        let mdd = mdl.get_mdd();
        let sparse = mdl.get_sparse_mdd();
        let mut hash = None;
        // the side list, stored at once below
        let mut extra = Vec::new();
        // ES's keys found, borrowed from the document (resolved paths
        // excepted), stored at once below
        let mut values: [Option<Cow<'_, str>>; MAX_KEYS] = Default::default();

        for child in node.children() {
            let name = child.name();
            if let Some(i) = decl_index(r#type, name) {
                if values[i].is_some() {
                    continue;
                }
                // if it's a path, resolve relative paths
                let mut value = Cow::Borrowed(child.text().get());
                if mdd[i].r#type == MdPath {
                    value = Cow::Owned(file_system_util::resolve_relative_path(
                        &value,
                        relative_to,
                        true,
                        true,
                    ));
                }
                values[i] = Some(value);
            } else if let Some(i) = sparse
                .iter()
                .position(|d| d.key == name && d.xml == XmlForm::Element)
            {
                // the first element of a name, like ES's keys; one with
                // child elements is not metadata (kept as unknown data)
                let key = ExtraKey::Sparse(i as u8);
                if find_extra(&extra, &key).is_none() && !child.children().any(|c| c.is_element()) {
                    load_sparse(&mut extra, sparse[i], key, child.text().get(), relative_to);
                }
            } else if name == SCRAP_TAG {
                let (Some(scraper), Some(date)) =
                    (child.attribute("name"), child.attribute("date"))
                else {
                    continue;
                };
                let Some(id) = KNOWN_SCRAPERS.iter().position(|s| *s == scraper.value()) else {
                    continue;
                };
                if !is_iso_date(date.value()) {
                    continue;
                }
                let date = time_util::DateTime::from_iso_string(date.value());
                if date.get_time() == 0 {
                    continue;
                }
                put_extra(&mut extra, ExtraKey::Scrap(id as u8), date.get_iso_string());
            } else if name == HASH_TAG && hash.is_none() {
                hash = Some(child.text().get());
            }
        }

        for attribute in node.attributes() {
            let name = attribute.name();
            if let Some(i) = sparse
                .iter()
                .position(|d| d.key == name && d.xml == XmlForm::Attribute)
                && find_extra(&extra, &ExtraKey::Sparse(i as u8)).is_none()
            {
                let key = ExtraKey::Sparse(i as u8);
                load_sparse(&mut extra, sparse[i], key, attribute.value(), relative_to);
            }
        }

        // `mdl.set(key, value)` of every key found: a value equal to the
        // default is stored as the default (on a Batocera installation,
        // unless it is not Batocera's default)
        mdl.values = Values::from_values(mdd.iter().zip(&values).map(|(decl, value)| {
            value.as_deref().filter(|value| {
                *value != decl.default_value
                    || (batocera && batocera_default(decl.key).is_some_and(|b| b != *value))
            })
        }));
        mdl.extra = freeze_extra(extra);

        // Add migration for alternative formats & old tags
        if let Some(hash) = hash
            && mdl.get("crc32").is_empty()
        {
            mdl.set("crc32", hash);
        }

        mdl
    }

    /// Batocera's `loadFromXML` into the metadata a file already has, for
    /// a later entry of the same file in a gamelist: `later` (that entry,
    /// read with Batocera's rule, [`create_from_xml_as`](Self::create_from_xml_as)
    /// with `batocera` set, so that a value at ES's default but not at
    /// Batocera's, `<players>1</players>`, is held) gives the values it
    /// holds, and every key it leaves out, or holds at Batocera's default
    /// (an empty `<genre />` or `<players />`), keeps this list's value.
    /// Batocera never sets a value at its default, so a value of this
    /// list at Batocera's default (an empty `<publisher />` of the first
    /// entry) is the default after the merge, as when no entry holds the
    /// key. Outside a Batocera installation (`batocera` unset), a value
    /// at ES's default is stored as the default, as `create_from_xml`
    /// does. An empty name is the caller's (Batocera sets the name an
    /// entry holds, even empty).
    ///
    /// Batocera clears the scrape dates of the earlier entry; they are
    /// kept here too (`later`'s replacing the same scraper's), since the
    /// rewritten entry is the only one left (see `gamelist`'s
    /// `rewrite_gamelist`).
    pub fn merge(&mut self, later: &MetaDataList, batocera: bool) {
        debug_assert_eq!(self.r#type, later.r#type);
        let mdd = self.get_mdd();
        // the value `list` holds for the `i`-th key, as Batocera sets it
        fn held<'a>(mdd: &[MetaDataDecl], list: &'a MetaDataList, i: usize) -> Option<&'a str> {
            let value = list.values.get(i)?;
            (mdd.get(i).and_then(|d| batocera_default(d.key)) != Some(value)).then_some(value)
        }
        let held = |list, i| held(mdd, list, i);
        let values = Values::from_values((0..MAX_KEYS).map(|i| match held(later, i) {
            Some(value) if !batocera && mdd.get(i).is_some_and(|d| d.default_value == value) => {
                None
            }
            Some(value) => Some(value),
            None => held(self, i),
        }));
        self.values = values;
        for e in later.extras() {
            self.put(e.key.clone(), &e.value);
        }
    }

    /// `appendToXML(parent, ignoreDefaults, relativeTo)`.
    ///
    /// After ES's keys: the sparse keys that are set (elements, or
    /// attributes of `parent`), in [`get_sparse_mdd`](Self::get_sparse_mdd)
    /// order, then the scrape dates.
    pub fn append_to_xml(&self, parent: &mut Element, ignore_defaults: bool, relative_to: &str) {
        let mdd = self.get_mdd();

        for (i, mdd_iter) in mdd.iter().enumerate() {
            // we have this value!
            // if it's just the default (and we ignore defaults), don't write it
            let map_iter = match self.values.get(i) {
                Some(value) => value,
                None if ignore_defaults => continue,
                None => mdd_iter.default_value.as_str(),
            };

            // try and make paths relative if we can
            let value = if mdd_iter.r#type == MdPath {
                Cow::Owned(file_system_util::create_relative_path(
                    map_iter,
                    relative_to,
                    true,
                    true,
                ))
            } else {
                Cow::Borrowed(map_iter)
            };

            // `text().set(value.c_str())`: the value ends at its first NUL
            let value = value.split('\0').next().unwrap_or("");
            parent.append_child(mdd_iter.key).set_text(value);
        }

        if self.extra.is_none() {
            return;
        }

        // sparse values are never their default: written whatever
        // `ignore_defaults`
        for (i, decl) in self.get_sparse_mdd().iter().enumerate() {
            if decl.xml == XmlForm::InMemory {
                continue;
            }
            let Some(value) = self.sparse_value(i) else {
                continue;
            };
            let value = if decl.r#type == MdPath {
                Cow::Owned(file_system_util::create_relative_path(
                    value,
                    relative_to,
                    true,
                    true,
                ))
            } else {
                Cow::Borrowed(value)
            };
            let value = value.split('\0').next().unwrap_or("");
            if decl.xml == XmlForm::Attribute {
                parent.append_attribute(decl.key, value);
            } else {
                parent.append_child(decl.key).set_text(value);
            }
        }

        for (id, scraper) in KNOWN_SCRAPERS.iter().enumerate() {
            if let Some(date) = self.find(&ExtraKey::Scrap(id as u8)) {
                parent
                    .append_child(SCRAP_TAG)
                    .append_attribute("name", *scraper)
                    .append_attribute("date", date);
            }
        }
    }

    /// `MetaDataList(type)`: every declared key with its default.
    pub fn new(r#type: MetaDataListType) -> Self {
        Self {
            r#type,
            values: Values::default(),
            extra: None,
            // ES sets every default through set(), which raises the flag;
            // FileData's constructor resets it
            was_changed: true,
        }
    }

    fn index_of(&self, key: &str) -> Option<usize> {
        decl_index(self.r#type, key)
    }

    fn sparse_index_of(&self, key: &str) -> Option<usize> {
        self.get_sparse_mdd().iter().position(|d| d.key == key)
    }

    /// The value of the `i`-th key of [`get_mdd`](Self::get_mdd).
    fn get_index(&self, i: usize) -> &str {
        self.values
            .get(i)
            .unwrap_or(&self.get_mdd()[i].default_value)
    }

    fn set_index(&mut self, i: usize, value: &str) {
        // an unchanged value is left as stored (a default kept as a value
        // of its own, see `create_from_xml_as`, stays one)
        if self.get_index(i) != value {
            // a default is not stored (read from the declaration)
            let value = Some(value).filter(|v| *v != self.get_mdd()[i].default_value);
            self.values.set(i, value);
        }
        self.was_changed = true;
    }

    /// The side list.
    fn extras(&self) -> &[Extra] {
        self.extra.as_deref().unwrap_or_default()
    }

    /// The side-list value of `key`.
    fn find(&self, key: &ExtraKey) -> Option<&str> {
        find_extra(self.extras(), key)
    }

    /// Sets the side-list value of `key` (no change flag). A value of a
    /// list not shared is replaced in place; otherwise the list gets its
    /// own copy of the side list (copy on write).
    fn put(&mut self, key: ExtraKey, value: &str) {
        if let Some(e) = self
            .extra
            .as_mut()
            .and_then(Arc::get_mut)
            .and_then(|list| list.iter_mut().find(|e| e.key == key))
        {
            e.value = value.into();
            return;
        }
        let mut list = self.extras().to_vec();
        put_extra(&mut list, key, value);
        self.extra = freeze_extra(list);
    }

    /// The value of the `i`-th sparse key, `None` when not set.
    fn sparse_value(&self, i: usize) -> Option<&str> {
        self.find(&ExtraKey::Sparse(i as u8))
    }

    /// Batocera's `set` for a sparse key: the value is trimmed when it
    /// starts and ends with blanks, and an empty or default value removes
    /// the key (Batocera never stores an empty value). Like ES's `set`
    /// (Batocera skips an unchanged value), the list is marked changed,
    /// except for a value computed in memory, which has nothing to save.
    fn set_sparse(&mut self, i: usize, value: &str) {
        let decl = self.get_sparse_mdd()[i];
        let value = trim_sparse_value(value);
        let key = ExtraKey::Sparse(i as u8);
        if value.is_empty() || value == decl.default_value {
            if let Some(p) = self.extras().iter().position(|e| e.key == key) {
                let mut list = self.extras().to_vec();
                list.remove(p);
                self.extra = freeze_extra(list);
            }
        } else {
            self.put(key, value);
        }
        if decl.xml != XmlForm::InMemory {
            self.was_changed = true;
        }
        if decl.key == "parent" {
            crate::app::file_data::versions::changed();
        }
    }

    /// `set(key, value)`.
    ///
    /// A sparse key (see [`get_sparse_mdd`](Self::get_sparse_mdd)) is
    /// trimmed like Batocera does, and removed when empty or set to its
    /// default.
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.set_str(key, &value.into());
    }

    /// [`set`](Self::set) of a borrowed value (no `String` built for it).
    pub fn set_str(&mut self, key: &str, value: &str) {
        if let Some(i) = self.index_of(key) {
            self.set_index(i, value);
        } else if let Some(i) = self.sparse_index_of(key) {
            self.set_sparse(i, value);
        } else {
            self.put(ExtraKey::Other(key.into()), value);
            self.was_changed = true;
        }
    }

    /// `get(key)`.
    ///
    /// A sparse key that is not set gives its default (Batocera).
    /// Panics, like ES's `mMap.at(key)` throws, when `key` is neither
    /// declared nor ever set.
    pub fn get(&self, key: &str) -> &str {
        if let Some(value) = self.get_opt(key) {
            return value;
        }
        match self.sparse_index_of(key) {
            Some(i) => &self.get_sparse_mdd()[i].default_value,
            None => panic!("MetaDataList::get: unknown key \"{key}\""),
        }
    }

    /// The value of `key`, `None` when it is not one of ES's keys of this
    /// type and was never set (where ES's `get` throws, and for a sparse
    /// key that is not set).
    pub fn get_opt(&self, key: &str) -> Option<&str> {
        if let Some(i) = self.index_of(key) {
            return Some(self.get_index(i));
        }
        self.extra.as_ref()?;
        match self.sparse_index_of(key) {
            Some(i) => self.sparse_value(i),
            None => self
                .extras()
                .iter()
                .find(|e| matches!(&e.key, ExtraKey::Other(k) if **k == *key))
                .map(|e| &*e.value),
        }
    }

    /// `getInt(key)`: C `atoi`.
    pub fn get_int(&self, key: &str) -> i32 {
        atoi(self.get(key))
    }

    /// `getFloat(key)`: C `atof` narrowed to `float`.
    pub fn get_float(&self, key: &str) -> f32 {
        atof(self.get(key)) as f32
    }

    /// `wasChanged()`.
    pub fn was_changed(&self) -> bool {
        self.was_changed
    }

    /// `resetChangedFlag()`.
    pub fn reset_changed_flag(&mut self) {
        self.was_changed = false;
    }

    /// Batocera's `setDirty()`: marks the list changed (a replayed
    /// recovery entry must be saved).
    pub fn set_dirty(&mut self) {
        self.was_changed = true;
    }

    /// Whether this list and `other` share their storage (copies not
    /// changed since; tests only).
    #[cfg(test)]
    pub(crate) fn shares_storage_with(&self, other: &MetaDataList) -> bool {
        let same = |a: Option<&Arc<str>>, b: Option<&Arc<str>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let same_extra = match (&self.extra, &other.extra) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same(self.values.data.as_ref(), other.values.data.as_ref()) && same_extra
    }

    /// `getType()`.
    pub fn get_type(&self) -> MetaDataListType {
        self.r#type
    }

    /// `getMDD()`.
    pub fn get_mdd(&self) -> &'static [MetaDataDecl] {
        get_mdd_by_type(self.r#type)
    }

    /// The keys this list stores only when set (Batocera's keys; for a
    /// folder, also the game keys ES does not declare for folders).
    pub fn get_sparse_mdd(&self) -> &'static [&'static MetaDataDecl] {
        get_sparse_mdd_by_type(self.r#type)
    }

    /// The sparse keys that are set, with their values, in the order they
    /// were set.
    pub fn sparse_values(&self) -> impl Iterator<Item = (&'static MetaDataDecl, &str)> {
        let sparse = self.get_sparse_mdd();
        self.extras().iter().filter_map(move |e| match e.key {
            ExtraKey::Sparse(i) => Some((sparse[usize::from(i)], &*e.value)),
            _ => None,
        })
    }

    /// Batocera's `setScrapeDate(scraper)`: records that `scraper` (one of
    /// [`KNOWN_SCRAPERS`], others are ignored) scraped this file at `time`.
    pub fn set_scrape_date(&mut self, scraper: &str, time: time_util::TimeT) {
        let Some(id) = KNOWN_SCRAPERS.iter().position(|s| *s == scraper) else {
            return;
        };
        let date = time_util::time_to_string(time, SCRAPE_DATE_FORMAT);
        self.put(ExtraKey::Scrap(id as u8), &date);
        self.was_changed = true;
    }

    /// Batocera's `getScrapeDate(scraper)`: when `scraper` last scraped
    /// this file, `None` if never.
    pub fn get_scrape_date(&self, scraper: &str) -> Option<time_util::TimeT> {
        let id = KNOWN_SCRAPERS.iter().position(|s| *s == scraper)?;
        let date = self.find(&ExtraKey::Scrap(id as u8))?;
        Some(time_util::string_to_time(date, SCRAPE_DATE_FORMAT))
    }

    /// Whether `element`, a child of the gamelist entry this list replaces,
    /// is rewritten from this list by [`append_to_xml`](Self::append_to_xml)
    /// (so the rewrite drops it): one of ES's keys, a sparse key holding
    /// text (one with child elements is another program's data, never
    /// read), a `<scrap>` of a known scraper, or a `<hash>` migrated to
    /// `crc32`. Other elements are unknown and kept.
    pub fn rewrites_element(&self, element: &Element) -> bool {
        let name = element.name.as_str();
        if self.get_mdd().iter().any(|d| d.key == name)
            || (self
                .get_sparse_mdd()
                .iter()
                .any(|d| d.key == name && d.xml == XmlForm::Element)
                && element.elements().next().is_none())
        {
            return true;
        }
        match name {
            SCRAP_TAG => element
                .attribute("name")
                .is_some_and(|n| KNOWN_SCRAPERS.contains(&n)),
            HASH_TAG => self.get_opt("crc32").is_some(),
            _ => false,
        }
    }

    /// Whether the attribute `name` of the gamelist entry this list
    /// replaces is rewritten from this list (`id`).
    pub fn rewrites_attribute(&self, name: &str) -> bool {
        self.get_sparse_mdd()
            .iter()
            .any(|d| d.key == name && d.xml == XmlForm::Attribute)
    }

    /// Batocera's `importScrappedMetadata(source)`: merges a scraper's
    /// result into this list, following the scraper settings (see
    /// [`ScrapedImportRules::from_settings`]). To be called on the UI
    /// thread.
    pub fn import_scraped_metadata(&mut self, source: &MetaDataList) {
        self.import_scraped_metadata_with(source, &ScrapedImportRules::from_settings());
    }

    /// [`import_scraped_metadata`](Self::import_scraped_metadata) with
    /// explicit rules.
    ///
    /// Every key of this list (ES's, then Batocera's) takes the source's
    /// value, except:
    /// * the statistics (play count, hashes, emulator...) but the
    ///   scraper's game id (`id`);
    /// * what the user sets and no scraper gives: `kidgame`, `tags`,
    ///   `region`, `lang`, `favorite`, `hidden`;
    /// * the name and the description when they must not be overwritten
    ///   (`ScrapeNames`, `ScrapeDescription` off) and are not empty;
    /// * a media the source has none of, or that the rules exclude;
    /// * a rating the source has none of (negative).
    ///
    /// A source name starting with `ZZZ(notgame)` (ScreenScraper's marker
    /// of files that are not games) hides the game.
    ///
    /// Batocera bug fixed: a path key outside Batocera's media list
    /// (`bezel`, `magazine`) was copied even when the source had none,
    /// so scraping a game cleared the bezel or magazine the user had set.
    /// Every path key is now kept when the source has none.
    pub fn import_scraped_metadata_with(
        &mut self,
        source: &MetaDataList,
        rules: &ScrapedImportRules,
    ) {
        let decls = self
            .get_mdd()
            .iter()
            .chain(self.get_sparse_mdd().iter().copied());
        for mdd in decls {
            let key = mdd.key;
            if mdd.is_statistic && key != "id" {
                continue;
            }

            // Not scrapped yet / not scrapped / the user's
            if matches!(
                key,
                "kidgame" | "tags" | "region" | "lang" | "favorite" | "hidden" | "parent"
            ) {
                continue;
            }

            if key == "name" && !rules.overwrite_names && !self.get(key).is_empty() {
                continue;
            }

            if key == "desc" && !rules.overwrite_descriptions && !self.get(key).is_empty() {
                continue;
            }

            if mdd.r#type == MdPath
                && (source.get(key).is_empty() || rules.excluded_media.contains(&key))
            {
                continue;
            }

            if key == "rating" && source.get_float(key) < 0.0 {
                continue;
            }

            let value = source.get(key).to_owned();
            self.set(key, value);
        }

        if source.get("name").starts_with("ZZZ(notgame)") {
            self.set("hidden", "true");
        }
    }
}

/// What [`MetaDataList::import_scraped_metadata_with`] imports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrapedImportRules {
    /// `ScrapeNames`: the scraped name replaces a name already set.
    pub overwrite_names: bool,
    /// `ScrapeDescription`: the scraped description replaces one already
    /// set.
    pub overwrite_descriptions: bool,
    /// The media keys never imported.
    pub excluded_media: Vec<&'static str>,
}

impl Default for ScrapedImportRules {
    fn default() -> Self {
        Self {
            overwrite_names: true,
            overwrite_descriptions: true,
            excluded_media: Vec::new(),
        }
    }
}

impl ScrapedImportRules {
    /// Batocera's rules from the settings: `ScrapeNames`,
    /// `ScrapeDescription`, and, with ScreenScraper as the configured
    /// scraper, the media whose source or switch is off (`ScrapperImageSrc`,
    /// `ScrapperThumbSrc`, `ScrapperLogoSrc`, `ScrapeVideos`, `ScrapeFanart`,
    /// `ScrapeBoxBack`, `ScrapeTitleShot`, `ScrapeMap`, `ScrapeManual`,
    /// `ScrapeCartridge`).
    ///
    /// Batocera quirk: the media exclusions apply only when ScreenScraper
    /// is the configured scraper (the other engines give no media the
    /// settings do not ask for).
    pub fn from_settings() -> Self {
        use crate::core::settings;

        let mut excluded_media = Vec::new();
        if settings::get_string("Scraper") == "ScreenScraper" {
            let sources = [
                ("image", "ScrapperImageSrc"),
                ("thumbnail", "ScrapperThumbSrc"),
                ("marquee", "ScrapperLogoSrc"),
            ];
            for (key, setting) in sources {
                if settings::get_string(setting).is_empty() {
                    excluded_media.push(key);
                }
            }
            let switches = [
                ("video", "ScrapeVideos"),
                ("fanart", "ScrapeFanart"),
                ("boxback", "ScrapeBoxBack"),
                ("titleshot", "ScrapeTitleShot"),
                ("map", "ScrapeMap"),
                ("manual", "ScrapeManual"),
                ("cartridge", "ScrapeCartridge"),
            ];
            for (key, setting) in switches {
                if !settings::get_bool(setting) {
                    excluded_media.push(key);
                }
            }
        }

        Self {
            overwrite_names: settings::get_bool("ScrapeNames"),
            overwrite_descriptions: settings::get_bool("ScrapeDescription"),
            excluded_media,
        }
    }
}

/// C `strtod`: the value and the number of bytes consumed (0 when no
/// conversion could be performed). Like a C string, `s` ends at its first
/// NUL.
pub fn strtod(s: &str) -> (f64, usize) {
    let parsed = crate::core::utils::c_num::strtod(s);
    (parsed.value, parsed.consumed)
}

/// C `atof`.
pub fn atof(s: &str) -> f64 {
    strtod(s).0
}

// MiSTerStation (library index) ---------------------------------------------

impl Values {
    /// The values of the keys of `own` stored as `data` (the text then the
    /// end offsets, see [`Values`]) for a list of `key_count` declarations;
    /// `None` when `data` is not such a buffer.
    fn from_raw(own: u32, data: &str, key_count: usize) -> Option<Self> {
        if own == 0 {
            return data.is_empty().then(Self::default);
        }
        if u32::try_from(key_count)
            .ok()
            .and_then(|k| own.checked_shr(k))
            .unwrap_or(0)
            != 0
        {
            return None;
        }
        let count = own.count_ones() as usize;
        let text = data.len().checked_sub(count * END_BYTES)?;
        if data.as_bytes()[text..].iter().any(|&b| b >= 0x80) {
            return None;
        }
        let mut start = 0;
        for k in 0..count {
            let end = Self::end(data, k);
            if end < start || end > text || !data.is_char_boundary(end) {
                return None;
            }
            start = end;
        }
        (start == text).then(|| Self {
            own,
            data: Some(Arc::from(data)),
        })
    }
}

impl MetaDataList {
    /// Appends the whole state of the list (type, values, side list,
    /// changed flag) to `out`, for the library index.
    pub(crate) fn encode(&self, out: &mut crate::app::library_index::Writer) {
        out.u8(match self.r#type {
            GameMetadata => 0,
            FolderMetadata => 1,
        });
        out.u8(u8::from(self.was_changed));
        out.num(u64::from(self.values.own));
        out.str(self.values.data.as_deref().unwrap_or_default());
        let extras = self.extras();
        out.num(extras.len() as u64);
        for e in extras {
            match &e.key {
                ExtraKey::Sparse(i) => {
                    out.u8(0);
                    out.u8(*i);
                }
                ExtraKey::Scrap(i) => {
                    out.u8(1);
                    out.u8(*i);
                }
                ExtraKey::Other(key) => {
                    out.u8(2);
                    out.str(key);
                }
            }
            out.str(&e.value);
        }
    }

    /// A list [`encode`](Self::encode) wrote; `None` when the data does
    /// not hold one.
    pub(crate) fn decode(r: &mut crate::app::library_index::Reader<'_>) -> Option<Self> {
        let r#type = match r.u8()? {
            0 => GameMetadata,
            1 => FolderMetadata,
            _ => return None,
        };
        let was_changed = r.bool()?;
        let own = r.u32()?;
        let values = Values::from_raw(own, r.str()?, get_mdd_by_type(r#type).len())?;
        let count = r.len()?;
        let sparse = get_sparse_mdd_by_type(r#type).len();
        let mut extra = Vec::with_capacity(count.min(64));
        for _ in 0..count {
            let key = match r.u8()? {
                0 => ExtraKey::Sparse(r.u8().filter(|&i| usize::from(i) < sparse)?),
                1 => ExtraKey::Scrap(r.u8().filter(|&i| usize::from(i) < KNOWN_SCRAPERS.len())?),
                2 => ExtraKey::Other(r.str()?.into()),
                _ => return None,
            };
            extra.push(Extra {
                key,
                value: r.str()?.into(),
            });
        }
        Some(Self {
            r#type,
            values,
            extra: freeze_extra(extra),
            was_changed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::settings;
    use crate::core::utils::pugixml::XmlDocument;
    use crate::core::utils::xml_writer::Document;

    #[test]
    fn declarations() {
        let game = get_mdd_by_type(GameMetadata);
        let keys: Vec<_> = game.iter().map(|d| d.key).collect();
        assert_eq!(
            keys,
            [
                "name",
                "sortname",
                "desc",
                "image",
                "video",
                "marquee",
                "thumbnail",
                "rating",
                "releasedate",
                "developer",
                "publisher",
                "genre",
                "players",
                "favorite",
                "hidden",
                "kidgame",
                "playcount",
                "lastplayed"
            ]
        );
        assert_eq!(game[8].default_value, "not-a-date-time");
        assert_eq!(game[9].default_value, "unknown");
        assert!(game[16].is_statistic && game[17].is_statistic);
        assert_eq!(game[17].r#type, MdTime);

        let folder = get_mdd_by_type(FolderMetadata);
        let keys: Vec<_> = folder.iter().map(|d| d.key).collect();
        // ES quirk: image, thumbnail, video, marquee order differs from games
        assert_eq!(
            keys,
            [
                "name",
                "sortname",
                "desc",
                "image",
                "thumbnail",
                "video",
                "marquee",
                "rating",
                "releasedate",
                "developer",
                "publisher",
                "genre",
                "players"
            ]
        );
        assert_eq!(folder[8].default_value, "19700102");
        assert!(folder[8].is_statistic);
        assert_eq!(folder[12].default_value, "");
    }

    #[test]
    fn defaults_and_changed_flag() {
        let mut md = MetaDataList::new(GameMetadata);
        assert!(md.was_changed());
        md.reset_changed_flag();
        assert_eq!(md.get("developer"), "unknown");
        assert_eq!(md.get_int("players"), 1);
        assert_eq!(md.get_float("rating"), 0.0);
        assert!(!md.was_changed());
        md.set("rating", "0.75");
        assert!(md.was_changed());
        assert_eq!(md.get_float("rating"), 0.75);
        assert_eq!(md.get_type(), GameMetadata);

        // undeclared keys are kept like std::map entries
        md.set("custom", "x");
        assert_eq!(md.get("custom"), "x");
        md.set("custom", "y");
        assert_eq!(md.get("custom"), "y");
    }

    #[test]
    #[should_panic(expected = "unknown key")]
    fn get_unknown_key_panics() {
        MetaDataList::new(FolderMetadata).get("nosuchkey");
    }

    #[test]
    fn extended_declarations() {
        let ext: Vec<_> = get_extended_mdd().iter().map(|d| d.key).collect();
        assert_eq!(
            ext,
            [
                "tags",
                "emulator",
                "core",
                "fanart",
                "titleshot",
                "manual",
                "magazine",
                "map",
                "bezel",
                "cartridge",
                "boxart",
                "boxback",
                "wheel",
                "mix",
                "family",
                "genres",
                "arcadesystemname",
                "crc32",
                "md5",
                "gametime",
                "lang",
                "region",
                "cheevosHash",
                "cheevosId",
                "id",
                "multidisk",
                "parent",
                "defaultversion"
            ]
        );
        // no key of ES's tables is redeclared, and ES's keys are elements
        for d in get_extended_mdd() {
            assert!(!GAME_MDD.iter().any(|g| g.key == d.key), "{}", d.key);
        }
        assert!(GAME_MDD.iter().all(|d| d.xml == XmlForm::Element));
        assert!(FOLDER_MDD.iter().all(|d| d.xml == XmlForm::Element));
        let find = |k: &str| get_extended_mdd().iter().find(|d| d.key == k).unwrap();
        assert_eq!(find("id").xml, XmlForm::Attribute);
        assert_eq!(find("genres").xml, XmlForm::InMemory);
        assert_eq!(find("gametime").default_value, "0");
        assert!(find("gametime").is_statistic);
        assert_eq!(find("fanart").r#type, MdPath);
        assert!(get_extended_mdd().len() < 256);

        // games: Batocera's keys; folders: the game-only keys first
        assert_eq!(get_sparse_mdd_by_type(GameMetadata).len(), ext.len());
        let folder: Vec<_> = get_sparse_mdd_by_type(FolderMetadata)
            .iter()
            .map(|d| d.key)
            .collect();
        assert_eq!(
            folder[..5],
            ["favorite", "hidden", "kidgame", "playcount", "lastplayed"]
        );
        assert_eq!(folder[5..], ext[..]);
    }

    #[test]
    fn no_memory_for_unused_keys() {
        // the values (a bit mask and a shared string), the side list and two
        // bytes: six words; nothing allocated
        let word = std::mem::size_of::<usize>();
        assert!(std::mem::size_of::<MetaDataList>() <= 6 * word);
        assert_eq!(MetaDataList::new(GameMetadata).values.data, None);
        let md = MetaDataList::new(GameMetadata);
        assert_eq!(md.extra, None);

        let mut md = MetaDataList::new(GameMetadata);
        md.set("region", "eu");
        md.set("region", "");
        assert_eq!(md.extra, None);
    }

    /// The end offsets of the header hold any length (several 7-bit
    /// bytes), with values of their own that are empty or not ASCII.
    #[test]
    fn values_of_any_length() {
        let lengths = [0usize, 1, 127, 128, 129, 16_383, 16_384, 70_000];
        let mut md = MetaDataList::new(GameMetadata);
        let mdd = get_mdd_by_type(GameMetadata);
        let mut expected = Vec::new();
        for (i, decl) in mdd.iter().enumerate() {
            let len = lengths[i % lengths.len()];
            // `developer`'s default is "unknown": "" is a value of its own
            let value: String = "é".repeat(len / 2) + &"x".repeat(len % 2);
            md.set(decl.key, &value);
            expected.push(if value == decl.default_value {
                decl.default_value.clone()
            } else {
                value
            });
        }
        for (decl, value) in mdd.iter().zip(&expected) {
            assert_eq!(md.get(decl.key), value, "{}", decl.key);
        }
        md.set("developer", "");
        assert_eq!(md.get("developer"), "");
        assert_eq!(md.get_opt("developer"), Some(""));
        assert_eq!(md.get("desc").len(), expected[2].len());
    }

    /// A copy shares the values and the side list (no allocation) and
    /// behaves as an independent copy: a change to either builds that
    /// list's own storage, the other keeps its values.
    #[test]
    fn copies_share_storage_until_changed() {
        let mut md = MetaDataList::new(GameMetadata);
        md.set("name", "A");
        md.set("desc", "text");
        md.set("md5", "abc");
        md.set("custom", "x");
        md.set_scrape_date("ScreenScraper", 1_000_000);

        let mut copy = md.clone();
        assert!(copy.shares_storage_with(&md));
        assert_eq!(copy, md);

        // a side-list change of a shared list: copied, the original kept
        copy.set("md5", "def");
        assert_eq!(md.get("md5"), "abc");
        assert_eq!(copy.get("md5"), "def");
        assert!(!Arc::ptr_eq(
            md.extra.as_ref().unwrap(),
            copy.extra.as_ref().unwrap()
        ));
        // ... then replaced in place, the list no longer shared
        let before = Arc::as_ptr(copy.extra.as_ref().unwrap());
        copy.set("md5", "ghi");
        assert_eq!(Arc::as_ptr(copy.extra.as_ref().unwrap()), before);
        copy.set("custom", "y");
        assert_eq!(md.get("custom"), "x");
        copy.set("region", "eu");
        assert_eq!(md.get_opt("region"), None);
        copy.set("region", "");
        copy.set("md5", "");
        assert_eq!(md.get("md5"), "abc");

        // a value change: the original keeps its string
        let mut copy = md.clone();
        copy.set("desc", "other");
        assert_eq!(md.get("desc"), "text");
        assert_eq!(copy.get("desc"), "other");
        assert_eq!(copy.get("name"), "A");
        copy.set("name", "");
        copy.set("desc", "");
        assert_eq!(copy.values.data, None);
        assert_eq!(md.get("name"), "A");

        // the changed flag is the list's own
        let mut copy = md.clone();
        md.reset_changed_flag();
        copy.set("rating", "0.5");
        assert!(!md.was_changed());
        assert!(copy.was_changed());
    }

    #[test]
    fn sparse_keys_get_and_set() {
        let mut md = MetaDataList::new(GameMetadata);
        md.reset_changed_flag();
        // defaults, not stored
        assert_eq!(md.get("gametime"), "0");
        assert_eq!(md.get_int("gametime"), 0);
        assert_eq!(md.get("md5"), "");
        assert_eq!(md.get_opt("md5"), None);
        assert_eq!(md.sparse_values().count(), 0);

        // setting the default stores nothing, but every set marks the list
        // changed, like ES's set
        md.set("gametime", "0");
        assert!(md.was_changed());
        assert_eq!(md.extra, None);

        md.set("gametime", "125");
        assert_eq!(md.get_int("gametime"), 125);
        assert_eq!(md.get_opt("gametime"), Some("125"));
        md.reset_changed_flag();
        md.set("gametime", "125");
        assert!(md.was_changed());

        // Batocera trims values that start and end with blanks
        md.set("region", " us \n");
        assert_eq!(md.get("region"), "us");
        md.set("lang", " en");
        assert_eq!(md.get("lang"), " en");

        // back to the default: removed
        md.set("gametime", "0");
        assert_eq!(md.get_opt("gametime"), None);
        let set: Vec<_> = md.sparse_values().map(|(d, v)| (d.key, v)).collect();
        assert_eq!(set, [("region", "us"), ("lang", " en")]);

        // genre ids live in memory only: nothing to save
        md.reset_changed_flag();
        md.set("genres", "256,257");
        assert_eq!(md.get("genres"), "256,257");
        assert!(!md.was_changed());

        // folders accept the game keys and Batocera's
        let mut folder = MetaDataList::new(FolderMetadata);
        assert_eq!(folder.get("hidden"), "false");
        assert_eq!(folder.get_opt("lastplayed"), None);
        folder.set("hidden", "true");
        folder.set("fanart", "/roms/f.png");
        assert_eq!(folder.get("hidden"), "true");
        assert_eq!(folder.get("fanart"), "/roms/f.png");
        // ES's folder keys keep their folder defaults
        assert_eq!(folder.get("players"), "");
    }

    #[test]
    fn players_ranges() {
        assert_eq!(parse_players_range(""), None);
        assert_eq!(parse_players_range("1"), Some((1, 1)));
        assert_eq!(parse_players_range("4"), Some((1, 4)));
        assert_eq!(parse_players_range("1-4"), Some((1, 4)));
        assert_eq!(parse_players_range("2+"), Some((2, 99999)));
        assert_eq!(parse_players_range("2-"), Some((2, 0)));
        assert_eq!(parse_players_range("x"), Some((1, 0)));
        assert_eq!(parse_players_range(" 3 "), Some((1, 3)));
        assert_eq!(parse_players_range("1.5"), Some((1, 1)));
    }

    #[test]
    fn scrape_dates() {
        let mut md = MetaDataList::new(GameMetadata);
        md.reset_changed_flag();
        md.set_scrape_date("Unknown", 1_000_000);
        assert!(!md.was_changed());
        assert_eq!(md.get_scrape_date("Unknown"), None);
        assert_eq!(md.get_scrape_date("ScreenScraper"), None);
        let t = time_util::string_to_time("20240102T030405", SCRAPE_DATE_FORMAT);
        md.set_scrape_date("ScreenScraper", t);
        assert!(md.was_changed());
        assert_eq!(md.get_scrape_date("ScreenScraper"), Some(t));
    }

    #[test]
    fn extended_xml_round_trip() {
        let _home = file_system_util::test_home_lock();
        file_system_util::set_home_path("/home/pi");
        let xml = "<gameList><game id=\"1234\" source=\"ScreenScraper.fr\">\
                   <path>./a.sfc</path><name>A</name>\
                   <md5>abc</md5><fanart>./media/fanart/a.png</fanart>\
                   <region> eu </region><gametime>0</gametime><lang></lang>\
                   <hash>DEADBEEF</hash><genres>256</genres><md5>second</md5>\
                   <scrap name=\"ScreenScraper\" date=\"20240102T030405\"/>\
                   <scrap name=\"Other\" date=\"20240102T030405\"/>\
                   <scrap name=\"TheGamesDB\" date=\"garbage\"/>\
                   <image>./i.png</image><unknowntag>z</unknowntag><manual><p>1</p></manual>\
                   </game></gameList>";
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let game = doc.child("gameList").unwrap().child("game").unwrap();
        let md = MetaDataList::create_from_xml(GameMetadata, game, "/roms/snes");
        assert_eq!(md.get("md5"), "abc", "first element wins, like ES's keys");
        assert_eq!(md.get("fanart"), "/roms/snes/media/fanart/a.png");
        assert_eq!(md.get("region"), "eu");
        assert_eq!(md.get("id"), "1234");
        assert_eq!(md.get("crc32"), "DEADBEEF", "<hash> migrated");
        assert_eq!(md.get_opt("gametime"), None, "default: not stored");
        assert_eq!(md.get_opt("lang"), None);
        assert_eq!(md.get_opt("genres"), None, "not read from gamelists");
        assert_eq!(md.get_opt("manual"), None, "structured: not metadata");
        assert_eq!(md.get("image"), "/roms/snes/i.png");
        assert!(md.get_scrape_date("ScreenScraper").is_some());
        assert_eq!(md.get_scrape_date("TheGamesDB"), None);

        let mut out = Document::new();
        let node = out.append_child("game");
        md.append_to_xml(node, true, "/roms/snes");
        assert_eq!(
            out.save(),
            "<?xml version=\"1.0\"?>\n<game id=\"1234\">\n\t<name>A</name>\n\
             \t<image>./i.png</image>\n\
             \t<fanart>./media/fanart/a.png</fanart>\n\t<crc32>DEADBEEF</crc32>\n\
             \t<md5>abc</md5>\n\t<region>eu</region>\n\
             \t<scrap name=\"ScreenScraper\" date=\"20240102T030405\" />\n</game>\n"
        );

        // what the gamelist rewrite drops from the old entry
        let old = Document::parse(xml).unwrap();
        let old = old.child("gameList").unwrap().child("game").unwrap();
        let rewritten: Vec<_> = old
            .elements()
            .filter(|e| !md.rewrites_element(e))
            .map(|e| {
                format!(
                    "{}{}",
                    e.name,
                    e.attribute("name")
                        .map(|n| format!(":{n}"))
                        .unwrap_or_default()
                )
            })
            .collect();
        assert_eq!(
            rewritten,
            ["path", "genres", "scrap:Other", "unknowntag", "manual"],
            "unknown data is kept"
        );
        assert!(md.rewrites_attribute("id"));
        assert!(!md.rewrites_attribute("source"));

        // an ES-only entry gets no side list and ES's output
        let xml = "<game><name>B</name><genre>x</genre></game>";
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let md = MetaDataList::create_from_xml(GameMetadata, doc.first_child().unwrap(), "/r");
        assert_eq!(md.extra, None);
        // <hash> is kept when there is no crc32 to replace it
        let mut doc = XmlDocument::new();
        assert!(doc.load_string("<game><hash></hash></game>").ok());
        let md = MetaDataList::create_from_xml(GameMetadata, doc.first_child().unwrap(), "/r");
        assert_eq!(md.get_opt("crc32"), None);
        assert!(!md.rewrites_element(&Element::new("hash")));
    }

    #[test]
    fn folder_game_keys_round_trip() {
        let _home = file_system_util::test_home_lock();
        file_system_util::set_home_path("/home/pi");
        let xml = "<folder><path>./sub</path><name>S</name><hidden>true</hidden>\
                   <favorite>false</favorite><playcount>2</playcount></folder>";
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let md = MetaDataList::create_from_xml(FolderMetadata, doc.first_child().unwrap(), "/roms");
        assert_eq!(md.get("hidden"), "true");
        assert_eq!(md.get_opt("favorite"), None, "default: not stored");
        assert_eq!(md.get("playcount"), "2");
        let mut out = Document::new();
        let node = out.append_child("folder");
        md.append_to_xml(node, true, "/roms");
        assert_eq!(
            out.save(),
            "<?xml version=\"1.0\"?>\n<folder>\n\t<name>S</name>\n\
             \t<hidden>true</hidden>\n\t<playcount>2</playcount>\n</folder>\n"
        );
    }

    /// On a Batocera installation a value that is ES's default but not
    /// Batocera's is kept when the entry is rewritten, as Batocera keeps it
    /// (`<rating>0</rating>` and `<players>1</players>` in its gamelists).
    #[test]
    fn batocera_keeps_es_defaults_that_are_not_its_own() {
        let xml = "<game><name>G</name><rating>0</rating><developer>unknown</developer>\
                   <players>1</players><favorite>false</favorite></game>";
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let write = |md: &MetaDataList| {
            let mut out = Document::new();
            md.append_to_xml(out.append_child("game"), true, "/r");
            out.save()
        };
        let node = doc.first_child().unwrap();

        // ES: defaults are not written
        let md = MetaDataList::create_from_xml(GameMetadata, node, "/r");
        assert_eq!(
            write(&md),
            "<?xml version=\"1.0\"?>\n<game>\n\t<name>G</name>\n</game>\n"
        );

        // Batocera: `favorite` false is Batocera's default too
        let kept = "<?xml version=\"1.0\"?>\n<game>\n\t<name>G</name>\n\t<rating>0</rating>\n\
                    \t<developer>unknown</developer>\n\t<players>1</players>\n</game>\n";
        let mut md = MetaDataList::create_from_xml_as(GameMetadata, node, "/r", true);
        assert_eq!(md.get("rating"), "0");
        assert_eq!(write(&md), kept);
        // set to the same value: still kept; to another value and back to
        // ES's default: a default again
        md.set("rating", "0");
        md.set("players", "1");
        assert_eq!(write(&md), kept);
        md.set("players", "2");
        md.set("players", "1");
        assert!(!write(&md).contains("players"));
        assert_eq!(md.get("players"), "1");
    }

    #[test]
    fn c_conversions() {
        assert_eq!(atoi("  42abc"), 42);
        assert_eq!(atoi("-7"), -7);
        assert_eq!(atoi("+3"), 3);
        assert_eq!(atoi(""), 0);
        assert_eq!(atoi("x1"), 0);
        assert_eq!(atoi("1-4"), 1);
        assert_eq!(atof("0.5"), 0.5);
        assert_eq!(atof(" 1e1x"), 10.0);
        assert_eq!(atof("abc"), 0.0);
        assert_eq!(strtod("abc").1, 0);
        assert_eq!(strtod("0.8 stars"), (0.8, 3));
        let long = format!("{}1", "0".repeat(100));
        assert_eq!(atof(&long), 1.0);
    }

    #[test]
    fn create_from_xml_and_append() {
        let _lock = crate::core::test_lock::lock();
        let xml = "<gameList><game><path>./a.sfc</path><name>A</name>\
                   <image>./images/a.png</image><developer>unknown</developer>\
                   <rating>0.6</rating><thumbnail>  </thumbnail><unknowntag>z</unknowntag>\
                   </game></gameList>";
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let game = doc.child("gameList").unwrap().child("game").unwrap();
        let md = MetaDataList::create_from_xml(GameMetadata, game, "/roms/snes");
        assert_eq!(md.get("name"), "A");
        assert_eq!(md.get("image"), "/roms/snes/images/a.png");
        // whitespace-only text is dropped like pugixml does
        assert_eq!(md.get("thumbnail"), "");
        assert_eq!(md.get("publisher"), "unknown");
        assert_eq!(md.get("rating"), "0.6");

        let mut out = Document::new();
        let node = out.append_child("game");
        md.append_to_xml(node, true, "/roms/snes");
        assert_eq!(
            out.save(),
            "<?xml version=\"1.0\"?>\n<game>\n\t<name>A</name>\n\
             \t<image>./images/a.png</image>\n\t<rating>0.6</rating>\n</game>\n"
        );

        let mut out = Document::new();
        let node = out.append_child("folder");
        MetaDataList::new(FolderMetadata).append_to_xml(node, false, "/roms");
        let saved = out.save();
        assert!(saved.contains("\t<releasedate>19700102</releasedate>\n"));
        assert!(saved.contains("\t<name></name>\n"));
    }

    #[test]
    fn path_outside_root_uses_home() {
        let _home = file_system_util::test_home_lock();
        file_system_util::set_home_path("/home/pi");
        let mut md = MetaDataList::new(GameMetadata);
        md.set("image", "/home/pi/media/x.png");
        md.set("video", "/elsewhere/v.mp4");
        let mut out = Document::new();
        let node = out.append_child("game");
        md.append_to_xml(node, true, "/roms/nes");
        let node = out.child("game").unwrap();
        assert_eq!(node.child_text("image"), "~/media/x.png");
        assert_eq!(node.child_text("video"), "/elsewhere/v.mp4");
    }

    #[test]
    fn importing_scraped_metadata() {
        let mut md = MetaDataList::new(GameMetadata);
        md.set("name", "mine");
        md.set("favorite", "true");
        md.set("image", "/a.png");
        md.set("bezel", "/b.png");
        md.set("tags", "LIKED");
        md.set("playcount", "3");
        md.set("rating", "0.8");
        md.set("region", "eu");
        let mut result = MetaDataList::new(GameMetadata);
        result.set("name", "Scraped");
        result.set("desc", "text");
        result.set("playcount", "9");
        result.set("id", "42");
        result.set("md5", "x");
        result.set("family", "Mario");
        result.set("rating", "-1");
        result.set("region", "us");
        md.import_scraped_metadata_with(&result, &ScrapedImportRules::default());
        assert_eq!(md.get("name"), "Scraped");
        assert_eq!(md.get("desc"), "text");
        assert_eq!(md.get("family"), "Mario");
        // the user's flags, tags, statistics, region and media kept
        assert_eq!(md.get("favorite"), "true");
        assert_eq!(md.get("tags"), "LIKED");
        assert_eq!(md.get("playcount"), "3");
        assert_eq!(md.get("region"), "eu");
        assert_eq!(md.get("image"), "/a.png");
        // Batocera bug fixed: a bezel the result has none of is kept
        assert_eq!(md.get("bezel"), "/b.png");
        assert_eq!(md.get("md5"), "");
        // no rating in the result
        assert_eq!(md.get("rating"), "0.8");
        // the scraper's id
        assert_eq!(md.get("id"), "42");

        // names and descriptions kept, excluded media, not-a-game marker
        let rules = ScrapedImportRules {
            overwrite_names: false,
            overwrite_descriptions: false,
            excluded_media: vec!["image"],
        };
        let mut result = MetaDataList::new(GameMetadata);
        result.set("name", "ZZZ(notgame) Bios");
        result.set("desc", "other");
        result.set("image", "/new.png");
        result.set("video", "/v.mp4");
        result.set("rating", "0.5");
        md.import_scraped_metadata_with(&result, &rules);
        assert_eq!(md.get("name"), "Scraped");
        assert_eq!(md.get("desc"), "text");
        assert_eq!(md.get("image"), "/a.png");
        assert_eq!(md.get("video"), "/v.mp4");
        assert_eq!(md.get("rating"), "0.5");
        assert_eq!(md.get("hidden"), "true");
        // an empty name is filled even when names are kept
        let mut empty = MetaDataList::new(GameMetadata);
        empty.import_scraped_metadata_with(&result, &rules);
        assert_eq!(empty.get("name"), "ZZZ(notgame) Bios");
    }

    #[test]
    fn import_rules_from_settings() {
        let _lock = crate::core::test_lock::lock();
        settings::set_string("Scraper", "ScreenScraper");
        settings::set_string("ScrapperImageSrc", "");
        settings::set_bool("ScrapeVideos", true);
        settings::set_bool("ScrapeNames", false);
        let rules = ScrapedImportRules::from_settings();
        assert!(!rules.overwrite_names);
        assert!(rules.overwrite_descriptions);
        assert!(rules.excluded_media.contains(&"image"));
        assert!(!rules.excluded_media.contains(&"video"));
        assert!(rules.excluded_media.contains(&"fanart"));
        assert!(!rules.excluded_media.contains(&"marquee"));

        // other scrapers: no media exclusion
        settings::set_string("Scraper", "TheGamesDB");
        assert!(
            ScrapedImportRules::from_settings()
                .excluded_media
                .is_empty()
        );
    }

    /// The `match` of `decl_index` agrees with the declaration lists.
    #[test]
    fn declaration_index() {
        for r#type in [GameMetadata, FolderMetadata] {
            let mdd = get_mdd_by_type(r#type);
            assert!(mdd.len() <= MAX_KEYS);
            for (i, decl) in mdd.iter().enumerate() {
                assert_eq!(decl_index(r#type, decl.key), Some(i), "{}", decl.key);
            }
            let others = GAME_MDD
                .iter()
                .chain(EXTENDED_MDD.iter())
                .map(|d| d.key)
                .filter(|k| !mdd.iter().any(|d| d.key == *k));
            for key in others.chain(["", "path", "Name", "names", "nam"]) {
                assert_eq!(decl_index(r#type, key), None, "{key}");
            }
        }
    }

    /// The compact values behave like ES's map: every `set` and `get` of
    /// a scripted sequence (values of every length, defaults, empty
    /// strings, keys set twice) gives what a map of strings gives, and the
    /// storage is the same as one built at once.
    #[test]
    fn compact_values_match_a_map() {
        for r#type in [GameMetadata, FolderMetadata] {
            let mdd = get_mdd_by_type(r#type);
            let mut md = MetaDataList::new(r#type);
            let mut map: std::collections::BTreeMap<&str, String> = mdd
                .iter()
                .map(|d| (d.key, d.default_value.clone()))
                .collect();
            let values = ["", "x", "unknown", "0", "a longer value é", "1", "false"];
            let mut step = 0usize;
            for round in 0..5 {
                for (i, decl) in mdd.iter().enumerate() {
                    // a fixed but irregular pattern of keys and values
                    step = (step * 7 + i + round + 3) % 1009;
                    if step.is_multiple_of(3) {
                        continue;
                    }
                    let value = values[step % values.len()].repeat(1 + step % 3);
                    md.set(decl.key, &value);
                    map.insert(decl.key, value);
                    for d in mdd {
                        assert_eq!(md.get(d.key), map[d.key], "{} after {}", d.key, decl.key);
                    }
                }
            }
            // the same storage as a list built at once
            let rebuilt = Values::from_values(
                mdd.iter()
                    .map(|d| Some(map[d.key].as_str()).filter(|v| *v != d.default_value)),
            );
            assert_eq!(md.values, rebuilt);
            assert_eq!(
                md.values.text().len(),
                mdd.iter()
                    .filter(|d| map[d.key] != d.default_value)
                    .map(|d| map[d.key].len())
                    .sum::<usize>()
            );
            // back to the defaults: nothing stored
            for d in mdd {
                md.set(d.key, d.default_value.as_str());
            }
            assert_eq!(md.values, Values::default());
            assert_eq!(md, MetaDataList::new(r#type));
        }
    }

    /// Sorts 10,000 games by name `BENCH_N` times (20 by default; 0
    /// builds the lists only), the comparator reading two values per
    /// compare as the gamelist sorts do (`cargo test --release
    /// bench_sort_by_name -- --ignored --nocapture`; under qemu-arm for an
    /// ARM instruction count).
    #[test]
    #[ignore]
    fn bench_sort_by_name() {
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20);
        let mut seed = 0x2545_F491u32;
        let games: Vec<MetaDataList> = (0..10_000)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let mut md = MetaDataList::new(GameMetadata);
                md.set_str("name", &format!("Game {seed:08x} {i}"));
                md.set_str("desc", "A description of the game, a few words long.");
                md.set_str("image", "./media/images/game.png");
                md.set_str("developer", "Developer");
                md
            })
            .collect();
        let start = std::time::Instant::now();
        for _ in 0..n {
            // the games in their random order again (pointers copied)
            let mut sorted: Vec<&MetaDataList> = games.iter().collect();
            sorted.sort_by(|a, b| {
                crate::core::utils::string_util::compare_ignore_case(a.get("name"), b.get("name"))
            });
            assert!(sorted[0].get("name") <= sorted[1].get("name"));
        }
        println!(
            "{n} sorts: {:.2} ms",
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
}
