//! Port of `es-app/src/views/gamelist`.

pub mod basic_game_list_view;
pub mod batocera_details;
pub mod carousel_game_list_view;
pub mod detailed_game_list_view;
pub mod game_binding;
pub mod game_name_formatter;
pub mod grid_game_list_view;
pub mod hooks;
pub mod i_game_list_view;
pub mod i_simple_game_list_view;
pub mod name_tags;
pub mod video_game_list_view;

/// Batocera's `FileData::setSelectedGame` (X2, T1): the screen reader
/// says the game and the `game-selected` event is fired. The views call it
/// only while they are shown (`ISimpleGameListView::showing`).
pub fn set_selected_game(file: &crate::app::file_data::FileDataRef) {
    if crate::core::text_to_speech::is_enabled() {
        say_selected_game(file);
    }
    crate::core::scripting::fire_game_selected(
        file.get_source_file_data().get_system().get_name(),
        file.get_path(),
        &file.get_name(),
    );
}

/// The screen reader part of Batocera's `FileData::setSelectedGame` (T1):
/// the game's name, then its description, appended. Call it only while
/// `text_to_speech::is_enabled()`.
pub fn say_selected_game(file: &crate::app::file_data::FileDataRef) {
    use crate::core::text_to_speech::say;
    say(&file.get_name(), false);
    let desc = file.metadata.borrow().get("desc").to_owned();
    if !desc.is_empty() {
        say(&desc, true);
    }
}
