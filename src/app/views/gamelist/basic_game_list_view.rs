//! Port of `es-app/src/views/gamelist/BasicGameListView.{h,cpp}`.
//!
//! [`BasicGameListView`] is both the "basic" view and the data the
//! detailed and video views derive from; its code is provided by
//! [`BasicGameListViewImpl`] so that the virtual calls it makes
//! (`getName`, `onFileChanged`, `setViewportTop`...) reach the derived view
//! (see `i_simple_game_list_view`).

use std::cell::RefCell;
use std::rc::Rc;

use super::i_game_list_view::{self, IGameListView, add_child};
use super::i_simple_game_list_view::{ISimpleGameListView, SimpleGameListView};
use crate::app::collection_system_manager;
use crate::app::components::text_list_component::{REFRESH_LIST_CURSOR_POS, TextListComponent};
use crate::app::file_data::{FileChangeType, FileData, FileDataRef, FileType};
use crate::app::system_data;
use crate::app::views::ui_mode_controller;
use crate::app::views::view_controller;
use crate::core::components::i_list::IListComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{Transform, Vec3};
use crate::core::renderer;
use crate::core::theme_data::{ThemeData, theme_flags};
use crate::core::utils::file_system_util;
use crate::core::{settings, window};

/// `TextListComponent<FileData*>`.
pub type FileList = TextListComponent<FileDataRef>;

/// `class BasicGameListView : public ISimpleGameListView`.
pub struct BasicGameListView {
    pub simple: ISimpleGameListView,
    pub list: Rc<RefCell<FileList>>,
}

impl BasicGameListView {
    /// `BasicGameListView(window, root)`.
    pub fn new(root: &FileDataRef) -> Self {
        let mut v = Self {
            simple: ISimpleGameListView::new(root),
            list: gui_component::make(FileList::new()),
        };
        let size = v.simple.base.size();
        {
            let mut list = v.list.borrow_mut();
            list.set_size(size.x, size.y * 0.8);
            list.set_position(0.0, size.y * 0.2, 0.0);
            list.set_default_z_index(20.0);
            list.set_favorite_indicator_callback(Some(Box::new(|file: &FileDataRef| {
                file.get_type() == FileType::Game
                    && file.metadata.borrow().get("favorite") == "true"
            })));
        }
        add_child(&mut v.simple.base, v.list.clone());

        v.populate_list(&root.get_children_list_to_display());
        v
    }
}

/// `BasicGameListView`'s code, shared with the views deriving from it.
pub trait BasicGameListViewImpl: SimpleGameListView {
    fn basic(&self) -> &BasicGameListView;
    fn basic_mut(&mut self) -> &mut BasicGameListView;

    /// `BasicGameListView::onThemeChanged`.
    fn basic_on_theme_changed(&mut self, theme: &Rc<ThemeData>) {
        self.simple_on_theme_changed(theme);
        let name = self.get_name();
        self.basic()
            .list
            .borrow_mut()
            .apply_theme(theme, name, "gamelist", theme_flags::ALL);

        self.basic_mut().simple.base.sort_children();
    }

    /// `BasicGameListView::onFileChanged`.
    fn basic_on_file_changed(&mut self, file: &FileDataRef, change: FileChangeType) {
        if change == FileChangeType::FileMetadataChanged {
            // might switch to a detailed view
            view_controller::get().request_reload_game_list_view(self.id(), false);
            return;
        }

        self.simple_on_file_changed(file, change);
    }

    /// `BasicGameListView::populateList`.
    fn basic_populate_list(&mut self, files: &[FileDataRef]) {
        self.basic().list.borrow_mut().clear();
        self.cursor_changed_hook();
        let full_name = self
            .basic()
            .simple
            .root
            .get_system()
            .get_full_name()
            .to_owned();
        self.basic()
            .simple
            .header_text
            .borrow_mut()
            .set_text(&full_name);
        if !files.is_empty() {
            let mut list = self.basic().list.borrow_mut();
            for it in files {
                list.add(
                    &it.get_name(),
                    it.clone(),
                    u32::from(it.get_type() == FileType::Folder),
                );
            }
        } else {
            self.add_placeholder();
        }
    }

    /// `BasicGameListView::getCursor`.
    fn basic_get_cursor(&mut self) -> FileDataRef {
        self.basic().list.borrow().get_selected().clone()
    }

