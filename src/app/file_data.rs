//! Port of `es-app/src/FileData.{h,cpp}`: the tree of games and folders of
//! a system, and `CollectionFileData`, the entries of collection systems.
//!
//! # Ownership
//!
//! ES's `FileData*` is [`FileDataRef`] (`Rc<FileData>`). A folder owns its
//! children (`Rc`), a child points to its parent and to its system with
//! `Weak` links, so the tree has no reference cycle. What ES mutates after
//! construction (metadata, children, parent link, sort description) sits
//! behind `RefCell`s; keep those borrows short.
//!
//! ES's `delete file` is [`FileData::destroy`] (the destructor's
//! bookkeeping: unlink from the parent, drop from the filter index); the
//! memory is freed when the last `Rc` goes.
//!
//! # `CollectionFileData`
//!
//! ES derives `CollectionFileData` from `FileData` and overrides `getName`,
//! `refreshMetadata`, `getSourceFileData` and `getKey`. Here it is the same
//! struct with an optional [`CollectionData`] part (created by
//! [`FileData::new_collection`]); each of those methods checks
//! [`FileData::is_collection_file_data`] the way a virtual call would
//! dispatch. Everything else is shared, exactly like the C++ base class.
//!
//! # Size
//!
//! Systems hold thousands of games on the DE10-Nano, so what only folders
//! use (child lists, the by-file-name map, the filtered list and the sort
//! description) lives in a boxed [`FolderData`] that games don't allocate.

use std::cell::{Cell, Ref, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::{Rc, Weak};

use crate::app::collection_system_manager;
use crate::app::file_sorts::{self, SortContext, SortType};
use crate::app::meta_data::{FolderMetadata, GameMetadata, MetaDataList};
use crate::app::mister;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::{SystemData, SystemDataRef, SystemEnvironmentData};
use crate::core::backend::EventSource;
use crate::core::utils::{file_system_util, string_util, time_util};
use crate::core::{input_manager, mame_names, platform, scripting, settings, window};

/// `enum FileType`. The values are bits for
/// [`get_files_recursive`](FileData::get_files_recursive)'s mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum FileType {
    /// Cannot have children.
    Game = 1,
    Folder = 2,
    Placeholder = 3,
}

impl FileType {
    /// The value as a type mask bit (`GAME | FOLDER`).
    pub const fn mask(self) -> u32 {
        self as u32
    }
}

/// `enum FileChangeType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileChangeType {
    FileAdded,
    FileMetadataChanged,
    FileRemoved,
    FileSorted,
}

/// `FileData*` as held throughout ES.
pub type FileDataRef = Rc<FileData>;

/// What only folders use.
#[derive(Default)]
struct FolderData {
    children_by_filename: RefCell<HashMap<String, FileDataRef>>,
    children: RefCell<Vec<FileDataRef>>,
    filtered_children: RefCell<Vec<FileDataRef>>,
    sort_desc: RefCell<String>,
}

/// The `CollectionFileData` part of a [`FileData`].
pub struct CollectionData {
    source_file_data: FileDataRef,
    // needs to be updated when metadata changes
    collection_file_name: RefCell<String>,
    dirty: Cell<bool>,
}

/// `class FileData` (and `class CollectionFileData`, see the module
/// documentation): a tree node that holds information for a file.
pub struct FileData {
    r#type: FileType,
    path: String,
    env_data: Rc<SystemEnvironmentData>,
    system: Weak<SystemData>,
    parent: RefCell<Weak<FileData>>,
    folder: Option<Box<FolderData>>,
    collection: Option<Box<CollectionData>>,
    pub metadata: RefCell<MetaDataList>,
}

