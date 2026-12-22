//! The guns' order (LIGHTGUNS: GUN #1 to GUN #4, `gun_manager`) in the
//! cores: which gun Main_MiSTer makes player 1, 2...
//!
//! Main gives the players to the devices in the order their buttons are
//! first pressed after a core loads, unless `MiSTer.ini` names a player's
//! controller: `PLAYER_1_CONTROLLER` to `PLAYER_6_CONTROLLER`, a text
//! looked for in the device's id, sysfs path or map name (`input_cb`,
//! `cfg.player_controller`). Main reads the file when a core starts, with
//! the section named after the core's set name. A light gun launch has its
//! own set name (`PSX-Sinden`, `PSX-Gun`: `light_gun`), so its section
//! concerns no other game:
//!
//! ```ini
//! [PSX-Sinden]
//! PLAYER_1_CONTROLLER=/1-1.3/
//! PLAYER_2_CONTROLLER=/1-1.2/
//! ```
//!
//! A gun is named by its USB port, the folder of its device in its sysfs
//! path: two guns with the same USB ids are told apart. Lines of that form
//! are MiSTerStation's; a section where the user named a controller any
//! other way is left alone.
//!
//! Cost: nothing without an order chosen; with one, a light gun launch
//! reads the file (about 20 KB) and writes it (with its backup) only when
//! the guns or the order changed since that core's last launch.

use std::path::Path;

use super::ini::{IniDocument, IniError, IniFile, main_ini_path};
use super::{Roots, main_root_dir};
use crate::app::mister::light_gun;

/// The players the menu orders.
const PLAYERS: usize = crate::core::gun_manager::ORDERED_GUNS;

fn option(player: usize) -> String {
    format!("PLAYER_{}_CONTROLLER", player + 1)
}

/// Whether `value` is a USB port as this module writes it (`/1-1.2/`).
fn is_port(value: &str) -> bool {
    value
        .strip_prefix('/')
        .and_then(|v| v.strip_suffix('/'))
        .and_then(|v| v.split_once('-'))
        .is_some_and(|(bus, port)| {
            let number = |t: &str| !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit());
            number(bus) && port.split('.').all(number)
        })
}

/// Names the guns at `ports` (USB device folders, `1-1.2`; empty for a gun
/// without one) as players 1, 2... in `section`; the other players'
/// lines of this module are removed. Nothing changes when the user named a
/// controller in the section.
fn set_players(doc: &mut IniDocument, section: &str, ports: &[String]) -> Result<(), IniError> {
    let current: Vec<Vec<String>> = (0..PLAYERS)
        .map(|p| doc.get_list(section, &option(p)))
        .collect();
    if current.iter().flatten().any(|v| !is_port(v)) {
        log::info!("MiSTer: light gun: [{section}] names its own controllers, left as it is");
        return Ok(());
    }
    for (player, old) in current.iter().enumerate() {
        let wanted = ports
            .get(player)
            .map(|port| format!("/{port}/"))
            .filter(|value| is_port(value));
        if let Some(value) = wanted {
            doc.set_list(section, &option(player), &[&value])?;
        } else {
            for value in old {
                doc.remove_value(section, &option(player), value)?;
            }
        }
    }
    Ok(())
}

/// Opens the INI Main reads, applies `edit` and saves what changed.
fn edit_ini(roots: &Roots, edit: impl FnOnce(&mut IniDocument) -> Result<(), IniError>) {
    let Some(path) = main_ini_path(roots, &main_root_dir(roots)) else {
        return;
    };
    let result = IniFile::open(&path).and_then(|mut file| {
        edit(&mut file.doc)?;
        file.save()
    });
    if let Err(e) = result {
        log::warn!("MiSTer: light gun: the guns' order: {e}");
    }
}

/// Before a light gun launch under the set name `set`: the guns at `ports`
/// are its players, in order. A failure is logged and the launch goes on
/// (Main then gives the players in the order the guns shoot).
pub fn write(fat: &Path, set: &str, ports: &[String]) {
    let roots = Roots {
        media_fat: fat.to_path_buf(),
        ..Roots::system()
    };
    edit_ini(&roots, |doc| set_players(doc, set, ports));
}

/// The order was set back to AUTO: Main gives the players again.
pub fn clear(roots: &Roots) {
    edit_ini(roots, |doc| {
        for section in doc.sections() {
            if section.ends_with(light_gun::SUFFIX) || section.ends_with(light_gun::GUN_SUFFIX) {
                set_players(doc, &section, &[])?;
            }
        }
        Ok(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ports(ports: &[&str]) -> Vec<String> {
        ports.iter().map(|p| (*p).to_owned()).collect()
    }

    #[test]
    fn ports_are_told_from_the_user_s_values() {
        for port in ["/1-1/", "/1-1.2/", "/2-1.4.3/"] {
            assert!(is_port(port), "{port}");
        }
        for other in [
            "",
            "/",
            "//",
            "1-1.2",
            "/1-/",
            "/1-1./",
            "16c0:0f38",
            "usb-1.2",
        ] {
            assert!(!is_port(other), "{other}");
        }
    }

    #[test]
    fn the_guns_are_the_section_s_players() {
        let t = tempfile::tempdir().unwrap();
        let ini = t.path().join("MiSTer.ini");
        let before = "[MiSTer]\nvideo_mode=8\n\n[SNES-Gun]\nPLAYER_1_CONTROLLER=0079:0006\n";
        std::fs::write(&ini, before).unwrap();
        let read = || std::fs::read_to_string(&ini).unwrap();
        let players = |section: &str| {
            let doc = IniDocument::from_bytes(read().as_bytes()).unwrap();
            (0..PLAYERS)
                .flat_map(|p| doc.get_list(section, &option(p)))
                .collect::<Vec<_>>()
        };

        write(t.path(), "PSX-Sinden", &ports(&["1-1.3", "1-1.2"]));
        assert_eq!(players("PSX-Sinden"), ["/1-1.3/", "/1-1.2/"]);
        assert!(read().starts_with(before));
        // unchanged: not written again
        let backup = t.path().join("MiSTer.ini.bak");
        std::fs::remove_file(&backup).unwrap();
        write(t.path(), "PSX-Sinden", &ports(&["1-1.3", "1-1.2"]));
        assert!(!backup.exists());
        // one gun left: player 1
        write(t.path(), "PSX-Sinden", &ports(&["1-1.2"]));
        assert_eq!(players("PSX-Sinden"), ["/1-1.2/"]);
        // the user's own controllers win
        write(t.path(), "SNES-Gun", &ports(&["1-1.2"]));
        assert_eq!(players("SNES-Gun"), ["0079:0006"]);

        // back to AUTO
        let roots = Roots {
            media_fat: t.path().to_path_buf(),
            ..Roots::system()
        };
        clear(&roots);
        assert!(players("PSX-Sinden").is_empty());
        assert!(!read().contains("PSX-Sinden"));
        assert_eq!(players("SNES-Gun"), ["0079:0006"]);
    }
}
