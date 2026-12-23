//! Port of `es-app/src/CollectionSystemManager.{h,cpp}`: the automatic
//! collections (all games, last played, favorites, random), the custom
//! collections (`~/.emulationstation/collections/custom-<name>.cfg`), their
//! "collections" bundle system and the collection edit mode.
//!
//! # Singleton
//!
//! `CollectionSystemManager::get()->foo()` is `collection_system_manager::foo()`:
//! the manager is thread-local state created by [`init`] and destroyed by
//! [`deinit`]. Its borrows never span a call into another module (systems,
//! files, views, settings), so any of those may call back into the
//! manager ([`get_system_to_view`] is called by
//! `FileData::get_children_list_to_display`).
//!
//! # Pointers into the maps
//!
//! ES passes `CollectionSystemData*` pointing into its maps to the populate
//! functions, which set `isPopulated` through them. Here those functions
//! take a `&mut CollectionSystemData` copy and the callers working on a map
//! entry write the flag back ([`populate_entry`]). Where ES works on a
//! copy (`CollectionSystemData csd = c.second;`), so does the port, quirks
//! included.
//!
//! # Re-entrancy
//!
//! [`toggle_game_in_collection`] is called from a gamelist view's input
//! (the Y button). ES then calls back into views, possibly the very view
//! being dispatched to, which is borrowed up the stack here: the toggle
//! runs through `window::defer`, right after the input event is handled.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::ops::{BitAnd, BitOr};
use std::rc::Rc;

use rand::seq::SliceRandom;

use super::file_data::{
    FileChangeType, FileData, FileDataRef, FileType, get_sort_type_from_string,
};
use super::file_filter_index::CollectionFilter;
use super::file_sorts::{self, SortType};
use super::platform_id::PlatformId;
use super::system_data::{
    self, SystemData, SystemDataRef, SystemEnvironmentData, with_system_vector, with_urng,
};
use crate::app::components::text_list_component::REFRESH_LIST_CURSOR_POS;
use crate::app::personal_home;
use crate::core::components::video_component::get_ticks;
use crate::core::locale::{self, n_, tr};
use crate::core::settings;
use crate::core::theme_data::ThemeData;
use crate::core::utils::c_num::atoi;
use crate::core::utils::pugixml::XmlDocument;
use crate::core::utils::{file_system_util, string_util};
use crate::core::window;

pub const CUSTOM_COLL_ID: &str = "collections";
pub const RANDOM_COLL_ID: &str = "random";
pub const LAST_PLAYED_MAX: i32 = 50;
pub const RANDOM_SYSTEM_MAX: i32 = 5;
pub const DEFAULT_RANDOM_SYSTEM_GAMES: i32 = 1;
pub const DEFAULT_RANDOM_COLLECTIONS_GAMES: i32 = 0;

/// `DOUBLE_PRESS_DETECTION_DURATION` (millis).
const DOUBLE_PRESS_DETECTION_DURATION: u32 = 1500;

/// `enum CollectionSystemType`, with Batocera's automatic collections
/// (C1, C2) and its per-genre (C3, `10000 + genre id` in Batocera) and
/// per-arcade-board (C4, `1000 + board id`) collections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionSystemType {
    AutoAllGames,
    AutoLastPlayed,
    AutoFavorites,
    AutoRandom,
    CustomCollection,
    /// Games for 2 players or more (Batocera).
    AutoAt2Players,
    /// Games for 4 players or more (Batocera).
    AutoAt4Players,
    /// Games never played (Batocera).
    AutoNeverPlayed,
    /// Every game of the arcade systems (Batocera).
    AutoArcade,
    /// Games with RetroAchievements (Batocera).
    AutoRetroAchievements,
    /// Vertical arcade games (Batocera).
    AutoVerticalArcade,
    /// Light gun games (Batocera).
    AutoLightgun,
    /// Wheel games (Batocera).
    AutoWheel,
    /// Trackball games (Batocera).
    AutoTrackball,
    /// Spinner games (Batocera).
    AutoSpinner,
    /// The games of a top-level genre, by genre id (Batocera).
    Genre(i32),
    /// The games of an arcade board (`arcadesystemname`), by board id
    /// (Batocera).
    ArcadeSystem(u16),
}

impl CollectionSystemType {
    /// `isGenreCollection()`.
    pub fn is_genre_collection(self) -> bool {
        matches!(self, Self::Genre(_))
    }

    /// `isArcadeSubSystem()`.
    pub fn is_arcade_sub_system(self) -> bool {
        matches!(self, Self::ArcadeSystem(_))
    }

    /// One of ES's own types (not added by Batocera).
    fn is_es_type(self) -> bool {
        matches!(
            self,
            Self::AutoAllGames
                | Self::AutoLastPlayed
                | Self::AutoFavorites
                | Self::AutoRandom
                | Self::CustomCollection
        )
    }
}

/// `enum class CollectionFlags`: flags when loading or creating a
/// collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollectionFlags(u8);

impl CollectionFlags {
    /// create only
    pub const NONE: Self = Self(0);
    /// create and keep in mAutoCollectionSystemsData or mCustomCollectionSystemsData
    pub const HOLD_IN_MAP: Self = Self(1);
    /// force save of newly added collection
    pub const NEEDS_SAVE: Self = Self(2);
}

impl BitOr for CollectionFlags {
    type Output = Self;
    fn bitor(self, b: Self) -> Self {
        Self(self.0 | b.0)
    }
}

impl BitAnd for CollectionFlags {
    type Output = Self;
    fn bitand(self, b: Self) -> Self {
        Self(self.0 & b.0)
    }
}

/// `struct CollectionSystemDecl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionSystemDecl {
    pub r#type: CollectionSystemType,
    pub name: String,
    pub long_name: String,
    pub default_sort: String,
    pub theme_folder: String,
    pub is_custom: bool,
}

impl CollectionSystemDecl {
    /// `displayIfEmpty` (Batocera): false for the per-genre and
    /// per-arcade-board collections, which are not shown while empty.
    pub fn display_if_empty(&self) -> bool {
        !(self.r#type.is_genre_collection() || self.r#type.is_arcade_sub_system())
    }

    /// `CollectionSystemDecl()` value-initialized, what
    /// `mCollectionSystemDeclsIndex[name]` inserts for an unknown name: type
    /// 0 (`AUTO_ALL_GAMES`), empty strings, not custom.
    fn value_initialized() -> Self {
        Self {
            r#type: CollectionSystemType::AutoAllGames,
            name: String::new(),
            long_name: String::new(),
            default_sort: String::new(),
            theme_folder: String::new(),
            is_custom: false,
        }
    }
}

/// `struct CollectionSystemData`.
#[derive(Clone)]
pub struct CollectionSystemData {
    pub system: SystemDataRef,
    pub decl: CollectionSystemDecl,
    pub is_enabled: bool,
    pub is_populated: bool,
    pub needs_save: bool,
}

/// Which of the two maps an entry lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MapKind {
    /// `mAutoCollectionSystemsData`.
    Auto,
    /// `mCustomCollectionSystemsData`.
    Custom,
}

/// The members of `class CollectionSystemManager`.
struct State {
    collection_env_data: Rc<SystemEnvironmentData>,
    collection_system_decls_index: BTreeMap<String, CollectionSystemDecl>,
    auto_collection_systems_data: BTreeMap<String, CollectionSystemData>,
    custom_collection_systems_data: BTreeMap<String, CollectionSystemData>,
    is_editing_custom: bool,
    editing_collection: String,
    /// `mEditingCollectionSystemData`: the key of the entry of
    /// `custom_collection_systems_data` it points to.
    editing_collection_system_data: Option<String>,
    first_press_ms: u32,
    custom_collections_bundle: Option<SystemDataRef>,
    random_collection: Option<SystemDataRef>,
    /// Whether the per-genre and per-arcade-board declarations were added
    /// (Batocera adds them in the constructor; here on first need, see
    /// [`ensure_extra_decls`]).
    extra_decls_loaded: bool,
    /// While `updateSystemsList` runs: Batocera's `mSystemsFromTheme`, the
    /// theme folders scanned once (on first use) instead of once per
    /// `themeFolderExists` call.
    systems_from_theme: Option<Option<Vec<String>>>,
    /// Batocera's `CollectionSystemData::filteredIndex`, kept beside the
    /// map: the filter of each dynamic collection (C5,
    /// `<collections>/<name>.xcc`), by name. A custom collection without
    /// an entry is an editable one.
    filtered_indexes: BTreeMap<String, Rc<RefCell<CollectionFilter>>>,
}

impl State {
    fn map(&self, kind: MapKind) -> &BTreeMap<String, CollectionSystemData> {
        match kind {
            MapKind::Auto => &self.auto_collection_systems_data,
            MapKind::Custom => &self.custom_collection_systems_data,
        }
    }

    fn map_mut(&mut self, kind: MapKind) -> &mut BTreeMap<String, CollectionSystemData> {
        match kind {
            MapKind::Auto => &mut self.auto_collection_systems_data,
            MapKind::Custom => &mut self.custom_collection_systems_data,
        }
    }

    /// `mCollectionSystemDeclsIndex[name]` (`std::map::operator[]`:
    /// inserts a value-initialized declaration for an unknown name).
    fn decl_index(&mut self, name: &str) -> CollectionSystemDecl {
        self.collection_system_decls_index
            .entry(name.to_owned())
            .or_insert_with(CollectionSystemDecl::value_initialized)
            .clone()
    }

    /// `map[name]` for an entry ES knows exists (`operator[]` on a
    /// missing entry would give a null `system`, dereferenced right away).
    fn entry(&self, kind: MapKind, name: &str) -> CollectionSystemData {
        self.map(kind)
            .get(name)
            .unwrap_or_else(|| panic!("collection \"{name}\" is not loaded"))
            .clone()
    }
}

thread_local! {
    /// `CollectionSystemManager::sInstance`.
    static INSTANCE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// `CollectionSystemManager::get()->...`: the manager's state for the
/// duration of `f`, which must not call out of this module's state.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    INSTANCE.with(|i| {
        f(i.borrow_mut()
            .as_mut()
            .expect("CollectionSystemManager used before init()"))
    })
}

#[cfg(test)]
pub(crate) use views::use_real_view_controller;

/// The calls into `ViewController::get()`. A seam: the tests replace the
/// view controller with a double.
mod views {
    use super::*;
    use crate::app::views::gamelist::i_game_list_view::IGameListViewRef;
    #[cfg(not(test))]
    use crate::app::views::view_controller;

    #[cfg(test)]
    pub(super) trait Double {
        fn find_game_list_view(&self, system: &SystemDataRef) -> Option<IGameListViewRef>;
        fn on_file_changed(&self, file: &FileDataRef, change: FileChangeType);
        fn remove_game_list_view(&self, system: &SystemDataRef);
    }

    #[cfg(test)]
    thread_local! {
        pub(super) static DOUBLE: RefCell<Option<Rc<dyn Double>>> = const { RefCell::new(None) };
    }

    /// The double; tests of other modules install none: no view is made.
    #[cfg(test)]
    fn double() -> Option<Rc<dyn Double>> {
        DOUBLE.with(|d| d.borrow().clone())
    }

    /// The double calling the real view controller, as the release build
    /// does (`ViewController::get()` panics when there is none).
    #[cfg(test)]
    struct RealViewController;

    #[cfg(test)]
    impl Double for RealViewController {
        fn find_game_list_view(&self, system: &SystemDataRef) -> Option<IGameListViewRef> {
            crate::app::views::view_controller::get().find_game_list_view(system)
        }
        fn on_file_changed(&self, file: &FileDataRef, change: FileChangeType) {
            crate::app::views::view_controller::get().on_file_changed(file, change);
        }
        fn remove_game_list_view(&self, system: &SystemDataRef) {
            crate::app::views::view_controller::get().remove_game_list_view(system);
        }
    }

    /// Tests of other modules: the collections call the real view
    /// controller (`true`) or no view at all (`false`, the default).
    #[cfg(test)]
    pub(crate) fn use_real_view_controller(real: bool) {
        let double: Option<Rc<dyn Double>> = real.then(|| Rc::new(RealViewController) as _);
        DOUBLE.with(|d| *d.borrow_mut() = double);
    }

    /// Batocera's `ViewController::get()->getGameListView(system, false)`:
    /// the view if it was made (views are made when first shown; the
    /// collections never make one).
    #[cfg(not(test))]
    pub(super) fn find_game_list_view(system: &SystemDataRef) -> Option<IGameListViewRef> {
        view_controller::get().find_game_list_view(system)
    }

    /// `ViewController::get()->onFileChanged(file, change)`.
    #[cfg(not(test))]
    pub(super) fn on_file_changed(file: &FileDataRef, change: FileChangeType) {
        view_controller::get().on_file_changed(file, change);
    }

    /// `ViewController::get()->removeGameListView(system)`.
    #[cfg(not(test))]
    pub(super) fn remove_game_list_view(system: &SystemDataRef) {
        view_controller::get().remove_game_list_view(system);
    }

    #[cfg(test)]
    pub(super) fn find_game_list_view(system: &SystemDataRef) -> Option<IGameListViewRef> {
        double()?.find_game_list_view(system)
    }

    /// Batocera's `view->remove(entry)` when the view of `system` was
    /// made, else `delete entry` (taken out of its folder and its index).
    pub(super) fn remove_entry(system: &SystemDataRef, entry: &FileDataRef, refresh_view: bool) {
        match find_game_list_view(system) {
            Some(view) => view.borrow_mut().remove(entry, false, refresh_view),
            None => entry.destroy(),
        }
    }

    #[cfg(test)]
    pub(super) fn on_file_changed(file: &FileDataRef, change: FileChangeType) {
        if let Some(d) = double() {
            d.on_file_changed(file, change);
        }
    }

    #[cfg(test)]
    pub(super) fn remove_game_list_view(system: &SystemDataRef) {
        if let Some(d) = double() {
            d.remove_game_list_view(system);
        }
    }
}

/// What Batocera's collections need from modules written in parallel
/// (wave 1: reference data, systems). A seam like [`views`]: the
/// non-test bodies are stubs to be wired to those modules (each says to
/// what), the tests install a double ([`deps::TestDeps`]).
///
/// Every function is called only while populating a collection that uses
/// it, so nothing here runs (or loads) for disabled collections.
pub(crate) mod deps {
    #[cfg(test)]
    use std::cell::RefCell;

    use super::{FileData, SystemData};

