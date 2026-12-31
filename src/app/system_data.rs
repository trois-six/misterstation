//! Port of `es-app/src/SystemData.{h,cpp}`: the systems of
//! `es_systems.cfg`, their game trees, themes and filter indexes.
//!
//! * `SystemData*` is [`SystemDataRef`] (`Rc<SystemData>`); what ES
//!   mutates after construction (theme, filter index, shuffled games) is
//!   behind `RefCell`s.
//! * The statics `sSystemVector`, `sSystemVectorShuffled` and `sURNG` are
//!   thread-local state reached through [`system_vector`],
//!   [`with_system_vector`] and [`with_urng`].
//! * `delete system` is [`SystemData::destroy`] (the destructor's
//!   gamelist save) followed by dropping the `Rc`.
//! * MiSTerStation addition: the optional `<mister>` element of a system is
//!   parsed into [`SystemEnvironmentData::mister`] (see `docs/MISTER.md`).
//! * MiSTerStation addition (game drives, MiSTer mode only): a system's
//!   games are those of its `<path>` and of its games folders on the
//!   merged USB drives and network shares ([`SystemEnvironmentData::roots`],
//!   found by `mister::game_drives`), scanned in Main_MiSTer's order, the
//!   first copy of a game kept; each folder keeps its own `gamelist.xml`
//!   (see `gamelist`).
//! * MiSTerStation addition (library index): a system `loadConfig` loads
//!   takes what its folder scan and gamelist would give from
//!   `library_index` when its index is valid (`SystemData::create`); every
//!   file system access of the populate goes through the readers that
//!   record it (`core::utils::input_deps`), see
//!   `docs/porting/library-index.md`.
//!
//! # Batocera's system model
//!
//! Re-implemented from Batocera's behavior, as the default (see
//! `docs/porting/batocera-systems.md`): `<manufacturer>`, `<release>`,
//! `<hardware>` ([`SystemMetadata`], with defaults from a data file for
//! Batocera themes), `<group>` systems, `<emulators>` ([`EmulatorData`]),
//! `es_systems_custom.cfg` and `es_systems_*.cfg` overlays, gamelists
//! written next to the ROMs, extensions matched without case, media
//! folders skipped by the scan, a scan depth limit, hidden systems, empty
//! systems, multi-disc content hidden ([`multi_disk`]), per-system
//! statistics ([`GameCountInfo`]), per-system overrides of the settings
//! (`system_conf`) and Batocera's theme variables. An `es_systems.cfg`
//! without the new elements loads as in ES.
//!
//! # Threaded loading
//!
//! With `ThreadedLoading` on a machine with more than 1 core (Batocera;
//! ES: 2), each system (directory scan, gamelist, theme) loads on a
//! `ThreadPool` worker, Batocera's pool of two workers per core (ES: one
//! per core but one). A worker builds the whole `Rc` graph of one system
//! (system, environment, file tree, theme) and hands it to the main thread
//! once complete, see [`LoadedSystem`]. Whatever the number of workers, the
//! systems keep their file order and the log reads as if they were loaded
//! one after the other (each system's lines are held back and written in
//! file order, see [`LoaderSlots`]).

mod emulators;
mod mister_scan;
pub mod multi_disk;
mod stats;
mod system_info;

use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use rand::SeedableRng;
use rand::rngs::StdRng;
use rand::seq::SliceRandom;

#[cfg(test)]
pub use emulators::CoreData;
pub use emulators::EmulatorData;
use mister_scan::ScanRules;
pub use stats::GameCountInfo;
pub use system_info::SystemMetadata;

use crate::app::collection_system_manager;
use crate::app::custom_features;
use crate::app::file_data::{self, ChangeCell, FileData, FileDataRef, FileType};
use crate::app::file_filter_index::FileFilterIndex;
use crate::app::file_sorts;
use crate::app::gamelist::{parse_gamelist, update_gamelist};
use crate::app::library_index;
use crate::app::mister::spec::MisterSpec;
use crate::app::mister::{core_browser, romsets};
use crate::app::platform_id::{self, PlatformId};
use crate::app::views::ui_mode_controller;
use crate::core::paths;
use crate::core::settings;
use crate::core::system_conf;
use crate::core::theme_data::binding::BoundValue;
use crate::core::theme_data::{FileCacheScope, ThemeData};
use crate::core::utils::c_num;
use crate::core::utils::file_system_util;
use crate::core::utils::pugixml::{XmlDocument, XmlNode};
use crate::core::utils::string_util;
use crate::core::utils::thread_pool::ThreadPool;
use crate::core::window;

/// `struct SystemEnvironmentData`: what a system's files share.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemEnvironmentData {
    pub start_path: String,
    pub search_extensions: Vec<String>,
    pub launch_command: String,
    pub platform_ids: Vec<PlatformId>,
    /// MiSTerStation: the `<mister>` element of the system, if any.
    pub mister: Option<MisterSpec>,
    /// MiSTerStation (game drives): every folder the system's games are
    /// in, `start_path` among them, in Main_MiSTer's search order, when
    /// merged drives or network shares hold some; empty otherwise (ES:
    /// `start_path` alone). See `mister::game_drives`.
    pub roots: Vec<String>,
}

impl SystemEnvironmentData {
    /// Batocera's `isValidExtension`: `extension` is one of the system's,
    /// matched without case (Batocera lower-cases both).
    pub fn is_valid_extension(&self, extension: &str) -> bool {
        self.search_extensions
            .iter()
            .any(|e| e.eq_ignore_ascii_case(extension))
    }

    /// The folders the system's games are in: [`Self::roots`], or
    /// `start_path` alone.
    pub fn storage_roots(&self) -> &[String] {
        if self.roots.is_empty() {
            std::slice::from_ref(&self.start_path)
        } else {
            &self.roots
        }
    }

    /// Whether the system shows the games of several folders.
    pub fn has_several_roots(&self) -> bool {
        !self.roots.is_empty()
    }

    /// The folder of [`Self::storage_roots`] holding `path` (the deepest
    /// one), `start_path` when none does: what its gamelist entries and
    /// media paths are relative to.
    pub fn root_of(&self, path: &str) -> &str {
        self.roots
            .iter()
            .filter(|r| crate::app::mister::game_drives::is_within(path, r))
            .max_by_key(|r| r.len())
            .map_or(self.start_path.as_str(), String::as_str)
    }
}

/// `SystemData*` as held throughout ES.
pub type SystemDataRef = Rc<SystemData>;

/// What Batocera's `SystemData` adds to ES's construction arguments.
#[derive(Debug, Clone, Default)]
struct SystemExtra {
    metadata: SystemMetadata,
    emulators: Vec<EmulatorData>,
    group: String,
    /// MiSTerStation: see [`SystemData::archive_skip_roots`].
    archive_skip_roots: Vec<(String, SharedFiles)>,
    /// MiSTerStation: the scan and the gamelist may come from the library
    /// index (a system `loadConfig` loads).
    use_index: bool,
}

/// Why [`SystemData::load_system_named`] loaded nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadSystemError {
    /// No `es_systems.cfg` (or overlay) names the system, or the file
    /// can't be read.
    NotFound,
    /// The system (its name in the file) has no path or no extension.
    NoPathOrExtension(String),
}

/// How a system is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SystemKind {
    /// A system of `es_systems.cfg`: scanned, gamelist, theme.
    Game,
    /// A system of `es_systems.cfg` loaded outside the system list
    /// (Batocera's `loadSystem(name, fullMode = false)`): scanned and
    /// gamelist, no theme.
    Partial,
    /// A collection: the data structure only.
    Collection,
    /// A Batocera group system: an empty root, filled by
    /// `createGroupedSystems`.
    Group,
}

/// The theme folders MiSTerStation's own systems may borrow, in order.
const BORROWED_THEMES: [&str; 2] = ["arcade", "mame"];

/// `class SystemData`.
pub struct SystemData {
    is_collection_system: bool,
    is_game_system: Cell<bool>,
    name: String,
    full_name: String,
    env_data: Rc<SystemEnvironmentData>,
    theme_folder: String,
    theme: RefCell<Rc<ThemeData>>,
    /// The theme shown is another system's: see
    /// [`SystemData::borrowed_theme_folder`].
    borrows_theme: Cell<bool>,
    filter_index: ChangeCell<FileFilterIndex>,
    root_folder: OnceCell<FileDataRef>,
    // for getRandomGame()
    games_shuffled: RefCell<Vec<FileDataRef>>,
    // Batocera
    metadata: SystemMetadata,
    emulators: Vec<EmulatorData>,
    /// `mEnvData->mGroup`.
    group: RefCell<String>,
    /// `mEnvData->mAutoUngroup`.
    auto_ungroup: Cell<bool>,
    is_group_system: Cell<bool>,
    hidden: Cell<bool>,
    /// MiSTerStation (`personal_home`, Degauss): a personal folder.
    is_personal_home: Cell<bool>,
    /// The user's organisation of the system view hides it.
    hidden_on_home: Cell<bool>,
    game_count_info: RefCell<Option<Rc<GameCountInfo>>>,
    /// `mIsCheevosSupported`: -1 until computed.
    is_cheevos_supported: Cell<i8>,
    /// MiSTerStation: the folders whose archives (`.zip`, `.7z`) or MGL
    /// files another system lists, not this one (see
    /// [`assign_archive_owners`]); empty but where systems listing them
    /// share a folder.
    archive_skip_roots: Vec<(String, SharedFiles)>,
}

thread_local! {
    /// `SystemData::sSystemVector`.
    static SYSTEM_VECTOR: RefCell<Vec<SystemDataRef>> = const { RefCell::new(Vec::new()) };
    /// `SystemData::sSystemVectorShuffled`.
    static SYSTEM_VECTOR_SHUFFLED: RefCell<Vec<SystemDataRef>> = const { RefCell::new(Vec::new()) };
    /// `SystemData::sURNG` (`std::ranlux48` seeded by `std::random_device`
    /// in ES; any well-seeded generator gives the same behavior).
    static URNG: RefCell<StdRng> = RefCell::new(StdRng::from_os_rng());
}

/// Batocera's `SystemData::IsManufacturerSupported`: a game system of
/// `es_systems.cfg` has a `<manufacturer>`.
static IS_MANUFACTURER_SUPPORTED: AtomicBool = AtomicBool::new(false);

/// `SystemData::IsManufacturerSupported`.
pub fn is_manufacturer_supported() -> bool {
    IS_MANUFACTURER_SUPPORTED.load(Ordering::Relaxed)
}

/// `Settings::getHiddenSystems()`: the `;`-separated `HiddenSystems`.
pub fn hidden_systems() -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    for name in settings::get_string("HiddenSystems").split(';') {
        if !name.is_empty() && !list.iter().any(|n| n == name) {
            list.push(name.to_owned());
        }
    }
    list
}

/// `UIModeController::LoadEmptySystems()`: `LoadEmptySystems` in the Full
/// UI mode.
pub fn load_empty_systems() -> bool {
    // the setting first: off (the default), no UI mode controller is made
    // on the loading threads
    settings::get_bool("LoadEmptySystems") && ui_mode_controller::is_ui_mode_full()
}

/// Folders the scan never enters (Batocera's `excludedFolders`, besides
/// `artwork`, dot folders and `downloaded_*`): media stored next to the
/// ROMs.
const EXCLUDED_FOLDERS: [&str; 11] = [
    "media",
    "medias",
    "images",
    "manuals",
    "videos",
    "assets",
    "html_arrm",
    "bezels",
    "fonts",
    "logs",
    "screenshots",
];

/// `"true"` / `"false"`.
fn bool_text(b: bool) -> &'static str {
    if b { "true" } else { "false" }
}

/// A snapshot of `SystemData::sSystemVector`.
pub fn system_vector() -> Vec<SystemDataRef> {
    SYSTEM_VECTOR.with(|v| v.borrow().clone())
}

/// `SystemData::sSystemVector`, for the duration of `f` (which must not
/// call back into this module's statics).
pub fn with_system_vector<R>(f: impl FnOnce(&mut Vec<SystemDataRef>) -> R) -> R {
    SYSTEM_VECTOR.with(|v| f(&mut v.borrow_mut()))
}

/// `SystemData::sSystemVector`, read for the duration of `f` (which may
/// read it again, not change it): without copying it.
pub fn read_system_vector<R>(f: impl FnOnce(&[SystemDataRef]) -> R) -> R {
    SYSTEM_VECTOR.with(|v| f(&v.borrow()))
}

/// `SystemData::sURNG`, for the duration of `f`.
pub fn with_urng<R>(f: impl FnOnce(&mut StdRng) -> R) -> R {
    URNG.with(|r| f(&mut r.borrow_mut()))
}

/// `std::thread::hardware_concurrency()`.
fn hardware_concurrency() -> usize {
    crate::core::sys::online_cpus()
}

/// The manufacturer and hardware type of a collection system: "Custom
/// collections" (`custom`) or "Collections" (upstream dcb152c7).
#[must_use]
pub fn collection_kind(custom: bool) -> &'static str {
    if custom {
        "Custom collections"
    } else {
        "Collections"
    }
}

/// Batocera's hardware type of a system that has none.
fn or_system(hardware_type: String) -> String {
    if hardware_type.is_empty() {
        "system".to_owned()
    } else {
        hardware_type
    }
}

impl SystemData {
    /// `SystemData(name, fullName, envData, themeFolder, CollectionSystem = false)`.
    pub fn new(
        name: &str,
        full_name: &str,
        env_data: Rc<SystemEnvironmentData>,
        theme_folder: &str,
        collection_system: bool,
    ) -> SystemDataRef {
        let kind = if collection_system {
            SystemKind::Collection
        } else {
            SystemKind::Game
        };
        Self::create(
            name,
            full_name,
            env_data,
            theme_folder,
            kind,
            SystemExtra::default(),
        )
    }

    /// A collection system with Batocera's collection metadata
    /// (`createNewCollectionEntry`): manufacturer and hardware type
    /// "Custom collections" (`custom`) or "Collections" (upstream
    /// dcb152c7), release year 0. Batocera themes read them
    /// (`system.manufacturer`, the `manufacturer` feature,
    /// `system.sortedBy`, a grid's `groupBy`); RetroPie themes never see
    /// them.
    pub fn new_collection(
        name: &str,
        full_name: &str,
        env_data: Rc<SystemEnvironmentData>,
        theme_folder: &str,
        custom: bool,
    ) -> SystemDataRef {
        let kind = collection_kind(custom);
        let extra = SystemExtra {
            metadata: SystemMetadata {
                manufacturer: kind.to_owned(),
                release_year: 0,
                hardware_type: kind.to_owned(),
            },
            ..SystemExtra::default()
        };
        Self::create(
            name,
            full_name,
            env_data,
            theme_folder,
            SystemKind::Collection,
            extra,
        )
    }

