//! Port of `es-app/src/views/ViewController.{h,cpp}`. TODO: not ported yet
//! (wave 4b, views). The API below is the contract other modules code
//! against; the port keeps every signature.
//!
//! Design: ES reaches the controller through `ViewController::get()` from
//! everywhere, including code the controller itself is running (a gamelist
//! view's input calls `ViewController::get()->goToNextGameList()`). Here the
//! controller is shared as `Rc<ViewController>` and every method takes
//! `&self`: its state lives in per-field `Cell` / `RefCell`s whose borrows
//! never span a call into another component, so re-entrant calls are safe.
//! The window stack holds a thin `GuiComponent` that forwards to it.

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::file_data::{FileChangeType, FileDataRef};
use crate::app::system_data::SystemDataRef;
use crate::app::views::gamelist::i_game_list_view::IGameListViewRef;
use crate::app::views::system_view::SystemView;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::math::Vec3;

/// `ViewController::ViewMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Nothing,
    StartScreen,
    SystemSelect,
    GameList,
}

/// `ViewController::GameListViewType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameListViewType {
    Automatic,
    Basic,
    Detailed,
    Grid,
    Video,
}

/// `ViewController::State`.
#[derive(Clone)]
pub struct State {
    pub viewing: ViewMode,
    system: Option<SystemDataRef>,
}

impl State {
    /// `getSystem()`: only valid while viewing a gamelist or the system
    /// select (ES asserts).
    pub fn get_system(&self) -> SystemDataRef {
        assert!(matches!(
            self.viewing,
            ViewMode::GameList | ViewMode::SystemSelect
        ));
        self.system.clone().expect("state has a system")
    }
}

/// `class ViewController`.
pub struct ViewController {}

/// `ViewController::init(window)`.
pub fn init() {
    todo!("port ViewController::init")
}

/// `ViewController::get()`.
pub fn get() -> Rc<ViewController> {
    todo!("port ViewController::get")
}

/// `ViewController::get()->ReloadAndGoToStart()`.
pub fn reload_and_go_to_start() {
    get().reload_and_go_to_start();
}

impl ViewController {
    pub fn preload(&self) {
        todo!()
    }
    /// `reloadGameListView(IGameListView*, reloadTheme = false)`.
    pub fn reload_game_list_view(&self, _view: &IGameListViewRef, _reload_theme: bool) {
        todo!()
    }
    /// `reloadGameListView(SystemData*, reloadTheme = false)`.
    pub fn reload_game_list_view_for(&self, _system: &SystemDataRef, _reload_theme: bool) {
        todo!()
    }
    /// `reloadAll(themeChanged = false)`.
    pub fn reload_all(&self, _theme_changed: bool) {
        todo!()
    }
    pub fn go_to_next_game_list(&self) {
        todo!()
    }
    pub fn go_to_prev_game_list(&self) {
        todo!()
    }
    pub fn go_to_game_list(&self, _system: &SystemDataRef) {
        todo!()
    }
    pub fn go_to_system_view(&self, _system: &SystemDataRef) {
        todo!()
    }
    pub fn go_to_start(&self) {
        todo!()
    }
    /// `ReloadAndGoToStart`.
    pub fn reload_and_go_to_start(&self) {
        todo!()
    }
    pub fn on_file_changed(&self, _file: &FileDataRef, _change: FileChangeType) {
        todo!()
    }
    /// `launch(game, centerCameraOn = screen center)`.
    pub fn launch(&self, _game: &FileDataRef, _center_camera_on: Vec3) {
        todo!()
    }
    pub fn get_game_list_view_type(&self) -> GameListViewType {
        todo!()
    }
    pub fn get_state(&self) -> State {
        todo!()
    }
    pub fn get_help_prompts(&self) -> Vec<HelpPrompt> {
        todo!()
    }
    pub fn get_help_style(&self) -> HelpStyle {
        todo!()
    }
    pub fn get_game_list_view(&self, _system: &SystemDataRef) -> IGameListViewRef {
        todo!()
    }
    pub fn get_system_list_view(&self) -> Rc<RefCell<SystemView>> {
        todo!()
    }
    pub fn remove_game_list_view(&self, _system: &SystemDataRef) {
        todo!()
    }
}
