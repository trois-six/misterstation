//! MiSTerStation: the rules of a system's folder scan besides ES's
//! (`SystemData::populate_folder_from`), in MiSTer mode: Neo Geo ROM sets
//! (`mister::romsets`), multi-game zips as folders
//! (`mister::zip_library`) and arcade games without ROMs hidden
//! (`mister::arcade_roms`). Not an ES file: see the porting notes
//! `mister.md` (Neo Geo ROM sets) and `degauss-library-features.md`.

use std::cell::{Cell, OnceCell};
use std::collections::HashMap;
use std::rc::Rc;

use super::SystemData;
use crate::app::file_data::{FileData, FileDataRef, FileType};
use crate::app::library_index;
use crate::app::mister::game_drives::Layout;
use crate::app::mister::{arcade_roms, romsets, unpack, zip_library};
use crate::core::settings;

/// The rules of one scan, made once per `populate`; nothing is read before
/// a file needs it.
pub(super) struct ScanRules {
    /// Neo Geo ROM sets: the catalogues, read when a folder needs one.
    pub(super) romsets: Option<romsets::Scan>,
    /// A system whose zips Main reads member by member: whether
    /// `MiSTerZipFolders` is on, read at the first zip.
    zips: Option<OnceCell<bool>>,
    /// A system listing `.mra` files: the check, made at the first MRA at
    /// the top when `MiSTerHideArcadeWithoutRoms` is on.
    arcade: Option<OnceCell<Option<arcade_roms::Check>>>,
    /// The content of a game file was read (noted once for the library
    /// index).
    content_read: Cell<bool>,
}

impl SystemData {
    /// The rules of a scan of this system (no I/O).
    pub(super) fn scan_rules(&self) -> ScanRules {
        let spec = self.env_data.mister.as_ref();
        ScanRules {
            romsets: self.romset_scan(),
            zips: spec
                .is_some_and(|s| {
                    zip_library::applies_to(s, self.env_data.is_valid_extension(".zip"))
                })
                .then(OnceCell::new),
            arcade: spec
                .is_some_and(|s| {
                    arcade_roms::applies_to(s, self.env_data.is_valid_extension(".mra"))
                })
                .then(OnceCell::new),
            content_read: Cell::new(false),
        }
    }

    /// Notes once per scan that the content of a game file was read.
    fn note_content_read(&self, rules: &ScanRules) {
        if !rules.content_read.replace(true) {
            library_index::note_content_read(&self.name);
        }
    }

    /// Whether the scan leaves out the game `path` (with `extension`, at
    /// the top of a folder of the system): an MRA whose ROM zips are
    /// missing, with HIDE ARCADE GAMES WITHOUT ROMS on.
    pub(super) fn misses_arcade_roms(
        &self,
        rules: &ScanRules,
        path: &str,
        extension: &str,
    ) -> bool {
        let Some(arcade) = &rules.arcade else {
            return false;
        };
        if !extension.eq_ignore_ascii_case(".mra") {
            return false;
        }
        let Some(check) = arcade.get_or_init(|| {
            settings::get_bool(arcade_roms::SETTING)
                .then(|| arcade_roms::Check::new(&Layout::current()))
        }) else {
            return false;
        };
        self.note_content_read(rules);
        check.misses_roms(path)
    }