    /// Batocera's `SystemData(meta, envData, emulators, collection,
    /// grouped)`.
    fn create(
        name: &str,
        full_name: &str,
        env_data: Rc<SystemEnvironmentData>,
        theme_folder: &str,
        kind: SystemKind,
        extra: SystemExtra,
    ) -> SystemDataRef {
        let use_index = extra.use_index && kind == SystemKind::Game;
        let this = Self::alloc(name, full_name, env_data, theme_folder, kind, extra);

        // if it's an actual system, initialize it, if not, just create the data structure
        match kind {
            SystemKind::Game | SystemKind::Partial => {
                let root = this.make_root();

                // MiSTerStation: the library index, when valid, gives what
                // the scan and the gamelist would (`library_index::load`)
                let populated = use_index
                    .then(|| library_index::load(&this, &root))
                    .flatten()
                    .unwrap_or_else(|| this.populate(&root));
                // the games of the RomM server that are not on the card
                let remote = kind == SystemKind::Game && crate::app::romm::library::inject(&this);
                if populated || remote {
                    // Batocera: the sort remembered for the system
                    root.sort(&file_sorts::get_system_sort_type(&this.name));

                    // Batocera: no theme for a system that will be dropped
                    // as empty (`withTheme`: none outside the list)
                    if kind == SystemKind::Game
                        && (load_empty_systems() || !root.get_children().is_empty())
                    {
                        this.load_theme();
                    }
                }
            }
            SystemKind::Collection => {
                // virtual systems are updated afterwards, we're just creating the data structure
                let root = FileData::new(FileType::Folder, name, &this.env_data, &this);
                let _ = this.root_folder.set(root);
                this.load_theme();
            }
            SystemKind::Group => {
                // filled by createGroupedSystems (named below)
                let root = FileData::new_unnamed(
                    FileType::Folder,
                    &this.env_data.start_path,
                    &this.env_data,
                    &this,
                );
                root.metadata
                    .borrow_mut()
                    .set("name", this.full_name.clone());
                let _ = this.root_folder.set(root);
            }
        }
        this
    }

    /// The `SystemData` of Batocera's constructor, before its root folder.
    fn alloc(
        name: &str,
        full_name: &str,
        env_data: Rc<SystemEnvironmentData>,
        theme_folder: &str,
        kind: SystemKind,
        extra: SystemExtra,
    ) -> SystemDataRef {
        let collection_system = kind == SystemKind::Collection;
        Rc::new(Self {
            is_collection_system: collection_system,
            // setIsGameSystemStatus():
            // we exclude non-game systems from specific operations (i.e. the "RetroPie" system, at least)
            // if/when there are more in the future, maybe this can be a more complex method, with a proper list
            // but for now a simple string comparison is more performant
            // (Batocera: "retrobat" too, and group systems)
            is_game_system: Cell::new(
                name != "retropie" && name != "retrobat" && kind != SystemKind::Group,
            ),
            name: name.to_owned(),
            full_name: full_name.to_owned(),
            env_data,
            theme_folder: theme_folder.to_owned(),
            theme: RefCell::new(Rc::new(ThemeData::new())),
            borrows_theme: Cell::new(false),
            filter_index: ChangeCell::new(FileFilterIndex::new()),
            root_folder: OnceCell::new(),
            games_shuffled: RefCell::new(Vec::new()),
            metadata: extra.metadata,
            emulators: extra.emulators,
            group: RefCell::new(extra.group),
            auto_ungroup: Cell::new(false),
            is_group_system: Cell::new(kind == SystemKind::Group),
            // a collection is never hidden through HiddenSystems
            hidden: Cell::new(!collection_system && hidden_systems().iter().any(|s| s == name)),
            is_personal_home: Cell::new(false),
            hidden_on_home: Cell::new(false),
            game_count_info: RefCell::new(None),
            is_cheevos_supported: Cell::new(-1),
            archive_skip_roots: extra.archive_skip_roots,
        })
    }

    /// The root folder of a system of `es_systems.cfg` (its `<path>`,
    /// named after the system), its filter index deferred: ready for the
    /// populate.
    fn make_root(self: &Rc<Self>) -> FileDataRef {
        // (named below)
        let root = FileData::new_unnamed(
            FileType::Folder,
            &self.env_data.start_path,
            &self.env_data,
            self,
        );
        root.metadata
            .borrow_mut()
            .set("name", self.full_name.clone());
        let _ = self.root_folder.set(root.clone());

        // (counted when first read: `defer_indexing`). Deferred
        // before the populate, as Batocera's index only exists
        // once read: the games the populate drops (the disks of a
        // multi-disk game) are not removed from an empty index,
        // which logged "Couldn't find entry in index!" for each
        self.filter_index.borrow_mut().defer_indexing(&root);
        root
    }

    /// MiSTerStation (library index): the system of `node`, created as
    /// `loadSystem` creates it, with its root folder but not populated (no
    /// sort, no theme); `None` for an entry `loadSystem` refuses.
    pub(crate) fn unpopulated_for_index(node: &SystemNode) -> Option<SystemDataRef> {
        let (env_data, theme_folder, extra) = system_parts(node, true)?;
        let this = Self::alloc(
            &node.name,
            &node.fullname,
            env_data,
            &theme_folder,
            SystemKind::Game,
            extra,
        );
        this.make_root();
        Some(this)
    }

    /// MiSTerStation (library index): the populate of a system made by
    /// [`Self::unpopulated_for_index`].
    pub(crate) fn populate_for_index(self: &Rc<Self>) -> bool {
        let root = self.get_root_folder().clone();
        self.populate(&root)
    }

    /// MiSTerStation (library index): what the populate of this system
    /// depends on besides what it reads: its `es_systems.cfg` entry as
    /// loaded (the environment, names, the folders whose archives another
    /// system lists) and whether `HiddenSystems` hides it.
    pub(crate) fn index_key(&self) -> String {
        format!(
            "{:?}|{}|{}|{}|{:?}",
            self.env_data,
            self.name,
            self.full_name,
            self.hidden.get(),
            self.archive_skip_roots
        )
    }

    /// The scan, gamelist and multi-disc steps of Batocera's constructor;
    /// false when the system stopped early (empty, or hidden with
    /// `HiddenSystemsShowGames` off: no gamelist, no theme).
    fn populate(self: &Rc<Self>, root: &FileDataRef) -> bool {
        let index_depth = self.get_index_directory_depth();
        let parse_gamelist_only = settings::get_bool("ParseGamelistOnly");
        if !parse_gamelist_only {
            // MiSTerStation (Neo Geo ROM sets, multi-game zips, arcade
            // games without ROMs): the rules of the scan besides ES's, each
            // reading what it needs when a file needs it
            let rules = self.scan_rules();
            if self.env_data.has_several_roots() {
                self.populate_roots(root, index_depth, &rules);
            } else {
                self.populate_folder(root, 0, index_depth, None, &rules);
            }
            // MiSTerStation (`browse="main"`): Main's names, before the
            // gamelist's
            if self.main_browse().is_some() {
                self.name_as_main(root);
            }

            // Not reproduced: Batocera stops here when the scan found
            // nothing, but ES adds the games the gamelist lists and the
            // scan skips (hidden files), so the gamelist is still read.
            if !load_empty_systems()
                && self.hidden.get()
                && !settings::get_bool("HiddenSystemsShowGames")
            {
                root.name_unnamed_files();
                return false;
            }
        }

        if !settings::get_bool("IgnoreGamelist") {
            parse_gamelist(self);
        }
        // the files the gamelist left without a name (`FileData::new_unnamed`)
        root.name_unnamed_files();

        if index_depth > 0
            && !parse_gamelist_only
            && !load_empty_systems()
            && root.get_children().is_empty()
        {
            return false;
        }

        let build_cache = settings::get_bool_or("BuildMultiDiskContentCache", false);
        if settings::get_bool("RemoveMultiDiskContent") || build_cache {
            multi_disk::remove_multi_disk_content(
                root,
                &self.env_data.search_extensions,
                !build_cache,
            );
        }

        true
    }

    /// `~SystemData()` (what `delete system` does besides freeing): saves
    /// the gamelist when `SaveGamelistsMode` is "on exit", and deletes the
    /// root folder.
    pub fn destroy(&self) {
        // a group system gives its child systems' folders back (their games
        // are saved by their own systems)
        if self.is_group_system.get()
            && let Some(root) = self.root_folder.get()
        {
            // the copy is taken first: a `Ref` in the loop's expression would
            // stay borrowed through the loop and `remove_child` would panic
            let children = root.get_children().clone();
            for child in children {
                if !std::ptr::eq(Rc::as_ptr(&child.get_system()), self) {
                    root.remove_child(&child);
                }
            }
        }

        if settings::get_string("SaveGamelistsMode") == "on exit" {
            self.write_meta_data();
        }

        if let Some(root) = self.root_folder.get() {
            root.destroy();
        }
    }

    /// `getRootFolder()`.
    pub fn get_root_folder(&self) -> &FileDataRef {
        self.root_folder
            .get()
            .expect("root folder used during its own construction")
    }

    /// `getRootFolder()`, `None` while the system is being built.
    pub fn root_folder_opt(&self) -> Option<&FileDataRef> {
        self.root_folder.get()
    }

    /// `getName()`.
    pub fn get_name(&self) -> &str {
        &self.name
    }

    /// `getFullName()`.
    pub fn get_full_name(&self) -> &str {
        &self.full_name
    }

    /// `getStartPath()`.
    pub fn get_start_path(&self) -> &str {
        &self.env_data.start_path
    }

    /// `getExtensions()`.
    pub fn get_extensions(&self) -> &[String] {
        &self.env_data.search_extensions
    }

    /// `getThemeFolder()`.
    pub fn get_theme_folder(&self) -> &str {
        &self.theme_folder
    }

    /// `getSystemEnvData()`.
    pub fn get_system_env_data(&self) -> &Rc<SystemEnvironmentData> {
        &self.env_data
    }

    /// `getPlatformIds()`.
    pub fn get_platform_ids(&self) -> &[PlatformId] {
        &self.env_data.platform_ids
    }

    /// `hasPlatformId(id)`.
    pub fn has_platform_id(&self, id: PlatformId) -> bool {
        self.env_data.platform_ids.contains(&id)
    }

    /// The `<mister>` element of the system (MiSTerStation).
    pub fn get_mister_spec(&self) -> Option<&MisterSpec> {
        self.env_data.mister.as_ref()
    }

    /// `getTheme()`.
    pub fn get_theme(&self) -> Rc<ThemeData> {
        self.theme.borrow().clone()
    }

    /// `isCollection()`.
    pub fn is_collection(&self) -> bool {
        self.is_collection_system
    }

    /// `isGameSystem()`.
    pub fn is_game_system(&self) -> bool {
        self.is_game_system.get()
    }

    /// `getIndex()`.
    pub fn get_index(&self) -> &ChangeCell<FileFilterIndex> {
        &self.filter_index
    }

    // Batocera's system model ------------------------------------------------

    /// `getSystemMetadata()`: `<manufacturer>`, `<release>` and
    /// `<hardware>` as `es_systems.cfg` gives them.
    #[cfg(test)]
    pub fn get_system_metadata(&self) -> &SystemMetadata {
        &self.metadata
    }

    /// The system metadata with each missing value taken from the bundled
    /// system data (by system name, theme folder, then `<platform>` names).
    /// Reads the data file on first use.
    pub fn get_system_metadata_or_default(&self) -> SystemMetadata {
        // Batocera's collections keep their own (release year 0)
        if !self.is_collection_system
            && (self.metadata.manufacturer.is_empty()
                || self.metadata.release_year <= 0
                || self.metadata.hardware_type.is_empty())
        {
            let platforms: Vec<&str> = self
                .env_data
                .platform_ids
                .iter()
                .map(|id| platform_id::get_platform_name(*id))
                .collect();
            let defaults =
                system_info::default_metadata(&self.name, &self.theme_folder, &platforms);
            return self.metadata.or(&defaults);
        }
        self.metadata.clone()
    }

