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
//! # Batocera additions
//!
//! Re-implemented from Batocera's behavior (`docs/porting/batocera-launch.md`):
//! languages and regions from file names, the displayed list (folder view
//! modes, hidden games, favorites and folders on top), file names instead
//! of names, extended local art, emulators and cores per system and game,
//! the launch placeholders with the RetroArch options hook
//! ([`launch_options`]) and the players' controllers ([`controllers`]),
//! play time, exit code handling, the startup game and the deletion of
//! multi-file games.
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
use crate::app::file_sorts::{self, Comparator, SortContext, SortType};
use crate::app::lang_parser::LangInfo;
use crate::app::meta_data::{FolderMetadata, GameMetadata, MetaDataList};
use crate::app::mister;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::{SystemData, SystemDataRef, SystemEnvironmentData};
use crate::app::views::ui_mode_controller;
use crate::core::backend::EventSource;
use crate::core::utils::{file_system_util, string_util, time_util};
use crate::core::{
    gui_component, input_manager, mame_names, platform, scripting, settings, system_conf, window,
};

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

/// The extensions of local images (ES's `extList`).
const IMAGE_EXTENSIONS: &[&str] = &[".png", ".jpg"];

/// Whether the file starts with the PNG signature (one 8-byte read).
fn is_png_file(path: &str) -> bool {
    use std::io::Read;

    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    let mut header = [0u8; 8];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut header))
        .is_ok()
        && header == SIGNATURE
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
    ///
    /// Batocera, with `LocalArt` (D12): `images/<name>-thumb.png|.jpg`
    /// first (cached in the metadata), then the image,
    /// `images/<name>-image` and `images/<name>`.
    pub fn get_thumbnail_path(&self) -> String {
        let mut thumbnail = self.metadata.borrow().get("thumbnail").to_owned();

        // no thumbnail, try image
        if thumbnail.is_empty() {
            thumbnail = self.find_local_art("thumb", IMAGE_EXTENSIONS);
            self.cache_local_art("thumbnail", &thumbnail);

            if thumbnail.is_empty() {
                thumbnail = self.metadata.borrow().get("image").to_owned();
            }

            // no image, try to use local image
            if thumbnail.is_empty() {
                thumbnail = self.find_local_art("image", IMAGE_EXTENSIONS);
            }

            if thumbnail.is_empty() {
                thumbnail = self.find_local_art("", IMAGE_EXTENSIONS);
            }
        }

        thumbnail
    }

    /// The first of `<start path>/images/<display name><suffix>.png|.jpg`
    /// that exists (ES's `extList` loops), or `""`.
    fn local_art(&self, suffix: &str) -> String {
        let name = self.get_display_name();
        for ext in IMAGE_EXTENSIONS {
            let path = format!("{}/images/{name}{suffix}{ext}", self.env_data.start_path);
            if file_system_util::exists(&path) {
                return path;
            }
        }
        String::new()
    }

    /// Batocera's `findLocalArt(type, exts)` (D12): with `LocalArt`, the
    /// first existing `<start path>/images/<display name>-<kind><ext>`
    /// (`<display name><ext>` for an empty kind), also looking in
    /// `<start path>/videos/` for `<display name>-video<ext>` and
    /// `<display name><ext>` when `kind` is `video`; `""` otherwise.
    fn find_local_art(&self, kind: &str, extensions: &[&str]) -> String {
        if !settings::get_bool("LocalArt") {
            return String::new();
        }

        let name = self.get_display_name();
        let start = &self.env_data.start_path;
        let dash = if kind.is_empty() { "" } else { "-" };
        for ext in extensions {
            let path = format!("{start}/images/{name}{dash}{kind}{ext}");
            if file_system_util::exists(&path) {
                return path;
            }

            if kind == "video" {
                for path in [
                    format!("{start}/videos/{name}-{kind}{ext}"),
                    format!("{start}/videos/{name}{ext}"),
                ] {
                    if file_system_util::exists(&path) {
                        return path;
                    }
                }
            }
        }

        String::new()
    }

    /// Batocera keeps a local art path it found in the metadata, so the
    /// next lookup does not `stat` again (and the gamelist records it).
    fn cache_local_art(&self, key: &str, path: &str) {
        if !path.is_empty() {
            self.metadata.borrow_mut().set(key, path.to_owned());
        }
    }

    /// `getShowFilenames()` of the file's system (V5): `ShowFilenames`, or
    /// its `<system>.ShowFilenames` override.
    fn show_filenames(&self) -> bool {
        self.system.upgrade().is_some_and(|system| {
            system_conf::system_bool_setting(system.get_name(), "ShowFilenames")
        })
    }

    /// `getName()`. A collection entry shows its source's name, without
    /// parenthesis unless `CollectionsShowParenthesisData`, and with
    /// ` [SYSTEM]` when `CollectionShowSystemInfo`; it is computed again
    /// after [`refresh_metadata`](Self::refresh_metadata).
    ///
    /// Batocera (V5): with `ShowFilenames` (or `<system>.ShowFilenames`)
    /// on, a game or sub-folder shows its file name
    /// ([`get_display_name`](Self::get_display_name)); a collection entry
    /// follows its source's system.
    pub fn get_name(&self) -> String {
        let Some(c) = &self.collection else {
            if self.r#type != FileType::Placeholder
                && self.parent.borrow().strong_count() > 0
                && self.show_filenames()
            {
                return self.get_display_name();
            }
            return self.metadata.borrow().get("name").to_owned();
        };

        if c.dirty.get() {
            let collections_show_parenthesis_data =
                settings::get_bool("CollectionsShowParenthesisData");

            let source_name = c.source_file_data.get_name();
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
    ///
    /// Batocera, with `LocalArt` (D12): also `videos/<name>-video.mp4` and
    /// `videos/<name>.mp4`; a found path is cached in the metadata.
    pub fn get_video_path(&self) -> String {
        let mut video = self.metadata.borrow().get("video").to_owned();

        // no video, try to use local video
        if video.is_empty() {
            video = self.find_local_art("video", &[".mp4"]);
            self.cache_local_art("video", &video);
        }

        video
    }

    /// `getMarqueePath()`.
    ///
    /// Batocera (D12): a local marquee is cached in the metadata.
    pub fn get_marquee_path(&self) -> String {
        let mut marquee = self.metadata.borrow().get("marquee").to_owned();

        // no marquee, try to use local marquee
        if marquee.is_empty() {
            marquee = self.find_local_art("marquee", IMAGE_EXTENSIONS);
            self.cache_local_art("marquee", &marquee);
        }

        marquee
    }

    /// `getImagePath()`.
    ///
    /// ES quirk: unlike the other paths, the local image is looked up even
    /// when `LocalArt` is off.
    ///
    /// Batocera (D12): a `.png` game (or a PNG `.p8` cart of `pico8`) is
    /// its own image; with `LocalArt`, `images/<name>.png|.jpg` is tried
    /// too and a found local image is cached in the metadata.
    pub fn get_image_path(&self) -> String {
        let mut image = self.metadata.borrow().get("image").to_owned();

        // no image, try to use local image
        if image.is_empty() {
            if self.r#type == FileType::Game {
                let ext = string_util::to_lower(&file_system_util::get_extension(&self.path));
                // .p8 carts can be PNG carts with a .p8 name, or plain text
                // carts that can't be shown as an image
                if ext == ".png"
                    || (ext == ".p8"
                        && self.get_system_name() == "pico8"
                        && is_png_file(&self.path))
                {
                    return self.path.clone();
                }
            }

            image = self.local_art("-image");

            if image.is_empty() {
                image = self.find_local_art("", IMAGE_EXTENSIONS);
            }

            if settings::get_bool("LocalArt") {
                self.cache_local_art("image", &image);
            }
        }

        image
    }

    /// `getChildrenListToDisplay()`: the children the filters of the
    /// system being viewed let through.
    ///
    /// Batocera's additions ([`DisplayOptions`]): hidden games left out
    /// unless `ShowHiddenFiles` (F13); the folder view mode (V6: `never`
    /// lists the games of every sub-folder, sorted like the system,
    /// `having multiple games` shows the game of a one-game folder in its
    /// place); favorites (F4) and folders (F5) on top. The order of
    /// [`get_children`](Self::get_children) (what `sort` produced) is not
    /// changed.
    ///
    /// The list is rebuilt on each call (in a buffer the folder keeps), as
    /// ES does when a filter is active: one pointer per displayed entry.
    pub fn get_children_list_to_display(&self) -> Ref<'_, Vec<FileDataRef>> {
        let Some(folder) = &self.folder else {
            return self.get_children();
        };

        let own_system = self.get_system();
        let system = collection_system_manager::get_system_to_view(&own_system);
        let idx = system.get_index().borrow();
        let filtered = idx.is_filtered();
        let options = DisplayOptions::of(&own_system);
        if !filtered && options.is_plain() {
            return folder.children.borrow();
        }

        let children = folder.children.borrow();
        let flatten = options.folder_view_mode == FolderViewMode::Never
            && children.iter().any(|c| c.get_type() == FileType::Folder);
        let flat;
        let items: &[FileDataRef] = if flatten {
            flat = self.get_files_recursive(FileType::Game.mask(), false);
            &flat
        } else {
            &children
        };

        let mut out = folder.filtered_children.borrow_mut();
        out.clear();
        for it in items {
            if !options.show_hidden && it.is_hidden() {
                continue;
            }

            if filtered && !idx.show_file(it) {
                continue;
            }

            if it.get_type() == FileType::Folder
                && options.folder_view_mode == FolderViewMode::HavingMultipleGames
            {
                if !it.has_children() {
                    continue;
                }

                if let Some(game) = it.find_unique_game_for_folder(options.show_hidden) {
                    if filtered && !idx.show_file(&game) {
                        continue;
                    }
                    out.push(game);
                    continue;
                }
            }

            out.push(it.clone());
        }
        drop(children);

        if flatten {
            // the games of the sub-folders, sorted like the system
            let sort_type = own_system
                .root_folder_opt()
                .map(|root| get_sort_type_from_string(&root.get_sort_description()))
                .unwrap_or(file_sorts::SORT_TYPES[0]);
            sort_files(
                &mut out,
                sort_type.comparison_function,
                sort_type.ascending,
                &SortContext::new(),
            );
        }

        if options.favorites_first || options.folders_first {
            // stable: the sort order is kept inside each group
            out.sort_by_key(|f| {
                (
                    options.favorites_first && !f.is_favorite(),
                    options.folders_first && f.get_type() != FileType::Folder,
                )
            });
        }
        drop(out);

        folder.filtered_children.borrow()
    }

    /// `getHidden()`: the `hidden` metadata is `true`.
    pub fn is_hidden(&self) -> bool {
        self.metadata.borrow().get_opt("hidden") == Some("true")
    }

    /// `getFavorite()`: the `favorite` metadata is `true`.
    pub fn is_favorite(&self) -> bool {
        self.metadata.borrow().get_opt("favorite") == Some("true")
    }

    /// `findUniqueGameForFolder()`: the only game (hidden ones left out
    /// unless `show_hidden`) of this folder and its sub-folders, if it has
    /// exactly one.
    fn find_unique_game_for_folder(&self, show_hidden: bool) -> Option<FileDataRef> {
        let mut found = None;
        for game in self.get_files_recursive(FileType::Game.mask(), false) {
            if !show_hidden && game.is_hidden() {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(game);
        }
        found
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

        sort_files(
            &mut folder.children.borrow_mut(),
            comparator,
            ascending,
            ctx,
        );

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

    // Batocera: emulators, cores and game options (E1, D9) ---------------

    /// The file a collection entry stands for (`getSourceFileData()`).
    fn source(&self) -> &FileData {
        match &self.collection {
            Some(c) => &c.source_file_data,
            None => self,
        }
    }

    /// `getConfigurationName()`: `<system>["<file name>"]`, the prefix of
    /// the game's own option keys (the source game's system).
    pub fn get_configuration_name(&self) -> String {
        system_conf::configuration_name(&self.source().get_system_name(), &self.path)
    }

    /// `getCurrentGameSetting(name)`: the game's value of an option, else
    /// its system's, else the global one.
    pub fn get_current_game_setting(&self, name: &str) -> String {
        system_conf::get_current_game_setting(&self.source().get_system_name(), &self.path, name)
    }

    /// `getEmulator(resolveDefault)`: the game's emulator
    /// (`<system>["<file>"].emulator`, when the system has it), else, with
    /// `resolve_default`, the system's ([`system_emulator`]).
    pub fn get_emulator(&self, resolve_default: bool) -> String {
        let system = self.source().get_system();
        self.emulator_in(emulators_of(&system), resolve_default)
    }

    /// `getCore(resolveDefault)`: the game's core
    /// (`<system>["<file>"].core`, when its emulator has it), else, with
    /// `resolve_default`, the system's core when it belongs to the game's
    /// emulator, else that emulator's default core.
    pub fn get_core(&self, resolve_default: bool) -> String {
        let system = self.source().get_system();
        self.core_in(emulators_of(&system), resolve_default)
    }

    /// `setEmulator(value)`: `""` or `auto` removes the game's choice.
    pub fn set_emulator(&self, value: &str) {
        system_conf::set(
            &format!("{}.emulator", self.get_configuration_name()),
            value,
        );
    }

    /// `setCore(value)`: `""` or `auto` removes the game's choice.
    pub fn set_core(&self, value: &str) {
        system_conf::set(&format!("{}.core", self.get_configuration_name()), value);
    }

    /// [`get_emulator`](Self::get_emulator) among `emulators`.
    fn emulator_in(&self, emulators: &[EmulatorData], resolve_default: bool) -> String {
        let mut emulator = system_conf::get(&format!("{}.emulator", self.get_configuration_name()));
        if emulator == "auto" || !emulators.iter().any(|e| e.name == emulator) {
            emulator.clear();
        }

        if resolve_default && emulator.is_empty() {
            emulator = system_emulator(&self.source().get_system_name(), emulators, true);
        }

        emulator
    }

    /// [`get_core`](Self::get_core) among `emulators`.
    fn core_in(&self, emulators: &[EmulatorData], resolve_default: bool) -> String {
        let emulator = self.emulator_in(emulators, true);
        let cores = emulators
            .iter()
            .find(|e| e.name == emulator)
            .map_or(&[][..], |e| &e.cores);

        let mut core = system_conf::get(&format!("{}.core", self.get_configuration_name()));
        if core == "auto" || !cores.iter().any(|c| c.name == core) {
            core.clear();
        }

        if resolve_default && core.is_empty() {
            // Batocera bug fixed: Batocera took the system's core even when
            // the game has its own emulator that lacks it
            let system_core = system_core(&self.source().get_system_name(), emulators, true);
            core = if cores.iter().any(|c| c.name == system_core) {
                system_core
            } else {
                default_core(emulators, &emulator)
            };
        }

        core
    }

    /// `isExtensionCompatible()`: false when the game's extension is in the
    /// `incompatible_extensions` of its emulator or core (E3).
    pub fn is_extension_compatible(&self) -> bool {
        let system = self.source().get_system();
        let emulators = emulators_of(&system);
        if emulators.is_empty() {
            return true;
        }
        let extension = string_util::to_lower(&file_system_util::get_extension(&self.path));
        let emulator = self.emulator_in(emulators, true);
        let core = self.core_in(emulators, true);
        is_extension_compatible_in(emulators, &emulator, &core, &extension)
    }

    // Launching ------------------------------------------------------------

    /// What the `game-start` event receives (`%ROM%`, `%BASENAME%`, the
    /// name), without a command.
    fn launch_event_args(&self) -> LaunchCommand {
        LaunchCommand {
            command: String::new(),
            rom: file_system_util::get_escaped_path(self.get_path()),
            basename: file_system_util::get_stem(self.get_path()),
            name: self.get_name(),
        }
    }

    /// The strings `launchGame` substitutes in `<command>`: the expanded
    /// command, then `%ROM%`, `%BASENAME%` and the name (the
    /// `game-start` event arguments).
    ///
    /// Batocera's `getlaunchCommand`: the command of the game's emulator
    /// and core (E1), and the placeholders listed in [`expand_command`].
    pub fn launch_command(&self) -> LaunchCommand {
        self.launch_command_in(true, LAUNCH_TEMP_DIR)
    }

    /// [`launch_command`](Self::launch_command) writing its files in
    /// `temp_dir`; `%CONTROLLERSCONFIG%` is kept as is without
    /// `include_controllers` (the startup game resolves it at boot).
    fn launch_command_in(&self, include_controllers: bool, temp_dir: &str) -> LaunchCommand {
        let LaunchCommand {
            rom,
            basename,
            name,
            ..
        } = self.launch_event_args();

        let source = self.source();
        let system = source.get_system();
        let emulators = emulators_of(&system);
        let emulator = self.emulator_in(emulators, true);
        let core = self.core_in(emulators, true);
        let template = emulator_command(emulators, &self.env_data.launch_command, &emulator, &core);

        let rom_raw = file_system_util::get_preferred_path(self.get_path());
        let command = expand_command(template, |key| {
            Some(match key {
                "ROM" => rom.clone(),
                "BASENAME" => basename.clone(),
                "ROM_RAW" => rom_raw.clone(),
                "SYSTEM" => system.get_name().to_owned(),
                "EMULATOR" => emulator.clone(),
                "CORE" => core.clone(),
                "HOME" => file_system_util::get_home_path(),
                "GAMENAME" => format_command_line_argument(&source.get_name()),
                "SYSTEMNAME" => format_command_line_argument(system.get_full_name()),
                "GAMEINFOXML" => write_game_info_xml(source, &format!("{temp_dir}/game.xml")),
                "CONTROLLERSCONFIG" if include_controllers => {
                    controllers::configure_emulators(temp_dir)
                }
                // netplay is not supported: Batocera's empty value
                "NETPLAY" => String::new(),
                "APPENDCONFIG" => {
                    let context = launch_options::LaunchContext {
                        game: source,
                        system: system.get_name(),
                        emulator: &emulator,
                        core: &core,
                    };
                    launch_options::append_config_argument(&context, temp_dir)
                }
                _ => {
                    let option = key.strip_prefix("OPTION:")?;
                    self.get_current_game_setting(option)
                }
            })
        });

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
    ///
    /// Batocera: the command is built before the UI is released (it reads
    /// the controllers); the statistics change only when the game exited
    /// with code 0 (E9), the play time is added for sessions of 10 seconds
    /// or more (D10); exit codes 200 to 300 show an error popup (E8).
    /// Returns whether the game exited with code 0.
    pub fn launch_game(self: &Rc<Self>) -> bool {
        log::info!("Attempting to launch game...");

        // MiSTer mode: a <mister> spec and the MiSTer framebuffer driver
        let mister_spec = self
            .env_data
            .mister
            .as_ref()
            .filter(|_| mister::framebuffer::is_mister());

        // no RetroArch options nor command in MiSTer mode: the core choice
        // goes through the MGL
        let (args, core) = match mister_spec {
            Some(_) => (self.launch_event_args(), self.get_core(true)),
            None => (self.launch_command(), String::new()),
        };
        let LaunchCommand {
            command,
            rom,
            basename,
            name,
        } = args;
        if mister_spec.is_none() && command.is_empty() {
            return false;
        }

        crate::core::audio_manager::deinit();
        crate::app::volume_control::deinit();
        let events = input_manager::deinit();
        window::deinit();
        let events = launch_platform::release(events, mister_spec.is_some());

        scripting::fire_event("game-start", &[&rom, &basename, &name]);

        let start = time_util::now();
        let exit_code = match mister_spec {
            Some(spec) => launch_mister_core(spec, self.get_path(), &core),
            None => {
                log::info!("\t{command}");
                let exit_code = exit_code_of(platform::run_system_command(&command));

                if exit_code != 0 {
                    log::warn!("...launch terminated with nonzero exit code {exit_code}!");
                }
                exit_code
            }
        };
        let elapsed = time_util::now() - start;

        scripting::fire_event("game-end", &[]);

        let events = launch_platform::reacquire(events, mister_spec.is_some());
        window::init();
        if let Some(events) = events {
            input_manager::init(events);
        }
        crate::app::volume_control::init();
        window::normalize_next_update();

        //update number of times the game has been launched
        if exit_code == 0 {
            let game_to_update = self.get_source_file_data();

            game_to_update.update_launch_statistics(time_util::now());
            game_to_update.add_game_time(elapsed);
            collection_system_manager::refresh_collection_systems(&game_to_update);

            game_to_update.get_system().on_meta_data_save_point();
            crate::app::gamelist::save_to_gamelist_recovery(&game_to_update);
        }

        if (200..=300).contains(&exit_code) {
            let message = get_message_from_exit_code(exit_code, LAUNCH_TEMP_DIR);
            window::push_gui(gui_component::make(
                crate::core::guis::gui_msg_box::GuiMsgBox::new(&format!(
                    "AN ERROR OCCURRED:\n{message}"
                )),
            ));
        }

        exit_code == 0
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

    /// Batocera's play time (D10): a session of `elapsed` seconds is added
    /// to `gametime` when it lasted 10 seconds or more (a shorter one is
    /// probably a loading problem).
    pub(crate) fn add_game_time(&self, elapsed: time_util::TimeT) {
        if elapsed < 10 {
            return;
        }
        let mut md = self.metadata.borrow_mut();
        let game_time = i64::from(md.get_int("gametime")) + elapsed;
        md.set("gametime", game_time.to_string());
    }

    /// The launch splash of the game (E13): its image and name, shown by
    /// the window while the launch effect plays (`ViewController::launch`
    /// calls it before the effect).
    pub fn show_launch_splash(&self) {
        window::set_custom_splash_screen(&self.get_image_path(), &self.get_name());
    }

    // Batocera: startup game (E10) -------------------------------------------

    /// Whether this game is launched at startup.
    pub fn is_startup_game(&self) -> bool {
        system_conf::get(STARTUP_GAME_PATH_KEY) == self.path
    }

    /// LAUNCH THIS GAME AT STARTUP: on, stores the game and the command
    /// [`launch_startup_game`](crate::app::es_main) runs at boot (on a
    /// MiSTer, the MGL to load, written to
    /// `~/.emulationstation/bootgame.mgl`); off, clears them when this game
    /// is the startup game. The caller saves the settings.
    pub fn set_startup_game(&self, on: bool) {
        if on {
            let command = self.startup_command();
            system_conf::set(STARTUP_GAME_PATH_KEY, &self.path);
            system_conf::set(STARTUP_GAME_CMD_KEY, &command);
        } else if self.is_startup_game() {
            clear_startup_game();
        }
    }

    /// The command stored for the startup game.
    fn startup_command(&self) -> String {
        let mister_spec = self
            .env_data
            .mister
            .as_ref()
            .filter(|_| mister::framebuffer::is_mister());
        let Some(spec) = mister_spec else {
            return self.launch_command_in(false, LAUNCH_TEMP_DIR).command;
        };

        let file = format!(
            "{}/.emulationstation/bootgame.mgl",
            file_system_util::get_home_path()
        );
        let core = self.get_core(true);
        match mister::launcher::prepare_startup(
            spec,
            Path::new(&self.path),
            &core,
            Path::new(&file),
        ) {
            Ok(target) => format!("{MISTER_STARTUP_PREFIX}{}", target.display()),
            Err(e) => {
                log::error!(
                    "MiSTer: cannot prepare the startup game \"{}\": {e}",
                    self.path
                );
                String::new()
            }
        }
    }

    // Batocera: languages and regions (D8) -----------------------------------

    /// `detectLanguageAndRegion(overWrite)`: the `lang` and `region`
    /// metadata of a game from the tags of its file name, unless one is
    /// already set (or with `overwrite`). Lean: the values stay in memory,
    /// the gamelist is not marked changed (Batocera rewrote every
    /// gamelist); a caller persisting them (REDETECT, D21) marks it.
    pub fn detect_language_and_region(&self, overwrite: bool) {
        if self.r#type != FileType::Game || self.get_system().is_collection() {
            return;
        }

        {
            let md = self.metadata.borrow();
            if !overwrite && (!md.get("lang").is_empty() || !md.get("region").is_empty()) {
                return;
            }
        }

        let info = LangInfo::parse(&self.path, Some(&self.get_system()));
        let mut md = self.metadata.borrow_mut();
        let was_changed = md.was_changed();
        if !info.languages.is_empty() {
            md.set("lang", info.get_language_string());
        }
        if !info.region.is_empty() {
            md.set("region", info.region);
        }
        if !was_changed {
            md.reset_changed_flag();
        }
    }

    // Batocera: game files (G-3) ---------------------------------------------

    /// `hasContentFiles()`: a `.m3u`, `.cue`, `.ccd` or `.gdi` game of a
    /// system that lists other extensions too (its members are games of
    /// their own otherwise).
    pub fn has_content_files(&self) -> bool {
        let ext = string_util::to_lower(&file_system_util::get_extension(&self.path));
        if !matches!(ext.as_str(), ".m3u" | ".cue" | ".ccd" | ".gdi") {
            return false;
        }
        let env = &self.source().env_data;
        env.search_extensions
            .iter()
            .any(|e| string_util::to_lower(e) == ext)
            && env.search_extensions.len() > 1
    }

    /// `getContentFiles()`: the files a multi-file game is made of (the
    /// files of a directory game, the tracks of a `.cue` / `.gdi`, the
    /// `.cue/.img/.bin/.sub` of a `.ccd`, the discs of a `.m3u`), sorted.
    pub fn get_content_files(&self) -> std::collections::BTreeSet<String> {
        let mut files = std::collections::BTreeSet::new();
        if self.path.is_empty() {
            return files;
        }

        if file_system_util::is_directory(&self.path) {
            for file in file_system_util::get_dir_content(&self.path, true) {
                files.insert(file);
            }
        } else if self.has_content_files() {
            content_files_of(&self.path, &mut files);
        }

        files
    }

    /// Batocera's `deleteGameFiles()` for the game itself: removes the game
    /// file and the files it is made of (G-3), or the whole folder of a
    /// directory game. The media are left to the caller, which keeps ES's
    /// check for media shared with another game.
    pub fn delete_game_files(&self) {
        if self.r#type != FileType::Game {
            return;
        }

        let path = &self.path;
        if path.is_empty() || self.env_data.start_path == *path {
            return;
        }

        if file_system_util::is_directory(path) {
            if let Err(e) = std::fs::remove_dir_all(path) {
                log::error!("Error deleting \"{path}\": {e}");
            }
            return;
        }

        let content = self.get_content_files();
        file_system_util::remove_file(path);
        for file in &content {
            file_system_util::remove_file(file);
        }
    }
}

/// What [`FileData::launch_command`] computes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    /// `<command>` with its placeholders replaced.
    pub command: String,
    /// `%ROM%`: the path escaped for the shell.
    pub rom: String,
    /// `%BASENAME%`: the file stem.
    pub basename: String,
    /// `getName()`.
    pub name: String,
}

