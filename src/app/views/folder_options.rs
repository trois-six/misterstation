//! The options of one folder: not an ES file, re-implemented from the
//! behaviour of Degauss's Folder Options (its README; Degauss's code is
//! not used).
//!
//! GAMELIST OPTIONS shows, for the folder open in the list (the system's
//! own top included), FOLDER POSITION (its sub-folders before or after its
//! games, or sorted with them) and GAME NAME DISPLAY (`name_tags`), both
//! USE GLOBAL by default. A choice is the folder's own: its sub-folders do
//! not inherit it. FOLDER SCREEN ROTATION is in `folder_rotation`.
//!
//! Stored as Batocera stores a folder's options,
//! `<system>.folder["<folder path>"].<key>`, in the system configuration
//! (`es_settings.cfg`, `batocera.conf` on a Batocera installation), absent
//! for USE GLOBAL. Cost: one configuration lookup each when a list is
//! made.

use crate::app::file_data::{FileData, FolderPlace};
use crate::app::views::gamelist::name_tags::{self, NameTags};
use crate::core::locale::tr;
use crate::core::{settings, system_conf};

/// The key of a folder's FOLDER POSITION, after its configuration name.
pub const FOLDERS_KEY: &str = "uifolders";
/// The key of a folder's GAME NAME DISPLAY.
pub const NAMES_KEY: &str = "uinames";

/// The configuration key of `folder`'s option `key`.
#[must_use]
pub fn config_key(folder: &FileData, key: &str) -> String {
    let path = folder.get_path().replace(['=', '#'], "");
    format!(
        "{}.folder[\"{path}\"].{key}",
        folder.get_system().get_name()
    )
}

/// `folder`'s own choice for `key`, `""` for USE GLOBAL.
#[must_use]
pub fn get(folder: &FileData, key: &str) -> String {
    system_conf::get(&config_key(folder, key))
}

/// Sets (or, with `""`, removes) `folder`'s choice for `key`; the caller
/// saves.
pub fn set(folder: &FileData, key: &str, value: &str) {
    system_conf::set(&config_key(folder, key), value);
}

/// Where the list of `folder` puts its sub-folders: its own choice, else
/// Batocera's SHOW FOLDERS FIRST.
#[must_use]
pub fn folder_place(folder: &FileData) -> FolderPlace {
    match get(folder, FOLDERS_KEY).as_str() {
        "first" => FolderPlace::First,
        "last" => FolderPlace::Last,
        "mixed" => FolderPlace::Sorted,
        // (the user's own order)
        _ if folder.get_system().is_personal_home() => FolderPlace::Sorted,
        _ if settings::get_bool("ShowFoldersFirst") => FolderPlace::First,
        _ => FolderPlace::Sorted,
    }
}

/// What the list of `folder` shows of its names' tags: its own choice,
/// else the global GAME NAME DISPLAY.
#[must_use]
pub fn name_tags(folder: &FileData) -> NameTags {
    let own = get(folder, NAMES_KEY);
    if own.is_empty() {
        settings::with_string(name_tags::SETTING, |v| {
            NameTags::from_setting(v.unwrap_or_default())
        })
    } else {
        NameTags::from_setting(&own)
    }
}

/// The FOLDER POSITION choices: title and value (`""`: USE GLOBAL).
#[must_use]
pub fn folder_place_choices() -> [(&'static str, &'static str); 4] {
    [
        (tr("USE GLOBAL"), ""),
        (tr("BEFORE GAMES"), "first"),
        (tr("AFTER GAMES"), "last"),
        (tr("SORTED WITH GAMES"), "mixed"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::file_data::FileDataRef;
    use crate::app::views::gamelist::game_name_formatter::GameNameFormatter;
    use crate::app::views::view_controller::test_util::*;

    fn names(files: &[FileDataRef]) -> Vec<String> {
        files.iter().map(|f| f.get_name()).collect()
    }

    #[test]
    fn a_folder_places_its_sub_folders() {
        let env = setup();
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("FolderViewMode", "always");
        settings::set_bool("ShowFoldersFirst", true);
        let system = add_system(
            &env,
            "nes",
            &["b.nes", "m/x.nes", "m/s/y.nes", "m/z.nes", "z.nes"],
        );
        let root = system.get_root_folder().clone();
        root.sort(&crate::app::file_sorts::SORT_TYPES[0]);
        let shown = |f: &FileDataRef| names(&f.get_children_list_to_display());
        assert_eq!(shown(&root), ["m", "b", "z"]);
        set(&root, FOLDERS_KEY, "last");
        assert_eq!(shown(&root), ["b", "z", "m"]);
        set(&root, FOLDERS_KEY, "mixed");
        assert_eq!(shown(&root), ["b", "m", "z"]);
        // its sub-folders keep the global choice
        let m = root.get_children()[1].clone();
        assert_eq!(shown(&m), ["s", "x", "z"]);
        settings::set_bool("ShowFoldersFirst", false);
        set(&m, FOLDERS_KEY, "first");
        assert_eq!(shown(&m), ["s", "x", "z"]);
        set(&m, FOLDERS_KEY, "");
        assert_eq!(system_conf::get(&config_key(&m, FOLDERS_KEY)), "");
        set(&root, FOLDERS_KEY, "");
        assert_eq!(shown(&root), ["b", "m", "z"]);
    }

    #[test]
    fn a_folder_shortens_its_names() {
        let env = setup();
        crate::app::collection_system_manager::ensure_init_for_tests();
        let system = add_system(&env, "nes", &["d/A (USA) [!].nes", "B (E).nes"]);
        let root = system.get_root_folder().clone();
        let d = root
            .get_children()
            .iter()
            .find(|f| f.get_name() == "d")
            .cloned()
            .unwrap();
        let a = d.get_children()[0].clone();
        // USE GLOBAL and the full names: ES's names, no formatter
        assert!(GameNameFormatter::for_list(&system, &d).is_none());
        set(&d, NAMES_KEY, "region");
        let f = GameNameFormatter::for_list(&system, &d).unwrap();
        assert_eq!(f.get_display_name(&a).text, "A (USA)");
        assert!(GameNameFormatter::for_list(&system, &root).is_none());
        // the global choice, and a folder back to the full names
        settings::set_string(name_tags::SETTING, "notags");
        let f = GameNameFormatter::for_list(&system, &root).unwrap();
        assert_eq!(f.get_display_name(&root.get_children()[0]).text, {
            let name = root.get_children()[0].get_name();
            NameTags::None.apply(&name).into_owned()
        });
        set(&d, NAMES_KEY, "full");
        assert!(GameNameFormatter::for_list(&system, &d).is_none());
        settings::set_string(name_tags::SETTING, "");
        set(&d, NAMES_KEY, "");
    }
}
