//! `mister::core_browser`: not an ES file (MiSTer platform layer).
//!
//! Main_MiSTer's **Cores** menu (`SelectFile` with `SCANO_CORES` in
//! `menu.cpp`, `ScanDirectory` and `get_display_name` in `file_io.cpp`):
//! which folders and files it lists and under which names. A system whose
//! `<mister>` element says `browse="main"` (`spec::MainBrowse`) is
//! scanned with these rules by `SystemData::populate_folder_from`: the
//! shipped `mistercores` (Main's root: the installed cores, the `_`
//! folders of MGL files) and `misterfavorites` (Main's `_@Favorites`).
//! See `docs/porting/mister-mgl.md`.
//!
//! * Only the folders whose name starts with `_` are entered (Main skips
//!   any other folder in this mode), shown without that `_`.
//! * `menu.rbf` and `menu_20*` are never listed (the menu core).
//! * A file is named as Main names it: no extension, a `.rbf` without its
//!   date (`NES_20240315.rbf` is `NES`, [`super::cores::split_core_name`]),
//!   then renamed by `names.txt` at Main's root when it has a line for it
//!   ([`Names`]).

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use super::cores::split_core_name;
use super::game_drives::is_within;

/// Main's core name translations, at Main's root (`FileLoad("names.txt")`).
pub const NAMES_FILE: &str = "names.txt";

/// Whether Main's Cores menu enters the folder `name`: its name starts
/// with `_` (`ScanDirectory`: `d_name[0] != '_'` is skipped without
/// `SCANO_DIR`).
#[must_use]
pub fn lists_folder(name: &str) -> bool {
    name.starts_with('_')
}

/// Whether Main's Cores menu lists the file `name` (its extension aside):
/// not the menu core (`menu.rbf`, `menu_20*`), compared without case as
/// Main does.
#[must_use]
pub fn lists_file(name: &str) -> bool {
    let bytes = name.as_bytes();
    !(name.eq_ignore_ascii_case("menu.rbf")
        || (bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"menu_20")))
}

/// The name Main shows for the folder `name`: without its leading `_`
/// (`PrintDirectory` in core mode); a folder named `_` alone keeps it.
#[must_use]
pub fn folder_name(name: &str) -> &str {
    name.strip_prefix('_')
        .filter(|rest| !rest.is_empty())
        .unwrap_or(name)
}

/// The name Main shows for the file `file_name` (`get_display_name`):
/// no `.rbf`/`.mra`/`.mgl` extension, no date for a `.rbf`, then its
/// `names.txt` name, if any.
#[must_use]
pub fn file_name<'a>(file_name: &'a str, names: Option<&'a Names>) -> &'a str {
    let base = split_core_name(file_name).0;
    names.and_then(|n| n.get(base)).unwrap_or(base)
}

/// Main's `names.txt`: one `Name: Shown name` per line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names(HashMap<String, String>);

impl Names {
    /// Reads the lines of `text`: the name before the first `:` (compared
    /// with case, as Main's `strstr`), the shown name after it, its
    /// leading blanks skipped, up to the end of the line (Main stops at
    /// the first control character), trailing blanks trimmed. The first
    /// line of a name wins (Main finds the first match).
    ///
    /// Main bug fixed: Main looks for `Name:` anywhere in the file, so a
    /// `SNES:` line above the `NES:` one named NES after SNES; a name
    /// matches at the start of a line only. A line with nothing after the
    /// colon is ignored (Main showed an empty name).
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut map = HashMap::new();
        for line in text.split(['\n', '\r']) {
            let Some((name, shown)) = line.split_once(':') else {
                continue;
            };
            let shown = shown.trim_start_matches(|c: char| c <= ' ');
            let end = shown.find(|c: char| c < ' ').unwrap_or(shown.len());
            let shown = shown[..end].trim_end();
            if name.is_empty() || shown.is_empty() {
                continue;
            }
            map.entry(name.to_owned())
                .or_insert_with(|| shown.to_owned());
        }
        Self(map)
    }

    /// `root`'s `names.txt`; `None` when it is missing, unreadable or
    /// names nothing (one `open`, as Main).
    #[must_use]
    pub fn load(root: &Path) -> Option<Self> {
        let path = root.join(NAMES_FILE);
        let file = fs::File::open(&path);
        // the library index replays a scan only while this file is unchanged
        crate::core::utils::input_deps::note_file(
            &path.to_string_lossy(),
            file.as_ref().ok().and_then(|f| f.metadata().ok()).as_ref(),
        );
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file.ok()?, &mut bytes).ok()?;
        let names = Self::parse(&String::from_utf8_lossy(&bytes));
        (!names.0.is_empty()).then_some(names)
    }

    /// The shown name of `name` (a file name without extension nor date).
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }
}

