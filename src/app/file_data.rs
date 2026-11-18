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
//! the launch placeholders (with the options of `custom_features`) and the
//! players' controllers ([`controllers`]),
//! play time, exit code handling, the startup game and the deletion of
//! multi-file games.
//!
//! # Size
//!
//! Systems hold thousands of games on the DE10-Nano, so what only folders
//! use (child lists, the by-file-name map, the filtered list and the sort
//! description) lives in a boxed [`FolderData`] that games don't allocate.

use std::borrow::Cow;
use std::cell::{Cell, Ref, RefCell};
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::path::Path;
use std::rc::{Rc, Weak};

use crate::app::collection_system_manager;
use crate::app::custom_features;
use crate::app::file_sorts::{self, Comparator, SortContext, SortType};
use crate::app::lang_parser::LangInfo;
use crate::app::meta_data::{FolderMetadata, GameMetadata, MetaDataList};
use crate::app::mister;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::{
    EmulatorData, SystemData, SystemDataRef, SystemEnvironmentData, multi_disk,
};
use crate::app::views::ui_mode_controller;
use crate::core::backend::EventSource;
use crate::core::locale::{self, tr};
use crate::core::utils::fx_hasher::FxHasher;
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

/// A key of [`ChildrenByFilename`] (`getKey()`: the file name, or the
/// full path of a collection entry): a slice of the file's own path,
/// which it shares, instead of a copy of the name per file.
#[derive(Clone)]
struct ChildKey {
    text: Rc<str>,
    start: u32,
}

impl ChildKey {
    fn as_str(&self) -> &str {
        &self.text[self.start as usize..]
    }
}

impl std::borrow::Borrow<str> for ChildKey {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq for ChildKey {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for ChildKey {}

impl std::hash::Hash for ChildKey {
    // as the `str` it borrows as (`Borrow` requires it)
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

/// `std::map<std::string, FileData*> mChildrenByFilename`: a folder's
/// children by [`get_key`](FileData::get_key). Looked up with any string.
///
/// Hashed with FxHash, not SipHash: the keys are file names and paths of
/// the user's own folders (no hash flooding to resist), and every game is
/// hashed when it is scanned, when its gamelist entry is found and when
/// it joins a collection (SipHash cost about 2 % of start-up). Nothing is
/// produced in the map's order (SipHash's is random per process).
#[derive(Default)]
pub struct ChildrenByFilename(HashMap<ChildKey, FileDataRef, BuildHasherDefault<FxHasher>>);

impl ChildrenByFilename {
    /// The child whose key is `key`.
    pub fn get<K: AsRef<str> + ?Sized>(&self, key: &K) -> Option<&FileDataRef> {
        self.0.get(key.as_ref())
    }

    /// Whether a child has the key `key`.
    pub fn contains_key<K: AsRef<str> + ?Sized>(&self, key: &K) -> bool {
        self.0.contains_key(key.as_ref())
    }

    /// The children, in no particular order.
    pub fn values(&self) -> impl Iterator<Item = &FileDataRef> {
        self.0.values()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::ops::Index<&str> for ChildrenByFilename {
    type Output = FileDataRef;

    fn index(&self, key: &str) -> &FileDataRef {
        &self.0[key]
    }
}

/// What only folders use.
#[derive(Default)]
struct FolderData {
    children_by_filename: RefCell<ChildrenByFilename>,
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
    /// Shared by a game and its collection entries (`CollectionFileData`
    /// copies its source's path).
    path: Rc<str>,
    env_data: Rc<SystemEnvironmentData>,
    system: Weak<SystemData>,
    parent: RefCell<Weak<FileData>>,
    folder: Option<Box<FolderData>>,
    collection: Option<Box<CollectionData>>,
    pub metadata: RefCell<MetaDataList>,
    /// The game's arcade and controller flags (`mame_names`), looked up
    /// on first use ([`ARCADE_FLAGS_KNOWN`] set then): Batocera looks them
    /// up on every call. One byte, in the struct's padding.
    arcade_flags: Cell<u8>,
    /// Listed by the folder scan as a file or folder that is not a link:
    /// it exists without a `stat` (see [`FileData::set_listed`]). One
    /// byte, in the struct's padding.
    listed: Cell<bool>,
}

/// Set in [`FileData::arcade_flags`] once the flags were looked up (the
/// other bits are `ArcadeRomType`'s, which leaves bit 7 free).
const ARCADE_FLAGS_KNOWN: u8 = 0x80;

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
    static NO_CHILDREN_BY_FILENAME: &'static RefCell<ChildrenByFilename> =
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

/// `getFileName` of a generic path, borrowed.
fn file_name_of(generic: &str) -> &str {
    // find last '/' and return the filename
    match generic.rfind('/') {
        Some(offset) if offset + 1 == generic.len() => ".",
        Some(offset) => &generic[offset + 1..],
        // no '/' found, entire path is a filename
        None => generic,
    }
}

/// `getStem` of a generic path, borrowed.
fn stem_of(generic: &str) -> &str {
    let file_name = file_name_of(generic);
    // empty fileName
    if file_name == "." {
        return file_name;
    }
    // find last '.' and erase the extension
    file_name.rfind('.').map_or(file_name, |o| &file_name[..o])
}

/// `getExtension` of a generic path, borrowed (ES quirk: `"."` without
/// extension).
fn extension_of(generic: &str) -> &str {
    let file_name = file_name_of(generic);
    // empty fileName
    if file_name == "." {
        return file_name;
    }
    // find last '.' and return the extension
    file_name.rfind('.').map_or(".", |o| &file_name[o..])
}

/// [`file_system_util::get_stem`] without a copy when `path` is generic
/// (every path of the data model is): a slice of `path`. A test checks
/// both agree.
pub(crate) fn path_stem(path: &str) -> Cow<'_, str> {
    match file_system_util::generic_path(path) {
        Cow::Borrowed(p) => Cow::Borrowed(stem_of(p)),
        Cow::Owned(p) => Cow::Owned(stem_of(&p).to_owned()),
    }
}

/// [`file_system_util::get_extension`] without a copy when `path` is
/// generic: a slice of `path`. A test checks both agree.
pub(crate) fn path_extension(path: &str) -> Cow<'_, str> {
    match file_system_util::generic_path(path) {
        Cow::Borrowed(p) => Cow::Borrowed(extension_of(p)),
        Cow::Owned(p) => Cow::Owned(extension_of(&p).to_owned()),
    }
}

/// `getDisplayName()` of a file of `system`: the file stem, translated
/// through MAME names for arcade and Neo Geo systems (borrowed from
/// `path` otherwise).
fn display_name<'a>(path: &'a str, system: &SystemData) -> Cow<'a, str> {
    let stem = path_stem(path);
    // ES's `mSystem && A || B` would dereference a null mSystem for B; the
    // system is never null here.
    if names_through_mame(system) {
        return Cow::Owned(mame_names::get_real_name(&stem));
    }

