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
//! Its box style of each pack (`chipster6502_artwork_db_styles`, by
//! database id, lowercase, and `chipster6502_artwork_default_style`, the
//! style of the databases without one; `box2d` when neither is a style it
//! knows: its `Config.artwork_style_for`) is read for GAME ARTWORK
//! DATABASES' style picker ([`artwork_styles`]): a box pack added here
//! starts from the style Update_All would give it.
//!
//! Cost: nothing until a pack is removed; then one read of the store (a
//! few kilobytes) and at most one write. GAME ARTWORK DATABASES reads it
//! once each time it opens (on the menus' worker); nothing otherwise.

use std::io;
use std::path::{Path, PathBuf};

use super::super::atomic;
use super::catalog::ARTWORK_DB_ID_PREFIX;
use super::json::{self, Json};
use super::store;
use crate::app::scrapers::mister_artwork_scraper::BOX_STYLES;

/// Update_All's store, relative to the SD card's root.
pub const UA_STORE: &str = "Scripts/.config/update_all/update_all.json";

/// Its older, zipped form (read when [`UA_STORE`] is missing).
pub const UA_STORE_ZIP: &str = "Scripts/.config/update_all/update_all.json.zip";

/// The id prefix of the manuals packs (Update_All's `MANUALS_DB_ID_PREFIX`).
const MANUALS_DB_ID_PREFIX: &str = "ajgowans/manualsdb-";

/// The member of Update_All's store with the style of each box pack.
const DB_STYLES: &str = "chipster6502_artwork_db_styles";

/// The member with the style of the packs without one.
const DEFAULT_STYLE: &str = "chipster6502_artwork_default_style";

/// Update_All's saved box styles ([`artwork_styles`]); empty when it never
/// ran.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtworkStyles {
    /// `chipster6502_artwork_default_style`, when it is a style.
    default: Option<&'static str>,
    /// `chipster6502_artwork_db_styles`: (lowercase id, style), the
    /// members that are a style.
    dbs: Vec<(String, &'static str)>,
}

impl ArtworkStyles {
    /// The box style Update_All gives the pack `db_id` (any case): its
    /// own, else the default one, else `box2d` (`artwork_style_for`).
    #[must_use]
    pub fn style_for(&self, db_id: &str) -> &'static str {
        let id = db_id.to_lowercase();
        self.dbs
            .iter()
            .find(|(d, _)| *d == id)
            .map(|(_, s)| *s)
            .or(self.default)
            .unwrap_or(BOX_STYLES[0])
    }
}

/// `value` when it is one of [`BOX_STYLES`] (Update_All's
/// `CHIPSTER6502_ARTWORK_STYLES`).
fn artwork_style(value: &Json) -> Option<&'static str> {
    let value = value.as_str()?;
    BOX_STYLES.into_iter().find(|s| *s == value)
}

/// Update_All's box styles in its store under `root` (the SD card), as its
/// `fill_config_with_local_store` reads them: values that are not a style
/// are skipped. No store: none.
///
/// # Errors
///
/// The store could not be read (not JSON, not an object).
pub fn artwork_styles(root: &Path) -> io::Result<ArtworkStyles> {
    let Some(path) = store_path(root) else {
        return Ok(ArtworkStyles::default());
    };
    let store = store::load_json_file(&path)?;
    let Some(map) = store.as_obj() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a JSON object", path.display()),
        ));
    };
    let dbs = map
        .get(DB_STYLES)
        .and_then(Json::as_obj)
        .map(|styles| {
            styles
                .iter()
                .filter_map(|(id, s)| Some((id.to_lowercase(), artwork_style(s)?)))
                .collect()
        })
        .unwrap_or_default();
    Ok(ArtworkStyles {
        default: map.get(DEFAULT_STYLE).and_then(artwork_style),
        dbs,
    })
}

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

    #[test]
    fn the_box_style_update_all_gives_a_pack() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // no store (Update_All never ran): 2D
        let none = artwork_styles(root).unwrap();
        assert_eq!(none, ArtworkStyles::default());
        assert_eq!(none.style_for("chipster6502/artworkdb-snes"), "box2d");

        let path = root.join(UA_STORE);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // its own style, else the default one; unknown values skipped
        std::fs::write(
            &path,
            r#"{"chipster6502_artwork_default_style": "mixrbv2", "chipster6502_artwork_db_styles": {"chipster6502/artworkdb-snes": "box3d", "chipster6502/artworkdb-nes": "box9d", "chipster6502/artworkdb-psx": 3}}"#,
        )
        .unwrap();
        let styles = artwork_styles(root).unwrap();
        assert_eq!(styles.style_for("chipster6502/artworkdb-SNES"), "box3d");
        assert_eq!(styles.style_for("chipster6502/artworkdb-nes"), "mixrbv2");
        assert_eq!(styles.style_for("chipster6502/artworkdb-psx"), "mixrbv2");
        assert_eq!(styles.style_for("chipster6502/artworkdb-gba"), "mixrbv2");
        // an unknown default: 2D
        std::fs::write(
            &path,
            r#"{"chipster6502_artwork_default_style": "none", "chipster6502_artwork_db_styles": {"chipster6502/artworkdb-snes": "box3d"}}"#,
        )
        .unwrap();
        let styles = artwork_styles(root).unwrap();
        assert_eq!(styles.style_for("chipster6502/artworkdb-snes"), "box3d");
        assert_eq!(styles.style_for("chipster6502/artworkdb-gba"), "box2d");
        // not JSON: an error
        std::fs::write(&path, "[").unwrap();
        assert!(artwork_styles(root).is_err());
    }
}
