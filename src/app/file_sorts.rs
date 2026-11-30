//! Port of `es-app/src/FileSorts.{h,cpp}` (`FileSorts`): the gamelist sort
//! comparators and the table of sort types shown in the gamelist options,
//! with Batocera's sorts and compare (`docs/porting/batocera-sort-filter.md`).
//!
//! Batocera's behavior: names, genres, developers, publishers and systems
//! compare case-insensitively with Batocera's Unicode case table
//! ([`string_util::compare_ignore_case`]; ES upper-cased ASCII only), only
//! the first word of a name is checked against the leading articles, and
//! the table gains file creation date, game time, system + release year
//! and release year + system, each sort with an id (remembered per system)
//! and an icon.
//!
//! The `compare_*` functions are the comparators, line by line, compiled
//! for the tests only: they are the oracle of the keys. To sort,
//! [`FileData::sort`](crate::app::file_data::FileData::sort) computes each
//! file's comparison key once ([`Comparator::key`]) instead of re-reading
//! the metadata, folding names, re-reading the settings and (for the file
//! creation date) calling `stat` twice on every comparison like ES and
//! Batocera: the keys are exactly what the comparators compare, so the
//! order is the same, without allocations or system calls in the
//! comparison loop.
//!
//! The sort algorithm itself is a port of libstdc++'s `std::stable_sort`
//! ([`stable_sort`]): `compareTimesPlayed` is not a strict weak ordering
//! when games and folders are mixed (a folder compares equal to every
//! game), and with such a comparator the result depends on the algorithm.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;

use crate::app::file_data::{FileData, FileDataRef};
use crate::app::meta_data::{GameMetadata, MetaDataList};
use crate::core::settings;
use crate::core::utils::c_num::atoi;
use crate::core::utils::string_util;

/// `FileData::ComparisonFunction`: one of the comparators (a C function
/// pointer in ES).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparator {
    Name,
    Rating,
    TimesPlayed,
    LastPlayed,
    NumPlayers,
    ReleaseDate,
    Genre,
    Developer,
    Publisher,
    System,
    // Batocera
    FileCreationDate,
    GameTime,
    SystemReleaseYear,
    ReleaseYearSystem,
}

/// `FileData::SortType`, with Batocera's id and icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortType {
    /// Batocera's `FileSorts::SortId`, what `<system>.sort` stores.
    pub id: u32,
    pub comparison_function: Comparator,
    pub ascending: bool,
    pub description: &'static str,
    /// An icon-font glyph and a space, shown before the description in
    /// Batocera's sort list.
    pub icon: &'static str,
}

impl SortType {
    const fn new(
        id: u32,
        comparison_function: Comparator,
        ascending: bool,
        description: &'static str,
        icon: &'static str,
    ) -> Self {
        Self {
            id,
            comparison_function,
            ascending,
            description,
            icon,
        }
    }
}

/// Batocera's `FileSorts::SortId` values.
pub mod sort_id {
    pub const FILENAME_ASCENDING: u32 = 0;
    pub const FILENAME_DESCENDING: u32 = 1;
    pub const RATING_ASCENDING: u32 = 2;
    pub const RATING_DESCENDING: u32 = 3;
    pub const TIMESPLAYED_ASCENDING: u32 = 4;
    pub const TIMESPLAYED_DESCENDING: u32 = 5;
    pub const LASTPLAYED_ASCENDING: u32 = 6;
    pub const LASTPLAYED_DESCENDING: u32 = 7;
    pub const NUMBERPLAYERS_ASCENDING: u32 = 8;
    pub const NUMBERPLAYERS_DESCENDING: u32 = 9;
    pub const RELEASEDATE_ASCENDING: u32 = 10;
    pub const RELEASEDATE_DESCENDING: u32 = 11;
    pub const GENRE_ASCENDING: u32 = 12;
    pub const GENRE_DESCENDING: u32 = 13;
    pub const DEVELOPER_ASCENDING: u32 = 14;
    pub const DEVELOPER_DESCENDING: u32 = 15;
    pub const PUBLISHER_ASCENDING: u32 = 16;
    pub const PUBLISHER_DESCENDING: u32 = 17;
    pub const SYSTEM_ASCENDING: u32 = 18;
    pub const SYSTEM_DESCENDING: u32 = 19;
    pub const FILECREATION_DATE_ASCENDING: u32 = 20;
    pub const FILECREATION_DATE_DESCENDING: u32 = 21;
    pub const GAMETIME_ASCENDING: u32 = 22;
    pub const GAMETIME_DESCENDING: u32 = 23;
    pub const SYSTEM_RELEASEDATE_ASCENDING: u32 = 24;
    pub const SYSTEM_RELEASEDATE_DESCENDING: u32 = 25;
    pub const RELEASEDATE_SYSTEM_ASCENDING: u32 = 26;
    pub const RELEASEDATE_SYSTEM_DESCENDING: u32 = 27;
}

use sort_id::*;

// Batocera's icons (FontAwesome code points)
const ICON_ALPHA_ASC: &str = "\u{F15D} ";
const ICON_ALPHA_DESC: &str = "\u{F15E} ";
const ICON_RATING_ASC: &str = "\u{F165} ";
const ICON_RATING_DESC: &str = "\u{F164} ";
const ICON_ASC: &str = "\u{F160} ";
const ICON_DESC: &str = "\u{F161} ";
const ICON_NUMERIC_ASC: &str = "\u{F162} ";
const ICON_NUMERIC_DESC: &str = "\u{F163} ";