    stem
}

/// Whether the display names of `system`'s files are looked up in MAME
/// names (an arcade or Neo Geo system).
fn names_through_mame(system: &SystemData) -> bool {
    system.has_platform_id(PlatformId::Arcade) || system.has_platform_id(PlatformId::Neogeo)
}

impl FileData {
    /// `FileData(type, path, envData, system)`.
    pub fn new(
        r#type: FileType,
        path: &str,
        env_data: &Rc<SystemEnvironmentData>,
        system: &SystemDataRef,
    ) -> FileDataRef {
        Self::new_named(r#type, path, env_data, system, true)
    }

    /// `FileData(type, path, envData, system)` while the system loads (the
    /// folder scan, the gamelist's entries): a file whose display name
    /// comes from MAME names is left without a name, until
    /// [`FileData::name_if_unnamed`] gives it one once the gamelist is
    /// read.
    ///
    /// Deliberate difference (performance): ES looks every file of an
    /// arcade or Neo Geo system up in MAME names when it creates it,
    /// although the gamelist then names nearly all of them; with
    /// Batocera's databases that lookup reads and parses `mamenames.xml`,
    /// `arcaderoms.xml` and `gamesdb.xml` (8 MB) and keeps 4.7 MB of
    /// tables. Nothing reads a name in between (the scan keys files by
    /// file name, the gamelist's default name is given afterwards), so
    /// every file ends with ES's name.
    pub(crate) fn new_unnamed(
        r#type: FileType,
        path: &str,
        env_data: &Rc<SystemEnvironmentData>,
        system: &SystemDataRef,
    ) -> FileDataRef {
        Self::new_named(r#type, path, env_data, system, !names_through_mame(system))
    }

    fn new_named(
        r#type: FileType,
        path: &str,
        env_data: &Rc<SystemEnvironmentData>,
        system: &SystemDataRef,
        named: bool,
    ) -> FileDataRef {
        // metadata is REALLY set in the constructor!
        let mut metadata = MetaDataList::new(if r#type == FileType::Game {
            GameMetadata
        } else {
            FolderMetadata
        });
        // metadata needs at least a name field (since that's what getName() will return)
        if named && metadata.get("name").is_empty() {
            metadata.set_str("name", &display_name(path, system));
        }
        metadata.reset_changed_flag();

        Rc::new(Self {
            r#type,
            path: Rc::from(path),
            env_data: env_data.clone(),
            system: Rc::downgrade(system),
            parent: RefCell::new(Weak::new()),
            folder: (r#type == FileType::Folder).then(Box::default),
            collection: None,
            metadata: RefCell::new(metadata),
            arcade_flags: Cell::new(0),
            listed: Cell::new(false),
        })
    }

    /// `CollectionFileData(file, system)`: a clone of the file (of its
    /// source, if `file` is itself a collection entry) in another system.
    pub fn new_collection(file: &FileDataRef, system: &SystemDataRef) -> FileDataRef {
        let source = file.get_source_file_data();
        let r#type = source.get_type();

        // we use this constructor to create a clone of the filedata, and change its system
        // (refreshMetadata(), then mParent = NULL; metadata = source metadata)
        //
        // The base constructor's metadata (a default list named after the
        // file, `getDisplayName()`: a file name split and, for arcade
        // systems, a MAME names lookup) is replaced by the source's before
        // anything reads it: it is not built. The copy (like the path)
        // shares the source's storage until either changes.
        let metadata = source.metadata.borrow().clone();
        Rc::new(Self {
            r#type,
            path: source.path.clone(),
            env_data: source.env_data.clone(),
            system: Rc::downgrade(system),
            parent: RefCell::new(Weak::new()),
            folder: (r#type == FileType::Folder).then(Box::default),
            collection: Some(Box::new(CollectionData {
                source_file_data: source,
                collection_file_name: RefCell::new(String::new()),
                dirty: Cell::new(true),
            })),
            metadata: RefCell::new(metadata),
            arcade_flags: Cell::new(0),
            listed: Cell::new(false),
        })
    }

    /// The end of the constructor of a file made by
    /// [`FileData::new_unnamed`]: its name is its display name when the
    /// gamelist gave it none. The changed flag is left as it was (the
    /// constructor named it before resetting the flag).
    pub(crate) fn name_if_unnamed(&self) {
        if !self.metadata.borrow().get("name").is_empty() {
            return;
        }
        let name = display_name(&self.path, &self.get_system()).into_owned();
        let mut metadata = self.metadata.borrow_mut();
        let was_changed = metadata.was_changed();
        metadata.set_str("name", &name);
        if !was_changed {
            metadata.reset_changed_flag();
        }
    }

    /// [`FileData::name_if_unnamed`] of every file under this folder (a
    /// system's root, once its gamelist is read); nothing to do for a
    /// system that does not name its files through MAME names.
    pub(crate) fn name_unnamed_files(&self) {
        if !names_through_mame(&self.get_system()) {
            return;
        }
        for child in self.get_children().iter() {
            child.name_if_unnamed();
            if child.get_type() == FileType::Folder {
                child.name_unnamed_files();
            }
        }
    }

    /// Marks a file the folder scan listed as a file or folder that is
    /// not a link: the gamelist's entry for it is known to exist (see
    /// `gamelist::load_gamelist_entries`).
    pub(crate) fn set_listed(&self) {
        self.listed.set(true);
    }

    /// Whether the folder scan listed this file, not as a link.
    pub(crate) fn is_listed(&self) -> bool {
        self.listed.get()
    }

    /// `~FileData()` / `~CollectionFileData()` (what `delete file` does
    /// besides freeing): unlinks the file from its parent and removes a
    /// game from its system's filter index.
    pub fn destroy(self: &Rc<Self>) {
        // need to remove collection file data at the collection object destructor
        if let Some(parent) = self.get_parent() {
            parent.remove_child(self);
        }

        if self.r#type == FileType::Game
            && let Some(system) = self.system.upgrade()
        {
            system.get_index().borrow_mut().remove_from_index(self);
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
        display_name(&self.path, &self.get_system()).into_owned()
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
    /// that exists (ES's `extList` loops), or `""`. Game drives: in the
    /// game's storage folder ([`FileData::storage_root`]).
    fn local_art(&self, suffix: &str) -> String {
        let name = self.get_display_name();
        for ext in IMAGE_EXTENSIONS {
            let path = format!("{}/images/{name}{suffix}{ext}", self.storage_root());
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
        // (game drives: the game's storage folder)
        let start = self.storage_root();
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
            self.metadata.borrow_mut().set_str(key, path);
        }
    }

    /// `getShowFilenames()` of the file's system (V5): `ShowFilenames`, or
    /// its `<system>.ShowFilenames` override.
    fn show_filenames(&self) -> bool {
        self.system
            .upgrade()
            .is_some_and(|system| system.get_show_filenames())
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

    /// `getName() == name` for a file that is not a collection entry,
    /// whose system's `ShowFilenames` is `show_filenames`, without
    /// building the name (see [`FileData::get_name`]).
    pub(crate) fn has_name(&self, name: &str, show_filenames: bool) -> bool {
        debug_assert!(self.collection.is_none());
        if self.r#type != FileType::Placeholder
            && show_filenames
            && self.parent.borrow().strong_count() > 0
        {
            return self.get_display_name() == name;
        }
        self.metadata.borrow().get("name") == name
    }

    /// `getSortName()`.
    #[cfg(test)]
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

    /// The folder of its system its path is under: `<path>`, or with game
    /// drives (MiSTerStation) its storage's folder of the system. Its
    /// gamelist entry, its media folders (`images/`...) and its media
    /// paths are relative to it.
    pub fn storage_root(&self) -> &str {
        self.env_data.root_of(&self.path)
    }

    /// `getParent()`.
    pub fn get_parent(&self) -> Option<FileDataRef> {
        self.parent.borrow().upgrade()
    }

    /// `getChildrenByFilename()` (empty for games).
    pub fn get_children_by_filename(&self) -> Ref<'_, ChildrenByFilename> {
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
                let ext = string_util::to_lower(&path_extension(&self.path));
                // .p8 carts can be PNG carts with a .p8 name, or plain text
                // carts that can't be shown as an image
                if ext == ".png"
                    || (ext == ".p8"
                        && self.get_system_name() == "pico8"
                        && is_png_file(&self.path))
                {
                    return self.path.to_string();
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
    /// unless `ShowHiddenFiles` (F13); games with one of the system's
    /// hidden extensions left out (D24, `<system>.HiddenExt`); the folder
    /// view mode (V6: `never`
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

        // Batocera's relevance search: the scores of the shown entries
        let relevancy = filtered && idx.has_relevancy();
        let mut scores = Vec::new();

        let mut out = folder.filtered_children.borrow_mut();
        out.clear();
        for it in items {
            if !options.show_hidden && it.is_hidden() {
                continue;
            }

            if !options.hidden_extensions.is_empty()
                && it.get_type() == FileType::Game
                && has_hidden_extension(it, &options.hidden_extensions)
            {
                continue;
            }

            let score = if filtered { idx.show_file_score(it) } else { 1 };
            if score == 0 {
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
                    if relevancy {
                        scores.push(score);
                    }
                    continue;
                }
            }

            out.push(it.clone());
            if relevancy {
                scores.push(score);
            }
        }
        drop(children);

        if relevancy {
            // by score, then the system's sort (no favorites / folders
            // grouping, as Batocera)
            let sort_type = own_system
                .root_folder_opt()
                .map(|root| get_sort_type_from_string(&root.get_sort_description()))
                .unwrap_or(file_sorts::SORT_TYPES[0]);
            file_sorts::sort_by_relevance(&mut out, &scores, &sort_type);
            drop(out);
            return folder.filtered_children.borrow();
        }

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
    ///
    /// Batocera: with `displayed_only`, the files the game lists do not
    /// show are left out too ([`DisplayedFilesContext`]): hidden games
    /// (F13) and, for games, the system's hidden extensions (D24). ES
    /// counted hidden games ("N GAMES AVAILABLE", the "all games"
    /// collection) that its lists, following Batocera, no longer show.
    pub fn get_files_recursive(&self, type_mask: u32, displayed_only: bool) -> Vec<FileDataRef> {
        let mut out = Vec::new();
        let system = self.get_system();
        let idx = system.get_index().borrow();
        let ctx = displayed_only.then(|| DisplayedFilesContext::of(&system, type_mask));
        self.collect_files_recursive(type_mask, ctx.as_ref(), &idx, &mut out);
        out
    }

    fn collect_files_recursive(
        &self,
        type_mask: u32,
        displayed_only: Option<&DisplayedFilesContext>,
        idx: &crate::app::file_filter_index::FileFilterIndex,
        out: &mut Vec<FileDataRef>,
    ) {
        for it in self.get_children().iter() {
            if it.get_type().mask() & type_mask != 0
                && (displayed_only.is_none() || !idx.is_filtered() || idx.show_file(it))
            {
                // Batocera: a file left out is not entered either
                if displayed_only.is_some_and(|ctx| !ctx.shows(it)) {
                    continue;
                }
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

        let key = file.child_key();
        let mut by_filename = folder.children_by_filename.borrow_mut();
        if let std::collections::hash_map::Entry::Vacant(e) = by_filename.0.entry(key) {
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
            .0
            .remove(file.child_key().as_str());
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
    /// again (sharing its storage, see `MetaDataList`); nothing for a plain
    /// file.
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

    /// [`get_key`](Self::get_key) as a key of a folder's map: the end of
    /// the file's path, shared (a copy only in the rare case the key is
    /// not the end of the path: a path that is not generic).
    fn child_key(&self) -> ChildKey {
        if self.collection.is_some() {
            return ChildKey {
                text: self.path.clone(),
                start: 0,
            };
        }
        let name = match file_system_util::generic_path(&self.path) {
            Cow::Borrowed(p) => Cow::Borrowed(file_name_of(p)),
            Cow::Owned(_) => Cow::Owned(self.get_file_name()),
        };
        let start = self.path.len().checked_sub(name.len());
        match start.and_then(|s| u32::try_from(s).ok()) {
            Some(start) if self.path.ends_with(&*name) => ChildKey {
                text: self.path.clone(),
                start,
            },
            _ => ChildKey {
                text: Rc::from(&*name),
                start: 0,
            },
        }
    }

    /// `isArcadeAsset()`: a BIOS or device set of an arcade / Neo Geo
    /// system.
    pub fn is_arcade_asset(&self) -> bool {
        // (the stem only for an arcade or Neo Geo system, and the name
        // tables only for a name that can be such a set)
        if !names_through_mame(&self.get_system()) {
            return false;
        }
        let stem = path_stem(&self.path);
        mame_names::may_be_bios_or_device(&stem)
            && (mame_names::is_bios(&stem) || mame_names::is_device(&stem))
    }

    /// `getFullPath()`.
    pub fn get_full_path(&self) -> String {
        self.path.to_string()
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

    // Batocera: arcade and controller traits (D33, D34) ----------------------

    /// The game's arcade and controller flags: `VERTICAL` for a vertical
    /// set of an arcade system (Batocera's `isVerticalArcadeGame`), and
    /// the `INPUTS` of its gamesdb.xml entry (`isLightGunGame`,
    /// `isWheelGame`, `isTrackballGame`, `isSpinnerGame`). Looked up once
    /// per game (the databases load on the first lookup), on the source
    /// game for a collection entry: Batocera used the collection's system
    /// for the input flags of an entry, which is never an arcade one.
    pub fn arcade_rom_flags(&self) -> mame_names::ArcadeRomType {
        let source = self.source();
        let cached = source.arcade_flags.get();
        if cached & ARCADE_FLAGS_KNOWN != 0 {
            return mame_names::ArcadeRomType(cached & !ARCADE_FLAGS_KNOWN);
        }
        let system = source.get_system();
        let arcade = system.has_platform_id(crate::app::platform_id::PlatformId::Arcade);
        let stem = file_system_util::get_stem(source.get_path());
        let mut flags = mame_names::input_flags(&stem, system.get_name(), arcade).0;
        if arcade && mame_names::is_vertical(&stem) {
            flags |= mame_names::ArcadeRomType::VERTICAL.0;
        }
        source.arcade_flags.set(flags | ARCADE_FLAGS_KNOWN);
        mame_names::ArcadeRomType(flags)
    }

    /// Batocera's `isVerticalArcadeGame()`.
    pub fn is_vertical_arcade_game(&self) -> bool {
        self.arcade_rom_flags()
            .contains(mame_names::ArcadeRomType::VERTICAL)
    }

    /// Batocera's `isLightGunGame()`.
    pub fn is_lightgun_game(&self) -> bool {
        self.arcade_rom_flags()
            .contains(mame_names::ArcadeRomType::LIGHTGUN)
    }

    /// Batocera's `isWheelGame()`.
    pub fn is_wheel_game(&self) -> bool {
        self.arcade_rom_flags()
            .contains(mame_names::ArcadeRomType::WHEEL)
    }

    /// Batocera's `isTrackballGame()`.
    pub fn is_trackball_game(&self) -> bool {
        self.arcade_rom_flags()
            .contains(mame_names::ArcadeRomType::TRACKBALL)
    }

    /// Batocera's `isSpinnerGame()`.
    pub fn is_spinner_game(&self) -> bool {
        self.arcade_rom_flags()
            .contains(mame_names::ArcadeRomType::SPINNER)
    }

    /// The answer to a filter index trait question
    /// ([`file_filter_index::set_game_trait_provider`], registered at
    /// startup): the arcade and controller flags, the achievements.
    ///
    /// [`file_filter_index::set_game_trait_provider`]: crate::app::file_filter_index::set_game_trait_provider
    pub fn game_trait(
        game: &FileData,
        game_trait: crate::app::file_filter_index::GameTrait,
    ) -> bool {
        use crate::app::file_filter_index::GameTrait;
        match game_trait {
            GameTrait::Achievements => game.has_cheevos(),
            GameTrait::Vertical => game.is_vertical_arcade_game(),
            GameTrait::Lightgun => game.is_lightgun_game(),
            GameTrait::Wheel => game.is_wheel_game(),
            GameTrait::Trackball => game.is_trackball_game(),
            GameTrait::Spinner => game.is_spinner_game(),
        }
    }

    /// Batocera's `hasCheevos()`: a RetroAchievements id, on a system that
    /// supports them.
    pub fn has_cheevos(&self) -> bool {
        string_util::to_integer(self.metadata.borrow().get_opt("cheevosId").unwrap_or("")) > 0
            && self.source().get_system().is_cheevos_supported()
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
    /// `resolve_default`, the system's (`SystemData::get_emulator`).
    pub fn get_emulator(&self, resolve_default: bool) -> String {
        self.emulator_in(&*self.source().get_system(), resolve_default)
    }

    /// `getCore(resolveDefault)`: the game's core
    /// (`<system>["<file>"].core`, when its emulator has it), else, with
    /// `resolve_default`, the system's core when it belongs to the game's
    /// emulator, else that emulator's default core.
    pub fn get_core(&self, resolve_default: bool) -> String {
        self.core_in(&*self.source().get_system(), resolve_default)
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

    /// [`get_emulator`](Self::get_emulator) on the emulators of `system`.
    fn emulator_in(&self, system: &impl SystemEmulators, resolve_default: bool) -> String {
        let mut emulator = system_conf::get(&format!("{}.emulator", self.get_configuration_name()));
        if emulator == "auto" || !system.emulators().iter().any(|e| e.name == emulator) {
            emulator.clear();
        }

        if resolve_default && emulator.is_empty() {
            emulator = system.system_emulator();
        }

        emulator
    }

    /// [`get_core`](Self::get_core) on the emulators of `system`.
    fn core_in(&self, system: &impl SystemEmulators, resolve_default: bool) -> String {
        let emulator = self.emulator_in(system, true);
        let cores = system
            .emulators()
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
            let system_core = system.system_core();
            core = if cores.iter().any(|c| c.name == system_core) {
                system_core
            } else {
                system.default_core(&emulator)
            };
        }

        core
    }

    /// `isExtensionCompatible()`: false when the game's extension is in the
    /// `incompatible_extensions` of its emulator or core (E3).
    pub fn is_extension_compatible(&self) -> bool {
        let system = self.source().get_system();
        if system.get_emulators().is_empty() {
            return true;
        }
        let extension = string_util::to_lower(&path_extension(&self.path));
        let emulator = self.emulator_in(&*system, true);
        let core = self.core_in(&*system, true);
        is_extension_compatible_in(system.get_emulators(), &emulator, &core, &extension)
    }

    // Launching ------------------------------------------------------------

    /// Whether the game is launched as a MiSTer core (a `<mister>` spec on
    /// a MiSTer), like [`Self::launch_game`] decides.
    pub fn is_mister_launch(&self) -> bool {
        self.env_data.mister.is_some() && mister::framebuffer::is_mister()
    }

    /// The game's choices for its MGL on a MiSTer: its core (E1/D9) and
    /// its `mister.` options (E6). No RetroArch option in MiSTer mode.
    fn mister_choice(&self) -> mister::launcher::GameChoice {
        mister::launcher::GameChoice {
            core: self.get_core(true),
            options: custom_features::mister_options(&self.source().get_system_name(), &self.path),
        }
    }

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
    /// `include_controllers` (the startup game resolves it at boot), and the
    /// save-state placeholders are empty then (Batocera's stored startup
    /// command has no save-state arguments: a slot fixed in it would be
    /// written over at every boot).
    fn launch_command_in(&self, include_controllers: bool, temp_dir: &str) -> LaunchCommand {
        let LaunchCommand {
            rom,
            basename,
            name,
            ..
        } = self.launch_event_args();

        let source = self.source();
        let system = source.get_system();
        // Batocera's save states (K3): a state of another emulator or core
        // launches with that one's command
        let states =
            include_controllers.then(|| crate::app::save_states::LaunchPlaceholders::new(source));
        let picked = states.as_ref().and_then(|s| s.emulator_core());
        let (mut emulator, mut core) = picked.unwrap_or_else(|| {
            (
                self.emulator_in(&*system, true),
                self.core_in(&*system, true),
            )
        });
        // Batocera installation: the netplay launch (R3), joining with the
        // host's core
        let batocera = crate::core::installation::is_batocera();
        let net_play = if batocera && include_controllers {
            netplay::pending_for(source.get_path())
        } else {
            netplay::LaunchGameOptions::default()
        };
        let forced = netplay::forced_core(&system, &net_play, &core);
        if let Some((e, c)) = &forced {
            emulator.clone_from(e);
            core.clone_from(c);
        }
        let mut template = system.get_launch_command(&emulator, &core);
        if batocera {
            template = netplay::complete_command(template, &net_play, forced.is_some(), source);
            netplay::ensure_nickname();
        }

        let rom_raw = file_system_util::get_preferred_path(self.get_path());
        let command = expand_command(&template, |key, quoting| {
            Some(match key {
                // (escaped for the quotes the template puts around it)
                "ROM" if quoting == Quoting::Bare => rom.clone(),
                "ROM" => file_system_util::get_escaped_path_in(self.get_path(), quoting),
                // ES bug fixed: the stem was inserted raw (shell injection)
                "BASENAME" => escape_basename(&basename, quoting),
                // ES bug fixed (SEC-7): the path was inserted raw, its
                // shell syntax run
                "ROM_RAW" => escape_basename(&rom_raw, quoting),
                // the configuration's own values (`es_systems.cfg`, the
                // settings, `$HOME`), raw as in ES and Batocera
                "SYSTEM" => system.get_name().to_owned(),
                "EMULATOR" => emulator.clone(),
                "CORE" => core.clone(),
                "HOME" => file_system_util::get_home_path(),
                "GAMENAME" => format_command_line_argument(&source.get_name(), quoting),
                "SYSTEMNAME" => format_command_line_argument(system.get_full_name(), quoting),
                // the values written for a bare context (arguments quoted
                // or escaped for the shell) keep that context inside the
                // template's quotes (`as_bare`)
                "GAMEINFOXML" => as_bare(
                    write_game_info_xml(source, &format!("{temp_dir}/game.xml")),
                    quoting,
                ),
                "CONTROLLERSCONFIG" if include_controllers => {
                    as_bare(controllers::configure_emulators(temp_dir), quoting)
                }
                // Batocera installation: the netplay arguments (R3);
                // empty elsewhere
                "NETPLAY" => as_bare(netplay::argument(&net_play), quoting),
                // Batocera's save states (K3, E7): its `emulatorlauncher`
                // arguments as placeholders
                "STATE_SLOT" | "STATE_FILE" | "AUTOSAVE" | "STATE_ARGS" => match &states {
                    Some(states) => as_bare(states.expand(key)?, quoting),
                    None => String::new(),
                },
                // the options engine's (E6): `%OPTION:<key>%`,
                // `%RETROARCHCONFIG%` (SEC-7: only a key without blanks is
                // one, `%OPTION: "$(...) %%ROM%` is template text)
                _ if key == "RETROARCHCONFIG" || is_option_key(key) => as_bare(
                    custom_features::expand_command(
                        &format!("%{key}%"),
                        system.get_name(),
                        &self.path,
                    )
                    .into_owned(),
                    quoting,
                ),
                _ => return None,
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
        let (args, choice) = match mister_spec {
            Some(_) => (self.launch_event_args(), self.mister_choice()),
            None => (self.launch_command(), Default::default()),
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

        // Batocera (T1): the screen reader is silenced (`say(" ")`)
        crate::core::text_to_speech::stop();
        crate::core::audio_manager::deinit();
        crate::app::volume_control::deinit();
        let events = input_manager::deinit();
        // Batocera's web API: /runningGame, and library requests answered
        // at once while the game runs
        crate::app::services::on_game_start(self);
        window::deinit();
        let events = launch_platform::release(events, mister_spec.is_some());

        scripting::fire_event("game-start", &[&rom, &basename, &name]);

        let start = time_util::now();
        let exit_code = match mister_spec {
            Some(spec) => launch_mister_core(spec, self.get_path(), &choice),
            None => {
                log::info!("\t{command}");
                let exit_code = exit_code_of(platform::run_game_command(&run_command(&command)));

                if exit_code != 0 {
                    log::warn!("...launch terminated with nonzero exit code {exit_code}!");
                }
                exit_code
            }
        };
        let elapsed = time_util::now() - start;

        // Batocera's save states: an incremental layout renumbered, the
        // folders listed again (nothing for a game without save states)
        crate::app::save_states::on_game_ended(self);

        scripting::fire_event("game-end", &[]);
        crate::app::services::on_game_end();

        let events = launch_platform::reacquire(events, mister_spec.is_some());
        window::init();
        if let Some(events) = events {
            input_manager::init(events);
        }
        crate::app::volume_control::init();
        window::normalize_next_update();

        // Batocera: the music of the game's system again
        crate::core::audio_manager::resume_music();
        let system = self.get_source_file_data().get_system();
        crate::core::audio_manager::change_playlist(
            &system.get_theme(),
            system.get_theme_folder(),
            true,
        );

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
                crate::core::guis::gui_msg_box::GuiMsgBox::new(&locale::fmt(
                    "{}:\n{}",
                    &[&tr("AN ERROR OCCURRED"), &message],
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
        system_conf::get(STARTUP_GAME_PATH_KEY) == *self.path
    }

    /// LAUNCH THIS GAME AT STARTUP: on, stores the game and the command
    /// [`launch_startup_game`](crate::app::es_main) runs at boot (on a
    /// MiSTer, the MGL to load, written to
    /// `~/.emulationstation/bootgame.mgl`); off, clears them when this game
    /// is the startup game. The caller saves the settings.
    pub fn set_startup_game(&self, on: bool) {
        if on {
            let command = self.startup_command();
            // SEC-7: a line break in the path or the command would write
            // lines of their own into `batocera.conf` (another command run
            // at the next start). An empty command (a system without one,
            // or a command the placeholder lexer refused, already logged)
            // is stored as Batocera stores it: nothing runs at startup.
            if [command.as_str(), &self.path]
                .iter()
                .any(|s| s.contains(['\n', '\r']))
            {
                log::error!(
                    "Startup game: {} cannot be launched at startup (it holds a line break)",
                    self.path
                );
                return;
            }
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
        let choice = self.mister_choice();
        match mister::launcher::prepare_startup(
            spec,
            Path::new(&*self.path),
            &choice,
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

    /// REDETECT ALL GAMES' LANG/REGION for one game (D21): the detection,
    /// overwriting, kept for the gamelist (the metadata is marked changed;
    /// `gamelist::redetect_languages_and_regions` clears the mark again on
    /// the games whose values did not change).
    #[cfg(test)]
    pub fn redetect_language_and_region(&self) {
        if self.r#type != FileType::Game || self.get_system().is_collection() {
            return;
        }
        self.detect_language_and_region(true);
        self.metadata.borrow_mut().set_dirty();
    }

    // Batocera: game files (G-3) ---------------------------------------------

    /// `hasContentFiles()`: a `.m3u`, `.cue`, `.ccd` or `.gdi` game of a
    /// system that lists other extensions too (its members are games of
    /// their own otherwise).
    pub fn has_content_files(&self) -> bool {
        multi_disk::has_content_files(&self.path, &self.source().env_data.search_extensions)
    }

    /// `getContentFiles()`: the files a multi-file game is made of (the
    /// files of a directory game; the files a sheet refers to, see
    /// `system_data::multi_disk::get_content_files`), sorted.
    pub fn get_content_files(&self) -> Vec<String> {
        if self.path.is_empty() {
            return Vec::new();
        }

        if file_system_util::is_directory(&self.path) {
            let mut files = file_system_util::get_dir_content(&self.path, true);
            files.sort();
            return files;
        }

        if self.has_content_files() {
            return multi_disk::get_content_files(&self.path);
        }

        Vec::new()
    }

    /// Batocera's `deleteGameFiles()` for the game itself: removes the game
    /// file and the files it is made of (G-3), or the whole folder of a
    /// directory game. The media are left to the caller, which keeps ES's
    /// check for media shared with another game.
    pub fn delete_game_files(&self) {
        if self.r#type != FileType::Game {
            return;
        }

        let path: &str = &self.path;
        // (game drives: nor a storage's folder of the system)
        if path.is_empty() || self.env_data.storage_roots().iter().any(|r| r == path) {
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
    /// `%BASENAME%`: the file stem (the `game-start` event's, unescaped;
    /// the command's is escaped by `escape_basename`).
    pub basename: String,
    /// `getName()`.
    pub name: String,
}

/// Where launches write the files their command refers to
/// (`%GAMEINFOXML%`, `%CONTROLLERSCONFIG%`, the error
/// message of exit codes 250 and 299).
const LAUNCH_TEMP_DIR: &str = "/tmp";

/// The system configuration key of the startup game's path (E10).
pub const STARTUP_GAME_PATH_KEY: &str = "global.bootgame.path";
/// The system configuration key of the startup game's command (E10).
pub const STARTUP_GAME_CMD_KEY: &str = "global.bootgame.cmd";
/// A startup command that is a MiSTer `load_core` target, not a shell
/// command: `mister:<MGL or MRA path>`.
pub const MISTER_STARTUP_PREFIX: &str = "mister:";

/// The stored startup command at boot: its `%CONTROLLERSCONFIG%`
/// replaced by `controllers` (the players' arguments, known then),
/// escaped for the quoting it is in as at a launch ([`expand_command`]);
/// empty when refused.
///
/// Batocera bug fixed (SEC-7): replaced as plain text, the arguments
/// (a pad's name, from its USB or Bluetooth device) ran commands inside
/// the template's quotes, and a copy of the placeholder inside a game's
/// name was replaced too.
///
/// The stored command was checked against the accepted grammar when it was
/// stored, and holds the values' own escapes (ES's backslashes in a bare
/// `%ROM%`): it is only read for its quotes here, nothing refused.
pub fn expand_startup_command(command: &str, controllers: &str) -> String {
    expand_with(
        command,
        shell_lexer::ShellLexer::lenient(),
        |key, quoting| {
            (key == "CONTROLLERSCONFIG").then(|| as_bare(controllers.to_owned(), quoting))
        },
    )
}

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
/// | `%ROM%`, `%BASENAME%`, `%ROM_RAW%` | ES's, escaped for the quotes the shell is in there (`%ROM_RAW%` too, raw in ES) |
/// | `%SYSTEM%`, `%SYSTEMNAME%` | the system's name, its full name (quoted for the shell, or escaped for the template's own quotes) |
/// | `%EMULATOR%`, `%CORE%` | the game's emulator and core (E1, D9) |
/// | `%HOME%` | the home folder |
/// | `%GAMENAME%` | the game's name (quoted for the shell, or escaped for the template's own quotes) |
/// | `%GAMEINFOXML%` | `/tmp/game.xml`, the game written as a one-entry gamelist |
/// | `%CONTROLLERSCONFIG%` | the players' controllers (E12), see [`controllers`] |
/// | `%NETPLAY%` | Batocera's netplay arguments on a Batocera installation ([`netplay`]), nothing elsewhere |
/// | `%STATE_SLOT%` | the save-state slot the emulator loads from or saves into (Batocera's `-state_slot`), `""` when none (K3) |
/// | `%STATE_FILE%` | the save state to load, escaped for the shell (`-state_file`), `""` when none |
/// | `%AUTOSAVE%` | `1` (load the auto save), `0` (a new game without it), `""` |
/// | `%STATE_ARGS%` | Batocera's arguments as one string: `-state_slot 2 -state_file "..."` (`save_states::LaunchPlaceholders`) |
/// | `%OPTION:<key>%` | the game's value of an option (game, system, then `global.`), quoted for the shell (`custom_features::expand_command`) |
/// | `%RETROARCHCONFIG%` | a RetroArch config file with the game's `retroarch.` options, for `--appendconfig` (`custom_features::expand_command`) |
///
/// ES bug fixed: ES replaced its placeholders one after the other, so a
/// path holding `%BASENAME%` was expanded again.
///
/// `value` also gets the quoting the shell is in where the placeholder
/// starts ([`Quoting`]: bare, `'...'` or `"..."`), so that a value is
/// escaped for it, as [`shell_lexer`] reads the line, the values inserted
/// before included (a raw value, or ES's `\'` in a bare `%ROM%`, opens or
/// closes quotes).
///
/// SEC-7, fail closed: a template that expands a placeholder is refused
/// whole (an error is logged and the command is empty: the game does not
/// launch) when it holds anything outside [`shell_lexer`]'s accepted
/// grammar (plain words, `'...'`, `"..."`, `$NAME`, `${NAME}`, `;`, `&`,
/// `&&`, `||`, `|`, newlines, plain redirections, comments), anywhere in
/// it. A template without placeholders is not read: ES runs it as
/// written.
///
/// Not covered: a template evaluating its own text again
/// (`sh -c "emu '%ROM%'"`, `su -c`, `ssh`) is read here as one shell reads it;
/// the inner shell sees other quotes; neither does a value given to
/// another interpreter (`awk`, `sed`, `perl -e`, `python -c`,
/// `xargs sh -c`, `find -exec` with a bare split value): the template's
/// responsibility.
pub fn expand_command(
    template: &str,
    value: impl FnMut(&str, Quoting) -> Option<String>,
) -> String {
    expand_with(template, shell_lexer::ShellLexer::default(), value)
}

/// [`expand_command`] read by `lexer` (the grammar checked or not).
fn expand_with(
    template: &str,
    mut lexer: shell_lexer::ShellLexer,
    mut value: impl FnMut(&str, Quoting) -> Option<String>,
) -> String {
    let mut out = String::with_capacity(template.len() + 64);
    let mut rest = template;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        lexer.read(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            rest = &rest[start..];
            break;
        };
        // (the state as it is where the placeholder starts; a refusal is
        // decided once the whole template is read)
        let mut probe = lexer.clone();
        let quoting = probe.placeholder();
        match value(&after[..end], quoting) {
            Some(v) => {
                lexer = probe;
                out.push_str(&v);
                // the shell's state after the value: a raw value (or ES's
                // `\'`) may open or close quotes, and the later
                // placeholders are escaped for the state the shell is in
                lexer.read_value(&v);
                rest = &after[end + 1..];
            }
            None => {
                // not a placeholder: its closing '%' may open the next one
                out.push('%');
                lexer.read("%");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    lexer.read(rest);
    if let Err(why) = lexer.finish() {
        log::error!(
            "Launch command refused: it holds {why} (see the accepted grammar): {template}"
        );
        return String::new();
    }
    out
}

/// `OPTION:` followed by a key (at least one character, none of them a
/// blank or `%`): a `%OPTION:<key>%` placeholder.
fn is_option_key(key: &str) -> bool {
    key.strip_prefix("OPTION:")
        .is_some_and(|k| !k.is_empty() && !k.chars().any(|c| c.is_whitespace() || c == '%'))
}

/// The quotes a `<command>` template has opened where a placeholder
/// starts.
pub use crate::core::utils::file_system_util::Quoting;

/// `text` inside a template's double quotes: `\`, `$`, `` ` `` and `"`
/// escaped by a backslash (the characters the shell interprets there).
fn escape_in_double_quotes(text: &str, out: &mut String) {
    for c in text.chars() {
        if matches!(c, '\\' | '$' | '`' | '"') {
            out.push('\\');
        }
        out.push(c);
    }
}

/// A value written for a bare context (arguments already quoted or escaped
/// for the shell), where the template has opened `quoting`: its quotes are
/// closed before the value and reopened after it, so the shell reads the
/// value as it would bare (a `'` of an option's value no longer closes the
/// template's single quotes).
fn as_bare(value: String, quoting: Quoting) -> String {
    match quoting {
        Quoting::Bare => value,
        Quoting::Single => format!("'{value}'"),
        Quoting::Double => format!("\"{value}\""),
    }
}

/// `text` inside a template's single quotes: each `'` closed, escaped and
/// reopened (`'\''`).
fn escape_in_single_quotes(text: &str) -> String {
    text.replace('\'', "'\\''")
}

/// `%BASENAME%` in a `<command>`, escaped for the template's `quoting`.
///
/// ES bug fixed: ES inserted the stem raw, so a ROM named `$(reboot).zip`,
/// ``a`reboot`.zip`` or `a;reboot.zip` ran `reboot` when its command used
/// `%BASENAME%`. The program receives the stem as is inside the
/// `"%BASENAME%"` that templates write around it (the usual MAME-family
/// form) and inside `'%BASENAME%'`. Bare, the shell syntax is escaped by a
/// backslash (`\`, `$`, `` ` ``, `"`, `'`, `;`, `|`, `&`, `(`, `)`, `<`,
/// `>`, `#` (a comment at a word's start, where a backslash-newline is
/// text: the next line ran), the expansions `~ = * ? [ ] { } !` and the
/// control characters: an escaped newline joins the words around it, as
/// a line continuation), and the stem is still split into words at its
/// spaces: ES quirk kept, templates rely on adding their own quotes. The
/// `game-start` event receives the raw stem (the event quotes its
/// arguments itself). `%ROM_RAW%` is escaped the same way.
fn escape_basename(stem: &str, quoting: Quoting) -> String {
    let mut escaped = String::with_capacity(stem.len() + 4);
    match quoting {
        Quoting::Double => escape_in_double_quotes(stem, &mut escaped),
        Quoting::Single => return escape_in_single_quotes(stem),
        Quoting::Bare => {
            for c in stem.chars() {
                if matches!(
                    c,
                    '\\' | '$'
                        | '`'
                        | '"'
                        | '\''
                        | ';'
                        | '|'
                        | '&'
                        | '('
                        | ')'
                        | '<'
                        | '>'
                        | '#'
                        | '~'
                        | '='
                        | '*'
                        | '?'
                        | '['
                        | ']'
                        | '{'
                        | '}'
                        | '!'
                ) || c.is_ascii_control()
                {
                    escaped.push('\\');
                }
                escaped.push(c);
            }
        }
    }
    escaped
}

/// `formatCommandLineArgument(name)`: `"` escaped, the whole quoted when
/// it has a space.
///
/// Batocera bug fixed: only `"` was escaped and only a name with a space
/// quoted, so `$( )` and `` ` `` (expanded inside double quotes) and a
/// spaceless `;` or `|` ran commands from a scraped or edited game name.
/// A name with any character the shell could interpret is quoted, with
/// `\`, `"`, `$` and `` ` `` escaped inside: the emulator receives the same
/// argument for every name that worked before. A template that quotes the
/// placeholder itself (`"%GAMENAME%"`, `'%GAMENAME%'`, `"--title=%GAMENAME%"`)
/// gets the name escaped for its quotes, without quotes of its own: the
/// added quotes closed the template's, so `a;reboot` ran `reboot`.
fn format_command_line_argument(name: &str, quoting: Quoting) -> String {
    match quoting {
        Quoting::Bare => {
            let plain =
                |b: u8| !b.is_ascii() || b.is_ascii_alphanumeric() || b"._/:+,@%=-".contains(&b);
            if name.bytes().all(plain) {
                name.to_owned()
            } else {
                crate::core::scripting::shell_quote(name)
            }
        }
        Quoting::Double => {
            let mut escaped = String::with_capacity(name.len() + 4);
            escape_in_double_quotes(name, &mut escaped);
            escaped
        }
        Quoting::Single => escape_in_single_quotes(name),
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

    // in /tmp: a link another user planted there is replaced, not followed
    match file_system_util::write_file_atomic_no_follow(file, doc.save().as_bytes()) {
        Ok(()) => file_system_util::get_escaped_path(file),
        Err(e) => {
            log::error!("Error saving metadata to \"{file}\": {e}");
            String::new()
        }
    }
}

/// The shell command a game command runs as: itself (ES), or on a Batocera
/// installation Batocera's (`ProcessStartInfo::run`): the compositor
/// variables the environment lacks exported first, the output in
/// Batocera's launch logs (`/dev/null` when the log is disabled), see
/// `installation::batocera_launch_command`. Cost there: one listing of
/// `XDG_RUNTIME_DIR` per launch, only when `SWAYSOCK` is missing.
fn run_command(command: &str) -> String {
    if !crate::core::installation::is_batocera() {
        return command.to_owned();
    }
    let env = crate::core::installation::compositor_env(
        |name| std::env::var(name).ok(),
        |dir| {
            file_system_util::get_dir_content(dir, false)
                .iter()
                .map(|f| file_system_util::get_file_name(f))
                .collect()
        },
    );
    // a missing log folder would stop the redirection, and the game with it
    let log_dir = (log::max_level() != log::LevelFilter::Off)
        .then(|| crate::core::paths::get().log.clone())
        .filter(|dir| file_system_util::is_directory(dir));
    crate::core::installation::batocera_launch_command(command, &env, log_dir.as_deref())
}

/// Batocera's `ApiSystem::launchExternalWindow_before`, `system(command)`
/// and `launchExternalWindow_after` (the file manager of a Batocera
/// installation): `command` runs with the screen, sound and input
/// released, as a game does; then the file caches are dropped (the
/// program may have changed files) and the music starts again. Its exit
/// code.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn run_external_window(command: &str) -> i32 {
    crate::core::audio_manager::deinit();
    crate::app::volume_control::deinit();
    let events = input_manager::deinit();
    window::deinit();
    let events = launch_platform::release(events, false);

    log::info!("\t{command}");
    let exit_code = exit_code_of(platform::run_system_command(command));

    let events = launch_platform::reacquire(events, false);
    // FileSystemCache::reset
    file_system_util::reset_exists_cache();
    file_system_util::reset_directory_cache();
    window::init();
    if let Some(events) = events {
        input_manager::init(events);
    }
    crate::app::volume_control::init();
    window::normalize_next_update();
    // as after a game: the music allowed again, then a song
    crate::core::audio_manager::resume_music();
    crate::core::audio_manager::play_random_music(true);
    exit_code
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
        200 => return tr("THE EMULATOR EXITED UNEXPECTEDLY").to_owned(),
        201 => return tr("BAD COMMAND LINE ARGUMENTS").to_owned(),
        202 => return tr("INVALID CONFIGURATION").to_owned(),
        203 => return tr("UNKNOWN EMULATOR").to_owned(),
        204 => return tr("EMULATOR IS MISSING").to_owned(),
        205 => return tr("CORE IS MISSING").to_owned(),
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
    format!("{} : {exit_code}", tr("UNKNOWN ERROR"))
}

/// The MiSTer replacement of `runSystemCommand(command)` (docs/MISTER.md):
/// load the core (`core`, the game's core choice, replaces the system's
/// in the MGL), then sleep until the menu core is back, and remove the
/// game's MGL (Main no longer needs it). Returns the exit
/// code: 0 when the core started, 205 (CORE IS MISSING) when it is not
/// installed, 1 on other errors (logged).
fn launch_mister_core(
    spec: &mister::spec::MisterSpec,
    path: &str,
    choice: &mister::launcher::GameChoice,
) -> i32 {
    match mister::launcher::launch_with(spec, Path::new(path), choice) {
        Ok(outcome) => {
            let mister::launcher::LaunchOutcome::Started { core, .. } = &outcome;
            log::info!("\tMiSTer core \"{core}\" running {path}");
            // the game's MGL is removed once the menu core is back
            if let Err(e) = mister::launcher::wait_until_menu_after(&outcome) {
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

/// What a game's emulator and core choice needs of its system (the system
/// model of `system_data.rs`; a trait so that the resolution is tested
/// without building systems).
trait SystemEmulators {
    /// `getEmulators()`.
    fn emulators(&self) -> &[EmulatorData];
    /// `getEmulator(true)`.
    fn system_emulator(&self) -> String;
    /// `getCore(true)`.
    fn system_core(&self) -> String;
    /// `getDefaultCore(emulator)`.
    fn default_core(&self, emulator: &str) -> String;
}

impl SystemEmulators for SystemData {
    fn emulators(&self) -> &[EmulatorData] {
        self.get_emulators()
    }

    fn system_emulator(&self) -> String {
        self.get_emulator(true)
    }

    fn system_core(&self) -> String {
        self.get_core(true)
    }

    fn default_core(&self, emulator: &str) -> String {
        self.get_default_core(emulator)
    }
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
        /// The device node (`SDL_JoystickPathForIndex`, `/dev/input/eventN`),
        /// or the `index@guid` key when the source does not know it.
        pub device_path: String,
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
    /// `name`, `devicepath` (when the device has one), `nbbuttons`,
    /// `nbhats`, `nbaxes`.
    ///
    /// Batocera 43's launcher opens each pad by `-p<n>devicepath` (its
    /// `evmapy` hotkeys fail without it); the ES source this port follows
    /// predates the argument. It is left out for a device known only by its
    /// `index@guid` key.
    pub fn command_line(players: &[Option<PlayerDevice>]) -> String {
        let mut command = String::new();
        for (i, device) in players.iter().enumerate() {
            let Some(d) = device else { continue };
            let p = i + 1;
            // Batocera bug fixed: the name (the USB product string or the
            // Bluetooth device name) went into the double quotes unescaped,
            // so `$( )`, `` ` `` or a `"` in it ran commands; `\`, `"`, `$`
            // and `` ` `` are escaped (the launcher gets the same name)
            command += &format!(
                "-p{p}index {} -p{p}guid {} -p{p}name {} ",
                d.index,
                d.guid,
                crate::core::scripting::shell_quote(&d.name)
            );
            if d.device_path.starts_with('/') {
                command += &format!("-p{p}devicepath {} ", d.device_path);
            }
            command += &format!(
                "-p{p}nbbuttons {} -p{p}nbhats {} -p{p}nbaxes {} ",
                d.nb_buttons, d.nb_hats, d.nb_axes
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
        // in /tmp: a link another user planted there is replaced, not
        // followed
        if let Err(e) = file_system_util::write_file_atomic_no_follow(&file, doc.save().as_bytes())
        {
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// `<system>.HiddenExt` (D24, lower-cased, without the dot): games with
    /// one of these extensions are left out; none for collections and
    /// non-game systems (`SystemData::get_hidden_extensions`).
    pub hidden_extensions: Vec<String>,
}

impl DisplayOptions {
    /// The options of `system` (the system the folder belongs to).
    pub fn of(system: &SystemData) -> Self {
        let mut show_hidden = system.get_bool_setting("ShowHiddenFiles");
        if !settings::get_bool("ForceDisableFilters") && ui_mode_controller::is_ui_mode_kiosk() {
            show_hidden = false;
        }

        Self {
            folder_view_mode: FolderViewMode::from_setting(&system.get_folder_view_mode()),
            show_hidden,
            favorites_first: system.get_show_favorites_first(),
            folders_first: settings::get_bool("ShowFoldersFirst"),
            hidden_extensions: system.get_hidden_extensions(),
        }
    }

    /// Whether the list is the children as they are (ES's behavior).
    fn is_plain(&self) -> bool {
        self.folder_view_mode == FolderViewMode::Always
            && self.show_hidden
            && !self.favorites_first
            && !self.folders_first
            && self.hidden_extensions.is_empty()
    }
}

/// Whether the extension of `file`'s name (lower-cased, without the dot)
/// is one of `hidden` (`<system>.HiddenExt`, D24).
fn has_hidden_extension(file: &FileData, hidden: &[String]) -> bool {
    let ext = path_extension(&file.path);
    let ext = ext.strip_prefix('.').unwrap_or(&ext).to_lowercase();
    hidden.contains(&ext)
}

/// Batocera's `GetFileContext`: what `getFilesRecursive(typeMask,
/// displayedOnly = true)` leaves out besides the filter index. Built once
/// per call (two settings lookups, a third when the system has hidden
/// extensions).
struct DisplayedFilesContext {
    /// `ShowHiddenFiles`, off in kiosk mode, overridden by
    /// `<system>.ShowHiddenFiles` `1` / `0`.
    show_hidden: bool,
    /// `<system>.HiddenExt` (lower-cased, without the dot), for game
    /// systems only and only when the mask is exactly `GAME`.
    hidden_extensions: Vec<String>,
}

impl DisplayedFilesContext {
    fn of(system: &SystemData, type_mask: u32) -> Self {
        let mut show_hidden =
            settings::get_bool("ShowHiddenFiles") && !ui_mode_controller::is_ui_mode_kiosk();
        match system_conf::system_override(system.get_name(), "ShowHiddenFiles").as_deref() {
            Some("1") => show_hidden = true,
            Some("0") => show_hidden = false,
            _ => {}
        }

        let hidden_extensions = if type_mask == FileType::Game.mask() {
            system.get_hidden_extensions()
        } else {
            Vec::new()
        };

        Self {
            show_hidden,
            hidden_extensions,
        }
    }

    /// Whether `file`, matching the mask, is kept.
    fn shows(&self, file: &FileData) -> bool {
        if !self.show_hidden && file.is_hidden() {
            return false;
        }

        self.hidden_extensions.is_empty() || !has_hidden_extension(file, &self.hidden_extensions)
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

/// `getSortTypeFromString(desc)`: the sort type with this description
/// (among ES's, then Batocera's added sorts),
/// `"name, ascending"` if none.
pub fn get_sort_type_from_string(desc: &str) -> SortType {
    // find it
    for sort in file_sorts::get_sort_types() {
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
mod memory_tests {
    use std::borrow::Cow;
    use std::rc::Rc;

    use super::{FileData, FileType, path_extension, path_stem};
    use crate::app::system_data::{SystemData, SystemEnvironmentData};
    use crate::core::utils::file_system_util;

    /// The borrowed stem and extension agree with `getStem` and
    /// `getExtension`, and borrow generic paths.
    #[test]
    fn borrowed_stem_and_extension_match_es() {
        let pieces = ["", "/", "\\", "a", "é", ".", "..", "b.c", "//", ".x", "d."];
        let mut inputs = Vec::new();
        for a in pieces {
            for b in pieces {
                for c in pieces {
                    inputs.push(format!("{a}{b}{c}"));
                }
            }
        }
        inputs.push("/roms/nes/Game (USA).v1.nes".to_owned());
        inputs.push("\\\\?\\C:\\roms\\a.zip".to_owned());
        for path in &inputs {
            let stem = path_stem(path);
            let extension = path_extension(path);
            assert_eq!(stem, file_system_util::get_stem(path), "{path:?}");
            assert_eq!(extension, file_system_util::get_extension(path), "{path:?}");
            if matches!(file_system_util::generic_path(path), Cow::Borrowed(_)) {
                assert!(matches!(stem, Cow::Borrowed(_)), "{path:?}");
                assert!(matches!(extension, Cow::Borrowed(_)), "{path:?}");
            }
        }
    }

    /// A collection entry shares its source's path and metadata storage;
    /// each keeps ES's copy semantics (`metadata = mSourceFileData->metadata`
    /// is a copy, refreshed by `refreshMetadata()`).
    #[test]
    fn collection_entries_share_their_source_storage() {
        let _lock = crate::core::test_lock::lock();
        let env = Rc::new(SystemEnvironmentData::default());
        let system = SystemData::new("nes", "nes", env.clone(), "nes", true);
        let coll = SystemData::new("all", "all", env.clone(), "all", true);
        let game = FileData::new(FileType::Game, "/roms/nes/a.nes", &env, &system);
        game.metadata.borrow_mut().set("desc", "a description");
        game.metadata.borrow_mut().set("md5", "abc");

        let entry = FileData::new_collection(&game, &coll);
        assert!(Rc::ptr_eq(&entry.path, &game.path));
        assert!(
            entry
                .metadata
                .borrow()
                .shares_storage_with(&game.metadata.borrow())
        );
        assert_eq!(*entry.metadata.borrow(), *game.metadata.borrow());

        // the source changed: the entry keeps its copy until refreshed
        game.metadata.borrow_mut().set("desc", "changed");
        game.metadata.borrow_mut().set("md5", "def");
        assert_eq!(entry.metadata.borrow().get("desc"), "a description");
        assert_eq!(entry.metadata.borrow().get("md5"), "abc");
        entry.refresh_metadata();
        assert_eq!(entry.metadata.borrow().get("desc"), "changed");
        assert_eq!(entry.metadata.borrow().get("md5"), "def");
        assert!(
            entry
                .metadata
                .borrow()
                .shares_storage_with(&game.metadata.borrow())
        );

        // the entry changed: the source keeps its values
        entry.metadata.borrow_mut().set("desc", "entry");
        entry.metadata.borrow_mut().set("region", "eu");
        assert_eq!(game.metadata.borrow().get("desc"), "changed");
        assert_eq!(game.metadata.borrow().get_opt("region"), None);
        assert!(
            !entry
                .metadata
                .borrow()
                .shares_storage_with(&game.metadata.borrow())
        );
    }
}

pub mod netplay;
mod shell_lexer;

#[cfg(test)]
mod batocera_tests;
