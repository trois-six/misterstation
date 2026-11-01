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
//!
//! # Threaded loading
//!
//! With `ThreadedLoading` on a machine with more than 2 cores, ES loads
//! each system (directory scan, gamelist, theme) on a `ThreadPool` worker.
//! The same happens here: a worker builds the whole `Rc` graph of one
//! system (system, environment, file tree, theme) and hands it to the main
//! thread once complete, see [`LoadedSystem`].

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use rand::SeedableRng;
use rand::rngs::StdRng;
use rand::seq::SliceRandom;

use crate::app::collection_system_manager;
use crate::app::file_data::{FileData, FileDataRef, FileType};
use crate::app::file_filter_index::FileFilterIndex;
use crate::app::file_sorts;
use crate::app::gamelist::{parse_gamelist, update_gamelist};
use crate::app::mister::spec::MisterSpec;
use crate::app::platform_id::{self, PlatformId};
use crate::app::views::ui_mode_controller;
use crate::core::settings;
use crate::core::theme_data::ThemeData;
use crate::core::utils::file_system_util;
use crate::core::utils::pugixml::{XmlDocument, XmlNode};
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
}

/// `SystemData*` as held throughout ES.
pub type SystemDataRef = Rc<SystemData>;

/// `class SystemData`.
pub struct SystemData {
    is_collection_system: bool,
    is_game_system: bool,
    name: String,
    full_name: String,
    env_data: Rc<SystemEnvironmentData>,
    theme_folder: String,
    theme: RefCell<Rc<ThemeData>>,
    filter_index: RefCell<FileFilterIndex>,
    root_folder: OnceCell<FileDataRef>,
    // for getRandomGame()
    games_shuffled: RefCell<Vec<FileDataRef>>,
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

/// A snapshot of `SystemData::sSystemVector`.
pub fn system_vector() -> Vec<SystemDataRef> {
    SYSTEM_VECTOR.with(|v| v.borrow().clone())
}

/// `SystemData::sSystemVector`, for the duration of `f` (which must not
/// call back into this module's statics).
pub fn with_system_vector<R>(f: impl FnOnce(&mut Vec<SystemDataRef>) -> R) -> R {
    SYSTEM_VECTOR.with(|v| f(&mut v.borrow_mut()))
}

/// `SystemData::sURNG`, for the duration of `f`.
pub fn with_urng<R>(f: impl FnOnce(&mut StdRng) -> R) -> R {
    URNG.with(|r| f(&mut r.borrow_mut()))
}

/// `std::thread::hardware_concurrency()`.
fn hardware_concurrency() -> usize {
    // SAFETY: sysconf has no preconditions.
    let n = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    usize::try_from(n).unwrap_or(0)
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
        let this = Rc::new(Self {
            is_collection_system: collection_system,
            // setIsGameSystemStatus():
            // we exclude non-game systems from specific operations (i.e. the "RetroPie" system, at least)
            // if/when there are more in the future, maybe this can be a more complex method, with a proper list
            // but for now a simple string comparison is more performant
            is_game_system: name != "retropie",
            name: name.to_owned(),
            full_name: full_name.to_owned(),
            env_data,
            theme_folder: theme_folder.to_owned(),
            theme: RefCell::new(Rc::new(ThemeData::new())),
            filter_index: RefCell::new(FileFilterIndex::new()),
            root_folder: OnceCell::new(),
            games_shuffled: RefCell::new(Vec::new()),
        });

        // if it's an actual system, initialize it, if not, just create the data structure
        if !collection_system {
            let root = FileData::new(
                FileType::Folder,
                &this.env_data.start_path,
                &this.env_data,
                &this,
            );
            root.metadata
                .borrow_mut()
                .set("name", this.full_name.clone());
            let _ = this.root_folder.set(root.clone());

            if !settings::get_bool("ParseGamelistOnly") {
                this.populate_folder(&root);
            }

            if !settings::get_bool("IgnoreGamelist") {
                parse_gamelist(&this);
            }

            root.sort(&file_sorts::SORT_TYPES[0]);

            this.index_all_game_filters(&root);
        } else {
            // virtual systems are updated afterwards, we're just creating the data structure
            let root = FileData::new(FileType::Folder, name, &this.env_data, &this);
            let _ = this.root_folder.set(root);
        }
        this.load_theme();
        this
    }

    /// `~SystemData()` (what `delete system` does besides freeing): saves
    /// the gamelist when `SaveGamelistsMode` is "on exit", and deletes the
    /// root folder.
    pub fn destroy(&self) {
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
        self.is_game_system
    }