    /// A top-level genre (`GameGenre` with `parentId == 0`).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct GenreInfo {
        /// `id`.
        pub id: i32,
        /// `nom_en`: the English name (the collection's name is built
        /// from it).
        pub name_en: String,
        /// `getLocalizedName()`: the collection's long name.
        pub localized_name: String,
    }

    /// The `SystemMetadata` fields the system sorts use.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct SystemMetadata {
        /// `manufacturer`.
        pub manufacturer: String,
        /// `hardwareType`.
        pub hardware_type: String,
        /// `releaseYear`.
        pub release_year: i32,
    }

    /// Batocera's genre ids of the light gun, wheel, trackball and spinner
    /// genres (`GENRE_LIGHTGUN`..`GENRE_SPINNER`), which have their own
    /// automatic collections instead of a genre collection.
    pub const DEVICE_GENRES: [i32; 4] = [32, 33, 34, 35];

    /// The doubles of the tests.
    #[cfg(test)]
    #[derive(Default)]
    pub struct TestDeps {
        pub genres: Vec<GenreInfo>,
        /// Genre ids per game file stem (parents included).
        pub game_genres: std::collections::HashMap<String, Vec<i32>>,
        /// Flags (`vertical`, `lightgun`, `wheel`, `trackball`,
        /// `spinner`) per game file stem.
        pub game_flags: std::collections::HashMap<String, Vec<&'static str>>,
        pub cheevos_unsupported: Vec<String>,
        pub arcade_systems: Vec<(u16, &'static str, &'static str)>,
        pub metadata: std::collections::HashMap<String, SystemMetadata>,
        pub manufacturer_supported: bool,
        /// How many times the genre table was asked for.
        pub genre_loads: std::cell::Cell<u32>,
    }

    #[cfg(test)]
    thread_local! {
        pub static TEST: RefCell<TestDeps> = RefCell::default();
    }

    #[cfg(test)]
    fn stem(game: &FileData) -> String {
        crate::core::utils::file_system_util::get_stem(game.get_path())
    }

    #[cfg(test)]
    fn has_flag(game: &FileData, flag: &str) -> bool {
        TEST.with(|t| {
            t.borrow()
                .game_flags
                .get(&stem(game))
                .is_some_and(|f| f.contains(&flag))
        })
    }

    /// The top-level genres, without their parents (`Genres::getGameGenres()`
    /// filtered on `parentId == 0`). Wire to `crate::app::genres` (D6):
    /// loads the genre table (lazy-once).
    #[cfg(not(test))]
    pub fn top_level_genres() -> Vec<GenreInfo> {
        crate::app::genres::get_game_genres()
            .iter()
            .filter(|g| g.parent_id == 0)
            .map(|g| GenreInfo {
                id: g.id,
                name_en: g.nom_en.clone(),
                localized_name: g.get_localized_name().to_owned(),
            })
            .collect()
    }
    #[cfg(test)]
    pub fn top_level_genres() -> Vec<GenreInfo> {
        TEST.with(|t| {
            let t = t.borrow();
            t.genre_loads.set(t.genre_loads.get() + 1);
            t.genres.clone()
        })
    }

    /// `Genres::genreExists(&game->getMetadata(), id)`: whether one of the
    /// game's genre ids, or the parent of one of them, is `id`. Wire to
    /// `crate::app::genres` (D6).
    #[cfg(not(test))]
    pub fn game_has_genre(game: &FileData, id: i32) -> bool {
        // the ids are derived from the free-text genre without writing
        // them, so the game is not marked changed
        crate::app::genres::genre_filter_ids(&game.metadata.borrow()).contains(&id)
    }
    #[cfg(test)]
    pub fn game_has_genre(game: &FileData, id: i32) -> bool {
        TEST.with(|t| {
            t.borrow()
                .game_genres
                .get(&stem(game))
                .is_some_and(|g| g.contains(&id))
        })
    }

    /// `FileData::isVerticalArcadeGame()`: an arcade system's game whose
    /// set is vertical (D33; looked up once per game).
    #[cfg(not(test))]
    pub fn is_vertical_arcade_game(game: &FileData) -> bool {
        game.is_vertical_arcade_game()
    }
    #[cfg(test)]
    pub fn is_vertical_arcade_game(game: &FileData) -> bool {
        has_flag(game, "vertical")
    }

    /// `FileData::isLightGunGame()` (D34; looked up once per game).
    #[cfg(not(test))]
    pub fn is_lightgun_game(game: &FileData) -> bool {
        game.is_lightgun_game()
    }
    #[cfg(test)]
    pub fn is_lightgun_game(game: &FileData) -> bool {
        has_flag(game, "lightgun")
    }

    /// `FileData::isWheelGame()`.
    #[cfg(not(test))]
    pub fn is_wheel_game(game: &FileData) -> bool {
        game.is_wheel_game()
    }
    #[cfg(test)]
    pub fn is_wheel_game(game: &FileData) -> bool {
        has_flag(game, "wheel")
    }

    /// `FileData::isTrackballGame()`.
    #[cfg(not(test))]
    pub fn is_trackball_game(game: &FileData) -> bool {
        game.is_trackball_game()
    }
    #[cfg(test)]
    pub fn is_trackball_game(game: &FileData) -> bool {
        has_flag(game, "trackball")
    }

    /// `FileData::isSpinnerGame()`.
    #[cfg(not(test))]
    pub fn is_spinner_game(game: &FileData) -> bool {
        game.is_spinner_game()
    }
    #[cfg(test)]
    pub fn is_spinner_game(game: &FileData) -> bool {
        has_flag(game, "spinner")
    }

    /// `SystemData::isCheevosSupported()` (H6): the system's own check.
    #[cfg(not(test))]
    pub fn is_cheevos_supported(system: &SystemData) -> bool {
        system.is_cheevos_supported()
    }
    #[cfg(test)]
    pub fn is_cheevos_supported(system: &SystemData) -> bool {
        TEST.with(|t| {
            !t.borrow()
                .cheevos_unsupported
                .iter()
                .any(|s| s == system.get_name())
        })
    }

    /// `PlatformIds::ArcadeSystems`: (board id, short name, long name),
    /// e.g. `(6, "cps1", "CPS-1")`. Wire to `crate::app::platform_id`
    /// (D32).
    #[cfg(not(test))]
    pub fn arcade_systems() -> Vec<(u16, &'static str, &'static str)> {
        crate::app::platform_id::ARCADE_SYSTEMS.to_vec()
    }
    #[cfg(test)]
    pub fn arcade_systems() -> Vec<(u16, &'static str, &'static str)> {
        TEST.with(|t| t.borrow().arcade_systems.clone())
    }

    /// `getSystemMetadata()` of a game system (D23: `<manufacturer>`,
    /// `<hardware>`, `<release>` of `es_systems.cfg`). Wire to
    /// `crate::app::system_data`.
    #[cfg(not(test))]
    pub fn system_metadata(system: &SystemData) -> SystemMetadata {
        let m = system.get_system_metadata_or_default();
        SystemMetadata {
            manufacturer: m.manufacturer,
            hardware_type: m.hardware_type,
            release_year: m.release_year,
        }
    }
    #[cfg(test)]
    pub fn system_metadata(system: &SystemData) -> SystemMetadata {
        TEST.with(|t| {
            t.borrow()
                .metadata
                .get(system.get_name())
                .cloned()
                .unwrap_or_default()
        })
    }

    /// `SystemData::IsManufacturerSupported`: whether a loaded system has
    /// a manufacturer (D23). Wire to `crate::app::system_data`.
    #[cfg(not(test))]
    pub fn is_manufacturer_supported() -> bool {
        crate::app::system_data::is_manufacturer_supported()
    }
    #[cfg(test)]
    pub fn is_manufacturer_supported() -> bool {
        TEST.with(|t| t.borrow().manufacturer_supported)
    }
}

/// ES's `mWindow->setInfoPopup(new GuiInfoPopup(mWindow, message,
/// duration, fadein, fadeout))`, shown as Batocera's notification
/// (`displayNotificationMessage(message, duration)`: a toast, stacked
/// with the others) for the same `duration` (owner's decision: Batocera's
/// notifications instead of ES's popup for the collection edit messages).
fn notify(message: &str, duration: i32) {
    window::display_notification_message(message, duration);
}

/* Handling the getting, initialization, deinitialization, saving and deletion of
 * a CollectionSystemManager Instance */

/// `CollectionSystemManager::init(window)`: `new CollectionSystemManager(window)`.
/// Initializes the manager on this thread unless it already is (tests that
/// build their own systems, the way `main` does before the views).
#[cfg(test)]
pub(crate) fn ensure_init_for_tests() {
    if INSTANCE.with(|i| i.borrow().is_none()) {
        init();
    }
}

pub fn init() {
    debug_assert!(INSTANCE.with(|i| i.borrow().is_none()));

    #[rustfmt::skip]
    let system_decls = [
        //type                                      name             long name (display)  default sort (key, order)   theme folder            isCustom
        (CollectionSystemType::AutoAllGames,        "all",           n_("all games"),         "name, ascending",          "auto-allgames",        false),
        (CollectionSystemType::AutoLastPlayed,      "recent",        n_("last played"),       "last played, descending",  "auto-lastplayed",      false),
        (CollectionSystemType::AutoFavorites,       "favorites",     n_("favorites"),         "name, ascending",          "auto-favorites",       false),
        (CollectionSystemType::AutoRandom,          RANDOM_COLL_ID,  n_("random"),            "name, ascending",          "auto-random",          false),
        (CollectionSystemType::CustomCollection,    CUSTOM_COLL_ID,  n_("collections"),       "name, ascending",          "custom-collections",   true),
        // Batocera's automatic collections (C1, C2)
        (CollectionSystemType::AutoAt2Players,      "2players",      n_("2 players"),         "name, ascending",          "auto-at2players",      false),
        (CollectionSystemType::AutoAt4Players,      "4players",      n_("4 players"),         "name, ascending",          "auto-at4players",      false),
        (CollectionSystemType::AutoNeverPlayed,     "neverplayed",   n_("never played"),      "name, ascending",          "auto-neverplayed",     false),
        (CollectionSystemType::AutoRetroAchievements, "retroachievements", n_("RetroAchievements"), "name, ascending",   "auto-retroachievements", false),
        // Arcade meta
        (CollectionSystemType::AutoArcade,          "arcade",        n_("arcade"),            "name, ascending",          "arcade",               false),
        (CollectionSystemType::AutoVerticalArcade,  "vertical",      n_("vertical arcade"),   "name, ascending",          "auto-verticalarcade",  false),
        (CollectionSystemType::AutoLightgun,        "lightgun",      n_("lightgun games"),    "name, ascending",          "auto-lightgun",        false),
        (CollectionSystemType::AutoWheel,           "wheel",         n_("wheel games"),       "name, ascending",          "auto-wheel",           false),
        (CollectionSystemType::AutoTrackball,       "trackball",     n_("trackball games"),   "name, ascending",          "auto-trackball",       false),
        (CollectionSystemType::AutoSpinner,         "spinner",       n_("spinner games"),     "name, ascending",          "auto-spinner",         false),
    ];
    // (the per-genre and per-arcade-board declarations are added on first
    // need: ensure_extra_decls)

    // create a map
    let mut collection_system_decls_index = BTreeMap::new();
    for (r#type, name, long_name, default_sort, theme_folder, is_custom) in system_decls {
        collection_system_decls_index.insert(
            name.to_owned(),
            CollectionSystemDecl {
                r#type,
                name: name.to_owned(),
                long_name: long_name.to_owned(),
                default_sort: default_sort.to_owned(),
                theme_folder: theme_folder.to_owned(),
                is_custom,
            },
        );
    }

    // creating standard environment data
    let collection_env_data = Rc::new(SystemEnvironmentData {
        start_path: String::new(),
        search_extensions: Vec::new(),
        launch_command: String::new(),
        platform_ids: vec![PlatformId::PlatformIgnore],
        mister: None,
        roots: Vec::new(),
    });

    let path = get_collections_folder();
    if !file_system_util::exists(&path) {
        file_system_util::create_directory(&path);
    }

    // SDL_GetTicks() counts from SDL_Init, long before the first Y press:
    // start the shared clock now so that the first press is not taken for
    // a double press (mFirstPressMs starts at 0)
    get_ticks();

    INSTANCE.with(|i| {
        *i.borrow_mut() = Some(State {
            collection_env_data,
            collection_system_decls_index,
            auto_collection_systems_data: BTreeMap::new(),
            custom_collection_systems_data: BTreeMap::new(),
            is_editing_custom: false,
            editing_collection: "Favorites".to_owned(),
            editing_collection_system_data: None,
            first_press_ms: 0,
            custom_collections_bundle: None,
            random_collection: None,
            extra_decls_loaded: false,
            systems_from_theme: None,
            filtered_indexes: BTreeMap::new(),
        });
    });
}

/// `CollectionSystemManager::deinit()`: `delete sInstance`, whose
/// destructor removes the collections from the displayed systems, saves
/// the populated custom collections and deletes their systems.
pub fn deinit() {
    if INSTANCE.with(|i| i.borrow().is_none()) {
        return;
    }

    remove_collections_from_displayed_systems();
    personal_home::deinit();

    // iterate the map
    let customs: Vec<CollectionSystemData> =
        with(|s| s.custom_collection_systems_data.values().cloned().collect());
    for it in &customs {
        if it.is_populated {
            save_custom_collection(&it.system);
        }
        it.system.destroy();
    }
    INSTANCE.with(|i| *i.borrow_mut() = None);
}

/// `saveCustomCollection(sys)`: writes the collection's config file (one
/// full path per line) if it needs saving.
pub fn save_custom_collection(sys: &SystemDataRef) -> bool {
    let name = sys.get_name();
    let found = with(|s| s.custom_collection_systems_data.get(name).cloned());
    let Some(sys_data) = found else {
        log::error!("Couldn't find collection to save! {name}");
        return false;
    };

    // Batocera bug fixed: a dynamic collection (C5) whose game was deleted
    // or edited got a `custom-<name>.cfg` written next to its `.xcc`,
    // turning it into an editable collection at the next start; it is its
    // filter and has no list of games to write
    if is_dynamic_collection(name) {
        return true;
    }

    if sys_data.needs_save {
        let abs_collection_fn = get_custom_collection_config_path(name);
        // ES iterates getChildrenByFilename(), an unordered_map; the same
        // keys are written here in the order of the children list
        // Batocera writes the paths relative to the storage root (C6); ES
        // cannot read those, so its absolute paths are kept unless
        // PortableCollections is on
        let relative_to = settings::get_bool_or("PortableCollections", false)
            .then(|| crate::core::paths::get().root.clone());
        let mut text = String::new();
        for game in sys.get_root_folder().get_children().iter() {
            let mut path = game.get_key();
            if let Some(relative_to) = &relative_to {
                // Allow collection items to be portable, relative to home
                path = file_system_util::create_relative_path(&path, relative_to, true, true);
            }
            text += &path;
            text.push('\n');
        }
        // ES bug fixed: ES truncates the file in place (a power cut during
        // the save loses the collection) and ignores write errors; the file
        // is replaced atomically, and a failed write is reported like a
        // failed open
        if let Err(e) = file_system_util::write_file_atomic(&abs_collection_fn, text.as_bytes()) {
            let err_no = e.raw_os_error().unwrap_or(0);
            log::error!(
                "Failed to create file, collection not created: {abs_collection_fn}: {} ({err_no})",
                strerror(err_no)
            );
            return false;
        }
    }
    true
}

/// C `strerror(errnum)`.
fn strerror(errnum: i32) -> String {
    crate::core::sys::strerror(errnum)
}

/* Methods to load all Collections into memory, and handle enabling the active ones */

/// `loadCollectionSystems(bool async = false)`: loads all Collection
/// Systems.
pub fn load_collection_systems(r#async: bool) {
    init_auto_collection_systems();
    let decl = with(|s| s.decl_index(CUSTOM_COLL_ID));
    let bundle = create_new_collection_entry(&decl.name.clone(), decl, CollectionFlags::NONE);
    with(|s| s.custom_collections_bundle = Some(bundle));
    // (the displayed lists of the bundled collections depend on it)
    crate::app::file_data::data_changed();
    // we will also load custom systems here
    init_custom_collection_systems();
    if !settings::get_string("CollectionSystemsAuto").is_empty()
        || !settings::get_string("CollectionSystemsCustom").is_empty()
        || personal_home::is_enabled()
    {
        // Now see which ones are enabled
        load_enabled_list_from_settings();

        // add to the main System Vector, and create Views as needed
        if !r#async {
            update_systems_list();
        }
    }
}