/// ES compares `FileData*` pointers (`IList::setCursor`, `remove`, cursor
/// stacks): two `FileData` are equal only if they are the same object, so
/// `FileDataRef == FileDataRef` is pointer identity.
impl PartialEq for FileData {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for FileData {}

thread_local! {
    /// What `getChildren()` / `getChildrenByFilename()` return for
    /// non-folders (always empty, never borrowed mutably).
    static NO_CHILDREN: &'static RefCell<Vec<FileDataRef>> = Box::leak(Box::default());
    static NO_CHILDREN_BY_FILENAME: &'static RefCell<HashMap<String, FileDataRef>> =
        Box::leak(Box::default());
}

/// `getDisplayName()` of a file of `system`: the file stem, translated
/// through MAME names for arcade and Neo Geo systems.
fn display_name(path: &str, system: &SystemData) -> String {
    let mut stem = file_system_util::get_stem(path);
    // ES's `mSystem && A || B` would dereference a null mSystem for B; the
    // system is never null here.
    if system.has_platform_id(PlatformId::Arcade) || system.has_platform_id(PlatformId::Neogeo) {
        stem = mame_names::get_real_name(&stem);
    }

    stem
}

impl FileData {
    /// `FileData(type, path, envData, system)`.
    pub fn new(
        r#type: FileType,
        path: &str,
        env_data: &Rc<SystemEnvironmentData>,
        system: &SystemDataRef,
    ) -> FileDataRef {
        // metadata is REALLY set in the constructor!
        let mut metadata = MetaDataList::new(if r#type == FileType::Game {
            GameMetadata
        } else {
            FolderMetadata
        });
        // metadata needs at least a name field (since that's what getName() will return)
        if metadata.get("name").is_empty() {
            metadata.set("name", display_name(path, system));
        }
        metadata.reset_changed_flag();

        Rc::new(Self {
            r#type,
            path: path.to_owned(),
            env_data: env_data.clone(),
            system: Rc::downgrade(system),
            parent: RefCell::new(Weak::new()),
            folder: (r#type == FileType::Folder).then(Box::default),
            collection: None,
            metadata: RefCell::new(metadata),
        })
    }

    /// `CollectionFileData(file, system)`: a clone of the file (of its
    /// source, if `file` is itself a collection entry) in another system.
    pub fn new_collection(file: &FileDataRef, system: &SystemDataRef) -> FileDataRef {
        let source = file.get_source_file_data();
        let base = FileData::new(
            source.get_type(),
            source.get_path(),
            &source.env_data,
            system,
        );
        let base = Rc::into_inner(base).expect("not shared yet");

        // we use this constructor to create a clone of the filedata, and change its system
        // (refreshMetadata(), then mParent = NULL; metadata = source metadata)
        let metadata = source.metadata.borrow().clone();
        Rc::new(Self {
            collection: Some(Box::new(CollectionData {
                source_file_data: source,
                collection_file_name: RefCell::new(String::new()),
                dirty: Cell::new(true),
            })),
            metadata: RefCell::new(metadata),
            ..base
        })
    }

    /// `~FileData()` / `~CollectionFileData()` (what `delete file` does
    /// besides freeing): unlinks the file from its parent and removes a
    /// game from its system's filter index.
    pub fn destroy(self: &Rc<Self>) {
        // need to remove collection file data at the collection object destructor
        if let Some(parent) = self.get_parent() {
            parent.remove_child(self);
        }

        if self.r#type == FileType::Game {
            if let Some(system) = self.system.upgrade() {
                system.get_index().borrow_mut().remove_from_index(self);
            }
        }

        if let Some(folder) = &self.folder {
            folder.children.borrow_mut().clear();
        }
    }

    /// Whether this is a `CollectionFileData`.
    pub fn is_collection_file_data(&self) -> bool {
        self.collection.is_some()
    }

    /// `getDisplayName()`: our best guess at the "real" name for this file
    /// (will attempt to perform MAME name translation).
    pub fn get_display_name(&self) -> String {
        display_name(&self.path, &self.get_system())
    }

    /// `getCleanName()`: as above, but also remove parenthesis.
    pub fn get_clean_name(&self) -> String {
        string_util::remove_parenthesis(&self.get_display_name())
    }

    /// `getThumbnailPath()`.
    pub fn get_thumbnail_path(&self) -> String {
        let md = self.metadata.borrow();
        let mut thumbnail = md.get("thumbnail").to_owned();

        // no thumbnail, try image
        if thumbnail.is_empty() {
            thumbnail = md.get("image").to_owned();

            // no image, try to use local image
            if thumbnail.is_empty() && settings::get_bool("LocalArt") {
                thumbnail = self.local_art("-image");
            }
        }

        thumbnail
    }