/// Where launches write the files their command refers to
/// (`%GAMEINFOXML%`, `%CONTROLLERSCONFIG%`, `%APPENDCONFIG%`, the error
/// message of exit codes 250 and 299).
const LAUNCH_TEMP_DIR: &str = "/tmp";

/// The system configuration key of the startup game's path (E10).
pub const STARTUP_GAME_PATH_KEY: &str = "global.bootgame.path";
/// The system configuration key of the startup game's command (E10).
pub const STARTUP_GAME_CMD_KEY: &str = "global.bootgame.cmd";
/// A startup command that is a MiSTer `load_core` target, not a shell
/// command: `mister:<MGL or MRA path>`.
pub const MISTER_STARTUP_PREFIX: &str = "mister:";

/// STOP LAUNCHING THIS GAME AT STARTUP. The caller saves the settings.
pub fn clear_startup_game() {
    system_conf::set(STARTUP_GAME_PATH_KEY, "");
    system_conf::set(STARTUP_GAME_CMD_KEY, "");
}

/// Expands the `%NAME%` placeholders of a `<command>` in one pass: `value`
/// gives the text of a placeholder, `None` for an unknown one (kept as
/// is). A replaced value is never scanned again.
///
/// The placeholders of [`FileData::launch_command`]:
///
/// | Placeholder | Value |
/// |---|---|
/// | `%ROM%`, `%BASENAME%`, `%ROM_RAW%` | ES's |
/// | `%SYSTEM%`, `%SYSTEMNAME%` | the system's name, its full name (quoted when it has spaces) |
/// | `%EMULATOR%`, `%CORE%` | the game's emulator and core (E1, D9) |
/// | `%HOME%` | the home folder |
/// | `%GAMENAME%` | the game's name (quoted when it has spaces) |
/// | `%GAMEINFOXML%` | `/tmp/game.xml`, the game written as a one-entry gamelist |
/// | `%CONTROLLERSCONFIG%` | the players' controllers (E12), see [`controllers`] |
/// | `%NETPLAY%` | nothing (netplay is not supported) |
/// | `%OPTION:<name>%` | the game's value of an option (game, system, then `global.`) |
/// | `%APPENDCONFIG%` | `--appendconfig <file>` with the game's RetroArch options, see [`launch_options`] |
///
/// ES bug fixed: ES replaced its placeholders one after the other, so a
/// path holding `%BASENAME%` was expanded again.
pub fn expand_command(template: &str, mut value: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(template.len() + 64);
    let mut rest = template;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            out.push_str(&rest[start..]);
            return out;
        };
        match value(&after[..end]) {
            Some(v) => {
                out.push_str(&v);
                rest = &after[end + 1..];
            }
            None => {
                // not a placeholder: its closing '%' may open the next one
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `formatCommandLineArgument(name)`: `"` escaped, the whole quoted when
/// it has a space.
fn format_command_line_argument(name: &str) -> String {
    let escaped = name.replace('"', "\\\"");
    if name.contains(' ') {
        format!("\"{escaped}\"")
    } else {
        escaped
    }
}

/// `saveToXml(game, file, fullPaths)` for `%GAMEINFOXML%`: the game as a
/// one-entry gamelist with absolute paths; the escaped file path, or `""`
/// (and no file) when the game has nothing but its default name.
fn write_game_info_xml(game: &FileData, file: &str) -> String {
    use crate::app::meta_data::XmlForm;
    use crate::core::utils::xml_writer::Document;

    let mut doc = Document::new();
    let root = doc.append_child("gameList");
    let node = root.append_child(if game.get_type() == FileType::Game {
        "game"
    } else {
        "folder"
    });
    {
        let md = game.metadata.borrow();
        for decl in md.get_mdd() {
            let value = md.get(decl.key);
            if value != decl.default_value {
                node.append_child(decl.key).set_text(value);
            }
        }
        for (decl, value) in md.sparse_values() {
            match decl.xml {
                XmlForm::Element => {
                    node.append_child(decl.key).set_text(value);
                }
                XmlForm::Attribute => {
                    node.append_attribute(decl.key, value);
                }
                XmlForm::InMemory => {}
            }
        }
    }

    let only_default_name = node.children.len() == 1
        && node.attributes.is_empty()
        && node
            .child("name")
            .is_some_and(|n| n.text() == game.get_display_name());
    if only_default_name {
        file_system_util::remove_file(file);
        return String::new();
    }
    node.prepend_child("path").set_text(game.get_path());

    match file_system_util::write_file_atomic(file, doc.save().as_bytes()) {
        Ok(()) => file_system_util::get_escaped_path(file),
        Err(e) => {
            log::error!("Error saving metadata to \"{file}\": {e}");
            String::new()
        }
    }
}

/// The exit code of a `system()` wait status: the process's exit code,
/// `128 + signal` when a signal ended it, `-1` when it did not run.
fn exit_code_of(status: i32) -> i32 {
    if status == -1 {
        -1
    } else if libc::WIFEXITED(status) {
        libc::WEXITSTATUS(status)
    } else if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        status
    }
}

/// `getMessageFromExitCode(exitCode)` (E8): the error popup's text. 250
/// and 299 show `<temp_dir>/launch_error.log` (written by the launcher
/// script, removed once read) when it has text.
fn get_message_from_exit_code(exit_code: i32, temp_dir: &str) -> String {
    match exit_code {
        200 => return "THE EMULATOR EXITED UNEXPECTEDLY".to_owned(),
        201 => return "BAD COMMAND LINE ARGUMENTS".to_owned(),
        202 => return "INVALID CONFIGURATION".to_owned(),
        203 => return "UNKNOWN EMULATOR".to_owned(),
        204 => return "EMULATOR IS MISSING".to_owned(),
        205 => return "CORE IS MISSING".to_owned(),
        250 | 299 => {
            let file = format!("{temp_dir}/launch_error.log");
            if let Ok(message) = std::fs::read_to_string(&file) {
                let _ = std::fs::remove_file(&file);
                if !message.is_empty() {
                    return message;
                }
            }
        }
        _ => {}
    }
    // Batocera bug fixed: "UKNOWN"
    format!("UNKNOWN ERROR : {exit_code}")
}

/// The files of a `.cue`, `.ccd`, `.m3u` or `.gdi` game at `path`.
fn content_files_of(path: &str, files: &mut std::collections::BTreeSet<String>) {
    let dir = file_system_util::get_parent(path);
    let ext = string_util::to_lower(&file_system_util::get_extension(path));
    let read = || std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned());

    match ext.as_str() {
        ".cue" => {
            let Ok(text) = read() else { return };
            for line in text.lines().filter(|l| l.starts_with("FILE")) {
                let tokens = command_tokens(line);
                if tokens.len() > 1 {
                    files.insert(format!("{dir}/{}", tokens[1]));
                }
            }
        }
        ".ccd" => {
            let stem = file_system_util::get_stem(path);
            for ext in [".cue", ".img", ".bin", ".sub"] {
                files.insert(format!("{dir}/{stem}{ext}"));
            }
        }
        ".m3u" => {
            let Ok(text) = read() else { return };
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let line = line.replace('\\', "/");
                if file_system_util::is_absolute(&line) {
                    files.insert(file_system_util::get_generic_path(&line));
                } else {
                    files.insert(file_system_util::get_canonical_path(&format!(
                        "{dir}/{line}"
                    )));
                }
            }
        }
        ".gdi" => {
            let Ok(text) = read() else { return };
            for line in text.lines() {
                let tokens = command_tokens(line);
                if tokens.len() > 5 && tokens[4].contains('.') {
                    files.insert(format!("{dir}/{}", tokens[4]));
                }
            }
        }
        _ => {}
    }
}

