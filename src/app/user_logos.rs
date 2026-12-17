//! The user's system and category images: not an ES file, re-implemented
//! from the behaviour of Degauss's `logos` folder (its README; Degauss's
//! code is not used).
//!
//! A picture in the `logos` folder of the configuration folder
//! (`~/.emulationstation/logos`, on MiSTer
//! `/media/fat/misterstation/.emulationstation/logos`, on a Batocera
//! installation `/userdata/system/configs/emulationstation/logos`), named
//! after a system (`snes.png`, `megadrive.jpg`), replaces that system's
//! logo: in the system carousel, and in the header of its game lists when
//! the theme shows a logo there. Every entry of the carousel is a system,
//! so a group (Batocera's `<group>`), an automatic collection (`all`,
//! `favorites`, `recent`) or a custom collection takes its picture the
//! same way, by its name: Degauss's category images.
//!
//! * names: the system's name, compared without case (FAT ignores it);
//!   `.png`, then `.jpg`, then `.jpeg` when several exist;
//! * cost: the folder is listed once (one `opendir`, which fails at once
//!   when it is absent: nothing else is read), at the first logo the
//!   system view makes, then kept until the views are reloaded (a theme
//!   change, F5); the pictures load like the theme's logos, when shown.
//!   Without the folder: one failed `open` per reload, no memory.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::core::paths;

/// The folder's name, in the configuration folder.
pub const FOLDER: &str = "logos";

/// The extensions read, in their order of preference.
const EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];

thread_local! {
    /// The listing of the folder: lower-case system name to picture path;
    /// `None` until read.
    static LOGOS: RefCell<Option<HashMap<String, String>>> = const { RefCell::new(None) };
}

/// The folder the pictures are read from.
#[must_use]
pub fn folder() -> String {
    paths::user_es() + "/" + FOLDER
}

/// The listing of `dir`: each picture's lower-case stem to its path, the
/// preferred extension winning; empty when `dir` cannot be read.
fn list(dir: &str) -> HashMap<String, String> {
    let mut found: HashMap<String, (usize, String)> = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return HashMap::new();
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some((stem, ext)) = name.rsplit_once('.') else {
            continue;
        };
        let ext = ext.to_ascii_lowercase();
        let Some(rank) = EXTENSIONS.iter().position(|e| *e == ext) else {
            continue;
        };
        if stem.is_empty() || name.starts_with('.') {
            continue;
        }
        let path = format!("{dir}/{name}");
        let key = stem.to_lowercase();
        match found.get(&key) {
            Some((best, _)) if *best <= rank => {}
            _ => {
                found.insert(key, (rank, path));
            }
        }
    }
    found.into_iter().map(|(k, (_, path))| (k, path)).collect()
}

/// The user's picture of the system `name`, if the folder has one (the
/// folder is listed at the first call since the last [`reset`]).
#[must_use]
pub fn find(name: &str) -> Option<String> {
    LOGOS.with(|logos| {
        let mut logos = logos.borrow_mut();
        let map = logos.get_or_insert_with(|| list(&folder()));
        if map.is_empty() {
            return None;
        }
        map.get(&name.to_lowercase()).cloned()
    })
}

/// Forgets the listing: the next [`find`] reads the folder again (the
/// views are being reloaded).
pub fn reset() {
    LOGOS.with(|logos| logos.borrow_mut().take());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempHome;

    #[test]
    fn pictures_named_after_the_systems() {
        let home = TempHome::new();
        reset();
        // no folder: nothing, and nothing kept
        assert_eq!(find("snes"), None);
        assert!(LOGOS.with(|l| l.borrow().as_ref().is_some_and(HashMap::is_empty)));

        let dir = home.es_dir().join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        for f in [
            "snes.png",
            "SNES.jpg",
            "MegaDrive.JPG",
            "favorites.jpeg",
            "favorites.jpg",
            "notes.txt",
            ".hidden.png",
            "noext",
        ] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        // the listing is kept until the views reload
        assert_eq!(find("megadrive"), None);
        reset();
        let path = |f: &str| Some(format!("{}/{f}", folder()));
        // .png before .jpg before .jpeg, without case
        assert_eq!(find("snes"), path("snes.png"));
        assert_eq!(find("Snes"), path("snes.png"));
        assert_eq!(find("megadrive"), path("MegaDrive.JPG"));
        // a collection, by its name
        assert_eq!(find("favorites"), path("favorites.jpg"));
        assert_eq!(find("notes"), None);
        assert_eq!(find("hidden"), None);
        assert_eq!(find(".hidden"), None);
        assert_eq!(find("noext"), None);
        reset();
    }
}
