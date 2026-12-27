//! Batocera's `CarouselGameListView`: the `gamecarousel` game list view,
//! whose games are a carousel like the system view's
//! ([`CarouselComponent`]) with the detailed view's info panel.
//! Re-implemented from Batocera's behavior, never copied.
//!
//! Only a `batocera` theme defines a `gamecarousel` view: the view
//! controller makes this view when the theme has it and it is chosen
//! (`GamelistViewStyle`, the system's view style, or the theme's
//! `defaultView`); RetroPie themes never get it.
//!
//! The info panel is the detailed view's (ES's `md_*` elements, Batocera's
//! new ones and its folder preview): the image (`md_image`), thumbnail
//! and marquee, the labels and values, the description; the video only
//! when the theme has a visible `md_video`. Like the other views, the
//! panel waits for the carousel to stop when it scrolls fast (unless
//! `ScrollLoadMedias`), and the carousel's items are made lazily, their
//! images loaded in the background.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::batocera_details::{BatoceraPanel, FolderGrid, md_media_flags, view_video_snapshot};
use super::detailed_game_list_view::{
    FolderPreviewHosts, MetaDataPanel, apply_media_themes, fade_components, info_panel_game,
    list_place, panel_artwork, register_fade, show_folder_preview,
};
use super::game_binding::{self, TemplateBindingSource};
use super::game_name_formatter::GameNameFormatter;
use super::i_game_list_view::{self, ComponentAnimations, IGameListView, add_child};
use super::i_simple_game_list_view::{ISimpleGameListView, SimpleGameListView};
use crate::app::file_data::{FileChangeType, FileData, FileDataRef, FileType};
use crate::app::views::view_controller;
use crate::core::components::carousel_component::CarouselComponent;
use crate::core::components::i_list::IListComponent;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::theme_ext;
use crate::core::components::video_component::VideoComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{Transform, Vec3};
use crate::core::renderer;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::theme_data::{BoundValue, ThemeData, theme_flags};
use crate::core::video::{self, VideoUse};
use crate::core::window;

/// `CarouselComponent` of games.
pub type FileCarousel = CarouselComponent<FileDataRef>;

/// The path of a game's media `name` (`getProperty(mediaName)`).
fn media_path(file: &FileDataRef, name: &str) -> String {
    match game_binding::game_property(file, name) {
        Some(BoundValue::Path(path) | BoundValue::Str(path)) => path,
        _ => String::new(),
    }
}

/// `class CarouselGameListView : public ISimpleGameListView`.
pub struct CarouselGameListView {
    simple: ISimpleGameListView,
    list: Rc<RefCell<FileCarousel>>,

    // the detailed view's panel (Batocera's `DetailedContainer`)
    image: Rc<RefCell<ImageComponent>>,
    thumbnail: Rc<RefCell<ImageComponent>>,
    marquee: Rc<RefCell<ImageComponent>>,
    /// Made only when the theme has a visible `md_video`.
    video: Option<Rc<RefCell<VideoComponent>>>,
    md: MetaDataPanel,

    fades: ComponentAnimations,
    cursor_changed: Rc<Cell<bool>>,

    /// Batocera's elements and per-game theme files.
    batocera: BatoceraPanel,
    /// Batocera's folder thumbnail grid, made for the first folder
    /// shown.
    folder_grid: Option<Rc<RefCell<FolderGrid>>>,
}