    /// `BasicGameListView::setCursor`.
    fn basic_set_cursor(&mut self, cursor: &FileDataRef, refresh_list_cursor_pos: bool) {
        if refresh_list_cursor_pos {
            self.set_viewport_top(REFRESH_LIST_CURSOR_POS);
        }

        let not_in_list = !self.basic().list.borrow_mut().set_cursor(cursor);
        self.cursor_changed_hook();
        if !refresh_list_cursor_pos && not_in_list && !cursor.is_place_holder() {
            let parent = cursor.get_parent().expect("the cursor has a parent");
            self.populate_list(&parent.get_children_list_to_display());
            // this extra call is needed iff a system has games organized in folders
            // and the cursor is focusing a game in a folder
            if parent.get_type() == FileType::Folder {
                self.basic().list.borrow_mut().set_cursor(cursor);
                self.cursor_changed_hook();
            }

            // update our cursor stack in case our cursor just got set to some folder we weren't in before
            let stack = &mut self.basic_mut().simple;
            if stack.cursor_stack.last() != Some(&parent) {
                let mut tmp = Vec::new();
                let mut ptr = Some(parent);
                while let Some(p) = ptr {
                    if p == stack.root {
                        break;
                    }
                    ptr = p.get_parent();
                    tmp.push(p);
                }

                // flip the stack and put it in mCursorStack
                stack.cursor_stack.clear();
                while let Some(p) = tmp.pop() {
                    stack.cursor_stack.push(p);
                }
            }
        }
    }

    /// `BasicGameListView::setViewportTop`.
    fn basic_set_viewport_top(&mut self, index: i32) {
        self.basic().list.borrow_mut().set_viewport_top(index);
    }

    /// `BasicGameListView::getViewportTop`.
    fn basic_get_viewport_top(&mut self) -> i32 {
        self.basic().list.borrow().get_viewport_top()
    }

    /// `BasicGameListView::addPlaceholder`.
    fn add_placeholder(&mut self) {
        // empty list - add a placeholder
        let system = self.basic().simple.root.get_system();
        let placeholder = FileData::new(
            FileType::Placeholder,
            "<No Entries Found>",
            system.get_system_env_data(),
            &system,
        );
        let name = placeholder.get_name();
        let color = u32::from(placeholder.get_type() == FileType::Placeholder);
        self.basic()
            .list
            .borrow_mut()
            .add(&name, placeholder, color);
    }

    /// `BasicGameListView::launch`: the controller hides this view first,
    /// so the launch starts right after the current input.
    fn basic_launch(&mut self, game: &FileDataRef) {
        let game = game.clone();
        let center = Vec3::new(
            renderer::get_screen_width() as f32 / 2.0,
            renderer::get_screen_height() as f32 / 2.0,
            0.0,
        );
        window::defer(move || view_controller::get().launch(&game, center));
    }

    /// `BasicGameListView::remove`.
    fn basic_remove(&mut self, game: &FileDataRef, delete_file: bool, refresh_view: bool) {
        if delete_file {
            // actually delete the file on the filesystem (Batocera, G-3: with
            // the files of a multi-disc game, or the folder of a directory game)
            game.delete_game_files();

            // we want to delete related/scraped files, but check first if resources are shared with another game
            let mut keep_video = game.get_video_path().is_empty();
            let mut keep_marquee = game.get_marquee_path().is_empty();
            let mut keep_thumbnail = game.get_thumbnail_path().is_empty();
            let mut keep_image = game.get_image_path().is_empty();

            for system in system_data::system_vector() {
                // skip checking if we determined we need to keep the resources
                if keep_video && keep_marquee && keep_image && keep_thumbnail {
                    break;
                }

                if !system.is_game_system() || system.is_collection() {
                    continue;
                }

                for entry in system.get_root_folder().get_children().iter() {
                    if entry == game {
                        // skip the game's own entry
                        continue;
                    }

                    if !keep_video && (game.get_video_path() == entry.get_video_path()) {
                        keep_video = true;
                    }

                    if !keep_marquee && (game.get_marquee_path() == entry.get_marquee_path()) {
                        keep_marquee = true;
                    }

                    // Thumbnail/Image can be used inter-changeably, so check for both in game's resources
                    if !keep_thumbnail
                        && (game.get_thumbnail_path() == entry.get_thumbnail_path()
                            || game.get_thumbnail_path() == entry.get_image_path())
                    {
                        keep_thumbnail = true;
                    }

                    if !keep_image
                        && (game.get_image_path() == entry.get_image_path()
                            || game.get_image_path() == entry.get_thumbnail_path())
                    {
                        keep_image = true;
                    }
                }
            }

            // delete the resources that are not shared
            if !keep_video {
                file_system_util::remove_file(&game.get_video_path());
            }
            if !keep_image {
                file_system_util::remove_file(&game.get_image_path());
            }
            if !keep_thumbnail {
                file_system_util::remove_file(&game.get_thumbnail_path());
            }
            if !keep_marquee {
                file_system_util::remove_file(&game.get_marquee_path());
            }
        }
        let parent = game.get_parent().expect("a game has a parent");
        if self.get_cursor() == *game {
            // Select next element in list, or prev if none
            let siblings: Vec<FileDataRef> = parent.get_children_list_to_display().clone();
            if let Some(game_pos) = siblings.iter().position(|s| s == game) {
                if (game_pos + 1) < siblings.len() {
                    self.set_cursor(&siblings[game_pos + 1], false);
                } else if game_pos > 1 {
                    // ES quirk: `gamePos > 1`, so the first game is never
                    // selected when the second (and last) one is removed.
                    self.set_cursor(&siblings[game_pos - 1], false);
                }
            }
        }
        self.basic().list.borrow_mut().remove(game);
        self.cursor_changed_hook();
        if self.basic().list.borrow().size() == 0 {
            self.add_placeholder();
        }
        game.destroy(); // remove before repopulating (removes from parent)
        if refresh_view {
            self.on_file_changed(&parent, FileChangeType::FileRemoved); // update the view, with game removed
        }
    }

