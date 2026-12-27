//! Port of `es-app/src/views/gamelist/BasicGameListView.{h,cpp}`.
//!
//! [`BasicGameListView`] is both the "basic" view and the data the
//! detailed and video views derive from; its code is provided by
//! [`BasicGameListViewImpl`] so that the virtual calls it makes
//! (`getName`, `onFileChanged`, `setViewportTop`...) reach the derived view
//! (see `i_simple_game_list_view`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::detailed_game_list_view::is_scrolling_without_medias;
use super::game_binding::TemplateBindingSource;
use super::game_name_formatter;
use super::i_game_list_view::{self, IGameListView, add_child};
use super::i_simple_game_list_view::{ISimpleGameListView, SimpleGameListView};
use crate::app::components::text_list_component::{
    EntryIcon, REFRESH_LIST_CURSOR_POS, TextListComponent,
};
use crate::app::file_data::{FileChangeType, FileData, FileDataRef, FileType};
use crate::app::system_data;
use crate::app::views::view_controller;
use crate::core::components::i_list::IListComponent;
use crate::core::components::image_grid_component::ImageGridObject;
use crate::core::components::theme_ext;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{Transform, Vec3};
use crate::core::renderer;
use crate::core::theme_data::{ThemeData, theme_flags};
use crate::core::window;

/// `TextListComponent<FileData*>`.
pub type FileList = TextListComponent<FileDataRef>;

/// `class BasicGameListView : public ISimpleGameListView`.
pub struct BasicGameListView {
    pub simple: ISimpleGameListView,
    pub list: Rc<RefCell<FileList>>,
    /// Raised by the list's cursor-changed callback (the basic view's
    /// own: the views deriving from it install theirs).
    cursor_changed: Rc<Cell<bool>>,
    /// Batocera: the names have Batocera's decorations (a `batocera`
    /// theme), the favorite mark is in the name instead of ES's heart.
    decorated: Rc<Cell<bool>>,
}

impl BasicGameListView {
    /// `BasicGameListView(window, root)`.
    pub fn new(root: &FileDataRef) -> Self {
        let mut v = Self {
            simple: ISimpleGameListView::new(root),
            list: gui_component::make(FileList::new()),
            cursor_changed: Rc::new(Cell::new(false)),
            decorated: Rc::new(Cell::new(false)),
        };
        let size = v.simple.base.size();
        {
            let mut list = v.list.borrow_mut();
            let flag = v.cursor_changed.clone();
            let decorated = v.decorated.clone();
            list.set_icon_paths(&game_name_formatter::REGION_FLAG_PATHS);
            // Batocera: a press held on a row is the long press of A
            list.set_long_mouse_click(Some(super::i_simple_game_list_view::long_mouse_click));
            list.set_cursor_changed_callback(Some(Rc::new(move |_state| flag.set(true))));
            list.set_size(size.x, size.y * 0.8);
            list.set_position(0.0, size.y * 0.2, 0.0);
            list.set_default_z_index(20.0);
            list.set_favorite_indicator_callback(Some(Box::new(move |file: &FileDataRef| {
                !decorated.get()
                    && file.get_type() == FileType::Game
                    && file.metadata.borrow().get("favorite") == "true"
            })));
            // Batocera themes' <itemTemplate>: each row's instance is bound
            // to its game, with the row's name as its label (only called
            // when the theme has a template)
            list.set_item_template_binder(Some(Rc::new(
                |file: &FileDataRef, label: &str, instance: &ComponentRef| {
                    let size = instance.borrow().get_size();
                    theme_ext::update_bindings(
                        instance,
                        &TemplateBindingSource::new(file.clone(), label, size),
                    );
                },
            )));
        }
        // Batocera themes' groupBy and sortBy
        v.list
            .borrow_mut()
            .set_entry_reader(Some(ImageGridObject::value));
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
            // Batocera: ". ." goes back to the parent folder
            let parent_folder = self
                .basic()
                .simple
                .shows_parent_folder()
                .then(|| self.basic().simple.create_parent_folder_data());
            // Batocera: `GameNameFormatter`, all of it with a `batocera`
            // theme, the opt-in decorations with a RetroPie one
            let system = self.basic().simple.root.get_system();
            let folder = self.basic().simple.shown_folder();
            let formatter = game_name_formatter::GameNameFormatter::for_list(&system, &folder);
            self.basic()
                .decorated
                .set(formatter.as_ref().is_some_and(|f| f.is_batocera()));
            let mut list = self.basic().list.borrow_mut();
            if let Some(folder) = &parent_folder {
                list.add(". .", folder.clone(), 1);
            }
            let names = crate::app::file_data::ShowFilenamesMemo::default();
            for it in files {
                let color = u32::from(it.get_type() == FileType::Folder);
                match &formatter {
                    Some(formatter) => {
                        let name = formatter.get_display_name(it);
                        let icon = name.flag.map(|flag| EntryIcon {
                            index: flag.index,
                            before: flag.place == game_name_formatter::FlagPlace::Before,
                        });
                        list.add_with_icon(&name.text, it.clone(), color, icon);
                    }
                    None => list.add(&it.get_name_with(&names), it.clone(), color),
                }
            }

            // if we have the ".." PLACEHOLDER, then select the first game instead of the placeholder
            if parent_folder.is_some() && list.size() > 1 && list.cursor() == 0 {
                list.set_cursor_index(1);
            }
            drop(list);
            self.cursor_changed_hook();
        } else {
            self.add_placeholder();
        }