impl CarouselGameListView {
    /// `CarouselGameListView(window, root)`.
    pub fn new(root: &FileDataRef) -> Self {
        let mut v = Self {
            simple: ISimpleGameListView::new(root),
            list: gui_component::make(FileCarousel::new()),
            image: gui_component::make(ImageComponent::new()),
            thumbnail: gui_component::make(ImageComponent::new()),
            marquee: gui_component::make(ImageComponent::new()),
            video: None,
            md: MetaDataPanel::new(),
            fades: ComponentAnimations::new(),
            cursor_changed: Rc::new(Cell::new(false)),
            batocera: BatoceraPanel::default(),
            folder_grid: None,
        };
        // Degauss: the game's artwork keeps its shape on the display
        for image in [&v.thumbnail, &v.marquee, &v.image] {
            image.borrow_mut().set_artwork(true);
        }
        let size = v.simple.base.size();
        let padding = 0.01;

        {
            let mut list = v.list.borrow_mut();
            list.set_size(size.x, size.y * 0.8);
            list.set_position(0.0, size.y * 0.2, 0.0);
            list.set_default_z_index(20.0);
            let flag = v.cursor_changed.clone();
            list.set_cursor_changed_callback(Some(Rc::new(move |_state| flag.set(true))));
            list.set_media_path_provider(Some(Rc::new(media_path)));
            // the items (and their template instances) are bound to their
            // game when made
            list.set_logo_binder(Some(Rc::new(
                |file: &FileDataRef, label: &str, logo: &ComponentRef| {
                    let size = logo.borrow().get_size();
                    theme_ext::update_bindings(
                        logo,
                        &TemplateBindingSource::new(file.clone(), label, size),
                    );
                },
            )));
        }
        add_child(&mut v.simple.base, v.list.clone());

        // Image
        {
            let mut image = v.image.borrow_mut();
            image.set_origin(0.5, 0.5);
            let list_y = v.list.borrow().get_position().y;
            image.set_position(size.x * 0.25, list_y + size.y * 0.2125, 0.0);
            image.set_max_size(size.x * (0.50 - 2.0 * padding), size.y * 0.4);
            image.set_default_z_index(30.0);
        }
        add_child(&mut v.simple.base, v.image.clone());

        // Thumbnail and marquee: off the screen until themed
        for c in [&v.thumbnail, &v.marquee] {
            let mut c = c.borrow_mut();
            c.set_origin(0.5, 0.5);
            c.set_position(2.0, 2.0, 0.0);
            c.set_max_size(size.x, size.y);
            c.set_default_z_index(35.0);
            c.set_visible(false);
        }
        add_child(&mut v.simple.base, v.thumbnail.clone());
        add_child(&mut v.simple.base, v.marquee.clone());

        v.md.add_children(&mut v.simple.base, padding);

        // the components updateInfoPanel fades
        for c in v.md.get_md_values() {
            register_fade(&mut v.fades, c);
        }
        register_fade(&mut v.fades, v.thumbnail.clone());
        register_fade(&mut v.fades, v.marquee.clone());
        register_fade(&mut v.fades, v.image.clone());
        let container = v.md.desc_container.borrow().id();
        v.fades.register(v.md.description.clone(), container);
        register_fade(&mut v.fades, v.md.name.clone());
        for c in v.md.get_md_labels() {
            register_fade(&mut v.fades, c);
        }

        v.populate_list(&root.get_children_list_to_display());

        v.md.init_md_labels(size);
        v.md.init_md_values(size);
        v.update_info_panel();
        v
    }

    /// The video, when the theme has one.
    #[cfg(test)]
    pub fn video(&self) -> Option<&Rc<RefCell<VideoComponent>>> {
        self.video.as_ref()
    }

