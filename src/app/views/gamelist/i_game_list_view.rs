//! Port of `es-app/src/views/gamelist/IGameListView.{h,cpp}`. TODO: not
//! ported yet (wave 4b, views). The trait below is the contract other
//! modules (ViewController, CollectionSystemManager, GUIs) code against.

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::file_data::{FileChangeType, FileDataRef};
use crate::core::gui_component::GuiComponent;
use crate::core::theme_data::ThemeData;

/// `class IGameListView : public GuiComponent`: the pure virtual interface
/// plus `setTheme` / `getTheme`.
pub trait IGameListView: GuiComponent {
    fn on_file_changed(&mut self, file: &FileDataRef, change: FileChangeType);
    fn on_theme_changed(&mut self, theme: &Rc<ThemeData>);
    /// `setTheme`.
    fn set_theme(&mut self, theme: &Rc<ThemeData>);
    /// `getTheme`.
    fn get_theme(&self) -> Rc<ThemeData>;
    fn get_cursor(&mut self) -> FileDataRef;
    /// `setCursor(file, refreshListCursorPos = false)`.
    fn set_cursor(&mut self, file: &FileDataRef, refresh_list_cursor_pos: bool);
    fn get_viewport_top(&mut self) -> i32;
    fn set_viewport_top(&mut self, index: i32);
    /// `remove(game, deleteFile, refreshView = true)`.
    fn remove(&mut self, game: &FileDataRef, delete_file: bool, refresh_view: bool);
    fn get_name(&self) -> &'static str;
    fn launch(&mut self, game: &FileDataRef);
}

/// `std::shared_ptr<IGameListView>`. Code reachable from a view's own input
/// handler must not borrow that view again: go through `window::defer`.
pub type IGameListViewRef = Rc<RefCell<dyn IGameListView>>;
