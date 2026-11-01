//! Port of `es-app/src/FileFilterIndex.{h,cpp}`: per-system indexes of the
//! metadata values games can be filtered on (genre, players, publisher /
//! developer, rating, favorite, hidden, kidgame), and the active filters.
//!
//! ES's `FilterDataDecl` holds pointers to the member maps, flags and key
//! lists of each filter type; here those live in one [`FilterState`] per
//! type, reached by type, and the declarations are static.

use std::collections::BTreeMap;

use crate::app::file_data::{FileData, FileType};
use crate::app::views::ui_mode_controller;
use crate::core::settings;
use crate::core::utils::string_util;

const UNKNOWN_LABEL: &str = "UNKNOWN";
const INCLUDE_UNKNOWN: bool = false;

/// `enum FilterIndexType`.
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
}

use FilterIndexType::*;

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

/// `filterDecls`.
#[rustfmt::skip]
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

/// `class FileFilterIndex`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileFilterIndex {
    /// Indexed by `FilterIndexType as usize` (`None` is unused).
    states: [FilterState; 8],
}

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

    /// `getFilterDataDecls()`.
    pub fn get_filter_data_decls(&self) -> &'static [FilterDataDecl] {
        &FILTER_DECLS
    }

    /// `*decl.allIndexKeys`: all possible filters for this type.
    pub fn all_index_keys(&self, r#type: FilterIndexType) -> &BTreeMap<String, i32> {
        &self.state(r#type).all_keys
    }

    /// `*decl.filteredByRef`: is it filtered by this type.
    pub fn is_filtered_by(&self, r#type: FilterIndexType) -> bool {
        self.state(r#type).filtered_by
    }

    /// `*decl.currentFilteredKeys`: current keys being filtered for.
    pub fn current_filtered_keys(&self, r#type: FilterIndexType) -> &[String] {
        &self.state(r#type).filtered_keys
    }

    /// `importIndex(indexToImport)`: adds the counts of another index.
    pub fn import_index(&mut self, index_to_import: &FileFilterIndex) {
        const TYPES: [FilterIndexType; 7] = [
            GenreFilter,
            PlayerFilter,
            PubdevFilter,
            RatingsFilter,
            FavoritesFilter,
            HiddenFilter,
            KidgameFilter,
        ];
        for t in TYPES {
            let source = &index_to_import.state(t).all_keys;
            let destination = &mut self.state_mut(t).all_keys;
            for (key, count) in source {
                // entry doesn't exist: inserted with the count, else added
                *destination.entry(key.clone()).or_insert(0) += count;
            }
        }
    }

    /// `resetIndex()`.
    pub fn reset_index(&mut self) {
        self.clear_all_filters();
        // ES bug fixed: clearIndex() takes the map by value and clears the
        // copy, so the indexes were never cleared: the "custom-collections"
        // bundle, reset then refilled with importIndex() at each
        // collection change, kept the keys of the collections taken out
        // of it and counted the others again.
        for t in [
            GenreFilter,
            PlayerFilter,
            PubdevFilter,
            RatingsFilter,
            FavoritesFilter,
            HiddenFilter,
            KidgameFilter,
        ] {
            Self::clear_index(&mut self.state_mut(t).all_keys);
        }
    }

    /// `getIndexableKey(game, type, getSecondary)`.
    fn get_indexable_key(
        &self,
        game: &FileData,
        r#type: FilterIndexType,
        get_secondary: bool,
    ) -> String {
        let md = game.metadata.borrow();
        let mut key = String::new();
        match r#type {
            GenreFilter => {
                key = string_util::to_upper(md.get("genre"));
                key = string_util::trim(&key);
                if get_secondary && !key.is_empty() {
                    // getline(f, newKey, '/')
                    let new_key = key.split('/').next().unwrap_or("");
                    if !new_key.is_empty() && new_key != key {
                        key = new_key.to_owned();
                    } else {
                        key = String::new();
                    }
                }
            }
            PlayerFilter => {
                if !get_secondary {
                    key = md.get("players").to_owned();
                }
            }
            PubdevFilter => {
                key = string_util::to_upper(md.get("publisher"));
                key = string_util::trim(&key);

                if (get_secondary && !key.is_empty()) || (!get_secondary && key.is_empty()) {
                    key = string_util::to_upper(md.get("developer"));
                } else {
                    key = string_util::to_upper(md.get("publisher"));
                }
            }
            RatingsFilter => {
                if !get_secondary {
                    let rating_string = md.get("rating");
                    if !rating_string.is_empty() {
                        // std::stod: leading spaces, longest number prefix
                        match crate::app::meta_data::strtod(rating_string) {
                            (_, 0) => {
                                // ES quirk (not kept): std::stod throws
                                // std::invalid_argument, which the
                                // `catch (int)` does not catch, and ES
                                // aborts. The rating is ignored instead.
                                log::error!(
                                    "Error parsing Rating (invalid value, exception nr.): {rating_string}, 0"
                                );
                            }
                            (value, _) => {
                                let mut rating_number = (value * 5.0 + 0.5) as i32;
                                if rating_number < 0 {
                                    rating_number = 0;
                                }

                                key = rating_number.to_string() + " STARS";
                            }
                        }
                    }
                }
            }
            FavoritesFilter => {
                if game.get_type() != FileType::Game {
                    return "FALSE".to_owned();
                }
                key = string_util::to_upper(md.get("favorite"));
            }
            HiddenFilter => {
                if game.get_type() != FileType::Game {
                    return "FALSE".to_owned();
                }
                key = string_util::to_upper(md.get("hidden"));
            }
            KidgameFilter => {
                if game.get_type() != FileType::Game {
                    return "FALSE".to_owned();
                }
                key = string_util::to_upper(md.get("kidgame"));
            }
            None => {
                log::warn!("Unknown Filter type:{}", r#type as i32);
            }
        }
        key = string_util::trim(&key);
        if key.is_empty() || (r#type == RatingsFilter && key == "0 STARS") {
            key = UNKNOWN_LABEL.to_owned();
        }
        key
    }

    /// `addToIndex(game)`.
    pub fn add_to_index(&mut self, game: &FileData) {
        self.manage_genre_entry_in_index(game, false);
        self.manage_player_entry_in_index(game, false);
        self.manage_pub_dev_entry_in_index(game, false);
        self.manage_ratings_entry_in_index(game, false);
        self.manage_favorites_entry_in_index(game, false);
        self.manage_hidden_entry_in_index(game, false);
        self.manage_kid_game_entry_in_index(game, false);
    }

    /// `removeFromIndex(game)`.
    pub fn remove_from_index(&mut self, game: &FileData) {
        self.manage_genre_entry_in_index(game, true);
        self.manage_player_entry_in_index(game, true);
        self.manage_pub_dev_entry_in_index(game, true);
        self.manage_ratings_entry_in_index(game, true);
        self.manage_favorites_entry_in_index(game, true);
        self.manage_hidden_entry_in_index(game, true);
        self.manage_kid_game_entry_in_index(game, true);
    }

    /// `setFilter(type, values)`.
    ///
    /// ES quirk: the type counts as filtered as soon as `values` is not
    /// empty, even when none of the values is in the index (nothing is
    /// shown then).
    pub fn set_filter(&mut self, r#type: FilterIndexType, values: &[String]) {
        // test if it exists before setting
        if r#type == None {
            self.clear_all_filters();
        } else if FILTER_DECLS.iter().any(|d| d.r#type == r#type) {
            let state = self.state_mut(r#type);
            state.filtered_by = !values.is_empty();
            state.filtered_keys.clear();
            for vit in values {
                // check if exists
                if state.all_keys.contains_key(vit) {
                    state.filtered_keys.push(vit.clone());
                }
            }
        }
    }

    /// `clearAllFilters()`.
    pub fn clear_all_filters(&mut self) {
        for d in &FILTER_DECLS {
            let state = self.state_mut(d.r#type);
            state.filtered_by = false;
            state.filtered_keys.clear();
        }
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

    /// `debugPrintIndexes()`.
    pub fn debug_print_indexes(&self) {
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
        // this shouldn't happen, but just in case let's get it out of the way
        if !self.is_filtered() {
            return true;
        }

        // if folder, needs further inspection - i.e. see if folder contains at least one element
        // that should be shown
        if game.get_type() == FileType::Folder {
            let children = game.get_children();
            // iterate through all of the children, until there's a match
            return children.iter().any(|c| self.show_file(c));
        }

        let mut keep_going = false;

        for filter_data in &FILTER_DECLS {
            if self.state(filter_data.r#type).filtered_by {
                // try to find a match
                let key = self.get_indexable_key(game, filter_data.r#type, false);
                keep_going = self.is_key_being_filtered_by(&key, filter_data.r#type);

                // if we didn't find a match, try for secondary keys - i.e. publisher and dev, or first genre
                if !keep_going {
                    if !filter_data.has_secondary_key {
                        return false;
                    }
                    let sec_key = self.get_indexable_key(game, filter_data.r#type, true);
                    if sec_key != UNKNOWN_LABEL {
                        keep_going = self.is_key_being_filtered_by(&sec_key, filter_data.r#type);
                    }
                }
                // if still nothing, then it's not a match
                if !keep_going {
                    return false;
                }
            }
        }

        keep_going
    }

    /// `isFiltered()`.
    pub fn is_filtered(&self) -> bool {
        FILTER_DECLS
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

    /// `manageGenreEntryInIndex`.
    fn manage_genre_entry_in_index(&mut self, game: &FileData, remove: bool) {
        let key = self.get_indexable_key(game, GenreFilter, false);

        // flag for including unknowns
        let include_unknown = INCLUDE_UNKNOWN;

        // only add unknown in pubdev IF both dev and pub are empty
        if !include_unknown && (key == UNKNOWN_LABEL || key == "BIOS") {
            // no valid genre info found
            return;
        }

        self.manage_index_entry(GenreFilter, key, remove);

        let key = self.get_indexable_key(game, GenreFilter, true);
        // ES bug fixed: the condition is inverted, so the secondary genre
        // was only "managed" when it is UNKNOWN, which manageIndexEntry
        // ignores: the first genre of "A/B", which showFile() matches as
        // the secondary key, was never offered in the genre filter.
        if include_unknown || key != UNKNOWN_LABEL {
            self.manage_index_entry(GenreFilter, key, remove);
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

        self.manage_index_entry(PlayerFilter, key, remove);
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
            self.manage_index_entry(PubdevFilter, pub_, remove);
        } else {
            if !unknown_dev {
                // if no info at all
                self.manage_index_entry(PubdevFilter, dev, remove);
            }
            if !unknown_pub {
                // if no info at all
                self.manage_index_entry(PubdevFilter, pub_, remove);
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

        self.manage_index_entry(RatingsFilter, key, remove);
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

        self.manage_index_entry(FavoritesFilter, key, remove);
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

        self.manage_index_entry(HiddenFilter, key, remove);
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

        self.manage_index_entry(KidgameFilter, key, remove);
    }

    /// `manageIndexEntry(index, key, remove)`.
    fn manage_index_entry(&mut self, r#type: FilterIndexType, key: String, remove: bool) {
        let include_unknown = INCLUDE_UNKNOWN;
        if !include_unknown && key == UNKNOWN_LABEL {
            return;
        }
        let index = &mut self.state_mut(r#type).all_keys;
        if remove {
            // removing entry
            match index.get_mut(&key) {
                Option::None => {
                    // this shouldn't happen
                    log::info!("Couldn't find entry in index! {key}");
                }
                Some(count) => {
                    *count -= 1;
                    if *count <= 0 {
                        index.remove(&key);
                    }
                }
            }
        } else {
            // adding entry
            *index.entry(key).or_insert(0) += 1;
        }
    }

    /// `clearIndex(std::map<std::string, int> indexMap)` (see
    /// [`reset_index`](Self::reset_index)).
    fn clear_index(index_map: &mut BTreeMap<String, i32>) {
        index_map.clear();
    }
}

#[cfg(test)]
mod tests {
    // FileData-based tests live in `system_data.rs` (they need a system).
    use super::*;

    #[test]
    fn declarations() {
        let idx = FileFilterIndex::new();
        let labels: Vec<_> = idx
            .get_filter_data_decls()
            .iter()
            .map(|d| d.menu_label)
            .collect();
        assert_eq!(
            labels,
            [
                "FAVORITES",
                "GENRE",
                "PLAYERS",
                "PUBLISHER / DEVELOPER",
                "RATING",
                "KIDGAME",
                "HIDDEN"
            ]
        );
        assert!(!idx.is_filtered());
    }

    #[test]
    fn set_filter_keeps_known_keys_only() {
        let mut idx = FileFilterIndex::new();
        idx.state_mut(GenreFilter).all_keys.insert("RPG".into(), 2);
        idx.set_filter(GenreFilter, &["RPG".to_owned(), "SHMUP".to_owned()]);
        assert!(idx.is_filtered());
        assert_eq!(idx.current_filtered_keys(GenreFilter), ["RPG"]);
        assert!(idx.is_key_being_filtered_by("RPG", GenreFilter));
        assert!(!idx.is_key_being_filtered_by("RPG", PlayerFilter));

        // unknown values still turn the filter on
        idx.set_filter(PlayerFilter, &["9".to_owned()]);
        assert!(idx.is_filtered_by(PlayerFilter));
        assert!(idx.current_filtered_keys(PlayerFilter).is_empty());

        idx.set_filter(PlayerFilter, &[]);
        assert!(!idx.is_filtered_by(PlayerFilter));
        idx.set_filter(None, &[]);
        assert!(!idx.is_filtered());
    }

    #[test]
    fn import_and_reset_index() {
        let mut a = FileFilterIndex::new();
        let mut b = FileFilterIndex::new();
        a.manage_index_entry(GenreFilter, "RPG".into(), false);
        b.manage_index_entry(GenreFilter, "RPG".into(), false);
        b.manage_index_entry(GenreFilter, "RPG".into(), false);
        b.manage_index_entry(KidgameFilter, "TRUE".into(), false);
        a.import_index(&b);
        assert_eq!(a.all_index_keys(GenreFilter)["RPG"], 3);
        assert_eq!(a.all_index_keys(KidgameFilter)["TRUE"], 1);

        a.set_filter(GenreFilter, &["RPG".to_owned()]);
        a.reset_index();
        // ES bug fixed: filters and indexes cleared
        assert!(!a.is_filtered());
        assert!(a.all_index_keys(GenreFilter).is_empty());
        assert!(a.all_index_keys(KidgameFilter).is_empty());
        a.import_index(&b);

        a.manage_index_entry(KidgameFilter, "TRUE".into(), true);
        assert!(!a.all_index_keys(KidgameFilter).contains_key("TRUE"));
        // removing a missing entry only logs
        a.manage_index_entry(KidgameFilter, "TRUE".into(), true);
        a.manage_index_entry(KidgameFilter, UNKNOWN_LABEL.into(), false);
        assert!(a.all_index_keys(KidgameFilter).is_empty());
    }
}