    /// `updateInfoPanel()`.
    fn update_info_panel(&mut self) {
        self.cursor_changed.set(false);

        if self.simple.root.get_system().is_collection() {
            self.update_help_prompts();
        }

        let file = {
            let list = self.list.borrow();
            info_panel_game(list.size(), list.is_scrolling(), || {
                list.get_selected().clone()
            })
        };
        // Batocera: `FileData::setSelectedGame` for the game the panel
        // shows (every game with `ScrollLoadMedias`), while shown
        if let Some(file) = file.as_ref().filter(|_| self.simple.showing) {
            super::set_selected_game(file);
        }

        let fading_out = match file {
            None => {
                if let Some(video) = &self.video {
                    let mut video = video.borrow_mut();
                    video.set_video("");
                    video.set_image("");
                }
                true
            }
            Some(file) => {
                // Batocera: the game's own theme file
                let theme = self.simple.theme.clone();
                if let Some(custom) = self.batocera.per_game_theme(&theme, self.get_name(), &file) {
                    self.apply_theme(&custom);
                }

                if let Some(video) = &self.video {
                    let mut video = video.borrow_mut();
                    if !video.set_video(&file.get_video_path()) {
                        video.set_default_video();
                    }
                    // Batocera: the snapshot is the game's image (see
                    // `view_video_snapshot`)
                    let snapshot = view_video_snapshot(
                        &self.simple.theme,
                        video.video().config().snapshot_source,
                        &file,
                    );
                    video.set_image_async(&snapshot);
                }
                self.thumbnail
                    .borrow_mut()
                    .set_image_async(&file.get_shown_thumbnail_path(), false);
                self.marquee
                    .borrow_mut()
                    .set_image_async(&file.get_marquee_path(), false);
                self.image
                    .borrow_mut()
                    .set_image_async(&file.get_shown_image_path(), false);
                self.md.set_values(&file);

                // Batocera
                let hosts = FolderPreviewHosts {
                    md: &self.md,
                    image: &self.image,
                    video: self.video.as_ref(),
                    video_view: false,
                };
                show_folder_preview(
                    &hosts,
                    &mut self.folder_grid,
                    &mut self.simple.base,
                    &mut self.fades,
                    &file,
                );
                self.batocera.update(&file);
                self.update_theme_extras_bindings(Some(&file));

                false
            }
        };

        fade_components(&mut self.fades, fading_out);
    }

    /// `onThemeChanged` with `theme` (the view's, or a game's own theme);
    /// `mTheme` is not changed.
    fn apply_theme(&mut self, theme: &Rc<ThemeData>) {
        self.simple_on_theme_changed(theme);

        use theme_flags::*;
        let name = self.get_name();
        self.list
            .borrow_mut()
            .apply_theme(theme, name, "gamecarousel", ALL);

        let panel = POSITION | SIZE | Z_INDEX | ROTATION | VISIBLE;
        apply_media_themes(theme, name, &self.thumbnail, &self.marquee, &self.image);
        self.md
            .name
            .borrow_mut()
            .apply_theme(theme, name, "md_name", ALL);
        self.md.apply_theme(theme, name, self.simple.base.size());

        // the video only when the theme shows one
        let video_themed = theme
            .get_element(name, "md_video", "video")
            .is_some_and(|e| !e.has("visible") || e.get_bool("visible"));
        if video_themed {
            let video = self.video.get_or_insert_with(|| {
                let size = self.simple.base.size();
                let video = video::create_video_component(VideoUse::GameList);
                {
                    let mut v = video.borrow_mut();
                    v.set_origin(0.5, 0.5);
                    v.set_position(size.x * 0.25, size.y * 0.4, 0.0);
                    v.set_size(size.x * (0.5 - 2.0 * 0.01), size.y * 0.4);
                    v.set_default_z_index(31.0);
                }
                video
            });
            let video = video.clone();
            // Batocera: `ALL ^ PATH` with its themes (the picture's effects)
            video.borrow_mut().apply_theme(
                theme,
                name,
                "md_video",
                md_media_flags(theme, panel | DELAY),
            );
            add_child(&mut self.simple.base, video.clone());
            if !self.fades_video_registered(&video) {
                register_fade(&mut self.fades, video);
            }
        } else if let Some(video) = self.video.take() {
            let video: ComponentRef = video;
            self.simple.base.remove_child(&video);
        }

        // Batocera: the new elements of a Batocera theme
        self.batocera
            .on_theme_changed(theme, name, &mut self.simple.base);

        self.simple.base.sort_children();
    }

    /// Whether the video's fade is registered already.
    fn fades_video_registered(&self, video: &Rc<RefCell<VideoComponent>>) -> bool {
        let id = video.borrow().id();
        (0..self.fades.len()).any(|i| self.fades.component(i).borrow().id() == id)
    }

    /// `addPlaceholder()`.
    fn add_placeholder(&mut self) {
        // empty list - add a placeholder
        let system = self.simple.root.get_system();
        let placeholder = FileData::new(
            FileType::Placeholder,
            "<No Entries Found>",
            system.get_system_env_data(),
            &system,
        );
        let name = placeholder.get_name();
        self.list.borrow_mut().add(&name, placeholder);
    }
}

