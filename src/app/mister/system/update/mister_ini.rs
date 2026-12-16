//! The `MiSTer.ini` lines a reviewed optional database needs
//! (`catalog::INI_EDITS`: the RetroAchievements cores' `[RA_*]
//! main=MiSTer_RA`), written and removed as Update_All's `mister_ini_add`
//! and `mister_ini_del` do, with the system menus' INI writer
//! (`system::ini::IniFile`: every other byte kept, the previous file kept
//! as `MiSTer.ini.bak`, an atomic write, a file changed meanwhile
//! refused).
//!
//! * Add: each line is set in its section (an existing value replaced, a
//!   missing section added at the end of the file), except a `main=`
//!   already naming another Main that exists (Degauss's
//!   `degauss/MiSTer_RA_Degauss`, which its users put in that section
//!   instead): kept, as Degauss asks. Update_All replaces it.
//! * Remove: each line still holding the value is removed, and its
//!   section when nothing else is left in it; another value is kept.
//!
//! Cost: only when such a database is added or removed: one read and, when
//! something changes, two small writes of `MiSTer.ini` (about 20 KB).

use std::path::Path;

use super::catalog::IniEdit;
use crate::app::mister::system::ini::{IniError, IniFile};

/// Whether the Main `value` (Main's `getFullPath`: relative to Main's
/// root, the folder of `ini`) exists.
fn main_exists(ini: &Path, value: &str) -> bool {
    let path = Path::new(value);
    if path.is_absolute() {
        path.is_file()
    } else {
        ini.parent().is_some_and(|root| root.join(path).is_file())
    }
}

/// Writes `edits` to `ini` (see the module documentation). Returns whether
/// the file changed.
///
/// # Errors
///
/// The file cannot be read, holds what the editor refuses, was changed
/// meanwhile, or cannot be written; nothing is written then.
pub fn add(ini: &Path, edits: &[IniEdit]) -> Result<bool, IniError> {
    if edits.is_empty() {
        return Ok(false);
    }
    let mut file = IniFile::open(ini)?;
    for &(section, key, value) in edits {
        if let Some(current) = file.doc.get(section, key)
            && key.eq_ignore_ascii_case("main")
            && !current.eq_ignore_ascii_case(value)
            && main_exists(ini, &current)
        {
            log::info!("MiSTer.ini: [{section}] keeps main={current} (not {value})");
            continue;
        }
        file.doc.set(section, key, value)?;
    }
    file.save()
}

/// Removes `edits` from `ini` (see the module documentation). Returns
/// whether the file changed.
///
/// # Errors
///
/// As [`add`]. A missing file changes nothing.
pub fn remove(ini: &Path, edits: &[IniEdit]) -> Result<bool, IniError> {
    if edits.is_empty() || !ini.exists() {
        return Ok(false);
    }
    let mut file = IniFile::open(ini)?;
    for &(section, key, value) in edits {
        file.doc.remove_value(section, key, value)?;
    }
    file.save()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RA: &[IniEdit] = &[("RA_*", "main", "MiSTer_RA")];

    #[test]
    fn the_section_is_added_and_removed() {
        let t = tempfile::tempdir().unwrap();
        let ini = t.path().join("MiSTer.ini");
        std::fs::write(&ini, "[MiSTer]\nvideo_mode=8\n").unwrap();
        assert!(add(&ini, RA).unwrap());
        assert_eq!(
            std::fs::read_to_string(&ini).unwrap(),
            "[MiSTer]\nvideo_mode=8\n\n[RA_*]\nmain=MiSTer_RA\n"
        );
        // the previous file is kept
        assert_eq!(
            std::fs::read_to_string(t.path().join("MiSTer.ini.bak")).unwrap(),
            "[MiSTer]\nvideo_mode=8\n"
        );
        assert!(!add(&ini, RA).unwrap());
        assert!(remove(&ini, RA).unwrap());
        assert_eq!(
            std::fs::read_to_string(&ini).unwrap(),
            "[MiSTer]\nvideo_mode=8\n"
        );
        assert!(!remove(&t.path().join("none.ini"), RA).unwrap());
    }

    #[test]
    fn another_existing_ra_main_is_kept() {
        let t = tempfile::tempdir().unwrap();
        let ini = t.path().join("MiSTer.ini");
        let text = "[MiSTer]\n\n[RA_*]\nmain=degauss/MiSTer_RA_Degauss\n";
        std::fs::write(&ini, text).unwrap();
        // missing: replaced, as Update_All does
        assert!(add(&ini, RA).unwrap());
        assert!(
            std::fs::read_to_string(&ini)
                .unwrap()
                .contains("main=MiSTer_RA\n")
        );
        std::fs::write(&ini, text).unwrap();
        std::fs::create_dir(t.path().join("degauss")).unwrap();
        std::fs::write(t.path().join("degauss/MiSTer_RA_Degauss"), b"").unwrap();
        assert!(!add(&ini, RA).unwrap());
        // and never removed
        assert!(!remove(&ini, RA).unwrap());
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), text);
    }
}