/// Batocera's `FileSorts::getSortTypes()`: ES's table (ES's descriptions),
/// then Batocera's sorts, in id order.
#[rustfmt::skip]
pub const ALL_SORT_TYPES: [SortType; 28] = [
    SortType::new(FILENAME_ASCENDING, Comparator::Name, true, "name, ascending", ICON_ALPHA_ASC),
    SortType::new(FILENAME_DESCENDING, Comparator::Name, false, "name, descending", ICON_ALPHA_DESC),
    SortType::new(RATING_ASCENDING, Comparator::Rating, true, "rating, ascending", ICON_RATING_ASC),
    SortType::new(RATING_DESCENDING, Comparator::Rating, false, "rating, descending", ICON_RATING_DESC),
    SortType::new(TIMESPLAYED_ASCENDING, Comparator::TimesPlayed, true, "times played, ascending", ICON_ASC),
    SortType::new(TIMESPLAYED_DESCENDING, Comparator::TimesPlayed, false, "times played, descending", ICON_DESC),
    SortType::new(LASTPLAYED_ASCENDING, Comparator::LastPlayed, true, "last played, ascending", ICON_ASC),
    SortType::new(LASTPLAYED_DESCENDING, Comparator::LastPlayed, false, "last played, descending", ICON_DESC),
    SortType::new(NUMBERPLAYERS_ASCENDING, Comparator::NumPlayers, true, "number players, ascending", ICON_NUMERIC_ASC),
    SortType::new(NUMBERPLAYERS_DESCENDING, Comparator::NumPlayers, false, "number players, descending", ICON_NUMERIC_DESC),
    SortType::new(RELEASEDATE_ASCENDING, Comparator::ReleaseDate, true, "release date, ascending", ICON_ASC),
    SortType::new(RELEASEDATE_DESCENDING, Comparator::ReleaseDate, false, "release date, descending", ICON_DESC),
    SortType::new(GENRE_ASCENDING, Comparator::Genre, true, "genre, ascending", ICON_ALPHA_ASC),
    SortType::new(GENRE_DESCENDING, Comparator::Genre, false, "genre, descending", ICON_ALPHA_DESC),
    SortType::new(DEVELOPER_ASCENDING, Comparator::Developer, true, "developer, ascending", ICON_ALPHA_ASC),
    SortType::new(DEVELOPER_DESCENDING, Comparator::Developer, false, "developer, descending", ICON_ALPHA_DESC),
    SortType::new(PUBLISHER_ASCENDING, Comparator::Publisher, true, "publisher, ascending", ICON_ALPHA_ASC),
    SortType::new(PUBLISHER_DESCENDING, Comparator::Publisher, false, "publisher, descending", ICON_ALPHA_DESC),
    SortType::new(SYSTEM_ASCENDING, Comparator::System, true, "system, ascending", ICON_ALPHA_ASC),
    SortType::new(SYSTEM_DESCENDING, Comparator::System, false, "system, descending", ICON_ALPHA_DESC),
    SortType::new(FILECREATION_DATE_ASCENDING, Comparator::FileCreationDate, true, "file creation date, ascending", ICON_ASC),
    SortType::new(FILECREATION_DATE_DESCENDING, Comparator::FileCreationDate, false, "file creation date, descending", ICON_DESC),
    SortType::new(GAMETIME_ASCENDING, Comparator::GameTime, true, "game time, ascending", ICON_ASC),
    SortType::new(GAMETIME_DESCENDING, Comparator::GameTime, false, "game time, descending", ICON_DESC),
    SortType::new(SYSTEM_RELEASEDATE_ASCENDING, Comparator::SystemReleaseYear, true, "system, release year, ascending", ICON_ASC),
    SortType::new(SYSTEM_RELEASEDATE_DESCENDING, Comparator::SystemReleaseYear, false, "system, release year, descending", ICON_DESC),
    SortType::new(RELEASEDATE_SYSTEM_ASCENDING, Comparator::ReleaseYearSystem, true, "release year, system, ascending", ICON_ASC),
    SortType::new(RELEASEDATE_SYSTEM_DESCENDING, Comparator::ReleaseYearSystem, false, "release year, system, descending", ICON_DESC),
];

/// The number of ES's sort types, the first of [`ALL_SORT_TYPES`].
pub const ES_SORT_TYPE_COUNT: usize = 20;

/// `FileSorts::SortTypes` (`typesArr`): ES's 20 sort types, the ones the
/// reference ES knows.
pub const SORT_TYPES: [SortType; ES_SORT_TYPE_COUNT] = {
    let mut types = [ALL_SORT_TYPES[0]; ES_SORT_TYPE_COUNT];
    let mut i = 0;
    while i < ES_SORT_TYPE_COUNT {
        types[i] = ALL_SORT_TYPES[i];
        i += 1;
    }
    types
};

/// Batocera's `FileSorts::getSortTypes()`: every sort type, ES's then
/// Batocera's.
pub fn get_sort_types() -> &'static [SortType] {
    &ALL_SORT_TYPES
}

/// Batocera's `FileSorts::getSortType(sortId)`: the sort type with this
/// id, the first one (name, ascending) if none.
pub fn get_sort_type(sort_id: u32) -> SortType {
    ALL_SORT_TYPES
        .iter()
        .find(|s| s.id == sort_id)
        .copied()
        .unwrap_or(ALL_SORT_TYPES[0])
}

/// The `<system>.sort` setting: the sort a system's game list uses,
/// remembered across restarts (Batocera's `SystemData::getSortId`).
fn sort_setting(system_name: &str) -> String {
    format!("{system_name}.sort")
}

/// Batocera's `SystemData::getSortId()`: the id of the sort remembered for
/// this system (`<system>.sort`), 0 (name, ascending) when none.
///
/// Batocera bug fixed: an id equal to the number of sorts passed
/// Batocera's `> size()` check and `getSortTypes().at()` threw; any id
/// that is not a sort gives 0.
pub fn get_system_sort_id(system_name: &str) -> u32 {
    let id = settings::get_int_or(&sort_setting(system_name), 0);
    match u32::try_from(id) {
        Ok(id) if (id as usize) < ALL_SORT_TYPES.len() => id,
        _ => 0,
    }
}

/// Batocera's `SystemData::setSortId(sortId)`: remembers the sort of this
/// system's game list; the setting is removed when it is the default
/// (name, ascending), so unused systems add nothing to `es_settings.cfg`.
/// The caller saves the settings (as Batocera's gamelist options do).
pub fn set_system_sort_id(system_name: &str, sort_id: u32) {
    let id = i32::try_from(sort_id).unwrap_or(0);
    settings::set_int_unless_default(&sort_setting(system_name), id, 0);
}

/// The sort type saved for this system (`<system>.sort`), `None` when
/// none is (the setting is not stored, or holds no sort): for the
/// collections, whose default is not always "name, ascending".
pub fn get_saved_system_sort_type(system_name: &str) -> Option<SortType> {
    let id = settings::get_int_or(&sort_setting(system_name), -1);
    u32::try_from(id)
        .ok()
        .filter(|id| (*id as usize) < ALL_SORT_TYPES.len())
        .map(get_sort_type)
}

/// The sort type remembered for this system (see [`get_system_sort_id`]).
pub fn get_system_sort_type(system_name: &str) -> SortType {
    get_sort_type(get_system_sort_id(system_name))
}