    /// The `hardwareType` property: `system` when it is not known
    /// (upstream dcb152c7), after the bundled system data, as for the
    /// `system.hardwareType` theme variable.
    fn hardware_type_or_system(&self) -> Cow<'_, str> {
        if self.metadata.hardware_type.is_empty() {
            Cow::Owned(or_system(
                self.get_system_metadata_or_default().hardware_type,
            ))
        } else {
            Cow::Borrowed(&self.metadata.hardware_type)
        }
    }

    /// `getEmulators()`: the `<emulators>` of `es_systems.cfg`.
    pub fn get_emulators(&self) -> &[EmulatorData] {
        &self.emulators
    }

    fn emulator_list(&self) -> emulators::Emulators<'_> {
        emulators::Emulators {
            system_name: &self.name,
            list: &self.emulators,
            launch_command: &self.env_data.launch_command,
        }
    }

    /// `getEmulator(resolveDefault)`: the `<system>.emulator` choice of
    /// `system_conf` when it names one of the emulators, else the default
    /// one (`""` without emulators or when `resolve_default` is false).
    pub fn get_emulator(&self, resolve_default: bool) -> String {
        self.emulator_list().get_emulator(resolve_default)
    }

    /// `getCore(resolveDefault)`.
    pub fn get_core(&self, resolve_default: bool) -> String {
        self.emulator_list().get_core(resolve_default)
    }

    /// `getDefaultEmulator()`: the emulator of the first `default="true"`
    /// core, else the first emulator.
    pub fn get_default_emulator(&self) -> String {
        self.emulator_list().get_default_emulator()
    }

    /// `getDefaultCore(emulatorName)`.
    pub fn get_default_core(&self, emulator_name: &str) -> String {
        self.emulator_list().get_default_core(emulator_name)
    }

    /// `getLaunchCommand(emulatorName, coreName)`: the core's `command`,
    /// else the emulator's, else `<command>`.
    pub fn get_launch_command(&self, emulator_name: &str, core_name: &str) -> String {
        self.emulator_list()
            .get_launch_command(emulator_name, core_name)
    }

    /// `getCoreNames(emulatorName)`.
    #[cfg(test)]
    pub fn get_core_names(&self, emulator_name: &str) -> Vec<String> {
        self.emulator_list().get_core_names(emulator_name)
    }

    /// `hasEmulatorSelection()`: more than one emulator or core to choose
    /// from.
    pub fn has_emulator_selection(&self) -> bool {
        if self.is_collection() || self.has_platform_id(PlatformId::PlatformIgnore) {
            return false;
        }

        self.emulator_list().has_selection()
    }

    /// `isCurrentFeatureSupported(feature)`: the chosen emulator and core
    /// have the feature in `es_features.cfg`. Without the file, Batocera
    /// reports no feature for a system with emulators (its `loadFeatures`
    /// clears them) and every feature for one without.
    pub fn is_current_feature_supported(&self, feature: custom_features::Flags) -> bool {
        match custom_features::get() {
            Some(catalog) => catalog.is_feature_supported(
                &self.name,
                &self.get_emulator(true),
                &self.get_core(true),
                feature,
            ),
            None => self.emulators.is_empty(),
        }
    }

    /// Whether a core of the system has `flag` in `catalog` (Batocera's
    /// per-core `features` after `loadFeatures`).
    fn has_core_with(
        &self,
        catalog: &custom_features::CustomFeatures,
        flag: custom_features::Flags,
    ) -> bool {
        self.emulators.iter().any(|emul| {
            emul.cores.iter().any(|core| {
                catalog
                    .flags_for(&self.name, &emul.name, &core.name)
                    .1
                    .contains(flag)
            })
        })
    }

    /// `isNetplaySupported()`: with `es_features.cfg`, a core with the
    /// `netplay` feature; without, a core declaring `netplay="true"` or
    /// `%NETPLAY%` in `<command>`.
    ///
    /// Batocera bug fixed: without `es_features.cfg`, `loadFeatures`
    /// cleared the `netplay` attribute, so it never counted.
    ///
    /// Plain ES mode, with ENABLE NETPLAY on only (so that nothing, the
    /// netplay CRC index included, changes while it is off): also a game
    /// system whose command starts RetroArch or holds `%NETPLAY%`
    /// (`netplay::command_takes_netplay`).
    pub fn is_netplay_supported(&self) -> bool {
        if crate::app::file_data::netplay::is_es_mode()
            && crate::app::file_data::netplay::is_enabled()
            && self.is_game_system()
            && crate::app::file_data::netplay::command_takes_netplay(
                &self.get_launch_command(&self.get_emulator(true), &self.get_core(true)),
            )
        {
            return true;
        }
        let catalog = if self.emulators.is_empty() {
            None
        } else {
            custom_features::get()
        };
        match catalog {
            Some(catalog) => {
                if self.has_core_with(&catalog, custom_features::Flags::NETPLAY) {
                    return true;
                }
            }
            None => {
                if self.emulator_list().has_netplay_core() {
                    return true;
                }
            }
        }

        if !self.is_game_system() {
            return false;
        }

        // without es_features.cfg
        custom_features::get().is_none() && self.env_data.launch_command.contains("%NETPLAY%")
    }

    /// `isCheevosSupported()`: a group system when one of its systems is;
    /// without `es_features.cfg`, Batocera's list of systems with
    /// RetroAchievements.
    pub fn is_cheevos_supported(&self) -> bool {
        if self.is_collection() {
            return false;
        }

        if self.is_cheevos_supported.get() < 0 {
            self.is_cheevos_supported.set(0);

            if self.is_group_system() {
                let supported = system_vector().iter().any(|sys| {
                    !std::ptr::eq(Rc::as_ptr(sys), self)
                        && *sys.group.borrow() == self.name
                        && sys.is_cheevos_supported()
                });
                self.is_cheevos_supported.set(i8::from(supported));
                return supported;
            }

            // with es_features.cfg: a core with the cheevos feature
            if let Some(catalog) = custom_features::get() {
                let supported = self.has_core_with(&catalog, custom_features::Flags::CHEEVOS);
                self.is_cheevos_supported.set(i8::from(supported));
                return supported;
            }

            const CHEEVOS_SYSTEMS: &[&str] = &[
                "megadrive",
                "n64",
                "snes",
                "gb",
                "gba",
                "gbc",
                "nes",
                "fds",
                "pcengine",
                "segacd",
                "sega32x",
                "mastersystem",
                "atarilynx",
                "lynx",
                "ngp",
                "gamegear",
                "pokemini",
                "atari2600",
                "fbneo",
                "fbn",
                "virtualboy",
                "pcfx",
                "tg16",
                "famicom",
                "msx1",
                "psx",
                "sg-1000",
                "sg1000",
                "coleco",
                "colecovision",
                "atari7800",
                "wonderswan",
                "pc88",
                "saturn",
                "3do",
                "apple2",
                "neogeo",
                "arcade",
                "mame",
                "nds",
                "arcade",
                "megadrive-japan",
                "pcenginecd",
                "supergrafx",
                "supervision",
                "snes-msu1",
                "amstradcpc",
                "dreamcast",
                "psp",
                "jaguar",
                "intellivision",
                "vectrex",
                "megaduck",
                "arduboy",
                "wasm4",
                "ps2",
                "gamecube",
                "wii",
                "channelf",
                "o2em",
                "uzebox",
                // MiSTerStation: the RetroPie and MiSTer names of the
                // same systems
                "genesis",
                "atarijaguar",
                "wonderswancolor",
                "ngpc",
                "msx",
                "videopac",
                "tg-cd",
            ];
            if CHEEVOS_SYSTEMS.contains(&self.name.as_str()) {
                self.is_cheevos_supported.set(1);
            }
        }

        self.is_cheevos_supported.get() != 0
    }

    /// `isGroupSystem()`.
    pub fn is_group_system(&self) -> bool {
        self.is_group_system.get()
    }

    /// `mEnvData->mGroup`: the `<group>` of the system (`""` when none or
    /// once ungrouped).
    pub fn get_group(&self) -> String {
        self.group.borrow().clone()
    }

    /// `isGroupChildSystem()`: shown inside its group system (unless
    /// `<group>.ungroup` or `<system>.ungroup` is set, or the group was
    /// dissolved for having a single system).
    pub fn is_group_child_system(&self) -> bool {
        let group = self.group.borrow();
        if !group.is_empty() {
            if self.auto_ungroup.get() {
                return false;
            }

            return !settings::get_bool_or(&format!("{group}.ungroup"), false)
                && !settings::get_bool_or(&format!("{}.ungroup", self.name), false);
        }

        false
    }

    /// `getParentGroupSystem()`: the group system showing this system, else
    /// the system itself.
    pub fn get_parent_group_system(self: &Rc<Self>) -> SystemDataRef {
        if !self.is_group_child_system() || self.is_group_system() {
            return self.clone();
        }

        let group = self.group.borrow();
        // (searched in place: no copy of the system list)
        read_system_vector(|v| {
            v.iter()
                .find(|sys| sys.is_group_system() && sys.name == *group && !self.auto_ungroup.get())
                .cloned()
        })
        .unwrap_or_else(|| self.clone())
    }

    /// `getAllGroupNames()`: the group systems and the groups of the
    /// systems, hidden ones excepted.
    pub fn get_all_group_names() -> Vec<String> {
        let hidden = hidden_systems();
        let mut names: Vec<String> = Vec::new();
        for sys in system_vector() {
            let name = if sys.is_group_system() {
                sys.name.clone()
            } else {
                sys.group.borrow().clone()
            };

            if !name.is_empty() && !hidden.contains(&name) && !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// `getGroupChildSystemNames(groupName)`.
    pub fn get_group_child_system_names(group_name: &str) -> Vec<String> {
        system_vector()
            .into_iter()
            .filter(|sys| *sys.group.borrow() == group_name)
            .map(|sys| sys.name.clone())
            .collect()
    }

    /// `isHidden()`: listed in `HiddenSystems` (the user setting only,
    /// unlike `!isVisible()`).
    pub fn is_hidden(&self) -> bool {
        self.hidden.get()
    }

    /// Whether this is Batocera's `imageviewer` pseudo-system: its
    /// items are pictures, videos and documents opened in the viewers
    /// instead of being launched.
    pub fn is_image_viewer(&self) -> bool {
        self.has_platform_id(PlatformId::Imageviewer)
    }

    /// The extensions hidden from the game lists of the system,
    /// `<system>.HiddenExt` (`;`-separated, lower-cased, without the dot:
    /// `zip;7z`); none for collections and non-game systems. Read by the
    /// list builder (one compare per game per list build when set).
    pub fn get_hidden_extensions(&self) -> Vec<String> {
        if !self.is_game_system() || self.is_collection() {
            return Vec::new();
        }

        settings::get_string_or(&format!("{}.HiddenExt", self.name), "")
            .to_lowercase()
            .split(';')
            .filter(|e| !e.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// `getIndexDirectoryDepth()`: how many folder levels the scan enters
    /// (0: unlimited), `IndexDirectoryDepth` or its per-system override.
    pub fn get_index_directory_depth(&self) -> usize {
        // Global value depth of subfolders to index under roms/<system> (0 = unlimited by default)
        let mut max_depth = settings::get_int("IndexDirectoryDepth");
        // Per-system override
        if let Some(sys_depth) = system_conf::system_override(&self.name, "IndexDirectoryDepth") {
            max_depth = c_num::atoi(&sys_depth);
        }

        usize::try_from(max_depth).unwrap_or(0)
    }

    /// `getBoolSetting(name)`: the per-system override `<system>.<name>`
    /// (`"1"` / `"0"`) of a global bool setting.
    pub fn get_bool_setting(&self, setting_name: &str) -> bool {
        system_conf::system_bool_setting(&self.name, setting_name)
    }

    /// `getShowFilenames()`, through the group system showing this one.
    pub fn get_show_filenames(self: &Rc<Self>) -> bool {
        let group = self.get_parent_group_system();
        match system_conf::system_override(&group.name, "ShowFilenames") {
            Some(v) => v == "1",
            None => settings::get_bool("ShowFilenames"),
        }
    }

    /// `getShowParentFolder()`.
    pub fn get_show_parent_folder(&self) -> bool {
        self.get_bool_setting("ShowParentFolder")
    }

    /// `getShowFavoritesIcon()`.
    pub fn get_show_favorites_icon(&self) -> bool {
        self.name != "favorites" && self.name != "recent"
    }

    /// `getShowFavoritesFirst()`.
    pub fn get_show_favorites_first(&self) -> bool {
        if !self.get_show_favorites_icon() || self.is_personal_home.get() {
            return false;
        }

        self.get_bool_setting("FavoritesFirst")
    }

    /// `getShowCheevosIcon()`: RetroAchievements on, and a collection or a
    /// system that supports them.
    pub fn get_show_cheevos_icon(&self) -> bool {
        if self.name != "retroachievements"
            && system_conf::get_bool("global.retroachievements", false)
        {
            return self.is_collection() || self.is_cheevos_supported();
        }

        false
    }

    /// `getShowTags()`: `ShowTags` or its per-system override, as a number.
    pub fn get_show_tags(&self) -> i32 {
        c_num::atoi(&system_conf::system_string_setting(&self.name, "ShowTags"))
    }

    /// `getShowFlags()`: `ShowFlags` or its per-system override, as a
    /// number (0 for favorites, recent, the image viewer and ignored
    /// platforms).
    pub fn get_show_flags(&self) -> i32 {
        if !self.get_show_favorites_icon() {
            return 0;
        }

        if self.is_image_viewer() || self.has_platform_id(PlatformId::PlatformIgnore) {
            return 0;
        }

        c_num::atoi(&system_conf::system_string_setting(&self.name, "ShowFlags"))
    }

    /// `this == CollectionSystemManager::get()->getCustomCollectionsBundle()`
    /// (only a collection can be; the manager is not asked otherwise).
    fn is_custom_collections_bundle(&self) -> bool {
        self.is_collection_system
            && collection_system_manager::get_custom_collections_bundle()
                .is_some_and(|b| std::ptr::eq(Rc::as_ptr(&b), self))
    }

    /// `getFolderViewMode()`: `FolderViewMode` or its per-system override;
    /// `always` for the custom collections bundle and
    /// `windows_installers`.
    pub fn get_folder_view_mode(&self) -> String {
        if self.is_custom_collections_bundle()
            || self.name == "windows_installers"
            || self.is_personal_home.get()
        {
            return "always".to_owned();
        }

        system_conf::system_string_setting(&self.name, "FolderViewMode")
    }

    /// `hasKeyboardMapping()`: a pad-to-keyboard mapping file exists for
    /// the system.
    pub fn has_keyboard_mapping(&self) -> bool {
        if self.is_collection() {
            return false;
        }

        let folder = paths::get().user_keyboard_mappings.clone();
        !folder.is_empty() && file_system_util::exists(&format!("{folder}/{}.keys", self.name))
    }

    /// `getGameCountInfo()`: the statistics of the displayed games,
    /// computed once until [`update_displayed_game_count`].
    ///
    /// [`update_displayed_game_count`]: Self::update_displayed_game_count
    pub fn get_game_count_info(&self) -> Rc<GameCountInfo> {
        if let Some(info) = self.game_count_info.borrow().as_ref() {
            return info.clone();
        }

        let root = self.get_root_folder();
        let games = root.get_files_recursive(FileType::Game.mask(), true);
        let total = if self.filter_index.borrow().is_filtered() {
            root.get_files_recursive(FileType::Game.mask(), false).len()
        } else {
            games.len()
        };
        let info = Rc::new(GameCountInfo::compute(&games, total));
        *self.game_count_info.borrow_mut() = Some(info.clone());
        info
    }

    /// `updateDisplayedGameCount()`: drops the statistics (after a change
    /// of the games, their metadata or the filters).
    pub fn update_displayed_game_count(&self) {
        *self.game_count_info.borrow_mut() = None;
    }

    /// Batocera's `SystemData::getProperty` (the `system` binding
    /// namespace): `None` for an unknown name.
    pub fn get_property(&self, name: &str) -> Option<BoundValue> {
        let s = |v: &str| Some(BoundValue::Str(v.to_owned()));
        let b = |v: bool| Some(BoundValue::Bool(v));
        match name {
            "name" => return s(&self.name),
            "fullName" => return s(&self.full_name),
            "manufacturer" => return s(&self.metadata.manufacturer),
            "theme" => return s(&self.theme_folder),
            "releaseYear" => {
                return if self.metadata.release_year <= 0 {
                    s("")
                } else {
                    s(&self.metadata.release_year.to_string())
                };
            }
            "hardwareType" => return s(self.hardware_type_or_system().as_ref()),
            "command" => return s(&self.env_data.launch_command),
            "group" => return s(&self.group.borrow()),
            "collection" => return b(self.is_collection()),
            "showManual" => return b(self.get_bool_setting("ShowManualIcon")),
            "showSaveStates" => return b(self.get_bool_setting("ShowSaveStates")),
            "showCheevos" => {
                return b(self.get_show_cheevos_icon() && self.get_bool_setting("ShowCheevosIcon"));
            }
            "showFlags" => return Some(BoundValue::Int(i64::from(self.get_show_flags()))),
            "showFavorites" => return b(self.get_show_favorites_icon()),
            "showGun" => return b(self.get_bool_setting("ShowGunIconOnGames")),
            "showWheel" => return b(self.get_bool_setting("ShowWheelIconOnGames")),
            "showTrackball" => return b(self.get_bool_setting("ShowTrackballIconOnGames")),
            "showSpinner" => return b(self.get_bool_setting("ShowSpinnerIconOnGames")),
            "showParentFolder" => return b(self.get_show_parent_folder()),
            "hasKeyboardMapping" => return b(self.has_keyboard_mapping()),
            "isCheevosSupported" => return b(self.is_cheevos_supported()),
            "isNetplaySupported" => return b(self.is_netplay_supported()),
            "hasfilter" => return b(self.filter_index.borrow().is_filtered()),
            // Port bug fixed: `filter` was missing, so it fell through to
            // the statistics below, which the theme variables computed
            // (and cached) before the games of a collection were loaded:
            // the carbon theme's ALL GAMES statistics read 0
            "filter" => {
                let idx = self.filter_index.borrow();
                return s(&if idx.is_filtered() {
                    idx.get_display_label(true)
                } else {
                    String::new()
                });
            }
            "image" | "logo" => {
                let theme = self.get_theme();
                let path = theme
                    .get_element("system", "logo", "image")
                    .filter(|e| e.has("path"))
                    .map(|e| e.get_string("path").to_owned())
                    .unwrap_or_default();
                return Some(BoundValue::Path(path));
            }
            "subSystems" => {
                if self.is_custom_collections_bundle() {
                    let n = self.get_root_folder().get_children().len();
                    return Some(BoundValue::Int(n as i64));
                }

                let n = Self::get_group_child_system_names(&self.name).len().max(1);
                return Some(BoundValue::Int(n as i64));
            }
            _ => {}
        }

        // Statistics
        let info = self.get_game_count_info();
        match name {
            "total" => {
                if info.total_games != info.visible_games {
                    return s(&info.total_text());
                }
                Some(BoundValue::Int(info.total_games as i64))
            }
            "played" => Some(BoundValue::Int(info.play_count)),
            "favorites" => Some(BoundValue::Int(info.favorite_count as i64)),
            "hidden" => Some(BoundValue::Int(info.hidden_count as i64)),
            "gamesPlayed" => Some(BoundValue::Int(info.games_played as i64)),
            "mostPlayed" => s(&info.most_played),
            "gameTime" => info.game_time_text().map(BoundValue::Str),
            "lastPlayedDate" => s(&info.last_played_text()),
            "lastPlayedDateTime" => s(info.last_played_date_time()),
            _ => None,
        }
    }

    /// Batocera's `preloadFileSystemCache` when the system gets the focus:
    /// with `UseFileCache`, its media folders are listed once on a
    /// background thread, so that media lookups need no `stat`.
    pub fn preload_media_listings(&self) {
        if !settings::get_bool("UseFileCache") || self.is_collection() {
            return;
        }

        for root in self.env_data.storage_roots() {
            file_system_util::preload_file_system_cache(root);
        }
    }

    /// MiSTerStation (game drives): [`Self::populate_folder`] of each of
    /// the system's folders ([`SystemEnvironmentData::roots`]), in
    /// Main_MiSTer's order, into one tree: a game whose path under its
    /// folder an earlier folder already has is left out (the copy Main's
    /// file browser would open is kept), and the sub-folders of the same
    /// name are one folder (its path is the first folder's). A folder that
    /// is gone (a drive pulled out since the list was made) is skipped.
    fn populate_roots(self: &Rc<Self>, root: &FileDataRef, max_depth: usize, rules: &ScanRules) {
        for dir in &self.env_data.roots {
            if !file_system_util::is_directory(dir) {
                continue;
            }
            self.populate_folder_from(root, dir, 0, max_depth, None, true, rules);
        }
    }

    /// MiSTerStation: the ROM set rules of the scan of a system whose core
    /// loads ROM sets (`<slot romsets="1">`, the Neo Geo); `None` for
    /// every other system. The core's home folder, whose `romsets.xml`
    /// serves the folders without their own, is Main's `HomeDir()`: the
    /// first of the system's folders, in Main's order, that exists.
    fn romset_scan(&self) -> Option<romsets::Scan> {
        self.env_data
            .mister
            .as_ref()
            .is_some_and(MisterSpec::lists_romsets)
            .then(|| romsets::Scan::new(self.env_data.storage_roots()))
    }

    /// MiSTerStation: how the system is listed when it is Main's Cores
    /// menu's (`<mister browse="main">`, see `mister::core_browser`).
    fn main_browse(&self) -> Option<&crate::app::mister::spec::MainBrowse> {
        self.env_data.mister.as_ref()?.browse.as_ref()
    }

    /// MiSTerStation (`browse="main"`): the scanned files and folders
    /// named as Main's Cores menu names them (a folder without its `_`,
    /// a core without its date, `names.txt` at Main's root), as default
    /// names the gamelist's entries replace. One read of `names.txt`.
    fn name_as_main(&self, root: &FileDataRef) {
        fn name(folder: &FileData, names: Option<&core_browser::Names>) {
            for child in folder.get_children().iter() {
                let path = child.get_path();
                let file = path.rsplit('/').next().unwrap_or(path);
                match child.get_type() {
                    FileType::Folder => {
                        child.set_default_name(core_browser::folder_name(file));
                        name(child, names);
                    }
                    FileType::Game => child.set_default_name(core_browser::file_name(file, names)),
                    FileType::Placeholder => {}
                }
            }
        }
        let main_root = core_browser::storage_root(&self.env_data.start_path);
        let names = core_browser::Names::load(std::path::Path::new(main_root));
        name(root, names.as_ref());
    }

    /// `populateFolder(folder, fileMap, depth, maxDepth)`: adds the games
    /// (files with one of the system's extensions, matched without case)
    /// and the folders containing games under `folder`, entering at most
    /// `max_depth` folder levels (0: unlimited). `is_link`: whether the
    /// folder is a symbolic link (`None`: not known yet).
    ///
    /// Batocera: the entry types come from the folder listing (no `stat`
    /// per entry), and media folders (`images`, `videos`, `manuals`,
    /// `media`, `downloaded_*`...), `artwork` and dot folders are never
    /// entered.
    fn populate_folder(
        self: &Rc<Self>,
        folder: &FileDataRef,
        depth: usize,
        max_depth: usize,
        is_link: Option<bool>,
        rules: &ScanRules,
    ) {
        let folder_path = folder.get_path().to_owned();
        self.populate_folder_from(
            folder,
            &folder_path,
            depth,
            max_depth,
            is_link,
            false,
            rules,
        );
    }

    /// [`Self::populate_folder`] of the folder `folder_path` into the node
    /// `folder` (MiSTerStation: another storage's folder of the same name
    /// when `merge`; then the games and folders `folder` already has by
    /// name are kept, see [`Self::populate_roots`]).
    ///
    /// MiSTerStation (Neo Geo ROM sets, `romsets`): a zip or a folder the
    /// catalogue names is a game titled by it (a hidden set is left out),
    /// a zip it does not name is not listed; a sub-folder holding a
    /// `romset.xml` that names it is one set: it is not populated and its
    /// title is returned, the caller making it a game.
    ///
    /// MiSTerStation (`browse="main"`): as Main's Cores menu, only the
    /// folders whose name starts with `_` are entered (at the top, not
    /// those another system lists) and the menu core is never listed.
    #[allow(clippy::too_many_arguments)]
    fn populate_folder_from(
        self: &Rc<Self>,
        folder: &FileDataRef,
        folder_path: &str,
        depth: usize,
        max_depth: usize,
        is_link: Option<bool>,
        merge: bool,
        rules: &ScanRules,
    ) -> Option<String> {
        if is_link.is_none() && !file_system_util::is_directory(folder_path) {
            log::warn!("Error - folder with path \"{folder_path}\" is not a directory!");
            return None;
        }

        //make sure that this isn't a symlink to a thing we already have
        if is_link.unwrap_or_else(|| file_system_util::is_symlink(folder_path)) {
            //if this symlink resolves to somewhere that's at the beginning of our path, it's gonna recurse
            // ES bug fixed: ES tests a plain string prefix, so a link to a
            // sibling folder whose name begins the link's name
            // ("<root>/sublink" -> "<root>/sub") was skipped as recursive;
            // the target must be the path itself or one of its folders
            let target = file_system_util::get_canonical_path(folder_path);
            let inside = folder_path
                .strip_prefix(target.as_str())
                .is_some_and(|rest| {
                    rest.is_empty() || rest.starts_with('/') || target.ends_with('/')
                });
            if inside {
                log::warn!("Skipping infinitely recursive symlink \"{folder_path}\"");
                return None;
            }
        }

        let show_hidden = self.get_bool_setting("ShowHiddenFiles");
        let preload_medias = settings::get_bool("PreloadMedias")
            && (!self.hidden.get() || settings::get_bool("HiddenSystemsShowGames"));

        let dir_content = file_system_util::get_directory_files(folder_path);
        let sets = rules
            .romsets
            .as_ref()
            .map(|scan| scan.folder(folder_path, &dir_content));
        let main_browse = self.main_browse();
        if depth > 0
            && let Some(title) = sets.as_ref().and_then(romsets::FolderSets::set_title)
        {
            return Some(title);
        }
        for file_info in &dir_content {
            let file_path = &file_info.path;
            // skip hidden files and folders
            if !show_hidden && file_info.hidden {
                continue;
            }

            // MiSTerStation: Main's Cores menu's rules
            if let Some(browse) = main_browse {
                let name = file_path.rsplit('/').next().unwrap_or(file_path);
                let listed = if file_info.directory {
                    core_browser::lists_folder(name) && !(depth == 0 && browse.skips(name))
                } else {
                    core_browser::lists_file(name)
                };
                if !listed {
                    continue;
                }
            }

            //this is a little complicated because we allow a list of extensions to be defined (delimited with a space)
            //we first get the extension of the file itself:
            let extension = file_data::path_extension(file_path);

            //fyi, folders *can* also match the extension and be added as games - this is mostly just to support higan
            //see issue #75: https://github.com/Aloshi/EmulationStation/issues/75

            // game drives: what an earlier storage has under this name
            let existing = if merge {
                folder
                    .get_children_by_filename()
                    .get(file_system_util::get_file_name(file_path).as_str())
                    .cloned()
            } else {
                None
            };

            // an archive or MGL another system lists (see
            // `assign_archive_owners`)
            if !self.archive_skip_roots.is_empty()
                && let Some(kind) = shared_files(&extension)
                && self.archive_skip_roots.iter().any(|(r, k)| {
                    *k == kind
                        && file_path
                            .strip_prefix(r.as_str())
                            .is_some_and(|rest| rest.starts_with('/'))
                })
            {
                continue;
            }

            let mut is_game = false;
            if let Some(existing) = &existing {
                // the earlier storage's game (or a folder of the same name
                // here and a game there) is kept; a folder is merged
                if file_info.directory
                    && existing.get_type() == FileType::Folder
                    && !self.env_data.is_valid_extension(&extension)
                    && (max_depth == 0 || depth < max_depth)
                {
                    self.populate_folder_from(
                        existing,
                        file_path,
                        depth + 1,
                        max_depth,
                        Some(file_info.symlink),
                        true,
                        rules,
                    );
                }
                continue;
            }
            let valid_extension = self.env_data.is_valid_extension(&extension);
            // MiSTerStation (Neo Geo ROM sets): a zip or a folder the
            // catalogue names
            if !valid_extension && let Some(sets) = &sets {
                let file_name = file_system_util::get_file_name(file_path);
                match sets.lookup(&file_name, file_info.directory) {
                    Some(romsets::SetMatch::Hidden) => continue,
                    Some(set) => {
                        let title = match set {
                            romsets::SetMatch::Titled(title) => Some(title),
                            _ => None,
                        };
                        self.add_romset(folder, file_path, file_info.symlink, title.as_deref());
                        continue;
                    }
                    None => {}
                }
            }
            // MiSTerStation (Degauss): a zip holding several games is a
            // folder of them (`mister::zip_library`)
            if !file_info.directory
                && self.add_zip_library(
                    folder,
                    file_path,
                    file_info.symlink,
                    valid_extension,
                    (depth, max_depth),
                    rules,
                )
            {
                continue;
            }
            if valid_extension {
                // MiSTerStation (Degauss): an arcade game at the top whose
                // ROM zips are missing (`mister::arcade_roms`)
                if depth == 0 && self.misses_arcade_roms(rules, file_path, &extension) {
                    continue;
                }
                let new_game =
                    FileData::new_unnamed(FileType::Game, file_path, &self.env_data, self);

                // preventing new arcade assets to be added
                if !new_game.is_arcade_asset() {
                    if !file_info.symlink {
                        new_game.set_listed();
                    }
                    folder.add_child(&new_game);
                    is_game = true;
                }
            }

            //add directories that also do not match an extension as folders
            if !is_game && file_info.directory {
                let file_name = file_system_util::get_file_name(file_path).to_lowercase();

                // Never look in "artwork", reserved for mame roms artwork
                if file_name == "artwork" {
                    continue;
                }

                if preload_medias {
                    // List the media folders, to build the listing cache
                    if file_name == "media" || file_name == "medias" {
                        file_system_util::warm_directory_cache(file_path);
                        for sub in file_system_util::get_directory_files(file_path) {
                            if sub.directory {
                                file_system_util::warm_directory_cache(&sub.path);
                            }
                        }
                        continue;
                    }

                    if file_name == "manuals"
                        || file_name == "images"
                        || file_name == "videos"
                        || file_name.starts_with("downloaded_")
                    {
                        file_system_util::warm_directory_cache(file_path);
                        continue;
                    }
                }

                // Don't loose time looking in downloaded_images, downloaded_videos & media folders
                if file_name.starts_with('.')
                    || EXCLUDED_FOLDERS.contains(&file_name.as_str())
                    || file_name.starts_with("downloaded_")
                {
                    continue;
                }

                // Index subfolder depth limit (maxDepth = 2 -> roms/<system>/<game>/<subfolder>/ is scanned, nothing deeper)
                if max_depth > 0 && depth >= max_depth {
                    continue;
                }

                let new_folder =
                    FileData::new_unnamed(FileType::Folder, file_path, &self.env_data, self);
                if !file_info.symlink {
                    new_folder.set_listed();
                }
                let set_title = self.populate_folder_from(
                    &new_folder,
                    file_path,
                    depth + 1,
                    max_depth,
                    Some(file_info.symlink),
                    merge,
                    rules,
                );

                // MiSTerStation: a ROM set folder (its own romset.xml)
                if let Some(title) = set_title {
                    new_folder.destroy();
                    self.add_romset(folder, file_path, file_info.symlink, Some(&title));
                    continue;
                }

                //ignore folders that do not contain games
                if new_folder.get_children_by_filename().is_empty() {
                    new_folder.destroy();
                } else {
                    folder.add_child(&new_folder);
                }
            }
        }
        None
    }

    /// MiSTerStation (Neo Geo ROM sets): adds the set `path` (a zip or a
    /// folder) to `folder` as a game, named `title` unless its gamelist
    /// entry names it (ES's name, from MAME names, without a title); a
    /// BIOS or device set is left out as ES leaves out its zip
    /// (`isArcadeAsset`).
    fn add_romset(
        self: &Rc<Self>,
        folder: &FileDataRef,
        path: &str,
        symlink: bool,
        title: Option<&str>,
    ) {
        let game = FileData::new_unnamed(FileType::Game, path, &self.env_data, self);
        if game.is_arcade_asset() {
            return;
        }
        if let Some(title) = title {
            game.set_default_name(title);
        }
        if !symlink {
            game.set_listed();
        }
        folder.add_child(&game);
    }

    /// `indexAllGameFilters(folder)` (a group system's children; a game
    /// system defers it: `FileFilterIndex::defer_indexing`).
    fn index_all_game_filters(&self, folder: &FileData) {
        let children = folder.get_children();

        for it in children.iter() {
            match it.get_type() {
                FileType::Game => self.filter_index.borrow_mut().add_to_index(it),
                FileType::Folder => self.index_all_game_filters(it),
                other => log::info!("Unknown type: {}", other as u32),
            }
        }
    }

    /// `loadSystem(system)`: creates the system of one `<system>` element;
    /// `None` when it is invalid or has no games.
    fn load_system(system: &SystemNode) -> Option<SystemDataRef> {
        Self::load_system_node(system, true)
    }

    /// Batocera's `loadSystem(systemName, fullMode = false)`: the system
    /// named `name` (without case) in `es_systems.cfg`, with the
    /// `es_systems_*.cfg` overlays applied as at start-up, created outside
    /// the system list (folder scanned, gamelist read, no theme), for the
    /// web API's `/addgames`. The caller destroys it.
    ///
    /// Unlike Batocera, a system without a path or an extension is not
    /// loaded (Batocera scans the working folder):
    /// [`LoadSystemError::NoPathOrExtension`].
    pub fn load_system_named(name: &str) -> Result<SystemDataRef, LoadSystemError> {
        let systems = Self::declared_systems().ok_or(LoadSystemError::NotFound)?;
        let system = systems
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
            .ok_or(LoadSystemError::NotFound)?;
        Self::load_declared(system)
    }

    /// The systems of `es_systems.cfg` for the RomM integration, the ones
    /// without a game included (they are not in the system list). Reads
    /// the file: for a worker thread.
    pub(crate) fn known_systems() -> Vec<crate::app::romm::platforms::System> {
        Self::declared_systems().map_or_else(Vec::new, |nodes| romm_systems(&nodes))
    }

    /// The systems the next start would load, as `es_systems.cfg` and its
    /// overlays declare them, none being loaded; `None` when the file is
    /// missing or cannot be read.
    pub(crate) fn declared_systems() -> Option<Vec<SystemNode>> {
        let es_path = Self::get_config_path(false);
        // MiSTer: the systems catalogue installed from UPDATES, as the
        // systems were loaded
        #[cfg(any(feature = "mister-system", test))]
        let path = crate::app::mister::catalogue::choose(
            std::path::Path::new(&crate::core::paths::user_es()),
            &es_path,
            crate::app::update_check::PROGRAM_VERSION,
            false,
        )
        .path;
        #[cfg(not(any(feature = "mister-system", test)))]
        let path = es_path.clone();
        // (no `exists` first: a missing file fails to load the same way)
        let mut doc = XmlDocument::new();
        if !doc.load_file(&path).ok() && (path == es_path || !doc.load_file(&es_path).ok()) {
            return None;
        }
        let mut systems: Vec<SystemNode> = doc
            .child("systemList")?
            .children_named("system")
            .map(SystemNode::from_xml)
            .collect();
        drop(doc);
        load_additional_config(&mut systems, &path);
        assign_game_drive_roots(&mut systems, false);
        assign_archive_owners(&mut systems);
        assign_main_browsers(&mut systems);
        Some(systems)
    }

    /// [`Self::load_system_named`] for one of [`Self::declared_systems`].
    pub(crate) fn load_declared(system: &SystemNode) -> Result<SystemDataRef, LoadSystemError> {
        if system.path.is_empty() || read_list(&system.extension).is_empty() {
            return Err(LoadSystemError::NoPathOrExtension(system.name.clone()));
        }
        Self::load_system_node(system, false).ok_or(LoadSystemError::NotFound)
    }

    /// `loadSystem(system, fullMode)`: `full_mode` off (a system loaded
    /// outside the list, see [`SystemData::load_system_named`]) skips the
    /// validation, the theme and the empty-system check.
    fn load_system_node(system: &SystemNode, full_mode: bool) -> Option<SystemDataRef> {
        let name = &system.name;
        let fullname = &system.fullname;
        let (env_data, theme_folder, extra) = system_parts(system, full_mode)?;
        let new_sys = SystemData::create(
            name,
            fullname,
            env_data,
            &theme_folder,
            if full_mode {
                SystemKind::Game
            } else {
                SystemKind::Partial
            },
            extra,
        );
        if !full_mode {
            return Some(new_sys);
        }

        if !load_empty_systems() && new_sys.get_root_folder().get_children().is_empty() {
            log::warn!("System \"{name}\" has no games! Ignoring it.");
            new_sys.destroy();

            return None;
        }

        if new_sys.is_game_system() && !system.metadata.manufacturer.is_empty() {
            IS_MANUFACTURER_SUPPORTED.store(true, Ordering::Relaxed);
        }

        Some(new_sys)
    }

    /// `loadConfig(window)`: creates the systems of `es_systems.cfg`
    /// (writing an example file when there is none), then the collection
    /// systems. `window`: whether to render the loading screen. Returns
    /// true if no errors were encountered.
    ///
    /// Batocera: the `es_systems_*.cfg` overlays of `~/.emulationstation`
    /// are applied, then the group systems are created; the theme files
    /// are parsed once for all systems (`FileCacheScope`).
    pub fn load_config(window: bool) -> bool {
        Self::delete_systems();

        // every system's theme parses the shared theme files once
        let _theme_files = FileCacheScope::new();

        let es_path = Self::get_config_path(false);
        // MiSTer: the systems catalogue installed from UPDATES, when it is
        // usable and newer (one `stat` when there is none)
        #[cfg(any(feature = "mister-system", test))]
        let path = crate::app::mister::catalogue::config_path(&es_path);
        #[cfg(not(any(feature = "mister-system", test)))]
        let path = es_path.clone();

        log::info!("Loading system config file {path}...");

        if !file_system_util::exists(&path) {
            log::error!("es_systems.cfg file does not exist!");
            Self::write_example_config(&Self::get_config_path(true));
            return false;
        }

        let systems = read_config(&path).or_else(|| {
            // an installed catalogue that cannot be parsed never stops the
            // start: ES's file instead
            if path == es_path || !file_system_util::exists(&es_path) {
                return None;
            }
            #[cfg(any(feature = "mister-system", test))]
            crate::app::mister::catalogue::loaded_fallback(&path, &es_path);
            read_config(&es_path)
        });
        let Some(mut systems) = systems else {
            return false;
        };

        load_additional_config(&mut systems, &path);
        assign_game_drive_roots(&mut systems, true);
        assign_archive_owners(&mut systems);
        assign_main_browsers(&mut systems);
        crate::app::romm::library::prepare(|| romm_systems(&systems));

        // Batocera's loadEsFeaturesFile: es_features.cfg is read again, on
        // its first use
        custom_features::invalidate();

        if hardware_concurrency() > 1 && settings::get_bool("ThreadedLoading") {
            let system_count = systems.len();
            let current_system = system_count;
            let loader = ThreadedLoader::start(
                systems.clone(),
                ThreadPool::with_threads_by_core(LOADER_THREADS_BY_CORE),
            );

            // ES queues this first on its pool; collection systems are
            // Rc-based here, so it runs on this thread while the workers
            // load the systems.
            collection_system_manager::load_collection_systems(true);

            loader.finish(window);

            if window {
                let (text, percent) = collections_step(current_system, system_count);
                window::render_loading_screen(&text, percent, 255);
            }

            // MiSTerStation: Main's favorites (`mister::favorites`)
            crate::app::mister::favorites::apply_main_favorites(&system_vector());
            Self::create_grouped_systems(&systems);

            collection_system_manager::update_systems_list();
        } else {
            let system_count = systems.len();
            let current_system = load_systems_sequentially(&systems, window);

            if window {
                let (text, percent) = collections_step(current_system, system_count);
                window::render_loading_screen(&text, percent, 255);
            }

            // MiSTerStation: Main's favorites (`mister::favorites`)
            crate::app::mister::favorites::apply_main_favorites(&system_vector());
            Self::create_grouped_systems(&systems);

            collection_system_manager::load_collection_systems(false);
        }

        // MiSTerStation: the systems scanned for want of a valid index are
        // indexed in the background
        library_index::after_load(&systems);
        crate::app::romm::library::loaded();

        true
    }

    /// `createGroupedSystems()`: the systems sharing a `<group>` become
    /// folders of a group system (the system of that name if loaded, else
    /// a new one with the metadata of its `es_systems.cfg` entry or of its
    /// first child). `<group>.ungroup` / `<system>.ungroup` keep a system
    /// out; with `HideUniqueGroups`, a group of one system that has no
    /// system of its own is not created. A hidden group system shows its
    /// systems ungrouped.
    ///
    /// The child systems' root folders are the group's folders (Batocera
    /// copies them into new folders sharing the games): their games keep
    /// their system.
    ///
    /// Lean: the group's `es_systems.cfg` entry is taken from the parsed
    /// `nodes` (Batocera parses the file again for each group).
    fn create_grouped_systems(nodes: &[SystemNode]) {
        let hidden = hidden_systems();

        // group name -> child systems, in system order (Batocera's std::map
        // sorts the groups by name)
        let mut map: BTreeMap<String, Vec<SystemDataRef>> = BTreeMap::new();

        for sys in system_vector() {
            let group = sys.group.borrow().clone();
            if sys.is_collection() || group.is_empty() {
                continue;
            }

            if settings::get_bool_or(&format!("{group}.ungroup"), false)
                || settings::get_bool_or(&format!("{}.ungroup", sys.name), false)
            {
                continue;
            }

            if sys.name == group {
                sys.group.borrow_mut().clear();
                continue;
            } else if hidden.contains(&sys.name) {
                continue;
            }

            map.entry(group).or_default().push(sys);
        }

        for (group_name, children) in map {
            let existing = system_vector().into_iter().find(|s| s.name == group_name);

            // Don't group if system count is only 1
            if children.len() == 1 && settings::get_bool("HideUniqueGroups") && existing.is_none() {
                children[0].auto_ungroup.set(true);
                continue;
            }

            let existing_system = existing.is_some();
            let system = match existing {
                Some(system) => {
                    system.is_group_system.set(true);
                    system
                }
                None => {
                    let mut full_name = group_name.clone();
                    let mut theme_folder = group_name.clone();
                    let mut metadata = SystemMetadata::default();

                    // Check if the system is described in es_systems but empty, to import metadata
                    if let Some(source) = nodes
                        .iter()
                        .find(|n| n.name.eq_ignore_ascii_case(&group_name))
                    {
                        full_name = source.fullname.clone();
                        theme_folder = source.theme.clone().unwrap_or_else(|| source.name.clone());
                        metadata = source.metadata.clone();
                    } else if let Some(first) = children.first() {
                        metadata.manufacturer = first.metadata.manufacturer.clone();
                        metadata.release_year = first.metadata.release_year;
                        metadata.hardware_type = first.metadata.hardware_type.clone();
                    }

                    SystemData::create(
                        &group_name,
                        &full_name,
                        Rc::new(SystemEnvironmentData::default()),
                        &theme_folder,
                        SystemKind::Group,
                        SystemExtra {
                            metadata,
                            ..SystemExtra::default()
                        },
                    )
                }
            };

            if hidden.contains(&system.name) {
                system.hidden.set(true);

                if !existing_system {
                    with_system_vector(|v| v.push(system.clone()));
                }

                for child_system in &children {
                    child_system.group.borrow_mut().clear();
                }

                continue;
            }

            let root = system.get_root_folder().clone();

            for child_system in &children {
                let child_root = child_system.get_root_folder();
                if child_root.get_children().is_empty() {
                    continue;
                }

                let mut md = child_root.metadata.borrow_mut();
                if md.get("desc").is_empty() {
                    // the first two games
                    let games = child_root.get_files_recursive(FileType::Game.mask(), true);
                    let mut games_list = String::new();
                    for game in games.iter().take(2) {
                        games_list += "\n";
                        games_list += &format!("- {}", game.get_name());
                    }

                    let games_counter = child_system.get_game_count_info().total_games;
                    let desc = if games_counter == 1 {
                        format!("This collection contains {games_counter} game: {games_list}")
                    } else {
                        format!(
                            "This collection contains {games_counter} games, including: {games_list}"
                        )
                    };
                    md.set("desc", desc);
                }

                if md.get("image").is_empty() {
                    let theme = child_system.get_theme();
                    if let Some(logo) = theme
                        .get_element("system", "logo", "image")
                        .filter(|e| e.has("path"))
                    {
                        let path = logo.get_string("path").to_owned();
                        md.set("image", path.clone());
                        md.set("thumbnail", path);
                    }
                }
                md.reset_changed_flag();
                drop(md);

                root.add_child(child_root);
                system.index_all_game_filters(child_root);
            }

            if !root.get_children().is_empty() && !existing_system {
                system.load_theme();
                with_system_vector(|v| v.push(system.clone()));
            }
        }
    }

    /// `writeExampleConfig(path)`.
    pub fn write_example_config(path: &str) {
        // ES writes through an std::ofstream and ignores failures
        // (ES bug fixed: in place; replaced atomically here)
        let _ = file_system_util::write_file_atomic(path, EXAMPLE_CONFIG.as_bytes());

        log::error!("Example config written!  Go read it at \"{path}\"!");
    }

    /// `deleteSystems()`.
    pub fn delete_systems() {
        let systems = with_system_vector(std::mem::take);
        for system in &systems {
            system.destroy();
        }
        // ES bug fixed: the systems still to draw by `getRandomSystem`
        // were kept (dangling pointers in ES): after a reload the random
        // system was a destroyed one, until the round was over
        SYSTEM_VECTOR_SHUFFLED.with(|v| v.borrow_mut().clear());
        IS_MANUFACTURER_SUPPORTED.store(false, Ordering::Relaxed);
    }

    /// `getConfigPath(forWrite)`: Batocera's
    /// `~/.emulationstation/es_systems_custom.cfg` when it exists (not for
    /// writing), else `~/.emulationstation/es_systems.cfg`, or
    /// `/etc/emulationstation/es_systems.cfg` when that does not exist and
    /// `for_write` is false.
    ///
    /// On a Batocera installation (Batocera's order): the configuration
    /// folder's `es_systems_custom.cfg`, then its `es_systems.cfg`, then
    /// `/usr/share/emulationstation/es_systems.cfg` (Batocera's systems),
    /// then RetroPie's `/etc` one.
    pub fn get_config_path(for_write: bool) -> String {
        let user_es = crate::core::paths::user_es();
        if !for_write {
            let custom_path = user_es.clone() + "/es_systems_custom.cfg";
            if file_system_util::exists(&custom_path) {
                return custom_path;
            }
        }

        let path = user_es + "/es_systems.cfg";
        if for_write || file_system_util::exists(&path) {
            return path;
        }

        if crate::core::installation::is_batocera() {
            let path = crate::core::paths::get().emulation_station.clone() + "/es_systems.cfg";
            if file_system_util::exists(&path) {
                return path;
            }
        }

        "/etc/emulationstation/es_systems.cfg".to_owned()
    }

    /// `isVisible()`: ES's rule (games displayed, or a collection in the
    /// Full UI mode, or favorites), with Batocera's: a hidden system or a
    /// system shown inside its group is not visible, an empty one is with
    /// `LoadEmptySystems`.
    ///
    /// Not in ES (`personal_home`, Degauss, off by default): nor is a
    /// system the user's organisation of the system view hides.
    pub fn is_visible(&self) -> bool {
        if self.hidden_on_home.get() {
            return false;
        }

        if !self.is_collection_system {
            if self.is_group_child_system() || self.hidden.get() {
                return false;
            }

            if load_empty_systems() {
                return true;
            }
        }

        self.get_displayed_game_count() > 0
            || (ui_mode_controller::is_ui_mode_full() && self.is_collection_system)
            || (self.is_collection_system && self.name == "favorites")
            || (self.is_personal_home.get()
                && self
                    .root_folder_opt()
                    .is_some_and(|root| !root.get_children().is_empty()))
    }

    /// Whether this is a personal folder (`personal_home`): its list keeps
    /// the user's order and folders.
    pub fn is_personal_home(&self) -> bool {
        self.is_personal_home.get()
    }

    /// Makes this collection a personal folder.
    pub fn set_personal_home(&self) {
        self.is_personal_home.set(true);
    }

    /// Hides this system in the system view only (`personal_home`).
    pub fn set_hidden_on_home(&self, hidden: bool) {
        self.hidden_on_home.set(hidden);
    }

    /// Index of this system in `sSystemVector` (`getIterator()`).
    fn get_iterator(&self, systems: &[SystemDataRef]) -> Option<usize> {
        systems
            .iter()
            .position(|s| std::ptr::eq(Rc::as_ptr(s), self))
    }

    /// `getNext()`: the next visible system, wrapping around.
    pub fn get_next(&self) -> SystemDataRef {
        let systems = system_vector();
        // ES bug fixed: a system missing from the vector starts from end()
        // (undefined behavior in ES); here it wraps to the first one.
        let start = self.get_iterator(&systems);
        let mut it = start.unwrap_or(systems.len().wrapping_sub(1));

        // ES bug fixed: with no visible system (kid mode without kid
        // games, favorites disabled) ES loops forever; here the search
        // stops after one round and stays on this system
        for _ in 0..systems.len() {
            it = it.wrapping_add(1);
            if it >= systems.len() {
                it = 0;
            }
            if systems[it].is_visible() {
                // as we are starting in a valid gamelistview, this will always succeed, even if we have to come full circle.
                return systems[it].clone();
            }
        }
        systems[start.unwrap_or(0)].clone()
    }

    /// `getPrev()`: the previous visible system, wrapping around.
    pub fn get_prev(&self) -> SystemDataRef {
        let systems = system_vector();
        let start = self.get_iterator(&systems);
        let mut it = start.unwrap_or(0);

        // ES bug fixed: one round at most (see `get_next`)
        for _ in 0..systems.len() {
            if it == 0 {
                it = systems.len() - 1;
            } else {
                it -= 1;
            }
            if systems[it].is_visible() {
                // as we are starting in a valid gamelistview, this will always succeed, even if we have to come full circle.
                return systems[it].clone();
            }
        }
        systems[start.unwrap_or(0)].clone()
    }

    /// `getGamelistPath(forWrite)` (Batocera's order): `<start
    /// path>/gamelist.xml` if it exists, else
    /// `~/.emulationstation/gamelists/<name>/gamelist.xml` if it exists;
    /// otherwise a new gamelist is written next to the ROMs (ES: in the
    /// home folder), and ES's `/etc` one is read.
    pub fn get_gamelist_path(&self, for_write: bool) -> String {
        let file_path = self.get_root_folder().get_path().to_owned() + "/gamelist.xml";
        if file_system_util::exists(&file_path) {
            return file_path;
        }

        let local_path =
            crate::core::paths::user_es() + "/gamelists/" + &self.name + "/gamelist.xml";
        if file_system_util::exists(&local_path) {
            return local_path;
        }

        if for_write {
            // MiSTerStation (`browse="main"`): never written into Main's
            // folders (the card's root, `_@Favorites`), but in ES's own
            // place (RetroPie ES's `getGamelistPath(true)`)
            let path = if self.main_browse().is_some() {
                local_path
            } else {
                file_path
            };
            // make sure the directory exists if we're going to write to it, or crashes will happen
            file_system_util::create_directory(&file_system_util::get_parent(&path));
            return path;
        }

        // ES: RetroPie's system-wide gamelists
        "/etc/emulationstation/gamelists/".to_owned() + &self.name + "/gamelist.xml"
    }

    /// `hasGamelist()`.
    #[cfg(test)]
    pub fn has_gamelist(&self) -> bool {
        file_system_util::exists(&self.get_gamelist_path(false))
    }

    /// `getThemePath()`.
    pub fn get_theme_path(&self) -> String {
        // where we check for themes, in order:
        // 1. [SYSTEM_PATH]/theme.xml
        // 2. system theme from currently selected theme set [CURRENT_THEME_PATH]/[SYSTEM]/theme.xml
        // 3. default system theme from currently selected theme set [CURRENT_THEME_PATH]/theme.xml

        // first, check game folder (Batocera: a group system has none)
        if !self.env_data.start_path.is_empty() || self.is_collection_system {
            let local_theme_path = self.get_root_folder().get_path().to_owned() + "/theme.xml";
            if file_system_util::exists(&local_theme_path) {
                return local_theme_path;
            }
        }

        // not in game folder, try system theme in theme sets
        let local_theme_path = ThemeData::get_theme_from_current_set(&self.theme_folder);

        if file_system_util::exists(&local_theme_path) {
            return local_theme_path;
        }

        // not system theme, try default system theme in theme set
        file_system_util::get_parent(&file_system_util::get_parent(&local_theme_path))
            + "/theme.xml"
    }

    /// Not in ES: the theme folder MiSTerStation's own systems
    /// (`user_logos::shipped`) borrow when the theme set has nothing for
    /// them: no folder of theirs and no default theme. `None` for every
    /// other system, which stays without a theme as in ES.
    fn borrowed_theme_folder(&self) -> Option<&'static str> {
        crate::app::user_logos::shipped(self.get_name())?;
        BORROWED_THEMES.into_iter().find(|folder| {
            let path = ThemeData::get_theme_from_current_set(folder);
            !path.is_empty() && file_system_util::exists(&path)
        })
    }

    /// Whether the theme shown is another system's: its logo is not this
    /// system's.
    pub fn borrows_theme(&self) -> bool {
        self.borrows_theme.get()
    }

    /// `getGameCount()`.
    pub fn get_game_count(&self) -> u32 {
        self.get_root_folder()
            .get_files_recursive(FileType::Game.mask(), false)
            .len() as u32
    }

    /// `getRandomSystem()`: the systems are drawn in a shuffled order,
    /// each once per round (game systems only).
    pub fn get_random_system() -> Option<SystemDataRef> {
        if SYSTEM_VECTOR.with(|v| v.borrow().is_empty()) {
            return None;
        }

        let empty = SYSTEM_VECTOR_SHUFFLED.with(|v| v.borrow().is_empty());
        if empty {
            // Batocera bug fix kept: only systems shown in the system view
            // (not hidden, not inside a group)
            let mut shuffled: Vec<_> = system_vector()
                .into_iter()
                .filter(|sd| sd.is_game_system() && !sd.hidden.get() && !sd.is_group_child_system())
                .collect();
            if shuffled.is_empty() {
                return None;
            }

            with_urng(|rng| shuffled.shuffle(rng));
            SYSTEM_VECTOR_SHUFFLED.with(|v| *v.borrow_mut() = shuffled);
        }

        SYSTEM_VECTOR_SHUFFLED.with(|v| v.borrow_mut().pop())
    }

    /// `setShuffledCacheDirty()`.
    pub fn set_shuffled_cache_dirty(&self) {
        self.games_shuffled.borrow_mut().clear();
    }

    /// `getRandomGame()`: the displayed games are drawn in a shuffled
    /// order, each once per round.
    pub fn get_random_game(&self) -> Option<FileDataRef> {
        let mut games_shuffled = self.games_shuffled.borrow_mut();
        if games_shuffled.is_empty() {
            *games_shuffled = self
                .get_root_folder()
                .get_files_recursive(FileType::Game.mask(), true);
            if games_shuffled.is_empty() {
                return None;
            }
            with_urng(|rng| games_shuffled.shuffle(rng));
        }
        games_shuffled.pop()
    }

    /// `getDisplayedGameCount()`.
    pub fn get_displayed_game_count(&self) -> u32 {
        self.get_root_folder()
            .get_files_recursive(FileType::Game.mask(), true)
            .len() as u32
    }

    /// `loadTheme()`: load or re-load the theme.
    ///
    /// A RetroPie theme gets ES's three system variables only. A Batocera
    /// theme also gets Batocera's (see [`Self::add_batocera_theme_variables`]).
    /// With the `auto` dialect the dialect is only known once the theme is
    /// parsed: a theme file found to be a Batocera theme is parsed again,
    /// with Batocera's variables (see [`ThemeData::load_system_file`],
    /// which remembers the file, so the other systems sharing it are parsed
    /// once).
    pub fn load_theme(&self) {
        *self.theme.borrow_mut() = Rc::new(ThemeData::new());

        self.borrows_theme.set(false);

        let mut path = self.get_theme_path();
        let mut theme_folder = self.get_theme_folder();

        if !file_system_util::exists(&path) {
            let Some(folder) = self.borrowed_theme_folder() else {
                // no theme available for this platform
                return;
            };
            path = ThemeData::get_theme_from_current_set(folder);
            // (themes name their pictures after `${system.theme}`)
            theme_folder = folder;
            self.borrows_theme.set(true);
        }

        // build map with system variables for theme to use,
        let mut sys_data = BTreeMap::new();
        sys_data.insert("system.name".to_owned(), self.get_name().to_owned());
        sys_data.insert("system.theme".to_owned(), theme_folder.to_owned());
        sys_data.insert(
            "system.fullName".to_owned(),
            self.get_full_name().to_owned(),
        );

        // Bug fixed: with `auto`, a theme found to be a Batocera theme was
        // parsed a second time without Batocera's variables (its `if`
        // conditions on them logged errors) before the third parse with
        // them.
        let mut theme = ThemeData::new();
        let result = theme.load_system_file(
            &sys_data,
            &|map| self.add_batocera_theme_variables(map),
            &path,
        );

        match result {
            Ok(()) => {
                if self.borrows_theme() {
                    theme.rename_borrowed(theme_folder, self.get_full_name());
                }
                *self.theme.borrow_mut() = Rc::new(theme);
            }
            Err(e) => {
                log::error!("{}", e.what());
                // reset to empty
                *self.theme.borrow_mut() = Rc::new(ThemeData::new());
            }
        }
    }

    /// The system variables Batocera's `loadTheme` adds for Batocera themes
    /// (`global.help`, `global.clock`, `global.architecture`, `screen.*`
    /// and `lang` are built into the dialect).
    ///
    /// `system.manufacturer`, `releaseYear` and `hardwareType` fall back to
    /// the bundled system data when `es_systems.cfg` has none.
    fn add_batocera_theme_variables(&self, sys_data: &mut BTreeMap<String, String>) {
        let mut set = |k: &str, v: String| {
            sys_data.insert(k.to_owned(), v);
        };

        // Global variables
        let cheevos = system_conf::get_bool("global.retroachievements", false);
        let netplay = system_conf::get_bool("global.netplay", false);
        let cheevos_user = if cheevos {
            system_conf::get("global.retroachievements.username")
        } else {
            String::new()
        };
        set("global.cheevos", bool_text(cheevos).to_owned());
        set("global.cheevos.username", cheevos_user.clone());
        set("global.netplay", bool_text(netplay).to_owned());
        set(
            "global.netplay.username",
            if netplay {
                system_conf::get("global.netplay.nickname")
            } else {
                String::new()
            },
        );

        // Retrocompatibility
        set("cheevos.username", cheevos_user);

        // System variables
        set(
            "system.cheevos",
            bool_text(cheevos && (self.is_cheevos_supported() || self.is_collection())).to_owned(),
        );
        set(
            "system.netplay",
            bool_text(netplay && self.is_netplay_supported()).to_owned(),
        );
        set(
            "system.savestates",
            bool_text(self.is_current_feature_supported(custom_features::Flags::AUTOSAVE))
                .to_owned(),
        );

        let metadata = self.get_system_metadata_or_default();
        let sort_systems = settings::get_string("SortSystems");
        set(
            "system.sortedBy",
            if sort_systems == "hardware" || sort_systems == "hardware-year" {
                string_util::proper(&metadata.hardware_type)
            } else {
                metadata.manufacturer.clone()
            },
        );

        let mut show_system_name = (!self.is_game_system() || self.is_collection())
            && settings::get_bool("CollectionShowSystemInfo");
        if show_system_name && !self.is_game_system() && self.get_folder_view_mode() != "never" {
            show_system_name = false;
        }
        set(
            "system.showSystemName",
            bool_text(show_system_name).to_owned(),
        );

        if metadata.release_year > 0 {
            set(
                "system.releaseYearOrNull",
                metadata.release_year.to_string(),
            );
            set("system.releaseYear", metadata.release_year.to_string());
        } else {
            set("system.releaseYear", "Unknown".to_owned());
        }

        set("system.manufacturer", metadata.manufacturer.clone());
        set(
            "system.hardwareType",
            or_system(metadata.hardware_type.clone()),
        );

        // the other properties of the system, unless set above
        for property in [
            "name",
            "fullName",
            "theme",
            "command",
            "group",
            "collection",
            "showManual",
            "showSaveStates",
            "showCheevos",
            "showFlags",
            "showFavorites",
            "showGun",
            "showWheel",
            "showTrackball",
            "showSpinner",
            "showParentFolder",
            "hasKeyboardMapping",
            "isCheevosSupported",
            "isNetplaySupported",
            "hasfilter",
            "filter",
        ] {
            let key = format!("system.{property}");
            if sys_data.contains_key(&key) {
                continue;
            }
            let value = match self.get_property(property) {
                Some(BoundValue::Str(s) | BoundValue::Path(s)) => s,
                Some(BoundValue::Bool(b)) => bool_text(b).to_owned(),
                Some(BoundValue::Int(i)) => i.to_string(),
                Some(BoundValue::Float(f)) => f.to_string(),
                None => String::new(),
            };
            sys_data.insert(key, value);
        }
    }

    /// `writeMetaData()`: save changed game data back to xml.
    pub(crate) fn write_meta_data(&self) {
        // a group system's games belong to its systems (Batocera)
        if settings::get_bool("IgnoreGamelist")
            || self.is_collection_system
            || self.is_group_system.get() && self.env_data.start_path.is_empty()
        {
            return;
        }

        //save changed game data back to xml
        update_gamelist(self);
    }

    /// `onMetaDataSavePoint()`: saves the gamelist when
    /// `SaveGamelistsMode` is "always".
    pub fn on_meta_data_save_point(&self) {
        if settings::get_string("SaveGamelistsMode") != "always" {
            return;
        }

        self.write_meta_data();
    }
}

/// `readList(str, delims = " \t\r\n,")`.
fn read_list(str: &str) -> Vec<String> {
    const DELIMS: &[u8] = b" \t\r\n,";
    let b = str.as_bytes();
    let find_first_not_of =
        |from: Option<usize>| from.and_then(|f| (f..b.len()).find(|&i| !DELIMS.contains(&b[i])));
    let find_first_of =
        |from: Option<usize>| from.and_then(|f| (f..b.len()).find(|&i| DELIMS.contains(&b[i])));

    let mut ret = Vec::new();

    let mut prev_off = find_first_not_of(Some(0));
    let mut off = find_first_of(prev_off);
    while off.is_some() || prev_off.is_some() {
        // the delimiters are ASCII: slicing keeps UTF-8 valid
        let start = prev_off.unwrap_or(b.len());
        let end = off.unwrap_or(b.len());
        ret.push(str[start..end].to_owned());

        prev_off = find_first_not_of(off);
        off = find_first_of(prev_off);
    }

    ret
}

/// The first part of `loadSystem(system, fullMode)`: the system's
/// environment (extensions, platforms, start path), theme folder and
/// Batocera's additions; `None` (logged) for an invalid entry in
/// `full_mode`.
fn system_parts(
    system: &SystemNode,
    full_mode: bool,
) -> Option<(Rc<SystemEnvironmentData>, String, SystemExtra)> {
    let name = &system.name;
    let mut path = system.path.clone();
    let _default_core = &system.default_core;

    let list = read_list(&system.extension);
    let mut extensions: Vec<String> = Vec::new();

    for extension in list {
        if !extensions.contains(&extension) {
            extensions.push(extension);
        }
    }

    let cmd = &system.command;

    // platform id list
    let platform_list = &system.platform;
    let platform_strs = read_list(platform_list);
    let mut platform_ids = Vec::new();
    for str in &platform_strs {
        // Batocera: names are matched lower-cased
        let platform_id = platform_id::get_platform_id_ignore_case(str);

        if platform_id == PlatformId::PlatformIgnore {
            // when platform is ignore, do not allow other platforms
            platform_ids.clear();
            // Batocera: the "imageviewer" system is the image viewer
            platform_ids.push(if name == "imageviewer" {
                PlatformId::Imageviewer
            } else {
                platform_id
            });
            break;
        }

        // if there appears to be an actual platform ID supplied but it didn't match the list, warn
        if !str.is_empty() && platform_id == PlatformId::PlatformUnknown {
            log::warn!(
                "  Unknown platform for system \"{name}\" (platform \"{str}\" from list \"{platform_list}\")"
            );
        } else if platform_id != PlatformId::PlatformUnknown {
            platform_ids.push(platform_id);
        }
    }

    // theme folder
    let theme_folder = system.theme.as_deref().unwrap_or(name).to_owned();

    //validate
    if full_mode && (name.is_empty() || path.is_empty() || extensions.is_empty() || cmd.is_empty())
    {
        log::error!("System \"{name}\" is missing name, path, extension, or command!");
        return None;
    }

    path = expand_start_path(&path);

    //create the system runtime environment data
    let env_data = Rc::new(SystemEnvironmentData {
        start_path: path,
        search_extensions: extensions,
        launch_command: cmd.clone(),
        platform_ids,
        mister: system.mister.clone(),
        roots: system.roots.clone(),
    });

    let extra = SystemExtra {
        metadata: system.metadata.clone(),
        emulators: system.emulators.clone(),
        group: system.group.clone(),
        archive_skip_roots: system.archive_skip_roots.clone(),
        // MiSTerStation: the systems of the list may come from the
        // library index
        use_index: full_mode,
    };
    Some((env_data, theme_folder, extra))
}

/// `nodes` for the RomM integration: the systems games can be added to.
fn romm_systems(nodes: &[SystemNode]) -> Vec<crate::app::romm::platforms::System> {
    nodes
        .iter()
        // (Main's own menus and lists are not folders of games)
        .filter(|n| n.mister.as_ref().is_none_or(|m| m.browse.is_none()))
        .map(|n| {
            let start = expand_start_path(&n.path);
            crate::app::romm::platforms::System {
                name: n.name.clone(),
                path: crate::app::romm::library::download_folder(&start, &n.roots).to_owned(),
                extensions: read_list(&n.extension),
            }
        })
        .filter(|s| !s.path.is_empty() && !s.extensions.is_empty())
        .collect()
}

/// What `loadSystem` reads from a `<system>` element (read on the main
/// thread, so that threaded loading only moves owned data).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SystemNode {
    name: String,
    fullname: String,
    path: String,
    default_core: String,
    extension: String,
    command: String,
    platform: String,
    /// `<theme>` text; `None` when empty (`as_string(name)` then gives the
    /// name).
    theme: Option<String>,
    mister: Option<MisterSpec>,
    /// MiSTerStation (game drives): [`SystemEnvironmentData::roots`].
    roots: Vec<String>,
    /// Batocera: `<manufacturer>`, `<release>`, `<hardware>`.
    metadata: SystemMetadata,
    /// Batocera: `<group>`.
    group: String,
    /// Batocera: `<emulators>`.
    emulators: Vec<EmulatorData>,
    /// MiSTerStation: see [`SystemData::archive_skip_roots`].
    archive_skip_roots: Vec<(String, SharedFiles)>,
}

/// A system's `<path>` as its games' paths start: generic separators, `~`
/// expanded (`loadSystem`).
fn expand_start_path(path: &str) -> String {
    //convert path to generic directory seperators
    let mut path = file_system_util::get_generic_path(path);

    //expand home symbol if the startpath contains ~
    if path.starts_with('~') {
        path.replace_range(..1, &file_system_util::get_home_path());
    }
    path
}

/// MiSTerStation (game drives): in MiSTer mode, the folders of each system
/// with `<mister folder=...>` on the merged USB drives and network shares
/// ([`SystemEnvironmentData::roots`], see `mister::game_drives`), and what
/// they were found with (`game_drives::set_loaded`). Nothing outside MiSTer
/// mode.
///
/// `load_config` records what the lists were loaded with (`record`), a
/// system loaded on its own (`load_system_named`) does not.
fn assign_game_drive_roots(systems: &mut [SystemNode], record: bool) {
    use crate::app::mister::game_drives::{self, Choices, Layout, Loaded, Storages};
    // (a `browse="main"` system's folders are Main's root's, see
    // `assign_main_browsers`)
    let with_folders = |s: &SystemNode| {
        s.mister
            .as_ref()
            .is_some_and(|m| !m.folders.is_empty() && m.browse.is_none())
    };
    if !crate::app::mister::framebuffer::is_mister() {
        return;
    }
    let storages = Storages::scan(&Layout::current(), &Choices::load());
    // Main's Cores menu and favorites are on Main's root: a USB drive when
    // Main's storage is USB (`getRootDir()`)
    if let Some(main_root) = storages.main_root() {
        for system in systems
            .iter_mut()
            .filter(|s| s.mister.as_ref().is_some_and(|m| m.browse.is_some()))
        {
            let start = expand_start_path(&system.path);
            if let Some(path) = core_browser::on_main_root(&start, storages.fat(), main_root) {
                log::info!(
                    "System \"{}\": Main's root is {main_root}: {path}",
                    system.name
                );
                system.path = path;
            }
        }
    }
    // what the drive prompt and the mount watch compare with
    if record {
        game_drives::set_loaded(Loaded {
            keys: storages.keys().to_vec(),
            folders: systems
                .iter()
                .filter(|s| with_folders(s))
                .map(|s| s.mister.as_ref().expect("filtered").folders.clone())
                .collect(),
        });
    }
    for system in systems.iter_mut().filter(|s| with_folders(s)) {
        let mister = system.mister.as_ref().expect("filtered");
        if storages.is_empty() && mister.aliases.is_empty() {
            continue;
        }
        let start = expand_start_path(&system.path);
        system.roots = game_drives::with_aliases(
            storages.roots_for(&start, &mister.folders),
            &start,
            &mister.aliases,
        );
        if !system.roots.is_empty() {
            log::info!(
                "System \"{}\": games in {}",
                system.name,
                system.roots.join(", ")
            );
        }
    }
}

/// MiSTerStation: files whose extension does not tell which system's game
/// they are (see [`assign_archive_owners`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SharedFiles {
    /// `.zip`, `.7z`, `.gz`.
    Archives,
    /// `.mgl`: an MGL names its own core.
    Mgls,
}