    /// `getIndex()`.
    pub fn get_index(&self) -> &RefCell<FileFilterIndex> {
        &self.filter_index
    }

    /// `populateFolder(folder)`: adds the games (files with one of the
    /// system's extensions) and the folders containing games under
    /// `folder`.
    fn populate_folder(self: &Rc<Self>, folder: &FileDataRef) {
        let folder_path = folder.get_path();
        if !file_system_util::is_directory(folder_path) {
            log::warn!("Error - folder with path \"{folder_path}\" is not a directory!");
            return;
        }

        //make sure that this isn't a symlink to a thing we already have
        if file_system_util::is_symlink(folder_path) {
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
                return;
            }
        }

        let show_hidden = settings::get_bool("ShowHiddenFiles");
        let dir_content = file_system_util::get_dir_content(folder_path, false);
        for file_path in &dir_content {
            // skip hidden files and folders
            if !show_hidden && file_system_util::is_hidden(file_path) {
                continue;
            }

            //this is a little complicated because we allow a list of extensions to be defined (delimited with a space)
            //we first get the extension of the file itself:
            let extension = file_system_util::get_extension(file_path);

            //fyi, folders *can* also match the extension and be added as games - this is mostly just to support higan
            //see issue #75: https://github.com/Aloshi/EmulationStation/issues/75

            let mut is_game = false;
            if self.env_data.search_extensions.contains(&extension) {
                let new_game = FileData::new(FileType::Game, file_path, &self.env_data, self);

                // preventing new arcade assets to be added
                if !new_game.is_arcade_asset() {
                    folder.add_child(&new_game);
                    is_game = true;
                }
            }

            //add directories that also do not match an extension as folders
            if !is_game && file_system_util::is_directory(file_path) {
                let new_folder = FileData::new(FileType::Folder, file_path, &self.env_data, self);
                self.populate_folder(&new_folder);

                //ignore folders that do not contain games
                if new_folder.get_children_by_filename().is_empty() {
                    new_folder.destroy();
                } else {
                    folder.add_child(&new_folder);
                }
            }
        }
    }

    /// `indexAllGameFilters(folder)`.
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
        let name = &system.name;
        let fullname = &system.fullname;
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
            let platform_id = platform_id::get_platform_id(str);

            if platform_id == PlatformId::PlatformIgnore {
                // when platform is ignore, do not allow other platforms
                platform_ids.clear();
                platform_ids.push(platform_id);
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
        let theme_folder = system.theme.as_deref().unwrap_or(name);

        //validate
        if name.is_empty() || path.is_empty() || extensions.is_empty() || cmd.is_empty() {
            log::error!("System \"{name}\" is missing name, path, extension, or command!");
            return None;
        }

        //convert path to generic directory seperators
        path = file_system_util::get_generic_path(&path);

        //expand home symbol if the startpath contains ~
        if path.starts_with('~') {
            path.replace_range(..1, &file_system_util::get_home_path());
        }

        //create the system runtime environment data
        let env_data = Rc::new(SystemEnvironmentData {
            start_path: path,
            search_extensions: extensions,
            launch_command: cmd.clone(),
            platform_ids,
            mister: system.mister.clone(),
        });

        let new_sys = SystemData::new(name, fullname, env_data, theme_folder, false);
        if new_sys.get_root_folder().get_children().is_empty() {
            log::warn!("System \"{name}\" has no games! Ignoring it.");
            new_sys.destroy();

            return None;
        }

        Some(new_sys)
    }

    /// `loadConfig(window)`: creates the systems of `es_systems.cfg`
    /// (writing an example file when there is none), then the collection
    /// systems. `window`: whether to render the loading screen. Returns
    /// true if no errors were encountered.
    pub fn load_config(window: bool) -> bool {
        Self::delete_systems();

        let path = Self::get_config_path(false);

        log::info!("Loading system config file {path}...");

        if !file_system_util::exists(&path) {
            log::error!("es_systems.cfg file does not exist!");
            Self::write_example_config(&Self::get_config_path(true));
            return false;
        }

        let Some(systems) = read_config(&path) else {
            return false;
        };

        if hardware_concurrency() > 2 && settings::get_bool("ThreadedLoading") {
            let system_count = systems.len();
            let current_system = system_count;
            let loader = ThreadedLoader::start(systems);

            // ES queues this first on its pool; collection systems are
            // Rc-based here, so it runs on this thread while the workers
            // load the systems.
            collection_system_manager::load_collection_systems(true);

            loader.finish(window);

            if window {
                window::render_loading_screen(
                    "Favorites",
                    favorites_percent(current_system, system_count),
                    255,
                );
            }

            collection_system_manager::update_systems_list();
        } else {
            let system_count = systems.len();
            let current_system = load_systems_sequentially(&systems, window);

            if window {
                window::render_loading_screen(
                    "Favorites",
                    favorites_percent(current_system, system_count),
                    255,
                );
            }

            collection_system_manager::load_collection_systems(false);
        }

        true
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
    }

    /// `getConfigPath(forWrite)`: `~/.emulationstation/es_systems.cfg`, or
    /// `/etc/emulationstation/es_systems.cfg` when that does not exist and
    /// `for_write` is false.
    pub fn get_config_path(for_write: bool) -> String {
        let path = file_system_util::get_home_path() + "/.emulationstation/es_systems.cfg";
        if for_write || file_system_util::exists(&path) {
            return path;
        }

        "/etc/emulationstation/es_systems.cfg".to_owned()
    }

    /// `isVisible()`.
    pub fn is_visible(&self) -> bool {
        self.get_displayed_game_count() > 0
            || (ui_mode_controller::is_ui_mode_full() && self.is_collection_system)
            || (self.is_collection_system && self.name == "favorites")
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
        let mut it = self
            .get_iterator(&systems)
            .unwrap_or(systems.len().wrapping_sub(1));

        loop {
            it = it.wrapping_add(1);
            if it >= systems.len() {
                it = 0;
            }
            if systems[it].is_visible() {
                break;
            }
        }
        // as we are starting in a valid gamelistview, this will always succeed, even if we have to come full circle.

        systems[it].clone()
    }

    /// `getPrev()`: the previous visible system, wrapping around.
    pub fn get_prev(&self) -> SystemDataRef {
        let systems = system_vector();
        let mut it = self.get_iterator(&systems).unwrap_or(0);

        loop {
            if it == 0 {
                it = systems.len() - 1;
            } else {
                it -= 1;
            }
            if systems[it].is_visible() {
                break;
            }
        }
        // as we are starting in a valid gamelistview, this will always succeed, even if we have to come full circle.

        systems[it].clone()
    }

    /// `getGamelistPath(forWrite)`: `<start path>/gamelist.xml` if it
    /// exists, else `~/.emulationstation/gamelists/<name>/gamelist.xml`
    /// (created when `for_write`), else the `/etc` one.
    pub fn get_gamelist_path(&self, for_write: bool) -> String {
        let file_path = self.get_root_folder().get_path().to_owned() + "/gamelist.xml";
        if file_system_util::exists(&file_path) {
            return file_path;
        }

        let file_path = file_system_util::get_home_path()
            + "/.emulationstation/gamelists/"
            + &self.name
            + "/gamelist.xml";
        if for_write {
            // make sure the directory exists if we're going to write to it, or crashes will happen
            file_system_util::create_directory(&file_system_util::get_parent(&file_path));
        }
        if for_write || file_system_util::exists(&file_path) {
            return file_path;
        }

        "/etc/emulationstation/gamelists/".to_owned() + &self.name + "/gamelist.xml"
    }

    /// `hasGamelist()`.
    pub fn has_gamelist(&self) -> bool {
        file_system_util::exists(&self.get_gamelist_path(false))
    }

    /// `getThemePath()`.
    pub fn get_theme_path(&self) -> String {
        // where we check for themes, in order:
        // 1. [SYSTEM_PATH]/theme.xml
        // 2. system theme from currently selected theme set [CURRENT_THEME_PATH]/[SYSTEM]/theme.xml
        // 3. default system theme from currently selected theme set [CURRENT_THEME_PATH]/theme.xml

        // first, check game folder
        let local_theme_path = self.get_root_folder().get_path().to_owned() + "/theme.xml";
        if file_system_util::exists(&local_theme_path) {
            return local_theme_path;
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
            let mut shuffled: Vec<_> = system_vector()
                .into_iter()
                .filter(|sd| sd.is_game_system())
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
    pub fn load_theme(&self) {
        *self.theme.borrow_mut() = Rc::new(ThemeData::new());

        let path = self.get_theme_path();

        if !file_system_util::exists(&path) {
            // no theme available for this platform
            return;
        }

        // build map with system variables for theme to use,
        let mut sys_data = BTreeMap::new();
        sys_data.insert("system.name".to_owned(), self.get_name().to_owned());
        sys_data.insert(
            "system.theme".to_owned(),
            self.get_theme_folder().to_owned(),
        );
        sys_data.insert(
            "system.fullName".to_owned(),
            self.get_full_name().to_owned(),
        );

        let mut theme = ThemeData::new();
        match theme.load_file(&sys_data, &path) {
            Ok(()) => *self.theme.borrow_mut() = Rc::new(theme),
            Err(e) => {
                log::error!("{}", e.what());
                // reset to empty
                *self.theme.borrow_mut() = Rc::new(ThemeData::new());
            }
        }
    }

    /// `writeMetaData()`: save changed game data back to xml.
    pub(crate) fn write_meta_data(&self) {
        if settings::get_bool("IgnoreGamelist") || self.is_collection_system {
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

/// What `loadSystem` reads from a `<system>` element (read on the main
/// thread, so that threaded loading only moves owned data).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SystemNode {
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
}

impl SystemNode {
    fn from_xml(system: XmlNode<'_>) -> Self {
        // system.child(name).text().get()
        let text = |name| system.child(name).map_or("", |n| n.text().get()).to_owned();
        let name = text("name");
        let mister = match MisterSpec::from_system_node(system) {
            Ok(spec) => spec,
            Err(e) => {
                log::error!("{e}");
                None
            }
        };
        Self {
            fullname: text("fullname"),
            path: text("path"),
            default_core: text("defaultCore"),
            extension: text("extension"),
            command: text("command"),
            platform: text("platform"),
            theme: system
                .child("theme")
                .and_then(|n| n.text().data())
                .map(str::to_owned),
            mister,
            name,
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

/// `systemCount == 0 ? 0 : currentSystem / systemCount`.
///
/// ES quirk: integer division, so the "Favorites" step shows 100% (or 0%).
fn favorites_percent(current_system: usize, system_count: usize) -> f32 {
    current_system.checked_div(system_count).unwrap_or(0) as f32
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
                if system_count == 0 {
                    0.0
                } else {
                    current_system as f32 / (system_count + 1) as f32
                },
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
/// `ThemeData`) was created by the worker for this system only and is
/// referenced from nowhere else (no thread-local, no global keeps a
/// clone). Moving the whole graph to another thread at once, through a
/// mutex, is therefore sound: its non-atomic counters are only ever
/// touched by one thread at a time.
struct LoadedSystem(Option<SystemDataRef>);

// SAFETY: see the type documentation: the graph is moved as a whole and
// is never shared between threads.
unsafe impl Send for LoadedSystem {}

/// The `ThreadPool` part of `loadConfig`.
struct ThreadedLoader {
    pool: ThreadPool,
    systems: Arc<Mutex<Vec<LoadedSystem>>>,
    processed_system: Arc<AtomicI32>,
    systems_names: Vec<String>,
}

impl ThreadedLoader {
    /// Queues the loading of every system.
    fn start(systems: Vec<SystemNode>) -> Self {
        let system_count = systems.len();
        let systems_names = systems.iter().map(|s| s.fullname.clone()).collect();
        let pool = ThreadPool::new();
        let slots = Arc::new(Mutex::new(
            (0..system_count)
                .map(|_| LoadedSystem(None))
                .collect::<Vec<_>>(),
        ));
        let processed_system = Arc::new(AtomicI32::new(0));

        for (current_system, system) in systems.into_iter().enumerate() {
            let slots = slots.clone();
            let processed_system = processed_system.clone();
            pool.queue_work_item(Box::new(move || {
                let loaded = LoadedSystem(SystemData::load_system(&system));
                slots.lock().unwrap_or_else(PoisonError::into_inner)[current_system] = loaded;
                processed_system.fetch_add(1, Ordering::SeqCst);
            }));
        }

        Self {
            pool,
            systems: slots,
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
                            px as f32 / (system_count + 1) as f32,
                            255,
                        );
                    }
                },
                10,
            );
        } else {
            self.pool.wait();
        }
        drop(self.pool);

        let loaded =
            std::mem::take(&mut *self.systems.lock().unwrap_or_else(PoisonError::into_inner));
        for LoadedSystem(p_system) in loaded {
            if let Some(p_system) = p_system {
                with_system_vector(|v| v.push(p_system));
            }
        }
    }
}

/// `writeExampleConfig`'s text.
const EXAMPLE_CONFIG: &str = "<!-- This is the EmulationStation Systems configuration file.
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