//returns if file1 should come before file2
/// `compareName`.
#[cfg(test)]
pub fn compare_name(file1: &FileData, file2: &FileData) -> bool {
    // we compare the actual metadata name, as collection files have the system appended which messes up the order
    let (md1, md2) = (file1.metadata.borrow(), file2.metadata.borrow());
    let name1 = sort_name(&md1);
    let name2 = sort_name(&md2);

    if let Some(articles) = leading_articles() {
        let name1a = strip_leading_article(name1, &articles);
        let name2a = strip_leading_article(name2, &articles);

        return string_util::compare_ignore_case(name1a, name2a) == Ordering::Less;
    }

    string_util::compare_ignore_case(name1, name2) == Ordering::Less
}

/// `FileData::getSortName()`: the sort name, else the name.
///
/// Batocera bug fixed: Batocera falls back to the virtual `getName()`,
/// which for a collection entry has its parenthesis removed and the
/// system appended, the very thing ES's comment above avoids; the
/// metadata name is used, as in ES.
fn sort_name(md: &MetaDataList) -> &str {
    // Try to get sortname first to get precedence over (scraped) name
    let sort_name = md.get("sortname");
    // If empty, fallback to the standard display name
    if sort_name.is_empty() {
        md.get("name")
    } else {
        sort_name
    }
}

/// `stripLeadingArticle(string, articles)`: `string` without its first
/// word when that word is one of the articles (compared
/// case-insensitively), trimmed; unchanged otherwise. Borrowed, no
/// allocation.
///
/// ES bug fixed by Batocera's design: ES removed an article found at the
/// start everywhere in the name ("An American Tail" sorted as
/// "AMERICTAIL") and tried the next articles on the result.
pub fn strip_leading_article<'a>(string: &'a str, articles: &[String]) -> &'a str {
    let candidate = string_util::trim_whitespace(string);
    let Some(index) = candidate.find([' ', '\t', '\r', '\n']) else {
        return string;
    };
    let maybe_article = &candidate[..index];
    for article in articles {
        if string_util::compare_ignore_case(article, maybe_article) == Ordering::Equal {
            // Batocera cuts `article.length()` bytes: the same as the
            // word's length unless a folded letter changes its UTF-8 size
            return string_util::trim_whitespace(&candidate[index..]);
        }
    }
    string
}

/// `compareRating`.
#[cfg(test)]
pub fn compare_rating(file1: &FileData, file2: &FileData) -> bool {
    file1.metadata.borrow().get_float("rating") < file2.metadata.borrow().get_float("rating")
}

/// `compareTimesPlayed`.
#[cfg(test)]
pub fn compare_times_played(file1: &FileData, file2: &FileData) -> bool {
    //only games have playcount metadata
    let (md1, md2) = (file1.metadata.borrow(), file2.metadata.borrow());
    if md1.get_type() == GameMetadata && md2.get_type() == GameMetadata {
        return md1.get_int("playcount") < md2.get_int("playcount");
    }

    false
}

/// `compareGameTime` (Batocera): the total play time of games.
#[cfg(test)]
pub fn compare_game_time(file1: &FileData, file2: &FileData) -> bool {
    //only games have playcount metadata
    let (md1, md2) = (file1.metadata.borrow(), file2.metadata.borrow());
    if md1.get_type() == GameMetadata && md2.get_type() == GameMetadata {
        return game_time(&md1) < game_time(&md2);
    }

    false
}

/// `getInt(MetaDataId::GameTime)`.
fn game_time(md: &MetaDataList) -> i32 {
    atoi(md.get_opt("gametime").unwrap_or(""))
}

/// `compareLastPlayed`.
#[cfg(test)]
pub fn compare_last_played(file1: &FileData, file2: &FileData) -> bool {
    // since it's stored as an ISO string (YYYYMMDDTHHMMSS), we can compare as a string
    // as it's a lot faster than the time casts and then time comparisons
    // ES bug fixed: folders have no "lastplayed", and ES's
    // `mMap.at("lastplayed")` throws std::out_of_range and aborts when a
    // list with folders is sorted by last played. A folder compares as "".
    let (md1, md2) = (file1.metadata.borrow(), file2.metadata.borrow());
    last_played(&md1) < last_played(&md2)
}

/// `metadata.get("lastplayed")`, `""` for folders (see
/// [`compare_last_played`]).
fn last_played(md: &MetaDataList) -> &str {
    md.get_opt("lastplayed").unwrap_or("")
}

/// `compareNumPlayers`.
#[cfg(test)]
pub fn compare_num_players(file1: &FileData, file2: &FileData) -> bool {
    file1.metadata.borrow().get_int("players") < file2.metadata.borrow().get_int("players")
}

/// `get(MetaDataId::ReleaseDate).substr(0, 4)`: the release year, bytes.
fn release_year(md: &MetaDataList) -> &[u8] {
    let date = md.get("releasedate").as_bytes();
    &date[..date.len().min(4)]
}

/// `compareSystemReleaseYear` (Batocera): by system, then release year,
/// then name.
///
/// Batocera quirk kept: the systems are tested for equality exactly but
/// ordered case-insensitively.
#[cfg(test)]
pub fn compare_system_release_year(file1: &FileData, file2: &FileData) -> bool {
    let system1 = file1.get_system_name();
    let system2 = file2.get_system_name();

    if system1 == system2 {
        let (md1, md2) = (file1.metadata.borrow(), file2.metadata.borrow());
        let year1 = release_year(&md1);
        let year2 = release_year(&md2);

        if year1 == year2 {
            return string_util::compare_ignore_case(md1.get("name"), md2.get("name"))
                == Ordering::Less;
        }

        return year1 < year2;
    }
    string_util::compare_ignore_case(&system1, &system2) == Ordering::Less
}

/// `compareReleaseYearSystem` (Batocera): by release year, then system,
/// then name.
#[cfg(test)]
pub fn compare_release_year_system(file1: &FileData, file2: &FileData) -> bool {
    let (md1, md2) = (file1.metadata.borrow(), file2.metadata.borrow());
    let year1 = release_year(&md1);
    let year2 = release_year(&md2);

    if year1 == year2 {
        let system1 = file1.get_system_name();
        let system2 = file2.get_system_name();

        if system1 == system2 {
            return string_util::compare_ignore_case(md1.get("name"), md2.get("name"))
                == Ordering::Less;
        }

        return string_util::compare_ignore_case(&system1, &system2) == Ordering::Less;
    }

    year1 < year2
}