/// Batocera's `getTokens`: the words of a line, `"..."` keeping spaces.
fn command_tokens(line: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut in_string = false;
    let mut start = 0;
    for (i, c) in line.char_indices() {
        match c {
            '"' => {
                // a closing quote ends a token; text glued before an
                // opening one is dropped (Batocera)
                if in_string && i > start {
                    tokens.push(&line[start..i]);
                }
                start = i + 1;
                in_string = !in_string;
            }
            ' ' | '\t' | '\r' | '\n' if !in_string => {
                if i > start {
                    tokens.push(&line[start..i]);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < line.len() {
        tokens.push(&line[start..]);
    }
    tokens
}

/// The MiSTer replacement of `runSystemCommand(command)` (docs/MISTER.md):
/// load the core (`core`, the game's core choice, replaces the system's
/// in the MGL), then sleep until the menu core is back. Returns the exit
/// code: 0 when the core started, 205 (CORE IS MISSING) when it is not
/// installed, 1 on other errors (logged).
fn launch_mister_core(spec: &mister::spec::MisterSpec, path: &str, core: &str) -> i32 {
    match mister::launcher::launch_with_core(spec, Path::new(path), core) {
        Ok(mister::launcher::LaunchOutcome::Started { core, .. }) => {
            log::info!("\tMiSTer core \"{core}\" running {path}");
            if let Err(e) = mister::launcher::wait_until_menu() {
                log::error!("MiSTer: waiting for the menu core failed: {e}");
            }
            0
        }
        Err(e) => {
            log::error!("...MiSTer launch of \"{path}\" failed: {e}");
            match e {
                mister::MisterError::CoreNotFound(_) => 205,
                _ => 1,
            }
        }
    }
}

// Batocera: emulators and cores of a system (E1) ---------------------------

/// A `<core>` of an `<emulator>` in `es_systems.cfg` (Batocera's
/// `CoreData`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoreData {
    pub name: String,
    /// `default="true"`.
    pub is_default: bool,
    /// `netplay="true"`.
    pub netplay: bool,
    /// `command`: replaces the emulator's and the system's command.
    pub command: String,
    /// `incompatible_extensions`: lower-case, with their dot.
    pub incompatible_extensions: Vec<String>,
}

/// An `<emulator>` of a system in `es_systems.cfg` (Batocera's
/// `EmulatorData`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmulatorData {
    pub name: String,
    /// `command`: replaces the system's command.
    pub command: String,
    pub cores: Vec<CoreData>,
    /// `incompatible_extensions`: lower-case, with their dot.
    pub incompatible_extensions: Vec<String>,
}

/// The `<emulators>` of a system (E1), in file order.
///
/// Integration point: `es_systems.cfg`'s `<emulators>` element is parsed by
/// `system_data.rs`; until it is, systems have none (ES's single
/// `<command>`).
pub fn emulators_of(_system: &SystemData) -> &[EmulatorData] {
    &[]
}

/// `SystemData::getDefaultEmulator()`: the emulator of the first
/// `default="true"` core, else the first emulator.
pub fn default_emulator(emulators: &[EmulatorData]) -> String {
    emulators
        .iter()
        .find(|e| e.cores.iter().any(|c| c.is_default))
        .or(emulators.first())
        .map(|e| e.name.clone())
        .unwrap_or_default()
}

/// `SystemData::getDefaultCore(emulator)`: the `default="true"` core of
/// the emulator (the default emulator for `""` or `auto`), else its first
/// core.
pub fn default_core(emulators: &[EmulatorData], emulator: &str) -> String {
    let emulator = if emulator.is_empty() || emulator == "auto" {
        default_emulator(emulators)
    } else {
        emulator.to_owned()
    };
    if emulator.is_empty() {
        return String::new();
    }

    for e in emulators.iter().filter(|e| e.name == emulator) {
        if let Some(core) = e.cores.iter().find(|c| c.is_default).or(e.cores.first()) {
            return core.name.clone();
        }
    }

    String::new()
}

/// `SystemData::getEmulator(resolveDefault)`: `<system>.emulator` when
/// the system has it, else (with `resolve_default`) its default emulator.
pub fn system_emulator(system: &str, emulators: &[EmulatorData], resolve_default: bool) -> String {
    let emulator = system_conf::get(&format!("{system}.emulator"));
    if emulators.iter().any(|e| e.name == emulator) {
        return emulator;
    }

    if resolve_default {
        return default_emulator(emulators);
    }

    String::new()
}

/// `SystemData::getCore(resolveDefault)`: `<system>.core` when the
/// system's emulator has it, else that emulator's default core.
pub fn system_core(system: &str, emulators: &[EmulatorData], resolve_default: bool) -> String {
    let core = system_conf::get(&format!("{system}.core"));
    if !core.is_empty() && core != "auto" {
        let emulator = system_emulator(system, emulators, true);
        if emulators
            .iter()
            .filter(|e| e.name == emulator)
            .any(|e| e.cores.iter().any(|c| c.name == core))
        {
            return core;
        }
    }

    let chosen = system_emulator(system, emulators, false);
    if !chosen.is_empty() {
        return default_core(emulators, &chosen);
    }

    if resolve_default {
        return default_core(emulators, &system_emulator(system, emulators, true));
    }

    String::new()
}

/// `SystemData::getLaunchCommand(emulator, core)`: the core's `command`,
/// else the emulator's, else the system's `<command>`.
pub fn emulator_command<'a>(
    emulators: &'a [EmulatorData],
    system_command: &'a str,
    emulator: &str,
    core: &str,
) -> &'a str {
    for e in emulators.iter().filter(|e| e.name == emulator) {
        if let Some(c) = e
            .cores
            .iter()
            .find(|c| c.name == core && !c.command.is_empty())
        {
            return &c.command;
        }

        if !e.command.is_empty() {
            return &e.command;
        }
    }

    system_command
}

