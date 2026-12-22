//! Port of `es-app/src/FileFilterIndex.{h,cpp}`: per-system indexes of the
//! metadata values games can be filtered on, and the active filters, with
//! Batocera's additions (`docs/porting/batocera-sort-filter.md`):
//!
//! * ES's dimensions (players, publisher / developer, rating, favorite,
//!   hidden, kidgame) indexed as in ES, at load; players also match by
//!   range (a `1-4` game shows under `2`);
//! * the genre dimension on Batocera's normalized genres (owner's
//!   decision): its keys are genre ids (`crate::app::genres`), a game
//!   under each of its recognized genres and their parent genres; a game
//!   whose genre names no known genre has no key;
//! * Batocera's dimensions (family, tag, year, language, region, already
//!   played, achievements, vertical, light gun, wheel, trackball, spinner,
//!   having / missing media) and the genres, indexed lazily: nothing is
//!   computed for them until a menu asks
//!   ([`FileFilterIndex::ensure_extended_index`]);
//! * the text filter (case-insensitive substring, `a,b` = OR, pinyin
//!   initials for Chinese) and the relevance search of FIND SIMILAR GAMES
//!   ([`FileFilterIndex::set_text_filter`], [`FileFilterIndex::show_file_score`]);
//! * dynamic collections: a saved filter evaluated over the games
//!   ([`CollectionFilter`], `<collections>/<name>.xcc`).
//!
//! ES's `FilterDataDecl` holds pointers to the member maps, flags and key
//! lists of each filter type; here those live in one [`FilterState`] per
//! type, reached by type, and the declarations are static.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::{Rc, Weak};

use crate::app::file_data::{FileData, FileType};
use crate::app::genres;
use crate::app::meta_data::parse_players_range;
use crate::app::system_data::SystemData;
use crate::app::views::ui_mode_controller;
use crate::core::locale::{n_, tr};
use crate::core::settings;
use crate::core::utils::file_system_util;
use crate::core::utils::pugixml::{XmlDocument, XmlParseStatus};
use crate::core::utils::string_util;
use crate::core::utils::xml_writer::Document;

const UNKNOWN_LABEL: &str = "UNKNOWN";
const INCLUDE_UNKNOWN: bool = false;

/// `enum FilterIndexType`: ES's types, then Batocera's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterIndexType {
    None,
    GenreFilter,
    PlayerFilter,
    PubdevFilter,
    RatingsFilter,
    FavoritesFilter,
    HiddenFilter,
    KidgameFilter,
    // Batocera
    FamilyFilter,
    TagFilter,
    YearFilter,
    LangFilter,
    RegionFilter,
    PlayedFilter,
    CheevosFilter,
    VerticalFilter,
    LightgunFilter,
    WheelFilter,
    TrackballFilter,
    SpinnerFilter,
    HasMediaFilter,
    MissingMediaFilter,
    DownloadedFilter,
}

use FilterIndexType::*;

/// The number of [`FilterIndexType`] values.
const TYPE_COUNT: usize = 23;

/// ES's types, indexed at load.
const ES_TYPES: [FilterIndexType; 7] = [
    GenreFilter,
    PlayerFilter,
    PubdevFilter,
    RatingsFilter,
    FavoritesFilter,
    HiddenFilter,
    KidgameFilter,
];

/// Batocera's types, indexed on first use.
const BATOCERA_TYPES: [FilterIndexType; 15] = [
    FamilyFilter,
    TagFilter,
    YearFilter,
    LangFilter,
    RegionFilter,
    PlayedFilter,
    CheevosFilter,
    VerticalFilter,
    LightgunFilter,
    WheelFilter,
    TrackballFilter,
    SpinnerFilter,
    HasMediaFilter,
    MissingMediaFilter,
    DownloadedFilter,
];

/// The yes / no types (Batocera offers both values whatever the games).
const BOOL_TYPES: [FilterIndexType; 8] = [
    DownloadedFilter,
    PlayedFilter,
    CheevosFilter,
    VerticalFilter,
    LightgunFilter,
    WheelFilter,
    TrackballFilter,
    SpinnerFilter,
];

/// The media a game can have or miss (Batocera's path metadata), the keys
/// of the HAVING / MISSING MEDIAS filters.
pub const MEDIA_KEYS: [&str; 15] = [
    "image",
    "video",
    "marquee",
    "thumbnail",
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
];

/// The keys offered for a type whatever the games (Batocera's
/// `resetIndex`), not stored until the extended index is built.
fn fixed_keys(r#type: FilterIndexType) -> &'static [&'static str] {
    match r#type {
        HasMediaFilter | MissingMediaFilter => &MEDIA_KEYS,
        t if BOOL_TYPES.contains(&t) => &["FALSE", "TRUE"],
        _ => &[],
    }
}

/// `struct FilterDataDecl` (the pointers to the index state are replaced
/// by [`FileFilterIndex::all_index_keys`], [`FileFilterIndex::is_filtered_by`]
/// and [`FileFilterIndex::current_filtered_keys`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterDataDecl {
    /// type of filter
    pub r#type: FilterIndexType,
    /// primary key in metadata
    pub primary_key: &'static str,
    /// has secondary key for comparison
    pub has_secondary_key: bool,
    /// what's the secondary key
    pub secondary_key: &'static str,
    /// text to show in menu
    pub menu_label: &'static str,
}

const fn decl(
    r#type: FilterIndexType,
    primary_key: &'static str,
    has_secondary_key: bool,
    secondary_key: &'static str,
    menu_label: &'static str,
) -> FilterDataDecl {
    FilterDataDecl {
        r#type,
        primary_key,
        has_secondary_key,
        secondary_key,
        menu_label,
    }
}

/// `filterDecls`: ES's filter menu.
#[rustfmt::skip]
#[cfg(test)]
const FILTER_DECLS: [FilterDataDecl; 7] = [
    //type              //primaryKey    //hasSecondaryKey   //secondaryKey  //menuLabel
    decl(FavoritesFilter, "favorite",   false,              "",             "FAVORITES"),
    decl(GenreFilter,     "genre",      true,               "genre",        "GENRE"),
    decl(PlayerFilter,    "players",    false,              "",             "PLAYERS"),
    decl(PubdevFilter,    "developer",  true,               "publisher",    "PUBLISHER / DEVELOPER"),
    decl(RatingsFilter,   "rating",     false,              "",             "RATING"),
    decl(KidgameFilter,   "kidgame",    false,              "",             "KIDGAME"),
    decl(HiddenFilter,    "hidden",     false,              "",             "HIDDEN"),
];

/// Batocera's filter menu: every type, in Batocera's order (its type ids),
/// ES's HIDDEN kept at the place of Batocera's unused id 8; ES's labels
/// for ES's types.
#[rustfmt::skip]
const ALL_FILTER_DECLS: [FilterDataDecl; 22] = [
    //type                  //primaryKey    //hasSecondaryKey   //secondaryKey  //menuLabel
    decl(GenreFilter,        "genre",        true,               "genre",        n_("GENRE")),
    decl(FamilyFilter,       "family",       false,              "",             n_("FAMILY")),
    decl(PlayerFilter,       "players",      false,              "",             n_("PLAYERS")),
    decl(TagFilter,          "tag",          false,              "tag",          n_("TAG")),
    decl(RatingsFilter,      "rating",       false,              "",             n_("RATING")),
    decl(YearFilter,         "year",         false,              "",             n_("YEAR")),
    decl(KidgameFilter,      "kidgame",      false,              "",             n_("KIDGAME")),
    decl(HiddenFilter,       "hidden",       false,              "",             n_("HIDDEN")),
    decl(PlayedFilter,       "played",       false,              "",             n_("ALREADY PLAYED")),
    decl(LangFilter,         "lang",         false,              "",             n_("LANGUAGE")),
    decl(RegionFilter,       "region",       false,              "",             n_("REGION")),
    decl(FavoritesFilter,    "favorite",     false,              "",             n_("FAVORITES")),
    decl(CheevosFilter,      "cheevos",      false,              "",             n_("HAS ACHIEVEMENTS")),
    decl(VerticalFilter,     "vertical",     false,              "",             n_("VERTICAL")),
    decl(LightgunFilter,     "lightgun",     false,              "",             n_("LIGHTGUN")),
    decl(WheelFilter,        "wheel",        false,              "",             n_("STEERING WHEEL")),
    decl(HasMediaFilter,     "hasMedia",     false,              "",             n_("HAVING MEDIAS")),
    decl(MissingMediaFilter, "missingMedia", false,              "",             n_("MISSING MEDIAS")),
    decl(TrackballFilter,    "trackball",    false,              "",             n_("TRACKBALL")),
    decl(SpinnerFilter,      "spinner",      false,              "",             n_("SPINNER")),
    // (a game on the card, or only on the RomM server)
    decl(DownloadedFilter,   "downloaded",   false,              "",             n_("DOWNLOADED")),
    decl(PubdevFilter,       "developer",    true,               "publisher",    n_("PUBLISHER / DEVELOPER")),
];

