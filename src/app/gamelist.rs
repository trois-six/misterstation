//! Port of `es-app/src/Gamelist.{h,cpp}`: reading `gamelist.xml` into a
//! system's file tree, and writing the changed entries back in place.
//!
//! `updateGamelist` re-reads the existing file, replaces the `<game>` /
//! `<folder>` entries of the changed files and keeps everything else
//! (unknown tags, entries of files not loaded) through the XML writer's
//! round-trip tree. With `AsyncFileIO`, the document is serialized on the
//! calling thread and written by a background thread, like ES's
//! `std::async`; [`wait_for_gamelist_writes`] joins those writes.
//!
//! ES bugs fixed: a rewritten entry keeps the elements and attributes ES
//! does not know (see [`add_file_data_node`]); the file is replaced
//! atomically, and the writes of one path happen in order (see
//! [`update_gamelist`]).
//!
//! MiSTerStation additions (Batocera): the metadata keys Batocera adds are
//! read and written with ES's (see `meta_data`), and with
//! `SaveGamelistsMode` "on exit", each metadata change can be journaled
//! in a small per-game file replayed at the next start after a crash (see
//! [`save_to_gamelist_recovery`]). A dot-file listed in a gamelist is
//! loaded hidden. The gamelist tools are explicit actions: packing
//! ([`pack_gamelist`], run by UPDATE GAMELISTS through
//! [`UpdateGamelists`]), cleaning with removal of unused media
//! ([`cleanup_gamelist`]), resetting the play statistics
//! ([`reset_gamelist_usage_data`]) and saving redetected languages and
//! regions ([`redetect_languages_and_regions`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use crate::app::file_data::{FileData, FileDataRef, FileType, versions};
use crate::app::meta_data::{
    FolderMetadata, GameMetadata, MetaDataList, get_extended_mdd, get_mdd_by_type,
};
use crate::app::system_data::{SystemData, SystemDataRef, system_vector};
use crate::core::settings;
use crate::core::utils::file_system_util;
use crate::core::utils::input_deps;
use crate::core::utils::pugixml::{XmlDocument, XmlNode};
use crate::core::utils::time_util;
use crate::core::utils::xml_writer::{Document, Element, Node, Writer};

// Async gamelist write infrastructure
/// `sGamelistWriteMutex` + `sGamelistPendingWrites`, with the path each
/// write is for (see [`update_gamelist`]).
static GAMELIST_PENDING_WRITES: Mutex<Vec<(String, JoinHandle<()>)>> = Mutex::new(Vec::new());

/// `findOrCreateFile(system, path, type)`: the node of `path` in the
/// system's tree, creating the game (and the folders leading to it) when
/// missing; `None` (with a log) when it cannot be created.
pub(crate) fn find_or_create_file(
    system: &SystemDataRef,
    path: &str,
    r#type: FileType,
) -> Option<FileDataRef> {
    let root = system.get_root_folder();
    let env = system.get_system_env_data();
    // MiSTerStation (game drives): the folder of the storage holding it
    let system_path = if env.has_several_roots() {
        env.root_of(path)
    } else {
        root.get_path()
    };

    // first, verify that path is within the system's root folder
    let (relative, contains) = file_system_util::remove_common_path(path, system_path, true);
    if !contains {
        log::error!(
            "File path \"{path}\" is outside system path \"{}\"",
            system.get_start_path()
        );
        return None;
    }

    let path_list = file_system_util::get_path_list(&relative);

    let mut tree_node: FileDataRef = root.clone();

    // iterate over all subpaths below the provided path
    for (i, path_segment) in path_list.iter().enumerate() {
        let candidate = tree_node
            .get_children_by_filename()
            .get(path_segment)
            .cloned();
        let found = candidate.is_some();
        if let Some(candidate) = candidate {
            tree_node = candidate;
        }

        // this is the end
        if i == path_list.len() - 1 {
            if found {
                return Some(tree_node);
            }

            if r#type == FileType::Folder {
                log::warn!("gameList: folder doesn't already exist, won't create");
                return None;
            }

            let file = FileData::new_unnamed(r#type, path, system.get_system_env_data(), system);

            // skipping arcade assets from gamelist and add only to filesystem
            // (fs) folders, i.e. entriess in gamelist with <folder/> and not to
            // fs-folders which are marked as <game/> in gamelist. NB:
            // treeNode's type (=parent) is determined by the element in the
            // gamelist and not by the fs-type.
            if !file.is_arcade_asset() && tree_node.get_type() == FileType::Folder {
                tree_node.add_child(&file);
            }
            return Some(file);
        }

        if !found {
            // don't create folders unless it's leading up to a game
            // if type is a folder it's gonna be empty, so don't bother
            if r#type == FileType::Folder {
                let abs_folder = file_system_util::get_absolute_path(path_segment, system_path);
                log::warn!(
                    "gameList: folder {abs_folder} absent on fs, no FileData object created. Do remove leftover in gamelist.xml to remediate this warning."
                );
                return None;
            }
            // discard constellations like scummvm/game.svm/game.svm as
            // scummvm/game.svm/ is a GAME and not a FOLDER
            if tree_node.get_type() == FileType::Game {
                let abs_folder = file_system_util::get_absolute_path(path_segment, system_path);
                log::warn!(
                    "gameList: trying to add game '{abs_folder}' to a parent <game/> entry is invalid, no FileData object created. Do remove nested <game/> in gamelist.xml to remediate this warning."
                );
                return None;
            }
            // create folder filedata object (game drives: in the storage
            // of the game, whichever storage the folders above came from)
            let parent_path = if env.has_several_roots() {
                path_list[..i]
                    .iter()
                    .fold(system_path.to_owned(), |p, seg| p + "/" + seg)
            } else {
                tree_node.get_path().to_owned()
            };
            let abs_path = file_system_util::resolve_relative_path(
                &(parent_path + "/" + path_segment),
                system_path,
                false,
                true,
            );
            let folder = FileData::new_unnamed(
                FileType::Folder,
                &abs_path,
                system.get_system_env_data(),
                system,
            );
            log::debug!(
                "folder not found as FileData, adding: {}",
                folder.get_path()
            );

            tree_node.add_child(&folder);
            tree_node = folder;
        }
    }

    None
}

/// The node of `path` in the system's tree when the folder scan listed it
/// as a file or folder that is not a link ([`FileData::is_listed`]), as
/// [`find_or_create_file`] finds it; `None` otherwise.
///
/// Deliberate difference (performance): ES `stat`s every gamelist entry
/// (`Utils::FileSystem::exists`, twice) although the scan listed the
/// folder just before. On MiSTer's exFAT each `stat` is a linear search
/// of the folder (`getdents` fills no dentry cache), quadratic in the
/// folder's size. A file the scan listed exists (unless deleted in the
/// milliseconds between, the race ES's two `stat`s have too); a link may
/// be dangling, and anything not listed (deeper than the scan, another
/// spelling of the name) is still `stat`ed: same entries kept, same "does
/// not exist!" lines.
///
/// Game drives: the node is looked up by the path under the storage
/// holding `path`, and must be in that storage.
fn find_listed_file(system: &SystemDataRef, path: &str) -> Option<FileDataRef> {
    find_file(system, path).filter(|node| node.is_listed())
}

/// The node of `path` in the system's tree, as [`find_or_create_file`]
/// finds it (game drives: in the storage holding `path`), listed by the
/// folder scan or not; `None` when the tree has none (nothing created).
pub(crate) fn find_file(system: &SystemDataRef, path: &str) -> Option<FileDataRef> {
    let root = system.get_root_folder();
    let env = system.get_system_env_data();
    let base = if env.has_several_roots() {
        env.root_of(path)
    } else {
        root.get_path()
    };
    let (relative, contains) = file_system_util::remove_common_path(path, base, true);
    if !contains {
        return None;
    }
    // (the root itself is never an entry)
    if relative.split('/').all(str::is_empty) {
        return None;
    }
    let mut node = root.clone();
    let mut rest = relative.as_str();
    while let Some(start) = rest.find(|c| c != '/') {
        rest = &rest[start..];
        let (segment, after) = rest.split_once('/').unwrap_or((rest, ""));
        let child = node.get_children_by_filename().get(segment).cloned();
        if let Some(child) = child {
            node = child;
            rest = after;
            continue;
        }
        // MiSTerStation: the game of a zip holding one, keyed by its path
        // from the folder holding the zip (`FileData::child_key_in`)
        if after.is_empty() {
            return None;
        }
        let member = node.get_children_by_filename().get(rest).cloned()?;
        node = member;
        break;
    }
    (!env.has_several_roots() || env.root_of(node.get_path()) == base).then_some(node)
}

/// MiSTerStation (Neo Geo ROM sets): whether `path` may be a ROM set of
/// a system whose core loads them: a zip, or a name without extension (a
/// set folder); the catalogue is not read.
fn may_be_romset(env_data: &crate::app::system_data::SystemEnvironmentData, path: &str) -> bool {
    if !env_data
        .mister
        .as_ref()
        .is_some_and(crate::app::mister::spec::MisterSpec::lists_romsets)
    {
        return false;
    }
    let name = file_system_util::get_file_name(path);
    crate::app::mister::romsets::zip_set_name(&name).is_some() || !name.contains('.')
}

/// Game drives: whether the tree has, at `path`'s place under its storage's
/// folder, the file of another storage (the copy Main's order keeps): the
/// entry of `path` is then not loaded. Always false for a system of one
/// folder.
fn is_shadowed(system: &SystemDataRef, path: &str) -> bool {
    let env = system.get_system_env_data();
    if !env.has_several_roots() {
        return false;
    }
    let base = env.root_of(path);
    let (relative, contains) = file_system_util::remove_common_path(path, base, true);
    if !contains {
        return false;
    }
    let mut node = system.get_root_folder().clone();
    for segment in relative.split('/').filter(|s| !s.is_empty()) {
        let Some(child) = node.get_children_by_filename().get(segment).cloned() else {
            return false;
        };
        node = child;
    }
    !Rc::ptr_eq(&node, system.get_root_folder()) && env.root_of(node.get_path()) != base
}

/// One `gamelist.xml` of a system: the one ES reads and writes
/// (`getGamelistPath`, for the games of `<path>`), or, with game drives,
/// the one next to the games of another storage's folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part<'a> {
    /// ES's: `<path>/gamelist.xml` or the home folder's.
    Main,
    /// `<folder>/gamelist.xml` of another storage's folder.
    Storage(&'a str),
}

impl<'a> Part<'a> {
    /// The gamelists of `system`: ES's, then those of its other storages
    /// in Main_MiSTer's order.
    fn all(system: &'a SystemData) -> impl Iterator<Item = Part<'a>> + 'a {
        let env = system.get_system_env_data();
        let start = env.start_path.as_str();
        std::iter::once(Part::Main).chain(
            env.roots
                .iter()
                .filter(move |r| r.as_str() != start)
                .map(|r| Part::Storage(r.as_str())),
        )
    }

