//! Port of `es-app/src/views/gamelist/GridGameListView.{h,cpp}`.
//!
//! The grid's cursor-changed callback and the info panel fades work like
//! in the detailed view (see `detailed_game_list_view`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::batocera_details::{BatoceraPanel, FolderGrid, md_video_flags, view_video_snapshot};
use super::detailed_game_list_view::{
    FolderPreviewHosts, MetaDataPanel, fade_components, info_panel_game, list_place, panel_artwork,
    register_fade, show_folder_preview,
};
use super::game_binding::GameBindingSource;
use super::game_name_formatter;
use super::i_game_list_view::{self, ComponentAnimations, IGameListView, add_child};
use super::i_simple_game_list_view::{ISimpleGameListView, SimpleGameListView};
use super::video_game_list_view::on_screen;
use crate::app::file_data::{FileChangeType, FileData, FileDataRef, FileType};
use crate::app::views::view_controller;
use crate::core::components::i_list::IListComponent;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::image_grid_component::{ImageGridComponent, ImageSource};
use crate::core::components::theme_ext;
use crate::core::components::video_component::VideoComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{Transform, Vec3};
use crate::core::renderer;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::theme_data::{ThemeData, theme_flags};
use crate::core::video::{self, VideoUse};
use crate::core::window;

/// `ImageGridComponent<FileData*>`.
pub type FileGrid = ImageGridComponent<FileDataRef>;

/// `class GridGameListView : public ISimpleGameListView`.
pub struct GridGameListView {
    simple: ISimpleGameListView,
    grid: Rc<RefCell<FileGrid>>,

    marquee: Rc<RefCell<ImageComponent>>,
    video: Rc<RefCell<VideoComponent>>,
    video_playing: bool,
    image: Rc<RefCell<ImageComponent>>,

    md: MetaDataPanel,

    fades: ComponentAnimations,
    cursor_changed: Rc<Cell<bool>>,

    /// Batocera's elements.
    batocera: BatoceraPanel,
    /// Batocera's folder thumbnail grid, made for the first folder
    /// shown.
    folder_grid: Option<Rc<RefCell<FolderGrid>>>,
}

impl GridGameListView {
    /// `GridGameListView(window, root)`.
    /// Batocera: the grid size chosen for the system (columns, rows),
    /// applied when the theme builds the tiles.
    pub fn set_grid_size_override(&mut self, size: crate::core::math::Vec2) {
        self.grid.borrow_mut().set_grid_size_override(size);
    }