/// Game properties other modules know (Batocera's `FileData::hasCheevos`,
/// `isVerticalArcadeGame`, `isLightGunGame`, `isWheelGame`,
/// `isTrackballGame`, `isSpinnerGame`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameTrait {
    Achievements,
    Vertical,
    Lightgun,
    Wheel,
    Trackball,
    Spinner,
}

/// Answers [`GameTrait`] questions (see [`set_game_trait_provider`]).
pub type GameTraitProvider = fn(&FileData, GameTrait) -> bool;

thread_local! {
    static GAME_TRAITS: Cell<Option<GameTraitProvider>> = const { Cell::new(Option::None) };
}

/// Installs the function answering [`GameTrait`] questions: the arcade
/// and controller tables and the RetroAchievements support live in their
/// own modules. Without one, a game has achievements when its
/// `cheevosId` is positive (Batocera also asks whether its system
/// supports them) and no other trait.
pub fn set_game_trait_provider(provider: Option<GameTraitProvider>) {
    GAME_TRAITS.with(|p| p.set(provider));
}

/// Whether `game` has `game_trait`: the registered provider's answer, else
/// the default described at [`set_game_trait_provider`] (`{game:...}`
/// bindings and `md_...` theme elements ask too).
pub fn game_has_trait(game: &FileData, game_trait: GameTrait) -> bool {
    if let Some(provider) = GAME_TRAITS.with(Cell::get) {
        return provider(game, game_trait);
    }
    game_trait == GameTrait::Achievements
        && string_util::to_integer(game.metadata.borrow().get_opt("cheevosId").unwrap_or("")) > 0
}

/// The members of one filter type: `xxxIndexAllKeys`, `filterByXxx` and
/// `xxxIndexFilteredKeys`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct FilterState {
    /// all possible filters for this type
    all_keys: BTreeMap<String, i32>,
    /// is it filtered by this type
    filtered_by: bool,
    /// current keys being filtered for
    filtered_keys: Vec<String>,
}

/// The text filter, parsed once when it is set (Batocera splits and
/// simplifies it again for every game).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct TextFilter {
    /// `mTextFilter`
    text: String,
    /// `mUseRelevency`
    use_relevancy: bool,
    /// the `,`-separated alternatives, trimmed, when the text has a `,`
    tokens: Option<Vec<String>>,
    /// the text has a space (relevance search by words)
    has_space: bool,
    /// the words of the text for the relevance search (`simplify`)
    words: Vec<String>,
    /// the UI language is Chinese: names also match by pinyin initials
    chinese: bool,
}

impl TextFilter {
    fn new(text: &str, use_relevancy: bool) -> Self {
        if text.is_empty() {
            return Self {
                use_relevancy,
                ..Self::default()
            };
        }
        let mut language = crate::core::system_conf::get("system.language");
        if language.is_empty() {
            language = "en_US".to_owned();
        }
        Self {
            text: text.to_owned(),
            use_relevancy,
            tokens: text.contains(',').then(|| {
                string_util::split_entries(text, ',', true)
                    .map(|t| string_util::trim_whitespace(t).to_owned())
                    .collect()
            }),
            has_space: text.contains(' '),
            words: if use_relevancy {
                simplify(text)
            } else {
                Vec::new()
            },
            chinese: language == "zh_CN" || language == "zh_TW",
        }
    }
}

/// The words of a text for the relevance search: lower case, without `:`
/// and `.`, dashes as spaces, without the words of 2 bytes or less and
/// `and`, `not`, `for`, `the`, `les`, `des`.
fn simplify(text: &str) -> Vec<String> {
    let s = string_util::to_lower(text);
    let s = s
        .replace([':', '.'], "")
        .replace(" - ", " ")
        .replace("- ", " ");

    s.split(' ')
        .filter(|v| {
            !(v.is_empty()
                || v.len() <= 2
                || matches!(*v, "and" | "not" | "for" | "the" | "les" | "des"))
        })
        .map(str::to_owned)
        .collect()
}

/// `jw_distance(s1, s2, caseSensitive)`: the Jaro-Winkler similarity of
/// two byte strings, 0 to 1.
///
/// Batocera quirks kept: the transpositions are halved with an integer
/// division, and the prefix bonus counts up to 4 equal leading bytes.
fn jw_distance(s1: &str, s2: &str, case_sensitive: bool) -> f32 {
    // Exit early if either are empty
    if s1.is_empty() || s2.is_empty() {
        return 0.0;
    }

    // Convert to lower if case-sensitive is false
    let (s1, s2) = if case_sensitive {
        (s1.as_bytes().to_vec(), s2.as_bytes().to_vec())
    } else {
        (
            s1.as_bytes().to_ascii_lowercase(),
            s2.as_bytes().to_ascii_lowercase(),
        )
    };

    // Exit early if they're an exact match.
    if s1 == s2 {
        return 1.0;
    }

    let (len1, len2) = (s1.len(), s2.len());
    // `std::max(...) / 2 - 1` in size_t, stored in an int: -1 for 1
    let range = (len1.max(len2) / 2) as i64 - 1;
    let mut s1_matches = vec![false; len1];
    let mut s2_matches = vec![false; len2];
    let mut m: f32 = 0.0;

    for i in 0..len1 {
        let ii = i as i64;
        // Low Value;
        let low = if ii >= range { ii - range } else { 0 };
        // High Value; (`i + range <= s2.length() - 1` compares unsigned)
        let ir = ii + range;
        let high = if ir >= 0 && (ir as u64) <= (len2 - 1) as u64 {
            ir
        } else {
            len2 as i64 - 1
        };

        let mut j = low;
        while j <= high {
            let ju = j as usize;
            if !s1_matches[i] && !s2_matches[ju] && s1[i] == s2[ju] {
                m += 1.0;
                s1_matches[i] = true;
                s2_matches[ju] = true;
                break;
            }
            j += 1;
        }
    }

    // Exit early if no matches were found
    if m == 0.0 {
        return 0.0;
    }

    // Count the transpositions.
    let mut k = 0;
    let mut num_trans: i32 = 0;
    for i in 0..len1 {
        if s1_matches[i] {
            let mut j = k;
            while j < len2 {
                if s2_matches[j] {
                    k = j + 1;
                    break;
                }
                j += 1;
            }

            if Some(&s1[i]) != s2.get(j) {
                num_trans += 1;
            }
        }
    }

    let mut weight = (m / len1 as f32 + m / len2 as f32 + (m - (num_trans / 2) as f32) / m) / 3.0;
    let p: f32 = 0.1;
    if weight > 0.7 {
        let byte = |s: &[u8], i: usize| s.get(i).copied().unwrap_or(0);
        let mut l = 0;
        while byte(&s1, l) == byte(&s2, l) && l < 4 {
            l += 1;
        }

        weight += l as f32 * p * (1.0 - weight);
    }
    weight
}