/// `loadEnabledListFromSettings()`: loads settings.
pub fn load_enabled_list_from_settings() {
    // we parse the auto collection settings list
    let auto_selected = string_util::delimited_string_to_vector(
        &settings::get_string("CollectionSystemsAuto"),
        ",",
        true,
    );

    // we parse the custom collection settings list
    let custom_selected = string_util::delimited_string_to_vector(
        &settings::get_string("CollectionSystemsCustom"),
        ",",
        true,
    );

    // Batocera's automatic collections get their system once enabled
    ensure_auto_entries(auto_selected.iter().map(String::as_str));

    with(|s| {
        // iterate the map
        for (name, data) in s.auto_collection_systems_data.iter_mut() {
            data.is_enabled = auto_selected.contains(name);
        }

        // iterate the map
        for (name, data) in s.custom_collection_systems_data.iter_mut() {
            data.is_enabled = custom_selected.contains(name);
        }
    });
}

/// `updateSystemsList()`: updates enabled system list in System View.
///
/// With `SortSystems` set (Batocera's SORT SYSTEMS, C11; its default is
/// `manufacturer`), the systems are sorted by full name, or by the
/// systems' metadata when the systems have some, and the "retropie" /
/// "retrobat" system goes last. With `SortSystems` empty, ES's order and
/// ES's `SortAllSystems` apply; on a Batocera installation Batocera's
/// (the game systems as loaded, the custom collections, the automatic
/// collections, then the bundle).
pub fn update_systems_list() {
    // Batocera: the theme folders are scanned once for the whole update
    // (on first use)
    with(|s| s.systems_from_theme = Some(None));

    let sort_mode = settings::get_string("SortSystems");
    let metadata_sort = if !sort_mode.is_empty() && deps::is_manufacturer_supported() {
        SystemSort::from_setting(&sort_mode)
    } else {
        None
    };

    // remove all Collection Systems
    remove_collections_from_displayed_systems();
    // add custom enabled ones
    add_enabled_collections_to_displayed_systems(MapKind::Custom, false);

    if sort_mode.is_empty() && crate::core::installation::is_batocera() {
        // Batocera's order on a Batocera installation (no ES
        // `SortAllSystems` there): the game systems as loaded, the custom
        // collections by name, the automatic collections, then the bundle
        add_enabled_collections_to_displayed_systems(MapKind::Auto, false);
        push_custom_collections_bundle(false);
        // finally, add random
        add_enabled_collections_to_displayed_systems(MapKind::Auto, true);
    } else if sort_mode.is_empty() {
        if settings::get_bool("SortAllSystems") {
            with_system_vector(|systems| {
                // sort custom individual systems with other systems
                // (std::sort is not stable; systems never compare equal unless
                // their names only differ in case)
                systems.sort_by(system_ordering);

                // move RetroPie system to end, before auto collections
                if let Some(i) = systems.iter().position(|s| s.get_name() == "retropie") {
                    let retro_pie_system = systems.remove(i);
                    systems.push(retro_pie_system);
                }
            });
        }

        let pushed = push_custom_collections_bundle(false);

        // add auto enabled ones except random
        add_enabled_collections_to_displayed_systems(MapKind::Auto, false);
        // Batocera's genre and arcade board collections may have been
        // bundled: the bundle is sorted again, and added after them if it
        // was empty
        if with(|s| s.extra_decls_loaded) {
            push_custom_collections_bundle(pushed);
        }
        // finally, add random
        add_enabled_collections_to_displayed_systems(MapKind::Auto, true);
    } else {
        if metadata_sort.is_none() {
            // alphabetical (or no system metadata): by full name
            with_system_vector(|systems| {
                systems.sort_by_cached_key(|s| string_util::to_upper(s.get_full_name()));
            });
        }

        // add auto enabled ones except random
        add_enabled_collections_to_displayed_systems(MapKind::Auto, false);
        // Add custom collections bundle to the system list, if there are items
        push_custom_collections_bundle(false);
        // finally, add random
        add_enabled_collections_to_displayed_systems(MapKind::Auto, true);

        if let Some(sort) = metadata_sort {
            sort_systems_by_metadata(sort);
        }

        // Move RetroPie / Retrobat system to end
        with_system_vector(|systems| {
            if let Some(i) = systems
                .iter()
                .position(|s| s.get_name() == "retropie" || s.get_name() == "retrobat")
            {
                let retro_pie_system = systems.remove(i);
                systems.push(retro_pie_system);
            }
        });
    }

    // Degauss's personal folders and the user's order (off by default)
    for system in personal_home::apply() {
        views::remove_game_list_view(&system);
    }

    // (ES creates the views of the collections here, before the reload;
    // Batocera's views are made when first shown)

    // if we were editing a custom collection, and it's no longer enabled, exit edit mode
    let exit = with(|s| {
        s.is_editing_custom
            && !s
                .editing_collection_system_data
                .as_ref()
                .is_some_and(|key| s.entry(MapKind::Custom, key).is_enabled)
    });
    if exit {
        exit_edit_mode(false);
    }

    with(|s| s.systems_from_theme = None);
}

/// Sorts the custom collections bundle and adds it to the displayed
/// systems (unless `already_pushed`) if it holds collections; returns
/// whether it is displayed.
fn push_custom_collections_bundle(already_pushed: bool) -> bool {
    let bundle = custom_collections_bundle();
    if bundle.get_root_folder().get_children().is_empty() {
        return already_pushed;
    }
    let default_sort = with(|s| s.decl_index(CUSTOM_COLL_ID).default_sort);
    bundle
        .get_root_folder()
        .sort(&collection_sort_type(bundle.get_name(), &default_sort));
    if !already_pushed {
        with_system_vector(|v| v.push(bundle.clone()));
    }
    true
}

/// Batocera's system sorts by metadata (`SortSystems`, C11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SystemSort {
    /// `manufacturer`: collections last, then manufacturer, release year,
    /// name.
    Manufacturer,
    /// `hardware`: collections last, then hardware type, name.
    Hardware,
    /// `hardware-year`: collections last, then hardware type, release
    /// year.
    HardwareYear,
    /// `releaseDate`: release year (collections first among equals), name.
    ReleaseDate,
    /// `subgroup`: collections last, then manufacturer, hardware type,
    /// release year, name.
    Subgroup,
}

impl SystemSort {
    /// The sort of a `SortSystems` value; `None` for the alphabetical sort
    /// (`alpha` or any other value).
    fn from_setting(mode: &str) -> Option<Self> {
        match mode {
            "manufacturer" => Some(Self::Manufacturer),
            "hardware" => Some(Self::Hardware),
            "hardware-year" => Some(Self::HardwareYear),
            "releaseDate" => Some(Self::ReleaseDate),
            "subgroup" => Some(Self::Subgroup),
            _ => None,
        }
    }
}

/// What the metadata sorts compare of a system, upper-cased once.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SystemSortKey {
    collection: bool,
    manufacturer: String,
    hardware: String,
    year: i32,
    name: String,
}

impl SystemSortKey {
    /// Batocera's comparators, as "a sorts before b".
    fn less(&self, b: &Self, sort: SystemSort) -> bool {
        let a = self;
        if sort == SystemSort::ReleaseDate {
            if a.year != b.year {
                return a.year < b.year;
            }
            // Move collection at Begin
            if a.collection != b.collection {
                return !b.collection;
            }
            // Then by name
            return a.name < b.name;
        }

        // Move collection at End
        if a.collection != b.collection {
            return b.collection;
        }

        if matches!(sort, SystemSort::Hardware | SystemSort::HardwareYear) {
            // Order by hardware
            if a.hardware != b.hardware {
                return a.hardware < b.hardware;
            }
            if sort == SystemSort::HardwareYear {
                // Then by year
                return a.year < b.year;
            }
            // Then by name
            return a.name < b.name;
        }

        // Move custom collections before auto collections
        if a.collection && b.collection && a.hardware != b.hardware {
            return a.hardware > b.hardware;
        }
        // Order by manufacturer
        if a.manufacturer != b.manufacturer {
            return a.manufacturer < b.manufacturer;
        }
        // Order by hardware
        if sort == SystemSort::Subgroup
            && (!a.collection || !b.collection)
            && a.hardware != b.hardware
        {
            return a.hardware < b.hardware;
        }
        // Then by release date
        if a.year != b.year {
            return a.year < b.year;
        }
        // Then by name
        a.name < b.name
    }
}