    /// The zip `path` of `folder` (`symlink`: a link), at `depth` of a scan
    /// entering at most `max_depth` folders (0: no limit), with SHOW
    /// MULTI-GAME ZIPS AS FOLDERS on: its games read
    /// ([`zip_library::games`]); several are added as a folder holding
    /// them, one as a game by its path in the zip. True when the zip was
    /// dealt with (added, or left out because the system does not list
    /// zips, `valid_extension` false); false: ES's rule applies to it.
    pub(super) fn add_zip_library(
        self: &Rc<Self>,
        folder: &FileDataRef,
        path: &str,
        symlink: bool,
        valid_extension: bool,
        (depth, max_depth): (usize, usize),
        rules: &ScanRules,
    ) -> bool {
        let Some(zips) = &rules.zips else {
            return false;
        };
        if !unpack::is_zip(std::path::Path::new(path))
            || !*zips.get_or_init(|| settings::get_bool(zip_library::SETTING))
        {
            return false;
        }
        // the zip is a folder at `depth + 1`: ES's depth limit, then
        // Degauss's walk limit, for the folders inside it
        if max_depth > 0 && depth >= max_depth {
            return false;
        }
        let mut max_folders = zip_library::MAX_DEPTH.saturating_sub(depth + 1);
        if max_depth > 0 {
            max_folders = max_folders.min(max_depth - depth - 1);
        }
        let Some(spec) = self.env_data.mister.as_ref() else {
            return false;
        };
        self.note_content_read(rules);
        let found = match zip_library::games(spec, path, max_folders) {
            Ok(found) => found,
            Err(e) => {
                log::warn!("MiSTer: zip {path}: skipped: {e}");
                return !valid_extension;
            }
        };
        for skipped in &found.skipped {
            log::warn!(
                "MiSTer: zip {path}: member {}: {}",
                skipped.name,
                skipped.reason
            );
        }
        match found.games.as_slice() {
            [] => !valid_extension,
            // the owner's decision of 2026-12-22 (Degauss): the game of a
            // zip holding one is listed in the zip's folder, by its path in
            // the zip, in a system listing zips too (its gamelist entry:
            // see `lone_zip_members`)
            [member] => {
                self.add_zip_game(folder, &format!("{path}/{member}"), symlink);
                true
            }
            members => {
                self.add_zip_folder(folder, path, symlink, members);
                true
            }
        }
    }

    /// The games listed in place of the zip holding them alone (SHOW
    /// MULTI-GAME ZIPS AS FOLDERS), by the zip's path: the zip's gamelist
    /// entry is theirs when they have none (`gamelist::parse_gamelist`).
    /// Empty, nothing walked nor read, when the system does not look into
    /// its zips or the setting is off.
    pub(crate) fn lone_zip_members(&self) -> HashMap<String, FileDataRef> {
        let applies =
            self.env_data.mister.as_ref().is_some_and(|s| {
                zip_library::applies_to(s, self.env_data.is_valid_extension(".zip"))
            }) && settings::get_bool(zip_library::SETTING);
        let Some(root) = self.root_folder_opt().filter(|_| applies) else {
            return HashMap::new();
        };
        root.get_files_recursive(FileType::Game.mask(), false)
            .into_iter()
            .filter_map(|game| Some((game.lone_zip_archive()?.to_owned(), game.clone())))
            .collect()
    }

    /// Adds the game `path` (a member of a zip) to `folder`; a BIOS or
    /// device set is left out as ES leaves out its file.
    fn add_zip_game(self: &Rc<Self>, folder: &FileDataRef, path: &str, symlink: bool) {
        let game = FileData::new_unnamed(FileType::Game, path, &self.env_data, self);
        if game.is_arcade_asset() {
            return;
        }
        if !symlink {
            game.set_listed();
        }
        folder.add_child(&game);
    }

    /// Adds the zip `path` to `folder` as a folder holding its games
    /// (`members`, paths in the zip), with the folders of their paths.
    fn add_zip_folder(
        self: &Rc<Self>,
        folder: &FileDataRef,
        path: &str,
        symlink: bool,
        members: &[String],
    ) {
        let new_folder = |path: &str| {
            let f = FileData::new_unnamed(FileType::Folder, path, &self.env_data, self);
            if !symlink {
                f.set_listed();
            }
            f
        };
        let zip = new_folder(path);
        for member in members {
            let mut parent = zip.clone();
            let mut at = path.len();
            let full = format!("{path}/{member}");
            let mut parts = member.split('/').peekable();
            while let Some(part) = parts.next() {
                at += 1 + part.len();
                if parts.peek().is_none() {
                    self.add_zip_game(&parent, &full, symlink);
                    break;
                }
                let existing = parent.get_children_by_filename().get(part).cloned();
                parent = existing.unwrap_or_else(|| {
                    let sub = new_folder(&full[..at]);
                    parent.add_child(&sub);
                    sub
                });
            }
        }
        if zip.get_children_by_filename().is_empty() {
            zip.destroy();
        } else {
            folder.add_child(&zip);
        }
    }
}