    /// The first of `<start path>/images/<display name><suffix>.png|.jpg`
    /// that exists (ES's `extList` loops), or `""`.
    fn local_art(&self, suffix: &str) -> String {
        let name = self.get_display_name();
        for ext in [".png", ".jpg"] {
            let path = format!("{}/images/{name}{suffix}{ext}", self.env_data.start_path);
            if file_system_util::exists(&path) {
                return path;
            }
        }
        String::new()
    }

    /// `getName()`. A collection entry shows its source's name, without
    /// parenthesis unless `CollectionsShowParenthesisData`, and with
    /// ` [SYSTEM]` when `CollectionShowSystemInfo`; it is computed again
    /// after [`refresh_metadata`](Self::refresh_metadata).
    pub fn get_name(&self) -> String {
        let Some(c) = &self.collection else {
            return self.metadata.borrow().get("name").to_owned();
        };

        if c.dirty.get() {
            let collections_show_parenthesis_data =
                settings::get_bool("CollectionsShowParenthesisData");

            let source_name = c.source_file_data.metadata.borrow().get("name").to_owned();
            let mut name = if !collections_show_parenthesis_data {
                string_util::remove_parenthesis(&source_name)
            } else {
                source_name
            };

            if settings::get_bool("CollectionShowSystemInfo") {
                name += " [";
                name += &string_util::to_upper(c.source_file_data.get_system().get_name());
                name += "]";
            }

            *c.collection_file_name.borrow_mut() = name;
            c.dirty.set(false);
        }

        c.collection_file_name.borrow().clone()
    }

    /// `getSortName()`.
    pub fn get_sort_name(&self) -> String {
        let md = self.metadata.borrow();
        if md.get("sortname").is_empty() {
            md.get("name").to_owned()
        } else {
            md.get("sortname").to_owned()
        }
    }

    /// `getType()`.
    pub fn get_type(&self) -> FileType {
        self.r#type
    }

    /// `getPath()`.
    pub fn get_path(&self) -> &str {
        &self.path
    }

    /// `getParent()`.
    pub fn get_parent(&self) -> Option<FileDataRef> {
        self.parent.borrow().upgrade()
    }