/// The kind of shared files `extension` (with its dot) is.
fn shared_files(extension: &str) -> Option<SharedFiles> {
    let is = |list: &[&str]| list.iter().any(|e| extension.eq_ignore_ascii_case(e));
    if is(&[".zip", ".7z", ".gz"]) {
        Some(SharedFiles::Archives)
    } else if is(&[".mgl"]) {
        Some(SharedFiles::Mgls)
    } else {
        None
    }
}

/// MiSTerStation: the folder scan lists files by extension, and an
/// archive's or an MGL's is the same whichever system's game it holds: in
/// a folder two systems listing them both scan (one's `<path>`, the
/// other's `folder=` on a merged drive, or a `<path>` they share), each
/// would be listed twice, in a system that may not run it. One system per
/// folder and kind lists them (see [`SystemData::archive_skip_roots`]):
/// the first (in the file's order) whose `<path>` the folder is, else the
/// first scanning it, among the systems listing that kind. Folders are
/// compared by their paths (the game drives' roots as
/// `mister::game_drives` resolved them), no `stat`. Nothing changes where
/// no folder is shared.
fn assign_archive_owners(systems: &mut [SystemNode]) {
    for kind in [SharedFiles::Archives, SharedFiles::Mgls] {
        assign_shared_owners(systems, kind);
    }
}