        // Batocera
        self.basic().simple.update_folder_path();
    }

    /// The selected entry, `None` while the list is empty or scrolling
    /// fast (what Batocera binds its extras and info panel to; with
    /// `ScrollLoadMedias`, Batocera's `isScrolling()` is false: every
    /// entry passed).
    fn basic_selected_file(&self) -> Option<FileDataRef> {
        let list = self.basic().list.borrow();
        (list.size() != 0 && !is_scrolling_without_medias(list.is_scrolling()))
            .then(|| list.get_selected().clone())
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
        let cursor = &self.listed_entry(cursor);

        let not_in_list = !self.basic().list.borrow_mut().set_cursor(cursor);
        self.cursor_changed_hook();
        if !refresh_list_cursor_pos && not_in_list && !cursor.is_place_holder() {
            let parent = cursor.get_parent().expect("the cursor has a parent");
            // update our cursor stack in case our cursor just got set to some folder we weren't in before
            // (first: the list's `..` entry, path and names are its folder's)
            self.basic_mut().simple.enter(&parent);
            self.populate_list(&parent.get_children_list_to_display());
            // this extra call is needed iff a system has games organized in folders
            // and the cursor is focusing a game in a folder
            if parent.get_type() == FileType::Folder {
                self.basic().list.borrow_mut().set_cursor(cursor);
                self.cursor_changed_hook();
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
            // actually delete the file on the filesystem (Batocera: with
            // the files of a multi-disc game, or the folder of a directory game)
            game.delete_game_files();

            // we want to delete related/scraped files, but check first if resources are shared with another game
            let mut keep_video = game.own_video_path().is_empty();
            let mut keep_marquee = game.own_marquee_path().is_empty();
            let mut keep_thumbnail = game.own_thumbnail_path().is_empty();
            let mut keep_image = game.own_image_path().is_empty();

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

                    if !keep_video && (game.own_video_path() == entry.own_video_path()) {
                        keep_video = true;
                    }

                    if !keep_marquee && (game.own_marquee_path() == entry.own_marquee_path()) {
                        keep_marquee = true;
                    }

                    // Thumbnail/Image can be used inter-changeably, so check for both in game's resources
                    if !keep_thumbnail
                        && (game.own_thumbnail_path() == entry.own_thumbnail_path()
                            || game.own_thumbnail_path() == entry.own_image_path())
                    {
                        keep_thumbnail = true;
                    }

                    if !keep_image
                        && (game.own_image_path() == entry.own_image_path()
                            || game.own_image_path() == entry.own_thumbnail_path())
                    {
                        keep_image = true;
                    }
                }
            }

            // delete the resources that are not shared (ES bug fixed: and
            // that the game owns, see `FileData::delete_owned_file`)
            if !keep_video {
                game.delete_owned_file(&game.own_video_path());
            }
            if !keep_image {
                game.delete_owned_file(&game.own_image_path());
            }
            if !keep_thumbnail {
                game.delete_owned_file(&game.own_thumbnail_path());
            }
            if !keep_marquee {
                game.delete_owned_file(&game.own_marquee_path());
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

    /// `BasicGameListView::getHelpPrompts`: Batocera's (the game list's
    /// buttons are Batocera's, see `i_simple_game_list_view`).
    fn basic_get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.simple_get_help_prompts()
    }

    /// Batocera's `getFileDataEntries()`: the list's entries.
    fn basic_get_file_data_entries(&self) -> Vec<FileDataRef> {
        // (a theme may group or sort the rows)
        let list = self.basic().list.borrow();
        list.objects_in_source_order()
            .into_iter()
            .cloned()
            .collect()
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
    fn get_file_data_entries(&self) -> Vec<FileDataRef> {
        self.basic_get_file_data_entries()
    }
    fn cursor_changed_hook(&mut self) {
        // Batocera: the extras follow the selected game
        if self.cursor_changed.replace(false) {
            let file = self.basic_selected_file();
            self.update_theme_extras_bindings(file.as_ref());
            // Batocera: `FileData::setSelectedGame`, only while the
            // list is shown (its other views gate it through
            // `updateInfoPanel`; a hidden list announces on `onShow`)
            if let Some(file) = file.as_ref().filter(|_| self.simple.showing) {
                super::set_selected_game(file);
            }
        }
    }
}

impl IGameListView for BasicGameListView {
    fn on_file_changed(&mut self, file: &FileDataRef, change: FileChangeType) {
        self.basic_on_file_changed(file, change);
    }
    fn on_theme_changed(&mut self, theme: &Rc<ThemeData>) {
        self.basic_on_theme_changed(theme);
        // Batocera: the new extras show the selected game
        if self.simple.showing {
            let file = self.basic_selected_file();
            self.update_theme_extras_bindings(file.as_ref());
        }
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
        self.simple.custom_theme_name.unwrap_or("basic")
    }
    fn open_folder(&self) -> Option<FileDataRef> {
        self.simple().cursor_stack.last().cloned()
    }
    fn set_theme_name(&mut self, name: &str) {
        self.simple.custom_theme_name =
            (!name.is_empty()).then(|| i_game_list_view::intern_theme_name(name));
    }
    fn on_default_version_changed(&mut self, version: &FileDataRef) {
        self.simple_on_default_version_changed(version);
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
        self.simple_update_long_presses(delta_time);
    }
    fn render(&mut self, parent_trans: &Transform) {
        i_game_list_view::render(self, parent_trans);
    }
    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.basic_get_help_prompts()
    }
    // Batocera: the mouse
    fn on_action(&mut self, action: &str) -> bool {
        SimpleGameListView::on_action(self, action)
    }
    fn help_prompt_action(&mut self, button: &str) -> bool {
        self.simple_help_prompt_action(button)
    }
    // Degauss: the hold shortcuts
    fn hold_shortcut(&mut self, shortcut: &str, run: bool) -> bool {
        self.simple_hold_shortcut(shortcut, run)
    }
    /// `onMouseWheel`: the list's.
    fn on_mouse_wheel(&mut self, delta: i32) -> bool {
        self.list.borrow_mut().on_mouse_wheel(delta)
    }
    fn get_help_style(&mut self) -> HelpStyle {
        i_game_list_view::get_help_style(&self.simple.theme, self.get_name())
    }
    fn on_focus_lost(&mut self) {
        self.basic_on_focus_lost();
    }
    fn on_show(&mut self) {
        // GuiComponent::onShow
        self.simple.showing = true;
        self.simple.base.show_children();
        // Batocera: `BasicGameListView::onShow`, the shown list's game
        let file = self.basic_get_cursor();
        self.update_theme_extras_bindings(Some(&file));
        super::set_selected_game(&file);
    }
    fn on_hide(&mut self) {
        // GuiComponent::onHide
        self.simple.showing = false;
        self.simple.base.hide_children();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::file_filter_index::FilterIndexType;
    use crate::app::system_data::SystemDataRef;
    use crate::app::views::gamelist::hooks;
    use crate::app::views::view_controller::test_util::*;
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};
    use crate::core::{settings, window};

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

    /// A short press: pressed, then released.
    fn tap(v: &mut BasicGameListView, config: &InputConfig, button: &str) -> bool {
        let pressed = v.input(config, key(button, 1));
        let released = v.input(config, key(button, 0));
        pressed && released
    }

    /// A long press: pressed, held 500 ms, released.
    fn hold(v: &mut BasicGameListView, config: &InputConfig, button: &str) {
        assert!(v.input(config, key(button, 1)));
        assert!(v.is_button_held());
        v.update(250);
        v.update(250);
        assert!(!v.is_button_held());
        v.input(config, key(button, 0));
    }

    /// The keyboard of `keyboard()` with the triggers and the left thumb.
    fn keyboard_with_triggers() -> (InputConfig, Input, Input) {
        let config = keyboard();
        let l2 = Input::new(DEVICE_KEYBOARD, InputType::Key, 101, 1, true);
        let r2 = Input::new(DEVICE_KEYBOARD, InputType::Key, 102, 1, true);
        config.map_input("lefttrigger", l2);
        config.map_input("righttrigger", r2);
        (config, l2, r2)
    }

    fn buttons(prompts: &[HelpPrompt]) -> Vec<(&str, &str)> {
        prompts
            .iter()
            .map(|p| (p.0.as_str(), p.1.as_str()))
            .collect()
    }

    #[test]
    fn the_selected_game_is_announced_only_while_shown() {
        use crate::core::text_to_speech::test_support as tts;
        let env = setup();
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        tts::start(None);
        let games = s.get_root_folder().get_children();
        // hidden (never shown): moving the cursor is silent
        v.set_cursor(&games[1], false);
        assert!(tts::take_spoken().is_empty());
        // `onShow`: the cursor's game
        v.on_show();
        assert_eq!(tts::take_spoken(), [("b".to_owned(), false)]);
        // shown: each cursor change
        v.input(&keyboard(), key("up", 1));
        v.input(&keyboard(), key("up", 0));
        assert_eq!(tts::take_spoken(), [("a".to_owned(), false)]);
        // hidden again: silent
        v.on_hide();
        v.set_cursor(&games[1], false);
        assert!(tts::take_spoken().is_empty());
        tts::finish();
    }

    #[test]
    fn batocera_extras_follow_the_selected_game() {
        let env = setup();
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"basic\">\
             <text name=\"label\" extra=\"true\"><text>{game:name}</text></text>\
             </view></theme>",
        );
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        assert_eq!(v.simple.bound_extras.len(), 1);
        let label = |v: &BasicGameListView| {
            let extra = v.simple.theme_extras[0].clone();
            let extra = extra.borrow();
            extra
                .as_any()
                .downcast_ref::<crate::core::components::text_component::TextComponent>()
                .unwrap()
                .text()
                .to_owned()
        };
        // the first game as soon as the view is shown
        v.on_show();
        assert_eq!(label(&v), "a");
        let b = s.get_root_folder().get_children()[1].clone();
        v.set_cursor(&b, false);
        v.update(16);
        assert_eq!(label(&v), "b");
        // and after a theme change
        let theme = v.get_theme();
        v.set_theme(&theme);
        assert_eq!(label(&v), "b");

        // a custom view of the theme draws the view
        v.set_theme_name("Boxes");
        assert_eq!(v.get_name(), "Boxes");
        v.set_theme_name("");
        assert_eq!(v.get_name(), "basic");
    }

    #[test]
    fn batocera_themes_decorate_the_names() {
        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        let gamelist = "<gameList><game><path>./a.nes</path><name>Alpha</name>\
             <favorite>true</favorite><lang>fr</lang></game></gameList>";
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"basic\">\
             <textlist name=\"gamelist\"/></view></theme>",
        );
        env.write("nes/gamelist.xml", gamelist);
        env.write("snes/gamelist.xml", gamelist);
        let bato = add_system(&env, "nes", &["a.nes", "sub/c.nes"]);
        let plain = add_system(&env, "snes", &["a.nes", "sub/c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("ShowFlags", "2");

        // Batocera's names, the flag drawn after them, no ES heart
        let v = view(&bato);
        assert_eq!(names(&v), ["\u{F006} Alpha  ", "\u{F07C} sub"]);
        let icons: Vec<Option<EntryIcon>> = v
            .list
            .borrow()
            .entries()
            .iter()
            .map(|e| e.data.icon)
            .collect();
        assert_eq!(
            icons,
            [
                Some(EntryIcon {
                    index: game_name_formatter::region_flag_index("fr").unwrap(),
                    before: false
                }),
                None
            ]
        );
        assert!(v.decorated.get());

        // a RetroPie theme: the region flag the user turned on, ES's heart,
        // no star nor folder icon
        let v = view(&plain);
        assert_eq!(names(&v), ["Alpha  ", "sub"]);
        assert_eq!(v.list.borrow().entries()[0].data.icon, icons[0]);
        assert!(!v.decorated.get());

        // and, with the opt-in decorations off, ES's names
        settings::set_string("ShowFlags", "");
        let v = view(&plain);
        assert_eq!(names(&v), ["Alpha", "sub"]);
        assert!(
            v.list
                .borrow()
                .entries()
                .iter()
                .all(|e| e.data.icon.is_none())
        );
        assert!(!v.decorated.get());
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
        // Batocera's prompts; without the game menu, A only launches
        assert_eq!(
            buttons(&e.get_help_prompts()),
            [
                ("left/right", "system"),
                ("up/down", "choose"),
                ("b", "back"),
                ("a", "launch"),
                ("select", "options"),
                // Batocera's msgids (the same text once upper-cased)
                ("x", "FAVORITE"),
                ("y", "SEARCH/RANDOM"),
            ]
        );

        // with the game menu
        hooks::set_game_options(Some(Rc::new(|_| {})));
        let prompts = e.get_help_prompts();
        hooks::set_game_options(None);
        assert_eq!(buttons(&prompts)[3], ("a", "game options (hold)"));
    }

    #[test]
    fn folders_push_and_pop_the_cursor_stack() {
        let env = setup();
        // ES's folder navigation: folders shown, in the sort order
        crate::app::file_data::use_es_folder_display_for_tests();
        settings::set_bool("ShowParentFolder", false);
        let s = add_system(
            &env,
            "nes",
            &["a.nes", "sub/c.nes", "sub/d.nes", "sub/deep/e.nes"],
        );
        crate::app::collection_system_manager::ensure_init_for_tests();
        // A asks the controller whether a transition is running
        crate::app::views::view_controller::init();
        let mut v = view(&s);
        let config = keyboard();
        assert_eq!(names(&v), ["a", "sub"]);
        let sub = s.get_root_folder().get_children()[1].clone();
        v.set_cursor(&sub, false);

        // a: enter the folder, on the release (Batocera)
        assert!(v.input(&config, key("a", 1)));
        assert_eq!(names(&v), ["a", "sub"]);
        assert!(v.input(&config, key("a", 0)));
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
        settings::set_bool("ShowParentFolder", true);
    }

    #[test]
    fn parent_folder_entry_goes_back() {
        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        let s = add_system(&env, "nes", &["a.nes", "sub/c.nes", "sub/deep/e.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        // A asks the controller whether a transition is running
        crate::app::views::view_controller::init();
        let mut v = view(&s);
        let config = keyboard();
        let sub = s.get_root_folder().get_children()[1].clone();
        v.set_cursor(&sub, false);

        // ". ." first, the first game selected
        assert!(tap(&mut v, &config, "a"));
        assert_eq!(names(&v), [". .", "c", "deep"]);
        assert_eq!(v.get_cursor().get_name(), "c");
        let colors: Vec<u32> = v
            .list
            .borrow()
            .entries()
            .iter()
            .map(|e| e.data.color_id)
            .collect();
        assert_eq!(colors, [1, 0, 1]);
        let back = v.list.borrow().entries()[0].object.clone();
        assert!(back.is_place_holder());
        assert_eq!(back.metadata.borrow().get("desc"), "Back to nes");

        // one level deeper: "Back to sub"
        let deep = sub.get_children()[1].clone();
        v.set_cursor(&deep, false);
        assert!(tap(&mut v, &config, "a"));
        assert_eq!(names(&v), [". .", "e"]);
        let back = v.list.borrow().entries()[0].object.clone();
        assert_eq!(back.metadata.borrow().get("desc"), "Back to sub");

        // A on ". .": back to the folder above, on the folder left
        v.set_cursor(&back, false);
        assert!(tap(&mut v, &config, "a"));
        assert_eq!(names(&v), [". .", "c", "deep"]);
        assert!(v.get_cursor() == deep);
        // a file change on ". ." keeps the folder shown
        let first = v.list.borrow().entries()[0].object.clone();
        v.set_cursor(&first, false);
        v.on_file_changed(&sub, FileChangeType::FileSorted);
        assert_eq!(names(&v), [". .", "c", "deep"]);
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
        // A long Y picks among the displayed entries
        hold(&mut v, &keyboard(), "y");
        assert_eq!(v.get_cursor().get_type(), FileType::Game);
        assert!(window::get_gui_stack_size() == 0);
        v.set_viewport_top(2);
        assert_eq!(v.get_viewport_top(), 2);
        let first = s.get_root_folder().get_children()[0].clone();
        v.set_cursor(&first, true);
        assert_eq!(v.get_viewport_top(), REFRESH_LIST_CURSOR_POS);
        assert!(v.get_cursor() == first);
    }

    #[test]
    fn short_and_long_presses() {
        let env = setup();
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        // A asks the controller whether a transition is running
        crate::app::views::view_controller::init();
        let mut v = view(&s);
        let config = keyboard();

        let guis = window::get_gui_stack_size();

        // Y opens FILTER GAMES BY TEXT
        assert!(tap(&mut v, &config, "y"));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), guis + 1);
        window::remove_gui(window::peek_gui_id().unwrap());
        window::flush_deferred();

        // the presses of A, X, Y and Select are the view's
        assert!(v.input(&config, key("x", 1)));
        assert!(v.input(&config, key("x", 0)));
        // without save states, X does nothing
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), guis);

        // A long A opens the game menu
        let opened = Rc::new(RefCell::new(Vec::<String>::new()));
        let o = opened.clone();
        hooks::set_game_options(Some(Rc::new(move |g: &FileDataRef| {
            o.borrow_mut().push(g.get_name())
        })));
        hold(&mut v, &config, "a");
        window::flush_deferred();
        hooks::set_game_options(None);
        assert_eq!(*opened.borrow(), ["a"]);

        // A long Select shows the favorites only, again every game
        hold(&mut v, &config, "select");
        assert!(
            s.get_index()
                .borrow()
                .get_filter(FilterIndexType::FavoritesFilter)
                .is_some()
        );
        hold(&mut v, &config, "select");
        assert!(
            s.get_index()
                .borrow()
                .get_filter(FilterIndexType::FavoritesFilter)
                .is_none()
        );
        window::flush_deferred();

        // a long X toggles the favorite
        let a = s.get_root_folder().get_children()[0].clone();
        v.set_cursor(&a, false);
        hold(&mut v, &config, "x");
        window::flush_deferred();
        assert!(a.is_favorite());
    }

    /// Degauss's hold shortcuts in a game list: whether each can do
    /// something here, and what it does (the list's own action for the
    /// matching button).
    #[test]
    fn hold_shortcuts_run_the_game_list_s_actions() {
        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        let s = add_system(&env, "nes", &["alpha.nes", "beta.nes", "sub/c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        // the list options and the views' reload go through the controller
        crate::app::views::view_controller::init();
        let mut v = view(&s);
        let guis = window::get_gui_stack_size();
        let child = |name: &str| {
            s.get_root_folder()
                .get_children()
                .iter()
                .find(|f| f.get_name() == name)
                .cloned()
                .unwrap()
        };
        let alpha = child("alpha");
        let sub = child("sub");
        v.set_cursor(&alpha, false);

        // unknown ones, and the controller's own (MAIN MENU, START
        // SCREENSAVER)
        for shortcut in ["", "bogus", "menu", "screensaver"] {
            assert!(!v.hold_shortcut(shortcut, true), "{shortcut}");
        }

        // NEXT LETTER: QUICK JUMP LETTER's R2
        assert!(v.hold_shortcut("letter", false));
        assert!(v.get_cursor() == alpha);
        assert!(v.hold_shortcut("letter", true));
        assert_eq!(v.get_cursor().get_name(), "beta");

        // RANDOM GAME: an entry of the list
        assert!(v.hold_shortcut("random", true));
        assert!(v.get_cursor().get_parent() == Some(s.get_root_folder().clone()));

        // ADD/REMOVE FAVORITE: a game's
        v.set_cursor(&sub, false);
        assert!(!v.hold_shortcut("favorite", false));
        // no favorite yet
        assert!(!v.hold_shortcut("randomfavorite", false));
        v.set_cursor(&alpha, false);
        assert!(v.hold_shortcut("favorite", false));
        assert!(!alpha.is_favorite());
        assert!(v.hold_shortcut("favorite", true));
        window::flush_deferred();
        assert!(alpha.is_favorite());
        // RANDOM FAVORITE: there is one now
        assert!(v.hold_shortcut("randomfavorite", false));

        // GAME OPTIONS: the game menu, on a game
        assert!(!v.hold_shortcut("gameoptions", false));
        let opened = Rc::new(RefCell::new(Vec::<String>::new()));
        let o = opened.clone();
        hooks::set_game_options(Some(Rc::new(move |g: &FileDataRef| {
            o.borrow_mut().push(g.get_name());
        })));
        v.set_cursor(&sub, false);
        assert!(!v.hold_shortcut("gameoptions", false));
        v.set_cursor(&alpha, false);
        assert!(v.hold_shortcut("gameoptions", true));
        window::flush_deferred();
        hooks::set_game_options(None);
        assert_eq!(*opened.borrow(), ["alpha"]);

        // SEARCH: FILTER GAMES BY TEXT
        assert!(v.hold_shortcut("search", true));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), guis + 1);
        window::remove_gui(window::peek_gui_id().unwrap());
        window::flush_deferred();

        // OPTIONS, ADD/REMOVE FAVORITE: not in the kid mode
        assert!(v.hold_shortcut("options", false));
        settings::set_bool("ForceKid", true);
        assert!(!v.hold_shortcut("options", true));
        assert!(!v.hold_shortcut("favorite", true));
        settings::set_bool("ForceKid", false);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), guis);

        // CHANGE GAMELIST VIEW STYLE: the next style of UI SETTINGS' row,
        // the views reloaded after the input
        assert!(v.hold_shortcut("view", false));
        assert_eq!(settings::get_string("GamelistViewStyle"), "automatic");
        assert!(v.hold_shortcut("view", true));
        assert_eq!(settings::get_string("GamelistViewStyle"), "basic");
        assert!(v.hold_shortcut("view", true));
        assert_eq!(settings::get_string("GamelistViewStyle"), "detailed");
        window::flush_deferred();
        settings::set_string("GamelistViewStyle", "automatic");
        crate::app::views::view_controller::deinit();
        window::flush_deferred();
    }

    /// Batocera's mouse (the wheel, the theme's actions, the help
    /// prompts' actions), the drawing, and the launch, run once the input
    /// is over.
    #[test]
    fn mouse_prompts_render_and_launch() {
        let env = setup();
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "slide");
        view_controller::init();
        let mut v = view(&s);
        let games = s.get_root_folder().get_children().clone();

        // the wheel: a row per notch
        assert!(v.on_mouse_wheel(-1));
        assert!(v.get_cursor() == games[1]);
        assert!(v.on_mouse_wheel(1));
        assert!(v.get_cursor() == games[0]);
        // the actions of the theme's elements
        assert!(GuiComponent::on_action(&mut v, "random"));
        assert!(!GuiComponent::on_action(&mut v, "bogus"));
        // Y's prompt: FILTER GAMES BY TEXT; START's: nothing
        let guis = window::get_gui_stack_size();
        assert!(v.help_prompt_action("y"));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), guis + 1);
        window::remove_gui(window::peek_gui_id().unwrap());
        window::flush_deferred();
        assert!(!v.help_prompt_action("start"));

        // the list's rows are drawn
        env.rec.frame();
        v.render(&Transform::IDENTITY);
        assert!(!env.rec.frame().is_empty());

        // the launch, after the input
        let vc = view_controller::get();
        v.launch(&games[0]);
        assert!(!vc.is_input_locked());
        window::flush_deferred();
        assert!(vc.is_input_locked());
        view_controller::deinit();
    }

    #[test]
    fn quick_jump_letter() {
        let env = setup();
        let s = add_system(
            &env,
            "nes",
            &["alpha.nes", "atom.nes", "beta.nes", "bravo.nes", "zulu.nes"],
        );
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        let (config, l2, r2) = keyboard_with_triggers();
        assert_eq!(v.get_entries_letters(), ["A", "B", "Z"]);

        settings::set_bool("QuickJumpLetter", true);
        assert!(v.input(&config, r2));
        assert_eq!(v.get_cursor().get_name(), "beta");
        assert!(v.input(&config, r2));
        assert_eq!(v.get_cursor().get_name(), "zulu");
        // wraps
        assert!(v.input(&config, r2));
        assert_eq!(v.get_cursor().get_name(), "alpha");
        assert!(v.input(&config, l2));
        assert_eq!(v.get_cursor().get_name(), "zulu");
        settings::set_bool("QuickJumpLetter", false);
    }
}
