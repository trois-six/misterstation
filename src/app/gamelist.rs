//! Port of `es-app/src/Gamelist.{h,cpp}`: reading `gamelist.xml` into a
//! system's file tree, and writing the changed entries back in place.
//!
//! `updateGamelist` re-reads the existing file, replaces the `<game>` /
//! `<folder>` entries of the changed files and keeps everything else
//! (unknown tags, entries of files not loaded) through the XML writer's
//! round-trip tree. With `AsyncFileIO`, the document is serialized on the
//! calling thread and written by a background thread, like ES's
//! `std::async`; [`wait_for_gamelist_writes`] joins those writes.

use std::collections::HashSet;
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::Instant;

use crate::app::file_data::{FileData, FileDataRef, FileType};
use crate::app::meta_data::{FolderMetadata, GameMetadata, MetaDataList, xml};
use crate::app::system_data::{SystemData, SystemDataRef};
use crate::core::settings;
use crate::core::utils::file_system_util;
use crate::core::utils::xml_writer::{Document, Element, Node};

// Async gamelist write infrastructure
/// `sGamelistWriteMutex` + `sGamelistPendingWrites`.
static GAMELIST_PENDING_WRITES: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// `findOrCreateFile(system, path, type)`: the node of `path` in the
/// system's tree, creating the game (and the folders leading to it) when
/// missing; `None` (with a log) when it cannot be created.
fn find_or_create_file(
    system: &SystemDataRef,
    path: &str,
    r#type: FileType,
) -> Option<FileDataRef> {
    let root = system.get_root_folder();
    let system_path = root.get_path();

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

            let file = FileData::new(r#type, path, system.get_system_env_data(), system);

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
            // create folder filedata object
            let abs_path = file_system_util::resolve_relative_path(
                &(tree_node.get_path().to_owned() + "/" + path_segment),
                system_path,
                false,
                true,
            );
            let folder = FileData::new(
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

/// `parseGamelist(system)`: loads gamelist.xml data into a system.
pub fn parse_gamelist(system: &SystemDataRef) {
    let trust_gamelist = settings::get_bool("ParseGamelistOnly");
    let xmlpath = system.get_gamelist_path(false);
    let allowed_extensions = system.get_extensions();

    if !file_system_util::exists(&xmlpath) {
        return;
    }

    log::info!("Parsing XML file \"{xmlpath}\"...");

    let parsed = xml::load_file(&xmlpath, |doc| {
        let Some(root) = xml::child(doc, "gameList") else {
            log::error!("Could not find <gameList> node in gamelist \"{xmlpath}\"!");
            return;
        };

        let relative_to = system.get_start_path();

        const TAG_LIST: [&str; 2] = ["game", "folder"];
        const TYPE_LIST: [FileType; 2] = [FileType::Game, FileType::Folder];
        for i in 0..2 {
            let tag = TAG_LIST[i];
            let r#type = TYPE_LIST[i];
            for file_node in xml::children(root, tag) {
                let path = xml::child_text(file_node, "path");
                let path = file_system_util::resolve_relative_path(path, relative_to, false, true);

                if !trust_gamelist && !file_system_util::exists(&path) {
                    log::warn!("File \"{path}\" does not exist! Ignoring.");
                    continue;
                }

                // Check whether the file's extension is allowed in the system
                if i == 0 /*game*/ && !allowed_extensions.contains(&file_system_util::get_extension(&path))
                {
                    log::debug!("file {path} found in gamelist, but has unregistered extension");
                    continue;
                }

                match find_or_create_file(system, &path, r#type) {
                    None => {
                        log::error!("Error finding/creating FileData for \"{path}\", skipping.");
                        continue;
                    }
                    Some(file) if !file.is_arcade_asset() => {
                        let default_name = file.metadata.borrow().get("name").to_owned();
                        let mut metadata = MetaDataList::create_from_xml(
                            if file.get_type() == FileType::Game {
                                GameMetadata
                            } else {
                                FolderMetadata
                            },
                            file_node,
                            relative_to,
                        );

                        //make sure name gets set if one didn't exist
                        if metadata.get("name").is_empty() {
                            metadata.set("name", default_name);
                        }

                        metadata.reset_changed_flag();
                        *file.metadata.borrow_mut() = metadata;
                    }
                    Some(_) => {}
                }
            }
        }
    });

    if let Err(description) = parsed {
        log::error!("Error parsing XML file \"{xmlpath}\"!\n\t{description}");
    }
}

/// `addFileDataNode(parent, file, tag, system)`: appends the `<tag>` entry
/// of `file`, unless its only information is its default name.
fn add_file_data_node(parent: &mut Element, file: &FileData, tag: &str, system: &SystemData) {
    //create game and add to parent node
    let mut new_node = Element::new(tag);

    //write metadata
    file.metadata
        .borrow()
        .append_to_xml(&mut new_node, true, system.get_start_path());

    let first_is_name =
        matches!(new_node.children.first(), Some(Node::Element(e)) if e.name == "name");
    if first_is_name //first element is name
        && new_node.children.len() == 1 //theres only one element
        && new_node.child_text("name") == file.get_display_name()
    //the name is the default
    {
        //if the only info is the default name, don't bother with this node
        //delete it and ultimately do nothing
    } else {
        //there's something useful in there so we'll keep the node, add the path

        // try and make the path relative if we can so things still work if we change the rom folder location in the future
        let rel_path = file_system_util::create_relative_path(
            file.get_path(),
            system.get_start_path(),
            false,
            true,
        );
        new_node
            .prepend_child("path")
            .set_text(rel_path.split('\0').next().unwrap_or(""));
        parent.append_element(new_node);
    }
}

/// `updateGamelist(system)`: writes currently loaded metadata for a system
/// to gamelist.xml.
pub fn update_gamelist(system: &SystemData) {
    //We do this by reading the XML again, adding changes and then writing it back,
    //because there might be information missing in our systemdata which would then miss in the new XML.
    //We have the complete information for every game though, so we can simply remove a game
    //we already have in the system from the XML, and then add it back from its GameData information...

    if settings::get_bool("IgnoreGamelist") {
        return;
    }

    let mut doc;
    let xml_read_path = system.get_gamelist_path(false);

    let relative_to = system.get_start_path();

    if file_system_util::exists(&xml_read_path) {
        //parse an existing file first
        match xml::load_file(&xml_read_path, Document::from_roxmltree) {
            Ok(d) => doc = d,
            Err(description) => {
                log::error!("Error parsing XML file \"{xml_read_path}\"!\n\t{description}");
                return;
            }
        }

        if doc.child("gameList").is_none() {
            log::error!("Could not find <gameList> node in gamelist \"{xml_read_path}\"!");
            return;
        }
    } else {
        //set up an empty gamelist to append to
        doc = Document::new();
        doc.append_child("gameList");
    }
    let root = doc.child_mut("gameList").expect("checked above");

    let mut changed_games: Vec<FileDataRef> = Vec::new();
    let mut changed_folders: Vec<FileDataRef> = Vec::new();

    //now we have all the information from the XML. now iterate through all our games and add information from there
    let Some(root_folder) = system.root_folder_opt() else {
        log::error!("Found no root folder for system \"{}\"!", system.get_name());
        return;
    };

    let mut num_updated = 0;

    let files =
        root_folder.get_files_recursive(FileType::Game.mask() | FileType::Folder.mask(), false);

    // Stage 1: iterate through all files in memory, checking for changes
    for fit in &files {
        // do not touch if it wasn't changed anyway
        if !fit.metadata.borrow().was_changed() {
            continue;
        }

        // adding item to changed list
        if fit.get_type() == FileType::Game {
            changed_games.push(fit.clone());
        } else {
            changed_folders.push(fit.clone());
        }
    }

    // Stage 2: iterate XML if needed, to remove and add changed items
    const TAG_LIST: [&str; 2] = ["game", "folder"];
    let changed_list = [&changed_games, &changed_folders];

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
            let mut index = 0;
            while index < root.children.len() {
                let Some(file_node) = root.children[index].as_element().filter(|e| e.name == tag)
                else {
                    index += 1;
                    continue;
                };

                let Some(path_node) = file_node.child("path") else {
                    log::error!("<{tag}> node contains no <path> child!");
                    index += 1;
                    continue;
                };

                // apply the same transformation as in Gamelist::parseGamelist
                let xmlpath = file_system_util::resolve_relative_path(
                    path_node.text(),
                    relative_to,
                    false,
                    true,
                );

                if changed_paths.contains(xmlpath.as_str()) {
                    // found it
                    root.remove_child(index);
                } else {
                    index += 1;
                }
            }

            // add items to XML
            for cfit in changes {
                // it was either removed or never existed to begin with; either way, we can add it now
                add_file_data_node(root, cfit, tag, system);
                num_updated += 1;
            }
        }
    }

    // now write the file

    if num_updated > 0 {
        //make sure the folders leading up to this path exist (or the write will fail)
        let xml_write_path = system.get_gamelist_path(true);
        file_system_util::create_directory(&file_system_util::get_parent(&xml_write_path));

        log::info!("Added/Updated {num_updated} entities in '{xml_read_path}'");

        if !settings::get_bool("AsyncFileIO") {
            let start_ts = Instant::now();
            if !doc.save_file(&xml_write_path) {
                log::error!(
                    "Error saving gamelist.xml to \"{xml_write_path}\" (for system {})!",
                    system.get_name()
                );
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
            let xml_content = doc.save();
            let sys_name = system.get_name().to_owned();

            // Clean up finished futures
            let mut pending = GAMELIST_PENDING_WRITES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (finished, running): (Vec<_>, Vec<_>) = std::mem::take(&mut *pending)
                .into_iter()
                .partition(JoinHandle::is_finished);
            for f in finished {
                let _ = f.join();
            }
            *pending = running;

            pending.push(std::thread::spawn(move || {
                let start_ts = Instant::now();

                if std::fs::write(&xml_write_path, xml_content).is_err() {
                    log::error!(
                        "Error saving gamelist.xml to \"{xml_write_path}\" (for system {sys_name})!"
                    );
                }

                log::info!(
                    "Saved gamelist.xml for system \"{sys_name}\" in {} ms",
                    start_ts.elapsed().as_millis()
                );
            }));
        }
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
    let mut pending = GAMELIST_PENDING_WRITES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for f in pending.drain(..) {
        let _ = f.join();
    }
}