/// [`assign_archive_owners`] of one kind of files.
fn assign_shared_owners(systems: &mut [SystemNode], kind: SharedFiles) {
    let normalize = |p: &str| p.trim_end_matches('/').to_owned();
    let listing: Vec<(usize, String, Vec<String>)> = systems
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            s.extension
                .split_whitespace()
                .any(|e| shared_files(e) == Some(kind))
        })
        .map(|(i, s)| {
            let start = normalize(&expand_start_path(&s.path));
            let roots = if s.roots.is_empty() {
                vec![start.clone()]
            } else {
                s.roots.iter().map(|r| normalize(r)).collect()
            };
            (i, start, roots)
        })
        .collect();
    for (i, _, roots) in &listing {
        for root in roots {
            let scanning: Vec<&(usize, String, Vec<String>)> = listing
                .iter()
                .filter(|(_, _, r)| r.contains(root))
                .collect();
            if scanning.len() < 2 {
                continue;
            }
            let owner = scanning
                .iter()
                .find(|(_, start, _)| start == root)
                .unwrap_or(&scanning[0])
                .0;
            if owner != *i {
                log::info!(
                    "System \"{}\": the {} of {root} are listed by \"{}\"",
                    systems[*i].name,
                    match kind {
                        SharedFiles::Archives => "archives",
                        SharedFiles::Mgls => "MGL files",
                    },
                    systems[owner].name
                );
                systems[*i].archive_skip_roots.push((root.clone(), kind));
            }
        }
    }
}