/// `isExtensionCompatible()` among `emulators`: `extension` (lower-case,
/// with its dot) is not excluded by the emulator nor by the core.
pub fn is_extension_compatible_in(
    emulators: &[EmulatorData],
    emulator: &str,
    core: &str,
    extension: &str,
) -> bool {
    let Some(e) = emulators.iter().find(|e| e.name == emulator) else {
        return true;
    };
    if e.incompatible_extensions.iter().any(|x| x == extension) {
        return false;
    }
    e.cores
        .iter()
        .find(|c| c.name == core)
        .is_none_or(|c| !c.incompatible_extensions.iter().any(|x| x == extension))
}

/// The game options delivered to the launch (E6): the hook the option
/// catalog (`custom_features`, E4) registers, and the RetroArch
/// `--appendconfig` file MiSTerStation writes for `%APPENDCONFIG%`.
///
/// Free when unused: nothing is called nor written unless the system's
/// command holds `%APPENDCONFIG%` and a resolver is registered.
pub mod launch_options {
    use super::*;

    /// The game being launched, for the resolver.
    pub struct LaunchContext<'a> {
        /// The game (the source game of a collection entry).
        pub game: &'a FileData,
        pub system: &'a str,
        pub emulator: &'a str,
        pub core: &'a str,
    }

    /// Gives the RetroArch configuration keys and values of a launch (the
    /// options the game, its system and `global.` set, translated by the
    /// option catalog), in the order they are written.
    pub type Resolver = Box<dyn Fn(&LaunchContext<'_>) -> Vec<(String, String)>>;

    thread_local! {
        static RESOLVER: RefCell<Option<Rc<Resolver>>> = const { RefCell::new(None) };
    }

    /// Registers the resolver (replaces the previous one).
    pub fn set_resolver(resolver: Resolver) {
        RESOLVER.with(|r| *r.borrow_mut() = Some(Rc::new(resolver)));
    }

    /// Unregisters the resolver.
    pub fn clear_resolver() {
        RESOLVER.with(|r| *r.borrow_mut() = None);
    }

    /// The resolved pairs of a launch, empty without a resolver.
    pub fn resolve(context: &LaunchContext<'_>) -> Vec<(String, String)> {
        let resolver = RESOLVER.with(|r| r.borrow().clone());
        resolver.map(|r| r(context)).unwrap_or_default()
    }

    /// The text of a RetroArch configuration file holding `pairs`
    /// (`key = "value"` lines; a `"` or a line break in a value, which
    /// RetroArch cannot read, is dropped).
    pub fn retroarch_config(pairs: &[(String, String)]) -> String {
        let mut out = String::new();
        for (key, value) in pairs {
            let value: String = value
                .chars()
                .filter(|c| !matches!(c, '"' | '\n' | '\r'))
                .collect();
            out += &format!("{key} = \"{value}\"\n");
        }
        out
    }

    /// Writes `pairs` to the RetroArch configuration file `file`.
    pub fn write_append_config(file: &str, pairs: &[(String, String)]) -> bool {
        match file_system_util::write_file_atomic(file, retroarch_config(pairs).as_bytes()) {
            Ok(()) => true,
            Err(e) => {
                log::error!("Error writing \"{file}\": {e}");
                false
            }
        }
    }

    /// `%APPENDCONFIG%`: `--appendconfig <file>` when the launch has
    /// options (written to `<temp_dir>/es_appendconfig.cfg`), else `""`.
    pub(super) fn append_config_argument(context: &LaunchContext<'_>, temp_dir: &str) -> String {
        let pairs = resolve(context);
        if pairs.is_empty() {
            return String::new();
        }
        let file = format!("{temp_dir}/es_appendconfig.cfg");
        if !write_append_config(&file, &pairs) {
            return String::new();
        }
        format!(
            "--appendconfig {}",
            file_system_util::get_escaped_path(&file)
        )
    }
}