/// `compareReleaseDate`.
#[cfg(test)]
pub fn compare_release_date(file1: &FileData, file2: &FileData) -> bool {
    // since it's stored as an ISO string (YYYYMMDDTHHMMSS), we can compare as a string
    // as it's a lot faster than the time casts and then time comparisons
    file1.metadata.borrow().get("releasedate") < file2.metadata.borrow().get("releasedate")
}

/// `compareFileCreationDate` (Batocera): by the files' `st_ctime`.
///
/// Batocera calls `stat` on both files at every comparison ("As this sort
/// mode is rarely used, don't care about storing date, always ask the file
/// system"); [`Comparator::key`] reads the date once per file instead.
/// Batocera compares the local-time ISO strings of the dates; the seconds
/// compare the same, except across a daylight saving time change.
#[cfg(test)]
pub fn compare_file_creation_date(file1: &FileData, file2: &FileData) -> bool {
    file_creation_date(file1.get_path()) < file_creation_date(file2.get_path())
}

/// `getFileCreationDate(path)`: `st_ctime`, the oldest date when `stat`
/// fails (Batocera's empty `DateTime`).
///
/// Not in Batocera (performance): read once per file for the session
/// (each sort and each displayed list of a system sorted by this
/// comparator otherwise stats every game: 20,000 `stat`s, seconds on a
/// cold SD card). A file changed during the session keeps its first
/// date. Nothing is kept until this sort is used.
fn file_creation_date(path: &str) -> i64 {
    thread_local! {
        static DATES: std::cell::RefCell<HashMap<Box<str>, i64>> =
            std::cell::RefCell::new(HashMap::new());
    }
    if let Some(date) = DATES.with(|d| d.borrow().get(path).copied()) {
        return date;
    }
    let date = std::fs::metadata(path).map_or(i64::MIN, |m| m.ctime());
    DATES.with(|d| d.borrow_mut().insert(path.into(), date));
    date
}

/// `compareGenre`.
#[cfg(test)]
pub fn compare_genre(file1: &FileData, file2: &FileData) -> bool {
    let (md1, md2) = (file1.metadata.borrow(), file2.metadata.borrow());
    string_util::compare_ignore_case(md1.get("genre"), md2.get("genre")) == Ordering::Less
}

/// `compareDeveloper`.
#[cfg(test)]
pub fn compare_developer(file1: &FileData, file2: &FileData) -> bool {
    let (md1, md2) = (file1.metadata.borrow(), file2.metadata.borrow());
    string_util::compare_ignore_case(md1.get("developer"), md2.get("developer")) == Ordering::Less
}

/// `comparePublisher`.
#[cfg(test)]
pub fn compare_publisher(file1: &FileData, file2: &FileData) -> bool {
    let (md1, md2) = (file1.metadata.borrow(), file2.metadata.borrow());
    string_util::compare_ignore_case(md1.get("publisher"), md2.get("publisher")) == Ordering::Less
}

/// `compareSystem`.
#[cfg(test)]
pub fn compare_system(file1: &FileData, file2: &FileData) -> bool {
    let system1 = file1.get_system_name();
    let system2 = file2.get_system_name();
    string_util::compare_ignore_case(&system1, &system2) == Ordering::Less
}

/// The leading articles to ignore when `IgnoreLeadingArticles` is set:
/// ES's `LeadingArticles` setting (`a,an,the` by default), trimmed.
///
/// Batocera reads a translated `"A,AN,THE"` instead; the ES setting keeps
/// `es_settings.cfg` compatible and has the same default.
fn leading_articles() -> Option<Vec<String>> {
    if settings::get_bool("IgnoreLeadingArticles") {
        let articles = settings::get_string("LeadingArticles");
        Some(
            string_util::split_entries(&articles, ',', true)
                .map(string_util::trim_whitespace)
                .filter(|a| !a.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    } else {
        None
    }
}

/// What a comparator compares, computed once per file for a sort. Strings
/// are folded with [`string_util::to_upper`], so comparing them
/// bytewise is [`string_util::compare_ignore_case`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SortKey {
    Str(String),
    Float(f32),
    Int(i32),
    /// `playcount` / `gametime` of games, `None` for folders (never
    /// ordered).
    TimesPlayed(Option<i32>),
    /// `st_ctime`.
    Time(i64),
    /// [`Comparator::SystemReleaseYear`].
    SystemYear(Box<SystemYearKey>),
    /// [`Comparator::ReleaseYearSystem`].
    YearSystem(Box<SystemYearKey>),
}

/// The values the system / release year sorts compare.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SystemYearKey {
    system: String,
    folded_system: String,
    year: [u8; 4],
    year_len: u8,
    folded_name: String,
}

impl SystemYearKey {
    fn new(file: &FileData, md: &MetaDataList) -> Self {
        let system = file.get_system_name();
        let year_bytes = release_year(md);
        let mut year = [0; 4];
        year[..year_bytes.len()].copy_from_slice(year_bytes);
        Self {
            folded_system: string_util::to_upper(&system),
            system,
            year,
            year_len: year_bytes.len() as u8,
            folded_name: string_util::to_upper(md.get("name")),
        }
    }

    fn year(&self) -> &[u8] {
        &self.year[..usize::from(self.year_len)]
    }
}

/// Settings a sort reads once (ES and Batocera read them on every
/// comparison).
pub(crate) struct SortContext {
    articles: Option<Vec<String>>,
}

impl SortContext {
    pub(crate) fn new() -> Self {
        Self {
            articles: leading_articles(),
        }
    }
}

impl Comparator {
    /// `(*comparisonFunction)(file1, file2)`: the test oracle of
    /// [`Self::key`].
    #[cfg(test)]
    pub fn compare(self, file1: &FileData, file2: &FileData) -> bool {
        match self {
            Comparator::Name => compare_name(file1, file2),
            Comparator::Rating => compare_rating(file1, file2),
            Comparator::TimesPlayed => compare_times_played(file1, file2),
            Comparator::LastPlayed => compare_last_played(file1, file2),
            Comparator::NumPlayers => compare_num_players(file1, file2),
            Comparator::ReleaseDate => compare_release_date(file1, file2),
            Comparator::Genre => compare_genre(file1, file2),
            Comparator::Developer => compare_developer(file1, file2),
            Comparator::Publisher => compare_publisher(file1, file2),
            Comparator::System => compare_system(file1, file2),
            Comparator::FileCreationDate => compare_file_creation_date(file1, file2),
            Comparator::GameTime => compare_game_time(file1, file2),
            Comparator::SystemReleaseYear => compare_system_release_year(file1, file2),
            Comparator::ReleaseYearSystem => compare_release_year_system(file1, file2),
        }
    }