/// MiSTerStation: the top folders each `browse="main"` system (Main's
/// Cores menu) leaves to the other systems listing them (one file, one
/// system: `_Arcade` is `arcade`'s, `_@Favorites` `misterfavorites`'s),
/// from their `<path>` and `folder=` names, no `stat` (see
/// `mister::core_browser::folders_listed_elsewhere`); and the folders of a
/// system listing several top folders of Main's root (its `<path>`, then
/// its `folder=` names, `core_browser::browse_roots`).
fn assign_main_browsers(systems: &mut [SystemNode]) {
    let is_browser = |s: &SystemNode| s.mister.as_ref().is_some_and(|m| m.browse.is_some());
    if !systems.iter().any(is_browser) {
        return;
    }
    let paths: Vec<String> = systems.iter().map(|s| expand_start_path(&s.path)).collect();
    for i in 0..systems.len() {
        if !is_browser(&systems[i]) {
            continue;
        }
        let others = systems
            .iter()
            .zip(&paths)
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, (s, path))| {
                let folders = s.mister.as_ref().map_or(&[][..], |m| m.folders.as_slice());
                (path.as_str(), folders)
            });
        let skip = core_browser::folders_listed_elsewhere(&paths[i], others);
        if !skip.is_empty() {
            log::info!(
                "System \"{}\": {} left to the systems listing them",
                systems[i].name,
                skip.join(", ")
            );
        }
        if let Some(browse) = systems[i].mister.as_mut().and_then(|m| m.browse.as_mut()) {
            browse.skip = skip;
        }
        // the other top folders it lists (`folder=`: `_Win 95 Games`...)
        let folders = systems[i].mister.as_ref().map_or(&[][..], |m| &m.folders);
        let roots = core_browser::browse_roots(&paths[i], folders);
        if !roots.is_empty() {
            log::info!(
                "System \"{}\": games in {}",
                systems[i].name,
                roots.join(", ")
            );
            systems[i].roots = roots;
        }
    }
}

