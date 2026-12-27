//! The lists of a game's versions (Batocera's
//! `ViewController::showVersionSelector` and the DEFAULT VERSION entry of
//! its `GuiGameOptions`), re-implemented from their behavior: each version
//! by name, its badges under it (favorite, region, save states,
//! achievements), the default one first.
//!
//! Which versions a game has: `file_data::versions`.

use std::rc::Rc;

use crate::app::file_data::FileDataRef;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::views::gamelist::game_name_formatter::version_badges;
use crate::core::gui_component::{self, GuiComponent};
use crate::core::locale::tr;
use crate::core::window;

/// Batocera's `getVersionLabel`: the name of the version's metadata, else
/// of its file.
pub fn version_label(version: &FileDataRef) -> String {
    let source = version.get_source_file_data();
    let name = source.metadata.borrow().get("name").to_owned();
    if name.is_empty() {
        source.get_display_name()
    } else {
        name
    }
}

/// Lists the versions of `game` under `title`; `chosen` gets the one
/// picked, once the list is closed.
fn open(title: &str, game: &FileDataRef, chosen: impl Fn(&FileDataRef) + 'static) {
    let chosen: Rc<dyn Fn(&FileDataRef)> = Rc::new(chosen);
    let versions = game.get_versions();
    let Some(shown) = versions.first() else {
        return;
    };
    let mut menu = GuiSettings::new(title);
    menu.set_subtitle(&version_label(shown));
    let id = menu.id();
    for version in &versions {
        let (picked, chosen) = (version.clone(), chosen.clone());
        menu.add_with_description(
            &version_label(version),
            &version_badges(version),
            None,
            Some(Rc::new(move || {
                let (picked, chosen) = (picked.clone(), chosen.clone());
                window::remove_gui(id);
                // the list is handling this input
                window::defer(move || chosen(&picked));
            })),
            false,
            false,
        );
    }
    window::push_gui(gui_component::make(menu));
}

/// SELECT VERSION, at the launch of a game with ASK WHICH VERSION TO
/// LAUNCH.
pub fn select_version(game: &FileDataRef, launch: impl Fn(&FileDataRef) + 'static) {
    open(tr("SELECT VERSION"), game, launch);
}

/// DEFAULT VERSION, from the game menu: the version picked becomes the one
/// shown, launched and edited for the game.
pub fn choose_default_version(game: &FileDataRef, chosen: impl Fn(&FileDataRef) + 'static) {
    let group = game.clone();
    open(tr("DEFAULT VERSION"), game, move |version: &FileDataRef| {
        group.set_default_version(version);
        chosen(version);
    });
}