    pub fn new(root: &FileDataRef) -> Self {
        let simple = ISimpleGameListView::new(root);

        let padding = 0.01;

        // Create the correct type of video window
        let video = video::create_video_component(VideoUse::GameList);

        let mut v = Self {
            simple,
            grid: gui_component::make(FileGrid::new()),
            marquee: gui_component::make(ImageComponent::new()),
            video,
            video_playing: false,
            image: gui_component::make(ImageComponent::new()),
            md: MetaDataPanel::new(),
            fades: ComponentAnimations::new(),
            cursor_changed: Rc::new(Cell::new(false)),
            batocera: BatoceraPanel::default(),
            folder_grid: None,
        };
        // Degauss: the game's artwork keeps its shape on the display (the
        // tiles' images are the grid's)
        for image in [&v.marquee, &v.image] {
            image.borrow_mut().set_artwork(true);
        }
        // Batocera: a press held on a tile is the long press of A
        v.grid
            .borrow_mut()
            .set_long_mouse_click(Some(super::i_simple_game_list_view::long_mouse_click));
        let size = v.simple.base.size();
        // Not in ES: the game's media and the tiles loaded visible first
        // (see `defers_images`)
        if v.simple.defer_images {
            for image in [&v.marquee, &v.image] {
                image.borrow_mut().set_deferred();
            }
            v.grid.borrow_mut().set_deferred_tiles();
        }

        // the components updateInfoPanel fades, in its order
        for c in v.md.get_md_values() {
            register_fade(&mut v.fades, c);
        }
        let container = v.md.desc_container.borrow().id();
        v.fades.register(v.md.description.clone(), container);
        register_fade(&mut v.fades, v.md.name.clone());
        register_fade(&mut v.fades, v.marquee.clone());
        register_fade(&mut v.fades, v.video.clone());
        register_fade(&mut v.fades, v.image.clone());
        for c in v.md.get_md_labels() {
            register_fade(&mut v.fades, c);
        }

        {
            let mut grid = v.grid.borrow_mut();
            grid.set_position(size.x * 0.1, size.y * 0.1, 0.0);
            grid.set_default_z_index(20.0);
            let flag = v.cursor_changed.clone();
            grid.set_cursor_changed_callback(Some(Rc::new(move |_state| flag.set(true))));
            // Batocera themes' <itemTemplate>: each tile's instance is bound
            // to its game (only called when the theme has a template)
            grid.set_item_template_binder(Some(Rc::new(
                |file: &FileDataRef, instance: &ComponentRef| {
                    theme_ext::update_bindings(
                        instance,
                        &GameBindingSource::new(Some(file.clone())),
                    );
                },
            )));
        }
        add_child(&mut v.simple.base, v.grid.clone());

        v.populate_list(&root.get_children_list_to_display());

        v.md.add_children(&mut v.simple.base, padding);

        // Image
        // Default to off the screen
        {
            let mut image = v.image.borrow_mut();
            image.set_origin(0.5, 0.5);
            image.set_position(2.0, 2.0, 0.0);
            image.set_max_size(size.x, size.y);
            image.set_default_z_index(30.0);
            image.set_visible(false);
        }
        add_child(&mut v.simple.base, v.image.clone());

        // Video
        // Default to off the screen
        {
            let mut video = v.video.borrow_mut();
            video.set_origin(0.5, 0.5);
            video.set_position(2.0, 2.0, 0.0);
            video.set_size(size.x, size.y);
            video.set_default_z_index(30.0);
            video.set_visible(false);
        }
        add_child(&mut v.simple.base, v.video.clone());

        // Marquee
        // Default to off the screen
        {
            let mut marquee = v.marquee.borrow_mut();
            marquee.set_origin(0.5, 0.5);
            marquee.set_position(2.0, 2.0, 0.0);
            marquee.set_max_size(size.x, size.y);
            marquee.set_default_z_index(35.0);
            marquee.set_visible(false);
        }
        add_child(&mut v.simple.base, v.marquee.clone());

        v.init_md_labels();
        v.init_md_values();
        v.update_info_panel();
        v
    }

    /// `getImagePath(file)`: the image of the grid's image source.
    fn get_image_path(&self, file: &FileData) -> String {
        let src = self.grid.borrow().get_image_source();

        if src == ImageSource::Image {
            return file.get_shown_image_path();
        } else if src == ImageSource::Marquee {
            let marquee = file.get_marquee_path();
            // Batocera: a game without a marquee shows its thumbnail
            if !marquee.is_empty() || !self.simple.theme.is_batocera() {
                return marquee;
            }
        }

        file.get_shown_thumbnail_path()
    }

    /// `initMDLabels()`.
    fn init_md_labels(&self) {
        self.md.init_md_labels(self.simple.base.size());
    }

    /// `initMDValues()`.
    fn init_md_values(&self) {
        self.md.init_md_values(self.simple.base.size());
    }

