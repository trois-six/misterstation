//! Port of `es-app/src/views/gamelist/VideoGameListView.{h,cpp}`.
//!
//! Same structure as the detailed view (see `detailed_game_list_view`),
//! plus the video, created with `video::create_video_component` (the
//! player ES picks with `#ifdef _OMX_`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::basic_game_list_view::{BasicGameListView, BasicGameListViewImpl};
use super::batocera_details::{BatoceraPanel, FolderGrid, md_media_flags, view_video_snapshot};
use super::detailed_game_list_view::{
    FolderPreviewHosts, MetaDataPanel, apply_media_themes, fade_components,
    hide_es_marquee_with_batocera_themes, info_panel_game, list_place, panel_artwork,
    register_fade, show_folder_preview,
};
use super::i_game_list_view::{self, ComponentAnimations, IGameListView, add_child};
use super::i_simple_game_list_view::{ISimpleGameListView, SimpleGameListView};
use crate::app::components::text_list_component::Alignment as ListAlignment;
use crate::app::file_data::{FileChangeType, FileDataRef};
use crate::app::views::view_controller;
use crate::core::components::i_list::IListComponent;
use crate::core::components::image_component::ImageComponent;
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

/// `class VideoGameListView : public BasicGameListView`.
pub struct VideoGameListView {
    basic: BasicGameListView,

    thumbnail: Rc<RefCell<ImageComponent>>,
    marquee: Rc<RefCell<ImageComponent>>,
    video: Rc<RefCell<VideoComponent>>,
    image: Rc<RefCell<ImageComponent>>,

    md: MetaDataPanel,

    video_playing: bool,

    fades: ComponentAnimations,
    cursor_changed: Rc<Cell<bool>>,

    /// Batocera's elements and per-game theme files.
    batocera: BatoceraPanel,
    /// Batocera's folder thumbnail grid, made for the first folder
    /// shown.
    folder_grid: Option<Rc<RefCell<FolderGrid>>>,
}