/// Sorts the displayed systems with a metadata sort. The collections'
/// metadata are Batocera's: manufacturer and hardware type "Custom
/// collections" or "Collections", year 0.
fn sort_systems_by_metadata(sort: SystemSort) {
    let customs: Vec<SystemDataRef> = with(|s| {
        s.custom_collection_systems_data
            .values()
            .map(|d| d.system.clone())
            .chain(s.custom_collections_bundle.clone())
            .collect()
    });
    let systems = system_data::system_vector();
    let mut keyed: Vec<(SystemSortKey, SystemDataRef)> = systems
        .into_iter()
        .map(|sys| {
            let key = if sys.is_collection() {
                let custom = customs.iter().any(|c| Rc::ptr_eq(c, &sys));
                let kind = string_util::to_upper(system_data::collection_kind(custom));
                SystemSortKey {
                    collection: true,
                    manufacturer: kind.clone(),
                    hardware: kind,
                    year: 0,
                    name: string_util::to_upper(sys.get_name()),
                }
            } else {
                let md = deps::system_metadata(&sys);
                SystemSortKey {
                    collection: false,
                    manufacturer: string_util::to_upper(&md.manufacturer),
                    hardware: string_util::to_upper(&md.hardware_type),
                    year: md.release_year,
                    name: string_util::to_upper(sys.get_name()),
                }
            };
            (key, sys)
        })
        .collect();
    // (std::sort; stable here, so systems comparing equal keep their order)
    keyed.sort_by(|(a, _), (b, _)| {
        if a.less(b, sort) {
            Ordering::Less
        } else if b.less(a, sort) {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    });
    with_system_vector(|v| {
        v.clear();
        v.extend(keyed.into_iter().map(|(_, s)| s));
    });
}

/// [`system_sort`] as an ordering.
fn system_ordering(a: &SystemDataRef, b: &SystemDataRef) -> Ordering {
    if system_sort(a, b) {
        Ordering::Less
    } else if system_sort(b, a) {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// `mCustomCollectionsBundle`, set by `loadCollectionSystems`.
fn custom_collections_bundle() -> SystemDataRef {
    with(|s| s.custom_collections_bundle.clone()).expect("collection systems not loaded")
}

/// Every collection, auto ones first: `allCollections.insert(auto)` then
/// `allCollections.insert(custom)` (which keeps the auto entry on a name
/// clash).
fn all_collections() -> BTreeMap<String, CollectionSystemData> {
    with(|s| {
        let mut all = s.auto_collection_systems_data.clone();
        for (name, data) in &s.custom_collection_systems_data {
            all.entry(name.clone()).or_insert_with(|| data.clone());
        }
        all
    })
}

/* Methods to manage collection files related to a source FileData */

/// `refreshCollectionSystems(FileData* file)`: updates all collection
/// files related to the source file.
///
/// Returns whether the view of `file`'s system was told the file changed
/// (it was added to a collection): not in ES, see
/// [`toggle_game_in_collection_named`].
pub fn refresh_collection_systems(file: &FileDataRef) -> bool {
    if !file.get_system().is_game_system() || file.get_type() != FileType::Game {
        return false;
    }

    let all_collections = all_collections();

    let mut source_notified = false;
    for sys_data in all_collections.values() {
        source_notified |= update_collection_system(file, sys_data);
    }
    // the personal folders' entries of the game
    for (_, entry) in personal_home::entries_of(file) {
        entry.refresh_metadata();
        views::on_file_changed(&entry, FileChangeType::FileMetadataChanged);
    }
    source_notified
}

/// `updateCollectionSystem(file, sysData)`; returns whether the view of
/// `file`'s system was told the file changed (it was added).
pub fn update_collection_system(file: &FileDataRef, sys_data: &CollectionSystemData) -> bool {
    if !sys_data.is_populated {
        return false;
    }
    let mut source_notified = false;

    // collection files use the full path as key, to avoid clashes
    let key = file.get_full_path();

    let cur_sys = sys_data.system.clone();
    let root_folder = cur_sys.get_root_folder().clone();
    let found = root_folder.get_children_by_filename().get(&key).cloned();
    let name = cur_sys.get_name().to_owned();

    if let Some(collection_entry) = found {
        // if we found it, we need to update it
        // remove from index, so we can re-index metadata after refreshing
        cur_sys
            .get_index()
            .borrow_mut()
            .remove_from_index(&collection_entry);
        collection_entry.refresh_metadata();
        // found and we are removing
        if name == "favorites" && file.metadata.borrow().get("favorite") == "false" {
            // need to check if still marked as favorite, if not remove
            views::remove_entry(&cur_sys, &collection_entry, true);
        } else {
            // re-index with new metadata
            cur_sys
                .get_index()
                .borrow_mut()
                .add_to_index(&collection_entry);
            views::on_file_changed(&collection_entry, FileChangeType::FileMetadataChanged);
        }
    } else {
        // we didn't find it here - we need to check if we should add it
        let add = {
            let md = file.metadata.borrow();
            // ES compares the strings: "10" > "0", "" < "0"
            (name == "recent"
                && md.get("playcount") > "0"
                && include_file_in_auto_collections(file))
                || (name == "favorites" && md.get("favorite") == "true")
        };
        if add {
            let new_game = FileData::new_collection(file, &cur_sys);
            root_folder.add_child(&new_game);
            cur_sys.get_index().borrow_mut().add_to_index(&new_game);
            views::on_file_changed(file, FileChangeType::FileMetadataChanged);
            source_notified = true;
            if let Some(view) = views::find_game_list_view(&cur_sys) {
                view.borrow_mut()
                    .on_file_changed(&new_game, FileChangeType::FileMetadataChanged);
            }
        }
    }
    // ES quirk: mCollectionSystemDeclsIndex[name] inserts a value-initialized
    // declaration (not custom, empty theme folder) for a custom collection
    let default_sort = with(|s| s.decl_index(&name).default_sort);
    root_folder.sort(&collection_sort_type(&name, &default_sort));
    if name == "recent" {
        trim_collection_count(&root_folder, LAST_PLAYED_MAX, false);
        views::on_file_changed(&root_folder, FileChangeType::FileMetadataChanged);
        // Force re-calculation of cursor position
        if let Some(view) = views::find_game_list_view(&cur_sys) {
            view.borrow_mut().set_viewport_top(REFRESH_LIST_CURSOR_POS);
        }
    } else {
        views::on_file_changed(&root_folder, FileChangeType::FileSorted);
    }
    source_notified
}

/// The sort of a collection's games: the one saved for it
/// (`<collection>.sort`, chosen in the game list options), else its
/// declaration's `default_sort`; "recent" always its default, last
/// played, descending (Batocera's `sortLastPlayed`).
///
/// ES bug fixed: ES sorts a collection with its default sort at load and
/// at every refresh (each launch, each favorite toggle), so a sort the
/// user chose is lost at the next launch. ES never saves the chosen
/// sort, but this port does (Batocera's `<system>.sort`), applies it to
/// the game systems at load and decorates the collections' names for it:
/// the collections now keep it too, as Batocera's do (it sorts each
/// displayed list with the saved sort, and "recent" by last played).
fn collection_sort_type(name: &str, default_sort: &str) -> SortType {
    if name != "recent"
        && let Some(saved) = file_sorts::get_saved_system_sort_type(name)
    {
        return saved;
    }
    get_sort_type_from_string(default_sort)
}

/// `trimCollectionCount(rootFolder, limit, shuffle)`: removes the last
/// (or, shuffled, random) displayed games until at most `limit` are
/// displayed.
///
/// Not in ES (performance): ES makes the displayed list and the list of
/// displayed games again after each removal (quadratic: 0.35 s for a
/// thousand games played on the DE10-Nano, more for a random collection
/// limited from a large pool). Removing a game of a collection (a flat
/// folder) changes nothing else of either list, so both are made once:
/// the same games are removed in the same order. For a random collection
/// the games are shuffled once, not before each removal: the games
/// removed are as random (each one uniformly among those left), drawn
/// differently.
pub fn trim_collection_count(root_folder: &FileDataRef, limit: i32, shuffle: bool) {
    let cur_sys = root_folder.get_system();
    let shown: Vec<*const FileData> = root_folder
        .get_children_list_to_display()
        .iter()
        .map(Rc::as_ptr)
        .collect();
    let mut count = shown.len() as i32;
    if count > limit {
        let shown: std::collections::HashSet<*const FileData> = shown.into_iter().collect();
        let mut games = root_folder.get_files_recursive(FileType::Game.mask(), true);
        if shuffle {
            with_urng(|urng| games.shuffle(urng));
        }
        while count > limit {
            // ES reads games.back() of an empty vector (undefined behavior)
            // when the displayed children are folders only; stop instead
            let Some(game_to_remove) = games.pop() else {
                break;
            };
            if shown.contains(&Rc::as_ptr(&game_to_remove)) {
                count -= 1;
            }
            views::remove_entry(&cur_sys, &game_to_remove, false);
        }
    }
    views::on_file_changed(root_folder, FileChangeType::FileRemoved);
}

/// `deleteCollectionFiles(file)`: deletes all collection files from
/// collection systems related to the source file.
pub fn delete_collection_files(file: &FileDataRef) {
    // collection files use the full path as key, to avoid clashes
    let key = file.get_full_path();
    // find games in collection systems
    let mut all_collections = all_collections();

    for sys_data in all_collections.values_mut() {
        if sys_data.is_populated {
            let found = sys_data
                .system
                .get_root_folder()
                .get_children_by_filename()
                .get(&key)
                .cloned();
            if let Some(collection_entry) = found {
                sys_data.needs_save = true;
                // ES bug fixed: ES sets needsSave on its copy in
                // allCollections only, so the custom collection file kept
                // the deleted game; it is set on the collection itself
                let name = sys_data.system.get_name().to_owned();
                with(|s| {
                    if let Some(data) = s.custom_collection_systems_data.get_mut(&name)
                        && Rc::ptr_eq(&data.system, &sys_data.system)
                    {
                        data.needs_save = true;
                    }
                });
                let system_view_to_update = get_system_to_view(&sys_data.system);
                views::remove_entry(&system_view_to_update, &collection_entry, true);
            }
        }
    }
    // its shortcuts in the personal folders (saved, shown as not available
    // when the lists are made again)
    for (system, entry) in personal_home::entries_of(file) {
        views::remove_entry(&system, &entry, true);
    }
}

/// MiSTerStation (a disc archive unpacked in place, `mister::unpack`):
/// `new` takes the place of `old` (the same game at another path) in
/// every collection holding it. A populated collection swaps its entry (a
/// custom one is saved at once); the file of a custom collection not
/// loaded yet has its line rewritten, in the form it was written
/// (absolute, or relative to the storage root). `false` when a
/// collection file could not be written.
pub fn replace_game(old: &FileDataRef, new: &FileDataRef) -> bool {
    let mut saved = true;
    let old_key = old.get_full_path();
    let new_key = new.get_full_path();
    for (name, sys_data) in all_collections() {
        let custom = with(|s| s.custom_collection_systems_data.contains_key(&name));
        if !sys_data.is_populated {
            if custom && !is_dynamic_collection(&name) {
                saved &= rewrite_custom_collection_file(&name, &old_key, &new_key);
            }
            continue;
        }
        let cur_sys = sys_data.system.clone();
        let root_folder = cur_sys.get_root_folder().clone();
        let found = root_folder
            .get_children_by_filename()
            .get(&old_key)
            .cloned();
        let Some(entry) = found else {
            continue;
        };
        let new_game = FileData::new_collection(new, &cur_sys);
        root_folder.add_child(&new_game);
        cur_sys.get_index().borrow_mut().add_to_index(&new_game);
        views::remove_entry(&get_system_to_view(&cur_sys), &entry, false);
        let default_sort = with(|s| s.decl_index(&name).default_sort);
        root_folder.sort(&collection_sort_type(&name, &default_sort));
        views::on_file_changed(&root_folder, FileChangeType::FileSorted);
        if custom {
            with(|s| {
                if let Some(data) = s.custom_collection_systems_data.get_mut(&name)
                    && Rc::ptr_eq(&data.system, &cur_sys)
                {
                    data.needs_save = true;
                }
            });
            saved &= save_custom_collection(&cur_sys);
        }
    }
    saved
}

/// The line of `old_key` in the file of the custom collection `name`
/// (not loaded) names `new_key`; `false` when the file could not be
/// written.
fn rewrite_custom_collection_file(name: &str, old_key: &str, new_key: &str) -> bool {
    let path = get_custom_collection_config_path(name);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return true;
    };
    let mut root: Option<String> = None;
    let mut changed = false;
    let mut out = String::with_capacity(text.len() + new_key.len());
    for line in text.lines() {
        let relative = !line.is_empty() && !line.starts_with('/') && !line.starts_with('#');
        let key = if relative {
            let root = root.get_or_insert_with(|| crate::core::paths::get().root.clone());
            file_system_util::resolve_relative_path(line, root, true, true)
        } else {
            line.to_owned()
        };
        if key == old_key {
            changed = true;
            if relative {
                let root = root.get_or_insert_with(|| crate::core::paths::get().root.clone());
                out += &file_system_util::create_relative_path(new_key, root, true, true);
            } else {
                out += new_key;
            }
        } else {
            out += line;
        }
        out.push('\n');
    }
    if changed && let Err(e) = file_system_util::write_file_atomic(&path, out.as_bytes()) {
        log::error!("Failed to update the custom collection {path}: {e}");
        return false;
    }
    true
}

/// `isThemeGenericCollectionCompatible(genericCustomCollections)`: returns
/// whether the current theme is compatible with Automatic or Custom
/// Collections.
///
/// Only ES's own collections are checked: no RetroPie theme has folders
/// for Batocera's.
#[cfg(test)]
pub fn is_theme_generic_collection_compatible(generic_custom_collections: bool) -> bool {
    let cfg_sys: Vec<String> = with(|s| {
        s.collection_system_decls_index
            .values()
            .filter(|d| d.is_custom == generic_custom_collections && d.r#type.is_es_type())
            .map(|d| d.theme_folder.clone())
            .collect()
    });
    for sys in &cfg_sys {
        if !theme_folder_exists(sys) {
            return false;
        }
    }
    true
}

/// `isThemeCustomCollectionCompatible(stringVector)`.
#[cfg(test)]
pub fn is_theme_custom_collection_compatible(string_vector: &[String]) -> bool {
    if is_theme_generic_collection_compatible(true) {
        return true;
    }

    // get theme path
    let theme_sets = ThemeData::get_theme_sets();
    if let Some(set) = theme_sets.get(&settings::get_string("ThemeSet")) {
        let default_theme_file_path = set.path.clone() + "/theme.xml";
        if file_system_util::exists(&default_theme_file_path) {
            return true;
        }
    }

    for sys in string_vector {
        if !theme_folder_exists(sys) {
            return false;
        }
    }
    true
}

/// `getValidNewCollectionName(name, index = 0)`.
pub fn get_valid_new_collection_name(in_name: &str, index: i32) -> String {
    const VALID: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-[]() ";

    let mut name = in_name.to_owned();
    let infix = format!(" ({index})");

    if index == 0 {
        // get valid name (byte-wise, like find_first_not_of: every byte of
        // a multi-byte character is removed)
        name = name
            .bytes()
            .filter(|c| VALID.contains(c))
            .map(char::from)
            .collect();
    } else {
        name += &infix;
    }

    if name.is_empty() {
        name = "New Collection".to_owned();
    }

    if name != in_name {
        log::info!("Name collision, had to change name from: {in_name} to: {name}");
    }

    // (every declaration's name and theme folder is reserved)
    ensure_extra_decls();
    // get used systems in es_systems.cfg
    let mut systems_in_use = get_systems_from_config();
    // get folders assigned to custom collections
    let auto_sys = get_collection_theme_folders(false);
    // get folder assigned to custom collections
    let custom_sys = get_collection_theme_folders(true);
    // get folders assigned to user collections
    let user_sys = get_user_collection_theme_folders();
    // add them all to the list of systems in use
    systems_in_use.extend(auto_sys);
    systems_in_use.extend(custom_sys);
    systems_in_use.extend(user_sys);
    for sys in &systems_in_use {
        if *sys == name {
            if index > 0 {
                name.truncate(name.len() - infix.len());
            }
            return get_valid_new_collection_name(&name, index + 1);
        }
    }
    // if it matches one of the custom collections reserved names
    // ES quirk: the infix of a numbered name is not removed here, so the
    // next try appends a second one
    if with(|s| s.collection_system_decls_index.contains_key(&name)) {
        return get_valid_new_collection_name(&name, index + 1);
    }
    name
}

/// `setEditMode(collectionName, quiet = false)`.
pub fn set_edit_mode(collection_name: &str, quiet: bool) {
    if !with(|s| {
        s.custom_collection_systems_data
            .contains_key(collection_name)
    }) {
        log::error!("Tried to edit a non-existing collection: {collection_name}");
        return;
    }
    let populated = with(|s| {
        s.is_editing_custom = true;
        s.editing_collection = collection_name.to_owned();
        s.entry(MapKind::Custom, collection_name).is_populated
    });

    if !populated {
        populate_entry(MapKind::Custom, collection_name, true);
    }
    // if it's bundled, this needs to be the bundle system
    with(|s| s.editing_collection_system_data = Some(collection_name.to_owned()));

    if !quiet {
        // (Batocera has no edit mode: ES's message and duration)
        notify(
            &locale::fmt(
                tr("Editing the '{}' Collection. Add/remove games with Y."),
                &[&string_util::to_upper(collection_name)],
            ),
            8000,
        );
    }
}

/// `exitEditMode(quiet = false)`.
pub fn exit_edit_mode(quiet: bool) {
    if !quiet {
        let editing = with(|s| s.editing_collection.clone());
        notify(
            &locale::fmt(
                tr("Finished editing the '{}' Collection."),
                &[&string_util::to_upper(&editing)],
            ),
            4000,
        );
    }
    let system = with(|s| {
        if !s.is_editing_custom {
            return None;
        }
        s.is_editing_custom = false;
        s.editing_collection = "Favorites".to_owned();
        let key = s.editing_collection_system_data.clone()?;
        Some(s.entry(MapKind::Custom, &key).system)
    });
    if let Some(system) = system {
        system.on_meta_data_save_point();
        save_custom_collection(&system);
    }
}

/// `isEditing()`.
pub fn is_editing() -> bool {
    with(|s| s.is_editing_custom)
}

/// `getEditingCollection()`.
pub fn get_editing_collection() -> String {
    with(|s| s.editing_collection.clone())
}

/// `getPressCountInDuration()`: 2 if the previous first press was less
/// than `DOUBLE_PRESS_DETECTION_DURATION` ago, else 1 (and this press
/// becomes the first one).
fn get_press_count_in_duration() -> i32 {
    let now = get_ticks();
    with(|s| {
        if now.wrapping_sub(s.first_press_ms) < DOUBLE_PRESS_DETECTION_DURATION {
            2
        } else {
            s.first_press_ms = now;
            1
        }
    })
}

/// `toggleGameInCollection(file)`: adds or removes a game from a specific
/// collection (the one being edited, else favorites). Returns whether
/// `file` is a game, i.e. whether the toggle happens.
///
/// The toggle itself runs through `window::defer`, right after the event
/// being handled: ES calls it from a gamelist view's input and calls back
/// into the views, possibly into that very view.
pub fn toggle_game_in_collection(file: &FileDataRef) -> bool {
    if file.get_type() == FileType::Game {
        let file = file.clone();
        window::defer(move || toggle_game_in_collection_now(&file));
        return true;
    }
    false
}

/// The body of `toggleGameInCollection` for a game.
fn toggle_game_in_collection_now(file: &FileDataRef) {
    let mut adding = true;
    let name = file.get_name();
    let (sys_name, is_editing_custom) =
        with(|s| (s.editing_collection.clone(), s.is_editing_custom));
    if is_editing_custom {
        let editing_key = with(|s| s.editing_collection_system_data.clone())
            .expect("editing a custom collection");
        let editing = with(|s| {
            let data = s
                .custom_collection_systems_data
                .get_mut(&editing_key)
                .expect("edited collection");
            data.needs_save = true;
            data.clone()
        });
        let sys_data = editing.system.clone();
        if !editing.is_populated {
            populate_entry(MapKind::Custom, &editing_key, true);
        }
        let key = file.get_full_path();
        let root_folder = sys_data.get_root_folder().clone();
        let found = root_folder.get_children_by_filename().get(&key).cloned();

        let system_view_to_update = get_system_to_view(&sys_data);

        if let Some(collection_entry) = found {
            if need_double_press(get_press_count_in_duration()) {
                return;
            }
            adding = false;
            // if we found it, we need to remove it
            // remove from index
            // ES bug fixed: ES removes the entry from the collection's index
            // here, then the view deletes it, and its destructor removes it
            // again: the counts of its genre, players... dropped by two, and
            // keys still used by other games of the collection vanished from
            // the filters. Only the deletion removes it now.
            // remove from bundle index as well, if needed
            if !Rc::ptr_eq(&system_view_to_update, &sys_data) {
                system_view_to_update
                    .get_index()
                    .borrow_mut()
                    .remove_from_index(&collection_entry);
            }
            views::remove_entry(&system_view_to_update, &collection_entry, true);
        } else {
            // we didn't find it here, we should add it
            let new_game = FileData::new_collection(file, &sys_data);
            root_folder.add_child(&new_game);
            sys_data.get_index().borrow_mut().add_to_index(&new_game);
            // this is the biggest performance bottleneck for this process.
            // this code has been here for 7 years, since this feature was added.
            // I might have been playing it safe back then, but it feels unnecessary, especially given following onFileChanged to sort
            // Commenting this out for now.
            //ViewController::get()->getGameListView(systemViewToUpdate)->onFileChanged(newGame, FILE_METADATA_CHANGED);
            root_folder.sort(&collection_sort_type(
                sys_data.get_name(),
                &editing.decl.default_sort,
            ));
            views::on_file_changed(
                system_view_to_update.get_root_folder(),
                FileChangeType::FileSorted,
            );
            // add to bundle index as well, if needed
            if !Rc::ptr_eq(&system_view_to_update, &sys_data) {
                system_view_to_update
                    .get_index()
                    .borrow_mut()
                    .add_to_index(&new_game);
            }
        }
        sys_data.set_shuffled_cache_dirty();
        update_collection_folder_metadata(&sys_data);
    } else {
        let source = file.get_source_file_data();
        let source_system = source.get_system();
        source_system
            .get_index()
            .borrow_mut()
            .remove_from_index(file);
        let value = source.metadata.borrow().get("favorite").to_owned();
        if value == "false" {
            source.metadata.borrow_mut().set("favorite", "true");
        } else {
            if need_double_press(get_press_count_in_duration()) {
                // ES bug fixed: ES returns with the file taken out of its
                // system's filter index (its genre, players... no longer
                // listed, and the next press removes it again); it is put
                // back first
                source_system.get_index().borrow_mut().add_to_index(file);
                return;
            }
            adding = false;
            source.metadata.borrow_mut().set("favorite", "false");
        }
        source_system.get_index().borrow_mut().add_to_index(file);

        source_system.on_meta_data_save_point();
        crate::app::gamelist::save_to_gamelist_recovery(&source);
        // MiSTerStation: Main's favorites follow ES's flag
        crate::app::guis::gui_mister_favorite::favorite_changed(&source);

        refresh_collection_systems(&source);
    }
    notify(&added_or_removed_message(adding, &name, &sys_name), 4000);
}

/// Batocera's `toggleGameInCollection(file, collectionName)`: adds `file`
/// to, or removes it from, the collection `name`: the favorites (`name`
/// is "favorites" in any case) or a custom collection, whatever
/// collection is being edited, without ES's double press. A toast says
/// what was done. Used by the game menu and the long X of the game lists.
///
/// Returns whether the toggle happens (a game, and a known collection);
/// it runs right after the current event, as [`toggle_game_in_collection`].
pub fn toggle_game_in_collection_named(file: &FileDataRef, name: &str) -> bool {
    if file.get_type() != FileType::Game {
        return false;
    }
    let favorites = name.eq_ignore_ascii_case("favorites");
    if !favorites && !with(|s| s.custom_collection_systems_data.contains_key(name)) {
        return false;
    }
    let file = file.clone();
    let name = name.to_owned();
    window::defer(move || toggle_game_in_collection_named_now(&file, &name, favorites));
    true
}

/// The body of [`toggle_game_in_collection_named`].
fn toggle_game_in_collection_named_now(file: &FileDataRef, name: &str, favorites: bool) {
    let adding;
    if favorites {
        let source = file.get_source_file_data();
        let source_system = source.get_system();
        source_system
            .get_index()
            .borrow_mut()
            .remove_from_index(&source);
        adding = source.metadata.borrow().get("favorite") != "true";
        source
            .metadata
            .borrow_mut()
            .set("favorite", if adding { "true" } else { "false" });
        source_system.get_index().borrow_mut().add_to_index(&source);

        source_system.on_meta_data_save_point();
        crate::app::gamelist::save_to_gamelist_recovery(&source);
        // MiSTerStation: Main's favorites follow ES's flag
        crate::app::guis::gui_mister_favorite::favorite_changed(&source);
        let source_notified = refresh_collection_systems(&source);

        // the source system's view, if made. Not in Batocera
        // (performance): not a second time when adding the favorite
        // already told it (`updateCollectionSystem`'s add): nothing of the
        // source system changed since, and the view's reload (a 20,000-game
        // system: its display list, view-type scan and populate) would
        // give the same view.
        if !source_notified {
            views::on_file_changed(&source, FileChangeType::FileMetadataChanged);
        }
    } else {
        let Some(collection) = with(|s| s.custom_collection_systems_data.get(name).cloned()) else {
            return;
        };
        if !collection.is_populated {
            populate_entry(MapKind::Custom, name, true);
        }

        let key = file.get_full_path();
        let sys_data = collection.system.clone();
        let root_folder = sys_data.get_root_folder().clone();
        let found = root_folder.get_children_by_filename().get(&key).cloned();
        let system_view_to_update = get_system_to_view(&sys_data);

        if let Some(collection_entry) = found {
            adding = false;
            // (the deletion takes the entry out of the collection's index;
            // see `toggle_game_in_collection_now`)
            // remove from bundle index as well, if needed
            if !Rc::ptr_eq(&system_view_to_update, &sys_data) {
                system_view_to_update
                    .get_index()
                    .borrow_mut()
                    .remove_from_index(&collection_entry);
            }
            views::remove_entry(&system_view_to_update, &collection_entry, true);
        } else {
            // we didn't find it here, we should add it
            adding = true;
            let new_game = FileData::new_collection(&file.get_source_file_data(), &sys_data);
            root_folder.add_child(&new_game);
            sys_data.get_index().borrow_mut().add_to_index(&new_game);
            root_folder.sort(&collection_sort_type(
                sys_data.get_name(),
                &collection.decl.default_sort,
            ));
            views::on_file_changed(
                system_view_to_update.get_root_folder(),
                FileChangeType::FileSorted,
            );
            // add to bundle index as well, if needed
            if !Rc::ptr_eq(&system_view_to_update, &sys_data) {
                system_view_to_update
                    .get_index()
                    .borrow_mut()
                    .add_to_index(&new_game);
            }
        }
        sys_data.set_shuffled_cache_dirty();
        update_collection_folder_metadata(&sys_data);
        with(|s| {
            if let Some(data) = s.custom_collection_systems_data.get_mut(name) {
                data.needs_save = true;
            }
        });
        // Batocera saves the collections when it quits; a MiSTer is often
        // switched off instead: saved now (one small file)
        save_custom_collection(&sys_data);
    }

    notify(
        &added_or_removed_message(adding, &file.get_name(), name),
        4000,
    );
}

/// Batocera's `_("Added '%s' to '%s'")` / `_("Removed '%s' from '%s'")`
/// (ES's English): the game's name without its parentheses, the
/// collection's name upper-cased.
fn added_or_removed_message(adding: bool, game: &str, collection: &str) -> String {
    locale::fmt(
        if adding {
            tr("Added '{}' to '{}'")
        } else {
            tr("Removed '{}' from '{}'")
        },
        &[
            &string_util::remove_parenthesis(game),
            &string_util::to_upper(collection),
        ],
    )
}

/// `getSystemToView(SystemData* sys)`: the bundle system for a custom
/// collection shown inside it, else `sys`.
///
/// Called for every `getChildrenListToDisplay()`: before
/// `loadCollectionSystems` (or on another thread) there is no bundle and
/// `sys` is returned, where ES would dereference a null bundle.
pub fn get_system_to_view(sys: &SystemDataRef) -> SystemDataRef {
    let bundle = INSTANCE.with(|i| {
        i.borrow()
            .as_ref()
            .and_then(|s| s.custom_collections_bundle.clone())
    });
    let Some(bundle) = bundle else {
        return sys.clone();
    };

    // is the rootFolder bundled in the "My Collections" system?
    // (ES looks it up before testing isCollection(); testing it first
    // gives the same answer without a lookup for game systems)
    if sys.is_collection() {
        let root_folder = sys.get_root_folder();
        let bundle_root_folder = bundle.get_root_folder();
        let sys_found_in_bundle = bundle_root_folder
            .get_children_by_filename()
            .contains_key(&root_folder.get_key());
        if sys_found_in_bundle {
            return bundle;
        }
    }
    sys.clone()
}

/// `recreateCollection(sysData)`: empties a collection and populates it
/// again.
pub fn recreate_collection(sys_data: &SystemDataRef) {
    let name = sys_data.get_name().to_owned();
    let kind = with(|s| {
        if s.auto_collection_systems_data.contains_key(&name) {
            // it's an auto collection
            Some(MapKind::Auto)
        } else if s.custom_collection_systems_data.contains_key(&name) {
            // it's a custom collection
            Some(MapKind::Custom)
        } else {
            None
        }
    });
    let Some(kind) = kind else {
        log::debug!(
            "Couldn't find collection to recreate in either custom or auto collections: {name}"
        );
        return;
    };

    let sys_decl = with(|s| s.entry(kind, &name).decl);
    let root_folder = sys_data.get_root_folder().clone();

    // (ES resets the index here; its resetIndex() cleared nothing, and
    // the games removed below take themselves out of the index. Now that
    // it clears, it runs after the removals, which would otherwise log a
    // "Couldn't find entry in index!" per key and game.)

    let system_view_to_update = get_system_to_view(sys_data);

    // while there are games there, remove them from the view and system
    //
    // Not in ES (performance): ES takes the first child by file name at
    // each step (here a hash map's first entry, found by scanning its
    // table from the start, and then searched for in the folder: both
    // quadratic, seconds for 20,000 games). The children are taken from a
    // copy instead, the last first (its removal from the folder is then
    // immediate), and the view's selected game last (the view moves its
    // cursor to a neighbour when it is removed: once, not at each step).
    // The view ends the same: empty (its placeholder), or as it was when
    // it did not show the collection's games.
    let mut games = root_folder.get_children().clone();
    if !games.is_empty()
        && let Some(view) = views::find_game_list_view(&system_view_to_update)
    {
        let cursor = view.borrow_mut().get_cursor();
        if let Some(at) = games.iter().position(|g| *g == cursor) {
            let selected = games.remove(at);
            games.insert(0, selected);
        }
    }
    while let Some(game) = games.pop() {
        views::remove_entry(&system_view_to_update, &game, false);
    }

    sys_data.get_index().borrow_mut().reset_index();

    with(|s| {
        if let Some(data) = s.map_mut(kind).get_mut(&name) {
            data.is_populated = false;
        }
    });
    populate_entry(kind, &name, sys_decl.is_custom);

    let default_sort = with(|s| s.entry(kind, &name).decl.default_sort);
    root_folder.sort(&collection_sort_type(&name, &default_sort));
    views::on_file_changed(
        system_view_to_update.get_root_folder(),
        FileChangeType::FileSorted,
    );

    // Workaround to force video to play
    if let Some(view) = views::find_game_list_view(&system_view_to_update) {
        let cursor = view.borrow_mut().get_cursor();
        view.borrow_mut().set_cursor(&cursor, true);
    }
}

/* Handles loading a collection system, creating an empty one, and populating on demand */

/// `initAutoCollectionSystems()`: loads Automatic Collection systems (All,
/// Favorites, Last Played, Random).
///
/// Only ES's own automatic collections get their system here; Batocera's
/// get it when they are enabled ([`load_enabled_list_from_settings`]) or
/// listed ([`get_auto_collection_systems`]): a collection system loads its
/// theme, which a disabled collection must not cost.
fn init_auto_collection_systems() {
    let decls: Vec<CollectionSystemDecl> =
        with(|s| s.collection_system_decls_index.values().cloned().collect());
    for sys_decl in decls {
        if !sys_decl.is_custom && sys_decl.r#type.is_es_type() {
            let name = sys_decl.name.clone();
            let is_random = sys_decl.r#type == CollectionSystemType::AutoRandom;
            let new_col =
                create_new_collection_entry(&name, sys_decl, CollectionFlags::HOLD_IN_MAP);
            if is_random {
                with(|s| s.random_collection = Some(new_col));
            }
        }
    }
}

/// The name part of a genre collection (Batocera): the English genre name
/// in lower case without spaces, `'`, `,`, `-` and "game".
fn genre_short_name(name_en: &str) -> String {
    let mut short_name = string_util::to_lower(name_en);
    for removed in [" ", "'", ",", "-", "game"] {
        short_name = string_util::replace(&short_name, removed, "");
    }
    short_name
}

/// Adds the per-genre (C3) and per-arcade-board (C4) declarations, once.
///
/// Batocera declares them in its constructor, which loads the genre table
/// at every start; here they are added when a name that is not declared
/// yet is enabled, or when every declaration is needed (the collection
/// menus, reserved names and theme folders).
fn ensure_extra_decls() {
    if with(|s| s.extra_decls_loaded) {
        return;
    }
    let mut decls = Vec::new();

    // Per Genre collections
    for genre in deps::top_level_genres() {
        // the light gun, wheel, trackball and spinner genres: see their
        // own automatic collections instead
        if deps::DEVICE_GENRES.contains(&genre.id) {
            continue;
        }
        let short_name = genre_short_name(&genre.name_en);
        decls.push(CollectionSystemDecl {
            r#type: CollectionSystemType::Genre(genre.id),
            name: format!("_{short_name}"),
            long_name: genre.localized_name,
            default_sort: "name, ascending".to_owned(),
            theme_folder: format!("auto-{short_name}"),
            is_custom: false,
        });
    }

    // Arcade systems
    for (id, short_name, long_name) in deps::arcade_systems() {
        decls.push(CollectionSystemDecl {
            r#type: CollectionSystemType::ArcadeSystem(id),
            name: format!("z{short_name}"),
            long_name: long_name.to_owned(),
            default_sort: "name, ascending".to_owned(),
            theme_folder: short_name.to_owned(),
            is_custom: false,
        });
    }

    with(|s| {
        s.extra_decls_loaded = true;
        for decl in decls {
            s.collection_system_decls_index
                .insert(decl.name.clone(), decl);
        }
    });
}

/// Creates the system of each automatic collection of `names` that is
/// declared and has none yet (the declarations of genres and arcade boards
/// are added first if a name is not declared).
fn ensure_auto_entries<'a>(names: impl IntoIterator<Item = &'a str> + Clone) {
    let unknown = with(|s| {
        names
            .clone()
            .into_iter()
            .any(|n| !n.is_empty() && !s.collection_system_decls_index.contains_key(n))
    });
    if unknown {
        ensure_extra_decls();
    }
    for name in names {
        let decl = with(|s| {
            if s.auto_collection_systems_data.contains_key(name) {
                return None;
            }
            s.collection_system_decls_index
                .get(name)
                .filter(|d| !d.is_custom)
                .cloned()
        });
        if let Some(decl) = decl {
            create_new_collection_entry(name, decl, CollectionFlags::HOLD_IN_MAP);
        }
    }
}

/// `updateCollectionFolderMetadata(sys)`: this may come in handy if at any
/// point in time in the future we want to automatically generate metadata
/// for a folder.
pub fn update_collection_folder_metadata(sys: &SystemDataRef) {
    let root_folder = sys.get_root_folder().clone();

    let mut desc = "This collection is empty.".to_owned();
    let mut rating = "0".to_owned();
    let mut players = "1".to_owned();
    let mut releasedate = "N/A".to_owned();
    let mut developer = "None".to_owned();
    let mut genre = "None".to_owned();
    let mut video = String::new();
    let mut thumbnail = String::new();
    let mut image = String::new();

    // ES iterates getChildrenByFilename(), an unordered_map; the same games
    // are visited here in the order of the children list
    let games: Vec<FileDataRef> = root_folder.get_children().clone();

    if !games.is_empty() {
        let mut games_list = String::new();
        let mut games_counter = 0;
        for file in &games {
            games_counter += 1;

            let (new_rating, new_releasedate, new_developer, new_genre, new_players) = {
                let md = file.metadata.borrow();
                (
                    md.get("rating").to_owned(),
                    md.get("releasedate").to_owned(),
                    md.get("developer").to_owned(),
                    md.get("genre").to_owned(),
                    md.get("players").to_owned(),
                )
            };

            if new_rating > rating && !new_rating.is_empty() {
                rating = new_rating;
            }
            if new_players > players && !new_players.is_empty() {
                players = new_players;
            }
            if new_releasedate < releasedate && !new_releasedate.is_empty() {
                releasedate = new_releasedate;
            }
            developer = if developer == "None" {
                new_developer
            } else if new_developer != developer {
                "Various".to_owned()
            } else {
                new_developer
            };
            genre = if genre == "None" {
                new_genre
            } else if new_genre != genre {
                "Various".to_owned()
            } else {
                new_genre
            };

            match games_counter {
                2 | 3 => {
                    games_list += ", ";
                    // fall through
                    games_list += &format!("'{}'", file.get_name());
                }
                1 => {
                    games_list += &format!("'{}'", file.get_name());
                }
                4 => {
                    games_list += " among other titles.";
                }
                _ => {}
            }
        }

        desc = format!(
            "This collection contains {games_counter} game{}, including {games_list}",
            if games_counter == 1 { "" } else { "s" }
        );

        // ES dereferences a null random game when the filters hide every
        // game; the media stay empty here
        if let Some(random_game) = sys.get_random_game() {
            video = random_game.get_video_path();
            thumbnail = random_game.get_thumbnail_path();
            image = random_game.get_image_path();
        }
    }

    let mut md = root_folder.metadata.borrow_mut();
    md.set("desc", desc);
    md.set("rating", rating);
    md.set("players", players);
    md.set("genre", genre);
    md.set("releasedate", releasedate);
    md.set("developer", developer);
    md.set("video", video);
    md.set("thumbnail", thumbnail);
    md.set("image", image);
}

/// `initCustomCollectionSystems()`: the editable collections
/// (`custom-<name>.cfg`) and Batocera's dynamic ones (`<name>.xcc`, C5).
fn init_custom_collection_systems() {
    let systems = get_collections_from_config_folder();
    for (name, dynamic) in &systems {
        if *dynamic {
            add_new_dynamic_collection(name);
        } else {
            add_new_custom_collection(name, false);
        }
    }
}

/// `getAllGamesCollection()`: the "all" collection, populated.
pub fn get_all_games_collection() -> Option<SystemDataRef> {
    let all_sys_data = with(|s| s.entry(MapKind::Auto, "all"));
    if !all_sys_data.is_populated {
        populate_entry(MapKind::Auto, "all", false);
    }
    Some(all_sys_data.system)
}

/// `addNewCustomCollection(name, needsSave = false)`.
pub fn add_new_custom_collection(name: &str, needs_save: bool) -> SystemDataRef {
    let mut decl = with(|s| s.decl_index(CUSTOM_COLL_ID));
    decl.theme_folder = name.to_owned();
    decl.name = name.to_owned();
    decl.long_name = name.to_owned();
    let mut flags = CollectionFlags::HOLD_IN_MAP;
    if needs_save {
        flags = flags | CollectionFlags::NEEDS_SAVE;
    }
    create_new_collection_entry(name, decl, flags)
}

/// `addNewCustomCollection(name)` for a dynamic collection (Batocera, C5):
/// the collection `name` whose games are those its filter
/// (`<collections>/<name>.xcc`, read when it is populated) selects.
///
/// Batocera's `createNewCollectionEntry` tests whether the `.xcc` file
/// exists for every custom collection; here the caller knows it (the
/// listing of the collections folder, or the menu that just wrote it), so
/// no `stat` is made.
pub fn add_new_dynamic_collection(name: &str) -> SystemDataRef {
    with(|s| {
        s.filtered_indexes.insert(
            name.to_owned(),
            Rc::new(RefCell::new(CollectionFilter::new())),
        )
    });
    add_new_custom_collection(name, false)
}

/// `isDynamicCollection(name)` (Batocera): a custom collection made from a
/// filter (`<name>.xcc`).
pub fn is_dynamic_collection(collection_name: &str) -> bool {
    with(|s| {
        s.filtered_indexes.contains_key(collection_name)
            && s.custom_collection_systems_data
                .get(collection_name)
                .is_some_and(|d| d.decl.is_custom)
    })
}

/// The filter of a dynamic collection (Batocera's
/// `CollectionSystemData::filteredIndex`), for the filter editor; `None`
/// for any other collection. It holds what the file held when the
/// collection was last populated; after editing it, save it and call
/// [`recreate_collection`] (Batocera's `reloadCollection`).
pub fn get_collection_filter(collection_name: &str) -> Option<Rc<RefCell<CollectionFilter>>> {
    with(|s| s.filtered_indexes.get(collection_name).cloned())
}

/// `deleteCustomCollection(data)` (Batocera, C8): deletes a custom
/// collection's file (`<name>.xcc` first, then `custom-<name>.cfg`),
/// removes it from `CollectionSystemsCustom` and forgets it. `false` when
/// there is no such file.
///
/// The caller then refreshes the displayed systems
/// (`loadEnabledListFromSettings`, `updateSystemsList`) and reloads the
/// views. Unlike Batocera, the collection also leaves the displayed
/// systems and the bundle at once, its system is deleted, and an edit of
/// it ends (without saving, which would write the file again).
pub fn delete_custom_collection(name: &str) -> bool {
    let mut path = get_collections_folder() + "/" + name + ".xcc";
    if !file_system_util::exists(&path) {
        path = get_custom_collection_config_path(name);
    }

    if !file_system_util::exists(&path) {
        return false;
    }

    let mut custom_selected = string_util::delimited_string_to_vector(
        &settings::get_string("CollectionSystemsCustom"),
        ",",
        true,
    );
    if let Some(idx) = custom_selected.iter().position(|c| c == name) {
        custom_selected.remove(idx);
        settings::set_string(
            "CollectionSystemsCustom",
            &string_util::vector_to_delimited_string(&custom_selected, ","),
        );
    }

    let removed = with(|s| {
        s.filtered_indexes.remove(name);
        let data = s.custom_collection_systems_data.remove(name)?;
        if s.editing_collection_system_data.as_deref() == Some(name) {
            s.is_editing_custom = false;
            s.editing_collection = "Favorites".to_owned();
            s.editing_collection_system_data = None;
        }
        Some(data)
    });
    if let Some(data) = removed {
        let root = data.system.get_root_folder().clone();
        with_system_vector(|v| v.retain(|s| !Rc::ptr_eq(s, &data.system)));
        if let Some(bundle) = with(|s| s.custom_collections_bundle.clone()) {
            let bundle_root = bundle.get_root_folder();
            if bundle_root
                .get_children()
                .iter()
                .any(|c| Rc::ptr_eq(c, &root))
            {
                bundle_root.remove_child(&root);
            }
        }
        data.system.destroy();
    }

    file_system_util::remove_file(&path);
    true
}

/// The custom collection `name`, its games listed first if they were not.
pub(crate) fn get_custom_collection(name: &str) -> Option<SystemDataRef> {
    let data = with(|s| s.custom_collection_systems_data.get(name).cloned())?;
    if !data.is_populated {
        populate_entry(MapKind::Custom, name, true);
    }
    Some(data.system)
}

/// `isCustomCollection(name)` (Batocera).
pub fn is_custom_collection(collection_name: &str) -> bool {
    with(|s| {
        s.custom_collection_systems_data
            .get(collection_name)
            .is_some_and(|d| d.decl.is_custom)
    })
}

/// `inInCustomCollection(file, name)` (Batocera): whether a game is in a
/// custom collection (populated first if needed).
pub fn is_in_custom_collection(file: &FileDataRef, collection_name: &str) -> bool {
    let Some(data) = with(|s| {
        s.custom_collection_systems_data
            .get(collection_name)
            .cloned()
    }) else {
        return false;
    };
    if !data.is_populated {
        populate_entry(MapKind::Custom, collection_name, true);
    }
    data.system
        .get_root_folder()
        .get_children_by_filename()
        .contains_key(file.get_path())
}

/// `createNewCollectionEntry(name, sysDecl, flags)`: creates a new, empty
/// Collection system, based on the name and declaration.
fn create_new_collection_entry(
    name: &str,
    sys_decl: CollectionSystemDecl,
    flags: CollectionFlags,
) -> SystemDataRef {
    let env_data = with(|s| s.collection_env_data.clone());
    // Batocera: the automatic collections' names in the UI language
    // (`_("all games")`; the same text in English, ES's). The declaration
    // keeps the English name, the key of ES's random collection settings;
    // the bundle is translated too; custom collections are named by the
    // user, genre ones already
    // localized, arcade boards proper names.
    let fixed = (!sys_decl.is_custom || name == CUSTOM_COLL_ID)
        && !sys_decl.r#type.is_genre_collection()
        && !sys_decl.r#type.is_arcade_sub_system();
    let full_name = if fixed {
        tr(&sys_decl.long_name).to_owned()
    } else {
        sys_decl.long_name.clone()
    };
    // Batocera: the collections' system metadata (manufacturer
    // "Collections"), which Batocera themes read
    let new_sys = SystemData::new_collection(
        name,
        &full_name,
        env_data,
        &sys_decl.theme_folder,
        sys_decl.is_custom,
    );

    let new_collection_data = CollectionSystemData {
        system: new_sys.clone(),
        is_enabled: false,
        is_populated: false,
        needs_save: flags & CollectionFlags::NEEDS_SAVE == CollectionFlags::NEEDS_SAVE,
        decl: sys_decl,
    };

    if flags & CollectionFlags::HOLD_IN_MAP == CollectionFlags::HOLD_IN_MAP {
        let kind = if !new_collection_data.decl.is_custom {
            MapKind::Auto
        } else {
            MapKind::Custom
        };
        with(|s| s.map_mut(kind).insert(name.to_owned(), new_collection_data));
    }

    new_sys
}

/// `addRandomGames(newSys, sourceSystem, rootFolder, index,
/// mapsForRandomColl, defaultValue)`: adds `defaultValue` (or the
/// configured count, 0 to `RANDOM_SYSTEM_MAX`) random games of
/// `source_system` to the random collection `new_sys`.
fn add_random_games(
    new_sys: &SystemDataRef,
    source_system: &SystemDataRef,
    root_folder: &FileDataRef,
    maps_for_random_coll: &BTreeMap<String, BTreeMap<String, i32>>,
    default_value: i32,
) {
    let mut games_for_source_system = default_value;
    for coll_map in maps_for_random_coll.values() {
        // m.first unused
        if let Some(&max_for_sys) = coll_map.get(source_system.get_full_name()) {
            // we won't add more than the max and less than 0
            games_for_source_system = RANDOM_SYSTEM_MAX.min(max_for_sys).max(0);
            break;
        }
    }

    // load exclusion collection
    let exclusion_collection = settings::get_string("RandomCollectionExclusionCollection");
    let exclusion = with(|s| {
        s.custom_collection_systems_data
            .get(&exclusion_collection)
            .cloned()
    });

    let mut exclusion_root = None;
    if let Some(exclusion) = exclusion.filter(|_| !exclusion_collection.is_empty()) {
        if !exclusion.is_populated {
            populate_entry(MapKind::Custom, &exclusion_collection, true);
        }

        exclusion_root = Some(exclusion.system.get_root_folder().clone());
    }

    // we do this to avoid trying to add more games than there are in the system
    games_for_source_system = games_for_source_system.min(
        source_system
            .get_root_folder()
            .get_files_recursive(FileType::Game.mask(), false)
            .len() as i32,
    );

    let game_count = || {
        root_folder
            .get_files_recursive(FileType::Game.mask(), false)
            .len() as i32
    };
    let start_count = game_count();
    let end_count = start_count + games_for_source_system;
    let mut retry_count = 10;

    let mut iter_count = start_count;
    while iter_count < end_count {
        // ES dereferences a null random game when the source system's
        // filters hide every game; give up instead
        let Some(random_game) = source_system.get_random_game() else {
            return;
        };
        let random_game = random_game.get_source_file_data();
        let mut new_game = None;

        let excluded = exclusion_root.as_ref().is_some_and(|root| {
            root.get_children_by_filename()
                .contains_key(random_game.get_path())
        });
        if !excluded {
            // Not in the exclusion collection
            let game = FileData::new_collection(&random_game, new_sys);
            root_folder.add_child(&game);
            new_sys.get_index().borrow_mut().add_to_index(&game);
            new_game = Some(game);
        }

        if game_count() > iter_count {
            // added game, proceed
            iter_count += 1;
            retry_count = 10;
        } else {
            // the game already exists in the collection, let's try again
            log::debug!(
                "Clash: {} already exists or in exclusion list. Deleting and trying again",
                random_game.get_name()
            );
            if let Some(new_game) = new_game {
                // delete newGame
                new_game.destroy();
            }
            retry_count -= 1;
            if retry_count == 0 {
                // we give up. Either we were very unlucky, or all the games in this system are already there.
                log::debug!("Giving up retrying: cannot add this game. Deleting and moving on.");
                return;
            }
        }
    }
}

/// Whether [`add_random_games`] would add games of the collection whose
/// full name is `full_name` (a count above 0 in the first map holding it).
fn random_games_configured(
    maps_for_random_coll: &BTreeMap<String, BTreeMap<String, i32>>,
    full_name: &str,
) -> bool {
    maps_for_random_coll
        .values()
        .find_map(|m| m.get(full_name))
        .is_some_and(|&n| n > 0)
}

/// `populateRandomCollectionFromCollections(mapsForRandomColl)`.
fn populate_random_collection_from_collections(
    maps_for_random_coll: &BTreeMap<String, BTreeMap<String, i32>>,
) {
    let new_sys = with(|s| s.entry(MapKind::Auto, RANDOM_COLL_ID).system);
    let root_folder = new_sys.get_root_folder().clone();

    // Batocera's automatic collections take part only with a configured
    // count (with none, ES adds no game of them but would populate each):
    // they get their system if they have none yet
    let configured: Vec<String> = with(|s| {
        s.collection_system_decls_index
            .values()
            .filter(|d| {
                !d.is_custom
                    && !d.r#type.is_es_type()
                    && random_games_configured(maps_for_random_coll, &d.long_name)
            })
            .map(|d| d.name.clone())
            .collect()
    });
    ensure_auto_entries(configured.iter().map(String::as_str));

    // iterate the auto collections map
    let auto_keys: Vec<String> = with(|s| s.auto_collection_systems_data.keys().cloned().collect());
    for key in &auto_keys {
        let mut csd = with(|s| s.entry(MapKind::Auto, key));
        if !csd.decl.r#type.is_es_type()
            && !random_games_configured(maps_for_random_coll, csd.system.get_full_name())
        {
            continue;
        }
        // we can't add games from the random collection to the random collection
        if csd.decl.r#type != CollectionSystemType::AutoRandom {
            // collections might not be populated
            // ES bug fixed: ES populates its copy `csd`, so the collection
            // stays "not populated" in the map although its games were
            // added: it is not kept up to date, and populating it again
            // when it is enabled indexes its games twice (and leaks the
            // duplicates). The map entry is populated instead.
            if !csd.is_populated {
                populate_entry(MapKind::Auto, key, false);
                csd = with(|s| s.entry(MapKind::Auto, key));
            }

            if csd.is_populated {
                add_random_games(
                    &new_sys,
                    &csd.system,
                    &root_folder,
                    maps_for_random_coll,
                    DEFAULT_RANDOM_COLLECTIONS_GAMES,
                );
            }
        }
    }

    // iterate the custom collections map
    let custom_keys: Vec<String> =
        with(|s| s.custom_collection_systems_data.keys().cloned().collect());
    for key in &custom_keys {
        let mut csd = with(|s| s.entry(MapKind::Custom, key));
        // collections might not be populated
        // ES bug fixed: populates the map entry, not a copy (as above)
        if !csd.is_populated {
            populate_entry(MapKind::Custom, key, true);
            csd = with(|s| s.entry(MapKind::Custom, key));
        }

        if csd.is_populated {
            add_random_games(
                &new_sys,
                &csd.system,
                &root_folder,
                maps_for_random_coll,
                DEFAULT_RANDOM_COLLECTIONS_GAMES,
            );
        }
    }
}