    /// The folder its entries' paths are relative to.
    fn root(self, system: &'a SystemData) -> &'a str {
        match self {
            Part::Main => system.get_start_path(),
            Part::Storage(root) => root,
        }
    }

    fn path(self, system: &SystemData, for_write: bool) -> String {
        match self {
            Part::Main => system.get_gamelist_path(for_write),
            Part::Storage(root) => format!("{root}/gamelist.xml"),
        }
    }

    /// Whether `file` is one of its games or folders.
    fn holds(self, system: &SystemData, file: &FileData) -> bool {
        let env = system.get_system_env_data();
        !env.has_several_roots() || env.root_of(file.get_path()) == self.root(system)
    }
}

/// `parseGamelist(system)`: loads gamelist.xml data into a system, then
/// replays the system's recovery entries (see
/// [`save_to_gamelist_recovery`]).
pub fn parse_gamelist(system: &SystemDataRef) {
    // (the library index's builder reads the files as they are, and
    // never writes)
    let building = crate::app::library_index::building();

    // ES bug fixed: with AsyncFileIO, a reload (UPDATE GAMELISTS, a
    // collection change) destroys the systems, which queues their "on
    // exit" writes, then reads the gamelists at once: the old file was
    // read, and its stale entries written back later. The pending write of
    // this system's gamelist lands first.
    if !building {
        wait_for_system_gamelist_writes(system);
    }

    // Batocera: UPDATE GAMELISTS packs them first (see UpdateGamelists)
    if PACK_GAMELISTS.load(Ordering::Relaxed) && !building {
        pack_gamelist(system);
    }

    let xmlpath = system.get_gamelist_path(false);
    parse_gamelist_file(system, &xmlpath, system.get_start_path());
    replay_gamelist_recovery(system, &xmlpath);

    // MiSTerStation (game drives): the gamelist of each other storage's
    // folder, for its games (no recovery entries: they are ES's gamelist's)
    for part in Part::all(system).skip(1) {
        parse_gamelist_file(system, &part.path(system, false), part.root(system));
    }
}

/// ES's `parseGamelist` body: loads `xmlpath`'s entries, relative to
/// `relative_to`, into a system.
fn parse_gamelist_file(system: &SystemDataRef, xmlpath: &str, relative_to: &str) {
    if !file_system_util::exists(xmlpath) {
        return;
    }

    log::info!("Parsing XML file \"{xmlpath}\"...");

    let mut doc = XmlDocument::new();
    let result = doc.load_file(xmlpath);

    if !result.ok() {
        log::error!(
            "Error parsing XML file \"{xmlpath}\"!\n\t{}",
            result.description()
        );
        return;
    }

    let Some(root) = doc.child("gameList") else {
        log::error!("Could not find <gameList> node in gamelist \"{xmlpath}\"!");
        return;
    };

    load_gamelist_entries(system, root, false, relative_to);
}

/// The entry loop of `parseGamelist` over the `<gameList>` element
/// `root`, whose paths are relative to `relative_to`. `replayed`: the
/// entries come from recovery files, and their files stay marked changed
/// so the next save writes them (Batocera's `setDirty`).
fn load_gamelist_entries(
    system: &SystemDataRef,
    root: XmlNode<'_>,
    replayed: bool,
    relative_to: &str,
) {
    let trust_gamelist = settings::get_bool("ParseGamelistOnly");
    let batocera = crate::core::installation::is_batocera();
    let env_data = system.get_system_env_data().clone();
    // the files this gamelist gave an entry already (see below), kept
    // alive: a file the tree does not hold (a game inside a game folder)
    // is dropped after its entry, and a file made later could get its
    // address and be taken for it
    let mut loaded: HashMap<*const FileData, FileDataRef> = HashMap::new();
    // MiSTerStation (SHOW MULTI-GAME ZIPS AS FOLDERS)
    let mut zip_entries = LoneZipEntries::default();

    const TAG_LIST: [&str; 2] = ["game", "folder"];
    const TYPE_LIST: [FileType; 2] = [FileType::Game, FileType::Folder];
    for i in 0..2 {
        let tag = TAG_LIST[i];
        let r#type = TYPE_LIST[i];
        for file_node in root.children_named(tag) {
            let path = file_node.child("path").map_or("", |n| n.text().get());
            let path = file_system_util::resolve_relative_path(path, relative_to, false, true);

            // the file the folder scan listed, which exists: no `stat`
            let listed = if trust_gamelist {
                None
            } else {
                find_listed_file(system, &path)
            };
            if listed.is_none()
                && !trust_gamelist
                && zip_entries.take(system, &path, i == 0, || {
                    MetaDataList::create_from_xml_as(GameMetadata, file_node, relative_to, batocera)
                })
            {
                continue;
            }
            if !trust_gamelist && listed.is_none() && !file_system_util::exists(&path) {
                log::warn!("File \"{path}\" does not exist! Ignoring.");
                continue;
            }
            // game drives: the same game is in the tree from a storage
            // coming first in Main's order
            if listed.is_none() && is_shadowed(system, &path) {
                log::debug!("File \"{path}\" is shadowed by another storage's copy");
                continue;
            }

            // Check whether the file's extension is allowed in the system
            // (Batocera: matched without case, like the scan)
            // (MiSTerStation: a game the scan made is one, a ROM set by
            // its catalogue too; with ParseGamelistOnly, a ROM set's zip
            // or folder of a system loading them is trusted like the rest)
            let scanned_game = listed
                .as_ref()
                .is_some_and(|f| f.get_type() == FileType::Game);
            let trusted_set = trust_gamelist && may_be_romset(&env_data, &path);
            if i == 0 /*game*/
                && !scanned_game
                && !trusted_set
                && !env_data.is_valid_extension(&crate::app::file_data::path_extension(&path))
            {
                log::debug!("file {path} found in gamelist, but has unregistered extension");
                continue;
            }

            // (`findOrCreateFile` finds the listed file)
            match listed.or_else(|| find_or_create_file(system, &path, r#type)) {
                None => {
                    log::error!("Error finding/creating FileData for \"{path}\", skipping.");
                    continue;
                }
                Some(file) if !file.is_arcade_asset() => {
                    zip_entries.own_entry(&file);
                    // Batocera: a second entry of the same file (a
                    // gamelist written by several tools) is loaded into
                    // the metadata of the first, `loadFromXML` setting the
                    // values it holds only; ES replaces the metadata with
                    // the last entry, losing the play count or the genre
                    // only the first one has. Recovery entries hold the
                    // whole entry and still replace it (a value reset to
                    // its default is left out of them).
                    let duplicate =
                        !replayed && loaded.insert(Rc::as_ptr(&file), file.clone()).is_some();

                    // `defaultName`: the name in `file.metadata`, which is
                    // replaced below (read there, not copied). A duplicate
                    // entry is read with Batocera's rule (see `merge`).
                    let mut metadata = MetaDataList::create_from_xml_as(
                        if file.get_type() == FileType::Game {
                            GameMetadata
                        } else {
                            FolderMetadata
                        },
                        file_node,
                        relative_to,
                        batocera || duplicate,
                    );

                    if duplicate {
                        let mut merged = file.metadata.borrow().clone();
                        merged.merge(&metadata, batocera);
                        // Batocera sets the name the entry holds, even
                        // empty, then the file's display name for an
                        // empty one (not the earlier entry's name)
                        if metadata.get("name").is_empty() && file_node.child("name").is_some() {
                            merged.set("name", file.get_display_name());
                        }
                        metadata = merged;
                    }

                    //make sure name gets set if one didn't exist
                    if metadata.get("name").is_empty() {
                        metadata.set_str("name", file.metadata.borrow().get("name"));
                    }

                    // Batocera: a dot-file is a hidden file; listed in a
                    // gamelist, it is hidden like the scan hides it (not
                    // saved unless the entry is rewritten for another change)
                    if !trust_gamelist
                        && metadata.get("hidden") != "true"
                        && file_system_util::is_hidden(&path)
                    {
                        metadata.set("hidden", "true");
                    }

                    if replayed {
                        metadata.set_dirty();
                    } else {
                        metadata.reset_changed_flag();
                    }
                    *file.metadata.borrow_mut() = metadata;
                    versions::changed();
                }
                Some(_) => {}
            }
        }
    }

    zip_entries.apply(replayed);
}

/// MiSTerStation (SHOW MULTI-GAME ZIPS AS FOLDERS): the entries of the
/// zips whose one game is listed in their place, during one reading of
/// gamelist entries. Such an entry is that game's when it has none of
/// its own (wherever that one is in the file); the zip is not added to
/// the tree, and the entry stays in the file for the zip.
#[derive(Default)]
struct LoneZipEntries {
    /// The games listed in place of the zip holding them alone, by the
    /// zip's path, found on the first entry of a zip the tree does not
    /// hold.
    lone_zips: std::cell::OnceCell<HashMap<String, FileDataRef>>,
    /// The zips' entries read, with their games.
    entries: Vec<(FileDataRef, MetaDataList)>,
    /// The games given an entry of their own.
    own: HashSet<*const FileData>,
}

impl LoneZipEntries {
    /// Whether the entry of `path`, which the tree does not hold, is that
    /// of a zip listed as its game: then kept (its metadata read by
    /// `metadata` for a `<game>` entry) for [`apply`](Self::apply).
    fn take(
        &mut self,
        system: &SystemDataRef,
        path: &str,
        game: bool,
        metadata: impl FnOnce() -> MetaDataList,
    ) -> bool {
        if !crate::app::mister::unpack::is_zip(std::path::Path::new(path)) {
            return false;
        }
        let Some(member) = self
            .lone_zips
            .get_or_init(|| system.lone_zip_members())
            .get(path)
            .cloned()
        else {
            return false;
        };
        log::debug!(
            "gameList: {path} is listed as its game {}",
            member.get_path()
        );
        if game {
            self.entries.push((member, metadata()));
        }
        true
    }

    /// `file` was given an entry of its own.
    fn own_entry(&mut self, file: &FileDataRef) {
        self.own.insert(Rc::as_ptr(file));
    }

    /// Gives the zips' entries to their games without their own
    /// (`replayed`: recovery entries, left changed for the next save).
    fn apply(mut self, replayed: bool) {
        for (member, mut metadata) in self.entries {
            if !self.own.insert(Rc::as_ptr(&member)) {
                continue;
            }
            if metadata.get("name").is_empty() {
                metadata.set_str("name", member.metadata.borrow().get("name"));
            }
            if replayed {
                metadata.set_dirty();
            } else {
                metadata.reset_changed_flag();
            }
            *member.metadata.borrow_mut() = metadata;
            versions::changed();
        }
    }
}

/// `addFileDataNode(parent, file, tag, system)`: appends the `<tag>` entry
/// of `file`, unless its only information is its default name.
///
/// ES bug fixed: ES rebuilds a changed entry from the metadata it knows,
/// which drops every other child element and attribute of the entry it
/// replaces (`<md5>`, `<region>`, `id="..."` written by Skraper,
/// Skyscraper or other frontends), on any change, a game launch
/// included. `old` is the entry being replaced: its attributes are kept,
/// and its child elements that are neither `<path>` nor written from the
/// metadata (ES's keys, Batocera's, see
/// [`MetaDataList::rewrites_element`]) are appended after the metadata,
/// in their order. The attributes written from the metadata (`id`) come
/// first. An entry holding only ES's elements gives the same output as
/// ES.
fn add_file_data_node(
    parent: &mut Element,
    file: &FileData,
    tag: &str,
    system: &SystemData,
    old: Option<Element>,
) {
    // MiSTerStation (game drives): relative to its storage's folder
    let relative_to = system.get_system_env_data().root_of(file.get_path());
    let metadata = file.metadata.borrow();
    let display_name = file.get_display_name();
    if let Some(node) = file_data_element(
        &metadata,
        file.get_path(),
        &display_name,
        tag,
        relative_to,
        old,
    ) {
        parent.append_element(node);
    }
}

/// The entry [`add_file_data_node`] writes for `metadata` of the file at
/// `path` (whose default name is `display_name`), its paths relative to
/// `relative_to`; `None` when it would hold the default name only.
fn file_data_element(
    metadata: &crate::app::meta_data::MetaDataList,
    path: &str,
    display_name: &str,
    tag: &str,
    relative_to: &str,
    old: Option<Element>,
) -> Option<Element> {
    //create game and add to parent node
    let mut new_node = Element::new(tag);

    //write metadata
    metadata.append_to_xml(&mut new_node, true, relative_to);

    // what the metadata does not hold of the replaced entry
    let (attributes, unknown) = match old {
        Some(old) => {
            let unknown: Vec<Node> = old
                .children
                .into_iter()
                .filter(|n| {
                    n.as_element()
                        .is_some_and(|e| e.name != "path" && !metadata.rewrites_element(e))
                })
                .collect();
            let attributes: Vec<_> = old
                .attributes
                .into_iter()
                .filter(|a| !metadata.rewrites_attribute(&a.name))
                .collect();
            (attributes, unknown)
        }
        None => (Vec::new(), Vec::new()),
    };

    let first_is_name =
        matches!(new_node.children.first(), Some(Node::Element(e)) if e.name == "name");
    if first_is_name //first element is name
        && new_node.children.len() == 1 //theres only one element
        && new_node.child_text("name") == display_name
    //the name is the default
        && new_node.attributes.is_empty()
        && attributes.is_empty()
        && unknown.is_empty()
    {
        //if the only info is the default name, don't bother with this node
        //delete it and ultimately do nothing
        None
    } else {
        //there's something useful in there so we'll keep the node, add the path

        // try and make the path relative if we can so things still work if we change the rom folder location in the future
        let rel_path = file_system_util::create_relative_path(path, relative_to, false, true);
        new_node
            .prepend_child("path")
            .set_text(rel_path.split('\0').next().unwrap_or(""));
        new_node.attributes.extend(attributes);
        new_node.children.extend(unknown);
        Some(new_node)
    }
}

/// `updateGamelist(system)`: writes currently loaded metadata for a system
/// to gamelist.xml.
pub fn update_gamelist(system: &SystemData) {
    update_gamelist_with(system, WriteMode::Plain);
}

/// How a gamelist save writes the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteMode {
    /// ES's: replaced atomically.
    Plain,
    /// The end of a scraping run (MiSTerStation, Degauss parity): the new
    /// content read back and checked first ([`check_gamelist`]), the
    /// previous file kept as a numbered, dated backup
    /// ([`backup_gamelist`]), then replaced atomically.
    Checked,
}

/// The gamelist save at the end of a scraping run (MiSTerStation addition,
/// Degauss parity): [`update_gamelist`], once per run and system, with
/// [`WriteMode::Checked`]. ES's `GuiScraperMulti` saved the gamelist after
/// every game it scraped; Batocera's background scraper only journals the
/// games ([`save_to_gamelist_recovery`]) and leaves the gamelists to the
/// next save (exit, UPDATE GAMELISTS); here a run writes each gamelist it
/// changed once, when it ends (finished, stopped or failed), whatever
/// `SaveGamelistsMode` says (a scrape is an explicit request to change the
/// gamelists, as in ES).
pub fn save_scraped_gamelist(system: &SystemData) {
    update_gamelist_with(system, WriteMode::Checked);
}

/// [`update_gamelist`] written as `mode` says.
fn update_gamelist_with(system: &SystemData, mode: WriteMode) {
    //We do this by reading the XML again, adding changes and then writing it back,
    //because there might be information missing in our systemdata which would then miss in the new XML.
    //We have the complete information for every game though, so we can simply remove a game
    //we already have in the system from the XML, and then add it back from its GameData information...

    if settings::get_bool("IgnoreGamelist") {
        return;
    }

    // the files an earlier asynchronous write of this gamelist has not
    // saved (yet) are written again
    restore_unsaved_async_writes(system.get_name());

    // Batocera: the changed files are listed first, and a system without
    // any is done before its gamelist is read (ES reads and parses every
    // gamelist at exit, to write none of them back). Only the logs of an
    // unreadable gamelist with nothing to save differ: Batocera's.
    let mut changed_games: Vec<FileDataRef> = Vec::new();
    let mut changed_folders: Vec<FileDataRef> = Vec::new();

    let Some(root_folder) = system.root_folder_opt() else {
        log::error!("Found no root folder for system \"{}\"!", system.get_name());
        return;
    };

    let files =
        root_folder.get_files_recursive(FileType::Game.mask() | FileType::Folder.mask(), false);

    // Stage 1: iterate through all files in memory, checking for changes
    for fit in &files {
        // do not touch if it wasn't changed anyway
        if !fit.metadata.borrow().was_changed() {
            continue;
        }
        // a game of the RomM server, not on the card: the gamelist only
        // describes the user's files
        if fit.is_remote() {
            continue;
        }
        // a Batocera group system holds its child systems' games, which
        // each child saves in its own gamelist
        if !std::ptr::eq(Rc::as_ptr(&fit.get_system()), system) {
            continue;
        }

        // adding item to changed list
        if fit.get_type() == FileType::Game {
            changed_games.push(fit.clone());
        } else {
            changed_folders.push(fit.clone());
        }
    }
    drop(files);

    if changed_games.is_empty() && changed_folders.is_empty() {
        // nothing changed in memory: the recovery entries, if any, are
        // stale (Batocera)
        gamelist_saved(system.get_name(), None);
        return;
    }

    if !system.get_system_env_data().has_several_roots() {
        save_part(system, Part::Main, &changed_games, &changed_folders, mode);
        return;
    }
    // MiSTerStation (game drives): each storage's changes in its own
    // gamelist
    for part in Part::all(system) {
        let games: Vec<FileDataRef> = changed_games
            .iter()
            .filter(|f| part.holds(system, f))
            .cloned()
            .collect();
        let folders: Vec<FileDataRef> = changed_folders
            .iter()
            .filter(|f| part.holds(system, f))
            .cloned()
            .collect();
        if !games.is_empty() || !folders.is_empty() {
            save_part(system, part, &games, &folders, mode);
        } else if part == Part::Main {
            gamelist_saved(system.get_name(), None);
        }
    }
}

/// Stages 2 and 3 of `updateGamelist` for the gamelist `part`: its file
/// rewritten with the changed games and folders of its storage.
fn save_part(
    system: &SystemData,
    part: Part<'_>,
    changed_games: &[FileDataRef],
    changed_folders: &[FileDataRef],
    mode: WriteMode,
) {
    // the recovery entries are ES's gamelist's
    let main = part == Part::Main;
    let xml_read_path = part.path(system, false);
    let Some((xml_content, num_updated, entries)) = rewrite_gamelist_counted(
        system,
        &xml_read_path,
        part.root(system),
        [changed_games, changed_folders],
    ) else {
        return;
    };

    // now write the file

    if num_updated > 0 {
        //make sure the folders leading up to this path exist (or the write will fail)
        let xml_write_path = part.path(system, true);
        file_system_util::create_directory(&file_system_util::get_parent(&xml_write_path));

        log::info!("Added/Updated {num_updated} entities in '{xml_read_path}'");

        // ES bug fixed: ES truncates gamelist.xml in place (a power cut
        // during the save leaves a truncated file ES then refuses to update)
        // and lets two async writes of the same path run at once (the older,
        // longer content could land last, leaving trailing garbage). The
        // file is now replaced atomically (Document::save_file and
        // write_file_atomic), and a write first waits for the pending
        // write of the same path, so the newest content always lands last.
        if !settings::get_bool("AsyncFileIO") {
            if let Some(previous) = take_pending_write(&xml_write_path) {
                let _ = previous.join();
            }
            let start_ts = Instant::now();
            // Document::save_file, keeping the content's size for the
            // recovery entries
            if write_gamelist_file(&xml_write_path, &xml_content, mode, entries).is_err() {
                log::error!(
                    "Error saving gamelist.xml to \"{xml_write_path}\" (for system {})!",
                    system.get_name()
                );
            } else {
                if main {
                    gamelist_saved(system.get_name(), Some(xml_content.len()));
                }
                // ES bug fixed: the saved files are not changed any more
                reset_changed_flags([changed_games, changed_folders]);
                crate::app::library_index::touched(system.get_name());
            }
            log::info!(
                "Saved gamelist.xml for system \"{}\" in {} ms",
                system.get_name(),
                start_ts.elapsed().as_millis()
            );
        } else {
            // Serialize the XML document to a string on the main thread,
            // then write the string to file on a background thread to
            // avoid blocking the UI on slow NAS I/O.
            let sys_name = system.get_name().to_owned();
            // the recovery entries written from now on are for this content
            let recovery = if main {
                set_recovery_gamelist_size(&sys_name, xml_content.len());
                recovery_dir_if_any(&sys_name)
            } else {
                None
            };
            let write_state = remember_async_write(&sys_name, [changed_games, changed_folders]);

            // Clean up finished futures
            let mut pending = lock_pending_writes();
            let (finished, running): (Vec<_>, Vec<_>) = std::mem::take(&mut *pending)
                .into_iter()
                .partition(|(_, f)| f.is_finished());
            for (_, f) in finished {
                let _ = f.join();
            }
            *pending = running;

            let previous = pending
                .iter()
                .position(|(path, _)| *path == xml_write_path)
                .map(|i| pending.swap_remove(i).1);
            let path = xml_write_path.clone();
            let handle = std::thread::spawn(move || {
                // the older content of this path lands first
                if let Some(previous) = previous {
                    let _ = previous.join();
                }

                let start_ts = Instant::now();

                if write_gamelist_file(&xml_write_path, &xml_content, mode, entries).is_err() {
                    log::error!(
                        "Error saving gamelist.xml to \"{xml_write_path}\" (for system {sys_name})!"
                    );
                    write_state.store(ASYNC_WRITE_FAILED, Ordering::Release);
                } else {
                    write_state.store(ASYNC_WRITE_SAVED, Ordering::Release);
                    crate::app::library_index::touched(&sys_name);
                    if let Some(recovery) = recovery {
                        // saved: the recovery entries are in the gamelist
                        // now (an entry journaled while this write was in
                        // flight goes too; its file is still changed in
                        // memory and is saved again on exit)
                        remove_recovery_dir(&sys_name, &recovery);
                    }
                }

                log::info!(
                    "Saved gamelist.xml for system \"{sys_name}\" in {} ms",
                    start_ts.elapsed().as_millis()
                );
            });
            pending.push((path, handle));
        }
    } else {
        // nothing changed in memory: the recovery entries, if any, are
        // stale (Batocera)
        if main {
            gamelist_saved(system.get_name(), None);
        }
        // ES bug fixed: nothing to write for them, the gamelist holds what
        // they hold
        reset_changed_flags([changed_games, changed_folders]);
    }
}

/// ES bug fixed: ES never resets the changed flag of a saved file, so its
/// entry is rewritten (with the same content) at every later save, and a
/// system with one game launched since start-up re-reads and rewrites
/// its gamelist at every save. The flags of the files a save wrote are
/// reset once the file is written. Each entry is written as before; a
/// later save no longer moves the entries saved earlier to the end.
fn reset_changed_flags(changed_lists: [&[FileDataRef]; 2]) {
    for file in changed_lists.into_iter().flatten() {
        file.metadata.borrow_mut().reset_changed_flag();
    }
}

/// [`AsyncSave::state`] while the write runs.
const ASYNC_WRITE_RUNNING: u8 = 0;
/// [`AsyncSave::state`] once the file is written.
const ASYNC_WRITE_SAVED: u8 = 1;
/// [`AsyncSave::state`] when the write failed.
const ASYNC_WRITE_FAILED: u8 = 2;

/// An `AsyncFileIO` write of a system's gamelist: its files' changed
/// flags are reset when it starts, and raised again by the next save of
/// that gamelist unless the write landed (see
/// [`restore_unsaved_async_writes`]).
struct AsyncSave {
    system: String,
    state: std::sync::Arc<std::sync::atomic::AtomicU8>,
    files: Vec<std::rc::Weak<FileData>>,
}

thread_local! {
    /// The asynchronous writes not followed by another save of the same
    /// gamelist yet (at most one per system).
    static ASYNC_SAVES: std::cell::RefCell<Vec<AsyncSave>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Records the asynchronous write of `system`'s changed files, whose
/// flags are reset (see [`reset_changed_flags`]); the writer thread sets
/// the returned state.
fn remember_async_write(
    system: &str,
    changed_lists: [&[FileDataRef]; 2],
) -> std::sync::Arc<std::sync::atomic::AtomicU8> {
    let state = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(ASYNC_WRITE_RUNNING));
    let files = changed_lists
        .into_iter()
        .flatten()
        .map(Rc::downgrade)
        .collect();
    reset_changed_flags(changed_lists);
    ASYNC_SAVES.with_borrow_mut(|saves| {
        saves.push(AsyncSave {
            system: system.to_owned(),
            state: state.clone(),
            files,
        });
    });
    state
}

/// Marks changed again the files of `system`'s earlier asynchronous
/// writes that failed or are still running (the gamelist read next may
/// not hold them), and forgets those writes.
fn restore_unsaved_async_writes(system: &str) {
    ASYNC_SAVES.with_borrow_mut(|saves| {
        saves.retain(|save| {
            if save.system != system {
                return true;
            }
            if save.state.load(Ordering::Acquire) != ASYNC_WRITE_SAVED {
                for file in save.files.iter().filter_map(std::rc::Weak::upgrade) {
                    file.metadata.borrow_mut().set_dirty();
                }
            }
            false
        });
    });
}

/// The tags of `updateGamelist`'s two passes.
const TAG_LIST: [&str; 2] = ["game", "folder"];

/// Merges `later`, a later gamelist entry of the same file, into `old`, as
/// the entries were loaded (`MetaDataList::merge`): each attribute of
/// `later` replaces `old`'s of the same name, or is appended; the child
/// elements of `later` of one name replace all of `old`'s of that name,
/// at the first one's place, or are appended (a `<scrap>` is one
/// scraper's: matched by its `name` attribute). So repeated elements of
/// another program and the scrape dates of a scraper the metadata does not
/// know are kept. Only the elements and attributes the metadata does not
/// rewrite are kept from the result (`add_file_data_node`).
fn merge_entry(old: &mut Element, later: Element) {
    /// What a child element replaces: the elements of its name, or, for a
    /// `<scrap>`, of its scraper.
    fn key(n: &Node) -> Option<(&str, Option<&str>)> {
        let Node::Element(e) = n else { return None };
        let scraper = (e.name == "scrap").then(|| e.attribute("name").unwrap_or_default());
        Some((e.name.as_str(), scraper))
    }
    for attribute in later.attributes {
        match old.attributes.iter_mut().find(|a| a.name == attribute.name) {
            Some(a) => a.value = attribute.value,
            None => old.attributes.push(attribute),
        }
    }
    let mut later: Vec<Option<Node>> = later
        .children
        .into_iter()
        .filter(|n| key(n).is_some())
        .map(Some)
        .collect();
    let keys: Vec<(String, Option<String>)> = later
        .iter()
        .flatten()
        .filter_map(key)
        .map(|(name, scraper)| (name.to_owned(), scraper.map(str::to_owned)))
        .collect();
    for i in 0..later.len() {
        // the first child of a key, which takes the others of its key
        if later[i].is_none() {
            continue;
        }
        let k = Some((keys[i].0.as_str(), keys[i].1.as_deref()));
        // (the elements before the first one of the key stay)
        let at = old.children.iter().position(|n| key(n) == k);
        old.children.retain(|n| key(n) != k);
        let group: Vec<Node> = (i..later.len())
            .filter(|&j| keys[j] == keys[i])
            .filter_map(|j| later[j].take())
            .collect();
        let at = at.unwrap_or(old.children.len());
        old.children.splice(at..at, group);
    }
}

/// Stage 2 of `updateGamelist`: the content of the gamelist at
/// `xml_read_path` (an empty `<gameList>` when there is none, its paths
/// relative to `relative_to`) with the
/// entries of `changes` (games, then folders) removed and appended again
/// from their metadata, and the number of entries written; `None`, after
/// ES's logs, when the existing file cannot be read.
///
/// ES loads the file into a modifiable document, removes and appends
/// entries, then saves it. The output is written here straight from the
/// parsed document, its entries in order but the removed ones, then the
/// new ones ([`Writer`]): the same bytes (a test checks them against the
/// document path, `tests::rewrite_gamelist_with_document`) without
/// copying the thousands of entries of a large gamelist into owned
/// strings.
#[cfg(test)]
fn rewrite_gamelist(
    system: &SystemData,
    xml_read_path: &str,
    relative_to: &str,
    changed_list: [&[FileDataRef]; 2],
) -> Option<(String, usize)> {
    rewrite_gamelist_counted(system, xml_read_path, relative_to, changed_list)
        .map(|(content, updated, _)| (content, updated))
}

/// [`rewrite_gamelist`], with the number of `<game>` and `<folder>`
/// entries of the content (checked by [`check_gamelist`]).
fn rewrite_gamelist_counted(
    system: &SystemData,
    xml_read_path: &str,
    relative_to: &str,
    changed_list: [&[FileDataRef]; 2],
) -> Option<(String, usize, usize)> {
    let mut doc = XmlDocument::new();

    if file_system_util::exists(xml_read_path) {
        //parse an existing file first
        let result = doc.load_file(xml_read_path);

        if !result.ok() {
            log::error!(
                "Error parsing XML file \"{xml_read_path}\"!\n\t{}",
                result.description()
            );
            return None;
        }

        if doc.child("gameList").is_none() {
            log::error!("Could not find <gameList> node in gamelist \"{xml_read_path}\"!");
            return None;
        }
    }
    // else: an empty gamelist to append to
    let root = doc.child("gameList");
    let entries: Vec<XmlNode<'_>> = root.map(|r| r.children().collect()).unwrap_or_default();
    // the entries removed
    let mut removed = vec![false; entries.len()];
    // the entries appended
    let mut appended = Element::new("gameList");

    //now we have all the information from the XML. now iterate through all our games and add information from there
    let mut num_updated = 0;

    // Stage 2: iterate XML if needed, to remove and add changed items
    for i in 0..2 {
        let tag = TAG_LIST[i];
        let changes = changed_list[i];

        // check for changed items of this type
        if !changes.is_empty() {
            // check if the item already exists in the XML
            // if it does, remove all corresponding items before adding
            // (ES compares each entry with every change; a set of the
            // changed paths gives the same result)
            let changed_paths: HashSet<&str> = changes.iter().map(|c| c.get_path()).collect();
            // the removed entries of each changed file, merged, to keep
            // what ES does not know of it (see add_file_data_node).
            // Batocera bug fixed: Batocera removes only the last entry of
            // a file listed twice; the first one, kept, overrode the
            // rewritten entry at the next start (a reset play count came
            // back). As ES, every entry is removed, and the one written
            // holds what they all held.
            // ES bug fixed: ES removes the entries of the file's tag only;
            // a game listed as a `<folder>` (or a folder as a `<game>`)
            // kept that entry, loaded after the one written (the folders
            // come second), so every change of the game was lost at the
            // next start. Its entries of both tags are removed, as
            // Batocera removes the file's entry whatever its tag.
            let mut old_nodes: HashMap<String, Element> = HashMap::new();
            for (index, file_node) in entries.iter().enumerate() {
                if removed[index]
                    || !file_node.is_element()
                    || !TAG_LIST.contains(&file_node.name())
                {
                    continue;
                }

                let Some(path_node) = file_node.child("path") else {
                    // (ES's message, for the entries of this pass's tag)
                    if file_node.name() == tag {
                        log::error!("<{tag}> node contains no <path> child!");
                    }
                    continue;
                };

                // apply the same transformation as in Gamelist::parseGamelist
                let xmlpath = file_system_util::resolve_relative_path(
                    path_node.text().get(),
                    relative_to,
                    false,
                    true,
                );

                if changed_paths.contains(xmlpath.as_str()) {
                    // found it
                    removed[index] = true;
                    let entry = Element::from_dom(*file_node);
                    match old_nodes.entry(xmlpath) {
                        std::collections::hash_map::Entry::Vacant(v) => {
                            v.insert(entry);
                        }
                        std::collections::hash_map::Entry::Occupied(mut o) => {
                            merge_entry(o.get_mut(), entry);
                        }
                    }
                }
            }

            // add items to XML
            for cfit in changes {
                // it was either removed or never existed to begin with; either way, we can add it now
                let old = old_nodes.remove(cfit.get_path());
                add_file_data_node(&mut appended, cfit, tag, system, old);
                num_updated += 1;
            }
        }
    }

    if num_updated == 0 {
        return Some((String::new(), 0, 0));
    }
    let is_entry = |name: &str| TAG_LIST.contains(&name);
    let entry_count = entries
        .iter()
        .zip(&removed)
        .filter(|(e, r)| !**r && e.is_element() && is_entry(e.name()))
        .count()
        + appended
            .children
            .iter()
            .filter(|n| matches!(n, Node::Element(e) if is_entry(&e.name)))
            .count();

    // doc.save()
    let mut w = Writer::new();
    let write_root = |w: &mut Writer, root: Option<XmlNode<'_>>| {
        w.start_element("gameList");
        if let Some(root) = root {
            for a in root.attributes() {
                w.attribute(a.name(), a.value());
            }
        }
        for (entry, _) in entries.iter().zip(&removed).filter(|(_, r)| !**r) {
            w.dom_node(*entry);
        }
        for node in &appended.children {
            w.node(node);
        }
        w.end_element();
    };
    match root {
        Some(root) => {
            for node in doc.children() {
                if node == root {
                    write_root(&mut w, Some(root));
                } else {
                    w.dom_node(node);
                }
            }
        }
        None => write_root(&mut w, None),
    }
    Some((w.finish(), num_updated, entry_count))
}

