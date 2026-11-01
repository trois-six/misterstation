//! Services the game list views call into that live in other modules
//! (Batocera's game menu, save states, media viewers, theme bindings).
//!
//! Not an ES file. Batocera's `ISimpleGameListView` calls `GuiGameOptions`,
//! `GuiSaveState`, `SaveStateRepository`, `GuiVideoViewer`,
//! `GuiImageViewer`, `GuiGameAchievements` and `BindingManager` directly;
//! here each of them registers itself once it exists, so the views build
//! without them and pay nothing until one is registered: each hook is a
//! thread-local `Option<Rc<...>>` read when its button or action is used
//! (one pointer test), never per frame.

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::file_data::FileDataRef;
use crate::core::gui_component::ComponentRef;
use crate::core::theme_data::BindingSource;

/// The media actions of Batocera's theme elements and game menu
/// (`onAction`: `video`, `manual`, `map`, `medias`, `cheevos`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaAction {
    /// `GuiVideoViewer::playVideo` of the game's `video`.
    Video,
    /// `GuiImageViewer::showPdf` of the game's `manual`.
    Manual,
    /// `GuiImageViewer::showImage` of the game's `map`.
    Map,
    /// `GuiImageViewer::showImages` of every media of the game.
    Medias,
    /// `GuiGameAchievements::show` of the game's `cheevosId`.
    Cheevos,
}

/// Batocera's save-state service, as the game list views use it.
pub trait SaveStates {
    /// `SaveStateRepository::isEnabled(game)`: the game's system and
    /// emulator support save states.
    fn is_enabled(&self, game: &FileDataRef) -> bool;
    /// `showSelectedGameSaveSnapshots`: opens the save-state picker of
    /// `game` (which launches the game with the chosen state).
    fn show(&self, game: &FileDataRef);
    /// `launchSelectedGame`'s save-state prompt: true when the service
    /// took over the launch (the game's `savestates` setting asks to pick
    /// a state first), false to launch the game normally.
    fn launch(&self, game: &FileDataRef) -> bool;
    /// `hasSaveStates(game)`, for the `md_savestate` elements and the
    /// `{game:hasSaveState}` binding.
    fn has_save_states(&self, game: &FileDataRef) -> bool;
}

/// Opens the game menu of a game.
pub type GameOptions = Rc<dyn Fn(&FileDataRef)>;

/// Shows a media of a game.
pub type MediaViewer = Rc<dyn Fn(&FileDataRef, MediaAction)>;

/// Updates the bound properties of a theme extra (and its children) for
/// the selected game: Batocera's `BindingManager::updateBindings(comp,
/// bindable)`.
pub type BindingsUpdater = Rc<dyn Fn(&ComponentRef, &dyn BindingSource)>;

#[derive(Default)]
struct Hooks {
    game_options: Option<GameOptions>,
    save_states: Option<Rc<dyn SaveStates>>,
    media: Option<MediaViewer>,
    bindings: Option<BindingsUpdater>,
}

thread_local! {
    static HOOKS: RefCell<Hooks> = RefCell::default();
}

/// Registers the game menu (Batocera's `GuiGameOptions`, feature G-1):
/// opened by a long press on A (or X, with `GameOptionsAtNorth`).
pub fn set_game_options(f: Option<GameOptions>) {
    HOOKS.with(|h| h.borrow_mut().game_options = f);
}

/// Registers the save-state service (Batocera's `SaveStateRepository` and
/// `GuiSaveState`).
pub fn set_save_states(s: Option<Rc<dyn SaveStates>>) {
    HOOKS.with(|h| h.borrow_mut().save_states = s);
}

/// Registers the media viewers (video, manual, map, all media,
/// achievements).
pub fn set_media_viewer(f: Option<MediaViewer>) {
    HOOKS.with(|h| h.borrow_mut().media = f);
}

/// Registers the component side of the theme bindings (V12).
pub fn set_bindings_updater(f: Option<BindingsUpdater>) {
    HOOKS.with(|h| h.borrow_mut().bindings = f);
}

/// The registered game menu.
pub fn game_options() -> Option<GameOptions> {
    HOOKS.with(|h| h.borrow().game_options.clone())
}

/// The registered save-state service.
pub fn save_states() -> Option<Rc<dyn SaveStates>> {
    HOOKS.with(|h| h.borrow().save_states.clone())
}

/// `SaveStateRepository::isEnabled(game)`: false without a service.
pub fn save_states_enabled(game: &FileDataRef) -> bool {
    save_states().is_some_and(|s| s.is_enabled(game))
}

/// `hasSaveStates(game)` of an enabled game: false without a service.
pub fn has_save_states(game: &FileDataRef) -> bool {
    save_states().is_some_and(|s| s.is_enabled(game) && s.has_save_states(game))
}

/// The registered media viewer.
pub fn media_viewer() -> Option<MediaViewer> {
    HOOKS.with(|h| h.borrow().media.clone())
}

/// The registered bindings updater.
pub fn bindings_updater() -> Option<BindingsUpdater> {
    HOOKS.with(|h| h.borrow().bindings.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hooks_are_empty_until_registered() {
        assert!(game_options().is_none());
        assert!(save_states().is_none());
        assert!(media_viewer().is_none());
        assert!(bindings_updater().is_none());

        set_game_options(Some(Rc::new(|_| {})));
        assert!(game_options().is_some());
        set_game_options(None);
        assert!(game_options().is_none());
    }
}