impl SimpleGameListView for CarouselGameListView {
    fn simple(&self) -> &ISimpleGameListView {
        &self.simple
    }
    fn simple_mut(&mut self) -> &mut ISimpleGameListView {
        &mut self.simple
    }
    /// `getQuickSystemSelectRightButton()`: R2 on a horizontal carousel
    /// (right moves the carousel).
    fn get_quick_system_select_right_button(&self) -> &'static str {
        if self.list.borrow().is_horizontal_carousel() {
            return "righttrigger";
        }
        "right"
    }
    fn get_quick_system_select_left_button(&self) -> &'static str {
        if self.list.borrow().is_horizontal_carousel() {
            return "lefttrigger";
        }
        "left"
    }
    fn get_file_data_entries(&self) -> Vec<FileDataRef> {
        self.list
            .borrow()
            .entries()
            .iter()
            .map(|e| e.object.clone())
            .collect()
    }
    /// `populateList(files)`.
    fn populate_list(&mut self, files: &[FileDataRef]) {
        self.list.borrow_mut().clear();
        self.cursor_changed_hook();
        let full_name = self.simple.root.get_system().get_full_name().to_owned();
        self.simple.header_text.borrow_mut().set_text(&full_name);

        if !files.is_empty() {
            // ". ." goes back to the parent folder
            let parent_folder = self
                .simple
                .shows_parent_folder()
                .then(|| self.simple.create_parent_folder_data());
            // The decorated names (the text only: an item has no flag)
            let system = self.simple.root.get_system();
            let formatter = GameNameFormatter::for_folder(&system, &self.simple.shown_folder());
            let mut list = self.list.borrow_mut();
            if let Some(folder) = &parent_folder {
                list.add(". .", folder.clone());
            }
            for file in files {
                list.add(&formatter.get_display_name(file).text, file.clone());
            }

            // if we have the ".." PLACEHOLDER, then select the first game instead of the placeholder
            if parent_folder.is_some() && list.size() > 1 && list.cursor() == 0 {
                list.set_cursor_index(1);
            }
            drop(list);
        } else {
            self.add_placeholder();
        }
        // the panel shows the new selection (the carousel reports no move
        // when the cursor index stays the same)
        self.cursor_changed.set(true);
        self.cursor_changed_hook();

        // Batocera's folder path
        self.simple.update_folder_path();

        if self.simple.showing {
            self.on_show();
        }
    }
    fn cursor_changed_hook(&mut self) {
        if self.cursor_changed.get() {
            self.update_info_panel();
        }
    }
    fn advance_component_animations(&mut self, child: &ComponentRef, delta_time: i32) {
        let id = child.borrow().id();
        self.fades.advance_for(id, delta_time);
    }
}