/// Main's root holding the folder `path` of a `browse="main"` system: the
/// folder above its first `_` folder (`/media/fat/_@Favorites` →
/// `/media/fat`), else `path` itself (`/media/fat`). Where `names.txt`
/// is read.
#[must_use]
pub fn storage_root(path: &str) -> &str {
    match path.find("/_") {
        Some(0) => "/",
        Some(i) => &path[..i],
        None if path.len() > 1 => path.trim_end_matches('/'),
        None => path,
    }
}

/// The top `_` folders of the `browse="main"` system whose `<path>` is
/// `root` that other systems list, so that it leaves them out (one file,
/// one system): the first folder of each other `<path>` inside `root`
/// (`/media/fat/_Arcade` → `_Arcade`), and, when `root` is a storage's
/// top folder ([`storage_root`]), their `folder=` names (game drives,
/// folders at a storage's top) that are one `_` folder. No `stat`: paths
/// only.
#[must_use]
pub fn folders_listed_elsewhere<'a>(
    root: &str,
    others: impl IntoIterator<Item = (&'a str, &'a [String])>,
) -> Vec<String> {
    let root = root.trim_end_matches('/');
    let at_top = storage_root(root) == root;
    let mut out: Vec<String> = Vec::new();
    let mut push = |name: &str| {
        if lists_folder(name) && !out.iter().any(|o| o.eq_ignore_ascii_case(name)) {
            out.push(name.to_owned());
        }
    };
    for (path, folders) in others {
        let path = path.trim_end_matches('/');
        if path != root
            && is_within(path, root)
            && let Some(first) = path[root.len()..].split('/').find(|s| !s.is_empty())
        {
            push(first);
        }
        for folder in folders {
            if at_top && !folder.contains('/') {
                push(folder);
            }
        }
    }
    out
}

/// The folders a `browse="main"` system lists when its `folder=` names
/// other top `_` folders of Main's root ([`storage_root`] of `path`): its
/// `<path>`, then those, in that order (the ao486 collections
/// `_Win 3.1 Games`, `_Win 95 Games` and `_W95 Games` in one system);
/// empty when it lists its `<path>` only. No `stat`: the scan skips a
/// missing folder.
#[must_use]
pub fn browse_roots(path: &str, folders: &[String]) -> Vec<String> {
    let path = match path.trim_end_matches('/') {
        "" => "/",
        p => p,
    };
    let root = storage_root(path).trim_end_matches('/');
    let mut out = vec![path.to_owned()];
    for folder in folders {
        let folder = folder.trim_matches('/');
        if !lists_folder(folder) || folder.contains('/') {
            continue;
        }
        let full = format!("{root}/{folder}");
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&full)) {
            out.push(full);
        }
    }
    if out.len() > 1 { out } else { Vec::new() }
}