/// `<mister>` of a system element (an invalid one is logged and ignored).
fn mister_spec(system: XmlNode<'_>) -> Option<MisterSpec> {
    match MisterSpec::from_system_node(system) {
        Ok(spec) => spec,
        Err(e) => {
            log::error!("{e}");
            None
        }
    }
}

/// `<theme>`'s text; `None` when empty.
fn theme_text(system: XmlNode<'_>) -> Option<String> {
    system
        .child("theme")
        .and_then(|n| n.text().data())
        .map(str::to_owned)
}

impl SystemNode {
    /// `<name>`.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// `<fullname>`.
    pub(crate) fn full_name(&self) -> &str {
        &self.fullname
    }

    /// `<mister>`.
    pub(crate) fn mister(&self) -> Option<&MisterSpec> {
        self.mister.as_ref()
    }

    /// The folders its games are looked for in.
    pub(crate) fn folders(&self) -> Vec<String> {
        if self.roots.is_empty() {
            vec![expand_start_path(&self.path)]
        } else {
            self.roots.clone()
        }
    }

    fn from_xml(system: XmlNode<'_>) -> Self {
        // system.child(name).text().get()
        let text = |name| system.child(name).map_or("", |n| n.text().get()).to_owned();
        let name = text("name");
        Self {
            fullname: text("fullname"),
            path: text("path"),
            default_core: text("defaultCore"),
            extension: text("extension"),
            command: text("command"),
            platform: text("platform"),
            theme: theme_text(system),
            mister: mister_spec(system),
            roots: Vec::new(),
            metadata: SystemMetadata {
                manufacturer: text("manufacturer"),
                release_year: c_num::atoi(&text("release")),
                hardware_type: text("hardware"),
            },
            group: text("group"),
            emulators: emulators::parse_emulators(system),
            archive_skip_roots: Vec::new(),
            name,
        }
    }