// Checked writes (the end of a scraping run) --------------------------------------

/// How many backups of a gamelist the scraper keeps: each is a whole copy
/// of the gamelist (a few megabytes for a large arcade list), so a few
/// only; three cover the last runs, the oldest one removed first.
pub const GAMELIST_BACKUPS_KEPT: usize = 3;

/// Writes `content` to the gamelist `path` (atomically) as `mode` says;
/// `entries`: its number of entries, for the check.
fn write_gamelist_file(
    path: &str,
    content: &str,
    mode: WriteMode,
    entries: usize,
) -> std::io::Result<()> {
    if mode == WriteMode::Checked {
        if let Err(e) = check_gamelist(content, entries) {
            log::error!("Gamelist \"{path}\" not written, the new content is invalid: {e}");
            return Err(std::io::Error::other(e));
        }
        if let Err(e) = backup_gamelist(path, time_util::now()) {
            log::error!("Gamelist \"{path}\" not written, no backup could be made: {e}");
            return Err(e);
        }
    }
    file_system_util::write_file_atomic(path, content.as_bytes())
}

/// Reads `content` back as a gamelist is loaded: it must parse, have a
/// `<gameList>` and hold `entries` games and folders.
fn check_gamelist(content: &str, entries: usize) -> Result<(), String> {
    let mut doc = XmlDocument::new();
    let result = doc.load_string(content);
    if !result.ok() {
        return Err(result.description().to_owned());
    }
    let Some(root) = doc.child("gameList") else {
        return Err("no <gameList>".to_owned());
    };
    let found = root
        .children()
        .filter(|n| n.is_element() && TAG_LIST.contains(&n.name()))
        .count();
    if found != entries {
        return Err(format!("{found} entries where {entries} were written"));
    }
    Ok(())
}

/// The number of a backup of the gamelist named `name`
/// (`gamelist.xml.<number>-<date>.bak`), if `file` is one.
fn backup_number(name: &str, file: &str) -> Option<u64> {
    let rest = file
        .strip_prefix(name)?
        .strip_prefix('.')?
        .strip_suffix(".bak")?;
    let (number, _) = rest.split_once('-')?;
    number.parse().ok()
}

/// Copies the gamelist `path`, if it exists, to
/// `gamelist.xml.<number>-<YYYYMMDDTHHMMSS>.bak` next to it, `now` the
/// date, then removes the oldest backups past [`GAMELIST_BACKUPS_KEPT`].
///
/// The number follows the highest one there (the files are ordered by
/// it, not by date): a clock still at 1970 (no clock battery, no network)
/// or set back never makes two backups collide nor removes the newest
/// one. The copy is synced before the gamelist is replaced.
fn backup_gamelist(path: &str, now: time_util::TimeT) -> std::io::Result<()> {
    // (the file itself: the existence cache may not know a file written
    // since it was asked)
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Ok(());
    }
    let dir = file_system_util::get_parent(path);
    let name = file_system_util::get_file_name(path);
    let mut numbers: Vec<(u64, String)> = std::fs::read_dir(&dir)?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let file = e.file_name().to_str()?.to_owned();
            backup_number(&name, &file).map(|n| (n, file))
        })
        .collect();
    numbers.sort();
    let mut number = numbers.last().map_or(1, |(n, _)| n + 1);
    let date = time_util::time_to_string(now, "%Y%m%dT%H%M%S");
    let mut backup = format!("{dir}/{name}.{number:04}-{date}.bak");
    while std::path::Path::new(&backup).exists() {
        number += 1;
        backup = format!("{dir}/{name}.{number:04}-{date}.bak");
    }
    std::fs::copy(path, &backup)?;
    std::fs::File::open(&backup)?.sync_all()?;
    file_system_util::note_file_created(&backup);
    numbers.push((number, format!("{name}.{number:04}-{date}.bak")));
    let excess = numbers.len().saturating_sub(GAMELIST_BACKUPS_KEPT);
    for (_, old) in numbers.into_iter().take(excess) {
        let _ = std::fs::remove_file(format!("{dir}/{old}"));
    }
    log::info!("Gamelist \"{path}\" backed up to \"{backup}\"");
    Ok(())
}

// Gamelist recovery (Batocera) ---------------------------------------------------
//
// With `SaveGamelistsMode` "on exit", ES writes the gamelists only when it
// quits: a crash or a power cut loses every play count, favorite and edit
// of the session. Batocera journals each change in a small file,
// `~/.emulationstation/recovery/<system>/<path of the file>.xml`, holding
// the file's entry and the size of the gamelist it applies to
// (`<gameList parentHash="size">`). At the next start, the entries whose
// size matches the system's gamelist are loaded on top of it and marked
// changed; a save of the gamelist removes them.
//
// Free when unused: nothing is read or written in the other modes; at
// start, one `readdir` of `recovery/` (absent: one failed `open`) for
// all systems; the gamelist size is read (one `stat`) only when a system
// has recovery entries or journals its first change.

/// The systems that have a recovery folder, read once from `recovery/`
/// (with the recovery folder they were read from: the home path can
/// change), then kept up to date by the writes and removals.
static RECOVERY_SYSTEMS: Mutex<Option<(String, HashSet<String>)>> = Mutex::new(None);

/// The size of the gamelist each system's recovery entries are for, by
/// recovery folder, once known.
static RECOVERY_GAMELIST_SIZES: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// `~/.emulationstation/recovery`.
fn recovery_root() -> String {
    crate::core::paths::user_es() + "/recovery"
}

/// Batocera's `getGamelistRecoveryPath(system)`.
fn recovery_dir(system_name: &str) -> String {
    recovery_root() + "/" + system_name
}

/// MiSTerStation (library index): whether `system_name` has gamelist
/// recovery entries (see [`recovery_dir_if_any`]).
pub(crate) fn has_recovery_entries(system_name: &str) -> bool {
    recovery_dir_if_any(system_name).is_some()
}

/// MiSTerStation (library index): sets the gamelist size the recovery
/// entries of the folder `dir` are for, as replaying them does.
pub(crate) fn set_recovery_size_of_dir(dir: &str, size: u64) {
    lock(&RECOVERY_GAMELIST_SIZES).insert(dir.to_owned(), size);
}

/// Forgets the listing of `recovery/` and the recovery sizes, as a new
/// process starts (tests).
#[cfg(test)]
pub(crate) fn forget_recovery_state() {
    *lock(&RECOVERY_SYSTEMS) = None;
    lock(&RECOVERY_GAMELIST_SIZES).clear();
}

/// MiSTerStation (library index): whether UPDATE GAMELISTS is packing the
/// gamelists (see [`PACK_GAMELISTS`]).
pub(crate) fn packing() -> bool {
    PACK_GAMELISTS.load(Ordering::Relaxed)
}