/// Populates the entry `name` of a map (ES's populate functions called
/// with a pointer into the map): auto or custom population according to
/// `custom`, then `isPopulated` is written back.
fn populate_entry(kind: MapKind, name: &str, custom: bool) {
    let mut data = with(|s| s.entry(kind, name));
    if custom {
        populate_custom_collection(&mut data);
    } else {
        populate_auto_collection(&mut data);
    }
    with(|s| {
        if let Some(entry) = s.map_mut(kind).get_mut(name) {
            entry.is_populated = data.is_populated;
        }
    });
}

/// `populateAutoCollection(sysData)`: populates an Automatic Collection
/// System.
fn populate_auto_collection(sys_data: &mut CollectionSystemData) {
    let new_sys = sys_data.system.clone();
    let sys_decl = sys_data.decl.clone();
    let root_folder = new_sys.get_root_folder().clone();

    let mut maps_for_random_coll = BTreeMap::new();
    if sys_decl.r#type == CollectionSystemType::AutoRandom {
        // user may have defined a custom collection with the same name as a system name, thus keeping maps in another map
        let random_systems = settings::get_map("RandomCollectionSystems");
        maps_for_random_coll.insert("RandomCollectionSystems".to_owned(), random_systems);
        let random_auto_coll = settings::get_map("RandomCollectionSystemsAuto");
        maps_for_random_coll.insert("RandomCollectionSystemsAuto".to_owned(), random_auto_coll);
        let random_cust_coll = settings::get_map("RandomCollectionSystemsCustom");
        maps_for_random_coll.insert("RandomCollectionSystemsCustom".to_owned(), random_cust_coll);
    }
    // Batocera: the games of the hidden systems are only listed in the
    // collections with HiddenSystemsShowGames (D28)
    let hidden_systems: Vec<String> = if sys_decl.r#type == CollectionSystemType::AutoRandom
        || settings::get_bool_or("HiddenSystemsShowGames", true)
    {
        Vec::new()
    } else {
        settings::with_string("HiddenSystems", |h| {
            h.unwrap_or_default()
                .split(';')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
    };

    // The "all games" and favorites collections, populated from nothing,
    // count their games when first read (`FileFilterIndex::defer_indexing`)
    if matches!(
        sys_decl.r#type,
        CollectionSystemType::AutoAllGames | CollectionSystemType::AutoFavorites
    ) && root_folder.get_children().is_empty()
    {
        new_sys
            .get_index()
            .borrow_mut()
            .defer_indexing(&root_folder);
    }

    // Only iterate through game systems, not collections yet
    for sys in system_data::system_vector() {
        // we won't iterate all collections
        if sys.is_game_system()
            && !sys.is_collection()
            && !hidden_systems.iter().any(|h| h == sys.get_name())
        {
            let is_arcade = sys.has_platform_id(PlatformId::Arcade);
            // (no game of a non-arcade system can be in an arcade
            // collection: skip the listing)
            if !is_arcade
                && matches!(
                    sys_decl.r#type,
                    CollectionSystemType::AutoArcade
                        | CollectionSystemType::AutoVerticalArcade
                        | CollectionSystemType::ArcadeSystem(_)
                )
            {
                continue;
            }
            if sys_decl.r#type == CollectionSystemType::AutoRandom {
                add_random_games(
                    &new_sys,
                    &sys,
                    &root_folder,
                    &maps_for_random_coll,
                    DEFAULT_RANDOM_SYSTEM_GAMES,
                );
            } else {
                // Batocera: the image viewer's pictures are not games
                if sys.is_image_viewer() {
                    continue;
                }
                // Batocera: the extensions hidden from the system's lists
                // (`<system>.HiddenExt`, D24)
                let hidden_extensions = sys.get_hidden_extensions();

                let files = sys
                    .get_root_folder()
                    .get_files_recursive(FileType::Game.mask(), false);
                // the system's `ShowFilenames` (a settings lookup), once
                let show_filenames = sys.get_show_filenames();

                for game in &files {
                    // Batocera: a group system's own games only; its child
                    // systems' games come with their systems
                    if sys.is_group_system() && !Rc::ptr_eq(&game.get_system(), &sys) {
                        continue;
                    }
                    if !hidden_extensions.is_empty()
                        && is_hidden_extension(game, &hidden_extensions)
                    {
                        continue;
                    }
                    let mut include = include_listed_file(game, show_filenames);
                    match sys_decl.r#type {
                        CollectionSystemType::AutoLastPlayed => {
                            include = include && game.metadata.borrow().get("playcount") > "0";
                        }
                        CollectionSystemType::AutoFavorites => {
                            // we may still want to add files we don't want in auto collections in "favorites"
                            include = game.metadata.borrow().get("favorite") == "true";
                        }
                        CollectionSystemType::AutoAllGames => {}
                        // Batocera's collections (C1-C4): only among the
                        // games of the automatic collections
                        CollectionSystemType::AutoAt2Players => {
                            include = include && players_include(game, 2);
                        }
                        CollectionSystemType::AutoAt4Players => {
                            include = include && players_include(game, 4);
                        }
                        CollectionSystemType::AutoNeverPlayed => {
                            include = include && game.metadata.borrow().get("playcount") <= "0";
                        }
                        CollectionSystemType::AutoArcade => {
                            include = include && is_arcade;
                        }
                        CollectionSystemType::AutoRetroAchievements => {
                            include = include && has_cheevos(game);
                        }
                        CollectionSystemType::AutoVerticalArcade => {
                            include = include && deps::is_vertical_arcade_game(game);
                        }
                        CollectionSystemType::AutoLightgun => {
                            include = include && deps::is_lightgun_game(game);
                        }
                        CollectionSystemType::AutoWheel => {
                            include = include && deps::is_wheel_game(game);
                        }
                        CollectionSystemType::AutoTrackball => {
                            include = include && deps::is_trackball_game(game);
                        }
                        CollectionSystemType::AutoSpinner => {
                            include = include && deps::is_spinner_game(game);
                        }
                        CollectionSystemType::Genre(id) => {
                            include = include && deps::game_has_genre(game, id);
                        }
                        CollectionSystemType::ArcadeSystem(_) => {
                            include = include
                                && is_arcade
                                && game.metadata.borrow().get("arcadesystemname")
                                    == sys_decl.theme_folder;
                        }
                        _ => {
                            // No-op to prevent compiler warnings
                            // Getting here means that the file is not part of a pre-defined collection.
                            include = false;
                        }
                    }

                    if include {
                        let new_game = FileData::new_collection(game, &new_sys);
                        root_folder.add_child(&new_game);
                        new_sys.get_index().borrow_mut().add_to_index(&new_game);
                    }
                }
            }
        }
    }

    // here we finish populating the Random collection based on other Collections
    if sys_decl.r#type == CollectionSystemType::AutoRandom {
        populate_random_collection_from_collections(&maps_for_random_coll);
    }

    // sort before optional trimming, if collection is displayed
    if sys_data.is_enabled {
        root_folder.sort(&collection_sort_type(
            new_sys.get_name(),
            &sys_decl.default_sort,
        ));
    }

    if sys_data.is_enabled
        && (sys_decl.r#type == CollectionSystemType::AutoLastPlayed
            || sys_decl.r#type == CollectionSystemType::AutoRandom)
    {
        let mut trim_value = LAST_PLAYED_MAX;
        if sys_decl.r#type == CollectionSystemType::AutoRandom {
            trim_value = settings::get_int("RandomCollectionMaxGames");
        }
        if trim_value > 0 {
            trim_collection_count(
                &root_folder,
                trim_value,
                sys_decl.r#type == CollectionSystemType::AutoRandom,
            );
        }
    }

    sys_data.is_populated = true;
}