    /// `getChildrenByFilename()` (empty for games).
    pub fn get_children_by_filename(&self) -> Ref<'_, HashMap<String, FileDataRef>> {
        match &self.folder {
            Some(f) => f.children_by_filename.borrow(),
            None => NO_CHILDREN_BY_FILENAME.with(|c| *c).borrow(),
        }
    }

    /// `getChildren()` (empty for games).
    pub fn get_children(&self) -> Ref<'_, Vec<FileDataRef>> {
        match &self.folder {
            Some(f) => f.children.borrow(),
            None => NO_CHILDREN.with(|c| *c).borrow(),
        }
    }

    /// `getChildren().size() > 0`, without borrowing.
    fn has_children(&self) -> bool {
        self.folder
            .as_ref()
            .is_some_and(|f| !f.children.borrow().is_empty())
    }

    /// `getSystem()`.
    ///
    /// Panics if the system was dropped (a dangling `mSystem` in ES).
    pub fn get_system(&self) -> SystemDataRef {
        self.system
            .upgrade()
            .expect("FileData outlived its SystemData")
    }

    /// `getSystemEnvData()`.
    pub fn get_system_env_data(&self) -> &Rc<SystemEnvironmentData> {
        &self.env_data
    }

    /// `getVideoPath()`.
    pub fn get_video_path(&self) -> String {
        let mut video = self.metadata.borrow().get("video").to_owned();

        // no video, try to use local video
        if video.is_empty() && settings::get_bool("LocalArt") {
            let path = format!(
                "{}/images/{}-video.mp4",
                self.env_data.start_path,
                self.get_display_name()
            );
            if file_system_util::exists(&path) {
                video = path;
            }
        }

        video
    }

    /// `getMarqueePath()`.
    pub fn get_marquee_path(&self) -> String {
        let mut marquee = self.metadata.borrow().get("marquee").to_owned();

        // no marquee, try to use local marquee
        if marquee.is_empty() && settings::get_bool("LocalArt") {
            marquee = self.local_art("-marquee");
        }

        marquee
    }

    /// `getImagePath()`.
    ///
    /// ES quirk: unlike the other paths, the local image is looked up even
    /// when `LocalArt` is off.
    pub fn get_image_path(&self) -> String {
        let mut image = self.metadata.borrow().get("image").to_owned();

        // no image, try to use local image
        if image.is_empty() {
            image = self.local_art("-image");
        }

        image
    }

    /// `getChildrenListToDisplay()`: the children the filters of the
    /// system being viewed let through.
    pub fn get_children_list_to_display(&self) -> Ref<'_, Vec<FileDataRef>> {
        let Some(folder) = &self.folder else {
            return self.get_children();
        };

        let system = collection_system_manager::get_system_to_view(&self.get_system());
        let idx = system.get_index().borrow();
        if idx.is_filtered() {
            let mut filtered = folder.filtered_children.borrow_mut();
            filtered.clear();
            for it in folder.children.borrow().iter() {
                if idx.show_file(it) {
                    filtered.push(it.clone());
                }
            }
            drop(filtered);

            folder.filtered_children.borrow()
        } else {
            folder.children.borrow()
        }
    }

    /// `getFilesRecursive(typeMask, displayedOnly = false)`.
    ///
    /// ES quirk: `PLACEHOLDER` (3) matches both `GAME` and `FOLDER` masks.
    pub fn get_files_recursive(&self, type_mask: u32, displayed_only: bool) -> Vec<FileDataRef> {
        let mut out = Vec::new();
        let system = self.get_system();
        let idx = system.get_index().borrow();
        self.collect_files_recursive(type_mask, displayed_only, &idx, &mut out);
        out
    }

    fn collect_files_recursive(
        &self,
        type_mask: u32,
        displayed_only: bool,
        idx: &crate::app::file_filter_index::FileFilterIndex,
        out: &mut Vec<FileDataRef>,
    ) {
        for it in self.get_children().iter() {
            if it.get_type().mask() & type_mask != 0
                && (!displayed_only || !idx.is_filtered() || idx.show_file(it))
            {
                out.push(it.clone());
            }

            if it.has_children() {
                it.collect_files_recursive(type_mask, displayed_only, idx, out);
            }
        }
    }

    /// `addChild(file)`: error if this is not a folder.
    pub fn add_child(self: &Rc<Self>, file: &FileDataRef) {
        let folder = self.folder.as_ref().expect("addChild on a non-folder");
        debug_assert!(file.get_parent().is_none());

        let key = file.get_key();
        let mut by_filename = folder.children_by_filename.borrow_mut();
        if let std::collections::hash_map::Entry::Vacant(e) = by_filename.entry(key) {
            e.insert(file.clone());
            folder.children.borrow_mut().push(file.clone());
            *file.parent.borrow_mut() = Rc::downgrade(self);
        }
    }

    /// `removeChild(file)`: error if this is not a folder.
    pub fn remove_child(&self, file: &FileDataRef) {
        let folder = self.folder.as_ref().expect("removeChild on a non-folder");
        debug_assert!(
            file.get_parent()
                .is_some_and(|p| std::ptr::eq(Rc::as_ptr(&p), self))
        );
        folder
            .children_by_filename
            .borrow_mut()
            .remove(&file.get_key());
        let mut children = folder.children.borrow_mut();
        if let Some(i) = children.iter().position(|c| Rc::ptr_eq(c, file)) {
            *file.parent.borrow_mut() = Weak::new();
            children.remove(i);
            return;
        }

        // File somehow wasn't in our children.
        debug_assert!(false, "File somehow wasn't in our children.");
    }

    /// `isPlaceHolder()`.
    pub fn is_place_holder(&self) -> bool {
        self.r#type == FileType::Placeholder
    }

    /// `refreshMetadata()`: a collection entry copies its source's metadata
    /// again; nothing for a plain file.
    pub fn refresh_metadata(&self) {
        if let Some(c) = &self.collection {
            *self.metadata.borrow_mut() = c.source_file_data.metadata.borrow().clone();
            c.dirty.set(true);
        }
    }

    /// `getKey()`: the file name, or the full path of a collection entry.
    pub fn get_key(&self) -> String {
        if self.collection.is_some() {
            return self.get_full_path();
        }
        self.get_file_name()
    }

    /// `isArcadeAsset()`: a BIOS or device set of an arcade / Neo Geo
    /// system.
    pub fn is_arcade_asset(&self) -> bool {
        let stem = file_system_util::get_stem(&self.path);
        let system = self.get_system();
        (system.has_platform_id(PlatformId::Arcade) || system.has_platform_id(PlatformId::Neogeo))
            && (mame_names::is_bios(&stem) || mame_names::is_device(&stem))
    }

    /// `getFullPath()`.
    pub fn get_full_path(&self) -> String {
        self.path.clone()
    }

    /// `getFileName()`.
    pub fn get_file_name(&self) -> String {
        file_system_util::get_file_name(&self.path)
    }

    /// `getSourceFileData()`: the file itself, or the source of a
    /// collection entry.
    pub fn get_source_file_data(self: &Rc<Self>) -> FileDataRef {
        match &self.collection {
            Some(c) => c.source_file_data.clone(),
            None => self.clone(),
        }
    }

    /// `getSystemName()`: the name of the system the file belongs to (of
    /// the source's system for a collection entry).
    pub fn get_system_name(&self) -> String {
        match &self.collection {
            Some(c) => c.source_file_data.get_system_name(),
            None => self.get_system().get_name().to_owned(),
        }
    }

    /// `sort(comparator, ascending)`: stable sort of the children, then of
    /// every sub-folder.
    fn sort_with(&self, comparator: file_sorts::Comparator, ascending: bool, ctx: &SortContext) {
        let Some(folder) = &self.folder else {
            return;
        };

        {
            let mut children = folder.children.borrow_mut();
            let keys: Vec<_> = children.iter().map(|c| comparator.key(c, ctx)).collect();
            let mut order: Vec<u32> = (0..children.len() as u32).collect();
            if !ascending {
                // std::stable_sort(rbegin(), rend(), comparator)
                order.reverse();
            }
            file_sorts::stable_sort(&mut order, &mut |a, b| {
                file_sorts::key_less(&keys[*a as usize], &keys[*b as usize])
            });
            if !ascending {
                order.reverse();
            }
            let sorted: Vec<_> = order
                .iter()
                .map(|&i| children[i as usize].clone())
                .collect();
            *children = sorted;
        }

        let children = folder.children.borrow();
        let mut recurse = |it: &FileDataRef| {
            if it.has_children() {
                it.sort_with(comparator, ascending, ctx);
            }
        };
        if ascending {
            children.iter().for_each(&mut recurse);
        } else {
            children.iter().rev().for_each(&mut recurse);
        }
    }

    /// `sort(const SortType& type)`.
    pub fn sort(&self, sort_type: &SortType) {
        self.sort_with(
            sort_type.comparison_function,
            sort_type.ascending,
            &SortContext::new(),
        );
        if let Some(folder) = &self.folder {
            *folder.sort_desc.borrow_mut() = sort_type.description.to_owned();
        }
    }

    /// `getSortDescription()`.
    pub fn get_sort_description(&self) -> String {
        self.folder
            .as_ref()
            .map(|f| f.sort_desc.borrow().clone())
            .unwrap_or_default()
    }

    /// The strings `launchGame` substitutes in `<command>`: the expanded
    /// command, then `%ROM%`, `%BASENAME%` and the name (the
    /// `game-start` event arguments).
    pub fn launch_command(&self) -> LaunchCommand {
        let mut command = self.env_data.launch_command.clone();

        let rom = file_system_util::get_escaped_path(self.get_path());
        let basename = file_system_util::get_stem(self.get_path());
        let rom_raw = file_system_util::get_preferred_path(self.get_path());
        let name = self.get_name();

        command = string_util::replace(&command, "%ROM%", &rom);
        command = string_util::replace(&command, "%BASENAME%", &basename);
        command = string_util::replace(&command, "%ROM_RAW%", &rom_raw);

        LaunchCommand {
            command,
            rom,
            basename,
            name,
        }
    }

    /// `launchGame(window)`: runs the system's `<command>` (or, on a MiSTer
    /// with a `<mister>` spec, loads the core) with the UI released, then
    /// updates `playcount` / `lastplayed`.
    pub fn launch_game(self: &Rc<Self>) {
        log::info!("Attempting to launch game...");

        // MiSTer mode: a <mister> spec and the MiSTer framebuffer driver
        let mister_spec = self
            .env_data
            .mister
            .as_ref()
            .filter(|_| mister::framebuffer::is_mister());

        crate::core::audio_manager::deinit();
        crate::app::volume_control::deinit();
        let events = input_manager::deinit();
        window::deinit();
        let events = launch_platform::release(events, mister_spec.is_some());

        let LaunchCommand {
            command,
            rom,
            basename,
            name,
        } = self.launch_command();

        scripting::fire_event("game-start", &[&rom, &basename, &name]);

        let launched = match mister_spec {
            Some(spec) => launch_mister_core(spec, self.get_path()),
            None => {
                log::info!("\t{command}");
                let exit_code = platform::run_system_command(&command);

                if exit_code != 0 {
                    log::warn!("...launch terminated with nonzero exit code {exit_code}!");
                }
                true
            }
        };

        scripting::fire_event("game-end", &[]);

        let events = launch_platform::reacquire(events, mister_spec.is_some());
        window::init();
        if let Some(events) = events {
            input_manager::init(events);
        }
        crate::app::volume_control::init();
        window::normalize_next_update();

        // MiSTer: no statistics when the core did not start
        if !launched {
            return;
        }

        //update number of times the game has been launched

        let game_to_update = self.get_source_file_data();

        game_to_update.update_launch_statistics(time_util::now());
        collection_system_manager::refresh_collection_systems(&game_to_update);

        game_to_update.get_system().on_meta_data_save_point();
        crate::app::gamelist::save_to_gamelist_recovery(&game_to_update);
    }

    /// The `playcount` and `lastplayed` updates of `launchGame`.
    pub(crate) fn update_launch_statistics(&self, now: time_util::TimeT) {
        let mut md = self.metadata.borrow_mut();
        let times_played = md.get_int("playcount") + 1;
        md.set("playcount", (times_played as i64).to_string());

        //update last played time
        md.set(
            "lastplayed",
            time_util::DateTime::from_time(now).get_iso_string(),
        );
    }
}