/// The recovery folder of `system_name` when it has one (the first call
/// lists `recovery/`).
fn recovery_dir_if_any(system_name: &str) -> Option<String> {
    let root = recovery_root();
    let mut systems = lock(&RECOVERY_SYSTEMS);
    if systems.as_ref().is_none_or(|(r, _)| *r != root) {
        let names = std::fs::read_dir(&root)
            .map(|dir| {
                dir.flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        *systems = Some((root.clone(), names));
    }
    let (_, names) = systems.as_ref().expect("set above");
    names
        .contains(system_name)
        .then(|| root + "/" + system_name)
}

/// Records whether `system_name` has a recovery folder (when `recovery/`
/// was already listed).
fn set_has_recovery(system_name: &str, present: bool) {
    let root = recovery_root();
    if let Some((r, names)) = lock(&RECOVERY_SYSTEMS).as_mut()
        && *r == root
    {
        if present {
            names.insert(system_name.to_owned());
        } else {
            names.remove(system_name);
        }
    }
}

/// The recorded gamelist size of `system_name`'s recovery entries.
fn set_recovery_gamelist_size(system_name: &str, size: usize) {
    lock(&RECOVERY_GAMELIST_SIZES).insert(recovery_dir(system_name), size as u64);
}

/// Removes the recovery folder `dir` of `system_name`.
fn remove_recovery_dir(system_name: &str, dir: &str) {
    if let Err(e) = std::fs::remove_dir_all(dir)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("Could not remove the gamelist recovery folder \"{dir}\": {e}");
        return;
    }
    set_has_recovery(system_name, false);
    crate::app::library_index::touched(system_name);
}

/// After a synchronous gamelist save of `system_name` (`size`: the size
/// written) or an update with nothing to save (`None`): Batocera's
/// `clearTemporaryGamelistRecovery`.
fn gamelist_saved(system_name: &str, size: Option<usize>) {
    if let Some(size) = size {
        set_recovery_gamelist_size(system_name, size);
    }
    if let Some(dir) = recovery_dir_if_any(system_name) {
        remove_recovery_dir(system_name, &dir);
    }
}

/// The size of `system`'s gamelist the recovery entries are for: the
/// size at the last save, else the current file's (0 when there is none).
fn recovery_gamelist_size(system: &SystemData) -> u64 {
    let dir = recovery_dir(system.get_name());
    let mut sizes = lock(&RECOVERY_GAMELIST_SIZES);
    *sizes.entry(dir).or_insert_with(|| {
        std::fs::metadata(system.get_gamelist_path(false)).map_or(0, |m| m.len())
    })
}

/// The recovery file of `file` (a game or folder of `system`'s tree):
/// its path relative to the system's folder, plus `.xml`. (Batocera
/// replaces the extension, so `a.zip` and `a.7z` share a file.)
fn recovery_file_path(system: &SystemData, file: &FileData) -> Option<String> {
    let (relative, contains) = file_system_util::remove_common_path(
        file.get_path(),
        system.get_root_folder().get_path(),
        true,
    );
    if !contains || relative.is_empty() {
        return None;
    }
    Some(recovery_dir(system.get_name()) + "/" + &relative + ".xml")
}

/// Batocera's `saveToGamelistRecovery(file)`: with `SaveGamelistsMode`
/// "on exit", journals the metadata of `file` (a game or folder of a game
/// system, not a collection entry: pass its source file) so a crash
/// before the gamelist is saved does not lose it. To be called where ES
/// calls `onMetaDataSavePoint()` (launch statistics, metadata editor,
/// favorites...). `true` if an entry was written.
///
/// One small file written (atomically) per call; nothing in the other
/// modes. An entry with only its default name removes the file instead
/// (Batocera leaves the previous entry, which would come back).
pub fn save_to_gamelist_recovery(file: &FileData) -> bool {
    if settings::get_string("SaveGamelistsMode") != "on exit"
        || settings::get_bool("IgnoreGamelist")
    {
        return false;
    }

    let system = file.get_system();
    if system.is_collection() || file.get_type() == FileType::Placeholder || file.is_remote() {
        return false;
    }
    let Some(path) = recovery_file_path(&system, file) else {
        return false;
    };

    let mut doc = Document::new();
    let root = doc.append_child("gameList");
    root.append_attribute("parentHash", recovery_gamelist_size(&system).to_string());
    let tag = if file.get_type() == FileType::Game {
        "game"
    } else {
        "folder"
    };
    add_file_data_node(root, file, tag, &system, None);
    if root.children.is_empty() {
        let _ = std::fs::remove_file(&path);
        return false;
    }

    let parent = file_system_util::get_parent(&path);
    if let Err(e) = std::fs::create_dir_all(&parent) {
        log::error!(
            "Error saving metadata to \"{path}\" (for system {}): {e}",
            system.get_name()
        );
        return false;
    }
    set_has_recovery(system.get_name(), true);
    crate::app::library_index::touched(system.get_name());
    if let Err(e) = file_system_util::write_file_atomic(&path, doc.save().as_bytes()) {
        log::error!(
            "Error saving metadata to \"{path}\" (for system {}): {e}",
            system.get_name()
        );
        return false;
    }
    true
}

/// Batocera's `removeFromGamelistRecovery(file)`: removes the recovery
/// entry of `file` (a game being deleted). `true` if there was one.
pub fn remove_from_gamelist_recovery(file: &FileData) -> bool {
    let system = file.get_system();
    if system.is_collection() || recovery_dir_if_any(system.get_name()).is_none() {
        return false;
    }
    recovery_file_path(&system, file).is_some_and(|path| std::fs::remove_file(path).is_ok())
}

/// The recovery part of Batocera's `parseGamelist`: loads the recovery
/// entries of `system` made for its gamelist at `xmlpath` (same size),
/// marking their files changed. Entries made for another gamelist (saved
/// since, by MiSTerStation or another program) are ignored.
fn replay_gamelist_recovery(system: &SystemDataRef, xmlpath: &str) {
    let recovery = recovery_dir_if_any(system.get_name());
    crate::app::library_index::note_recovery(system.get_name(), recovery.is_some());
    let Some(dir) = recovery else {
        return;
    };

    let metadata = std::fs::metadata(xmlpath);
    input_deps::note_file(xmlpath, metadata.as_ref().ok());
    let size = metadata.map_or(0, |m| m.len());
    if crate::app::library_index::building() {
        crate::app::library_index::note_recovery_size(&dir, size);
    } else {
        lock(&RECOVERY_GAMELIST_SIZES).insert(dir.clone(), size);
    }

    for path in file_system_util::get_dir_content(&dir, true) {
        if !path.ends_with(".xml") || !file_system_util::is_regular_file(&path) {
            continue;
        }

        log::info!("Parsing XML file \"{path}\"...");

        let mut doc = XmlDocument::new();
        let result = doc.load_file(&path);
        if !result.ok() {
            log::error!(
                "Error parsing XML file \"{path}\"!\n\t{}",
                result.description()
            );
            continue;
        }
        let Some(root) = doc.child("gameList") else {
            log::error!("Could not find <gameList> node in gamelist \"{path}\"!");
            continue;
        };
        let parent_size = root
            .attribute("parentHash")
            .and_then(|a| a.value().parse::<u64>().ok());
        if parent_size != Some(size) {
            log::warn!("gamelist size don't match ! ({path})");
            continue;
        }

        load_gamelist_entries(system, root, true, system.get_start_path());
    }
}

// Gamelist tools (Batocera) ------------------------------------------------------
//
// Explicit actions: UPDATE GAMELISTS packs the gamelists while the systems
// reload, and the developer menu cleans them, resets the play statistics
// and redetects the languages and regions. Nothing here runs, reads or
// allocates until one of them is called; their file checks bypass the
// `exists` cache (they are about files that changed on disk).

/// Batocera's `PackGamelists` setting: set while UPDATE GAMELISTS reloads
/// the systems (see [`UpdateGamelists`]); [`parse_gamelist`] then packs
/// each gamelist before reading it. Atomic: systems may load on worker
/// threads.
static PACK_GAMELISTS: AtomicBool = AtomicBool::new(false);

/// UPDATE GAMELISTS (Batocera's `reloadAllGames` with `updateGameLists`):
/// created before the systems are reloaded, dropped after. Meanwhile the
/// gamelists are read and their ROMs checked (`ParseGamelistOnly` and
/// `IgnoreGamelist` off, multi-disk content removed), and when the user
/// trusts the gamelists (`ParseGamelistOnly` on), each one is packed
/// first ([`pack_gamelist`]): their missing ROMs would not be noticed
/// otherwise. The settings are restored on drop.
#[must_use = "the reload must happen while the guard is alive"]
pub struct UpdateGamelists {
    parse_gamelist_only: bool,
    ignore_gamelist: bool,
    remove_multi_disk_content: bool,
}

impl UpdateGamelists {
    /// Sets the reload up.
    pub fn begin() -> Self {
        let saved = Self {
            parse_gamelist_only: settings::get_bool("ParseGamelistOnly"),
            ignore_gamelist: settings::get_bool("IgnoreGamelist"),
            remove_multi_disk_content: settings::get_bool("RemoveMultiDiskContent"),
        };
        settings::set_bool("ParseGamelistOnly", false);
        settings::set_bool("IgnoreGamelist", false);
        settings::set_bool("RemoveMultiDiskContent", true);
        PACK_GAMELISTS.store(saved.parse_gamelist_only, Ordering::Relaxed);
        saved
    }
}

impl Drop for UpdateGamelists {
    fn drop(&mut self) {
        settings::set_bool("ParseGamelistOnly", self.parse_gamelist_only);
        settings::set_bool("IgnoreGamelist", self.ignore_gamelist);
        settings::set_bool("RemoveMultiDiskContent", self.remove_multi_disk_content);
        PACK_GAMELISTS.store(false, Ordering::Relaxed);
    }
}

/// What [`cleanup_gamelist`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GamelistCleanup {
    /// Entries removed: no `<path>`, or not a file of the system.
    pub removed_entries: usize,
    /// Entries added for files the gamelist did not list.
    pub added_entries: usize,
    /// Missing media references replaced by a file found by its name.
    pub relinked_media: usize,
    /// Media references removed (file missing, none found by its name).
    pub removed_media: usize,
    /// Media files deleted (referenced by no game).
    pub deleted_files: usize,
    /// Whether the gamelist was rewritten.
    pub gamelist_written: bool,
}

/// The keys whose values are media paths (Batocera's `MD_PATH` keys), in
/// the order they are written.
fn media_keys() -> impl Iterator<Item = &'static str> {
    get_mdd_by_type(GameMetadata)
        .iter()
        .chain(get_extended_mdd())
        .filter(|d| d.is_media())
        .map(|d| d.key)
}

/// Whether `element` is a media reference: a media key holding text only
/// (one with child elements is not metadata, see `meta_data`).
fn is_media_element(element: &Element) -> bool {
    media_keys().any(|k| k == element.name)
        && !element.children.iter().any(|n| n.as_element().is_some())
}

/// Whether `path` exists now (a `stat`, not the `exists` cache).
fn exists_now(path: &str) -> bool {
    !path.is_empty() && std::fs::metadata(path).is_ok()
}

/// The gamelist `part` of `system` as a round-trip tree, for a tool (`tool`
/// prefixes the log messages); `None` when there is none or it cannot be
/// read. Pending asynchronous writes land first.
fn load_gamelist_for_tool(system: &SystemData, part: Part<'_>, tool: &str) -> Option<Document> {
    wait_for_gamelist_writes();

    let xml_read_path = part.path(system, false);
    if !exists_now(&xml_read_path) {
        return None;
    }

    let mut doc = Document::new();
    let result = doc.load_file(&xml_read_path);
    if !result.ok() {
        log::error!(
            "{tool} : Error parsing XML file \"{xml_read_path}\"!\n\t{}",
            result.description()
        );
        return None;
    }
    if doc.child("gameList").is_none() {
        log::error!("{tool} : Could not find <gameList> node in gamelist \"{xml_read_path}\"!");
        return None;
    }
    Some(doc)
}

/// Writes a gamelist a tool changed: the previous file is kept as
/// `gamelist.xml.old` (Batocera), then replaced atomically. The recovery
/// entries are cleared like after any save, and the files still changed
/// in memory are journaled again (their changes are not in this file).
fn save_tool_gamelist(system: &SystemData, part: Part<'_>, doc: &Document) -> bool {
    #[cfg(test)]
    if FAIL_TOOL_WRITES.with(std::cell::Cell::get) {
        return false;
    }
    //make sure the folders leading up to this path exist (or the write will fail)
    let xml_write_path = part.path(system, true);
    file_system_util::create_directory(&file_system_util::get_parent(&xml_write_path));

    let old_xml = xml_write_path.clone() + ".old";
    if let Err(e) = std::fs::copy(&xml_write_path, &old_xml)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("Could not copy \"{xml_write_path}\" to \"{old_xml}\": {e}");
    }

    let xml_content = doc.save();
    if file_system_util::write_file_atomic(&xml_write_path, xml_content.as_bytes()).is_err() {
        log::error!(
            "Error saving gamelist.xml to \"{xml_write_path}\" (for system {})!",
            system.get_name()
        );
        return false;
    }
    crate::app::library_index::touched(system.get_name());
    // (the recovery entries are ES's gamelist's)
    if part != Part::Main {
        return true;
    }
    gamelist_saved(system.get_name(), Some(xml_content.len()));

    if settings::get_string("SaveGamelistsMode") == "on exit"
        && let Some(root) = system.root_folder_opt()
    {
        for file in root.get_files_recursive(FileType::Game.mask() | FileType::Folder.mask(), false)
        {
            if file.metadata.borrow().was_changed() {
                save_to_gamelist_recovery(&file);
            }
        }
    }
    true
}

/// What [`move_entry`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MovedEntry {
    /// The entry of the old path is now the new path's.
    Moved,
    /// The gamelist already had an entry for the new path (a folder left
    /// by an interrupted unpack, or a copy unpacked by hand): one entry is
    /// left, the old one removed.
    Merged,
    /// No entry of either path (nothing written).
    None,
    /// The gamelist could not be written.
    Failed,
}