/// `populateCustomCollection(sysData)`: populates a Custom Collection
/// System from its config file.
fn populate_custom_collection(sys_data: &mut CollectionSystemData) {
    let new_sys = sys_data.system.clone();
    let sys_decl = sys_data.decl.clone();

    // Batocera: a dynamic collection is populated from its filter (C5)
    if let Some(filter) = get_collection_filter(new_sys.get_name()) {
        populate_dynamic_collection(sys_data, &filter);
        return;
    }
    let path = get_custom_collection_config_path(new_sys.get_name());

    if !file_system_util::exists(&path) {
        log::info!("Couldn't find custom collection config file at {path}");
        return;
    }
    log::info!("Loading custom collection config file at {path}");

    let root_folder = new_sys.get_root_folder().clone();

    // get Configuration for this Custom System
    let input = std::fs::read(&path).unwrap_or_default();

    // get all files map
    let all_files_root = get_all_games_collection()
        .expect("the all games collection")
        .get_root_folder()
        .clone();

    // the storage root relative paths are resolved against, read once
    let mut relative_to: Option<String> = None;
    // the games listed in place of their zip, by the zip's path, found on
    // the first zip not found
    let mut lone_zips: Option<HashMap<String, FileDataRef>> = None;

    // iterate list of files in config file
    for mut game_key in getlines(&input) {
        // Batocera: comments and empty lines are skipped (C6)
        if game_key.is_empty() || game_key.starts_with('#') {
            continue;
        }
        // Batocera: a path relative to the storage root (C6); ES's
        // absolute paths are used as they are
        if !game_key.starts_with('/') {
            let root = relative_to.get_or_insert_with(|| crate::core::paths::get().root.clone());
            game_key = file_system_util::resolve_relative_path(&game_key, root, true, true);
        }
        let mut found = all_files_root
            .get_children_by_filename()
            .get(&game_key)
            .cloned();
        // MiSTerStation (SHOW MULTI-GAME ZIPS AS FOLDERS): a zip listed as
        // its one game, or that game with the zip listed whole, is found
        // as what the list shows (once in the collection)
        if found.is_none() && crate::app::mister::unpack::main_zip_split(&game_key).is_some() {
            found = lone_zips
                .get_or_insert_with(|| lone_zip_members(&all_files_root))
                .get(&game_key)
                .cloned()
                .or_else(|| {
                    let (zip, _) = crate::app::mister::zip_library::split_member(&game_key)?;
                    all_files_root.get_children_by_filename().get(zip).cloned()
                })
                .filter(|game| {
                    !root_folder
                        .get_children_by_filename()
                        .contains_key(game.get_path())
                });
        }
        if let Some(game) = found {
            let new_game = FileData::new_collection(&game, &new_sys);
            root_folder.add_child(&new_game);
            new_sys.get_index().borrow_mut().add_to_index(&new_game);
        } else {
            log::info!("Couldn't find game referenced at '{game_key}' for system config '{path}'");
        }
    }
    root_folder.sort(&collection_sort_type(
        new_sys.get_name(),
        &sys_decl.default_sort,
    ));
    update_collection_folder_metadata(&new_sys);
    sys_data.is_populated = true;
}