impl IGameListView for CarouselGameListView {
    fn on_file_changed(&mut self, file: &FileDataRef, change: FileChangeType) {
        if change == FileChangeType::FileMetadataChanged {
            // might switch to a detailed view
            view_controller::get().request_reload_game_list_view(self.id(), false);
            return;
        }

        self.simple_on_file_changed(file, change);
    }
    fn on_theme_changed(&mut self, theme: &Rc<ThemeData>) {
        self.apply_theme(theme);
        self.update_info_panel();
    }
    fn set_theme(&mut self, theme: &Rc<ThemeData>) {
        self.simple.theme = theme.clone();
        self.on_theme_changed(theme);
    }
    fn get_theme(&self) -> Rc<ThemeData> {
        self.simple.theme.clone()
    }
    fn get_cursor(&mut self) -> FileDataRef {
        self.list.borrow().get_selected().clone()
    }
    /// `setCursor(file)`: a game of another folder shows that folder.
    fn set_cursor(&mut self, cursor: &FileDataRef, _refresh_list_cursor_pos: bool) {
        let cursor = &self.listed_entry(cursor);
        let found = self.list.borrow_mut().set_cursor(cursor);
        self.cursor_changed_hook();
        if found || cursor.is_place_holder() {
            return;
        }
        let Some(parent) = cursor.get_parent() else {
            return;
        };
        // the cursor stack of the folder shown (first: the list's `..`
        // entry, path and names are its folder's)
        self.simple.enter(&parent);
        self.populate_list(&parent.get_children_list_to_display());
        self.list.borrow_mut().set_cursor(cursor);
        self.cursor_changed_hook();
    }
    fn get_viewport_top(&mut self) -> i32 {
        -1
    }
    fn set_viewport_top(&mut self, _index: i32) {}
    fn remove(&mut self, game: &FileDataRef, delete_file: bool, refresh_view: bool) {
        if delete_file {
            // Batocera: with the files of a multi-disc game, or the
            // folder of a directory game
            game.delete_game_files();
        }
        let parent = game.get_parent().expect("a game has a parent");
        if self.get_cursor() == *game {
            // Select next element in list, or prev if none
            let siblings: Vec<FileDataRef> = parent.get_children_list_to_display().clone();
            if let Some(game_pos) = siblings.iter().position(|s| s == game) {
                if game_pos + 1 < siblings.len() {
                    self.set_cursor(&siblings[game_pos + 1], false);
                } else if game_pos > 0 {
                    self.set_cursor(&siblings[game_pos - 1], false);
                }
            }
        }
        self.list.borrow_mut().remove_object(game);
        self.cursor_changed_hook();
        if self.list.borrow().size() == 0 {
            self.add_placeholder();
        }
        game.destroy(); // remove before repopulating (removes from parent)

        if refresh_view {
            self.on_file_changed(&parent, FileChangeType::FileRemoved);
        }
    }
    fn get_name(&self) -> &'static str {
        self.simple.custom_theme_name.unwrap_or("gamecarousel")
    }
    fn open_folder(&self) -> Option<FileDataRef> {
        self.simple().cursor_stack.last().cloned()
    }
    fn cursor_place(&self) -> Option<(usize, usize)> {
        list_place(self.list.borrow().ilist())
    }
    fn prefetch_artwork(&self, index: usize) -> Vec<Rc<TextureResource>> {
        let list = self.list.borrow();
        let Some(entry) = list.ilist().entries.get(index) else {
            return Vec::new();
        };
        panel_artwork(
            &entry.object,
            &self.simple.theme,
            &self.image,
            Some(&self.thumbnail),
            &self.marquee,
            self.video.as_ref(),
        )
    }
    fn set_theme_name(&mut self, name: &str) {
        self.simple.custom_theme_name =
            (!name.is_empty()).then(|| i_game_list_view::intern_theme_name(name));
    }
    /// `launch(game)`: the launch effect starts from the shown media
    /// (`getLaunchTarget`).
    fn on_default_version_changed(&mut self, version: &FileDataRef) {
        self.simple_on_default_version_changed(version);
    }
    fn launch(&mut self, game: &FileDataRef) {
        let mut target = Vec3::new(
            renderer::get_screen_width() as f32 / 2.0,
            renderer::get_screen_height() as f32 / 2.0,
            0.0,
        );
        let center = |c: &dyn GuiComponent| {
            let center = c.get_center();
            Vec3::new(center.x, center.y, 0.0)
        };
        let video_shown = self.video.as_ref().filter(|v| v.borrow().is_visible());
        if let Some(video) = video_shown {
            target = center(&*video.borrow());
        } else {
            let image = self.image.borrow();
            let thumbnail = self.thumbnail.borrow();
            if image.is_visible() && image.has_image() {
                target = center(&*image);
            } else if thumbnail.is_visible() && thumbnail.has_image() {
                target = center(&*thumbnail);
            }
        }

        // the controller hides this view first: launch right after this input
        let game = game.clone();
        window::defer(move || view_controller::get().launch(&game, target));
    }
}