/// MiSTerStation (a disc archive unpacked in place, `mister::unpack`):
/// in the gamelist holding `old_path`, the entries of `old_path` and of
/// `new_path` become one entry of `new_path` written from `metadata` (the
/// merged metadata the caller gives the game in memory, so that the file
/// and the memory hold the same; `display_name` is its default name), the
/// elements `metadata` does not hold kept from the new path's entry, then
/// from the old one's, but `dropped` (the archive's hashes). The gamelist
/// is rewritten like a tool's (the previous one kept as
/// `gamelist.xml.old`), whatever `SaveGamelistsMode` says: the file moved,
/// so must its entry.
pub(crate) fn move_entry(
    system: &SystemData,
    old_path: &str,
    new_path: &str,
    metadata: &crate::app::meta_data::MetaDataList,
    display_name: &str,
    dropped: &[&str],
) -> MovedEntry {
    let env = system.get_system_env_data();
    let Some(part) = Part::all(system)
        .find(|p| !env.has_several_roots() || env.root_of(old_path) == p.root(system))
    else {
        return MovedEntry::None;
    };
    let Some(mut doc) = load_gamelist_for_tool(system, part, "MoveEntry") else {
        return MovedEntry::None;
    };
    let relative_to = part.root(system);
    let root = doc.child_mut("gameList").expect("checked when loaded");
    let find = |root: &Element, path: &str| {
        root.children.iter().position(|n| {
            n.as_element().is_some_and(|e| {
                e.name == "game"
                    && e.child("path").is_some_and(|p| {
                        file_system_util::resolve_relative_path(p.text(), relative_to, false, true)
                            == path
                    })
            })
        })
    };
    let old_at = find(root, old_path);
    let new_at = find(root, new_path);
    if old_at.is_none() && new_at.is_none() {
        return MovedEntry::None;
    }
    let mut take = |at: Option<usize>| -> Option<Element> {
        match root.children.remove(at?) {
            Node::Element(e) => Some(e),
            _ => unreachable!("found as an element"),
        }
    };
    // the one entry takes the earlier one's place
    let at = old_at.into_iter().chain(new_at).min().expect("one of them");
    // the later one first, so the earlier index holds
    let (old, new) = match (old_at, new_at) {
        (Some(o), Some(n)) if o > n => {
            let old = take(Some(o));
            (old, take(Some(n)))
        }
        (o, n) => {
            let new = take(n);
            let o = o.map(|o| if n.is_some_and(|n| n < o) { o - 1 } else { o });
            (take(o), new)
        }
    };
    let keep = |e: &Element| e.name != "path" && !dropped.contains(&e.name.as_str());
    // what the metadata does not hold: the new entry's, then the old one's
    let mut base = new.unwrap_or_else(|| Element::new("game"));
    if let Some(old) = old {
        for child in old.children {
            if let Some(e) = child.as_element()
                && keep(e)
                && base.child(&e.name).is_none()
            {
                base.children.push(child);
            }
        }
        for attr in old.attributes {
            if base.attribute(&attr.name).is_none() {
                base.attributes.push(attr);
            }
        }
    }
    base.children
        .retain(|n| n.as_element().is_none_or(|e| e.name == "path" || keep(e)));
    let merged = new_at.is_some() && old_at.is_some();
    let entry_root = env.root_of(new_path);
    if let Some(entry) = file_data_element(
        metadata,
        new_path,
        display_name,
        "game",
        entry_root,
        Some(base),
    ) {
        root.children.insert(at, Node::Element(entry));
    }
    let moved = if merged {
        MovedEntry::Merged
    } else {
        MovedEntry::Moved
    };
    log::info!("MoveEntry : {old_path} is now {new_path} ({moved:?})");
    if save_tool_gamelist(system, part, &doc) {
        moved
    } else {
        MovedEntry::Failed
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: the tools' gamelist writes fail (a full or read-only card).
    pub(crate) static FAIL_TOOL_WRITES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Saves a change made to many games at once: right away (one gamelist
/// write instead of a recovery entry per game), unless the gamelists are
/// never saved.
fn save_bulk_change(system: &SystemData) {
    if settings::get_string("SaveGamelistsMode") != "never" {
        update_gamelist(system);
    }
}

/// Batocera's `packGamelist(system)`: removes from `system`'s gamelist the
/// entries whose file is gone, and the media references whose file is
/// gone, keeping the previous file as `gamelist.xml.old`. `true` if the
/// gamelist was rewritten (an unchanged gamelist is not written).
///
/// An entry is kept when ES would load it: its `<path>` (resolved like
/// `parseGamelist` does) is in the system's folder and exists. Elements
/// other than `<game>` and `<folder>` are kept.
///
/// Cost: one `stat` per entry and per media reference, one gamelist read,
/// and one write when something was removed.
///
/// Deviations from Batocera: Batocera lists the whole ROM folder and
/// removes every root element without a `<path>` (a scraper's
/// `<provider>` included), and clears the recovery entries even when
/// nothing changed.
///
/// Game drives: each storage's gamelist is packed; an entry is kept when
/// its file is in one of the system's folders.
pub fn pack_gamelist(system: &SystemData) -> bool {
    if !system.is_game_system() || system.is_collection() {
        return false;
    }
    let mut written = false;
    for part in Part::all(system) {
        written |= pack_part(system, part);
    }
    written
}

/// [`pack_gamelist`] of the gamelist `part`.
fn pack_part(system: &SystemData, part: Part<'_>) -> bool {
    let Some(mut doc) = load_gamelist_for_tool(system, part, "PackGamelist") else {
        return false;
    };
    let relative_to = part.root(system);
    let roots = system.get_system_env_data().storage_roots();
    let mister = system.get_system_env_data().mister.is_some();
    let root = doc.child_mut("gameList").expect("checked when loaded");

    let mut dirty = false;
    root.children.retain_mut(|node| {
        let Some(entry) = node.as_element_mut() else {
            return true;
        };
        if entry.name != "game" && entry.name != "folder" {
            return true;
        }

        // the game itself
        let path = entry
            .child("path")
            .map(|p| file_system_util::resolve_relative_path(p.text(), relative_to, false, true));
        let loadable = path.as_deref().is_some_and(|path| {
            roots.iter().any(|folder| {
                let (relative, contains) = file_system_util::remove_common_path(path, folder, true);
                contains && !relative.is_empty()
            }) && (exists_now(path) || (mister && zip_member_exists(path)))
        });
        if !loadable {
            log::info!(
                "PackGamelist : Remove {} from system {}",
                path.as_deref().unwrap_or("<no path>"),
                system.get_name()
            );
            dirty = true;
            return false;
        }

        // its media
        let before = entry.children.len();
        entry.children.retain(|n| match n.as_element() {
            Some(e) if is_media_element(e) => exists_now(&file_system_util::resolve_relative_path(
                e.text(),
                relative_to,
                true,
                true,
            )),
            _ => true,
        });
        dirty |= entry.children.len() != before;
        true
    });

    if !dirty {
        return false;
    }
    save_tool_gamelist(system, part, &doc)
}

/// MiSTerStation: whether `path` is the game of a zip that exists
/// (`<archive>.zip/<member>`, SHOW MULTI-GAME ZIPS AS FOLDERS), which no
/// `stat` finds: its entry is not packed away (the member is not looked
/// for: the scan decides what is listed).
fn zip_member_exists(path: &str) -> bool {
    crate::app::mister::zip_library::split_member(path).is_some_and(|(zip, _)| exists_now(zip))
}

/// The media folders of a system's folder, listed on first use, for
/// [`find_media_by_name`].
#[derive(Default)]
struct MediaFolders(HashMap<&'static str, HashSet<String>>);

impl MediaFolders {
    /// Whether `<start>/<folder>/<name>` exists.
    fn contains(&mut self, start: &str, folder: &'static str, name: &str) -> bool {
        self.0
            .entry(folder)
            .or_insert_with(|| {
                std::fs::read_dir(format!("{start}/{folder}"))
                    .map(|dir| {
                        dir.flatten()
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .contains(name)
    }
}

/// The media file of `key` for the game named `stem` (its file name
/// without extension), found by the names Batocera's scraper and Skraper
/// give them in the system's folder: `images/<stem>-<suffix>.jpg` or
/// `.png` (`<stem>.jpg` or `.png` too for `image`), `videos/<stem>-video.mp4`
/// or `<stem>.mp4`, `manuals/<stem>-manual.pdf`, `<stem>.pdf` or
/// `<stem>.cbz` (`magazines/` likewise). `bezel` and `mix` have none.
fn find_media_by_name(
    key: &str,
    stem: &str,
    start: &str,
    folders: &mut MediaFolders,
) -> Option<String> {
    let (folder, candidates): (&'static str, Vec<String>) = match key {
        "video" => (
            "videos",
            vec![format!("{stem}-video.mp4"), format!("{stem}.mp4")],
        ),
        "manual" | "magazine" => (
            if key == "manual" {
                "manuals"
            } else {
                "magazines"
            },
            vec![
                format!("{stem}-{key}.pdf"),
                format!("{stem}.pdf"),
                format!("{stem}.cbz"),
            ],
        ),
        _ => {
            let suffix = match key {
                "image" => "image",
                "thumbnail" => "thumb",
                "marquee" => "marquee",
                "fanart" => "fanart",
                "boxback" => "boxback",
                "boxart" => "box",
                "wheel" => "wheel",
                "titleshot" => "titleshot",
                "map" => "map",
                "cartridge" => "cartridge",
                _ => return None,
            };
            let mut names = vec![
                format!("{stem}-{suffix}.jpg"),
                format!("{stem}-{suffix}.png"),
            ];
            if key == "image" {
                names.extend([format!("{stem}.jpg"), format!("{stem}.png")]);
            }
            ("images", names)
        }
    };
    candidates
        .into_iter()
        .find(|name| folders.contains(start, folder, name))
        .map(|name| format!("{start}/{folder}/{name}"))
}

/// Sets `key` of `file`'s metadata to `value` (a media path, `""` to
/// clear it) when it still holds `old` (the gamelist's value: a change not
/// saved yet wins), without marking it changed (the gamelist has it).
fn sync_media(file: &FileData, key: &str, old: &str, value: &str) {
    let mut md = file.metadata.borrow_mut();
    if md.get_opt(key).unwrap_or("") != old {
        return;
    }
    let was_changed = md.was_changed();
    md.set(key, value);
    if !was_changed {
        md.reset_changed_flag();
    }
}

/// The media paths `file`'s metadata references.
fn media_of(file: &FileData, out: &mut HashSet<String>) {
    let md = file.metadata.borrow();
    for key in media_keys() {
        if let Some(path) = md.get_opt(key).filter(|p| !p.is_empty()) {
            out.insert(path.to_owned());
        }
    }
}

/// The files `cleanup_gamelist` may delete in the tree of `start`: those
/// of a folder named `images`, `videos`, `manuals`, `downloaded_images` or
/// `downloaded_videos` (any case) that is in `start` or in a folder named
/// `media`, except `.txt`, `.xml` and `.old` files. Symlinked folders are
/// not followed (nothing is deleted through a link).
fn deletable_media(start: &str) -> Vec<String> {
    fn walk(dir: &str, start: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let media_folder = {
            let name = file_system_util::get_file_name(dir).to_lowercase();
            let parent = file_system_util::get_parent(dir);
            matches!(
                name.as_str(),
                "images" | "videos" | "manuals" | "downloaded_images" | "downloaded_videos"
            ) && (parent == start || file_system_util::get_file_name(&parent) == "media")
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let path = format!("{dir}/{}", entry.file_name().to_string_lossy());
            if file_type.is_dir() {
                walk(&path, start, out);
            } else if media_folder && !file_type.is_symlink() {
                let ext = file_system_util::get_extension(&path).to_lowercase();
                if ext != ".txt" && ext != ".xml" && ext != ".old" {
                    out.push(path);
                }
            }
        }
    }

    let mut out = Vec::new();
    walk(start, start, &mut out);
    out.sort_unstable();
    out
}

/// Whether the folders `a` and `b` are the same or one contains the other.
fn overlapping_folders(a: &str, b: &str) -> bool {
    let within = |p: &str, f: &str| p == f || p.strip_prefix(f).is_some_and(|r| r.starts_with('/'));
    within(a, b) || within(b, a)
}

/// Batocera's `cleanupGamelist(system)` (CLEAN GAMELISTS & REMOVE UNUSED
/// MEDIA), for a loaded system with a gamelist:
///
/// * removes the entries without `<path>` and those of files the system
///   did not load;
/// * replaces each missing media reference with the file found by its
///   name (see [`find_media_by_name`]), else removes it;
/// * adds the entries of the loaded files the gamelist does not list
///   (when they hold more than their default name);
/// * **deletes** the media files no game references (see
///   [`deletable_media`]);
/// * writes the gamelist if it changed, keeping `gamelist.xml.old`.
///
/// The metadata in memory follows the media references changed (unless a
/// change not saved yet is there), so a later save keeps them.
///
/// Cost: one gamelist read, a `stat` per media reference, one listing of
/// each media folder in the system's folder, one walk of the folder (one
/// `readdir` per folder; files are not `stat`ed), a `realpath` per folder
/// and per unreferenced media file, and the removals; one write if the
/// gamelist changed. Memory: the paths of the system's files and media
/// for the duration of the call.
///
/// Deviations from Batocera (its bugs fixed): a media reference is
/// replaced in place (Batocera appends a second element, and the broken
/// first one stays the one read); media are looked up by the file's name
/// (Batocera uses the display name, an arcade game's full title, while
/// the scrapers name media after the file); the media referenced by the
/// metadata in memory (changes not saved yet) and by the other systems
/// sharing the folder are not deleted, nor the entries of a gamelist
/// shared with another system that are its games; root elements other than
/// `<game>` and `<folder>` are kept; the recovery entries are cleared only
/// when the gamelist is written.
///
/// Game drives: each storage's gamelist is cleaned for the games of its
/// folder (and its media folders), the results added up.
pub fn cleanup_gamelist(system: &SystemDataRef) -> GamelistCleanup {
    let mut result = GamelistCleanup::default();
    if !system.is_game_system() || system.is_collection() {
        return result;
    }
    let Some(root_folder) = system.root_folder_opt() else {
        log::error!(
            "CleanupGamelist : Found no root folder for system \"{}\"!",
            system.get_name()
        );
        return result;
    };
    let all_files =
        root_folder.get_files_recursive(FileType::Game.mask() | FileType::Folder.mask(), false);
    for part in Part::all(system) {
        let files: Vec<FileDataRef> = all_files
            .iter()
            .filter(|f| part.holds(system, f))
            .cloned()
            .collect();
        let r = cleanup_part(system, part, &files, &all_files);
        result.removed_entries += r.removed_entries;
        result.added_entries += r.added_entries;
        result.relinked_media += r.relinked_media;
        result.removed_media += r.removed_media;
        result.deleted_files += r.deleted_files;
        result.gamelist_written |= r.gamelist_written;
    }
    result
}

/// [`cleanup_gamelist`] of the gamelist `part`, whose games and folders
/// are `files` (`all_files`: the system's).
fn cleanup_part(
    system: &SystemDataRef,
    part: Part<'_>,
    files: &[FileDataRef],
    all_files: &[FileDataRef],
) -> GamelistCleanup {
    let mut result = GamelistCleanup::default();
    let Some(mut doc) = load_gamelist_for_tool(system, part, "CleanupGamelist") else {
        return result;
    };
    let start = part.root(system);
    let root = doc.child_mut("gameList").expect("checked when loaded");

    let file_map: HashMap<&str, &FileDataRef> = files.iter().map(|f| (f.get_path(), f)).collect();
    // by canonical path, built on the first entry not found by its path
    let mut canonical_map: Option<HashMap<PathBuf, &FileDataRef>> = None;
    let mut find_file = |path: &str| -> Option<&FileDataRef> {
        if let Some(file) = file_map.get(path) {
            return Some(*file);
        }
        let canonical = std::fs::canonicalize(path).ok()?;
        canonical_map
            .get_or_insert_with(|| {
                files
                    .iter()
                    .filter_map(|f| std::fs::canonicalize(f.get_path()).ok().map(|c| (c, f)))
                    .collect()
            })
            .get(&canonical)
            .copied()
    };

    // the other game systems in, above or below this folder: their media
    // are not deleted, and those in this very folder share its gamelist
    let others: Vec<SystemDataRef> = system_vector()
        .into_iter()
        .filter(|other| {
            !Rc::ptr_eq(other, system)
                && other.is_game_system()
                && !other.is_collection()
                && other.root_folder_opt().is_some()
                && overlapping_folders(other.get_start_path(), start)
        })
        .collect();
    let shared_gamelist = part.path(system, false) == format!("{start}/gamelist.xml");
    let others_files: HashSet<String> = others
        .iter()
        .filter(|other| shared_gamelist && other.get_start_path() == start)
        .flat_map(|other| {
            other
                .get_root_folder()
                .get_files_recursive(FileType::Game.mask() | FileType::Folder.mask(), false)
        })
        .map(|f| f.get_path().to_owned())
        .collect();

    let mister = system.get_system_env_data().mister.is_some();
    let lone_zips: std::cell::OnceCell<HashMap<String, FileDataRef>> = std::cell::OnceCell::new();
    let mut known_entries: HashSet<String> = HashSet::new();
    let mut known_media: HashSet<String> = HashSet::new();
    let mut folders = MediaFolders::default();
    let mut dirty = false;

    let mut index = 0;
    while index < root.children.len() {
        let Some(entry) = root.children[index]
            .as_element_mut()
            .filter(|e| e.name == "game" || e.name == "folder")
        else {
            index += 1;
            continue;
        };

        let path = entry
            .child("path")
            .map(|p| file_system_util::resolve_relative_path(p.text(), start, false, true));
        let Some(file) = path.as_deref().and_then(&mut find_file) else {
            if path.as_deref().is_some_and(|p| others_files.contains(p)) {
                index += 1; // another system's game
                continue;
            }
            // MiSTerStation (SHOW MULTI-GAME ZIPS AS FOLDERS): the entry of
            // a zip listed as its one game, or of a game of a zip listed
            // whole, is kept for when the setting changes again
            if mister
                && path.as_deref().is_some_and(|p| {
                    lone_zips
                        .get_or_init(|| system.lone_zip_members())
                        .contains_key(p)
                        || crate::app::mister::zip_library::split_member(p)
                            .is_some_and(|(zip, _)| file_map.contains_key(zip))
                })
            {
                index += 1;
                continue;
            }
            log::info!(
                "CleanupGamelist : Remove {} from system {}",
                path.as_deref().unwrap_or("<no path>"),
                system.get_name()
            );
            root.remove_child(index);
            result.removed_entries += 1;
            dirty = true;
            continue;
        };
        known_entries.insert(file.get_path().to_owned());
        let stem = file_system_util::get_stem(file.get_path());

        for key in media_keys() {
            let element = entry
                .children
                .iter()
                .position(|n| n.as_element().is_some_and(|e| e.name == key));
            let old = element.map_or(String::new(), |i| {
                let text = entry.children[i].as_element().expect("an element").text();
                if text.is_empty() {
                    String::new()
                } else {
                    file_system_util::resolve_relative_path(text, start, true, true)
                }
            });
            if element.is_some_and(|i| {
                !is_media_element(entry.children[i].as_element().expect("an element"))
            }) {
                continue; // not metadata: kept as is
            }
            if exists_now(&old) {
                known_media.insert(old);
                continue;
            }

            if let Some(found) = find_media_by_name(key, &stem, start, &mut folders) {
                let relative = file_system_util::create_relative_path(&found, start, true, true);
                match element {
                    Some(i) => {
                        let e = entry.children[i].as_element_mut().expect("an element");
                        e.children.clear();
                        e.set_text(relative);
                    }
                    None => {
                        entry.append_child(key).set_text(relative);
                    }
                }
                log::info!(
                    "CleanupGamelist : Add resolved {key} path {found} to game {} in system {}",
                    file.get_path(),
                    system.get_name()
                );
                sync_media(file, key, &old, &found);
                known_media.insert(found);
                result.relinked_media += 1;
                dirty = true;
            } else if let Some(i) = element {
                log::info!(
                    "CleanupGamelist : Remove {key} path to game {} in system {}",
                    file.get_path(),
                    system.get_name()
                );
                entry.remove_child(i);
                sync_media(file, key, &old, "");
                result.removed_media += 1;
                dirty = true;
            }
        }
        index += 1;
    }

    // the files the gamelist does not list
    let mut missing: Vec<&FileDataRef> = files
        .iter()
        .filter(|f| !known_entries.contains(f.get_path()))
        .collect();
    missing.sort_by(|a, b| a.get_path().cmp(b.get_path()));
    for file in missing {
        // their media found by name too (else they would be deleted below)
        let stem = file_system_util::get_stem(file.get_path());
        for key in media_keys() {
            let current = file.metadata.borrow().get_opt(key).unwrap_or("").to_owned();
            if exists_now(&current) {
                continue;
            }
            if let Some(found) = find_media_by_name(key, &stem, start, &mut folders) {
                sync_media(file, key, &current, &found);
                result.relinked_media += 1;
            }
        }

        let tag = if file.get_type() == FileType::Game {
            "game"
        } else {
            "folder"
        };
        let before = root.children.len();
        add_file_data_node(root, file, tag, system, None);
        if root.children.len() != before {
            log::info!(
                "CleanupGamelist : Add {} to system {}",
                file.get_path(),
                system.get_name()
            );
            result.added_entries += 1;
            dirty = true;
        }
    }

    // the media no game references: those of the gamelist, of the
    // metadata in memory, and of the other systems sharing the folder
    for file in all_files {
        media_of(file, &mut known_media);
    }
    for other in &others {
        for file in other
            .get_root_folder()
            .get_files_recursive(FileType::Game.mask() | FileType::Folder.mask(), false)
        {
            media_of(&file, &mut known_media);
        }
    }
    let mut known_canonical: Option<HashSet<PathBuf>> = None;
    for media in deletable_media(start) {
        if known_media.contains(&media) {
            continue;
        }
        // referenced through another path (a symlink)?
        if let Ok(canonical) = std::fs::canonicalize(&media)
            && known_canonical
                .get_or_insert_with(|| {
                    known_media
                        .iter()
                        .filter_map(|m| std::fs::canonicalize(m).ok())
                        .collect()
                })
                .contains(&canonical)
        {
            continue;
        }
        log::info!(
            "CleanupGamelist : Remove unknown file {media} to system {}",
            system.get_name()
        );
        match std::fs::remove_file(&media) {
            Ok(()) => result.deleted_files += 1,
            Err(e) => log::warn!("CleanupGamelist : Could not remove \"{media}\": {e}"),
        }
    }

    if dirty {
        result.gamelist_written = save_tool_gamelist(system, part, &doc);
    }
    result
}

/// The default value of `key` in `md`.
fn default_value(md: &MetaDataList, key: &str) -> &'static str {
    md.get_mdd()
        .iter()
        .chain(md.get_sparse_mdd().iter().copied())
        .find(|d| d.key == key)
        .map_or("", |d| d.default_value.as_str())
}

/// Batocera's `resetGamelistUsageData(system)` (RESET GAMELISTS USAGE
/// DATA): sets the play time, play count and last played date of every
/// game of `system` back to their defaults, then saves the gamelist (see
/// [`save_bulk_change`]). Returns the number of games changed; only those
/// are marked changed (Batocera rewrites every entry).
///
/// Cost: one pass over the games in memory, one gamelist write if any
/// game had statistics.
pub fn reset_gamelist_usage_data(system: &SystemData) -> usize {
    if !system.is_game_system() || system.is_collection() {
        return 0;
    }
    let Some(root_folder) = system.root_folder_opt() else {
        log::error!(
            "resetGamelistUsageData : Found no root folder for system \"{}\"!",
            system.get_name()
        );
        return 0;
    };

    let mut changed = 0;
    for game in root_folder.get_files_recursive(FileType::Game.mask(), false) {
        let mut md = game.metadata.borrow_mut();
        let mut reset = false;
        for key in ["gametime", "playcount", "lastplayed"] {
            let default = default_value(&md, key);
            if md.get(key) != default {
                md.set(key, default);
                reset = true;
            }
        }
        changed += usize::from(reset);
    }

    if changed > 0 {
        save_bulk_change(system);
    }
    changed
}

/// REDETECT ALL GAMES' LANG/REGION, for `system`: runs `detect` (the
/// detection from the file name, overwriting, `FileData`'s) on each of
/// its games and saves the gamelist when a language or region changed
/// (see [`save_bulk_change`]). Returns the number of games changed; a
/// game whose values did not change is not marked changed.
///
/// Cost: one pass over the games in memory plus `detect`'s, one gamelist
/// write if anything changed.
pub fn redetect_languages_and_regions(
    system: &SystemData,
    mut detect: impl FnMut(&FileDataRef),
) -> usize {
    if !system.is_game_system() || system.is_collection() {
        return 0;
    }
    let Some(root_folder) = system.root_folder_opt() else {
        return 0;
    };

    let snapshot = |game: &FileData| {
        let md = game.metadata.borrow();
        (md.get("lang").to_owned(), md.get("region").to_owned())
    };
    let mut changed = 0;
    for game in root_folder.get_files_recursive(FileType::Game.mask(), false) {
        let before = snapshot(&game);
        let was_changed = game.metadata.borrow().was_changed();
        detect(&game);
        if snapshot(&game) != before {
            changed += 1;
        } else if !was_changed {
            game.metadata.borrow_mut().reset_changed_flag();
        }
    }

    if changed > 0 {
        save_bulk_change(system);
    }
    changed
}

/// The pending writes, whatever a panicking writer left.
fn lock_pending_writes() -> std::sync::MutexGuard<'static, Vec<(String, JoinHandle<()>)>> {
    GAMELIST_PENDING_WRITES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Takes the pending write of `path` out of the list (there is at most
/// one: each write of a path waits for the previous one).
fn take_pending_write(path: &str) -> Option<JoinHandle<()>> {
    let mut pending = lock_pending_writes();
    let i = pending.iter().position(|(p, _)| p == path)?;
    Some(pending.swap_remove(i).1)
}

/// Blocks until the pending async writes of `system`'s gamelist have
/// completed: those of either path `SystemData::get_gamelist_path` writes
/// to (next to the games, or in `~/.emulationstation/gamelists`), and
/// those of its other storages (game drives). Nothing
/// but a lock when no write is pending.
pub(crate) fn wait_for_system_gamelist_writes(system: &SystemData) {
    let mine: Vec<(String, JoinHandle<()>)> = {
        let mut pending = lock_pending_writes();
        if pending.is_empty() {
            return;
        }
        let next_to_games = system.get_root_folder().get_path().to_owned() + "/gamelist.xml";
        let local =
            crate::core::paths::user_es() + "/gamelists/" + system.get_name() + "/gamelist.xml";
        // game drives: the other storages' gamelists
        let storage_gamelists: Vec<String> = Part::all(system)
            .skip(1)
            .map(|part| part.path(system, true))
            .collect();
        let (mine, others) = std::mem::take(&mut *pending)
            .into_iter()
            .partition(|(path, _)| {
                *path == next_to_games || *path == local || storage_gamelists.contains(path)
            });
        *pending = others;
        mine
    };
    for (_, f) in mine {
        let _ = f.join();
    }
}

/// `waitForGamelistWrites()`: blocks until all pending async gamelist
/// writes have completed. Must be called before process exit to avoid data
/// loss.
///
/// ES's pending `std::future`s also block in their destructors at exit;
/// Rust threads are not joined at exit, so `es_main` calls this again
/// after `SystemData::delete_systems()` (which may queue "on exit"
/// writes).
pub fn wait_for_gamelist_writes() {
    let mut pending = lock_pending_writes();
    for (_, f) in pending.drain(..) {
        let _ = f.join();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::rc::Rc;

    use super::*;
    use crate::app::platform_id;
    use crate::app::system_data::SystemEnvironmentData;
    use crate::core::test_lock::TestLock;

    struct Env {
        _lock: TestLock,
        _dir: tempfile::TempDir,
        home: String,
        roms: String,
    }

    /// A home and a ROM folder with `a.nes`, `b.nes` and `sub/c.nes`, ES's
    /// defaults for the settings read here, and `gamelist` (if any).
    fn setup(gamelist: Option<&str>) -> Env {
        let lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().to_str().unwrap().to_owned();
        let home = format!("{base}/home");
        let roms = format!("{base}/roms");
        fs::create_dir_all(format!("{home}/.emulationstation")).unwrap();
        fs::create_dir_all(format!("{roms}/sub")).unwrap();
        for f in ["a.nes", "b.nes", "sub/c.nes"] {
            fs::write(format!("{roms}/{f}"), "rom").unwrap();
        }
        if let Some(g) = gamelist {
            fs::write(format!("{roms}/gamelist.xml"), g).unwrap();
        }
        file_system_util::set_home_path(&home);
        crate::test_support::set_gamelist_settings();
        settings::set_string("SaveGamelistsMode", "on exit");
        Env {
            _lock: lock,
            _dir: dir,
            home,
            roms,
        }
    }

    impl Env {
        fn system(&self) -> SystemDataRef {
            let env = Rc::new(SystemEnvironmentData {
                start_path: self.roms.clone(),
                search_extensions: vec![".nes".to_owned()],
                launch_command: "emu %ROM%".to_owned(),
                platform_ids: vec![platform_id::get_platform_id("nes")],
                mister: None,
                roots: Vec::new(),
            });
            SystemData::new("nes", "Nintendo", env, "nes", false)
        }

        fn gamelist(&self) -> String {
            fs::read_to_string(format!("{}/gamelist.xml", self.roms)).unwrap()
        }

        fn recovery(&self, rel: &str) -> String {
            format!("{}/.emulationstation/recovery/nes{rel}", self.home)
        }
    }

    fn file(system: &SystemDataRef, rel: &str) -> FileDataRef {
        let path = format!("{}/{rel}", system.get_start_path());
        system
            .get_root_folder()
            .get_files_recursive(FileType::Game.mask() | FileType::Folder.mask(), false)
            .into_iter()
            .find(|f| f.get_path() == path)
            .unwrap()
    }

    /// ES's stage 2 of `updateGamelist`, through a modifiable document
    /// (load, remove, append, save): the reference [`rewrite_gamelist`]
    /// is checked against.
    pub(super) fn rewrite_gamelist_with_document(
        system: &SystemData,
        xml_read_path: &str,
        changed_list: [&[FileDataRef]; 2],
    ) -> Option<(String, usize)> {
        let mut doc = Document::new();
        let relative_to = system.get_start_path();
        if file_system_util::exists(xml_read_path) {
            if !doc.load_file(xml_read_path).ok() || doc.child("gameList").is_none() {
                return None;
            }
        } else {
            doc.append_child("gameList");
        }
        let root = doc.child_mut("gameList").expect("checked above");
        let mut num_updated = 0;
        for i in 0..2 {
            let tag = TAG_LIST[i];
            let changes = changed_list[i];
            if changes.is_empty() {
                continue;
            }
            let changed_paths: HashSet<&str> = changes.iter().map(|c| c.get_path()).collect();
            let mut old_nodes: HashMap<String, Element> = HashMap::new();
            let mut index = 0;
            while index < root.children.len() {
                // (both tags: an ES bug fixed, see rewrite_gamelist)
                let Some(file_node) = root.children[index]
                    .as_element()
                    .filter(|e| TAG_LIST.contains(&e.name.as_str()))
                else {
                    index += 1;
                    continue;
                };
                let Some(path_node) = file_node.child("path") else {
                    index += 1;
                    continue;
                };
                let xmlpath = file_system_util::resolve_relative_path(
                    path_node.text(),
                    relative_to,
                    false,
                    true,
                );
                if changed_paths.contains(xmlpath.as_str()) {
                    if let Node::Element(old) = root.remove_child(index) {
                        match old_nodes.get_mut(&xmlpath) {
                            Some(first) => merge_entry(first, old),
                            None => {
                                old_nodes.insert(xmlpath, old);
                            }
                        }
                    }
                } else {
                    index += 1;
                }
            }
            for cfit in changes {
                let old = old_nodes.remove(cfit.get_path());
                add_file_data_node(root, cfit, tag, system, old);
                num_updated += 1;
            }
        }
        if num_updated == 0 {
            return Some((String::new(), 0));
        }
        Some((doc.save(), num_updated))
    }

    /// The gamelist written straight from the parsed file is the one ES's
    /// document gives, byte for byte: entries kept, removed (duplicates
    /// too), rewritten with what ES does not know, appended games then
    /// folders, other top-level nodes, comments, CDATA, empty texts,
    /// entries without path, `<gameList>` attributes, and no file at all.
    #[test]
    fn gamelist_rewrite_matches_the_document_path() {
        let gamelists = [
            None,
            Some(ES_ONLY.to_owned()),
            Some(
                "<?xml version=\"1.0\"?>\n<!-- head -->\n<other a=\"1\">x</other>\n\
                 <gameList version=\"2\" b='&amp;'>\n\
                 \t<game id=\"5\">\n\t\t<path>./a.nes</path>\n\t\t<name>A &amp; é</name>\n\
                 \t\t<unknown x=\"1\"><deep/></unknown>\n\t\t<desc></desc>\n\t\t<thumb/>\n\t</game>\n\
                 \t<!-- c --><game><name>no path</name></game>\n\
                 \t<game>\n\t\t<path>./b.nes</path>\n\t\t<name><![CDATA[B <1>]]></name>\n\t</game>\n\
                 \tloose text\n\
                 \t<game>\n\t\t<path>a.nes</path>\n\t\t<name>A again</name>\n\t</game>\n\
                 \t<folder>\n\t\t<path>./sub</path>\n\t\t<name>Sub</name>\n\t\t<x>y</x>\n\t</folder>\n\
                 \t<folder><name>no path</name></folder>\n\
                 \t<game>\n\t\t<path>./gone.nes</path>\n\t\t<name>Gone</name>\n\t</game>\n\
                 </gameList>\n<gameList><game><path>./b.nes</path></game></gameList>\n<tail/>"
                    .to_owned(),
            ),
            Some("<gameList/>".to_owned()),
            Some("<gameList>\n\t<game>\n\t\t<path>./sub/c.nes</path>\n\t</game>\n</gameList>".to_owned()),
        ];
        for gamelist in gamelists {
            let env = setup(gamelist.as_deref());
            let system = env.system();
            let path = system.get_gamelist_path(false);
            let a = file(&system, "a.nes");
            let b = file(&system, "b.nes");
            let c = file(&system, "sub/c.nes");
            let sub = file(&system, "sub");
            a.metadata.borrow_mut().set("playcount", "7");
            b.metadata.borrow_mut().set("rating", "0.5");
            c.metadata.borrow_mut().set("name", "C & D");
            sub.metadata.borrow_mut().set("desc", "a folder");
            let games = [a.clone(), b.clone(), c.clone()];
            let folders = [sub.clone()];
            for changes in [
                [&games[..], &folders[..]],
                [&games[..1], &[][..]],
                [&[][..], &folders[..]],
                [&games[1..], &folders[..]],
            ] {
                let fast = rewrite_gamelist(&system, &path, system.get_start_path(), changes);
                let reference = rewrite_gamelist_with_document(&system, &path, changes);
                assert_eq!(fast, reference, "{gamelist:?}");
                assert!(fast.is_some_and(|(_, n)| n > 0));
            }
        }
        // an invalid file: nothing written, like ES
        let env = setup(Some("<gameList><game></gameList>"));
        let system = env.system();
        let path = system.get_gamelist_path(false);
        let a = file(&system, "a.nes");
        assert_eq!(
            rewrite_gamelist(&system, &path, system.get_start_path(), [&[a][..], &[][..]]),
            None
        );
    }

    const ES_ONLY: &str = "<?xml version=\"1.0\"?>\n<gameList>\n\
        \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\t\t<genre>x</genre>\n\t</game>\n\
        \t<game>\n\t\t<path>./b.nes</path>\n\t\t<name>B</name>\n\t\t<playcount>2</playcount>\n\t</game>\n\
        </gameList>\n";

    #[test]
    fn es_only_gamelist_rewritten_as_es_does() {
        let env = setup(Some(ES_ONLY));
        let system = env.system();
        let b = file(&system, "b.nes");
        assert_eq!(b.metadata.borrow().sparse_values().count(), 0);
        b.metadata.borrow_mut().set("playcount", "3");
        update_gamelist(&system);
        assert_eq!(
            env.gamelist(),
            ES_ONLY.replace("<playcount>2", "<playcount>3")
        );
    }

    /// Replaces the gamelist on disk: a later save that rewrites it brings
    /// the entries in memory back.
    fn overwrite_gamelist(env: &Env) {
        fs::write(format!("{}/gamelist.xml", env.roms), ES_ONLY).unwrap();
    }

    #[test]
    fn saves_reset_the_changed_flags() {
        let env = setup(Some(ES_ONLY));
        let system = env.system();
        let b = file(&system, "b.nes");
        b.metadata.borrow_mut().set("playcount", "3");
        update_gamelist(&system);
        let saved = ES_ONLY.replace("<playcount>2", "<playcount>3");
        assert_eq!(env.gamelist(), saved);
        // ES bug fixed: the saved file is not changed any more, the next
        // save writes nothing (ES rewrites the entry at every save)
        assert!(!b.metadata.borrow().was_changed());
        overwrite_gamelist(&env);
        update_gamelist(&system);
        assert_eq!(env.gamelist(), ES_ONLY);
        // a later change is saved
        b.metadata.borrow_mut().set("playcount", "4");
        update_gamelist(&system);
        assert_eq!(
            env.gamelist(),
            ES_ONLY.replace("<playcount>2", "<playcount>4")
        );

        // a failed save keeps the flag: the entry is written next time
        b.metadata.borrow_mut().set("playcount", "5");
        fs::write(format!("{}/gamelist.xml", env.roms), "<broken").unwrap();
        update_gamelist(&system);
        assert!(b.metadata.borrow().was_changed());
        overwrite_gamelist(&env);
        update_gamelist(&system);
        assert_eq!(
            env.gamelist(),
            ES_ONLY.replace("<playcount>2", "<playcount>5")
        );
        assert!(!b.metadata.borrow().was_changed());
    }

    #[test]
    fn asynchronous_saves_reset_the_changed_flags() {
        let env = setup(Some(ES_ONLY));
        settings::set_bool("AsyncFileIO", true);
        let system = env.system();
        let b = file(&system, "b.nes");
        b.metadata.borrow_mut().set("playcount", "3");
        update_gamelist(&system);
        assert!(!b.metadata.borrow().was_changed());
        wait_for_gamelist_writes();
        assert_eq!(
            env.gamelist(),
            ES_ONLY.replace("<playcount>2", "<playcount>3")
        );
        // landed: the next save writes nothing
        overwrite_gamelist(&env);
        update_gamelist(&system);
        wait_for_gamelist_writes();
        assert_eq!(env.gamelist(), ES_ONLY);
        ASYNC_SAVES.with_borrow(|saves| assert!(saves.is_empty()));

        // a write that failed (or has not landed) is made again by the
        // next save
        b.metadata.borrow_mut().set("playcount", "4");
        update_gamelist(&system);
        wait_for_gamelist_writes();
        ASYNC_SAVES.with_borrow(|saves| {
            saves[0].state.store(ASYNC_WRITE_FAILED, Ordering::Release);
        });
        overwrite_gamelist(&env);
        update_gamelist(&system);
        wait_for_gamelist_writes();
        assert_eq!(
            env.gamelist(),
            ES_ONLY.replace("<playcount>2", "<playcount>4")
        );
        settings::set_bool("AsyncFileIO", false);
        ASYNC_SAVES.with_borrow_mut(Vec::clear);
    }

    /// ES bug fixed: a system loaded while its gamelist's asynchronous
    /// write is pending reads the gamelist once the write landed.
    #[test]
    fn a_reload_reads_the_gamelist_after_its_pending_write() {
        let env = setup(Some(ES_ONLY));
        let new = ES_ONLY.replace("<playcount>2", "<playcount>7");
        let path = format!("{}/gamelist.xml", env.roms);
        // a slow write of the gamelist (an "on exit" save on a slow card)
        let writer = {
            let (path, new) = (path.clone(), new.clone());
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(300));
                file_system_util::write_file_atomic(&path, new.as_bytes()).unwrap();
            })
        };
        lock_pending_writes().push((path, writer));

        let system = env.system();

        assert_eq!(
            file(&system, "b.nes").metadata.borrow().get("playcount"),
            "7"
        );
        assert!(lock_pending_writes().is_empty());
    }

    #[test]
    fn extended_keys_read_and_written() {
        let gamelist = "<?xml version=\"1.0\"?>\n<gameList>\n\
            \t<game source=\"ScreenScraper.fr\" id=\"77\">\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\
            \t\t<md5>0123</md5>\n\t\t<other>kept</other>\n\t\t<fanart>./media/fanart/a.png</fanart>\n\
            \t\t<hash>CAFE</hash>\n\t\t<scrap name=\"ScreenScraper\" date=\"20240102T030405\" />\n\t</game>\n\
            \t<folder>\n\t\t<path>./sub</path>\n\t\t<name>Sub</name>\n\t\t<hidden>true</hidden>\n\t</folder>\n\
            </gameList>\n";
        let env = setup(Some(gamelist));
        let system = env.system();
        let a = file(&system, "a.nes");
        {
            let md = a.metadata.borrow();
            assert_eq!(md.get("md5"), "0123");
            assert_eq!(md.get("id"), "77");
            assert_eq!(md.get("crc32"), "CAFE");
            assert_eq!(md.get("fanart"), format!("{}/media/fanart/a.png", env.roms));
            assert!(!md.was_changed());
        }
        let sub = file(&system, "sub");
        assert_eq!(sub.metadata.borrow().get("hidden"), "true");

        // a launch: the entry is rebuilt, nothing is lost
        a.metadata.borrow_mut().set("playcount", "1");
        a.metadata.borrow_mut().set("gametime", "600");
        sub.metadata.borrow_mut().set("desc", "d");
        update_gamelist(&system);
        assert_eq!(
            env.gamelist(),
            "<?xml version=\"1.0\"?>\n<gameList>\n\
             \t<game id=\"77\" source=\"ScreenScraper.fr\">\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\
             \t\t<playcount>1</playcount>\n\t\t<fanart>./media/fanart/a.png</fanart>\n\
             \t\t<crc32>CAFE</crc32>\n\t\t<md5>0123</md5>\n\t\t<gametime>600</gametime>\n\
             \t\t<scrap name=\"ScreenScraper\" date=\"20240102T030405\" />\n\
             \t\t<other>kept</other>\n\t</game>\n\
             \t<folder>\n\t\t<path>./sub</path>\n\t\t<name>Sub</name>\n\t\t<desc>d</desc>\n\
             \t\t<hidden>true</hidden>\n\t</folder>\n\
             </gameList>\n"
        );
    }

    /// A c64 gamelist may list `Sheepoid DX.prg` twice, the play
    /// count in the first entry only (`Leaderboard.crt`: its genre): ES
    /// kept the last entry, Batocera merges the second into the first.
    #[test]
    fn duplicate_entries_are_merged_as_batocera() {
        let gamelist = "<?xml version=\"1.0\"?>\n<gameList>\n\
            \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\t\t<playcount>1</playcount>\n\
            \t\t<lastplayed>20200108T160813</lastplayed>\n\t\t<genre>Sports</genre>\n\
            \t\t<other>first</other>\n\t\t<only>1</only>\n\
            \t\t<scrap name=\"ScreenScraper\" date=\"20240102T030405\" />\n\t</game>\n\
            \t<game>\n\t\t<path>./b.nes</path>\n\t\t<name>B</name>\n\t</game>\n\
            \t<game id=\"9\">\n\t\t<path>./a.nes</path>\n\t\t<name>A Later</name>\n\
            \t\t<image>./media/a.png</image>\n\t\t<genre />\n\t\t<players />\n\
            \t\t<md5>99</md5>\n\t\t<other>second</other>\n\t</game>\n\
            </gameList>\n";
        let env = setup(Some(gamelist));
        let system = env.system();
        let a = file(&system, "a.nes");
        {
            let md = a.metadata.borrow();
            // the second entry's values, the first's where it has none
            assert_eq!(md.get("name"), "A Later");
            assert_eq!(md.get("image"), format!("{}/media/a.png", env.roms));
            assert_eq!(md.get("id"), "9");
            assert_eq!(md.get("md5"), "99");
            assert_eq!(md.get("playcount"), "1");
            assert_eq!(md.get("lastplayed"), "20200108T160813");
            assert_eq!(md.get("genre"), "Sports");
            assert_eq!(md.get("players"), "1");
            assert!(md.get_scrape_date("ScreenScraper").is_some());
            assert!(!md.was_changed());
        }

        // saved as one entry holding both, the other's place kept
        a.metadata.borrow_mut().set("playcount", "2");
        update_gamelist(&system);
        let text = env.gamelist();
        assert_eq!(text.matches("<path>./a.nes</path>").count(), 1);
        assert!(text.starts_with(
            "<?xml version=\"1.0\"?>\n<gameList>\n\
             \t<game>\n\t\t<path>./b.nes</path>\n\t\t<name>B</name>\n\t</game>\n\
             \t<game id=\"9\">\n\t\t<path>./a.nes</path>\n\t\t<name>A Later</name>\n"
        ));
        for line in [
            "<image>./media/a.png</image>",
            "<genre>Sports</genre>",
            "<playcount>2</playcount>",
            "<lastplayed>20200108T160813</lastplayed>",
            "<md5>99</md5>",
            "<scrap name=\"ScreenScraper\" date=\"20240102T030405\" />",
            "<other>second</other>",
            "<only>1</only>",
        ] {
            assert!(text.contains(line), "{line} missing from\n{text}");
        }
        drop((a, system));

        // a value reset to its default stays reset (Batocera keeps the
        // first entry, whose play count came back at the next start)
        let system = env.system();
        let a = file(&system, "a.nes");
        assert_eq!(a.metadata.borrow().get("playcount"), "2");
        a.metadata.borrow_mut().set("playcount", "0");
        update_gamelist(&system);
        drop((a, system));
        let system = env.system();
        assert_eq!(
            file(&system, "a.nes").metadata.borrow().get("playcount"),
            "0"
        );
    }

    /// Q-5: the later entry's elements of one name replace all of the
    /// first's, at their place; a `<scrap>` replaces its scraper's only, so
    /// another program's repeated elements and an unknown scraper's date
    /// are kept.
    #[test]
    fn merged_entries_keep_repeated_elements_and_other_scrapers() {
        fn el(name: &str, attrs: &[(&str, &str)], text: &str) -> Node {
            let mut e = Element::new(name);
            for (k, v) in attrs {
                e.append_attribute(*k, *v);
            }
            if !text.is_empty() {
                e.children.push(Node::Pcdata(text.to_owned()));
            }
            Node::Element(e)
        }
        let mut old = Element::new("game");
        old.children = vec![
            el("x", &[], "1"),
            el("y", &[], "y"),
            el("x", &[], "2"),
            el("scrap", &[("name", "Foo"), ("date", "1")], ""),
            el("scrap", &[("name", "ScreenScraper"), ("date", "2")], ""),
            el("w", &[], "w1"),
        ];
        let mut later = Element::new("game");
        later.children = vec![
            el("x", &[], "3"),
            el("scrap", &[("name", "ScreenScraper"), ("date", "4")], ""),
            el("w", &[], "w2"),
            el("w", &[], "w3"),
            Node::Pcdata("\n".to_owned()),
            el("z", &[], "z"),
        ];
        merge_entry(&mut old, later);
        assert_eq!(
            old.children,
            [
                el("x", &[], "3"),
                el("y", &[], "y"),
                el("scrap", &[("name", "Foo"), ("date", "1")], ""),
                el("scrap", &[("name", "ScreenScraper"), ("date", "4")], ""),
                el("w", &[], "w2"),
                el("w", &[], "w3"),
                el("z", &[], "z"),
            ]
        );
    }

    /// A merged entry has Batocera's values: an empty element (`<k />` or
    /// `<k></k>`) of a key whose Batocera default is empty is not set by
    /// any entry, a value at ES's default but not Batocera's is set by the
    /// later entry, and an empty name gives the file's display name.
    #[test]
    fn duplicate_entries_merge_empty_elements_as_batocera() {
        for batocera in [false, true] {
            let gamelist = "<?xml version=\"1.0\"?>\n<gameList>\n\
                \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\
                \t\t<publisher />\n\t\t<developer></developer>\n\t\t<genre>Sports</genre>\n\
                \t\t<players>2</players>\n\t\t<rating>0.5</rating>\n\
                \t\t<playcount></playcount>\n\t\t<releasedate>19850913T000000</releasedate>\n\
                \t</game>\n\
                \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name></name>\n\t\t<genre />\n\
                \t\t<players>1</players>\n\t\t<rating>0</rating>\n\
                \t\t<releasedate>not-a-date-time</releasedate>\n\t</game>\n\
                \t<game>\n\t\t<path>./b.nes</path>\n\t\t<name>B</name>\n\
                \t\t<publisher></publisher>\n\t</game>\n\
                \t<game>\n\t\t<path>./b.nes</path>\n\t\t<desc>d</desc>\n\t</game>\n\
                </gameList>\n";
            let env = setup(Some(gamelist));
            crate::core::installation::set_batocera_for_test(batocera);
            let system = env.system();
            let a = file(&system, "a.nes");
            let md = a.metadata.borrow();
            // Batocera never sets a value at its default: not the default
            // "unknown" set explicitly empty
            for key in ["publisher", "developer"] {
                assert_eq!(md.get(key), "unknown", "{key} (batocera {batocera})");
            }
            // `<genre />`, `<releasedate>not-a-date-time</releasedate>`:
            // the first entry's
            assert_eq!(md.get("genre"), "Sports");
            assert_eq!(md.get("releasedate"), "19850913T000000");
            // values at ES's default, not at Batocera's: set
            assert_eq!(md.get("players"), "1");
            assert_eq!(md.get("rating"), "0");
            // an empty play count is a value for Batocera (its default is 0)
            assert_eq!(md.get("playcount"), "");
            // an empty name: the display name, not the first entry's
            assert_eq!(md.get("name"), "a");
            assert!(!md.was_changed());
            drop(md);
            let b = file(&system, "b.nes");
            let md = b.metadata.borrow();
            assert_eq!(md.get("name"), "B");
            assert_eq!(md.get("publisher"), "unknown");
            assert_eq!(md.get("desc"), "d");
            drop(md);

            // rewritten as Batocera's values: the values at ES's default
            // left out, outside a Batocera installation
            a.metadata.borrow_mut().set("playcount", "3");
            update_gamelist(&system);
            let text = env.gamelist();
            assert_eq!(text.matches("<path>./a.nes</path>").count(), 1);
            // (the entries of `b.nes`, unchanged, are kept as they are)
            let (_, text) = text.split_once("<path>./a.nes</path>").unwrap();
            assert!(!text.contains("<publisher"), "{text}");
            assert!(!text.contains("<developer"), "{text}");
            assert_eq!(text.contains("<players>1</players>"), batocera, "{text}");
            assert_eq!(text.contains("<rating>0</rating>"), batocera, "{text}");
            assert!(text.contains("<name>a</name>"), "{text}");
            assert!(text.contains("<genre>Sports</genre>"), "{text}");
        }
    }

    /// ES removed only the entries of the changed file's tag: a game
    /// listed as a `<folder>` kept that entry, loaded after the new
    /// `<game>` entry at the next start, and the change was lost.
    #[test]
    fn rewrite_removes_the_entries_of_both_tags() {
        let gamelist = "<?xml version=\"1.0\"?>\n<gameList>\n\
            \t<folder>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\t\t<playcount>1</playcount>\n\
            \t\t<md5>abc</md5>\n\t</folder>\n\
            \t<folder>\n\t\t<name>no path</name>\n\t</folder>\n\
            </gameList>\n";
        let env = setup(Some(gamelist));
        let system = env.system();
        let a = file(&system, "a.nes");
        assert_eq!(a.metadata.borrow().get("playcount"), "1");
        a.metadata.borrow_mut().set("playcount", "0");
        update_gamelist(&system);
        drop((a, system));
        assert_eq!(
            env.gamelist(),
            "<?xml version=\"1.0\"?>\n<gameList>\n\
             \t<folder>\n\t\t<name>no path</name>\n\t</folder>\n\
             \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\t\t<md5>abc</md5>\n\t</game>\n\
             </gameList>\n"
        );
        let system = env.system();
        assert_eq!(
            file(&system, "a.nes").metadata.borrow().get("playcount"),
            "0"
        );
    }

    /// A file the tree does not hold (a game inside a game folder) is
    /// dropped after its entry: the next file made gets its address, and
    /// was taken for a second entry of it (its empty developer lost).
    #[test]
    fn entry_after_a_dropped_file_is_not_a_duplicate() {
        let gamelist = "<?xml version=\"1.0\"?>\n<gameList>\n\
            \t<game>\n\t\t<path>./g.nes/x.nes</path>\n\t\t<developer>D</developer>\n\t</game>\n\
            \t<game>\n\t\t<path>./.d.nes</path>\n\t\t<developer></developer>\n\t</game>\n\
            </gameList>\n";
        let env = setup(Some(gamelist));
        fs::create_dir(format!("{}/g.nes", env.roms)).unwrap();
        fs::write(format!("{}/g.nes/x.nes", env.roms), "rom").unwrap();
        fs::write(format!("{}/.d.nes", env.roms), "rom").unwrap();
        let system = env.system();
        let d = file(&system, ".d.nes");
        let md = d.metadata.borrow();
        assert_eq!(md.get("developer"), "");
        assert_eq!(md.get("name"), ".d");
    }

    #[test]
    fn entry_with_only_an_id_is_kept() {
        let env = setup(None);
        let system = env.system();
        let a = file(&system, "a.nes");
        a.metadata.borrow_mut().set("id", "5");
        update_gamelist(&system);
        assert!(
            fs::read_to_string(system.get_gamelist_path(true))
                .unwrap()
                .contains(
                    "\t<game id=\"5\">\n\t\t<path>./a.nes</path>\n\t\t<name>a</name>\n\t</game>\n"
                )
        );
    }

    #[test]
    fn recovery_entries_replayed_after_a_crash() {
        let env = setup(Some(ES_ONLY));
        let size = ES_ONLY.len().to_string();
        {
            let system = env.system();
            assert!(!fs::exists(env.recovery("")).unwrap());
            let b = file(&system, "b.nes");
            b.metadata.borrow_mut().set("playcount", "3");
            b.metadata.borrow_mut().set("gametime", "42");
            assert!(save_to_gamelist_recovery(&b));
            let c = file(&system, "sub/c.nes");
            c.metadata.borrow_mut().set("favorite", "true");
            assert!(save_to_gamelist_recovery(&c));
            // "crash": the system goes away without saving
        }
        assert_eq!(
            fs::read_to_string(env.recovery("/b.nes.xml")).unwrap(),
            format!(
                "<?xml version=\"1.0\"?>\n<gameList parentHash=\"{size}\">\n\
                 \t<game>\n\t\t<path>./b.nes</path>\n\t\t<name>B</name>\n\
                 \t\t<playcount>3</playcount>\n\t\t<gametime>42</gametime>\n\t</game>\n</gameList>\n"
            )
        );
        assert!(fs::exists(env.recovery("/sub/c.nes.xml")).unwrap());
        assert_eq!(env.gamelist(), ES_ONLY);

        // next start: replayed, and marked changed
        let system = env.system();
        let b = file(&system, "b.nes");
        assert_eq!(b.metadata.borrow().get("playcount"), "3");
        assert_eq!(b.metadata.borrow().get("gametime"), "42");
        assert!(b.metadata.borrow().was_changed());
        let c = file(&system, "sub/c.nes");
        assert_eq!(c.metadata.borrow().get("favorite"), "true");
        assert!(!file(&system, "a.nes").metadata.borrow().was_changed());

        // the save on exit writes them and removes the recovery folder
        system.destroy();
        assert!(env.gamelist().contains("<playcount>3</playcount>"));
        assert!(env.gamelist().contains("<favorite>true</favorite>"));
        assert!(!fs::exists(env.recovery("")).unwrap());
    }

    #[test]
    fn recovery_entries_of_another_gamelist_are_ignored() {
        let env = setup(Some(ES_ONLY));
        {
            let system = env.system();
            let b = file(&system, "b.nes");
            b.metadata.borrow_mut().set("playcount", "3");
            assert!(save_to_gamelist_recovery(&b));
        }
        // another program saved the gamelist since
        fs::write(
            format!("{}/gamelist.xml", env.roms),
            ES_ONLY.replace("<name>B</name>", "<name>Bb</name>"),
        )
        .unwrap();
        let system = env.system();
        let b = file(&system, "b.nes");
        assert_eq!(b.metadata.borrow().get("playcount"), "2");
        assert_eq!(b.metadata.borrow().get("name"), "Bb");
        assert!(!b.metadata.borrow().was_changed());

        // nothing to save: the stale entries are removed
        update_gamelist(&system);
        assert!(!fs::exists(env.recovery("")).unwrap());
    }

    #[test]
    fn recovery_without_gamelist_and_default_entries() {
        let env = setup(None);
        let system = env.system();
        let a = file(&system, "a.nes");
        a.metadata.borrow_mut().set("rating", "0.5");
        assert!(save_to_gamelist_recovery(&a));
        assert!(
            fs::read_to_string(env.recovery("/a.nes.xml"))
                .unwrap()
                .contains("<gameList parentHash=\"0\">")
        );
        // back to the defaults: the entry goes
        a.metadata.borrow_mut().set("rating", "0");
        assert!(!save_to_gamelist_recovery(&a));
        assert!(!fs::exists(env.recovery("/a.nes.xml")).unwrap());

        a.metadata.borrow_mut().set("rating", "0.5");
        assert!(save_to_gamelist_recovery(&a));
        assert!(remove_from_gamelist_recovery(&a));
        assert!(!remove_from_gamelist_recovery(&a));
    }

    #[test]
    fn recovery_only_when_saving_on_exit() {
        let env = setup(Some(ES_ONLY));
        let system = env.system();
        let b = file(&system, "b.nes");
        b.metadata.borrow_mut().set("playcount", "3");
        for mode in ["always", "never"] {
            settings::set_string("SaveGamelistsMode", mode);
            assert!(!save_to_gamelist_recovery(&b));
        }
        settings::set_string("SaveGamelistsMode", "on exit");
        settings::set_bool("IgnoreGamelist", true);
        assert!(!save_to_gamelist_recovery(&b));
        assert!(!fs::exists(env.recovery("")).unwrap());
    }

    #[test]
    fn dot_files_listed_in_a_gamelist_are_hidden() {
        let gamelist = "<?xml version=\"1.0\"?>\n<gameList>\n\
            \t<game>\n\t\t<path>./.d.nes</path>\n\t\t<name>D</name>\n\t</game>\n\
            \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\t</game>\n\
            </gameList>\n";
        let env = setup(Some(gamelist));
        fs::write(format!("{}/.d.nes", env.roms), "rom").unwrap();
        fs::write(format!("{}/.e.nes", env.roms), "rom").unwrap();
        let system = env.system();
        let d = file(&system, ".d.nes");
        assert_eq!(d.metadata.borrow().get("hidden"), "true");
        assert!(!d.metadata.borrow().was_changed());
        assert_eq!(
            file(&system, "a.nes").metadata.borrow().get("hidden"),
            "false"
        );
        // not written unless the entry changes
        file(&system, "a.nes")
            .metadata
            .borrow_mut()
            .set("playcount", "1");
        update_gamelist(&system);
        assert!(env.gamelist().contains("<name>D</name>\n\t</game>"));
        d.metadata.borrow_mut().set("playcount", "1");
        update_gamelist(&system);
        assert!(env.gamelist().contains("<hidden>true</hidden>"));
        drop(system);

        // scanned only (not listed): as ES
        settings::set_bool("ShowHiddenFiles", true);
        let system = env.system();
        assert_eq!(
            file(&system, ".e.nes").metadata.borrow().get("hidden"),
            "false"
        );
        drop(system);

        // a trusted gamelist is taken as is
        settings::set_bool("ShowHiddenFiles", false);
        settings::set_bool("ParseGamelistOnly", true);
        fs::write(format!("{}/gamelist.xml", env.roms), gamelist).unwrap();
        let system = env.system();
        assert_eq!(
            file(&system, ".d.nes").metadata.borrow().get("hidden"),
            "false"
        );
    }

    #[test]
    fn listed_files_are_not_stated_again() {
        let gamelist = "<?xml version=\"1.0\"?>\n<gameList>\n\
            \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\t</game>\n\
            \t<game>\n\t\t<path>./sub/c.nes</path>\n\t\t<name>C</name>\n\t</game>\n\
            \t<game>\n\t\t<path>./link.nes</path>\n\t\t<name>L</name>\n\t</game>\n\
            \t<game>\n\t\t<path>./dangling.nes</path>\n\t\t<name>D</name>\n\t</game>\n\
            \t<game>\n\t\t<path>./missing.nes</path>\n\t\t<name>M</name>\n\t</game>\n\
            \t<folder>\n\t\t<path>./sub</path>\n\t\t<name>Sub</name>\n\t</folder>\n\
            </gameList>\n";
        let env = setup(Some(gamelist));
        std::os::unix::fs::symlink(
            format!("{}/b.nes", env.roms),
            format!("{}/link.nes", env.roms),
        )
        .unwrap();
        std::os::unix::fs::symlink(
            format!("{}/gone.nes", env.roms),
            format!("{}/dangling.nes", env.roms),
        )
        .unwrap();
        let system = env.system();
        let name = |rel: &str| file(&system, rel).metadata.borrow().get("name").to_owned();
        // listed files (and folders) found without a stat
        let root = system.get_root_folder();
        assert!(root.get_children_by_filename()["a.nes"].is_listed());
        assert!(root.get_children_by_filename()["sub"].is_listed());
        assert!(!root.get_children_by_filename()["link.nes"].is_listed());
        assert_eq!(name("a.nes"), "A");
        assert_eq!(name("sub/c.nes"), "C");
        assert_eq!(name("sub"), "Sub");
        // a link is stated: a working one is named, a dangling one is
        // ignored as ES does ("does not exist!"), keeping the scan's name
        assert_eq!(name("link.nes"), "L");
        assert_eq!(name("dangling.nes"), "dangling");
        // a missing file is not created
        assert!(!root.get_children_by_filename().contains_key("missing.nes"));
    }

    #[test]
    fn arcade_files_are_named_after_the_gamelist() {
        let gamelist = "<?xml version=\"1.0\"?>\n<gameList>\n\
            \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\t</game>\n\
            \t<game>\n\t\t<path>./005a.nes</path>\n\t\t<rating>0.5</rating>\n\t</game>\n\
            \t<game>\n\t\t<path>./sub/c.nes</path>\n\t\t<name></name>\n\t</game>\n\
            </gameList>\n";
        let env = setup(Some(gamelist));
        for f in ["005a.nes", "005.nes", "neogeo.nes", "sub/100doors.nes"] {
            fs::write(format!("{}/{f}", env.roms), "rom").unwrap();
        }
        let env_data = Rc::new(SystemEnvironmentData {
            start_path: env.roms.clone(),
            search_extensions: vec![".nes".to_owned()],
            launch_command: "emu %ROM%".to_owned(),
            platform_ids: vec![platform_id::get_platform_id("arcade")],
            mister: None,
            roots: Vec::new(),
        });
        let system = SystemData::new("arcade", "Arcade", env_data, "arcade", false);
        let name = |rel: &str| {
            let file = file(&system, rel);
            let metadata = file.metadata.borrow();
            assert!(!metadata.was_changed(), "{rel}");
            metadata.get("name").to_owned()
        };
        // the gamelist's names, else ES's display names (MAME names)
        assert_eq!(name("a.nes"), "A");
        assert_eq!(name("005a.nes"), "005 (earlier version?)");
        assert_eq!(name("005.nes"), "005");
        assert_eq!(name("b.nes"), "b");
        assert_eq!(name("sub/c.nes"), "c");
        assert_eq!(name("sub/100doors.nes"), "100 doors");
        // (folders too, as ES names them)
        assert_eq!(name("sub"), "Submarine (Sigma)");
        assert_eq!(
            system.get_root_folder().metadata.borrow().get("name"),
            "Arcade"
        );
        // a BIOS set is still left out
        assert!(
            !system
                .get_root_folder()
                .get_children_by_filename()
                .contains_key("neogeo.nes")
        );
    }

    /// A gamelist for the tools: `a.nes` with an existing and a missing
    /// image, a missing ROM, an entry without path, one outside the
    /// system, a scraper's `<provider>`, and the folder `sub`.
    const TOOLS: &str = "<?xml version=\"1.0\"?>\n<gameList>\n\
        \t<provider>\n\t\t<System>nes</System>\n\t</provider>\n\
        \t<game id=\"3\">\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\
        \t\t<image>./images/a.png</image>\n\t\t<marquee>./images/gone.png</marquee>\n\
        \t\t<manual>\n\t\t\t<page>1</page>\n\t\t</manual>\n\t\t<fanart />\n\t</game>\n\
        \t<game>\n\t\t<path>./missing.nes</path>\n\t\t<name>M</name>\n\t</game>\n\
        \t<game>\n\t\t<name>No path</name>\n\t</game>\n\
        \t<game>\n\t\t<path>/elsewhere/x.nes</path>\n\t\t<name>X</name>\n\t</game>\n\
        \t<folder>\n\t\t<path>./sub</path>\n\t\t<name>Sub</name>\n\t</folder>\n\
        </gameList>\n";

    /// [`TOOLS`] once packed.
    const TOOLS_PACKED: &str = "<?xml version=\"1.0\"?>\n<gameList>\n\
        \t<provider>\n\t\t<System>nes</System>\n\t</provider>\n\
        \t<game id=\"3\">\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\
        \t\t<image>./images/a.png</image>\n\
        \t\t<manual>\n\t\t\t<page>1</page>\n\t\t</manual>\n\t</game>\n\
        \t<folder>\n\t\t<path>./sub</path>\n\t\t<name>Sub</name>\n\t</folder>\n\
        </gameList>\n";

    #[test]
    fn pack_removes_entries_and_media_of_missing_files() {
        let env = setup(Some(TOOLS));
        fs::create_dir_all(format!("{}/images", env.roms)).unwrap();
        fs::write(format!("{}/images/a.png", env.roms), "png").unwrap();
        let system = env.system();
        assert!(pack_gamelist(&system));
        assert_eq!(env.gamelist(), TOOLS_PACKED);
        assert_eq!(
            fs::read_to_string(format!("{}/gamelist.xml.old", env.roms)).unwrap(),
            TOOLS
        );
        // nothing left to remove: not written
        assert!(!pack_gamelist(&system));
        assert_eq!(
            fs::read_to_string(format!("{}/gamelist.xml.old", env.roms)).unwrap(),
            TOOLS
        );
    }

    #[test]
    fn pack_leaves_complete_gamelists_untouched() {
        {
            let env = setup(Some(ES_ONLY));
            let system = env.system();
            assert!(!pack_gamelist(&system));
            assert_eq!(env.gamelist(), ES_ONLY);
            assert!(!fs::exists(format!("{}/gamelist.xml.old", env.roms)).unwrap());
        }
        let env = setup(None);
        assert!(!pack_gamelist(&env.system()));
    }

    #[test]
    fn update_gamelists_packs_trusted_gamelists() {
        let env = setup(Some(TOOLS));
        fs::create_dir_all(format!("{}/images", env.roms)).unwrap();
        fs::write(format!("{}/images/a.png", env.roms), "png").unwrap();

        // gamelists checked against the ROMs: nothing to pack
        let update = UpdateGamelists::begin();
        drop(env.system());
        drop(update);
        assert_eq!(env.gamelist(), TOOLS);

        settings::set_bool("ParseGamelistOnly", true);
        settings::set_bool("IgnoreGamelist", true);
        settings::set_bool("RemoveMultiDiskContent", false);
        let update = UpdateGamelists::begin();
        assert!(!settings::get_bool("ParseGamelistOnly"));
        assert!(!settings::get_bool("IgnoreGamelist"));
        assert!(settings::get_bool("RemoveMultiDiskContent"));
        let system = env.system();
        drop(update);
        assert_eq!(env.gamelist(), TOOLS_PACKED);
        assert!(
            file(&system, "a.nes")
                .metadata
                .borrow()
                .get("image")
                .ends_with("/a.png")
        );
        assert!(settings::get_bool("ParseGamelistOnly"));
        assert!(settings::get_bool("IgnoreGamelist"));
        assert!(!settings::get_bool("RemoveMultiDiskContent"));
        assert!(!PACK_GAMELISTS.load(Ordering::Relaxed));
    }

    #[test]
    fn cleanup_relinks_adds_and_deletes_unused_media() {
        let gamelist = "<?xml version=\"1.0\"?>\n<gameList>\n\
            \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\
            \t\t<image>./images/gone.png</image>\n\t\t<bezel>./gone.png</bezel>\n\t</game>\n\
            \t<game>\n\t\t<path>./b.nes</path>\n\t\t<name>B</name>\n\
            \t\t<thumbnail>./images/b-thumb.jpg</thumbnail>\n\t</game>\n\
            \t<game>\n\t\t<path>./missing.nes</path>\n\t\t<name>M</name>\n\
            \t\t<image>./images/missing-image.png</image>\n\t</game>\n\
            </gameList>\n";
        let env = setup(Some(gamelist));
        let r = &env.roms;
        for d in [
            "images",
            "videos",
            "manuals",
            "media/images",
            "other/images",
        ] {
            fs::create_dir_all(format!("{r}/{d}")).unwrap();
        }
        for f in [
            "images/a-image.png",
            "images/b-thumb.jpg",
            "images/missing-image.png",
            "images/orphan.png",
            "images/keep.png",
            "images/notes.txt",
            "videos/a.mp4",
            "videos/old-video.mp4",
            "manuals/c.cbz",
            "media/images/z.png",
            "other/images/q.png",
        ] {
            fs::write(format!("{r}/{f}"), "x").unwrap();
        }
        let system = env.system();
        let a = file(&system, "a.nes");
        let b = file(&system, "b.nes");
        let c = file(&system, "sub/c.nes");
        // changes not saved yet
        b.metadata
            .borrow_mut()
            .set("marquee", format!("{r}/images/keep.png"));
        c.metadata.borrow_mut().set("favorite", "true");

        let result = cleanup_gamelist(&system);
        assert_eq!(
            result,
            GamelistCleanup {
                removed_entries: 1,
                added_entries: 1,
                relinked_media: 3,
                removed_media: 1,
                deleted_files: 4,
                gamelist_written: true,
            }
        );
        assert_eq!(
            env.gamelist(),
            "<?xml version=\"1.0\"?>\n<gameList>\n\
             \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\
             \t\t<image>./images/a-image.png</image>\n\t\t<video>./videos/a.mp4</video>\n\t</game>\n\
             \t<game>\n\t\t<path>./b.nes</path>\n\t\t<name>B</name>\n\
             \t\t<thumbnail>./images/b-thumb.jpg</thumbnail>\n\t</game>\n\
             \t<game>\n\t\t<path>./sub/c.nes</path>\n\t\t<name>c</name>\n\
             \t\t<favorite>true</favorite>\n\t\t<manual>./manuals/c.cbz</manual>\n\t</game>\n\
             </gameList>\n"
        );
        assert_eq!(
            fs::read_to_string(format!("{r}/gamelist.xml.old")).unwrap(),
            gamelist
        );
        for (f, kept) in [
            ("images/a-image.png", true),
            ("images/b-thumb.jpg", true),
            ("images/keep.png", true),
            ("images/notes.txt", true),
            ("videos/a.mp4", true),
            ("manuals/c.cbz", true),
            ("other/images/q.png", true),
            ("images/missing-image.png", false),
            ("images/orphan.png", false),
            ("videos/old-video.mp4", false),
            ("media/images/z.png", false),
        ] {
            assert_eq!(fs::exists(format!("{r}/{f}")).unwrap(), kept, "{f}");
        }

        // the metadata in memory follows, without being marked changed
        let md = a.metadata.borrow();
        assert_eq!(md.get("image"), format!("{r}/images/a-image.png"));
        assert_eq!(md.get("video"), format!("{r}/videos/a.mp4"));
        assert_eq!(md.get_opt("bezel"), None);
        assert!(!md.was_changed());
        drop(md);
        assert!(b.metadata.borrow().was_changed());
        // the change not saved yet is journaled again
        assert!(fs::exists(env.recovery("/b.nes.xml")).unwrap());

        // all clean now
        assert_eq!(cleanup_gamelist(&system), GamelistCleanup::default());
    }

    #[test]
    fn cleanup_keeps_what_systems_sharing_the_folder_use() {
        let shared = ES_ONLY.replace(
            "</gameList>",
            "\t<game>\n\t\t<path>./x.fds</path>\n\t\t<name>X</name>\n\t</game>\n</gameList>",
        );
        let env = setup(Some(&shared));
        fs::create_dir_all(format!("{}/images", env.roms)).unwrap();
        fs::write(format!("{}/images/other.png", env.roms), "x").unwrap();
        fs::write(format!("{}/x.fds", env.roms), "rom").unwrap();
        let system = env.system();
        let other_env = Rc::new(SystemEnvironmentData {
            start_path: env.roms.clone(),
            search_extensions: vec![".fds".to_owned()],
            launch_command: "emu %ROM%".to_owned(),
            platform_ids: vec![platform_id::get_platform_id("fds")],
            mister: None,
            roots: Vec::new(),
        });
        let other = SystemData::new("fds", "Famicom Disk System", other_env, "fds", false);
        file(&other, "x.fds")
            .metadata
            .borrow_mut()
            .set("image", format!("{}/images/other.png", env.roms));
        crate::app::system_data::with_system_vector(|v| v.push(other.clone()));

        let result = cleanup_gamelist(&system);
        crate::app::system_data::with_system_vector(Vec::clear);
        assert_eq!(result.deleted_files, 0);
        assert_eq!(result.removed_entries, 0);
        assert!(!result.gamelist_written);
        assert_eq!(env.gamelist(), shared);
        assert!(fs::exists(format!("{}/images/other.png", env.roms)).unwrap());
    }

    #[test]
    fn cleanup_keeps_media_referenced_through_symlinks() {
        let env = setup(Some(ES_ONLY));
        let r = &env.roms;
        fs::create_dir_all(format!("{r}/images")).unwrap();
        fs::write(format!("{r}/images/a-image.png"), "x").unwrap();
        std::os::unix::fs::symlink(".", format!("{r}/loop")).unwrap();
        std::os::unix::fs::symlink(format!("{r}/images"), format!("{r}/sub/images")).unwrap();
        let system = env.system();
        // referenced through the link
        file(&system, "b.nes")
            .metadata
            .borrow_mut()
            .set("image", format!("{r}/loop/images/a-image.png"));
        let result = cleanup_gamelist(&system);
        assert_eq!(result.deleted_files, 0);
        assert!(fs::exists(format!("{r}/images/a-image.png")).unwrap());
    }

    #[test]
    fn reset_usage_data_resets_only_played_games() {
        let gamelist = "<?xml version=\"1.0\"?>\n<gameList>\n\
            \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\t\t<genre>x</genre>\n\t</game>\n\
            \t<game>\n\t\t<path>./b.nes</path>\n\t\t<name>B</name>\n\t\t<playcount>2</playcount>\n\
            \t\t<lastplayed>20201024T201500</lastplayed>\n\t\t<gametime>120</gametime>\n\t</game>\n\
            </gameList>\n";
        let env = setup(Some(gamelist));
        let system = env.system();
        settings::set_string("SaveGamelistsMode", "never");
        assert_eq!(reset_gamelist_usage_data(&system), 1);
        assert_eq!(env.gamelist(), gamelist);
        assert!(!file(&system, "a.nes").metadata.borrow().was_changed());
        let b = file(&system, "b.nes");
        assert!(b.metadata.borrow().was_changed());
        assert_eq!(b.metadata.borrow().get("playcount"), "0");
        assert_eq!(b.metadata.borrow().get("gametime"), "0");

        settings::set_string("SaveGamelistsMode", "on exit");
        b.metadata.borrow_mut().set("playcount", "1");
        assert_eq!(reset_gamelist_usage_data(&system), 1);
        assert_eq!(
            env.gamelist(),
            "<?xml version=\"1.0\"?>\n<gameList>\n\
             \t<game>\n\t\t<path>./a.nes</path>\n\t\t<name>A</name>\n\t\t<genre>x</genre>\n\t</game>\n\
             \t<game>\n\t\t<path>./b.nes</path>\n\t\t<name>B</name>\n\t</game>\n\
             </gameList>\n"
        );
        assert_eq!(reset_gamelist_usage_data(&system), 0);
    }

    #[test]
    fn redetected_languages_and_regions_are_saved() {
        let env = setup(Some(ES_ONLY));
        let system = env.system();
        let changed = redetect_languages_and_regions(&system, |game| {
            let mut md = game.metadata.borrow_mut();
            // the detection sets what it finds, changed or not
            md.set(
                "region",
                if game.get_path().ends_with("a.nes") {
                    "eu"
                } else {
                    ""
                },
            );
        });
        assert_eq!(changed, 1);
        assert!(env.gamelist().contains("<region>eu</region>"));
        assert!(!file(&system, "b.nes").metadata.borrow().was_changed());
        assert_eq!(redetect_languages_and_regions(&system, |_| {}), 0);
    }

    #[test]
    fn recovery_baseline_follows_saves() {
        let env = setup(Some(ES_ONLY));
        settings::set_bool("AsyncFileIO", true);
        let system = env.system();
        let b = file(&system, "b.nes");
        b.metadata.borrow_mut().set("playcount", "3");
        assert!(save_to_gamelist_recovery(&b));
        // a save in the session (the scraper's): entries removed, the next
        // ones are for the new content
        update_gamelist(&system);
        wait_for_gamelist_writes();
        assert!(!fs::exists(env.recovery("")).unwrap());
        b.metadata.borrow_mut().set("playcount", "4");
        assert!(save_to_gamelist_recovery(&b));
        let size = env.gamelist().len();
        assert!(
            fs::read_to_string(env.recovery("/b.nes.xml"))
                .unwrap()
                .contains(&format!("parentHash=\"{size}\""))
        );
        drop(system);
        let system = env.system();
        assert_eq!(
            file(&system, "b.nes").metadata.borrow().get("playcount"),
            "4"
        );
    }

    // Checked writes (the end of a scraping run) ----------------------------

    fn backups(roms: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(roms)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| {
                std::path::Path::new(n)
                    .extension()
                    .is_some_and(|e| e == "bak")
            })
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_scraping_run_backs_up_and_checks_the_gamelist() {
        let env = setup(Some(ES_ONLY));
        settings::set_bool("AsyncFileIO", false);
        let system = env.system();
        let a = file(&system, "a.nes");
        a.metadata.borrow_mut().set("desc", "scraped");
        save_scraped_gamelist(&system);
        assert!(env.gamelist().contains("<desc>scraped</desc>"));
        let saved = backups(&env.roms);
        assert_eq!(saved.len(), 1);
        assert!(saved[0].starts_with("gamelist.xml.0001-"), "{saved:?}");
        assert_eq!(
            fs::read_to_string(format!("{}/{}", env.roms, saved[0])).unwrap(),
            ES_ONLY
        );
        // nothing changed: nothing written, no backup
        save_scraped_gamelist(&system);
        assert_eq!(backups(&env.roms).len(), 1);
        // ES's own saves make no backup
        a.metadata.borrow_mut().set("desc", "edited");
        update_gamelist(&system);
        assert_eq!(backups(&env.roms).len(), 1);
    }

    #[test]
    fn backups_are_numbered_bounded_and_clock_proof() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let path = format!("{}/gamelist.xml", dir.path().display());
        // no gamelist yet: no backup
        backup_gamelist(&path, 0).unwrap();
        assert!(backups(dir.path().to_str().unwrap()).is_empty());
        fs::write(&path, "<gameList/>").unwrap();
        // a clock at 1970, several runs in the same second
        for _ in 0..5 {
            backup_gamelist(&path, 0).unwrap();
        }
        let saved = backups(dir.path().to_str().unwrap());
        assert_eq!(saved.len(), GAMELIST_BACKUPS_KEPT);
        let numbers: Vec<u64> = saved
            .iter()
            .filter_map(|f| backup_number("gamelist.xml", f))
            .collect();
        assert_eq!(numbers, [3, 4, 5]);
        // a clock set back later: the numbers still order them
        backup_gamelist(&path, 1_700_000_000).unwrap();
        backup_gamelist(&path, 0).unwrap();
        let numbers: Vec<u64> = backups(dir.path().to_str().unwrap())
            .iter()
            .filter_map(|f| backup_number("gamelist.xml", f))
            .collect();
        assert_eq!(numbers, [5, 6, 7]);
        // other files are left alone
        assert_eq!(backup_number("gamelist.xml", "gamelist.xml.bak"), None);
        assert_eq!(backup_number("gamelist.xml", "other.xml.0001-x.bak"), None);
        assert_eq!(
            backup_number("gamelist.xml", "gamelist.xml.12-x.bak"),
            Some(12)
        );
    }

    #[test]
    fn the_new_content_is_read_back_before_it_is_written() {
        let _lock = crate::core::test_lock::lock();
        assert!(check_gamelist(ES_ONLY, 2).is_ok());
        assert!(
            check_gamelist(ES_ONLY, 3)
                .unwrap_err()
                .contains("2 entries")
        );
        assert!(check_gamelist("<gameList><game></gameList>", 0).is_err());
        assert_eq!(check_gamelist("<other/>", 0).unwrap_err(), "no <gameList>");

        let dir = tempfile::tempdir().unwrap();
        let path = format!("{}/gamelist.xml", dir.path().display());
        fs::write(&path, ES_ONLY).unwrap();
        // invalid: the file and its backups unchanged
        assert!(write_gamelist_file(&path, "<gameList>", WriteMode::Checked, 0).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), ES_ONLY);
        assert!(backups(dir.path().to_str().unwrap()).is_empty());
        // valid
        write_gamelist_file(&path, "<gameList/>", WriteMode::Checked, 0).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "<gameList/>");
        assert_eq!(backups(dir.path().to_str().unwrap()).len(), 1);
        // ES's write: no check, no backup
        write_gamelist_file(&path, "x", WriteMode::Plain, 0).unwrap();
        assert_eq!(backups(dir.path().to_str().unwrap()).len(), 1);
    }
}