    /// `BasicGameListView::getHelpPrompts`.
    fn basic_get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts: Vec<HelpPrompt> = Vec::new();

        if settings::get_bool("QuickSystemSelect") {
            prompts.push(("left/right".to_owned(), "system".to_owned()));
        }
        prompts.push(("up/down".to_owned(), "choose".to_owned()));
        prompts.push(("a".to_owned(), "launch".to_owned()));
        prompts.push(("b".to_owned(), "back".to_owned()));
        if !ui_mode_controller::is_ui_mode_kid() {
            prompts.push(("select".to_owned(), "options".to_owned()));
        }
        let system = self.basic().simple.root.get_system();
        if system.is_game_system() {
            prompts.push(("x".to_owned(), "random".to_owned()));
        }
        if system.is_game_system() && !ui_mode_controller::is_ui_mode_kid() {
            let prompt = collection_system_manager::get_editing_collection();
            prompts.push(("y".to_owned(), prompt));
        }
        prompts
    }

    /// `BasicGameListView::onFocusLost`.
    fn basic_on_focus_lost(&mut self) {
        self.basic().list.borrow_mut().stop_scrolling(true);
        self.cursor_changed_hook();
    }
}

impl BasicGameListViewImpl for BasicGameListView {
    fn basic(&self) -> &BasicGameListView {
        self
    }
    fn basic_mut(&mut self) -> &mut BasicGameListView {
        self
    }
}

impl SimpleGameListView for BasicGameListView {
    fn simple(&self) -> &ISimpleGameListView {
        &self.simple
    }
    fn simple_mut(&mut self) -> &mut ISimpleGameListView {
        &mut self.simple
    }
    fn get_quick_system_select_right_button(&self) -> &'static str {
        "right"
    }
    fn get_quick_system_select_left_button(&self) -> &'static str {
        "left"
    }
    fn populate_list(&mut self, files: &[FileDataRef]) {
        self.basic_populate_list(files);
    }
}

impl IGameListView for BasicGameListView {
    fn on_file_changed(&mut self, file: &FileDataRef, change: FileChangeType) {
        self.basic_on_file_changed(file, change);
    }
    fn on_theme_changed(&mut self, theme: &Rc<ThemeData>) {
        self.basic_on_theme_changed(theme);
    }
    fn set_theme(&mut self, theme: &Rc<ThemeData>) {
        self.simple.theme = theme.clone();
        self.on_theme_changed(theme);
    }
    fn get_theme(&self) -> Rc<ThemeData> {
        self.simple.theme.clone()
    }
    fn get_cursor(&mut self) -> FileDataRef {
        self.basic_get_cursor()
    }
    fn set_cursor(&mut self, file: &FileDataRef, refresh_list_cursor_pos: bool) {
        self.basic_set_cursor(file, refresh_list_cursor_pos);
    }
    fn get_viewport_top(&mut self) -> i32 {
        self.basic_get_viewport_top()
    }
    fn set_viewport_top(&mut self, index: i32) {
        self.basic_set_viewport_top(index);
    }
    fn remove(&mut self, game: &FileDataRef, delete_file: bool, refresh_view: bool) {
        self.basic_remove(game, delete_file, refresh_view);
    }
    fn get_name(&self) -> &'static str {
        "basic"
    }
    fn launch(&mut self, game: &FileDataRef) {
        self.basic_launch(game);
    }
}