/// What [`FileData::launch_command`] computes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    /// `<command>` with `%ROM%`, `%BASENAME%` and `%ROM_RAW%` replaced.
    pub command: String,
    /// `%ROM%`: the path escaped for the shell.
    pub rom: String,
    /// `%BASENAME%`: the file stem.
    pub basename: String,
    /// `getName()`.
    pub name: String,
}

/// The MiSTer replacement of `runSystemCommand(command)` (docs/MISTER.md):
/// load the core, then sleep until the menu core is back. Returns whether
/// the core started.
fn launch_mister_core(spec: &mister::spec::MisterSpec, path: &str) -> bool {
    match mister::launcher::launch(spec, Path::new(path)) {
        Ok(mister::launcher::LaunchOutcome::Started { core, .. }) => {
            log::info!("\tMiSTer core \"{core}\" running {path}");
            if let Err(e) = mister::launcher::wait_until_menu() {
                log::error!("MiSTer: waiting for the menu core failed: {e}");
            }
            true
        }
        Err(e) => {
            log::error!("...MiSTer launch of \"{path}\" failed: {e}");
            false
        }
    }
}

/// The platform half of a game launch: what ES gets from `SDL_Quit` /
/// `SDL_Init` inside `InputManager::deinit/init` and `Window::deinit/init`.
///
/// `es_main` registers one [`LaunchPlatform`] with [`set`] (desktop, SDL,
/// fbdev+evdev or MiSTer). [`FileData::launch_game`] calls
/// [`LaunchPlatform::release`] right after `InputManager` and `Window` are
/// deinitialized, and [`LaunchPlatform::reacquire`] right before
/// `Window::init`. Without a registered platform the event source is kept
/// and handed back to `InputManager::init` unchanged.
pub mod launch_platform {
    use super::*;