    /// `updateInfoPanel()`.
    fn update_info_panel(&mut self) {
        self.cursor_changed.set(false);
        let file = {
            let grid = self.grid.borrow();
            info_panel_game(grid.size(), grid.is_scrolling(), || {
                grid.get_selected().clone()
            })
        };
        // Batocera: `FileData::setSelectedGame` for the game the panel
        // shows (none while scrolling fast, unless `ScrollLoadMedias` asks
        // for every game: Batocera's `isScrolling()` is false then), only
        // while the view is shown (Batocera's `updateInfoPanel` returns
        // early when hidden; ES's panel is still updated here)
        if let Some(file) = file.as_ref().filter(|_| self.simple.showing) {
            super::set_selected_game(file);
        }

        let fading_out = match file {
            None => {
                let mut video = self.video.borrow_mut();
                video.set_video("");
                video.set_image("");
                self.video_playing = false;

                //mDescription.setText("");
                true
            }
            Some(file) => {
                {
                    let mut video = self.video.borrow_mut();
                    if !video.set_video(&file.get_video_path()) {
                        video.set_default_video();
                    }
                }
                self.video_playing = true;

                // Batocera: the snapshot is the game's image (see
                // `view_video_snapshot`)
                {
                    let mut video = self.video.borrow_mut();
                    let snapshot = view_video_snapshot(
                        &self.simple.theme,
                        video.video().config().snapshot_source,
                        &file,
                    );
                    video.set_image_async(&snapshot);
                }
                // Batocera: no marquee of ES's (see `apply_theme`)
                if !self.simple.theme.is_batocera() {
                    self.marquee
                        .borrow_mut()
                        .set_image_async(&file.get_marquee_path(), false);
                }
                self.image
                    .borrow_mut()
                    .set_image_async(&file.get_shown_image_path(), false);

                self.md.set_values(&file);

                // Batocera
                let hosts = FolderPreviewHosts {
                    md: &self.md,
                    image: &self.image,
                    video: Some(&self.video),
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

    /// `addPlaceholder()`.
    fn add_placeholder(&mut self) {
        // empty grid - add a placeholder
        let system = self.simple.root.get_system();
        let placeholder = FileData::new(
            FileType::Placeholder,
            "<No Entries Found>",
            system.get_system_env_data(),
            &system,
        );
        let name = placeholder.get_name();
        self.grid.borrow_mut().add(&name, "", placeholder);
    }
}

impl SimpleGameListView for GridGameListView {
    fn simple(&self) -> &ISimpleGameListView {
        &self.simple
    }
    fn simple_mut(&mut self) -> &mut ISimpleGameListView {
        &mut self.simple
    }
    fn get_quick_system_select_right_button(&self) -> &'static str {
        "rightshoulder"
    }
    fn get_quick_system_select_left_button(&self) -> &'static str {
        "leftshoulder"
    }
    fn get_file_data_entries(&self) -> Vec<FileDataRef> {
        // (a theme may group or sort the tiles)
        let grid = self.grid.borrow();
        grid.objects_in_source_order()
            .into_iter()
            .cloned()
            .collect()
    }
    fn populate_list(&mut self, files: &[FileDataRef]) {
        self.grid.borrow_mut().clear();
        self.cursor_changed_hook();
        let full_name = self.simple.root.get_system().get_full_name().to_owned();
        self.simple.header_text.borrow_mut().set_text(&full_name);
        if !files.is_empty() {
            // Batocera: `GameNameFormatter`, all of it with a `batocera`
            // theme, the opt-in decorations with a RetroPie one
            // (a tile's text has no image: no region flag)
            let system = self.simple.root.get_system();
            let folder = self.simple.shown_folder();
            let formatter = game_name_formatter::GameNameFormatter::for_list(&system, &folder);
            let names = crate::app::file_data::ShowFilenamesMemo::default();
            for it in files {
                let image_path = self.get_image_path(it);
                let name = match &formatter {
                    Some(f) => f.get_display_name(it).text,
                    None => it.get_name_with(&names),
                };
                self.grid.borrow_mut().add(&name, &image_path, it.clone());
            }
        } else {
            self.add_placeholder();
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

impl IGameListView for GridGameListView {
    fn on_file_changed(&mut self, file: &FileDataRef, change: FileChangeType) {
        self.simple_on_file_changed(file, change);
    }
    fn on_theme_changed(&mut self, theme: &Rc<ThemeData>) {
        self.simple_on_theme_changed(theme);

        use theme_flags::*;
        let name = self.get_name();

        self.grid
            .borrow_mut()
            .apply_theme(theme, name, "gamegrid", ALL);
        self.md
            .name
            .borrow_mut()
            .apply_theme(theme, name, "md_name", ALL);
        self.marquee.borrow_mut().apply_theme(
            theme,
            name,
            "md_marquee",
            POSITION | SIZE | Z_INDEX | ROTATION | VISIBLE,
        );
        self.image.borrow_mut().apply_theme(
            theme,
            name,
            "md_image",
            POSITION | SIZE | Z_INDEX | ROTATION | VISIBLE,
        );
        // Batocera: `ALL ^ PATH` with its themes (the picture's effects)
        self.video.borrow_mut().apply_theme(
            theme,
            name,
            "md_video",
            md_video_flags(
                theme,
                POSITION | SIZE | DELAY | Z_INDEX | ROTATION | VISIBLE,
            ),
        );
        if theme.is_batocera() {
            // Batocera: its grid view has no default md_marquee, md_image or
            // md_video, they exist only when the theme defines them as
            // elements of their own type (DetailedContainer::loadIfThemed).
            // A <control> of that name (storyboards, clip rectangle, like
            // carbon's animated info bar) doesn't create them, where ES's
            // applyTheme would show the default component at its off-screen
            // position (2, 2), the screen as its maximum size.
            let themed = |element: &str, r#type: &str| {
                theme.get_element(name, element, "").is_some_and(|e| {
                    e.r#type == r#type && (r#type == "video" || e.properties().next().is_some())
                })
            };
            // `md_marquee` is one of the info panel's media images
            // (`BatoceraDetails`, the wheel as its fallback): no marquee of
            // ES's, which would draw it a second time (its image released)
            let mut marquee = self.marquee.borrow_mut();
            marquee.set_visible(false);
            marquee.set_image("", false);
            drop(marquee);
            if !themed("md_image", "image") {
                self.image.borrow_mut().set_visible(false);
            }
            if !themed("md_video", "video") {
                self.video.borrow_mut().set_visible(false);
            }
        }

        self.md.apply_theme(theme, name, self.simple.base.size());
        if theme.is_batocera()
            && !theme
                .get_element(name, "md_description", "")
                .is_some_and(|e| e.r#type == "text")
        {
            // Batocera: its grid view drops the description when the theme
            // has no `md_description` text (DetailedContainer's
            // onThemeChanged, grid only; a `<control>` of that name is not
            // one); a themed one follows its `visible`
            self.md.desc_container.borrow_mut().set_visible(false);
        }

        // Batocera: the new elements of a Batocera theme
        self.batocera
            .on_grid_theme_changed(theme, name, &mut self.simple.base);

        // Repopulate list in case new theme is displaying a different image.  Preserve selection.
        let file = self.grid.borrow().get_selected().clone();
        let root = self.simple.root.clone();
        self.populate_list(&root.get_children_list_to_display());
        self.grid.borrow_mut().set_cursor(&file);
        self.cursor_changed_hook();

        self.simple.base.sort_children();
    }
    fn set_theme(&mut self, theme: &Rc<ThemeData>) {
        self.simple.theme = theme.clone();
        self.on_theme_changed(theme);
    }
    fn get_theme(&self) -> Rc<ThemeData> {
        self.simple.theme.clone()
    }
    fn get_cursor(&mut self) -> FileDataRef {
        self.grid.borrow().get_selected().clone()
    }
    fn set_cursor(&mut self, file: &FileDataRef, _refresh_list_cursor_pos: bool) {
        let file = &self.listed_entry(file);
        let found = self.grid.borrow_mut().set_cursor(file);
        self.cursor_changed_hook();
        if !found && !file.is_place_holder() {
            let parent = file.get_parent().expect("the cursor has a parent");
            self.populate_list(&parent.get_children_list_to_display());
            self.grid.borrow_mut().set_cursor(file);
            self.cursor_changed_hook();
        }
    }
    fn get_viewport_top(&mut self) -> i32 {
        -1
    }
    fn set_viewport_top(&mut self, _index: i32) {}
    fn remove(&mut self, game: &FileDataRef, delete_file: bool, refresh_view: bool) {
        if delete_file {
            // actually delete the file on the filesystem (Batocera: with
            // the files of a multi-disc game, or the folder of a directory game)
            game.delete_game_files();
        }
        let parent = game.get_parent().expect("a game has a parent");
        if self.get_cursor() == *game {
            // Select next element in list, or prev if none
            let siblings: Vec<FileDataRef> = parent.get_children_list_to_display().clone();
            if let Some(game_pos) = siblings.iter().position(|s| s == game) {
                let game_pos = game_pos as i32;
                if (game_pos + 1) < siblings.len() as i32 {
                    self.set_cursor(&siblings[(game_pos + 1) as usize], false);
                } else if (game_pos - 1) > 0 {
                    // ES quirk: `(gamePos - 1) > 0`, so the first game is
                    // never selected when the second (and last) one is
                    // removed.
                    self.set_cursor(&siblings[(game_pos - 1) as usize], false);
                }
            }
        }
        self.grid.borrow_mut().remove(game);
        self.cursor_changed_hook();
        if self.grid.borrow().size() == 0 {
            self.add_placeholder();
        }
        game.destroy(); // remove before repopulating (removes from parent)

        if refresh_view {
            self.on_file_changed(&parent, FileChangeType::FileRemoved); // update the view, with game removed
        }
    }
    fn get_name(&self) -> &'static str {
        self.simple.custom_theme_name.unwrap_or("grid")
    }
    fn open_folder(&self) -> Option<FileDataRef> {
        self.simple().cursor_stack.last().cloned()
    }
    fn cursor_place(&self) -> Option<(usize, usize)> {
        list_place(self.grid.borrow().ilist())
    }
    fn prefetch_artwork(&self, index: usize) -> Vec<Rc<TextureResource>> {
        let list = self.grid.borrow();
        let Some(entry) = list.ilist().entries.get(index) else {
            return Vec::new();
        };
        panel_artwork(
            &entry.object,
            &self.simple.theme,
            &self.image,
            None,
            &self.marquee,
            Some(&self.video),
        )
    }
    fn set_theme_name(&mut self, name: &str) {
        self.simple.custom_theme_name =
            (!name.is_empty()).then(|| i_game_list_view::intern_theme_name(name));
    }
    fn on_default_version_changed(&mut self, version: &FileDataRef) {
        self.simple_on_default_version_changed(version);
    }
    fn launch(&mut self, game: &FileDataRef) {
        let screen_width = renderer::get_screen_width() as f32;
        let screen_height = renderer::get_screen_height() as f32;

        let mut target = Vec3::new(screen_width / 2.0, screen_height / 2.0, 0.0);

        let center = |c: &dyn GuiComponent| {
            let center = c.get_center();
            Vec3::new(center.x, center.y, 0.0)
        };
        let marquee = self.marquee.borrow();
        let image = self.image.borrow();
        let video = self.video.borrow();
        if marquee.has_image()
            && on_screen(marquee.get_position(), 0.0, screen_width, screen_height)
        {
            target = center(&*marquee);
        } else if image.has_image()
            && on_screen(image.get_position(), 2.0, screen_width, screen_height)
        {
            target = center(&*image);
        } else if on_screen(video.get_position(), 0.0, screen_width, screen_height) {
            target = center(&*video);
        }

        // the controller hides this view first: launch right after this input
        let game = game.clone();
        window::defer(move || view_controller::get().launch(&game, target));
    }
}

impl GuiComponent for GridGameListView {
    fn base(&self) -> &GuiComponentBase {
        &self.simple.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.simple.base
    }
    fn on_show(&mut self) {
        // GuiComponent::onShow
        self.simple.showing = true;
        self.simple.base.show_children();
        self.update_info_panel();
    }
    /// `GuiComponent::onHide`, then the info panel update of the grid's
    /// STOPPED event when hiding stopped its scrolling (see
    /// `ImageGridComponent::on_hide`).
    fn on_hide(&mut self) {
        self.simple.showing = false;
        self.simple.base.hide_children();
        self.cursor_changed_hook();
    }
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_like("left", input) || config.is_mapped_like("right", input) {
            // GuiComponent::input
            let consumed = self.simple.base.input_children(config, input);
            self.cursor_changed_hook();
            return consumed;
        }

        self.simple_input(config, input)
    }
    fn update(&mut self, delta_time: i32) {
        // ISimpleGameListView::update
        self.simple.base.update_self(delta_time);
        self.simple_update_children(delta_time);
        // ES quirk: the video is a child too, so it is updated (and its
        // fade advanced) twice per frame.
        let video: ComponentRef = self.video.clone();
        self.advance_component_animations(&video, delta_time);
        self.video.borrow_mut().update(delta_time);
        self.simple_update_long_presses(delta_time);
    }
    fn render(&mut self, parent_trans: &Transform) {
        i_game_list_view::render(self, parent_trans);
    }
    /// Batocera's (`ISimpleGameListView::getHelpPrompts`).
    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.simple_get_help_prompts()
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
        self.grid.borrow_mut().on_mouse_wheel(delta)
    }
    fn get_help_style(&mut self) -> HelpStyle {
        i_game_list_view::get_help_style(&self.simple.theme, self.get_name())
    }
    fn on_focus_lost(&mut self) {
        self.md.desc_container.borrow_mut().reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::views::view_controller::test_util::*;

    #[test]
    fn grid_cursor_and_theme_repopulation() {
        let env = setup();
        // ES's folder navigation: folders shown, in the sort order
        crate::app::file_data::use_es_folder_display_for_tests();
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "c.nes", "sub/d.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = GridGameListView::new(s.get_root_folder());
        v.set_theme(&s.get_theme());
        assert_eq!(v.get_name(), "grid");
        assert_eq!(v.get_viewport_top(), -1);
        assert_eq!(v.grid.borrow().size(), 4);
        assert_eq!(v.get_quick_system_select_right_button(), "rightshoulder");

        // a game in a folder repopulates the grid with the folder
        let sub = s.get_root_folder().get_children()[3].clone();
        let d = sub.get_children()[0].clone();
        v.set_cursor(&d, false);
        assert_eq!(v.grid.borrow().size(), 1);
        assert!(v.get_cursor() == d);

        // a new theme repopulates from the root and keeps the selection
        let b = s.get_root_folder().get_children()[1].clone();
        v.set_cursor(&b, false);
        assert_eq!(v.grid.borrow().size(), 4);
        v.set_theme(&s.get_theme());
        assert!(v.get_cursor() == b);

        // left / right go to the grid only
        assert!(v.input(&keyboard(), key("right", 1)));
        v.input(&keyboard(), key("right", 0));
        assert!(v.get_cursor() == s.get_root_folder().get_children()[2]);
        assert_eq!(v.md.name.borrow().text(), "c");
    }

    #[test]
    fn the_grid_announces_its_game_only_while_shown() {
        use crate::core::text_to_speech::test_support as tts;
        let env = setup();
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = GridGameListView::new(s.get_root_folder());
        v.set_theme(&s.get_theme());
        tts::start(None);
        let b = s.get_root_folder().get_children()[1].clone();
        // hidden: the panel follows, the reader is silent
        v.set_cursor(&b, false);
        assert_eq!(v.md.name.borrow().text(), "b");
        assert!(tts::take_spoken().is_empty());
        v.on_show();
        assert_eq!(tts::take_spoken(), [("b".to_owned(), false)]);
        v.input(&keyboard(), key("left", 1));
        v.input(&keyboard(), key("left", 0));
        assert_eq!(tts::take_spoken(), [("a".to_owned(), false)]);
        v.on_hide();
        v.set_cursor(&b, false);
        assert!(tts::take_spoken().is_empty());
        tts::finish();
    }

    #[test]
    fn batocera_grid_shows_only_the_media_its_theme_defines() {
        let env = setup();
        // carbon's animated info bar: storyboards on the media of the grid
        // view, nothing that creates them
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"grid\">\
             <control name=\"md_image, md_video, md_marquee\"><clipRect>0 0.16 1 0.78</clipRect>\
             <storyboard event=\"open\">\
             <animation property=\"opacity\" from=\"0\" to=\"1\" duration=\"400\"/>\
             </storyboard></control></view></theme>",
        );
        // elements of their own type create them, except an image without
        // properties
        env.write(
            "snes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"grid\">\
             <control name=\"md_image\"><storyboard event=\"open\"/></control>\
             <image name=\"md_image\"><pos>0.8 0.5</pos><maxSize>0.3 0.3</maxSize></image>\
             <video name=\"md_video\"/><image name=\"md_marquee\"/>\
             </view></theme>",
        );
        // RetroPie: any element shows them, as in ES
        env.write(
            "gb/theme.xml",
            "<theme><formatVersion>6</formatVersion><view name=\"grid\">\
             <image name=\"md_image\"/><video name=\"md_video\"/>\
             <image name=\"md_marquee\"/></view></theme>",
        );
        let visible = |system: &str| {
            let s = add_system(&env, system, &["a.nes"]);
            crate::app::collection_system_manager::ensure_init_for_tests();
            let mut v = GridGameListView::new(s.get_root_folder());
            v.set_theme(&s.get_theme());
            (
                s.get_theme().is_batocera(),
                [
                    v.image.borrow().is_visible(),
                    v.video.borrow().is_visible(),
                    v.marquee.borrow().is_visible(),
                ],
            )
        };
        assert_eq!(visible("nes"), (true, [false, false, false]));
        assert_eq!(visible("snes"), (true, [true, true, false]));
        assert_eq!(visible("gb"), (false, [true, true, true]));
    }

    #[test]
    fn batocera_grid_drops_an_unthemed_description() {
        let env = setup();
        // nothing for md_description (a control is not a text)
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"grid\">\
             <control name=\"md_description\"><storyboard event=\"open\"/></control>\
             </view></theme>",
        );
        env.write(
            "snes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"grid\">\
             <text name=\"md_description\"><pos>0.1 0.8</pos></text></view></theme>",
        );
        env.write(
            "md/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"grid\">\
             <text name=\"md_description\"><visible>false</visible></text></view></theme>",
        );
        // RetroPie: ES's default description stays
        env.write(
            "gb/theme.xml",
            "<theme><formatVersion>6</formatVersion><view name=\"grid\">\
             <text name=\"md_name\"/></view></theme>",
        );
        let shown = |system: &str| {
            let s = add_system(&env, system, &["a.nes"]);
            crate::app::collection_system_manager::ensure_init_for_tests();
            let mut v = GridGameListView::new(s.get_root_folder());
            v.set_theme(&s.get_theme());
            (
                s.get_theme().is_batocera(),
                v.md.desc_container.borrow().is_visible(),
            )
        };
        assert_eq!(shown("nes"), (true, false));
        assert_eq!(shown("snes"), (true, true));
        assert_eq!(shown("md"), (true, false));
        assert_eq!(shown("gb"), (false, true));
    }

    #[test]
    fn a_batocera_grid_shows_its_md_thumbnail() {
        // Batocera's DetailedContainer gives every view its `md_thumbnail`
        // (Alekfull-ARTFLIX's box next to the game name); ES's grid has none
        let env = setup();
        let grid = |version: u32| {
            format!(
                "<theme><formatVersion>{version}</formatVersion><view name=\"grid\">\
                 <image name=\"md_thumbnail\"><pos>0.088 0.89</pos><size>0.10 0</size>\
                 </image></view></theme>"
            )
        };
        env.write("nes/theme.xml", &grid(7));
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>A</name>\
             <thumbnail>./a.png</thumbnail></game>\
             <game><path>./b.nes</path><name>B</name></game></gameList>",
        );
        env.write("nes/a.png", "");
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = GridGameListView::new(s.get_root_folder());
        v.set_theme(&s.get_theme());
        v.on_show();
        let thumbnail = v.batocera.thumbnail().expect("themed md_thumbnail");
        assert!(thumbnail.borrow().has_image());
        assert!(v.batocera.components().len() == 1);
        // a game without one: nothing
        let b = s.get_root_folder().get_children()[1].clone();
        v.set_cursor(&b, false);
        assert!(!thumbnail.borrow().has_image());

        // a custom view (the view is named after it, Alekfull-ARTFLIX's
        // "CoinOps Details")
        v.set_theme_name("Details");
        let custom = "<theme><formatVersion>7</formatVersion><view name=\"grid\"/>\
             <customView name=\"Details\" inherits=\"grid\">\
             <image name=\"md_thumbnail\"><pos>0.088 0.89</pos><size>0.10 0</size>\
             </image></customView></theme>";
        env.write("nes/theme.xml", custom);
        s.load_theme();
        v.set_theme(&s.get_theme());
        assert!(v.batocera.thumbnail().is_some());

        // a RetroPie theme: ES's grid
        env.write("snes/theme.xml", &grid(6));
        let s = add_system(&env, "snes", &["a.nes"]);
        let mut v = GridGameListView::new(s.get_root_folder());
        v.set_theme(&s.get_theme());
        assert!(v.batocera.thumbnail().is_none());
    }