impl GuiComponent for CarouselGameListView {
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
    /// Batocera's prompts (`ISimpleGameListView::getHelpPrompts`).
    ///
    /// Batocera bug fixed: a horizontal carousel said "up/down: choose",
    /// while it is moved with left / right.
    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.simple_get_help_prompts();
        if self.list.borrow().is_horizontal_carousel() {
            for p in &mut prompts {
                if p.0 == "up/down" {
                    "left/right".clone_into(&mut p.0);
                }
            }
        }
        prompts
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
    /// `onShow()`: the children, then the info panel.
    fn on_show(&mut self) {
        self.simple.showing = true;
        self.simple.base.show_children();
        self.update_info_panel();
    }
    fn on_hide(&mut self) {
        self.simple.showing = false;
        self.simple.base.hide_children();
        self.cursor_changed_hook();
    }
    fn on_focus_lost(&mut self) {
        self.md.desc_container.borrow_mut().reset();
        self.list.borrow_mut().stop_scrolling(true);
        self.cursor_changed_hook();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::system_data::SystemDataRef;
    use crate::app::views::view_controller::test_util::*;
    use crate::core::settings;

    const THEME: &str = "<theme><formatVersion>7</formatVersion>\
        <view name=\"gamecarousel\">\
        <gamecarousel name=\"gamecarousel\"><type>horizontal</type>\
        <imageSource>text</imageSource></gamecarousel>\
        <text name=\"md_name\"><pos>0 0</pos></text>\
        </view></theme>";

    fn view(system: &SystemDataRef) -> CarouselGameListView {
        let mut v = CarouselGameListView::new(system.get_root_folder());
        v.set_theme(&system.get_theme());
        v
    }

    #[test]
    fn games_are_a_carousel_with_decorated_names() {
        let env = setup();
        env.write("nes/theme.xml", THEME);
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name>\
             <favorite>true</favorite></game></gameList>",
        );
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        assert_eq!(v.get_name(), "gamecarousel");
        let names: Vec<String> = v
            .list
            .borrow()
            .entries()
            .iter()
            .map(|e| e.name.clone())
            .collect();
        assert_eq!(names, ["\u{F006} Alpha  ", "b  ", "c  "]);
        assert!(v.list.borrow().is_horizontal_carousel());
        assert_eq!(v.get_viewport_top(), -1);

        // right moves the horizontal carousel; R2 changes the system
        assert_eq!(v.get_quick_system_select_right_button(), "righttrigger");
        assert!(v.input(&keyboard(), key("right", 1)));
        v.input(&keyboard(), key("right", 0));
        assert_eq!(v.get_cursor().get_name(), "b");
        assert_eq!(v.md.name.borrow().text(), "b");

        // the prompts say left/right (Batocera bug fixed)
        let prompts = v.get_help_prompts();
        assert!(
            prompts
                .iter()
                .any(|p| p.0 == "left/right" && p.1 == "choose")
        );
        assert!(!prompts.iter().any(|p| p.0 == "up/down"));

        // the selected game is kept by a new theme; no video without md_video
        let b = s.get_root_folder().get_children()[1].clone();
        v.set_theme(&s.get_theme());
        v.set_cursor(&b, false);
        assert!(v.get_cursor() == b);
        assert!(v.video().is_none());

        // custom views of the theme
        v.set_theme_name("Wheel");
        assert_eq!(v.get_name(), "Wheel");
    }

    #[test]
    fn folders_and_removal() {
        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        settings::set_bool("ShowParentFolder", false);
        env.write("nes/theme.xml", THEME);
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "sub/c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = view(&s);
        assert_eq!(v.list.borrow().size(), 3);

        // a game in a folder shows the folder
        let sub = s.get_root_folder().get_children()[2].clone();
        let c = sub.get_children()[0].clone();
        v.set_cursor(&c, false);
        assert_eq!(v.list.borrow().size(), 1);
        assert!(v.get_cursor() == c);
        assert!(v.simple.cursor_stack == [sub.clone()]);

        // back to the root, then remove the first game: the next is selected
        let a = s.get_root_folder().get_children()[0].clone();
        v.set_cursor(&a, false);
        v.remove(&a, false, true);
        assert_eq!(v.get_cursor().get_name(), "b");
        settings::set_bool("ShowParentFolder", true);
    }
}