/// `class FileFilterIndex`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileFilterIndex {
    /// Indexed by `FilterIndexType as usize` (`None` is unused).
    states: [FilterState; TYPE_COUNT],
    /// Batocera's types are indexed (see [`Self::ensure_extended_index`]).
    extended: bool,
    text: TextFilter,
    /// The games not indexed yet (see [`Self::defer_indexing`]).
    deferred: Deferred,
}

/// The folder whose games an index holds without having counted them yet
/// ([`FileFilterIndex::defer_indexing`]).
#[derive(Debug, Clone, Default)]
struct Deferred(Option<Weak<FileData>>);

impl PartialEq for Deferred {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => a.ptr_eq(b),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
}

impl Eq for Deferred {}

impl FileFilterIndex {
    /// `FileFilterIndex()`.
    pub fn new() -> Self {
        // ES calls clearAllFilters() before its declarations exist: no-op
        Self::default()
    }

    fn state(&self, r#type: FilterIndexType) -> &FilterState {
        &self.states[r#type as usize]
    }

    fn state_mut(&mut self, r#type: FilterIndexType) -> &mut FilterState {
        &mut self.states[r#type as usize]
    }

    /// `getFilterDataDecls()`: ES's filter menu (the types ES offers).
    #[cfg(test)]
    pub fn get_filter_data_decls(&self) -> &'static [FilterDataDecl] {
        &FILTER_DECLS
    }

    /// Batocera's `getFilterDataDecls()`: every type, in Batocera's menu
    /// order. Batocera's types have no keys until
    /// [`ensure_extended_index`](Self::ensure_extended_index) runs.
    pub fn get_all_filter_data_decls(&self) -> &'static [FilterDataDecl] {
        &ALL_FILTER_DECLS
    }