    /// The value this comparator compares for `file`.
    pub(crate) fn key(self, file: &FileData, ctx: &SortContext) -> SortKey {
        let md = file.metadata.borrow();
        let folded = |k: &str| SortKey::Str(string_util::to_upper(md.get(k)));
        match self {
            Comparator::Name => {
                let mut name = sort_name(&md);
                if let Some(articles) = &ctx.articles {
                    name = strip_leading_article(name, articles);
                }
                SortKey::Str(string_util::to_upper(name))
            }
            Comparator::Rating => SortKey::Float(md.get_float("rating")),
            Comparator::TimesPlayed => SortKey::TimesPlayed(
                (md.get_type() == GameMetadata).then(|| atoi(md.get("playcount"))),
            ),
            Comparator::GameTime => {
                SortKey::TimesPlayed((md.get_type() == GameMetadata).then(|| game_time(&md)))
            }
            Comparator::LastPlayed => SortKey::Str(last_played(&md).to_owned()),
            Comparator::NumPlayers => SortKey::Int(md.get_int("players")),
            Comparator::ReleaseDate => SortKey::Str(md.get("releasedate").to_owned()),
            Comparator::Genre => folded("genre"),
            Comparator::Developer => folded("developer"),
            Comparator::Publisher => folded("publisher"),
            Comparator::System => {
                drop(md);
                SortKey::Str(string_util::to_upper(&file.get_system_name()))
            }
            Comparator::FileCreationDate => SortKey::Time(file_creation_date(file.get_path())),
            Comparator::SystemReleaseYear => {
                SortKey::SystemYear(Box::new(SystemYearKey::new(file, &md)))
            }
            Comparator::ReleaseYearSystem => {
                SortKey::YearSystem(Box::new(SystemYearKey::new(file, &md)))
            }
        }
    }
}

/// The comparator applied to two keys of the same comparator.
pub(crate) fn key_less(a: &SortKey, b: &SortKey) -> bool {
    match (a, b) {
        (SortKey::Str(a), SortKey::Str(b)) => a < b,
        (SortKey::Float(a), SortKey::Float(b)) => a < b,
        (SortKey::Int(a), SortKey::Int(b)) => a < b,
        (SortKey::TimesPlayed(Some(a)), SortKey::TimesPlayed(Some(b))) => a < b,
        (SortKey::Time(a), SortKey::Time(b)) => a < b,
        (SortKey::SystemYear(a), SortKey::SystemYear(b)) => {
            if a.system == b.system {
                if a.year() == b.year() {
                    return a.folded_name < b.folded_name;
                }
                return a.year() < b.year();
            }
            a.folded_system < b.folded_system
        }
        (SortKey::YearSystem(a), SortKey::YearSystem(b)) => {
            if a.year() == b.year() {
                if a.system == b.system {
                    return a.folded_name < b.folded_name;
                }
                return a.folded_system < b.folded_system;
            }
            a.year() < b.year()
        }
        _ => false,
    }
}

/// The relevance order of Batocera's search results
/// (`FolderData::getChildrenListToDisplay` with a relevance text filter):
/// by score (lower first, see
/// [`FileFilterIndex::show_file_score`](crate::app::file_filter_index::FileFilterIndex::show_file_score)),
/// then by the sort's comparator, always ascending (Batocera ignores
/// `ascending` here). `scores[i]` is the score of `files[i]`.
///
/// Batocera uses `std::sort`, which leaves the order of equal elements
/// unspecified; this sort is stable. Keys are computed once per file.
pub fn sort_by_relevance(files: &mut Vec<FileDataRef>, scores: &[i32], sort_type: &SortType) {
    debug_assert_eq!(files.len(), scores.len());
    let ctx = SortContext::new();
    let comparator = sort_type.comparison_function;
    let keys: Vec<SortKey> = files.iter().map(|f| comparator.key(f, &ctx)).collect();
    let mut order: Vec<u32> = (0..files.len() as u32).collect();
    stable_sort(&mut order, &mut |&a, &b| {
        let (a, b) = (a as usize, b as usize);
        if scores[a] != scores[b] {
            return scores[a] < scores[b];
        }
        key_less(&keys[a], &keys[b])
    });
    let sorted: Vec<FileDataRef> = order.iter().map(|&i| files[i as usize].clone()).collect();
    *files = sorted;
}

/// Whether sorting files of these `keys` (in this order) with
/// [`stable_sort`] and [`key_less`], `ascending` or not as `sort_files`
/// does, would leave them in this order. Not in ES (performance).
///
/// [`stable_sort`] only ever compares an element with one before it in
/// the current order (`less(later, earlier)`), and moves one only when
/// that is true: when no key is less than one before it, nothing moves.
/// For keys of one kind ordered totally (strings, integers, times, play
/// counts of games, ratings that are numbers), that is checked on each
/// pair of neighbours; for the others (folders' play counts, which are
/// never ordered, the system / year keys, a NaN), `false` (the caller
/// sorts).
pub(crate) fn is_in_order(keys: &[SortKey], ascending: bool) -> bool {
    let Some(first) = keys.first() else {
        return true;
    };
    let kind = std::mem::discriminant(first);
    let total = keys.iter().all(|k| {
        std::mem::discriminant(k) == kind
            && match k {
                SortKey::Str(_) | SortKey::Int(_) | SortKey::Time(_) => true,
                SortKey::TimesPlayed(count) => count.is_some(),
                SortKey::Float(f) => !f.is_nan(),
                SortKey::SystemYear(_) | SortKey::YearSystem(_) => false,
            }
    });
    // descending: `stable_sort` runs on the reversed list
    total
        && keys.windows(2).all(|w| {
            if ascending {
                !key_less(&w[1], &w[0])
            } else {
                !key_less(&w[0], &w[1])
            }
        })
}

// libstdc++ std::stable_sort ---------------------------------------------

/// `_S_chunk_size`.
const CHUNK_SIZE: usize = 7;

/// `std::stable_sort(first, last, comp)` as libstdc++ implements it (with
/// its temporary buffer of `(len + 1) / 2` elements): same comparisons in
/// the same order, so the same result even for comparators that are not
/// strict weak orderings.
pub fn stable_sort<T: Copy>(v: &mut [T], less: &mut impl FnMut(&T, &T) -> bool) {
    let n = v.len();
    if n == 0 {
        return;
    }
    let len = n.div_ceil(2);
    let mut buffer = vec![v[0]; len];

    // __stable_sort_adaptive
    let (first, second) = v.split_at_mut(len);
    merge_sort_with_buffer(first, &mut buffer, less);
    merge_sort_with_buffer(second, &mut buffer, less);
    merge_adaptive(v, len, &mut buffer, less);
}

