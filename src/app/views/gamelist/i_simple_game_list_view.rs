//! Port of `es-app/src/views/gamelist/ISimpleGameListView.{h,cpp}`.
//!
//! ES's class hierarchy (`IGameListView` ← `ISimpleGameListView` ←
//! `BasicGameListView` ← `DetailedGameListView` / `VideoGameListView`, and
//! `ISimpleGameListView` ← `GridGameListView`) is composition plus traits
//! here, like `IList`: [`ISimpleGameListView`] holds the data members, and
//! [`SimpleGameListView`] declares the virtual functions its code calls
//! (`populateList`, the quick system select buttons...) and provides that
//! code (`simple_on_theme_changed`, `simple_on_file_changed`,
//! `simple_input`). Each concrete view embeds the data and implements the
//! trait, so `self.populate_list(...)` in the shared code dispatches to the
//! concrete view like ES's virtual call.
//!
//! The text list's and the image grid's cursor-changed callbacks run while
//! the list is borrowed, so a view cannot run its `updateInfoPanel` from
//! them: the callback raises a flag and the view runs
//! [`SimpleGameListView::cursor_changed_hook`] right after each list
//! operation and after each child it updates or sends input to.

use std::cell::RefCell;
use std::rc::Rc;

use super::i_game_list_view::{self, IGameListView, add_child};
use crate::app::collection_system_manager;
use crate::app::file_data::{FileChangeType, FileDataRef, FileType};
use crate::app::views::ui_mode_controller;
use crate::app::views::view_controller;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::input_config::{Input, InputConfig};
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::sound::Sound;
use crate::core::theme_data::{ThemeData, theme_flags};
use crate::core::{scripting, settings, window};

/// `DESCRIPTION_SCROLL_DELAY`: five secs.
pub const DESCRIPTION_SCROLL_DELAY: i32 = 5 * 1000;

/// The data members of `IGameListView` and `ISimpleGameListView`.
pub struct ISimpleGameListView {
    pub base: GuiComponentBase,
    /// `IGameListView::mRoot`.
    pub root: FileDataRef,
    /// `IGameListView::mTheme`.
    pub theme: Rc<ThemeData>,

    pub header_text: Rc<RefCell<TextComponent>>,
    pub header_image: Rc<RefCell<ImageComponent>>,
    pub background: Rc<RefCell<ImageComponent>>,

    pub theme_extras: Vec<ComponentRef>,

    /// `std::stack<FileData*>`: the top is the last element.
    pub cursor_stack: Vec<FileDataRef>,
}

impl ISimpleGameListView {
    /// `ISimpleGameListView(window, root)` (and `IGameListView(window,
    /// root)`).
    pub fn new(root: &FileDataRef) -> Self {
        let mut s = Self {
            base: GuiComponentBase::new(),
            root: root.clone(),
            theme: Rc::new(ThemeData::new()),
            header_text: gui_component::make(TextComponent::new()),
            header_image: gui_component::make(ImageComponent::new()),
            background: gui_component::make(ImageComponent::new()),
            theme_extras: Vec::new(),
            cursor_stack: Vec::new(),
        };
        // IGameListView: setSize(screen); no onSizeChanged override
        s.base.set_size_raw(crate::core::math::Vec2::new(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        ));
        let size = s.base.size();

        {
            let mut t = s.header_text.borrow_mut();
            t.set_text("Logo Text");
            t.set_size(size.x, 0.0);
            t.set_position(0.0, 0.0, 0.0);
            t.set_horizontal_alignment(Alignment::Center);
            t.set_default_z_index(50.0);
        }

        {
            let mut i = s.header_image.borrow_mut();
            i.set_resize(0.0, size.y * 0.185);
            i.set_origin(0.5, 0.0);
            i.set_position(size.x / 2.0, 0.0, 0.0);
            i.set_default_z_index(50.0);
        }

        {
            let mut b = s.background.borrow_mut();
            b.set_resize(size.x, size.y);
            b.set_default_z_index(0.0);
        }

        add_child(&mut s.base, s.header_text.clone());
        add_child(&mut s.base, s.background.clone());
        s
    }
}

/// ISimpleGameListView's virtual functions and code (see the module
/// documentation).
pub trait SimpleGameListView: IGameListView {
    fn simple(&self) -> &ISimpleGameListView;
    fn simple_mut(&mut self) -> &mut ISimpleGameListView;

    /// `getQuickSystemSelectRightButton`.
    fn get_quick_system_select_right_button(&self) -> &'static str;
    /// `getQuickSystemSelectLeftButton`.
    fn get_quick_system_select_left_button(&self) -> &'static str;
    /// `populateList`.
    fn populate_list(&mut self, files: &[FileDataRef]);

    /// Runs what the list's cursor-changed callback asked for (ES calls it
    /// from inside the list). Nothing by default.
    fn cursor_changed_hook(&mut self) {}

    /// `GuiComponent::input` for the view: the children in order, until
    /// one consumes the input, with the cursor-changed hook after each.
    fn simple_input_children(&mut self, config: &InputConfig, input: Input) -> bool {
        let n = self.simple().base.children.len();
        for i in 0..n {
            let Some(c) = self.simple().base.children.get(i).cloned() else {
                break;
            };
            let consumed = c.borrow_mut().input(config, input);
            self.cursor_changed_hook();
            if consumed {
                return true;
            }
        }
        false
    }

    /// `GuiComponent::update`'s children for the view: each child after
    /// its info panel animations, followed by the cursor-changed hook.
    fn simple_update_children(&mut self, delta_time: i32) {
        let n = self.simple().base.children.len();
        for i in 0..n {
            let Some(c) = self.simple().base.children.get(i).cloned() else {
                break;
            };
            self.advance_component_animations(&c, delta_time);
            c.borrow_mut().update(delta_time);
            self.cursor_changed_hook();
        }
    }