    /// See the [module documentation](self).
    pub trait LaunchPlatform {
        /// Release the display and input devices while the game runs.
        /// `events` is the event source `InputManager::deinit` shut down.
        /// `for_core` is true when a MiSTer core is about to load: the
        /// display platform is dropped and `FbOwner::release_for_core()`
        /// called (docs/MISTER.md, step 1).
        fn release(&mut self, events: Option<Box<dyn EventSource>>, for_core: bool);

        /// Get the screen back and recreate the platform (MiSTer:
        /// `FbOwner::acquire()` first, step 7), so that `Window::init()`
        /// finds its display; returns the event source for
        /// `InputManager::init`.
        fn reacquire(&mut self, for_core: bool) -> Option<Box<dyn EventSource>>;
    }

    thread_local! {
        static PLATFORM: RefCell<Option<Box<dyn LaunchPlatform>>> = const { RefCell::new(None) };
    }

    /// Registers the platform (replaces the previous one).
    pub fn set(platform: Box<dyn LaunchPlatform>) {
        PLATFORM.with(|p| *p.borrow_mut() = Some(platform));
    }

    /// Unregisters the platform.
    pub fn clear() -> Option<Box<dyn LaunchPlatform>> {
        PLATFORM.with(|p| p.borrow_mut().take())
    }

