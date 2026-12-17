//! Per-folder screen rotation: not an ES file, re-implemented from the
//! behaviour of Degauss's Folder Options (its README; Degauss's code is
//! not used).
//!
//! A game list folder can be given its own SCREEN ROTATION (GAMELIST
//! OPTIONS, inside the folder): USE GLOBAL (the default), OFF, 90°
//! CLOCKWISE or 90° COUNTERCLOCKWISE. While that folder is open the whole
//! interface turns (for a monitor turned for vertical games); leaving it,
//! or going to a folder without a choice, brings back the global rotation
//! (ES's `ScreenRotate`, the command line's `--screenrotate`). As in
//! Degauss, a folder's choice is its own (no inheritance by its
//! sub-folders), it applies on re-entry and after a game, and it changes
//! neither the video mode nor the games.
//!
//! * Stored as Batocera stores a folder's options:
//!   `<system>.folder["<folder path>"].uirotation` (`0` to `3`, ES's
//!   quarter turns clockwise; absent for USE GLOBAL), in the system
//!   configuration (`es_settings.cfg`, `batocera.conf` on a Batocera
//!   installation).
//! * Applied by the main loop between two frames (`take_request`): the
//!   display is opened again turned (as when the screen is regained after
//!   a game), its screen size swapped for a quarter turn unless
//!   `ScreenWidth`/`ScreenHeight` are set, and the views rebuilt for that
//!   size, the folder kept open.
//! * Cost: one configuration lookup when a folder is entered or left, a
//!   cell read per frame; nothing else unless a folder has a rotation.

use std::cell::Cell;

use crate::app::file_data::FileDataRef;
use crate::app::views::view_controller;
use crate::core::locale::tr;
use crate::core::{renderer, settings, system_conf};

/// The key of a folder's rotation, after its configuration name.
pub const KEY: &str = "uirotation";

thread_local! {
    /// The rotation the main loop is asked to turn the display to.
    static REQUEST: Cell<Option<i32>> = const { Cell::new(None) };
}

/// The configuration key of `folder`'s rotation.
#[must_use]
pub fn config_key(folder: &FileDataRef) -> String {
    let path = folder.get_path().replace(['=', '#'], "");
    format!(
        "{}.folder[\"{path}\"].{KEY}",
        folder.get_system().get_name()
    )
}

/// The rotation chosen for `folder` (quarter turns clockwise), `None` for
/// USE GLOBAL.
#[must_use]
pub fn folder_rotation(folder: &FileDataRef) -> Option<i32> {
    match system_conf::get(&config_key(folder)).as_str() {
        v @ ("0" | "1" | "2" | "3") => v.parse().ok(),
        _ => None,
    }
}

/// Sets (or, with `None`, removes) `folder`'s rotation; the caller saves.
pub fn set_folder_rotation(folder: &FileDataRef, rotation: Option<i32>) {
    let value = rotation.map(|r| r.to_string()).unwrap_or_default();
    system_conf::set(&config_key(folder), &value);
}

/// The global rotation (`ScreenRotate`, set from the command line).
#[must_use]
pub fn global_rotation() -> i32 {
    settings::get_int("ScreenRotate")
}

/// The rotation wanted with `open` the folder open in the game list (none
/// at a system's top or in the system view).
#[must_use]
pub fn wanted(open: Option<&FileDataRef>) -> i32 {
    open.and_then(folder_rotation)
        .unwrap_or_else(global_rotation)
}

/// Asks the main loop to turn the display to what `open` wants, if it is
/// not turned so already.
pub fn apply_for(open: Option<&FileDataRef>) {
    let rotation = wanted(open);
    let request = (rotation != renderer::get_screen_rotate()).then_some(rotation);
    REQUEST.with(|r| r.set(request));
}

/// The rotation asked for since the last call, if any (the main loop).
pub fn take_request() -> Option<i32> {
    REQUEST.with(Cell::take)
}

/// After the display was opened again turned: the views rebuilt for its
/// size, and `open` (the folder open before) open again if the cursor's
/// restoring did not open it (a cursor on the `..` entry).
pub fn rebuild_views(open: Option<(crate::app::system_data::SystemDataRef, FileDataRef)>) {
    let vc = view_controller::get();
    vc.reload_all(true);
    let Some((system, folder)) = open else {
        return;
    };
    let view = vc.get_game_list_view(&system);
    if view.borrow().open_folder().as_ref() == Some(&folder) {
        return;
    }
    let first = folder.get_children().first().cloned();
    if let Some(first) = first {
        view.borrow_mut().set_cursor(&first, false);
    }
}

/// The SCREEN ROTATION choices: title and value (`""`: USE GLOBAL).
#[must_use]
pub fn choices() -> [(&'static str, &'static str); 4] {
    [
        (tr("USE GLOBAL"), ""),
        (tr("OFF"), "0"),
        (tr("90° CLOCKWISE"), "1"),
        (tr("90° COUNTERCLOCKWISE"), "3"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::views::view_controller::test_util::*;

    #[test]
    fn a_folder_s_own_rotation_or_the_global_one() {
        let env = setup();
        let system = add_system(&env, "mame", &["vert/a.nes", "vert/sub/b.nes", "c.nes"]);
        let root = system.get_root_folder().clone();
        let vert = root
            .get_children()
            .iter()
            .find(|f| f.get_name() == "vert")
            .cloned()
            .unwrap();
        let sub = vert
            .get_children()
            .iter()
            .find(|f| f.get_name() == "sub")
            .cloned()
            .unwrap();
        assert_eq!(
            config_key(&vert),
            format!("mame.folder[\"{}\"].uirotation", vert.get_path())
        );
        // USE GLOBAL by default
        assert_eq!(folder_rotation(&vert), None);
        assert_eq!(wanted(Some(&vert)), 0);
        assert_eq!(wanted(None), 0);

        set_folder_rotation(&vert, Some(1));
        assert_eq!(folder_rotation(&vert), Some(1));
        assert_eq!(wanted(Some(&vert)), 1);
        // no inheritance, the top keeps the global one
        assert_eq!(wanted(Some(&sub)), 0);
        assert_eq!(wanted(None), 0);
        settings::set_int("ScreenRotate", 2);
        assert_eq!(wanted(Some(&sub)), 2);
        assert_eq!(wanted(Some(&vert)), 1);
        settings::set_int("ScreenRotate", 0);

        // asked once, only when the screen is not turned so already
        assert_eq!(renderer::get_screen_rotate(), 0);
        apply_for(Some(&vert));
        assert_eq!(take_request(), Some(1));
        assert_eq!(take_request(), None);
        apply_for(Some(&vert));
        apply_for(None);
        assert_eq!(take_request(), None);

        set_folder_rotation(&vert, None);
        assert_eq!(folder_rotation(&vert), None);
        assert_eq!(system_conf::get(&config_key(&vert)), "");
    }
}
