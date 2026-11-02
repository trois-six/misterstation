//! Port of `es-app/src/views/gamelist`.

pub mod basic_game_list_view;
pub mod batocera_details;
pub mod detailed_game_list_view;
pub mod game_binding;
pub mod grid_game_list_view;
pub mod hooks;
pub mod i_game_list_view;
pub mod i_simple_game_list_view;
pub mod video_game_list_view;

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