    /// Advances the info panel animations of the components updated
    /// through `child` (see `i_game_list_view`). Nothing by default.
    fn advance_component_animations(&mut self, _child: &ComponentRef, _delta_time: i32) {}

    /// `ISimpleGameListView::onThemeChanged`.
    fn simple_on_theme_changed(&mut self, theme: &Rc<ThemeData>) {
        use theme_flags::ALL;
        let name = self.get_name();
        let s = self.simple_mut();
        s.background
            .borrow_mut()
            .apply_theme(theme, name, "background", ALL);
        s.header_image
            .borrow_mut()
            .apply_theme(theme, name, "logo", ALL);
        s.header_text
            .borrow_mut()
            .apply_theme(theme, name, "logoText", ALL);

        // Remove old theme extras
        for extra in std::mem::take(&mut s.theme_extras) {
            s.base.remove_child(&extra);
        }

        // Add new theme extras
        s.theme_extras = ThemeData::make_extras(theme, name);
        for extra in s.theme_extras.clone() {
            add_child(&mut s.base, extra);
        }

        if s.header_image.borrow().has_image() {
            s.base.remove_child(&gui_component::as_ref(&s.header_text));
            add_child(&mut s.base, s.header_image.clone());
        } else {
            add_child(&mut s.base, s.header_text.clone());
            s.base.remove_child(&gui_component::as_ref(&s.header_image));
        }
    }

    /// `ISimpleGameListView::onFileChanged`.
    fn simple_on_file_changed(&mut self, _file: &FileDataRef, _change: FileChangeType) {
        // we could be tricky here to be efficient;
        // but this shouldn't happen very often so we'll just always repopulate
        let cursor = self.get_cursor();
        if !cursor.is_place_holder() {
            let parent = cursor.get_parent().expect("the cursor has a parent");
            self.populate_list(&parent.get_children_list_to_display());
            self.set_cursor(&cursor, false);
        } else {
            let root = self.simple().root.clone();
            self.populate_list(&root.get_children_list_to_display());
            self.set_cursor(&cursor, false);
        }
    }

    /// `ISimpleGameListView::input`.
    fn simple_input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value != 0 {
            if config.is_mapped_to("a", input) {
                let cursor = self.get_cursor();
                if cursor.get_type() == FileType::Game {
                    Sound::get_from_theme(&self.get_theme(), self.get_name(), "launch").play();
                    self.launch(&cursor);
                } else {
                    // it's a folder
                    if !cursor.get_children().is_empty() {
                        self.simple_mut().cursor_stack.push(cursor.clone());
                        self.populate_list(&cursor.get_children_list_to_display());
                        let cursor = self.get_cursor();
                        self.set_cursor(&cursor, false);
                    }
                }

                return true;
            } else if config.is_mapped_to("b", input) {
                if let Some(top) = self.simple().cursor_stack.last().cloned() {
                    let parent = top.get_parent().expect("a folder has a parent");
                    self.populate_list(&parent.get_children_list_to_display());
                    self.set_cursor(&top, false);
                    self.simple_mut().cursor_stack.pop();
                    Sound::get_from_theme(&self.get_theme(), self.get_name(), "back").play();
                } else {
                    self.on_focus_lost();
                    let mut system_to_view = self.get_cursor().get_system();
                    if system_to_view.is_collection() {
                        system_to_view =
                            collection_system_manager::get_system_to_view(&system_to_view);
                    }
                    // the controller is dispatching this input to us
                    window::defer(move || {
                        view_controller::get().go_to_system_view(&system_to_view);
                    });
                }

                return true;
            } else if config.is_mapped_like(self.get_quick_system_select_right_button(), input) {
                if settings::get_bool("QuickSystemSelect") {
                    self.on_focus_lost();
                    window::defer(|| view_controller::get().go_to_next_game_list());
                    return true;
                }
            } else if config.is_mapped_like(self.get_quick_system_select_left_button(), input) {
                if settings::get_bool("QuickSystemSelect") {
                    self.on_focus_lost();
                    window::defer(|| view_controller::get().go_to_prev_game_list());
                    return true;
                }
            } else if config.is_mapped_to("x", input) {
                if self.simple().root.get_system().is_game_system() {
                    // go to random system game
                    let random_game = self.get_cursor().get_system().get_random_game();
                    if let Some(random_game) = random_game {
                        self.set_cursor(&random_game, false);
                    }
                    return true;
                }
            } else if config.is_mapped_to("y", input)
                && !ui_mode_controller::is_ui_mode_kid()
                && self.simple().root.get_system().is_game_system()
            {
                // The collection manager updates the views (this one
                // included) through the controller: toggle right after
                // this input. ES returns here when the toggle succeeds and
                // fires "game-select" otherwise; the event is fired then.
                let cursor = self.get_cursor();
                let system_name = self.simple().root.get_system().get_name().to_owned();
                window::defer(move || {
                    if !collection_system_manager::toggle_game_in_collection(&cursor) {
                        scripting::fire_event(
                            "game-select",
                            &[&system_name, cursor.get_path(), &cursor.get_name(), "input"],
                        );
                    }
                });
                return true;
            }
        }

        let cursor = self.get_cursor();
        let system = self.simple().root.get_system();
        // ES quirk: the root always has a system; the "NULL" branch is dead.
        scripting::fire_event(
            "game-select",
            &[
                system.get_name(),
                cursor.get_path(),
                &cursor.get_name(),
                "input",
            ],
        );
        let root = self.simple().root.clone();
        i_game_list_view::input(self, &root, config, input)
            || self.simple_input_children(config, input)
    }
}