    /// A batocera custom view's `<itemTemplate>` (carbon's `Icons`, the
    /// theme's `defaultView`) is bound to each tile's game: the view sets
    /// the binder before its theme brings the template. Unbound, carbon's
    /// background `path` expression was loaded as a file name and every
    /// tile drew its favorite star over an empty box.
    #[test]
    fn a_batocera_item_template_is_bound_to_the_games() {
        let env = setup();
        env.write(
            "nes/theme.xml",
            "<theme defaultView=\"Icons\"><formatVersion>7</formatVersion>\
             <view name=\"grid\"><imagegrid name=\"gamegrid\"><size>0.95 0.84</size>\
             </imagegrid></view>\
             <customView name=\"Icons\" inherits=\"grid\"><imagegrid name=\"gamegrid\">\
             <autoLayout>0 2</autoLayout><itemTemplate>\
             <image name=\"backgroundOfFolder\"><visible>{game:virtualfolder} || !exists({game:image})</visible>\
             <path>!{game:folder} &amp;&amp; !exists({game:image}) ? \"${themePath}/defgame.png\" :\n\
               \"${themePath}/deffolder.png\"</path></image>\
             <image name=\"imageOfGame\"><path>{game:image}</path></image>\
             <image name=\"favoriteOfGame\"><visible>{game:favorite}</visible>\
             <path>${themePath}/favorite.png</path></image>\
             <text name=\"textOfGame\"><text>{game:name}</text></text>\
             </itemTemplate></imagegrid></customView></theme>",
        );
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>A</name><image>./a.png</image>\
             <favorite>true</favorite></game>\
             <game><path>./b.nes</path><name>B</name></game></gameList>",
        );
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        for f in ["a.png", "defgame.png", "deffolder.png", "favorite.png"] {
            image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255]))
                .save(format!("{}/nes/{f}", env.roms))
                .unwrap();
        }
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = GridGameListView::new(s.get_root_folder());
        v.set_theme_name("Icons");
        v.set_theme(&s.get_theme());
        v.on_show();
        v.grid.borrow_mut().render(&Transform::IDENTITY);

        let children = |c: &ComponentRef| {
            let c = c.borrow();
            theme_ext::as_themed_ref(&*c)
                .and_then(|t| t.theme_ext())
                .map_or(Vec::new(), |e| e.children.clone())
        };
        let prop = |c: &ComponentRef, name: &str| {
            theme_ext::as_themed_ref(&*c.borrow()).and_then(|t| t.get_property(name))
        };
        let text = |s: &str| Some(theme_ext::PropValue::Str(s.to_owned()));
        // the instance showing the game named `name`
        let shown = |name: &str| {
            v.grid
                .borrow()
                .template_instances()
                .iter()
                .map(children)
                .find(|c| prop(&c[3], "text") == text(name))
                .unwrap_or_else(|| panic!("no instance bound to {name}"))
        };

        // A: its image, its favorite star, no default background
        let a = shown("A");
        assert!(!a[0].borrow().is_visible());
        assert!(a[2].borrow().is_visible());
        // B: the default game picture (the expression evaluated, not
        // loaded as a file name), no star
        let b = shown("B");
        assert!(b[0].borrow().is_visible());
        assert!(!b[2].borrow().is_visible());
    }

    /// Batocera's `getImagePath`: a grid of marquees (ARTFLIX's `CoinOps
    /// Details` strip) shows the thumbnail of a game without a marquee;
    /// ES's leaves it empty (the default picture).
    #[test]
    fn a_batocera_marquee_grid_falls_back_to_the_thumbnail() {
        let env = setup();
        let theme = |version: u32| {
            format!(
                "<theme><formatVersion>{version}</formatVersion><view name=\"grid\">\
                 <imagegrid name=\"gamegrid\"><imageSource>marquee</imageSource></imagegrid>\
                 </view></theme>"
            )
        };
        let gamelist = "<gameList><game><path>./a.nes</path><name>A</name>\
             <marquee>./a-marquee.png</marquee><thumbnail>./a.png</thumbnail></game>\
             <game><path>./b.nes</path><name>B</name><thumbnail>./b.png</thumbnail></game>\
             </gameList>";
        for (system, version) in [("nes", 7), ("snes", 6)] {
            env.write(&format!("{system}/theme.xml"), &theme(version));
            env.write(&format!("{system}/gamelist.xml"), gamelist);
            let s = add_system(&env, system, &["a.nes", "b.nes"]);
            let mut v = GridGameListView::new(s.get_root_folder());
            v.set_theme(&s.get_theme());
            let games = s.get_root_folder().get_children();
            let (a, b) = (&games[0], &games[1]);
            assert_eq!(v.get_image_path(a), a.get_marquee_path());
            let expected = if version == 7 {
                b.get_thumbnail_path()
            } else {
                String::new()
            };
            assert!(!b.get_thumbnail_path().is_empty());
            assert_eq!(v.get_image_path(b), expected, "{system}");
        }
    }

    #[test]
    fn a_batocera_md_marquee_is_drawn_once() {
        let env = setup();
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"grid\">\
             <image name=\"md_marquee\"><pos>0.5 0.1</pos><maxSize>0.2 0.1</maxSize></image>\
             </view></theme>",
        );
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>A</name>\
             <marquee>./a.png</marquee></game></gameList>",
        );
        env.write("nes/a.png", "");
        let s = add_system(&env, "nes", &["a.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = GridGameListView::new(s.get_root_folder());
        v.set_theme(&s.get_theme());
        v.on_show();
        v.update_info_panel();
        // Batocera's info panel image (the wheel as fallback), not ES's
        assert!(!v.marquee.borrow().is_visible());
        assert!(v.marquee.borrow().get_texture().is_none());
        let images = v.batocera.components();
        assert_eq!(images.len(), 1);
        assert!(images[0].borrow().is_visible());
    }
}