    /// Calls `f` with the platform taken out of the cell (it may call back
    /// into this module), or returns `None` when none is registered.
    fn with_platform<R>(f: impl FnOnce(&mut dyn LaunchPlatform) -> R) -> Option<R> {
        let mut platform = PLATFORM.with(|p| p.borrow_mut().take())?;
        let r = f(platform.as_mut());
        PLATFORM.with(|p| {
            let mut p = p.borrow_mut();
            if p.is_none() {
                *p = Some(platform);
            }
        });
        Some(r)
    }

    /// Hands `events` to the platform; returns them back when no platform
    /// is registered.
    pub(super) fn release(
        events: Option<Box<dyn EventSource>>,
        for_core: bool,
    ) -> Option<Box<dyn EventSource>> {
        let mut events = Some(events);
        with_platform(|p| p.release(events.take().flatten(), for_core));
        events.flatten()
    }

    /// The new event source (or `kept`, the one [`release`] returned, when
    /// no platform is registered).
    pub(super) fn reacquire(
        kept: Option<Box<dyn EventSource>>,
        for_core: bool,
    ) -> Option<Box<dyn EventSource>> {
        match with_platform(|p| p.reacquire(for_core)) {
            Some(events) => events,
            None => kept,
        }
    }
}

/// `getSortTypeFromString(desc)`: the sort type with this description,
/// `"name, ascending"` if none.
pub fn get_sort_type_from_string(desc: &str) -> SortType {
    // find it
    for sort in &file_sorts::SORT_TYPES {
        if sort.description == desc {
            return *sort;
        }
    }
    // if not found default to "name, ascending"
    file_sorts::SORT_TYPES[0]
}

#[cfg(test)]
mod identity_tests {
    use std::rc::Rc;

    use super::{FileData, FileType};
    use crate::app::system_data::{SystemData, SystemEnvironmentData};

    #[test]
    fn file_data_refs_compare_by_identity() {
        let _lock = crate::core::test_lock::lock();
        let env = Rc::new(SystemEnvironmentData::default());
        let system = SystemData::new("nes", "nes", env.clone(), "nes", true);
        let a = FileData::new(FileType::Game, "/roms/nes/a.nes", &env, &system);
        let b = FileData::new(FileType::Game, "/roms/nes/a.nes", &env, &system);
        assert!(a == a.clone());
        assert!(a != b);
    }
}