    /// `*decl.allIndexKeys`: all possible filters for this type (counted:
    /// [`Self::ensure_indexed`] first).
    pub fn all_index_keys(&self, r#type: FilterIndexType) -> &BTreeMap<String, i32> {
        debug_assert!(!self.is_indexing_deferred());
        &self.state(r#type).all_keys
    }

    /// `*decl.filteredByRef`: is it filtered by this type.
    #[cfg(test)]
    pub fn is_filtered_by(&self, r#type: FilterIndexType) -> bool {
        self.state(r#type).filtered_by
    }

    /// `*decl.currentFilteredKeys`: current keys being filtered for.
    #[cfg(test)]
    pub fn current_filtered_keys(&self, r#type: FilterIndexType) -> &[String] {
        &self.state(r#type).filtered_keys
    }

    /// `getFilter(type)` (Batocera): the keys of an active filter.
    pub fn get_filter(&self, r#type: FilterIndexType) -> Option<&[String]> {
        let state = self.state(r#type);
        (r#type != None && state.filtered_by).then_some(&state.filtered_keys[..])
    }

    /// Not in ES (performance): the index holds the games under `root`
    /// (every game of a system once its gamelist is read, or of an
    /// automatic collection once populated), counted when something first
    /// reads the counts ([`Self::ensure_indexed`]) instead of now. ES
    /// counts every game of every system and of the "all games" and
    /// favorites collections at start-up (10 keys per game, 0.35 s with
    /// 20,000 games on the DE10-Nano), although only the filter menu, the
    /// active filters and the kid and kiosk modes read them. Until then
    /// [`Self::add_to_index`] and [`Self::remove_from_index`] do nothing:
    /// their games are in (or out of) `root`'s tree, which is what is
    /// counted. The counts, once read, are those of ES (a test checks them
    /// after additions, removals and metadata changes).
    ///
    /// Only an index that counts nothing yet is deferred (else this does
    /// nothing: the caller indexes as ES does).
    pub fn defer_indexing(&mut self, root: &Rc<FileData>) -> bool {
        if self.is_indexing_deferred() || self.states.iter().any(|s| !s.all_keys.is_empty()) {
            return false;
        }
        self.deferred = Deferred(Some(Rc::downgrade(root)));
        true
    }

    /// Counts the games of [`Self::defer_indexing`], if not done yet.
    pub fn ensure_indexed(&mut self) {
        let Some(root) = self.deferred.0.take() else {
            return;
        };
        if let Some(root) = root.upgrade() {
            self.index_games(&root);
        }
    }

    /// `indexAllGameFilters(folder)`.
    fn index_games(&mut self, folder: &FileData) {
        for child in folder.get_children().iter() {
            match child.get_type() {
                FileType::Game => self.add_to_index(child),
                FileType::Folder => self.index_games(child),
                other => log::info!("Unknown type: {}", other as u32),
            }
        }
    }

    /// [`Self::ensure_indexed`], chained (tests and menus reading the
    /// counts).
    #[cfg(test)]
    pub fn counted(&mut self) -> &mut Self {
        self.ensure_indexed();
        self
    }

    /// The counts of `index`, counted now into a scratch index when they
    /// are deferred (an import from it then adds what ES's eager counts
    /// would hold).
    fn counted_copy(index: &FileFilterIndex) -> Option<FileFilterIndex> {
        let root = index.deferred.0.as_ref()?.upgrade()?;
        let mut counted = FileFilterIndex::new();
        counted.index_games(&root);
        Some(counted)
    }

    /// Whether the counts are deferred ([`Self::defer_indexing`]).
    pub fn is_indexing_deferred(&self) -> bool {
        self.deferred.0.is_some()
    }

    /// `importIndex(indexToImport)`: adds the counts of another index.
    pub fn import_index(&mut self, index_to_import: &FileFilterIndex) {
        self.ensure_indexed();
        if let Some(counted) = Self::counted_copy(index_to_import) {
            return self.import_index(&counted);
        }
        for t in ES_TYPES.into_iter().chain(BATOCERA_TYPES) {
            let source = &index_to_import.state(t).all_keys;
            let destination = &mut self.state_mut(t).all_keys;
            for (key, count) in source {
                // entry doesn't exist: inserted with the count, else added
                *destination.entry(key.clone()).or_insert(0) += count;
            }
        }
    }

    /// `copyFrom(indexToImport)` (Batocera): the keys, active filters and
    /// text filter of another index, the UI mode filters dropped.
    #[cfg(test)]
    pub fn copy_from(&mut self, index_to_import: &FileFilterIndex) {
        self.deferred = Deferred::default();
        if let Some(mut counted) = Self::counted_copy(index_to_import) {
            // the source's filters and text, with the counts of its games
            counted.text = index_to_import.text.clone();
            for t in ES_TYPES.into_iter().chain(BATOCERA_TYPES) {
                let (from, to) = (index_to_import.state(t), counted.state_mut(t));
                to.filtered_keys = from.filtered_keys.clone();
                to.filtered_by = from.filtered_by;
            }
            return self.copy_from(&counted);
        }
        self.reset_filters();
        self.clear_all_filters();

        self.text = index_to_import.text.clone();

        for t in ES_TYPES.into_iter().chain(BATOCERA_TYPES) {
            let source = index_to_import.state(t);
            let destination = self.state_mut(t);
            for (key, count) in &source.all_keys {
                destination.all_keys.insert(key.clone(), *count);
            }
            for key in &source.filtered_keys {
                if !destination.filtered_keys.contains(key) {
                    destination.filtered_keys.push(key.clone());
                }
            }
            destination.filtered_by = source.filtered_by;
        }
    }

    /// `resetIndex()`.
    ///
    /// Batocera's types are dropped too, and indexed again on next use.
    pub fn reset_index(&mut self) {
        self.deferred = Deferred::default();
        self.clear_all_filters();
        // ES bug fixed: clearIndex() takes the map by value and clears the
        // copy, so the indexes were never cleared: the "custom-collections"
        // bundle, reset then refilled with importIndex() at each
        // collection change, kept the keys of the collections taken out
        // of it and counted the others again.
        for t in ES_TYPES.into_iter().chain(BATOCERA_TYPES) {
            Self::clear_index(&mut self.state_mut(t).all_keys);
        }
        self.extended = false;
    }

    /// Indexes Batocera's types and the genres for the games under `root`,
    /// once (Batocera indexes them with ES's at load, its genre ids
    /// computed for every game as the gamelists load; lean: only when a
    /// menu or editor needs their keys, so the genre table is not loaded
    /// at start). Afterwards [`add_to_index`](Self::add_to_index)
    /// and [`remove_from_index`](Self::remove_from_index) keep them up to
    /// date, until [`reset_index`](Self::reset_index).
    pub fn ensure_extended_index(&mut self, root: &FileData) {
        self.ensure_indexed();
        if self.extended {
            return;
        }
        self.extended = true;
        // Batocera's resetIndex(): the keys offered whatever the games
        for t in BATOCERA_TYPES {
            for key in fixed_keys(t) {
                self.manage_index_entry(t, key, false, false);
            }
        }
        self.index_extended_games(root);
    }

    fn index_extended_games(&mut self, folder: &FileData) {
        for child in folder.get_children().iter() {
            match child.get_type() {
                FileType::Game => self.manage_extended_entries(child, false),
                FileType::Folder => self.index_extended_games(child),
                _ => {}
            }
        }
    }

    /// Whether Batocera's types are indexed.
    #[cfg(test)]
    pub fn is_extended_indexed(&self) -> bool {
        self.extended
    }

    /// `getIndexableKey(game, type, getSecondary)`.
    ///
    /// ES upper-cases and trims the value in two string copies, then trims
    /// the result again; trimming (spaces and tabs) and ASCII upper-casing
    /// commute, so here the value is trimmed in place and copied once,
    /// upper-cased. The keys that are constants (`UNKNOWN`, `TRUE`,
    /// `FALSE`, the star counts) are not copied at all. The same keys as
    /// ES's, checked by a test against ES's steps.
    fn get_indexable_key(
        &self,
        game: &FileData,
        r#type: FilterIndexType,
        get_secondary: bool,
    ) -> Cow<'static, str> {
        if BATOCERA_TYPES.contains(&r#type) {
            return Self::get_batocera_key(game, r#type, get_secondary);
        }
        let md = game.metadata.borrow();
        // `trim(toUpper(value))`
        let upper_trim = |value: &str| -> Cow<'static, str> {
            let value = value.trim_matches([' ', '\t']);
            if value.is_empty() {
                Cow::Borrowed(UNKNOWN_LABEL)
            } else if value.eq_ignore_ascii_case("true") {
                Cow::Borrowed("TRUE")
            } else if value.eq_ignore_ascii_case("false") {
                Cow::Borrowed("FALSE")
            } else {
                Cow::Owned(string_util::to_upper(value))
            }
        };
        let key: Cow<'static, str> = match r#type {
            // ES's genre key (the index and the genre filter use Batocera's
            // genre ids instead, see `manage_genre_entry_in_index`)
            GenreFilter => {
                let genre = md.get("genre").trim_matches([' ', '\t']);
                if get_secondary && !genre.is_empty() {
                    // getline(f, newKey, '/')
                    let new_key = genre.split('/').next().unwrap_or("");
                    if !new_key.is_empty() && new_key != genre {
                        upper_trim(new_key)
                    } else {
                        Cow::Borrowed(UNKNOWN_LABEL)
                    }
                } else {
                    upper_trim(genre)
                }
            }
            PlayerFilter if !get_secondary => {
                let players = md.get("players").trim_matches([' ', '\t']);
                if players.is_empty() {
                    Cow::Borrowed(UNKNOWN_LABEL)
                } else {
                    Cow::Owned(players.to_owned())
                }
            }
            PubdevFilter => {
                let publisher = md.get("publisher").trim_matches([' ', '\t']);

                if (get_secondary && !publisher.is_empty())
                    || (!get_secondary && publisher.is_empty())
                {
                    upper_trim(md.get("developer"))
                } else {
                    upper_trim(publisher)
                }
            }
            RatingsFilter if !get_secondary => {
                let rating_string = md.get("rating");
                if rating_string.is_empty() {
                    Cow::Borrowed(UNKNOWN_LABEL)
                } else {
                    // std::stod: leading spaces, longest number prefix
                    match crate::app::meta_data::strtod(rating_string) {
                        (_, 0) => {
                            // ES bug fixed: std::stod throws
                            // std::invalid_argument, which the
                            // `catch (int)` does not catch, and ES
                            // aborts. The rating is ignored instead.
                            log::error!(
                                "Error parsing Rating (invalid value, exception nr.): {rating_string}, 0"
                            );
                            Cow::Borrowed(UNKNOWN_LABEL)
                        }
                        (value, _) => {
                            let mut rating_number = (value * 5.0 + 0.5) as i32;
                            if rating_number < 0 {
                                rating_number = 0;
                            }

                            const STARS: [&str; 6] =
                                ["", "1 STARS", "2 STARS", "3 STARS", "4 STARS", "5 STARS"];
                            match rating_number {
                                // "0 STARS" is unknown
                                0 => Cow::Borrowed(UNKNOWN_LABEL),
                                1..=5 => Cow::Borrowed(STARS[rating_number as usize]),
                                _ => Cow::Owned(rating_number.to_string() + " STARS"),
                            }
                        }
                    }
                }
            }
            PlayerFilter | RatingsFilter => Cow::Borrowed(UNKNOWN_LABEL),
            FavoritesFilter | HiddenFilter | KidgameFilter => {
                if game.get_type() != FileType::Game {
                    return Cow::Borrowed("FALSE");
                }
                upper_trim(md.get(match r#type {
                    FavoritesFilter => "favorite",
                    HiddenFilter => "hidden",
                    _ => "kidgame",
                }))
            }
            _ => {
                log::warn!("Unknown Filter type:{}", r#type as i32);
                Cow::Borrowed(UNKNOWN_LABEL)
            }
        };
        key
    }

    /// Batocera's `getIndexableKey` for its types: the metadata value,
    /// upper-cased with Batocera's Unicode table, `UNKNOWN` when empty.
    fn get_batocera_key(
        game: &FileData,
        r#type: FilterIndexType,
        get_secondary: bool,
    ) -> Cow<'static, str> {
        let is_game = game.get_type() == FileType::Game;
        let flag = |game_trait| {
            if is_game && game_has_trait(game, game_trait) {
                "TRUE"
            } else {
                "FALSE"
            }
        };
        let md = game.metadata.borrow();
        let value = |k: &str| md.get_opt(k).unwrap_or("");
        let key: Cow<'_, str> = match r#type {
            // no secondary key for these
            _ if get_secondary && r#type != PlayedFilter => Cow::Borrowed(""),
            LangFilter => Cow::Borrowed(value("lang")),
            RegionFilter => Cow::Borrowed(value("region")),
            FamilyFilter => Cow::Borrowed(value("family")),
            TagFilter => Cow::Borrowed(value("tags")),
            YearFilter => {
                let date = value("releasedate").as_bytes();
                if date.len() >= 4 && (b'1'..=b'2').contains(&date[0]) {
                    String::from_utf8_lossy(&date[..4])
                } else {
                    Cow::Borrowed("")
                }
            }
            PlayedFilter => {
                return Cow::Borrowed(if string_util::to_integer(value("playcount")) == 0 {
                    "FALSE"
                } else {
                    "TRUE"
                });
            }
            CheevosFilter => return Cow::Borrowed(flag(GameTrait::Achievements)),
            VerticalFilter => return Cow::Borrowed(flag(GameTrait::Vertical)),
            LightgunFilter => return Cow::Borrowed(flag(GameTrait::Lightgun)),
            WheelFilter => return Cow::Borrowed(flag(GameTrait::Wheel)),
            TrackballFilter => return Cow::Borrowed(flag(GameTrait::Trackball)),
            SpinnerFilter => return Cow::Borrowed(flag(GameTrait::Spinner)),
            DownloadedFilter => {
                return Cow::Borrowed(if is_game && game.is_remote() {
                    "FALSE"
                } else {
                    "TRUE"
                });
            }
            _ => Cow::Borrowed(""),
        };

        if key.is_empty() {
            return Cow::Borrowed(UNKNOWN_LABEL);
        }

        Cow::Owned(string_util::to_upper(&key))
    }

    /// `addToIndex(game)` (nothing while deferred: see
    /// [`Self::defer_indexing`]).
    pub fn add_to_index(&mut self, game: &FileData) {
        if self.is_indexing_deferred() {
            return;
        }
        // (the genres are indexed with Batocera's types, below)
        self.manage_player_entry_in_index(game, false);
        self.manage_pub_dev_entry_in_index(game, false);
        self.manage_ratings_entry_in_index(game, false);
        self.manage_favorites_entry_in_index(game, false);
        self.manage_hidden_entry_in_index(game, false);
        self.manage_kid_game_entry_in_index(game, false);
        if self.extended {
            self.manage_extended_entries(game, false);
        }
    }

    /// `removeFromIndex(game)` (nothing while deferred).
    pub fn remove_from_index(&mut self, game: &FileData) {
        if self.is_indexing_deferred() {
            return;
        }
        self.manage_player_entry_in_index(game, true);
        self.manage_pub_dev_entry_in_index(game, true);
        self.manage_ratings_entry_in_index(game, true);
        self.manage_favorites_entry_in_index(game, true);
        self.manage_hidden_entry_in_index(game, true);
        self.manage_kid_game_entry_in_index(game, true);
        if self.extended {
            self.manage_extended_entries(game, true);
        }
    }

    /// Batocera's `manageGenreEntryInIndex`, `manageFamilyEntryInIndex`,
    /// `manageYearEntryInIndex`, `manageLangEntryInIndex`,
    /// `manageRegionEntryInIndex`, and the tags.
    ///
    /// Lean: Batocera's `addToIndex` first detects the language and region
    /// from the file name and writes them to the metadata (gamelists
    /// rewritten on exit); the stored metadata is indexed as it is.
    fn manage_extended_entries(&mut self, game: &FileData, remove: bool) {
        self.manage_genre_entry_in_index(game, remove);

        // manageFamilyEntryInIndex
        let key = self.get_indexable_key(game, FamilyFilter, false);
        if !key.is_empty() && key != UNKNOWN_LABEL {
            self.manage_index_entry(FamilyFilter, &key, remove, false);
        }

        // manageYearEntryInIndex
        let key = self.get_indexable_key(game, YearFilter, false);
        self.manage_index_entry(YearFilter, &key, remove, false);

        // manageLangEntryInIndex, manageRegionEntryInIndex
        for t in [LangFilter, RegionFilter] {
            let key = self.get_indexable_key(game, t, false);
            if key.is_empty() || key == UNKNOWN_LABEL {
                self.manage_index_entry(t, UNKNOWN_LABEL, remove, true);
            } else {
                for val in string_util::split_entries(&key, ',', false) {
                    self.manage_index_entry(t, val, remove, false);
                }
            }
        }

        // Batocera offers its fixed list of tags (`FileTag::Values()`);
        // until that list is ported the tags of the games are offered
        let key = self.get_indexable_key(game, TagFilter, false);
        if key != UNKNOWN_LABEL {
            for val in string_util::split_entries(&key, ',', true) {
                let val = string_util::trim_whitespace(val);
                if !val.is_empty() {
                    self.manage_index_entry(TagFilter, val, remove, false);
                }
            }
        }
    }

    /// Whether `key` can be filtered on for this type: in the index, or
    /// one of the keys Batocera always offers.
    fn is_known_key(&self, r#type: FilterIndexType, key: &str) -> bool {
        self.state(r#type).all_keys.contains_key(key) || fixed_keys(r#type).contains(&key)
    }

    /// `setFilter(type, values)`.
    ///
    /// ES quirk: the type counts as filtered as soon as `values` is not
    /// empty, even when none of the values is in the index (nothing is
    /// shown then).
    pub fn set_filter(&mut self, r#type: FilterIndexType, values: &[String]) {
        // (the keys are checked against the counts)
        self.ensure_indexed();
        // test if it exists before setting
        if r#type == None {
            self.clear_all_filters();
        } else if ALL_FILTER_DECLS.iter().any(|d| d.r#type == r#type) {
            let mut keys = Vec::with_capacity(values.len());
            for vit in values {
                // check if exists
                if self.is_known_key(r#type, vit) {
                    keys.push(vit.clone());
                }
            }
            let state = self.state_mut(r#type);
            state.filtered_by = !values.is_empty();
            state.filtered_keys = keys;
        }
    }

    /// `clearAllFilters()` (Batocera: the text filter too).
    pub fn clear_all_filters(&mut self) {
        for d in &ALL_FILTER_DECLS {
            let state = self.state_mut(d.r#type);
            state.filtered_by = false;
            state.filtered_keys.clear();
        }
        self.text = TextFilter::default();
    }

    /// `resetFilters()`.
    pub fn reset_filters(&mut self) {
        self.clear_all_filters();
        self.set_ui_mode_filters();
    }

    /// `setUIModeFilters()`: kiosk mode hides hidden games, kid mode shows
    /// kid games only (unless `ForceDisableFilters`).
    pub fn set_ui_mode_filters(&mut self) {
        if !settings::get_bool("ForceDisableFilters") {
            if ui_mode_controller::is_ui_mode_kiosk() {
                self.state_mut(HiddenFilter).filtered_by = true;
                self.set_filter(HiddenFilter, &["FALSE".to_owned()]);
            }
            if ui_mode_controller::is_ui_mode_kid() {
                self.state_mut(KidgameFilter).filtered_by = true;
                self.set_filter(KidgameFilter, &["TRUE".to_owned()]);
            }
        }
    }

    /// `setTextFilter(text, useRelevancy)` (Batocera): shows the games
    /// whose name contains `text` (ASCII case-insensitive; `a,b` matches
    /// either; with a Chinese UI language, pinyin initials match too), or,
    /// with `use_relevancy`, the games similar to `text`, scored by
    /// relevance (FIND SIMILAR GAMES). An empty text removes it. Parsed
    /// once here (the UI language is read now).
    pub fn set_text_filter(&mut self, text: &str, use_relevancy: bool) {
        self.text = TextFilter::new(text, use_relevancy);
    }

    /// `getTextFilter()`.
    pub fn get_text_filter(&self) -> &str {
        &self.text.text
    }

    /// `hasRelevency()`: a relevance search is active (the list is then
    /// ordered by [`show_file_score`](Self::show_file_score), see
    /// [`file_sorts::sort_by_relevance`](crate::app::file_sorts::sort_by_relevance)).
    pub fn has_relevancy(&self) -> bool {
        !self.text.text.is_empty() && self.text.use_relevancy
    }

    /// `debugPrintIndexes()` (counted: [`Self::ensure_indexed`] first).
    #[cfg(test)]
    pub fn debug_print_indexes(&self) {
        debug_assert!(!self.is_indexing_deferred());
        log::info!("Printing Indexes...");
        for (label, t) in [
            ("Multiplayer Index", PlayerFilter),
            ("Genre Index", GenreFilter),
            ("Ratings Index", RatingsFilter),
            ("PubDev Index", PubdevFilter),
            ("Favorites Index", FavoritesFilter),
            ("Hidden Index", HiddenFilter),
            ("KidGames Index", KidgameFilter),
        ] {
            for (k, v) in &self.state(t).all_keys {
                log::info!("{label}: {k}: {v}");
            }
        }
    }

    /// `showFile(game)`: whether the active filters let `game` through; a
    /// folder is shown when one of its children is.
    pub fn show_file(&self, game: &FileData) -> bool {
        self.show_file_score(game) != 0
    }

    /// Batocera's `showFile(game)`: 0 when `game` is filtered out, else
    /// its relevance (lower is better): 1 without a text filter; with
    /// one, 1 for a substring match (2 by pinyin), and for a relevance
    /// search 1 for the same name, 2 for a prefix, 3 for a substring, then
    /// a score by common words (around 1000) or by Jaro-Winkler similarity
    /// (1170 to 1500). A folder scores 1 when one of its children shows.
    pub fn show_file_score(&self, game: &FileData) -> i32 {
        // this shouldn't happen, but just in case let's get it out of the way
        if !self.is_filtered() {
            return 1;
        }

        // if folder, needs further inspection - i.e. see if folder contains at least one element
        // that should be shown
        if game.get_type() == FileType::Folder {
            let children = game.get_children();
            // iterate through all of the children, until there's a match
            return i32::from(children.iter().any(|c| self.show_file_score(c) != 0));
        }

        let mut keep_going = false;
        let mut text_score = 0;

        if !self.text.text.is_empty() {
            let md = game.metadata.borrow();
            text_score = self.text_score(md.get("name"));
            keep_going = text_score != 0;
        }

        let mut has_filter = false;

        for filter_data in &ALL_FILTER_DECLS {
            if !self.state(filter_data.r#type).filtered_by {
                continue;
            }
            has_filter = true;

            // if still nothing, then it's not a match
            if !self.filter_matches(game, filter_data) {
                return 0;
            }

            keep_going = true;
        }

        if keep_going && !self.text.text.is_empty() {
            return text_score;
        }

        if self.text.text.is_empty() && !has_filter {
            return 0;
        }

        i32::from(keep_going)
    }

    /// Whether `game` passes the active filter `filter_data`.
    fn filter_matches(&self, game: &FileData, filter_data: &FilterDataDecl) -> bool {
        let r#type = filter_data.r#type;
        match r#type {
            HasMediaFilter => {
                let md = game.metadata.borrow();
                self.state(r#type).filtered_keys.iter().any(|it| {
                    if it == "FALSE" || it == "TRUE" {
                        // Here for Retrocompatibility
                        has_any_media(game) == (it == "TRUE")
                    } else {
                        let path = md.get_opt(it).unwrap_or("");
                        !path.is_empty() && file_system_util::exists(path)
                    }
                })
            }
            MissingMediaFilter => {
                let md = game.metadata.borrow();
                self.state(r#type).filtered_keys.iter().any(|it| {
                    let path = md.get_opt(it).unwrap_or("");
                    path.is_empty() || !file_system_util::exists(path)
                })
            }
            GenreFilter => {
                // Batocera: one of the game's genre ids (or their parents')
                // is filtered; no secondary key
                let ids = genres::genre_filter_ids(&game.metadata.borrow());
                !ids.is_empty()
                    && self
                        .state(r#type)
                        .filtered_keys
                        .iter()
                        .any(|key| key.parse::<i32>().is_ok_and(|id| ids.contains(&id)))
            }
            LangFilter | RegionFilter | TagFilter => {
                let key = self.get_indexable_key(game, r#type, false);
                string_util::split_entries(&key, ',', false).any(|val| {
                    let val = if r#type == TagFilter {
                        string_util::trim_whitespace(val)
                    } else {
                        val
                    };
                    self.is_key_being_filtered_by(val, r#type)
                })
            }
            _ => {
                // try to find a match
                let key = self.get_indexable_key(game, r#type, false);
                let mut filter_valid = self.is_key_being_filtered_by(&key, r#type);

                if !filter_valid && r#type == PlayerFilter {
                    filter_valid = self.players_in_range(game);
                }

                // if we didn't find a match, try for secondary keys - i.e. publisher and dev, or first genre
                if !filter_valid && filter_data.has_secondary_key {
                    let sec_key = self.get_indexable_key(game, r#type, true);
                    if sec_key != UNKNOWN_LABEL {
                        filter_valid = self.is_key_being_filtered_by(&sec_key, r#type);
                    }
                }
                filter_valid
            }
        }
    }

    /// Batocera's players filter: a game for `min-max` players (`n` is
    /// `1-n`, `n+` is `n` or more) shows under every number in its range.
    /// ES's exact match of the `players` value is tried first.
    fn players_in_range(&self, game: &FileData) -> bool {
        let range = parse_players_range(game.metadata.borrow().get("players")).unwrap_or((-1, -1));

        if range.0 <= 0 && range.1 > 0 {
            return self.is_key_being_filtered_by(&range.1.to_string(), PlayerFilter);
        }
        range.1 > 0
            && self.state(PlayerFilter).filtered_keys.iter().any(|flt| {
                let val = string_util::to_integer(flt);
                range.0 <= val && val <= range.1
            })
    }

    /// The text part of Batocera's `showFile`: 0 when `name` does not
    /// match the text filter, else its score.
    fn text_score(&self, name: &str) -> i32 {
        let text = &self.text;
        let filter = text.text.as_str();
        let chinese = text.chinese;

        if !text.use_relevancy {
            let Some(tokens) = &text.tokens else {
                if string_util::contains_ignore_case(name, filter) {
                    return 1;
                } else if chinese && string_util::contains_ignore_case_pinyin(name, filter) {
                    return 2;
                }
                return 0;
            };
            let mut text_score = 0;
            for token in tokens {
                if string_util::contains_ignore_case(name, token) {
                    // score=1 need break
                    return 1;
                } else if chinese && string_util::contains_ignore_case_pinyin(name, token) {
                    text_score = 2;
                }
            }
            return text_score;
        }

        if string_util::compare_ignore_case(name, filter) == std::cmp::Ordering::Equal {
            return 1;
        } else if string_util::starts_with_ignore_case(name, filter) {
            return 2;
        } else if !text.has_space {
            return if string_util::contains_ignore_case(name, filter) {
                3
            } else {
                0
            };
        }

        let filters = &text.words;
        let words = simplify(name);

        let common_words = filters
            .iter()
            .filter(|filter| words.iter().any(|word| word == *filter))
            .count() as i32;

        let mut continuous_words = 0;
        let mut max_continuous_words = 0;
        let mut words_at_start = 0;
        let mut count_start = true;

        let mut j = 0;
        while j < words.len() {
            let mut word = &words[j];

            let mut i = 0;
            while i < filters.len() {
                let filter = &filters[i];

                if word == filter {
                    if count_start && i == j {
                        words_at_start += 1;
                    } else {
                        count_start = false;
                    }

                    continuous_words += 1;

                    if max_continuous_words < continuous_words {
                        max_continuous_words = continuous_words;
                    }

                    j += 1;

                    if j < words.len() {
                        word = &words[j];
                    } else {
                        break;
                    }

                    i += 1;
                    continue;
                } else {
                    count_start = false;
                }

                continuous_words = 0;
                i += 1;
            }
            j += 1;
        }

        if common_words > 0 {
            if common_words > 1 || filters.len() == 1 {
                let sc = (words_at_start * 2) + (max_continuous_words * 3) + common_words;
                return 1000 - sc;
            }
            let dist = jw_distance(filter, name, false);
            if f64::from(dist) > 0.66 {
                return (1500.0 - (500.0 * dist)) as i32;
            }
        }
        0
    }

    /// `isFiltered()` (Batocera: a text filter too).
    pub fn is_filtered(&self) -> bool {
        !self.text.text.is_empty()
            || ALL_FILTER_DECLS
                .iter()
                .any(|d| self.state(d.r#type).filtered_by)
    }

    /// `isKeyBeingFilteredBy(key, type)`.
    pub fn is_key_being_filtered_by(&self, key: &str, r#type: FilterIndexType) -> bool {
        if r#type == None {
            return false;
        }
        self.state(r#type).filtered_keys.iter().any(|k| k == key)
    }

    /// `getDisplayLabel(includeText)` (Batocera): the active filters, as
    /// `GENRE : ACTION, PLAYERS : 2`, after `SEARCH : <text>` when
    /// `include_text`.
    pub fn get_display_label(&self, include_text: bool) -> String {
        let mut filter_info = String::new();

        if include_text && !self.text.text.is_empty() {
            filter_info = format!("{} : {}", tr("SEARCH"), self.text.text);
        }

        for decl in &ALL_FILTER_DECLS {
            let Some(items) = self.get_filter(decl.r#type) else {
                continue;
            };
            let mut items_string = String::new();
            for item in items.iter().filter(|i| !i.is_empty()) {
                if !items_string.is_empty() {
                    items_string += ", ";
                }
                // a genre by its localized name
                let genre = (decl.r#type == GenreFilter)
                    .then(|| genres::get_game_genre(item))
                    .flatten();
                match genre {
                    Some(genre) => items_string += genre.get_localized_name(),
                    Option::None => items_string += item,
                }
            }

            if !items_string.is_empty() {
                if !filter_info.is_empty() {
                    filter_info += ", ";
                }

                filter_info += tr(decl.menu_label);
                filter_info += " : ";
                filter_info += &items_string;
            }
        }

        filter_info
    }

    /// Batocera's `manageGenreEntryInIndex`: the game's genre ids, each
    /// sub-genre after its parent (`Genres::getGenreFiltersNames`). A game
    /// without a recognized genre adds no key (ES indexed its upper-cased
    /// genre text instead, and its first `/` part, see the porting notes).
    fn manage_genre_entry_in_index(&mut self, game: &FileData, remove: bool) {
        for id in genres::genre_filter_ids(&game.metadata.borrow()) {
            self.manage_index_entry(GenreFilter, &id.to_string(), remove, false);
        }
    }

    /// `managePlayerEntryInIndex`.
    fn manage_player_entry_in_index(&mut self, game: &FileData, remove: bool) {
        // flag for including unknowns
        let include_unknown = INCLUDE_UNKNOWN;
        let key = self.get_indexable_key(game, PlayerFilter, false);

        // only add unknown in pubdev IF both dev and pub are empty
        if !include_unknown && key == UNKNOWN_LABEL {
            // no valid player info found
            return;
        }

        self.manage_index_entry(PlayerFilter, &key, remove, false);
    }

    /// `managePubDevEntryInIndex`.
    fn manage_pub_dev_entry_in_index(&mut self, game: &FileData, remove: bool) {
        let pub_ = self.get_indexable_key(game, PubdevFilter, false);
        let dev = self.get_indexable_key(game, PubdevFilter, true);

        // flag for including unknowns
        let include_unknown = INCLUDE_UNKNOWN;
        let unknown_pub = pub_ == UNKNOWN_LABEL;
        let unknown_dev = dev == UNKNOWN_LABEL;

        if !include_unknown && unknown_dev && unknown_pub {
            // no valid rating info found
            return;
        }

        if unknown_dev && unknown_pub {
            // if no info at all
            self.manage_index_entry(PubdevFilter, &pub_, remove, false);
        } else {
            if !unknown_dev {
                // if no info at all
                self.manage_index_entry(PubdevFilter, &dev, remove, false);
            }
            if !unknown_pub {
                // if no info at all
                self.manage_index_entry(PubdevFilter, &pub_, remove, false);
            }
        }
    }

    /// `manageRatingsEntryInIndex`.
    fn manage_ratings_entry_in_index(&mut self, game: &FileData, remove: bool) {
        let key = self.get_indexable_key(game, RatingsFilter, false);

        // flag for including unknowns
        let include_unknown = INCLUDE_UNKNOWN;

        if !include_unknown && key == UNKNOWN_LABEL {
            // no valid rating info found
            return;
        }

        self.manage_index_entry(RatingsFilter, &key, remove, false);
    }

    /// `manageFavoritesEntryInIndex`.
    fn manage_favorites_entry_in_index(&mut self, game: &FileData, remove: bool) {
        // flag for including unknowns
        let include_unknown = INCLUDE_UNKNOWN;
        let key = self.get_indexable_key(game, FavoritesFilter, false);
        if !include_unknown && key == UNKNOWN_LABEL {
            // no valid favorites info found
            return;
        }

        self.manage_index_entry(FavoritesFilter, &key, remove, false);
    }

    /// `manageHiddenEntryInIndex`.
    fn manage_hidden_entry_in_index(&mut self, game: &FileData, remove: bool) {
        // flag for including unknowns
        let include_unknown = INCLUDE_UNKNOWN;
        let key = self.get_indexable_key(game, HiddenFilter, false);
        if !include_unknown && key == UNKNOWN_LABEL {
            // no valid hidden info found
            return;
        }

        self.manage_index_entry(HiddenFilter, &key, remove, false);
    }

    /// `manageKidGameEntryInIndex`.
    fn manage_kid_game_entry_in_index(&mut self, game: &FileData, remove: bool) {
        // flag for including unknowns
        let include_unknown = INCLUDE_UNKNOWN;
        let key = self.get_indexable_key(game, KidgameFilter, false);
        if !include_unknown && key == UNKNOWN_LABEL {
            // no valid kidgame info found
            return;
        }

        self.manage_index_entry(KidgameFilter, &key, remove, false);
    }

    /// `manageIndexEntry(index, key, remove, forceUnknown)`.
    fn manage_index_entry(
        &mut self,
        r#type: FilterIndexType,
        key: &str,
        remove: bool,
        force_unknown: bool,
    ) {
        let include_unknown = INCLUDE_UNKNOWN;
        if !include_unknown && key == UNKNOWN_LABEL && !force_unknown {
            return;
        }
        let index = &mut self.state_mut(r#type).all_keys;
        if remove {
            // removing entry
            match index.get_mut(key) {
                Option::None => {
                    // this shouldn't happen
                    log::info!("Couldn't find entry in index! {key}");
                }
                Some(count) => {
                    *count -= 1;
                    if *count <= 0 {
                        index.remove(key);
                    }
                }
            }
        } else if let Some(count) = index.get_mut(key) {
            // adding entry
            *count += 1;
        } else {
            index.insert(key.to_owned(), 1);
        }
    }

    /// `clearIndex(std::map<std::string, int> indexMap)` (see
    /// [`reset_index`](Self::reset_index)).
    fn clear_index(index_map: &mut BTreeMap<String, i32>) {
        index_map.clear();
    }
}

/// `FileData::hasAnyMedia()` (Batocera, for the `TRUE` / `FALSE` keys of
/// old dynamic collections): an image, thumbnail, video, manual or
/// magazine, or another media that is not an image, exists. Reads the
/// metadata paths only (Batocera also looks for the image and video
/// in the media folders).
fn has_any_media(game: &FileData) -> bool {
    let md = game.metadata.borrow();
    let path = |k: &str| md.get_opt(k).unwrap_or("");
    let exists = |p: &str| !p.is_empty() && file_system_util::exists(p);
    if ["image", "thumbnail", "video"]
        .into_iter()
        .any(|k| exists(path(k)))
    {
        return true;
    }
    MEDIA_KEYS.iter().any(|&k| match k {
        "image" | "thumbnail" => false,
        "manual" | "magazine" => exists(path(k)),
        _ => !is_image(path(k)) && exists(path(k)),
    })
}

/// `Utils::FileSystem::isImage` (Batocera).
fn is_image(path: &str) -> bool {
    // compared without case instead of on a lower-cased copy
    let extension = crate::app::file_data::path_extension(path);
    [".jpg", ".png", ".jpeg", ".gif", ".webp"]
        .iter()
        .any(|e| e.eq_ignore_ascii_case(&extension))
}

/// `class CollectionFilter` (Batocera): a dynamic collection, the filter
/// saved in `<collections>/<name>.xcc`, plus the systems it is limited to.
///
/// Lean: Batocera evaluates the filter over the "all games" collection,
/// building it when it is not enabled;
/// [`selected_systems`](Self::selected_systems) lets the caller go over
/// the selected systems' games only, or every system's, without it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectionFilter {
    index: FileFilterIndex,
    name: String,
    path: String,
    /// `mSystemFilter`
    system_filter: BTreeSet<String>,
}

/// The element names of each type in a `.xcc` file.
#[rustfmt::skip]
const XCC_ELEMENTS: [(&str, FilterIndexType); 21] = [
    ("genre", GenreFilter),
    ("family", FamilyFilter),
    ("players", PlayerFilter),
    ("pubDev", PubdevFilter),
    ("ratings", RatingsFilter),
    ("year", YearFilter),
    ("favorites", FavoritesFilter),
    ("kidGame", KidgameFilter),
    ("played", PlayedFilter),
    ("lang", LangFilter),
    ("region", RegionFilter),
    ("cheevos", CheevosFilter),
    ("vertical", VerticalFilter),
    ("lightgun", LightgunFilter),
    ("wheel", WheelFilter),
    ("trackball", TrackballFilter),
    ("spinner", SpinnerFilter),
    ("hasMedia", HasMediaFilter),
    ("missingMedia", MissingMediaFilter),
    ("tag", TagFilter),
    ("downloaded", DownloadedFilter),
];

impl CollectionFilter {
    pub fn new() -> Self {
        Self::default()
    }

    /// The path of the dynamic collection `name`
    /// (`CollectionSystemManager::getFilteredCollectionPath`).
    pub fn path_for(name: &str) -> String {
        crate::app::collection_system_manager::get_collections_folder() + "/" + name + ".xcc"
    }

    /// The filter (its keys and active filters, for the editor).
    pub fn index(&self) -> &FileFilterIndex {
        &self.index
    }

    pub fn index_mut(&mut self) -> &mut FileFilterIndex {
        &mut self.index
    }

    /// `mName`.
    #[cfg(test)]
    pub fn get_name(&self) -> &str {
        &self.name
    }

    /// `mPath`.
    #[cfg(test)]
    pub fn get_path(&self) -> &str {
        &self.path
    }

    /// `create(name)`: an empty dynamic collection, saved.
    pub fn create(&mut self, name: &str) -> bool {
        self.name = name.to_owned();
        self.path = Self::path_for(&self.name);
        self.save()
    }

    /// `createFromSystem(name, system)`: a dynamic collection from the
    /// current filters of `system` (and limited to it when it is a game
    /// system), saved.
    ///
    /// Batocera bug fixed: Batocera imported the keys offered by the
    /// system's index (`importIndex`), not its active filters, so only the
    /// text and the system were kept; the active filters are copied.
    pub fn create_from_system(&mut self, name: &str, system: &SystemData) -> bool {
        let filter = system.get_index().borrow();

        self.system_filter.clear();

        if !system.is_collection() && system.is_game_system() && system.get_name() != "all" {
            self.system_filter.insert(system.get_name().to_owned());
        }

        self.index.reset_index();

        self.index.text = TextFilter::new(&filter.text.text, false);
        self.index.import_index(&filter);

        for t in ES_TYPES.into_iter().chain(BATOCERA_TYPES) {
            let keys = filter.state(t).filtered_keys.clone();
            let state = self.index.state_mut(t);
            state.filtered_by = !keys.is_empty();
            state.filtered_keys = keys;
        }

        self.name = name.to_owned();
        self.path = Self::path_for(&self.name);

        self.save()
    }

    /// `load(file)`: reads a `.xcc` file; `false` when it does not exist or
    /// is invalid.
    ///
    /// Batocera bug fixed: the systems of the previous load were kept (a
    /// system taken out of the file stayed in the collection until a
    /// restart); they are replaced.
    pub fn load(&mut self, file: &str) -> bool {
        let mut doc = XmlDocument::new();
        let res = doc.load_file(file);
        // Batocera tests `exists(file)` first (one more stat)
        if res.status == XmlParseStatus::FileNotFound {
            return false;
        }

        self.index.clear_all_filters();

        self.path = file.to_owned();

        if !res.ok() {
            log::error!("Could not parse filter collection !");
            log::error!("{}", res.description());
            return false;
        }

        //actually read the file
        let Some(root) = doc.child("filter") else {
            log::error!("filter collection is missing the <filter> tag!");
            return false;
        };

        self.name = match root.attribute("name") {
            Some(name) => name.value().to_owned(),
            Option::None => file_system_util::get_stem(file),
        };

        self.system_filter.clear();
        let mut text = String::new();
        for node in root.children() {
            let name = node.name();
            let value = node.text().get();

            if name == "system" {
                self.system_filter.insert(value.to_owned());
            } else if name == "text" {
                text = value.to_owned();
            } else if let Some(&(_, t)) = XCC_ELEMENTS.iter().find(|(n, _)| *n == name) {
                // Batocera stores genres by name (in any language) and maps
                // them to its genre ids; an unknown genre is dropped
                let value: Cow<'_, str> = if t == GenreFilter {
                    match genres::from_genre_name(value) {
                        Some(genre) => Cow::Owned(genre.id.to_string()),
                        Option::None => continue,
                    }
                } else {
                    Cow::Borrowed(value)
                };
                let keys = &mut self.index.state_mut(t).filtered_keys;
                if !keys.iter().any(|k| *k == value) {
                    keys.push(value.into_owned());
                }
            }
        }
        self.index.text = TextFilter::new(&text, false);

        for t in ES_TYPES.into_iter().chain(BATOCERA_TYPES) {
            let state = self.index.state_mut(t);
            state.filtered_by = !state.filtered_keys.is_empty();
        }

        true
    }

    /// `save()`: writes the `.xcc` file.
    pub fn save(&self) -> bool {
        let mut doc = Document::new();
        let root = doc.append_child("filter");
        root.append_attribute("name", self.name.as_str());

        for key in &self.system_filter {
            root.append_child("system").set_text(key.as_str());
        }

        if !self.index.text.text.is_empty() {
            root.append_child("text")
                .set_text(self.index.text.text.as_str());
        }

        for (element, t) in XCC_ELEMENTS {
            for key in &self.index.state(t).filtered_keys {
                if t == GenreFilter {
                    // Batocera: the genre's (localized) name, upper-cased
                    let genre_name = genres::genre_string_from_ids(&[key], true);
                    if !genre_name.is_empty() {
                        root.append_child(element)
                            .set_text(string_util::to_upper(&genre_name).as_str());
                    }
                    continue;
                }
                root.append_child(element).set_text(key.as_str());
            }
        }

        if !doc.save_file(&self.path) {
            log::error!("Error saving CollectionFilter to \"{}\" !", self.path);
            return false;
        }

        true
    }

    /// `isFiltered()`.
    pub fn is_filtered(&self) -> bool {
        !self.system_filter.is_empty() || self.index.is_filtered()
    }

    /// `showFile(game)`: the relevance of `game` in the collection (see
    /// [`FileFilterIndex::show_file_score`]), 0 when it is not in it.
    ///
    /// Batocera bug fixed: a collection limited to systems without any
    /// other filter showed nothing (the base `showFile` asked the
    /// overridden `isFiltered()`, then found no filter); it shows every
    /// game of those systems.
    pub fn show_file(&self, game: &FileData) -> i32 {
        if !self.system_filter.is_empty() && !self.is_system_selected(&game.get_system_name()) {
            return 0;
        }

        self.index.show_file_score(game)
    }

    /// `isSystemSelected(name)`: every system when none is selected.
    pub fn is_system_selected(&self, name: &str) -> bool {
        self.system_filter.is_empty() || self.system_filter.contains(name)
    }

    /// `setSystemSelected(name, value)`.
    pub fn set_system_selected(&mut self, name: &str, value: bool) {
        if value {
            self.system_filter.insert(name.to_owned());
        } else {
            self.system_filter.remove(name);
        }
    }

    /// `resetSystemFilter()`.
    pub fn reset_system_filter(&mut self) {
        self.system_filter.clear();
    }

    /// The systems the collection is limited to (none: every system).
    pub fn selected_systems(&self) -> impl Iterator<Item = &str> {
        self.system_filter.iter().map(String::as_str)
    }
}

#[cfg(test)]
mod tests;