/// MiSTerStation (SHOW MULTI-GAME ZIPS AS FOLDERS): the entries of
/// `all_files_root` (the "all games" collection) whose game is listed in
/// place of the zip holding it alone, by the zip's path.
fn lone_zip_members(all_files_root: &FileDataRef) -> HashMap<String, FileDataRef> {
    all_files_root
        .get_children()
        .iter()
        .filter_map(|entry| {
            let source = entry.get_source_file_data();
            let zip = source.lone_zip_archive()?.to_owned();
            Some((zip, entry.clone()))
        })
        .collect()
}

/// Batocera's `populateCustomCollection` for a dynamic collection (C5):
/// reads its filter again (`<collections>/<name>.xcc`) and adds every game
/// it selects.
///
/// Lean: Batocera evaluates the filter over the "all games" collection,
/// which it populates first when it is not enabled (a copy of every
/// game); here the filter goes over the game systems themselves, skipping
/// those it is not limited to, and only takes the games "all games" would
/// hold (`includeFileInAutoCollections`). The games of the selected
/// systems feed the filter's own index (the keys the filter editor
/// offers), as in Batocera.
fn populate_dynamic_collection(
    sys_data: &mut CollectionSystemData,
    filter: &Rc<RefCell<CollectionFilter>>,
) {
    let new_sys = sys_data.system.clone();
    let root_folder = new_sys.get_root_folder().clone();
    sys_data.is_populated = true;

    filter.borrow_mut().index_mut().reset_index();

    let index_path = CollectionFilter::path_for(new_sys.get_name());
    if filter.borrow_mut().load(&index_path) {
        // Batocera: the games of the hidden systems are only listed with
        // HiddenSystemsShowGames (D28)
        let hidden_systems = if settings::get_bool_or("HiddenSystemsShowGames", true) {
            Vec::new()
        } else {
            system_data::hidden_systems()
        };

        for sys in system_data::system_vector() {
            if !sys.is_game_system() || sys.is_collection() {
                continue;
            }
            if !filter.borrow().is_system_selected(sys.get_name())
                || hidden_systems.iter().any(|h| h == sys.get_name())
            {
                continue;
            }

            let files = sys
                .get_root_folder()
                .get_files_recursive(FileType::Game.mask(), false);
            for game in &files {
                if !include_file_in_auto_collections(game) {
                    continue;
                }
                let mut filter = filter.borrow_mut();
                filter.index_mut().add_to_index(game);
                if filter.show_file(game) <= 0 {
                    continue;
                }
                drop(filter);

                let new_game = FileData::new_collection(game, &new_sys);
                root_folder.add_child(&new_game);
                new_sys.get_index().borrow_mut().add_to_index(&new_game);
            }
        }
    }

    root_folder.sort(&collection_sort_type(
        new_sys.get_name(),
        &sys_data.decl.default_sort,
    ));
    update_collection_folder_metadata(&new_sys);
}

/// The lines `std::getline` reads: split on `\n`, no empty line after a
/// final newline.
///
/// ES bug fixed: `getline` keeps the `\r` of a file with CRLF line endings
/// (edited on Windows, on the SD card), so no entry matched, and the next
/// save rewrote the file from the empty collection: all its entries were
/// lost. One trailing `\r` is removed from each line (not a full trim:
/// paths may really begin or end with spaces).
fn getlines(input: &[u8]) -> Vec<String> {
    let mut lines: Vec<String> = input
        .split(|&c| c == b'\n')
        .map(|l| String::from_utf8_lossy(l.strip_suffix(b"\r").unwrap_or(l)).into_owned())
        .collect();
    if input.is_empty() || input.ends_with(b"\n") {
        lines.pop();
    }
    lines
}

/* Handle System View removal and insertion of Collections */

/// `removeCollectionsFromDisplayedSystems()`.
fn remove_collections_from_displayed_systems() {
    // remove all Collection Systems
    with_system_vector(|systems| systems.retain(|s| !s.is_collection()));

    // remove all custom collections in bundle
    // this should not delete the objects from memory!
    if let Some(bundle) = with(|s| s.custom_collections_bundle.clone()) {
        let custom_root = bundle.get_root_folder().clone();
        let children: Vec<FileDataRef> = custom_root.get_children().clone();
        for it in &children {
            custom_root.remove_child(it);
        }
        // clear index
        bundle.get_index().borrow_mut().reset_index();
        // remove view so it's re-created as needed
        views::remove_game_list_view(&bundle);
    }
}