/// The players' controllers handed to emulators by `%CONTROLLERSCONFIG%`
/// (E12, Batocera's `InputManager::configureEmulators`).
///
/// The configured joysticks come from a provider the input layer
/// registers ([`set_provider`]); without one there are none and the
/// placeholder expands to nothing.
pub mod controllers {
    use super::*;
    use crate::core::input_config::InputConfig;

    /// `MAX_PLAYERS`.
    pub const MAX_PLAYERS: usize = 8;

    /// A configured joystick.
    #[derive(Clone)]
    pub struct PlayerDevice {
        /// The SDL device index.
        pub index: i32,
        pub guid: String,
        pub name: String,
        /// The device path, the sort and `INPUT P<n>PATH` key.
        pub path: String,
        pub nb_buttons: i32,
        pub nb_hats: i32,
        pub nb_axes: i32,
        /// Its mapping, written to `es_input_players.cfg`.
        pub config: Option<Rc<InputConfig>>,
    }

    /// Lists the configured joysticks.
    pub type Provider = Box<dyn Fn() -> Vec<PlayerDevice>>;

    thread_local! {
        static PROVIDER: RefCell<Option<Rc<Provider>>> = const { RefCell::new(None) };
    }

    /// Registers the provider (replaces the previous one).
    pub fn set_provider(provider: Provider) {
        PROVIDER.with(|p| *p.borrow_mut() = Some(Rc::new(provider)));
    }

