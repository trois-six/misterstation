//! MiSTer mode: where a new favorite goes in Main_MiSTer's favorites.
//! Not an ES file (MiSTerStation addition, the owner's decision of
//! 2026-12-15: Degauss's choice of a place); the favorites themselves are
//! `mister::favorites`'s.
//!
//! When ES's favorite flag of a game is set from the UI (the favorite
//! action, the game menu, the metadata editor) and Main's favorites
//! folder has `_` folders, a menu offers the folder itself (first, under
//! the cursor: the default) and each of them, under Main's names; the
//! entry is written to the choice. Closing the menu without a choice
//! writes it to the folder itself, so that Main's favorites still follow
//! ES's flag. Without `_` folders, or when no entry is to be written (an
//! entry names the game already, no MGL equivalent, not MiSTer mode),
//! nothing is asked. The web API never asks (the folder itself).

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::file_data::FileDataRef;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::{core_browser, favorites};
use crate::core::gui_component::{self, GuiComponent};
use crate::core::locale::tr;
use crate::core::utils::string_util;
use crate::core::window;

/// ES's favorite flag of `game` changed from the UI: Main's favorites
/// follow, asking where a new entry goes when the favorites folder has
/// `_` folders ([`favorites::places_to_offer`]).
pub fn favorite_changed(game: &FileDataRef) {
    let places = favorites::places_to_offer(game);
    if places.is_empty() {
        favorites::favorite_changed(game);
        return;
    }

    let mut popup = GuiSettings::new(tr("FAVORITES FOLDER"));
    let popup_id = popup.id();
    // the choice, `None` the folder itself; written once, when the menu
    // closes (chosen or not)
    let chosen: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let pending = Rc::new(RefCell::new(Some(game.clone())));
    {
        let (chosen, pending) = (chosen.clone(), pending);
        popup.add_save_func(move || {
            if let Some(game) = pending.borrow_mut().take() {
                favorites::favorite_changed_in(&game, chosen.borrow().as_deref());
            }
        });
    }
    let root = std::iter::once(None).chain(places.into_iter().map(Some));
    for (i, place) in root.enumerate() {
        let label = core_browser::folder_name(place.as_deref().unwrap_or(favorites::FOLDER));
        let chosen = chosen.clone();
        popup.add_entry(
            &string_util::to_upper(label),
            false,
            Some(Rc::new(move || {
                chosen.borrow_mut().clone_from(&place);
                window::remove_gui(popup_id);
            })),
            false,
            i == 0,
        );
    }
    window::push_gui(gui_component::make(popup));
}