/// `addEnabledCollectionsToDisplayedSystems(colSystemData, processRandom)`:
/// the "random" collection relies on all other collections to have been
/// initialized, so we defer its processing.
fn add_enabled_collections_to_displayed_systems(kind: MapKind, process_random: bool) {
    // add auto enabled ones
    let keys: Vec<String> = with(|s| s.map(kind).keys().cloned().collect());
    for key in &keys {
        let data = with(|s| s.entry(kind, key));
        let is_random = data.decl.r#type == CollectionSystemType::AutoRandom;
        if ((!process_random && !is_random) || (process_random && is_random)) && data.is_enabled {
            // check if populated, otherwise populate
            if !data.is_populated {
                populate_entry(kind, key, data.decl.is_custom);
            }

            // Batocera: the per-genre and per-arcade-board collections are
            // only displayed with games
            if !data.decl.display_if_empty()
                && data.system.get_root_folder().get_children().is_empty()
            {
                continue;
            }

            // check if it has its own view
            if !is_bundled(key, &data) {
                // exists theme folder, or we chose not to bundle it under the custom-collections system
                // so we need to create a view
                with_system_vector(|v| v.push(data.system.clone()));
            } else {
                if !data.decl.is_custom {
                    // a bundled genre or arcade board collection shows its
                    // folder's description
                    update_collection_folder_metadata(&data.system);
                }
                let new_sys_root_folder = data.system.get_root_folder().clone();
                let bundle = custom_collections_bundle();
                bundle.get_root_folder().add_child(&new_sys_root_folder);
                bundle
                    .get_index()
                    .borrow_mut()
                    .import_index(&data.system.get_index().borrow());
            }
        }
    }
}

/// Whether an enabled collection is shown as a folder of the custom
/// collections bundle rather than as its own system (C9).
///
/// ES bundles a custom collection without a theme folder when
/// `UseCustomCollectionsSystem` is on. Batocera's `UseCustomCollectionsSystemEx`
/// has three states: `""` (the default: the unthemed ones, or none when
/// ES's `UseCustomCollectionsSystem` is off), `"true"` (always) and
/// `"false"` (never). The per-genre and per-arcade-board collections can be
/// bundled too, unless the theme has a folder for them with a system logo.
fn is_bundled(key: &str, data: &CollectionSystemData) -> bool {
    let groupable = if data.decl.is_custom {
        true
    } else if data.decl.r#type.is_genre_collection() || data.decl.r#type.is_arcade_sub_system() {
        // For Genre & Arcade auto-collections without theme Folder : Check
        // if system logo exist. If not : allow CustomCollections Bundle
        !(theme_folder_exists(&data.decl.theme_folder) && has_system_logo(&data.system))
    } else {
        false
    };
    if !groupable {
        return false;
    }

    let mode = settings::get_string("UseCustomCollectionsSystemEx");
    match mode.as_str() {
        "true" => true,
        "false" => false,
        // "": ES's UseCustomCollectionsSystem
        "" => settings::get_bool("UseCustomCollectionsSystem") && !theme_folder_exists(key),
        _ => !theme_folder_exists(key),
    }
}

/// Whether a system's theme has a system logo image with a path.
fn has_system_logo(system: &SystemDataRef) -> bool {
    system
        .get_theme()
        .get_element("system", "logo", "image")
        .is_some_and(|e| e.has("path"))
}

/* Auxiliary methods to get available custom collection possibilities */

/// `getSystemsFromConfig()`: the theme folders of `es_systems.cfg`,
/// sorted.
fn get_systems_from_config() -> Vec<String> {
    let mut systems = Vec::new();
    let path = SystemData::get_config_path(false);

    if !file_system_util::exists(&path) {
        return systems;
    }

    let mut doc = XmlDocument::new();
    let res = doc.load_file(&path);

    if !res.ok() {
        return systems;
    }

    //actually read the file
    let Some(system_list) = doc.child("systemList") else {
        return systems;
    };

    for system in system_list.children_named("system") {
        // theme folder
        let theme_folder = system.child("theme").map_or("", |t| t.text().get());
        systems.push(theme_folder.to_owned());
    }
    systems.sort();
    systems
}

/// `getSystemsFromTheme()`: gets all folders from the current theme path.
fn get_systems_from_theme() -> Vec<String> {
    let mut systems = Vec::new();

    let theme_sets = ThemeData::get_theme_sets();
    if theme_sets.is_empty() {
        // no theme sets available
        return systems;
    }

    let theme_set = settings::get_string("ThemeSet");
    let set = match theme_sets.get(&theme_set) {
        Some(set) => set,
        None => {
            // currently selected theme set is missing, so just pick the first available set
            let (first, set) = theme_sets.iter().next().expect("not empty");
            settings::set_string("ThemeSet", first);
            set
        }
    };

    let theme_path = &set.path;

    if file_system_util::exists(theme_path) {
        let dir_content = file_system_util::get_dir_content(theme_path, false);

        // Batocera (C10): the collections the theme declares in its
        // `collections.info` (one name per line; empty lines and lines
        // starting with `#`, `;` or `/` skipped), read only when the
        // listing shows the file
        if let Some(info_path) = dir_content
            .iter()
            .find(|f| f.ends_with("/collections.info"))
        {
            systems.extend(read_collections_info(info_path));
        }

        for it in &dir_content {
            if file_system_util::is_directory(it) {
                //... here you have a directory
                let folder = it.get(theme_path.len() + 1..).unwrap_or_default();

                if file_system_util::exists(&set.get_theme_path(folder)) {
                    systems.push(folder.to_owned());
                }
            }
        }
    }
    systems.sort();
    systems
}

/// The collection names of a theme's `collections.info` (Batocera, C10).
fn read_collections_info(path: &str) -> Vec<String> {
    let Ok(input) = std::fs::read(path) else {
        return Vec::new();
    };
    getlines(&input)
        .into_iter()
        .filter(|line| {
            !(line.is_empty()
                || line.starts_with('#')
                || line.starts_with(';')
                || line.starts_with('/'))
        })
        .collect()
}

/// `getUnusedSystemsFromTheme()`: returns the unused folders from current
/// theme path.
pub fn get_unused_systems_from_theme() -> Vec<String> {
    // (every declaration's theme folder is in use)
    ensure_extra_decls();
    // get used systems in es_systems.cfg
    let mut systems_in_use = get_systems_from_config();
    // get available folders in theme
    let mut theme_sys = get_systems_from_theme();
    // get folders assigned to custom collections
    let auto_sys = get_collection_theme_folders(false);
    // get folder assigned to custom collections
    let custom_sys = get_collection_theme_folders(true);
    // get folders assigned to user collections
    let user_sys = get_user_collection_theme_folders();
    // add them all to the list of systems in use
    systems_in_use.extend(auto_sys);
    systems_in_use.extend(custom_sys);
    systems_in_use.extend(user_sys);

    theme_sys.retain(|sys| !systems_in_use.contains(sys));
    theme_sys
}

/// `getCollectionsFromConfigFolder()`: returns which collection config
/// files exist in the user folder, with whether each is a dynamic
/// collection (Batocera's `<name>.xcc`, C5). A name with both files is a
/// dynamic collection (Batocera listed it twice; its `.xcc` won).
fn get_collections_from_config_folder() -> Vec<(String, bool)> {
    let mut systems: Vec<(String, bool)> = Vec::new();
    let config_path = get_collections_folder();

    if file_system_util::exists(&config_path) {
        let dir_content = file_system_util::get_dir_content(&config_path, false);
        for it in &dir_content {
            if file_system_util::is_regular_file(it) {
                // it's a file
                let filename = file_system_util::get_file_name(it);

                // need to confirm filename matches config format
                if filename != "custom-.cfg"
                    && string_util::starts_with(&filename, "custom-")
                    && string_util::ends_with(&filename, ".cfg")
                {
                    let name = &filename[7..filename.len() - 4];
                    if !systems.iter().any(|(n, _)| n == name) {
                        systems.push((name.to_owned(), false));
                    }
                } else if file_system_util::get_extension(&filename) == ".xcc" {
                    let name = file_system_util::get_stem(&filename);
                    match systems.iter_mut().find(|(n, _)| *n == name) {
                        Some(entry) => entry.1 = true,
                        None => systems.push((name, true)),
                    }
                } else {
                    log::info!(
                        "Found non-collection config file in collections folder: {filename}"
                    );
                }
            }
        }
    }
    systems
}

/// `getCollectionThemeFolders(custom)`: returns the theme folders for
/// Automatic Collections (All, Favorites, Last Played) or generic Custom
/// Collections folder.
fn get_collection_theme_folders(custom: bool) -> Vec<String> {
    with(|s| {
        s.collection_system_decls_index
            .values()
            .filter(|sys_decl| sys_decl.is_custom == custom)
            .map(|sys_decl| sys_decl.theme_folder.clone())
            .collect()
    })
}

/// `getUserCollectionThemeFolders()`: returns the theme folders in use for
/// the user-defined Custom Collections.
fn get_user_collection_theme_folders() -> Vec<String> {
    with(|s| {
        s.custom_collection_systems_data
            .values()
            .map(|data| data.decl.theme_folder.clone())
            .collect()
    })
}

/// `themeFolderExists(folder)`: returns whether a specific folder exists
/// in the theme.
///
/// While `updateSystemsList` runs, the theme folders are scanned once and
/// kept (Batocera's `mSystemsFromTheme`); otherwise each call scans them,
/// like ES.
fn theme_folder_exists(folder: &str) -> bool {
    let cached = with(|s| {
        s.systems_from_theme
            .as_ref()
            .map(|c| c.as_ref().map(|v| v.iter().any(|s| s == folder)))
    });
    match cached {
        Some(Some(found)) => found,
        Some(None) => {
            let theme_sys = get_systems_from_theme();
            let found = theme_sys.iter().any(|s| s == folder);
            with(|s| s.systems_from_theme = Some(Some(theme_sys)));
            found
        }
        None => {
            let theme_sys = get_systems_from_theme();
            theme_sys.iter().any(|s| s == folder)
        }
    }
}

/// `includeFileInAutoCollections(file)`.
fn include_file_in_auto_collections(file: &FileData) -> bool {
    // we exclude non-game files from collections (i.e. "kodi", entries from non-game systems)
    // if/when there are more in the future, maybe this can be a more complex method, with a proper list
    // but for now a simple string comparison is more performant
    file.get_name() != "kodi" && file.get_system().is_game_system()
}

/// [`include_file_in_auto_collections`] of a game of a game system whose
/// `ShowFilenames` is `show_filenames`, for the population loop: the name
/// compared without building it (`getName()` looks the setting up and
/// copies the name for every game: 1.5 k instructions each).
fn include_listed_file(file: &FileData, show_filenames: bool) -> bool {
    !file.has_name("kodi", show_filenames) && file.get_system().is_game_system()
}

/// Whether the extension of `game` (lower-cased, without the dot) is one of
/// `hidden_extensions` (`<system>.HiddenExt`).
fn is_hidden_extension(game: &FileData, hidden_extensions: &[String]) -> bool {
    let ext = file_system_util::get_extension(game.get_path()).to_lowercase();
    let ext = ext.strip_prefix('.').unwrap_or(&ext);
    hidden_extensions.iter().any(|h| h == ext)
}

/// `FileData::parsePlayersRange()` (Batocera): `players` as `(min, max)`:
/// `"4"` is `(1, 4)`, `"1-4"` is `(1, 4)`, `"2+"` is `(2, 99999)`, empty
/// is `(-1, -1)`.
fn parse_players_range(players: &str) -> (i32, i32) {
    if players.is_empty() {
        return (-1, -1);
    }
    let key = players.replace('+', "-99999");
    let mut min = 1;
    let mut max_text = key.as_str();
    if let Some(split) = key.rfind('-') {
        min = atoi(&key[..split]);
        max_text = &key[split + 1..];
    }
    (min, atoi(max_text))
}

/// Whether a game is in the "2 players" (`val` 2) or "4 players" (4)
/// collection: its players range contains `val` (a range without minimum
/// must end at `val`).
fn players_include(game: &FileData, val: i32) -> bool {
    let md = game.metadata.borrow();
    let players = md.get("players");
    if players.is_empty() {
        return false;
    }
    let (min, max) = parse_players_range(players);
    if min <= 0 {
        val == max
    } else {
        min <= val && val <= max
    }
}

/// `FileData::hasCheevos()` (Batocera): a RetroAchievements game id, on a
/// system supporting them.
fn has_cheevos(game: &FileDataRef) -> bool {
    let id = atoi(game.metadata.borrow().get("cheevosId"));
    id > 0 && deps::is_cheevos_supported(&game.get_source_file_data().get_system())
}

/// `needDoublePress(presscount)`: with `DoublePressRemovesFromFavs`, a
/// first press only shows a "press again" popup.
fn need_double_press(presscount: i32) -> bool {
    if settings::get_bool("DoublePressRemovesFromFavs") && presscount < 2 {
        let editing = with(|s| s.editing_collection.clone());
        notify(
            &locale::fmt(
                tr("Press again to remove from '{}'"),
                &[&string_util::to_upper(&editing)],
            ),
            DOUBLE_PRESS_DETECTION_DURATION as i32,
        );
        return true;
    }
    false
}

/// `getAutoCollectionSystems()`.
///
/// Batocera's fixed automatic collections (C1, C2) get their system here
/// if they have none yet, so that the collection menu lists them; the
/// per-genre and per-arcade-board ones only once enabled (see
/// [`get_auto_collection_decls`]).
pub fn get_auto_collection_systems() -> BTreeMap<String, CollectionSystemData> {
    let fixed: Vec<String> = with(|s| {
        s.collection_system_decls_index
            .values()
            .filter(|d| !d.is_custom && d.display_if_empty())
            .map(|d| d.name.clone())
            .collect()
    });
    ensure_auto_entries(fixed.iter().map(String::as_str));
    with(|s| s.auto_collection_systems_data.clone())
}

/// Every automatic collection declaration, the per-genre (C3) and
/// per-arcade-board (C4) ones included, with whether it is enabled: what
/// a collection menu lists without creating a system for each.
pub fn get_auto_collection_decls() -> Vec<(CollectionSystemDecl, bool)> {
    ensure_extra_decls();
    with(|s| {
        s.collection_system_decls_index
            .values()
            .filter(|d| !d.is_custom)
            .map(|d| {
                let enabled = s
                    .auto_collection_systems_data
                    .get(&d.name)
                    .is_some_and(|data| data.is_enabled);
                (d.clone(), enabled)
            })
            .collect()
    })
}

/// `getCustomCollectionSystems()`.
pub fn get_custom_collection_systems() -> BTreeMap<String, CollectionSystemData> {
    with(|s| s.custom_collection_systems_data.clone())
}

/// `getCustomCollectionsBundle()`.
pub fn get_custom_collections_bundle() -> Option<SystemDataRef> {
    with(|s| s.custom_collections_bundle.clone())
}

/// `getRandomCollection()`.
pub fn get_random_collection() -> Option<SystemDataRef> {
    with(|s| s.random_collection.clone())
}

/// `getCustomCollectionConfigPath(collectionName)`.
pub fn get_custom_collection_config_path(collection_name: &str) -> String {
    get_collections_folder() + "/custom-" + collection_name + ".cfg"
}

/// `getCollectionsFolder()`.
pub fn get_collections_folder() -> String {
    file_system_util::get_generic_path(&(crate::core::paths::user_es() + "/collections"))
}

/// `systemSort(sys1, sys2)`: true if `sys1` sorts before `sys2`.
pub fn system_sort(sys1: &SystemDataRef, sys2: &SystemDataRef) -> bool {
    let name1 = string_util::to_upper(sys1.get_name());
    let name2 = string_util::to_upper(sys2.get_name());
    name1 < name2
}

#[cfg(test)]
mod tests;
