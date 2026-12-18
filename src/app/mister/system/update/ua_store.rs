//! Update_All's "select all" switches of its packs, in its store
//! (`Scripts/.config/update_all/update_all.json`, older versions
//! `update_all.json.zip`): with *Select All* on for a kind of pack
//! (`chipster6502_artwork_dbs_general_selector` for the boxes,
//! `..._screenshots_...`, `..._titles_...`, `ajgowans_manuals_...`), every
//! run of Update_All enables again each database of that kind that is not
//! enabled (`from_select_all_artwork_to_adding_new_artwork_dbs`), and its
//! settings screen turns the switch off when one of them is disabled
//! (`select_all_*`, `"action": "unapply"`). Removing such a database here
//! turns the switch off as Update_All's screen does, so that Update_All's
//! next run does not add it back.
//!
//! Only that member changes: the store is read with the updater's JSON
//! reader (member order kept) and written back as Update_All writes it
//! (`json.dump` with Python's defaults) to `update_all.json`, which
//! Update_All reads before the zipped one; nothing is written when the
//! switch is already off or there is no store (Update_All never ran:
//! its switches start off).
//!
//! Cost: nothing until a pack is removed; then one read of the store (a
//! few kilobytes) and at most one write.

use std::io;
use std::path::{Path, PathBuf};

use super::super::atomic;
use super::catalog::ARTWORK_DB_ID_PREFIX;
use super::json::{self, Json};
use super::store;

/// Update_All's store, relative to the SD card's root.
pub const UA_STORE: &str = "Scripts/.config/update_all/update_all.json";

/// Its older, zipped form (read when [`UA_STORE`] is missing).
pub const UA_STORE_ZIP: &str = "Scripts/.config/update_all/update_all.json.zip";

/// The id prefix of the manuals packs (Update_All's `MANUALS_DB_ID_PREFIX`).
const MANUALS_DB_ID_PREFIX: &str = "ajgowans/manualsdb-";

/// The "select all" switch of the kind of pack `id` (any case) is, `None`
/// for a database that is not a pack.
#[must_use]
pub fn selector(id: &str) -> Option<&'static str> {
    let id = id.to_lowercase();
    if let Some(rest) = id.strip_prefix(ARTWORK_DB_ID_PREFIX) {
        return Some(if rest.ends_with("-screenshots") {
            "chipster6502_artwork_screenshots_dbs_general_selector"
        } else if rest.ends_with("-titles") {
            "chipster6502_artwork_titles_dbs_general_selector"
        } else {
            "chipster6502_artwork_dbs_general_selector"
        });
    }
    id.starts_with(MANUALS_DB_ID_PREFIX)
        .then_some("ajgowans_manuals_dbs_general_selector")
}

/// The store to read under `root` (the SD card): `update_all.json`, else
/// the zipped one, else none.
fn store_path(root: &Path) -> Option<PathBuf> {
    [UA_STORE, UA_STORE_ZIP]
        .into_iter()
        .map(|p| root.join(p))
        .find(|p| p.is_file())
}

/// Database `id` was removed: turns off the "select all" switch of its
/// kind in Update_All's store under `root`. Returns whether the store was
/// changed.
///
/// # Errors
///
/// The store could not be read (not JSON, not an object) or written; it is
/// left as it was.
pub fn database_removed(root: &Path, id: &str) -> io::Result<bool> {
    let Some(key) = selector(id) else {
        return Ok(false);
    };
    let Some(path) = store_path(root) else {
        return Ok(false);
    };
    let mut store = store::load_json_file(&path)?;
    let Some(map) = store.as_obj_mut() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a JSON object", path.display()),
        ));
    };
    match map.get_mut(key) {
        Some(on @ Json::Bool(true)) => *on = Json::Bool(false),
        _ => return Ok(false),
    }
    atomic::write_atomic(
        &root.join(UA_STORE),
        json::to_python_string(&store).as_bytes(),
        None,
    )?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_of_each_kind() {
        assert_eq!(
            selector("chipster6502/artworkdb-SNES"),
            Some("chipster6502_artwork_dbs_general_selector")
        );
        assert_eq!(
            selector("chipster6502/artworkdb-snes-screenshots"),
            Some("chipster6502_artwork_screenshots_dbs_general_selector")
        );
        assert_eq!(
            selector("chipster6502/artworkdb-snes-titles"),
            Some("chipster6502_artwork_titles_dbs_general_selector")
        );
        assert_eq!(
            selector("ajgowans/manualsdb-nes"),
            Some("ajgowans_manuals_dbs_general_selector")
        );
        assert_eq!(selector("bios_db"), None);
    }

    #[test]
    fn only_that_switch_is_turned_off() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // no store: nothing written
        assert!(!database_removed(root, "chipster6502/artworkdb-snes").unwrap());
        assert!(!root.join(UA_STORE).exists());

        let path = root.join(UA_STORE);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // as Update_All's `json.dump` writes it
        let text = r#"{"migration_version": 12, "theme": "Blue \u00e9", "chipster6502_artwork_dbs_general_selector": true, "chipster6502_artwork_screenshots_dbs_general_selector": true, "chipster6502_artwork_titles_dbs_general_selector": false, "chipster6502_artwork_db_styles": {"chipster6502/artworkdb-snes": "box3d"}, "countdown_time": 15.5}"#;
        std::fs::write(&path, text).unwrap();
        // not a pack, a switch already off: unchanged
        assert!(!database_removed(root, "bios_db").unwrap());
        assert!(!database_removed(root, "chipster6502/artworkdb-snes-titles").unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        // a box pack: its switch, nothing else
        assert!(database_removed(root, "chipster6502/artworkdb-snes").unwrap());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            text.replacen(
                "\"chipster6502_artwork_dbs_general_selector\": true",
                "\"chipster6502_artwork_dbs_general_selector\": false",
                1
            )
        );
        // not JSON: an error, the file kept
        std::fs::write(&path, "{").unwrap();
        assert!(database_removed(root, "chipster6502/artworkdb-snes-screenshots").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
    }
}