impl VideoGameListView {
    /// `VideoGameListView(window, root)`.
    pub fn new(root: &FileDataRef) -> Self {
        let basic = BasicGameListView::new(root);

        let padding = 0.01;

        // Create the correct type of video window
        #[cfg(feature = "omxplayer")]
        crate::core::utils::file_system_util::remove_file(
            &crate::core::components::video_component::get_title_path(),
        );
        let video = video::create_video_component(VideoUse::GameList);

        let mut v = Self {
            basic,
            thumbnail: gui_component::make(ImageComponent::new()),
            marquee: gui_component::make(ImageComponent::new()),
            video,
            image: gui_component::make(ImageComponent::new()),
            md: MetaDataPanel::new(),
            video_playing: false,
            fades: ComponentAnimations::new(),
            cursor_changed: Rc::new(Cell::new(false)),
            batocera: BatoceraPanel::default(),
            folder_grid: None,
        };
        // Degauss: the game's artwork keeps its shape on the display
        for image in [&v.thumbnail, &v.marquee, &v.image] {
            image.borrow_mut().set_artwork(true);
        }
        let size = v.basic.simple.base.size();
        // Not in ES: the game's media loaded visible first (see
        // `defers_images`)
        if v.basic.simple.defer_images {
            for image in [&v.thumbnail, &v.marquee, &v.image] {
                image.borrow_mut().set_deferred();
            }
        }

        {
            let mut list = v.basic.list.borrow_mut();
            let y = list.get_position().y;
            list.set_position(size.x * (0.50 + padding), y, 0.0);
            let h = list.get_size().y;
            list.set_size(size.x * (0.50 - padding), h);
            list.set_alignment(ListAlignment::Left);
            let flag = v.cursor_changed.clone();
            list.set_cursor_changed_callback(Some(Rc::new(move |_state| flag.set(true))));
        }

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
        add_child(&mut v.basic.simple.base, v.image.clone());

        // Video
        {
            let mut video = v.video.borrow_mut();
            video.set_origin(0.5, 0.5);
            video.set_position(size.x * 0.25, size.y * 0.4, 0.0);
            video.set_size(size.x * (0.5 - 2.0 * padding), size.y * 0.4);
            video.set_default_z_index(30.0);
        }
        add_child(&mut v.basic.simple.base, v.video.clone());

        // Thumbnail
        // Default to off the screen
        {
            let mut thumbnail = v.thumbnail.borrow_mut();
            thumbnail.set_origin(0.5, 0.5);
            thumbnail.set_position(2.0, 2.0, 0.0);
            thumbnail.set_max_size(size.x, size.y);
            thumbnail.set_default_z_index(35.0);
            thumbnail.set_visible(false);
        }
        add_child(&mut v.basic.simple.base, v.thumbnail.clone());

        // Marquee
        // Default to off the screen
        {
            let mut marquee = v.marquee.borrow_mut();
            marquee.set_origin(0.5, 0.5);
            marquee.set_position(2.0, 2.0, 0.0);
            marquee.set_max_size(size.x, size.y);
            marquee.set_default_z_index(35.0);
        }
        // ES quirk: hides the image again instead of the marquee, which
        // stays visible.
        v.image.borrow_mut().set_visible(false);
        add_child(&mut v.basic.simple.base, v.marquee.clone());

        v.md.add_children(&mut v.basic.simple.base, padding);

        // the components updateInfoPanel fades, in its order
        for c in v.md.get_md_values() {
            register_fade(&mut v.fades, c);
        }
        register_fade(&mut v.fades, v.thumbnail.clone());
        register_fade(&mut v.fades, v.marquee.clone());
        register_fade(&mut v.fades, v.video.clone());
        let container = v.md.desc_container.borrow().id();
        v.fades.register(v.md.description.clone(), container);
        register_fade(&mut v.fades, v.image.clone());
        register_fade(&mut v.fades, v.md.name.clone());
        for c in v.md.get_md_labels() {
            register_fade(&mut v.fades, c);
        }

        v.init_md_labels();
        v.init_md_values();
        v
    }

    /// `initMDLabels()`.
    fn init_md_labels(&self) {
        self.md.init_md_labels(self.basic.simple.base.size());
    }

    /// `initMDValues()`.
    fn init_md_values(&self) {
        self.md.init_md_values(self.basic.simple.base.size());
    }