    /// Batocera's `loadAdditionnalConfig` for one system of an overlay:
    /// each element of `overlay` replaces the system's element of the same
    /// name; an empty element removes it (`<emulators>` always replaces).
    fn apply_overlay(&mut self, overlay: XmlNode<'_>) {
        let text = |n: XmlNode<'_>| n.text().get().to_owned();
        for child in overlay.children().filter(|c| c.is_element()) {
            match child.name() {
                "name" => {}
                "fullname" => self.fullname = text(child),
                "path" => self.path = text(child),
                "defaultCore" => self.default_core = text(child),
                "extension" => self.extension = text(child),
                "command" => self.command = text(child),
                "platform" => self.platform = text(child),
                "theme" => self.theme = theme_text(overlay),
                "mister" => self.mister = mister_spec(overlay),
                "manufacturer" => self.metadata.manufacturer = text(child),
                "release" => {
                    self.metadata.release_year = c_num::atoi(&text(child));
                }
                "hardware" => self.metadata.hardware_type = text(child),
                "group" => self.group = text(child),
                "emulators" | "emulator" => self.emulators = emulators::parse_emulators(overlay),
                _ => {}
            }
        }
    }
}

/// Batocera's `loadAdditionnalConfig`: the `es_systems_*.cfg` files of
/// `~/.emulationstation` (in name order, `main_path` excepted) replace
/// elements of the systems they name, or add systems.
///
/// Lean: only the user's folder is listed (Batocera also lists the
/// program's folder). Batocera bug fixed: a malformed overlay is skipped
/// (Batocera stopped reading the remaining overlays).
///
/// On a Batocera installation, Batocera's folders: its configuration
/// folder, then `/usr/share/emulationstation` (where Batocera's packages
/// add their systems).
fn load_additional_config(systems: &mut Vec<SystemNode>, main_path: &str) {
    let mut folders = vec![crate::core::paths::user_es()];
    if crate::core::installation::is_batocera() {
        let program = crate::core::paths::get().emulation_station.clone();
        if !folders.contains(&program) {
            folders.push(program);
        }
    }
    let customs = folders
        .iter()
        .flat_map(|folder| file_system_util::get_dir_content(folder, false));
    for custom_path in customs {
        if custom_path == main_path
            || file_system_util::get_extension(&custom_path) != ".cfg"
            || !file_system_util::get_file_name(&custom_path).starts_with("es_systems_")
        {
            continue;
        }

        let file_name = file_system_util::get_file_name(&custom_path);
        let mut doc = XmlDocument::new();
        if !doc.load_file(&custom_path).ok() {
            log::error!("Could not parse {file_name} file!");
            continue;
        }

        let Some(system_list) = doc.child("systemList") else {
            log::error!("{file_name} is missing the <systemList> tag !");
            continue;
        };

        for system in system_list.children_named("system") {
            let name = system.child("name").map_or("", |n| n.text().get());
            if name.is_empty() {
                continue;
            }

            match systems.iter_mut().find(|s| s.name == name) {
                Some(src) => src.apply_overlay(system),
                None => systems.push(SystemNode::from_xml(system)),
            }
        }
    }
}

/// Parses `es_systems.cfg` and reads its `<system>` elements, logging
/// ES's errors.
fn read_config(path: &str) -> Option<Vec<SystemNode>> {
    let mut doc = XmlDocument::new();
    let res = doc.load_file(path);

    if !res.ok() {
        log::error!("Could not parse es_systems.cfg file!");
        log::error!("{}", res.description());
        return None;
    }

    //actually read the file
    let Some(system_list) = doc.child("systemList") else {
        log::error!("es_systems.cfg is missing the <systemList> tag!");
        return None;
    };

    Some(
        system_list
            .children_named("system")
            .map(SystemNode::from_xml)
            .collect(),
    )
}

/// Batocera's `SystemData::getKnownSystemNames`: the name and full name of
/// every system `es_systems.cfg` and its overlays declare (with games or
/// not), read from the files (the content downloader's groups).
pub fn get_known_system_names() -> std::collections::BTreeMap<String, String> {
    let mut ret = std::collections::BTreeMap::new();
    let path = SystemData::get_config_path(false);
    if !file_system_util::exists(&path) {
        return ret;
    }
    let Some(mut systems) = read_config(&path) else {
        return ret;
    };
    load_additional_config(&mut systems, &path);
    for system in systems {
        if system.name.is_empty() || system.fullname.is_empty() {
            continue;
        }
        ret.insert(system.name, system.fullname);
    }
    ret
}

/// The loading screen's step after the systems: ES's "Favorites" at
/// `systemCount == 0 ? 0 : currentSystem / systemCount` (ES quirk: integer
/// division, so it shows 100% or 0%); on a Batocera installation
/// Batocera's `_("Collections")` at `currentSystem / (float)(systemCount +
/// 1)`.
fn collections_step(current_system: usize, system_count: usize) -> (String, f32) {
    if crate::core::installation::is_batocera() {
        let percent = if system_count == 0 {
            0.0
        } else {
            current_system as f32 / (system_count + 1) as f32
        };
        return (crate::core::locale::tr("Collections").to_owned(), percent);
    }
    let percent = current_system.checked_div(system_count).unwrap_or(0) as f32;
    ("Favorites".to_owned(), percent)
}

/// The loading screen's progress while the `index`-th of `system_count`
/// systems loads: `index / (systemCount + 1)` in ES, `index /
/// (systemCount + 2)` on a Batocera installation (Batocera's
/// `loadConfig`).
fn system_step_percent(index: usize, system_count: usize) -> f32 {
    if system_count == 0 {
        return 0.0;
    }
    let steps = if crate::core::installation::is_batocera() {
        system_count + 2
    } else {
        system_count + 1
    };
    index as f32 / steps as f32
}

/// The non-threaded loop of `loadConfig`; returns `currentSystem`.
fn load_systems_sequentially(systems: &[SystemNode], window: bool) -> usize {
    let system_count = systems.len();
    let mut current_system = 0;

    for system in systems {
        let fullname = &system.fullname;

        if window {
            window::render_loading_screen(
                fullname,
                system_step_percent(current_system, system_count),
                255,
            );
        }

        let _nm = &system.name;

        if let Some(p_system) = SystemData::load_system(system) {
            with_system_vector(|v| v.push(p_system));
        }

        current_system += 1;
    }

    current_system
}

/// A system loaded by a worker of the threaded loading.
///
/// `Rc` is not `Send`, but a system freshly built by [`SystemData::load_system`]
/// is a closed graph: every `Rc`, `Weak` and `RefCell` it contains (the
/// `SystemData`, its `SystemEnvironmentData`, its `FileData` tree, its
/// `ThemeData`) was created by the worker for this system only. What the
/// graph shares with the worker's thread-locals is thread-safe: the theme
/// environment of a Batocera theme (`ThemeExt::env`) is an `Arc`.
/// Moving the whole graph to another thread at once, through a mutex, is
/// therefore sound: its non-atomic counters are only ever touched by one
/// thread at a time. As a second line of defense, [`ThreadedLoader::finish`]
/// drops (joins) the pool before it touches a graph, so whatever a
/// worker's thread-locals still held was released (thread-local
/// destructors run before `join` returns).
struct LoadedSystem(Option<SystemDataRef>);

#[allow(unsafe_code)]
// SAFETY: see the type documentation: the graph is moved as a whole, its
// `Rc`s are referenced only from inside it, and the workers are joined
// before the UI thread touches it.
unsafe impl Send for LoadedSystem {}

/// Batocera's `ThreadPool("loadConfig")`: two workers per core (its
/// `threadByCore` default), four on the DE10-Nano. ES's `ThreadPool()` has
/// one worker per core but one.
const LOADER_THREADS_BY_CORE: i32 = 2;

/// What the workers hand back: each system's graph and log, by its place
/// in `es_systems.cfg`.
struct LoaderSlots {
    systems: Vec<LoadedSystem>,
    /// The held-back log of each system loaded (see `core::log::capture`),
    /// until written.
    logs: Vec<Option<crate::core::log::CapturedLog>>,
    /// The systems loaded, by place.
    done: Vec<bool>,
    /// The first system whose log is not written yet.
    next_log: usize,
}

impl LoaderSlots {
    /// Writes the logs of the systems loaded from `next_log` on, in file
    /// order, up to the first one still loading: the log reads as if the
    /// systems were loaded one after the other, whatever the number of
    /// workers.
    fn emit_ready_logs(&mut self) {
        while self.done.get(self.next_log) == Some(&true) {
            if let Some(log) = self.logs[self.next_log].take() {
                log.emit();
            }
            self.next_log += 1;
        }
    }
}

/// The `ThreadPool` part of `loadConfig`.
struct ThreadedLoader {
    pool: ThreadPool,
    slots: Arc<Mutex<LoaderSlots>>,
    processed_system: Arc<AtomicI32>,
    systems_names: Vec<String>,
}

impl ThreadedLoader {
    /// Queues the loading of every system on `pool`.
    ///
    /// The result does not depend on the pool's size: the systems keep
    /// their file order, each one is built from its own files, and the
    /// log is written system after system
    /// ([`LoaderSlots::emit_ready_logs`]).
    fn start(systems: Vec<SystemNode>, pool: ThreadPool) -> Self {
        let system_count = systems.len();
        let systems_names = systems.iter().map(|s| s.fullname.clone()).collect();
        let slots = Arc::new(Mutex::new(LoaderSlots {
            systems: (0..system_count).map(|_| LoadedSystem(None)).collect(),
            logs: (0..system_count).map(|_| None).collect(),
            done: vec![false; system_count],
            next_log: 0,
        }));
        let processed_system = Arc::new(AtomicI32::new(0));
        // the workers parse the system themes in the UI thread's theme
        // environment (a thread-local: without it, in English, without the
        // screen size, the output's font scales or the subset selections)
        let theme_environment = crate::core::theme_data::environment::EnvironmentSeed::current();

        for (current_system, system) in systems.into_iter().enumerate() {
            let slots = slots.clone();
            let processed_system = processed_system.clone();
            let theme_environment = theme_environment.clone();
            pool.queue_work_item(Box::new(move || {
                theme_environment.install();
                // this worker takes part in the theme loading pass (shared
                // parsed theme files) while it loads this system; its log
                // is held back until the systems before it are written
                let (loaded, log) = crate::core::log::capture(|| {
                    let _theme_files = FileCacheScope::new();
                    LoadedSystem(SystemData::load_system(&system))
                });
                let mut slots = slots.lock().unwrap_or_else(PoisonError::into_inner);
                slots.systems[current_system] = loaded;
                slots.logs[current_system] = Some(log);
                slots.done[current_system] = true;
                slots.emit_ready_logs();
                drop(slots);
                processed_system.fetch_add(1, Ordering::SeqCst);
            }));
        }

        Self {
            pool,
            slots,
            processed_system,
            systems_names,
        }
    }

    /// Waits for the workers (rendering the loading screen when `window`)
    /// and appends the loaded systems to `sSystemVector`, in file order.
    fn finish(self, window: bool) {
        let system_count = self.systems_names.len();
        if window {
            let names = &self.systems_names;
            let processed = &self.processed_system;
            self.pool.wait_with(
                &mut || {
                    let px = processed.load(Ordering::SeqCst) - 1;
                    if px >= 0 && (px as usize) < names.len() {
                        window::render_loading_screen(
                            &names[px as usize],
                            system_step_percent(px as usize, system_count),
                            255,
                        );
                    }
                },
                // Batocera renders its splash every 50 ms
                if crate::core::installation::is_batocera() {
                    50
                } else {
                    10
                },
            );
        } else {
            self.pool.wait();
        }
        drop(self.pool);

        let loaded = {
            let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            // the logs after a system whose loading did not end (a panic,
            // caught in debug and test builds only)
            for log in slots.logs.iter_mut().filter_map(Option::take) {
                log.emit();
            }
            std::mem::take(&mut slots.systems)
        };
        for LoadedSystem(p_system) in loaded {
            if let Some(p_system) = p_system {
                // the graph is referenced from nowhere else (see LoadedSystem)
                debug_assert_eq!(std::rc::Rc::strong_count(&p_system), 1);
                with_system_vector(|v| v.push(p_system));
            }
        }
    }
}

/// `writeExampleConfig`'s text.
const EXAMPLE_CONFIG: &str = "<!-- This is the MiSTerStation Systems configuration file.
All systems must be contained within the <systemList> tag.-->

<systemList>
\t<!-- Here's an example system to get you started. -->
\t<system>

\t\t<!-- A short name, used internally. Traditionally lower-case. -->
\t\t<name>nes</name>

\t\t<!-- A \"pretty\" name, displayed in menus and such. -->
\t\t<fullname>Nintendo Entertainment System</fullname>

\t\t<!-- The path to start searching for ROMs in. '~' will be expanded to $HOME on Linux or %HOMEPATH% on Windows. -->
\t\t<path>~/roms/nes</path>

\t\t<!-- A list of extensions to search for, delimited by any of the whitespace characters (\", \\r\\n\\t\").
\t\tYou MUST include the period at the start of the extension! It's also case sensitive. -->
\t\t<extension>.nes .NES</extension>

\t\t<!-- The shell command executed when a game is selected. A few special tags are replaced if found in a command:
\t\t%ROM% is replaced by a bash-special-character-escaped absolute path to the ROM.
\t\t%BASENAME% is replaced by the \"base\" name of the ROM.  For example, \"/foo/bar.rom\" would have a basename of \"bar\". Useful for MAME.
\t\t%ROM_RAW% is the raw, unescaped path to the ROM. -->
\t\t<command>retroarch -L ~/cores/libretro-fceumm.so %ROM%</command>

\t\t<!-- The platform to use when scraping. You can see the full list of accepted platforms in src/PlatformIds.cpp.
\t\tIt's case sensitive, but everything is lowercase. This tag is optional.
\t\tYou can use multiple platforms too, delimited with any of the whitespace characters (\", \\r\\n\\t\"), eg: \"genesis, megadrive\" -->
\t\t<platform>nes</platform>

\t\t<!-- The theme to load from the current theme set.  See THEMES.md for more information.
\t\tThis tag is optional. If not set, it will default to the value of <name>. -->
\t\t<theme>nes</theme>
\t</system>
</systemList>
";

#[cfg(test)]
mod tests;