    /// The configured joysticks, none without a provider.
    fn devices() -> Vec<PlayerDevice> {
        let provider = PROVIDER.with(|p| p.borrow().clone());
        provider.map(|p| p()).unwrap_or_default()
    }

    /// `computePlayersConfigs()`: the joystick of each player, by
    /// `INPUT P<n>PATH`, then `INPUT P<n>GUID` + `INPUT P<n>NAME`, then
    /// `INPUT P<n>NAME`, then the free ones in path order; a player left
    /// without one takes the last assigned player's.
    pub fn assign_players(
        mut available: Vec<PlayerDevice>,
        setting: impl Fn(&str) -> String,
    ) -> Vec<Option<PlayerDevice>> {
        available.sort_by(|a, b| a.path.cmp(&b.path).then(a.index.cmp(&b.index)));
        let mut players: Vec<Option<PlayerDevice>> = vec![None; MAX_PLAYERS];

        let mut take = |players: &mut Vec<Option<PlayerDevice>>,
                        matches: &dyn Fn(usize, &PlayerDevice) -> bool| {
            for (player, slot) in players.iter_mut().enumerate() {
                if slot.is_some() {
                    continue;
                }
                if let Some(i) = available.iter().position(|d| matches(player, d)) {
                    *slot = Some(available.remove(i));
                }
            }
        };

        let key = |player: usize, what: &str| setting(&format!("INPUT P{}{what}", player + 1));
        take(&mut players, &|p, d| {
            let path = key(p, "PATH");
            !path.is_empty() && path == d.path
        });
        take(&mut players, &|p, d| {
            key(p, "NAME") == d.name && key(p, "GUID") == d.guid
        });
        take(&mut players, &|p, d| key(p, "NAME") == d.name);
        take(&mut players, &|_, _| true);

        // in case of hole (player 1 missing, but player 4 set, fill the holes with last players joysticks)
        for player in 0..MAX_PLAYERS {
            if players[player].is_some() {
                continue;
            }
            for rep in (player + 1..MAX_PLAYERS).rev() {
                if players[player].is_none() && players[rep].is_some() {
                    players[player] = players[rep].take();
                }
            }
        }

        players
    }