    /// `updateInfoPanel()`.
    fn update_info_panel(&mut self) {
        self.cursor_changed.set(false);
        let file = {
            let list = self.basic.list.borrow();
            info_panel_game(list.size(), list.is_scrolling(), || {
                list.get_selected().clone()
            })
        };
        // Batocera: `FileData::setSelectedGame` for the game the panel
        // shows (none while scrolling fast, unless `ScrollLoadMedias` asks
        // for every game: Batocera's `isScrolling()` is false then), only
        // while the view is shown (Batocera's `updateInfoPanel` returns
        // early when hidden; ES's panel is still updated here)
        if let Some(file) = file.as_ref().filter(|_| self.basic.simple.showing) {
            super::set_selected_game(file);
        }

        let fading_out = match file {
            None => {
                let mut video = self.video.borrow_mut();
                video.set_video("");
                video.set_image("");
                self.video_playing = false;
                //mMarquee.setImage("");
                //mDescription.setText("");
                true
            }
            Some(file) => {
                // Batocera: the game's own theme file
                let theme = self.basic.simple.theme.clone();
                if let Some(custom) = self.batocera.per_game_theme(&theme, self.get_name(), &file) {
                    self.apply_theme(&custom);
                }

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
                        &self.basic.simple.theme,
                        video.video().config().snapshot_source,
                        &file,
                    );
                    video.set_image_async(&snapshot);
                }
                self.thumbnail
                    .borrow_mut()
                    .set_image_async(&file.get_shown_thumbnail_path(), false);
                // Batocera: no marquee of ES's (see `apply_theme`)
                if !self.basic.simple.theme.is_batocera() {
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
                    video_view: true,
                };
                show_folder_preview(
                    &hosts,
                    &mut self.folder_grid,
                    &mut self.basic.simple.base,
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
        self.basic_on_theme_changed(theme);

        use theme_flags::*;
        let name = self.get_name();
        apply_media_themes(theme, name, &self.thumbnail, &self.marquee, &self.image);
        // Batocera: `ALL ^ PATH` with its themes (the picture's effects)
        self.video.borrow_mut().apply_theme(
            theme,
            name,
            "md_video",
            md_media_flags(
                theme,
                POSITION | SIZE | DELAY | Z_INDEX | ROTATION | VISIBLE,
            ),
        );
        self.md
            .name
            .borrow_mut()
            .apply_theme(theme, name, "md_name", ALL);

        self.md
            .apply_theme(theme, name, self.basic.simple.base.size());

        // Batocera: the new elements of a Batocera theme
        self.batocera
            .on_theme_changed(theme, name, &mut self.basic.simple.base);

        hide_es_marquee_with_batocera_themes(theme, &self.marquee);

        self.basic.simple.base.sort_children();
    }

    /// `mVideoPlaying`.
    #[cfg(test)]
    pub fn is_video_playing(&self) -> bool {
        self.video_playing
    }
}

/// Whether `pos` lies strictly inside the screen, beyond `min` on each axis
/// (the launch target checks of the video and grid views).
pub(crate) fn on_screen(pos: Vec3, min: f32, screen_width: f32, screen_height: f32) -> bool {
    pos.x < screen_width && pos.x > min && pos.y < screen_height && pos.y > min
}

impl BasicGameListViewImpl for VideoGameListView {
    fn basic(&self) -> &BasicGameListView {
        &self.basic
    }
    fn basic_mut(&mut self) -> &mut BasicGameListView {
        &mut self.basic
    }
}

impl SimpleGameListView for VideoGameListView {
    fn simple(&self) -> &ISimpleGameListView {
        &self.basic.simple
    }
    fn simple_mut(&mut self) -> &mut ISimpleGameListView {
        &mut self.basic.simple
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
        if self.cursor_changed.get() {
            self.update_info_panel();
        }
    }
    fn advance_component_animations(&mut self, child: &ComponentRef, delta_time: i32) {
        let id = child.borrow().id();
        self.fades.advance_for(id, delta_time);
    }
}

impl IGameListView for VideoGameListView {
    fn on_file_changed(&mut self, file: &FileDataRef, change: FileChangeType) {
        self.basic_on_file_changed(file, change);
    }
    fn on_theme_changed(&mut self, theme: &Rc<ThemeData>) {
        self.apply_theme(theme);
        // Batocera: the new elements show the selected game
        if self.basic.simple.showing && theme.is_batocera() {
            self.update_info_panel();
        }
    }
    fn set_theme(&mut self, theme: &Rc<ThemeData>) {
        self.basic.simple.theme = theme.clone();
        self.on_theme_changed(theme);
    }
    fn get_theme(&self) -> Rc<ThemeData> {
        self.basic.simple.theme.clone()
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
        self.basic.simple.custom_theme_name.unwrap_or("video")
    }
    fn open_folder(&self) -> Option<FileDataRef> {
        self.simple().cursor_stack.last().cloned()
    }
    fn cursor_place(&self) -> Option<(usize, usize)> {
        list_place(self.basic.list.borrow().ilist())
    }
    fn prefetch_artwork(&self, index: usize) -> Vec<Rc<TextureResource>> {
        let list = self.basic.list.borrow();
        let Some(entry) = list.ilist().entries.get(index) else {
            return Vec::new();
        };
        panel_artwork(
            &entry.object,
            &self.basic.simple.theme,
            &self.image,
            Some(&self.thumbnail),
            &self.marquee,
            Some(&self.video),
        )
    }
    fn set_theme_name(&mut self, name: &str) {
        self.basic.simple.custom_theme_name =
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
        let thumbnail = self.thumbnail.borrow();
        let image = self.image.borrow();
        let header_image = self.basic.simple.header_image.borrow();
        let video = self.video.borrow();
        if marquee.has_image()
            && on_screen(marquee.get_position(), 0.0, screen_width, screen_height)
        {
            target = center(&*marquee);
        } else if thumbnail.has_image()
            && on_screen(thumbnail.get_position(), 2.0, screen_width, screen_height)
        {
            target = center(&*thumbnail);
        } else if image.has_image()
            && on_screen(image.get_position(), 2.0, screen_width, screen_height)
        {
            target = center(&*image);
        } else if header_image.has_image()
            && on_screen(
                header_image.get_position(),
                0.0,
                screen_width,
                screen_height,
            )
        {
            target = center(&*header_image);
        } else if on_screen(video.get_position(), 0.0, screen_width, screen_height) {
            target = center(&*video);
        }

        // the controller hides this view first: launch right after this input
        let game = game.clone();
        window::defer(move || view_controller::get().launch(&game, target));
    }
}

impl GuiComponent for VideoGameListView {
    fn base(&self) -> &GuiComponentBase {
        &self.basic.simple.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.basic.simple.base
    }
    fn on_show(&mut self) {
        // GuiComponent::onShow
        self.basic.simple.showing = true;
        self.basic.simple.base.show_children();
        self.update_info_panel();
    }
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.simple_input(config, input)
    }
    fn update(&mut self, delta_time: i32) {
        // BasicGameListView::update
        self.basic.simple.base.update_self(delta_time);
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
        self.basic.list.borrow_mut().on_mouse_wheel(delta)
    }
    fn get_help_style(&mut self) -> HelpStyle {
        i_game_list_view::get_help_style(&self.basic.simple.theme, self.get_name())
    }
    /// `GuiComponent::onHide`, then the info panel update of the list's
    /// STOPPED event when hiding stopped its scrolling (see
    /// `TextListComponent::on_hide`).
    fn on_hide(&mut self) {
        self.basic.simple.showing = false;
        self.basic.simple.base.hide_children();
        self.cursor_changed_hook();
    }
    fn on_focus_lost(&mut self) {
        self.md.desc_container.borrow_mut().reset();
        self.basic.list.borrow_mut().stop_scrolling(true);
        self.cursor_changed_hook();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::views::view_controller::test_util::*;

    #[test]
    fn video_panel_and_launch_target() {
        let env = setup();
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name>\
             <video>./a.mp4</video></game></gameList>",
        );
        let s = add_system(&env, "nes", &["a.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = VideoGameListView::new(s.get_root_folder());
        v.set_theme(&s.get_theme());
        assert_eq!(v.get_name(), "video");
        // ES quirk: the marquee stays visible, the image is hidden twice
        assert!(v.marquee.borrow().is_visible());
        assert!(!v.image.borrow().is_visible());
        assert!(!v.thumbnail.borrow().is_visible());
        assert_eq!(
            v.video.borrow().get_position(),
            Vec3::new(320.0, 288.0, 0.0)
        );

        // the panel is filled when the view is shown
        assert!(!v.is_video_playing());
        v.on_show();
        assert!(v.is_video_playing());
        assert!(v.video.borrow().video().video_path().ends_with("a.mp4"));
        assert_eq!(v.md.name.borrow().text(), "Alpha");

        v.on_hide();
    }

    /// The NeoGeo theme's video view (Batocera 43.1, 1920x1080):
    /// the metadata labels and values hidden at `2 2` with their own sizes,
    /// the description styled but not placed.
    const NEOGEO_VIDEO: &str = "<theme><formatVersion>7</formatVersion><view name=\"video\">\
        <text name=\"md_lbl_rating, md_lbl_releasedate, md_lbl_developer, md_lbl_publisher, \
        md_lbl_genre, md_lbl_players, md_lbl_lastplayed, md_lbl_playcount\">\
        <color>393a3b</color><forceUppercase>1</forceUppercase><fontSize>0.03</fontSize>\
        <size>0.12 0.04</size><pos>2 2</pos></text>\
        <text name=\"md_developer, md_publisher, md_genre, md_playcount\">\
        <color>393a3b</color><forceUppercase>1</forceUppercase><fontSize>0.03</fontSize>\
        <size>0.14 0.04</size><pos>2 2</pos></text>\
        <text name=\"md_description\"><color>393a3b</color><forceUppercase>1</forceUppercase>\
        <fontSize>0.03</fontSize></text>\
        <rating name=\"md_rating\"><pos>0.6651041666666667 0.8759259259259259</pos>\
        <size>0.0395833333333333 0.0703703703703704</size></rating>\
        </view></theme>";

    #[test]
    fn batocera_description_is_one_scrolling_line_at_the_bottom() {
        use crate::app::views::gamelist::detailed_game_list_view::small_font;
        use crate::core::components::text_component::AutoScroll;
        use crate::core::resources::font::DEFAULT_LINE_SPACING;

        let env = setup();
        let _rec = crate::core::components::test_util::Recorder::install(1920, 1080);
        env.write("nes/theme.xml", NEOGEO_VIDEO);
        let desc = "Think like Bond, act like Bond, and experience an entirely new Bond \
                    adventure. James Bond, the world's greatest secret agent, returns.";
        env.write(
            "nes/gamelist.xml",
            &format!(
                "<gameList><game><path>./a.nes</path><name>Alpha</name><desc>{desc}</desc>\
                 </game></gameList>"
            ),
        );
        let s = add_system(&env, "nes", &["a.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        assert!(s.get_theme().is_batocera());
        let mut v = VideoGameListView::new(s.get_root_folder());
        v.set_theme(&s.get_theme());
        v.on_show();

        // Batocera's default layout, values one line tall (empty or not)
        // at their label's top: five rows of a line plus 1 % from 62.5 %,
        // then 1 %; with Batocera's font (a 54 px line) (19.2, 999) and
        // 921.6 x 81, as Batocera 43.1 draws it
        let line = small_font().get_height(DEFAULT_LINE_SPACING);
        let (pos, size) = {
            let c = v.md.desc_container.borrow();
            (c.get_position(), c.get_size())
        };
        let y = 1080.0 * 0.675 + 5.0 * line;
        assert!((pos.x - 19.2).abs() < 1e-3, "{pos:?}");
        assert!((pos.y - y).abs() < 1e-2, "{pos:?} vs {y}");
        assert!((size.x - 921.6).abs() < 1e-2, "{size:?}");
        assert!((pos.y + size.y - 1080.0).abs() < 1e-2, "{size:?}");

        // under 1.8 lines of its font: the first line, whole, in a box of
        // the container's size
        let mut d = v.md.description.borrow_mut();
        let f = d.get_font().unwrap();
        assert!(size.y <= f.get_height(1.5) * 1.8);
        assert_eq!(d.get_size(), size);
        assert_eq!(d.auto_scroll(), AutoScroll::Vertical);
        let upper = crate::core::utils::string_util::to_upper(desc);
        assert_eq!(
            d.text_cache().unwrap().metrics.size,
            f.size_text(&upper, 1.5)
        );

        // the whole text, wrapped, is taller than the box: after 6 s the
        // line scrolls up, 1 px every 150 ms
        d.update(6000 - 150);
        assert_eq!(d.marquee_offsets().0, 0);
        d.update(150 * 10);
        assert_eq!(d.marquee_offsets().0, 10);
    }

    #[test]
    fn video_snapshot_is_the_image_with_batocera_themes() {
        let env = setup();
        let gamelist = "<gameList><game><path>./a.nes</path><name>Alpha</name>\
             <image>./a.png</image><thumbnail>./a-thumb.png</thumbnail>\
             <video>./a.mp4</video></game></gameList>";
        let snapshot = |theme: Option<&str>, system: &str| {
            if let Some(theme) = theme {
                env.write(&format!("{system}/theme.xml"), theme);
            }
            env.write(&format!("{system}/gamelist.xml"), gamelist);
            let s = add_system(&env, system, &["a.nes"]);
            crate::app::collection_system_manager::ensure_init_for_tests();
            assert_eq!(s.get_theme().is_batocera(), theme.is_some());
            let mut v = VideoGameListView::new(s.get_root_folder());
            v.set_theme(&s.get_theme());
            v.on_show();
            let path = v.video.borrow().video().static_image_path.clone();
            v.on_hide();
            path
        };
        // Batocera: the game's image (`setSnapshotSource(IMAGE)`), so the
        // start delay shows it instead of a black box
        assert!(snapshot(Some(NEOGEO_VIDEO), "neogeo").ends_with("/a.png"));
        // a theme's `snapshotSource`
        let thumbnail = NEOGEO_VIDEO.replace(
            "<view name=\"video\">",
            "<view name=\"video\"><video name=\"md_video\">\
             <snapshotSource>thumbnail</snapshotSource></video>",
        );
        assert!(snapshot(Some(&thumbnail), "snes").ends_with("/a-thumb.png"));
        // RetroPie themes: ES's thumbnail
        assert!(snapshot(None, "nes").ends_with("/a-thumb.png"));
        // ... but on a Batocera installation, Batocera's image with every
        // theme
        crate::core::installation::set_batocera_for_test(true);
        assert!(snapshot(None, "gb").ends_with("/a.png"));
        crate::core::installation::set_batocera_for_test(false);
    }

    #[test]
    fn batocera_installation_description_box_is_batocera_s() {
        use crate::core::theme_data::{ThemeEnvironment, environment, set_environment};

        /// Puts the previous theme environment back, even on a failure.
        struct Restore(std::sync::Arc<ThemeEnvironment>);
        impl Drop for Restore {
            fn drop(&mut self) {
                set_environment((*self.0).clone());
            }
        }

        let env = setup();
        let _rec = crate::core::components::test_util::Recorder::install(1920, 1080);
        let _restore = Restore(environment());
        // a Batocera installation: Batocera's default font, Ubuntu
        // Condensed (no `FontScale` at 1080 lines)
        set_environment(ThemeEnvironment {
            batocera_fonts: true,
            ..Default::default()
        });
        env.write("nes/theme.xml", NEOGEO_VIDEO);
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name><desc>A game.</desc>\
             </game></gameList>",
        );
        let s = add_system(&env, "nes", &["a.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let mut v = VideoGameListView::new(s.get_root_folder());
        v.set_theme(&s.get_theme());
        v.on_show();

        // where Batocera 43.1 draws it: (19.2, 999), 921.6 x 81 (a 54 px
        // line of FONT_SIZE_SMALL)
        let c = v.md.desc_container.borrow();
        let (pos, size) = (c.get_position(), c.get_size());
        assert!((pos.x - 19.2).abs() < 1e-3, "{pos:?}");
        assert!((pos.y - 999.0).abs() < 1e-2, "{pos:?}");
        assert!((size.x - 921.6).abs() < 1e-2, "{size:?}");
        assert!((size.y - 81.0).abs() < 1e-2, "{size:?}");
        assert!(
            v.md.description
                .borrow()
                .get_font()
                .unwrap()
                .get_path()
                .ends_with("ubuntu_condensed.ttf")
        );
    }
}