/// `__insertion_sort`.
fn insertion_sort<T: Copy>(v: &mut [T], less: &mut impl FnMut(&T, &T) -> bool) {
    for i in 1..v.len() {
        let val = v[i];
        if less(&val, &v[0]) {
            v.copy_within(0..i, 1);
            v[0] = val;
        } else {
            // __unguarded_linear_insert
            let mut j = i;
            while j > 0 && less(&val, &v[j - 1]) {
                v[j] = v[j - 1];
                j -= 1;
            }
            v[j] = val;
        }
    }
}

/// `__chunk_insertion_sort`.
fn chunk_insertion_sort<T: Copy>(
    v: &mut [T],
    chunk_size: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let mut first = 0;
    while v.len() - first >= chunk_size {
        insertion_sort(&mut v[first..first + chunk_size], less);
        first += chunk_size;
    }
    insertion_sort(&mut v[first..], less);
}

/// `__move_merge`: merges `a` and `b` into `out`.
fn move_merge<T: Copy>(a: &[T], b: &[T], out: &mut [T], less: &mut impl FnMut(&T, &T) -> bool) {
    let (mut i, mut j, mut k) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        if less(&b[j], &a[i]) {
            out[k] = b[j];
            j += 1;
        } else {
            out[k] = a[i];
            i += 1;
        }
        k += 1;
    }
    let rest_a = a.len() - i;
    out[k..k + rest_a].copy_from_slice(&a[i..]);
    k += rest_a;
    out[k..k + b.len() - j].copy_from_slice(&b[j..]);
}

/// `__merge_sort_loop`.
fn merge_sort_loop<T: Copy>(
    src: &[T],
    dst: &mut [T],
    step_size: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let two_step = 2 * step_size;
    let n = src.len();
    let mut first = 0;
    while n - first >= two_step {
        move_merge(
            &src[first..first + step_size],
            &src[first + step_size..first + two_step],
            &mut dst[first..first + two_step],
            less,
        );
        first += two_step;
    }
    let step_size = (n - first).min(step_size);
    move_merge(
        &src[first..first + step_size],
        &src[first + step_size..n],
        &mut dst[first..n],
        less,
    );
}

/// `__merge_sort_with_buffer`.
fn merge_sort_with_buffer<T: Copy>(
    v: &mut [T],
    buffer: &mut [T],
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let len = v.len();
    let buffer = &mut buffer[..len];
    let mut step_size = CHUNK_SIZE;
    chunk_insertion_sort(v, step_size, less);

    while step_size < len {
        merge_sort_loop(v, buffer, step_size, less);
        step_size *= 2;
        merge_sort_loop(buffer, v, step_size, less);
        step_size *= 2;
    }
}