    /// The command-line arguments of the players: `-p<n>index`, `guid`,
    /// `name`, `nbbuttons`, `nbhats`, `nbaxes`.
    pub fn command_line(players: &[Option<PlayerDevice>]) -> String {
        let mut command = String::new();
        for (i, device) in players.iter().enumerate() {
            let Some(d) = device else { continue };
            let p = i + 1;
            command += &format!(
                "-p{p}index {} -p{p}guid {} -p{p}name \"{}\" -p{p}nbbuttons {} -p{p}nbhats {} -p{p}nbaxes {} ",
                d.index, d.guid, d.name, d.nb_buttons, d.nb_hats, d.nb_axes
            );
        }
        command
    }

    /// `configureEmulators()`: the players' arguments; their mappings are
    /// written to `<temp_dir>/es_input_players.cfg` for the launcher.
    pub fn configure_emulators(temp_dir: &str) -> String {
        let players = assign_players(devices(), settings::get_string);
        let command = command_line(&players);

        let mut doc = crate::core::utils::xml_writer::Document::new();
        let root = doc.append_child("inputList");
        for config in players.iter().flatten().filter_map(|d| d.config.as_ref()) {
            config.write_to_xml(root);
        }
        let file = format!("{temp_dir}/es_input_players.cfg");
        if let Err(e) = file_system_util::write_file_atomic(&file, doc.save().as_bytes()) {
            log::error!("Error writing \"{file}\": {e}");
        }

        log::info!("Configure emulators command : {command}");
        command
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

/// One level of `sort(comparator, ascending)`: ES's `std::stable_sort`
/// of the files (of the reversed range when descending).
fn sort_files(
    files: &mut Vec<FileDataRef>,
    comparator: Comparator,
    ascending: bool,
    ctx: &SortContext,
) {
    let keys: Vec<_> = files.iter().map(|c| comparator.key(c, ctx)).collect();
    let mut order: Vec<u32> = (0..files.len() as u32).collect();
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
    let sorted: Vec<_> = order.iter().map(|&i| files[i as usize].clone()).collect();
    *files = sorted;
}

/// Batocera's folder view modes (`FolderViewMode`, V6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderViewMode {
    /// `always`: folders as ES shows them.
    Always,
    /// `never`: the games of every sub-folder, without the folders.
    Never,
    /// `having multiple games`: a folder holding one game shows the game.
    HavingMultipleGames,
}

impl FolderViewMode {
    /// The mode of a setting value (`always` for an unknown one).
    pub fn from_setting(value: &str) -> Self {
        match value {
            "never" => Self::Never,
            "having multiple games" => Self::HavingMultipleGames,
            _ => Self::Always,
        }
    }
}

/// What Batocera's `getChildrenListToDisplay` reads besides the filter
/// index, for one system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayOptions {
    /// `getFolderViewMode()`: `FolderViewMode` or `<system>.FolderViewMode`;
    /// always `always` for the custom collections bundle.
    pub folder_view_mode: FolderViewMode,
    /// `ShowHiddenFiles` or `<system>.ShowHiddenFiles`; off in kiosk mode
    /// unless `ForceDisableFilters`.
    pub show_hidden: bool,
    /// `getShowFavoritesFirst()`: `FavoritesFirst` or
    /// `<system>.FavoritesFirst`, never for `favorites` and `recent`.
    pub favorites_first: bool,
    /// `ShowFoldersFirst`.
    pub folders_first: bool,
}