impl GuiComponent for BasicGameListView {
    fn base(&self) -> &GuiComponentBase {
        &self.simple.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.simple.base
    }
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.simple_input(config, input)
    }
    fn update(&mut self, delta_time: i32) {
        self.simple.base.update_self(delta_time);
        self.simple_update_children(delta_time);
    }
    fn render(&mut self, parent_trans: &Transform) {
        i_game_list_view::render(self, parent_trans);
    }
    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.basic_get_help_prompts()
    }
    fn get_help_style(&mut self) -> HelpStyle {
        i_game_list_view::get_help_style(&self.simple.theme, self.get_name())
    }
    fn on_focus_lost(&mut self) {
        self.basic_on_focus_lost();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::system_data::SystemDataRef;
    use crate::app::views::view_controller::test_util::*;

    fn names(v: &BasicGameListView) -> Vec<String> {
        v.list
            .borrow()
            .entries()
            .iter()
            .map(|e| e.name.clone())
            .collect()
    }

    fn view(system: &SystemDataRef) -> BasicGameListView {
        let mut v = BasicGameListView::new(system.get_root_folder());
        v.set_theme(&system.get_theme());
        v
    }

    #[test]
    fn populates_with_folders_and_a_placeholder() {
        let env = setup();
        // ES's folder navigation: folders shown, in the sort order
        crate::app::file_data::use_es_folder_display_for_tests();
        let s = add_system(&env, "nes", &["b.nes", "a.nes", "sub/c.nes"]);
        let empty = add_system(&env, "retropie", &[]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let v = view(&s);
        assert_eq!(names(&v), ["a", "b", "sub"]);
        let colors: Vec<u32> = v
            .list
            .borrow()
            .entries()
            .iter()
            .map(|e| e.data.color_id)
            .collect();
        assert_eq!(colors, [0, 0, 1]);
        assert_eq!(v.simple.header_text.borrow().text(), "nes full");
        assert_eq!(v.get_name(), "basic");

        let mut e = view(&empty);
        assert_eq!(names(&e), ["<No Entries Found>"]);
        assert!(e.get_cursor().is_place_holder());
        // not a game system: no random / collection prompts
        let prompts = e.get_help_prompts();
        let buttons: Vec<&str> = prompts.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(buttons, ["left/right", "up/down", "a", "b", "select"]);
    }

    #[test]
    fn folders_push_and_pop_the_cursor_stack() {
        let env = setup();
        // ES's folder navigation: folders shown, in the sort order
        crate::app::file_data::use_es_folder_display_for_tests();
        let s = add_system(
            &env,
            "nes",
            &["a.nes", "sub/c.nes", "sub/d.nes", "sub/deep/e.nes"],
        );
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        let config = keyboard();
        assert_eq!(names(&v), ["a", "sub"]);
        let sub = s.get_root_folder().get_children()[1].clone();
        v.set_cursor(&sub, false);

        // a: enter the folder
        assert!(v.input(&config, key("a", 1)));
        assert_eq!(names(&v), ["c", "d", "deep"]);
        assert!(v.simple.cursor_stack == [sub.clone()]);

        // b: back to the parent, on the folder
        assert!(v.input(&config, key("b", 1)));
        assert_eq!(names(&v), ["a", "sub"]);
        assert!(v.get_cursor() == sub);
        assert!(v.simple.cursor_stack.is_empty());

        // setting the cursor on a game deep in folders rebuilds the stack
        let deep = sub.get_children()[2].clone();
        let e = deep.get_children()[0].clone();
        v.set_cursor(&e, false);
        assert_eq!(names(&v), ["e"]);
        assert!(v.get_cursor() == e);
        assert!(v.simple.cursor_stack == [sub.clone(), deep.clone()]);

        // b twice: back up to the root
        v.input(&config, key("b", 1));
        assert_eq!(names(&v), ["c", "d", "deep"]);
        assert!(v.get_cursor() == deep);
        v.input(&config, key("b", 1));
        assert_eq!(names(&v), ["a", "sub"]);
    }

    #[test]
    fn remove_selects_the_next_game() {
        let env = setup();
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        let children = s.get_root_folder().get_children().clone();
        v.set_cursor(&children[1], false);
        v.remove(&children[1], true, true);
        assert_eq!(names(&v), ["a", "c"]);
        assert!(v.get_cursor() == children[2]);
        assert!(!std::path::Path::new(children[1].get_path()).exists());
        assert_eq!(s.get_root_folder().get_children().len(), 2);

        // ES quirk: removing the second (and last) of two games does not
        // select the first one (`gamePos > 1`)
        v.remove(&children[2], false, true);
        assert_eq!(names(&v), ["a"]);
        v.remove(&children[0], false, true);
        assert_eq!(names(&v), ["<No Entries Found>"]);
    }

    #[test]
    fn random_game_and_viewport() {
        let env = setup();
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        assert!(v.input(&keyboard(), key("x", 1)));
        assert_eq!(v.get_cursor().get_type(), FileType::Game);
        v.set_viewport_top(2);
        assert_eq!(v.get_viewport_top(), 2);
        let first = s.get_root_folder().get_children()[0].clone();
        v.set_cursor(&first, true);
        assert_eq!(v.get_viewport_top(), REFRESH_LIST_CURSOR_POS);
        assert!(v.get_cursor() == first);
    }
}