/// `path` on Main's root `main_root` when it is under the SD card `fat`
/// (`/media/fat/_@Favorites` → `/media/usb0/_@Favorites`); `None` when it
/// is elsewhere.
#[must_use]
pub fn on_main_root(path: &str, fat: &str, main_root: &str) -> Option<String> {
    let fat = fat.trim_end_matches('/');
    if !is_within(path, fat) {
        return None;
    }
    Some(format!(
        "{}{}",
        main_root.trim_end_matches('/'),
        &path[fat.len()..]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_enters_underscore_folders_only() {
        assert!(lists_folder("_Console"));
        assert!(lists_folder("_@Favorites"));
        assert!(lists_folder("_DOS Games"));
        // Main's favorites script's arcade cores link, a games folder
        assert!(!lists_folder("cores"));
        assert!(!lists_folder("games"));
        assert!(!lists_folder(".hidden"));
    }

    #[test]
    fn the_menu_core_is_never_listed() {
        assert!(!lists_file("menu.rbf"));
        assert!(!lists_file("MENU.RBF"));
        assert!(!lists_file("menu_20240101.rbf"));
        assert!(!lists_file("Menu_20240101.rbf"));
        assert!(lists_file("NES_20240101.rbf"));
        assert!(lists_file("menu.mgl"));
        assert!(lists_file("menu_x.rbf"));
        assert!(lists_file("mé"));
    }

    #[test]
    fn names_as_main_shows_them() {
        assert_eq!(folder_name("_Console"), "Console");
        assert_eq!(folder_name("_@Favorites"), "@Favorites");
        assert_eq!(folder_name("_DOS Games"), "DOS Games");
        assert_eq!(folder_name("_"), "_");
        assert_eq!(folder_name("Plain"), "Plain");
        assert_eq!(file_name("NES_20240315.rbf", None), "NES");
        assert_eq!(
            file_name("NES_unstable_20231208_ab12.rbf", None),
            "NES_unstable"
        );
        // no date: a short `_20` tail is part of the name
        assert_eq!(file_name("Core_2024.rbf", None), "Core_2024");
        assert_eq!(file_name("Atari 2600.mgl", None), "Atari 2600");
        assert_eq!(file_name("Doom_20240101.mgl", None), "Doom_20240101");
        assert_eq!(
            file_name("1942 (Revision B).mra", None),
            "1942 (Revision B)"
        );
        assert_eq!(file_name("odd.MGL", None), "odd");
    }

    #[test]
    fn names_txt_renames_at_the_line_start() {
        let names = Names::parse(
            "SNES:  Super Nintendo\r\n\
             NES:\tNintendo Entertainment System  \r\n\
             Empty:   \n\
             no colon here\n\
             NES: second line loses\n\
             Atari 2600: Atari VCS\n\
             :nameless\n",
        );
        // Main bug fixed: `NES:` inside `SNES:` does not match
        assert_eq!(
            file_name("NES_20240101.rbf", Some(&names)),
            "Nintendo Entertainment System"
        );
        assert_eq!(
            file_name("SNES_20240101.rbf", Some(&names)),
            "Super Nintendo"
        );
        assert_eq!(file_name("Atari 2600.mgl", Some(&names)), "Atari VCS");
        // an empty value keeps the file's name
        assert_eq!(file_name("Empty_20240101.rbf", Some(&names)), "Empty");
        // compared with case, as Main
        assert_eq!(file_name("nes_20240101.rbf", Some(&names)), "nes");
        assert_eq!(names.get(""), None);
    }

    #[test]
    fn names_txt_is_read_from_main_s_root() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(Names::load(t.path()), None);
        fs::write(t.path().join(NAMES_FILE), "nothing useful\n").unwrap();
        assert_eq!(Names::load(t.path()), None);
        fs::write(t.path().join(NAMES_FILE), "GBA: Game Boy Advance\n").unwrap();
        let names = Names::load(t.path()).unwrap();
        assert_eq!(names.get("GBA"), Some("Game Boy Advance"));
    }

    #[test]
    fn the_storage_root_of_a_main_folder() {
        assert_eq!(storage_root("/media/fat"), "/media/fat");
        assert_eq!(storage_root("/media/fat/"), "/media/fat");
        assert_eq!(storage_root("/media/fat/_@Favorites"), "/media/fat");
        assert_eq!(storage_root("/media/usb0/_@Favorites/_Sub"), "/media/usb0");
        assert_eq!(storage_root("/_x"), "/");
        assert_eq!(storage_root("/"), "/");
    }

    #[test]
    fn top_folders_other_systems_list() {
        let none: Vec<String> = Vec::new();
        let arcade = vec!["_Arcade".to_owned()];
        let pc = vec!["AO486".to_owned()];
        let deep = vec!["a/_b".to_owned()];
        let others = [
            ("/media/fat/_Arcade", arcade.as_slice()),
            ("/media/fat/_@Favorites/", none.as_slice()),
            ("/media/fat/games/AO486", pc.as_slice()),
            ("/media/fat", none.as_slice()),
            ("/media/fatter/_X", none.as_slice()),
            ("/media/fat/_arcade", none.as_slice()),
            ("/media/usb0/_Y", deep.as_slice()),
        ];
        assert_eq!(
            folders_listed_elsewhere("/media/fat/", others),
            ["_Arcade", "_@Favorites"]
        );
        // under the favorites folder: nothing of the others (a `folder=`
        // name is a storage's top folder, not a favorites folder)
        let favorites = folders_listed_elsewhere(
            "/media/fat/_@Favorites",
            [("/media/fat/_Arcade", arcade.as_slice())],
        );
        assert!(favorites.is_empty());
    }

    #[test]
    fn several_top_folders_in_one_system() {
        let windows = [
            "_Win 95 Games".to_owned(),
            "_W95 Games".to_owned(),
            "_win 3.1 games".to_owned(),
            "games".to_owned(),
            "_a/_b".to_owned(),
        ];
        assert_eq!(
            browse_roots("/media/fat/_Win 3.1 Games", &windows),
            [
                "/media/fat/_Win 3.1 Games",
                "/media/fat/_Win 95 Games",
                "/media/fat/_W95 Games"
            ]
        );
        // on Main's USB root
        assert_eq!(
            browse_roots("/media/usb0/_Win 3.1 Games/", &windows[..1]),
            ["/media/usb0/_Win 3.1 Games", "/media/usb0/_Win 95 Games"]
        );
        // its <path> only
        assert!(browse_roots("/media/fat/_DOS Games", &[]).is_empty());
        assert!(browse_roots("/media/fat/_DOS Games", &["_DOS Games".to_owned()]).is_empty());
        assert!(browse_roots("/media/fat", &["games".to_owned()]).is_empty());
    }

    #[test]
    fn a_path_on_main_s_usb_root() {
        assert_eq!(
            on_main_root("/media/fat/_@Favorites", "/media/fat", "/media/usb0").as_deref(),
            Some("/media/usb0/_@Favorites")
        );
        assert_eq!(
            on_main_root("/media/fat", "/media/fat/", "/media/usb0/").as_deref(),
            Some("/media/usb0")
        );
        assert_eq!(
            on_main_root("/media/fatter", "/media/fat", "/media/usb0"),
            None
        );
        assert_eq!(
            on_main_root("/home/pi/roms", "/media/fat", "/media/usb0"),
            None
        );
    }
}