impl DisplayOptions {
    /// The options of `system` (the system the folder belongs to).
    pub fn of(system: &SystemData) -> Self {
        let name = system.get_name();

        let folder_view_mode =
            if system.is_collection() && name == collection_system_manager::CUSTOM_COLL_ID {
                FolderViewMode::Always
            } else {
                FolderViewMode::from_setting(&system_conf::system_string_setting(
                    name,
                    "FolderViewMode",
                ))
            };

        let mut show_hidden = system_conf::system_bool_setting(name, "ShowHiddenFiles");
        if !settings::get_bool("ForceDisableFilters") && ui_mode_controller::is_ui_mode_kiosk() {
            show_hidden = false;
        }

        let favorites_first = name != "favorites"
            && name != "recent"
            && system_conf::system_bool_setting(name, "FavoritesFirst");

        Self {
            folder_view_mode,
            show_hidden,
            favorites_first,
            folders_first: settings::get_bool("ShowFoldersFirst"),
        }
    }

    /// Whether the list is the children as they are (ES's behavior).
    fn is_plain(&self) -> bool {
        self.folder_view_mode == FolderViewMode::Always
            && self.show_hidden
            && !self.favorites_first
            && !self.folders_first
    }
}

/// For tests of ES's folder navigation: folders shown as ES shows them
/// (`FolderViewMode` `always`, `ShowFoldersFirst` off). The caller holds
/// the test lock.
#[cfg(test)]
pub(crate) fn use_es_folder_display_for_tests() {
    settings::set_string("FolderViewMode", "always");
    settings::set_bool("ShowFoldersFirst", false);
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

#[cfg(test)]
mod batocera_tests;