/// `__merge_adaptive` with a buffer large enough for the smaller half.
fn merge_adaptive<T: Copy>(
    v: &mut [T],
    len1: usize,
    buffer: &mut [T],
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let n = v.len();
    let len2 = n - len1;
    if len1 <= len2 {
        // __move_merge_adaptive
        buffer[..len1].copy_from_slice(&v[..len1]);
        let (mut i, mut j, mut k) = (0, len1, 0);
        while i < len1 && j < n {
            if less(&v[j], &buffer[i]) {
                v[k] = v[j];
                j += 1;
            } else {
                v[k] = buffer[i];
                i += 1;
            }
            k += 1;
        }
        v[k..k + len1 - i].copy_from_slice(&buffer[i..len1]);
    } else {
        // __move_merge_adaptive_backward
        buffer[..len2].copy_from_slice(&v[len1..]);
        if len1 == 0 {
            v[n - len2..].copy_from_slice(&buffer[..len2]);
            return;
        }
        if len2 == 0 {
            return;
        }
        let (mut last1, mut last2, mut result) = (len1 - 1, len2 - 1, n);
        loop {
            if less(&buffer[last2], &v[last1]) {
                result -= 1;
                v[result] = v[last1];
                if last1 == 0 {
                    v[result - (last2 + 1)..result].copy_from_slice(&buffer[..=last2]);
                    return;
                }
                last1 -= 1;
            } else {
                result -= 1;
                v[result] = buffer[last2];
                if last2 == 0 {
                    return;
                }
                last2 -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{Rng, SeedableRng, rngs::StdRng};

    #[test]
    fn stable_sort_matches_std_for_strict_orderings() {
        let mut rng = StdRng::seed_from_u64(7);
        for n in 0..300 {
            let v: Vec<(u8, usize)> = (0..n).map(|i| (rng.random_range(0..8), i)).collect();
            let mut ours = v.clone();
            stable_sort(&mut ours, &mut |a, b| a.0 < b.0);
            let mut std = v.clone();
            std.sort_by_key(|e| e.0);
            assert_eq!(ours, std, "n = {n}");
        }
    }

    /// `sort_files`' order of `keys` (indices), sorted for real.
    fn sorted_order(keys: &[SortKey], ascending: bool) -> Vec<u32> {
        let mut order: Vec<u32> = (0..u32::try_from(keys.len()).unwrap()).collect();
        if !ascending {
            order.reverse();
        }
        stable_sort(&mut order, &mut |a, b| {
            key_less(&keys[*a as usize], &keys[*b as usize])
        });
        if !ascending {
            order.reverse();
        }
        order
    }

    /// A list `is_in_order` accepts is one the sort leaves unchanged.
    #[test]
    fn lists_in_order_are_the_ones_the_sort_leaves() {
        let mut rng = StdRng::seed_from_u64(11);
        let mut accepted = 0;
        for n in 0..400 {
            let len = n % 12;
            let kind = n % 4;
            let keys: Vec<SortKey> = (0..len)
                .map(|_| {
                    let v: u8 = rng.random_range(0..4);
                    match kind {
                        0 => SortKey::Str(["A", "B", "BB", "C"][usize::from(v)].to_owned()),
                        1 => SortKey::Int(i32::from(v)),
                        2 => SortKey::TimesPlayed((v != 0 || len % 3 != 0).then_some(i32::from(v))),
                        _ => SortKey::Float(f32::from(v) / 2.0),
                    }
                })
                .collect();
            for ascending in [true, false] {
                let identity: Vec<u32> = (0..len).collect();
                let unchanged = sorted_order(&keys, ascending) == identity;
                if is_in_order(&keys, ascending) {
                    accepted += 1;
                    assert!(unchanged, "{keys:?} {ascending}");
                } else if !matches!(kind, 2) {
                    // keys ordered totally: refused only when the sort
                    // moves something
                    assert!(!unchanged, "{keys:?} {ascending}");
                }
            }
        }
        assert!(accepted > 100);
        // never ordered: folders' play counts, NaN, mixed kinds
        let none = [SortKey::TimesPlayed(Some(1)), SortKey::TimesPlayed(None)];
        assert!(!is_in_order(&none, true));
        assert!(!is_in_order(&[SortKey::Float(f32::NAN)], true));
        assert!(!is_in_order(
            &[SortKey::Int(1), SortKey::Str("A".into())],
            true
        ));
        assert!(is_in_order(&[], false));
    }

    #[test]
    fn stable_sort_with_a_non_strict_comparator() {
        // libstdc++'s result for the times-played comparator with folders
        // (None) mixed in, computed by hand for 3 elements: insertion sort
        // of [5, None, 3] with comp(a, b) = both Some && a < b
        let mut v = [Some(5), None, Some(3)];
        stable_sort(
            &mut v,
            &mut |a: &Option<i32>, b: &Option<i32>| match (a, b) {
                (Some(a), Some(b)) => a < b,
                _ => false,
            },
        );
        // len = 2: [5, None] stays, [3] stays; merge backward: 3 < None is
        // false so 3 stays last; result unchanged
        assert_eq!(v, [Some(5), None, Some(3)]);

        let mut v = [Some(5), Some(3), None];
        stable_sort(
            &mut v,
            &mut |a: &Option<i32>, b: &Option<i32>| match (a, b) {
                (Some(a), Some(b)) => a < b,
                _ => false,
            },
        );
        assert_eq!(v, [Some(3), Some(5), None]);
    }

    #[test]
    fn sort_table() {
        assert_eq!(SORT_TYPES.len(), 20);
        assert_eq!(SORT_TYPES[0].description, "name, ascending");
        assert!(SORT_TYPES[0].ascending);
        assert_eq!(SORT_TYPES[19].comparison_function, Comparator::System);
        assert!(!SORT_TYPES[19].ascending);
        assert_eq!(SORT_TYPES[..], ALL_SORT_TYPES[..ES_SORT_TYPE_COUNT]);

        // Batocera's table: ids in order, ascending then descending
        assert_eq!(get_sort_types().len(), 28);
        for (i, sort) in get_sort_types().iter().enumerate() {
            assert_eq!(sort.id as usize, i);
            assert_eq!(sort.ascending, i % 2 == 0, "{}", sort.description);
            assert!(sort.icon.ends_with(' '));
        }
        assert_eq!(
            get_sort_type(sort_id::GAMETIME_DESCENDING).description,
            "game time, descending"
        );
        assert_eq!(
            get_sort_type(sort_id::RELEASEDATE_SYSTEM_ASCENDING).comparison_function,
            Comparator::ReleaseYearSystem
        );
        assert_eq!(get_sort_type(28), ALL_SORT_TYPES[0]);
    }

    #[test]
    fn leading_article_is_the_first_word_only() {
        let articles = vec!["a".to_owned(), "an".to_owned(), "the".to_owned()];
        // ES removed "AN " everywhere: "AMERICTAIL"
        assert_eq!(
            strip_leading_article("An American Tail", &articles),
            "American Tail"
        );
        assert_eq!(
            strip_leading_article("THE A TEAM OF THE A", &articles),
            "A TEAM OF THE A"
        );
        assert_eq!(strip_leading_article("  the\t Zelda ", &articles), "Zelda");
        // a single word is never an article
        assert_eq!(strip_leading_article("The", &articles), "The");
        assert_eq!(strip_leading_article("  spaced  ", &articles), "  spaced  ");
        assert_eq!(strip_leading_article("Athena", &articles), "Athena");
        assert_eq!(strip_leading_article("Theme Park", &articles), "Theme Park");
    }

    #[test]
    fn system_year_keys() {
        let key = |system: &str, year: &[u8], name: &str| SystemYearKey {
            system: system.to_owned(),
            folded_system: string_util::to_upper(system),
            year: {
                let mut y = [0; 4];
                y[..year.len()].copy_from_slice(year);
                y
            },
            year_len: year.len() as u8,
            folded_name: string_util::to_upper(name),
        };
        let sy = |k: SystemYearKey| SortKey::SystemYear(Box::new(k));
        let ys = |k: SystemYearKey| SortKey::YearSystem(Box::new(k));
        let (a, b, c) = (
            key("snes", b"1991", "Zelda"),
            key("nes", b"1993", "Contra"),
            key("NES", b"1993", "Alpha"),
        );
        // system first
        assert!(key_less(&sy(b.clone()), &sy(a.clone())));
        // year first
        assert!(key_less(&ys(a.clone()), &ys(b.clone())));
        // Batocera quirk: "nes" and "NES" differ but order as equal
        assert!(!key_less(&sy(b.clone()), &sy(c.clone())));
        assert!(!key_less(&sy(c.clone()), &sy(b.clone())));
        assert!(!key_less(&ys(c.clone()), &ys(b.clone())));
        // same system and year: by name
        let d = key("nes", b"1993", "alpha");
        assert!(key_less(&sy(d.clone()), &sy(b.clone())));
        assert!(key_less(&ys(d), &ys(b)));
        // short years compare as bytes
        assert!(key_less(&ys(key("x", b"", "")), &ys(key("x", b"1", ""))));
    }

    /// The keys order the files exactly as the comparators do, for every
    /// sort type, with and without leading articles.
    #[test]
    fn keys_match_comparators() {
        use crate::app::guis::test_util::{Fixture, child};

        let fx = Fixture::new();
        let system = fx.system(
            "nes",
            &[],
            &[
                "a.nes",
                "b.nes",
                "c.nes",
                "d.nes",
                "e.nes",
                "f.nes",
                "g.nes",
                "sub/h.nes",
            ],
        );
        let root = system.get_root_folder().clone();
        let games = [
            (
                "a",
                "An American Tail",
                "",
                "0.5",
                "2",
                "Action",
                "19870101T000000",
                "3",
                "120",
            ),
            (
                "b",
                "été",
                "",
                "0.9",
                "1-4",
                "rpg",
                "19900101T000000",
                "0",
                "x",
            ),
            ("c", "Été 2", "Aaa", "0.5", "4", "Action", "", "10", "5"),
            ("d", "A Game", "", "", "x", "", "19870101T000000", "3", "5"),
            (
                "e",
                "the apple",
                "",
                "nan",
                "2",
                "RPG",
                "20000101T000000",
                "1",
                "",
            ),
            ("f", "Ägypten", "", "1", "2", "éco", "1987", "1", "7"),
            ("g", "ÉCO", "", "0.1", "3", "Éco", "garbage", "-1", "-3"),
        ];
        for (file, name, sortname, rating, players, genre, date, playcount, gametime) in games {
            let game = child(&root, file);
            let mut md = game.metadata.borrow_mut();
            md.set("name", name);
            md.set("sortname", sortname);
            md.set("rating", rating);
            md.set("players", players);
            md.set("genre", genre);
            md.set("developer", genre);
            md.set("publisher", name);
            md.set("releasedate", date);
            md.set("playcount", playcount);
            md.set("gametime", gametime);
        }
        for ignore_articles in [false, true] {
            settings::set_bool("IgnoreLeadingArticles", ignore_articles);
            settings::set_string("LeadingArticles", "a, an,the");
            for sort_type in get_sort_types() {
                if sort_type.comparison_function == Comparator::FileCreationDate {
                    // same ctime for every file: checked below
                    continue;
                }
                let kids: Vec<FileDataRef> = root.get_children().clone();
                let mut order: Vec<usize> = (0..kids.len()).collect();
                let cmp = sort_type.comparison_function;
                if !sort_type.ascending {
                    order.reverse();
                }
                stable_sort(&mut order, &mut |a, b| cmp.compare(&kids[*a], &kids[*b]));
                if !sort_type.ascending {
                    order.reverse();
                }
                let expected: Vec<String> = order.iter().map(|&i| kids[i].get_name()).collect();
                root.sort(sort_type);
                let ours: Vec<String> = root.get_children().iter().map(|f| f.get_name()).collect();
                assert_eq!(
                    ours, expected,
                    "{} ({ignore_articles})",
                    sort_type.description
                );
            }
        }

        settings::set_bool("IgnoreLeadingArticles", true);
        root.sort(&get_sort_type(sort_id::FILENAME_ASCENDING));
        let names: Vec<String> = root.get_children().iter().map(|f| f.get_name()).collect();
        // case-insensitive with Batocera's table: AAA, AMERICAN TAIL,
        // APPLE, GAME, SUB, ÄGYPTEN, ÉCO, ÉTÉ
        assert_eq!(
            names,
            [
                "Été 2",
                "An American Tail",
                "the apple",
                "A Game",
                "sub",
                "Ägypten",
                "ÉCO",
                "été"
            ]
        );
        root.sort(&get_sort_type(sort_id::SYSTEM_RELEASEDATE_ASCENDING));
        let names: Vec<String> = root.get_children().iter().map(|f| f.get_name()).collect();
        // one system: by year ("", the folder's "1970", "1987" x3, "1990",
        // "2000", "garb"), then by name (not the sort name)
        assert_eq!(
            names,
            [
                "Été 2",
                "sub",
                "A Game",
                "An American Tail",
                "Ägypten",
                "été",
                "the apple",
                "ÉCO"
            ]
        );
    }

    #[test]
    fn file_creation_date_reads_each_date_once() {
        use crate::app::guis::test_util::{Fixture, child};

        let fx = Fixture::new();
        let system = fx.system("nes", &[], &["new.nes", "old.nes"]);
        let root = system.get_root_folder().clone();
        let (old, new) = (child(&root, "old"), child(&root, "new"));
        // a missing file is the oldest
        let missing = SortKey::Time(file_creation_date("/nonexistent/x.nes"));
        let ctx = SortContext::new();
        let k_old = Comparator::FileCreationDate.key(&old, &ctx);
        assert!(key_less(&missing, &k_old));
        assert!(!key_less(&k_old, &missing));
        assert_eq!(
            key_less(&k_old, &Comparator::FileCreationDate.key(&new, &ctx)),
            compare_file_creation_date(&old, &new)
        );

        // read once for the session: a file gone keeps its date
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.nes");
        std::fs::write(&path, "").unwrap();
        let path = path.to_str().unwrap();
        let date = file_creation_date(path);
        assert_ne!(date, i64::MIN);
        std::fs::remove_file(path).unwrap();
        assert_eq!(file_creation_date(path), date);
    }

    #[test]
    fn sort_remembered_per_system() {
        let _lock = crate::core::test_lock::lock();
        assert_eq!(get_system_sort_id("snes"), 0);
        set_system_sort_id("snes", sort_id::RATING_DESCENDING);
        assert_eq!(settings::get_int_or("snes.sort", -1), 3);
        assert_eq!(
            get_system_sort_type("snes").description,
            "rating, descending"
        );
        assert_eq!(get_system_sort_id("nes"), 0);
        // the default is not stored
        set_system_sort_id("snes", 0);
        assert_eq!(settings::get_int_or("snes.sort", -1), -1);
        // out of range (Batocera threw on 28)
        settings::set_int("snes.sort", 28);
        assert_eq!(get_system_sort_id("snes"), 0);
        settings::set_int("snes.sort", -2);
        assert_eq!(get_system_sort_id("snes"), 0);
    }

    #[test]
    fn relevance_order() {
        use crate::app::guis::test_util::{Fixture, child};

        let fx = Fixture::new();
        let system = fx.system("nes", &[], &["a.nes", "b.nes", "c.nes"]);
        let root = system.get_root_folder().clone();
        let mut files = vec![child(&root, "c"), child(&root, "b"), child(&root, "a")];
        // descending is ignored: by score, then name ascending
        sort_by_relevance(
            &mut files,
            &[2, 1, 2],
            &get_sort_type(sort_id::FILENAME_DESCENDING),
        );
        let names: Vec<String> = files.iter().map(|f| f.get_name()).collect();
        assert_eq!(names, ["b", "a", "c"]);
    }

    #[test]
    fn key_ordering() {
        assert!(key_less(
            &SortKey::Str("A".into()),
            &SortKey::Str("B".into())
        ));
        assert!(!key_less(&SortKey::Float(f32::NAN), &SortKey::Float(1.0)));
        assert!(!key_less(
            &SortKey::TimesPlayed(None),
            &SortKey::TimesPlayed(Some(1))
        ));
        assert!(key_less(
            &SortKey::TimesPlayed(Some(0)),
            &SortKey::TimesPlayed(Some(1))
        ));
        assert!(key_less(&SortKey::Int(-1), &SortKey::Int(1)));
    }
}
