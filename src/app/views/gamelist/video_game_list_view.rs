//! Port of `es-app/src/views/gamelist/VideoGameListView.{h,cpp}`.
//!
//! Same structure as the detailed view (see `detailed_game_list_view`),
//! plus the video, created with `video::create_video_component` (the
//! player ES picks with `#ifdef _OMX_`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::basic_game_list_view::{BasicGameListView, BasicGameListViewImpl};
use super::batocera_details::BatoceraPanel;
use super::detailed_game_list_view::{
    MetaDataPanel, fade_components, is_scrolling_without_medias, register_fade, show_folder_preview,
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

    /// Batocera's elements and per-game theme files (V10, V12).
    batocera: BatoceraPanel,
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
        };
        let size = v.basic.simple.base.size();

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
            if list.size() == 0 || is_scrolling_without_medias(list.is_scrolling()) {
                None
            } else {
                Some(list.get_selected().clone())
            }
        };
        // Batocera (X2): `FileData::setSelectedGame` for the game the panel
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
                // Batocera (V10): the game's own theme file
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

                self.video
                    .borrow_mut()
                    .set_image_async(&file.get_thumbnail_path());
                self.thumbnail
                    .borrow_mut()
                    .set_image_async(&file.get_thumbnail_path(), false);
                // Batocera: no marquee of ES's (see `apply_theme`)
                if !self.basic.simple.theme.is_batocera() {
                    self.marquee
                        .borrow_mut()
                        .set_image_async(&file.get_marquee_path(), false);
                }
                self.image
                    .borrow_mut()
                    .set_image_async(&file.get_image_path(), false);

                self.md.set_values(&file);

                // Batocera (V9, V12)
                show_folder_preview(&self.md, &self.image, &file);
                self.batocera.update(&file);
                self.update_theme_extras_bindings(Some(&file));

                false
            }
        };

        fade_components(&mut self.fades, fading_out);
    }

    /// `onThemeChanged` with `theme` (the view's, or a game's own theme,
    /// V10); `mTheme` is not changed.
    fn apply_theme(&mut self, theme: &Rc<ThemeData>) {
        self.basic_on_theme_changed(theme);

        use theme_flags::*;
        let name = self.get_name();
        self.thumbnail.borrow_mut().apply_theme(
            theme,
            name,
            "md_thumbnail",
            POSITION | SIZE | Z_INDEX | ROTATION | VISIBLE,
        );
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
        self.video.borrow_mut().apply_theme(
            theme,
            name,
            "md_video",
            POSITION | SIZE | DELAY | Z_INDEX | ROTATION | VISIBLE,
        );
        self.md
            .name
            .borrow_mut()
            .apply_theme(theme, name, "md_name", ALL);

        self.md
            .apply_theme(theme, name, self.basic.simple.base.size());

        // Batocera (V12): the new elements of a Batocera theme
        self.batocera
            .on_theme_changed(theme, name, &mut self.basic.simple.base);

        // Batocera: `md_marquee` is one of the info panel's media images
        // (`BatoceraDetails`, the wheel as its fallback); its views have no
        // marquee of ES's, which would draw it a second time
        if theme.is_batocera() {
            let mut marquee = self.marquee.borrow_mut();
            marquee.set_visible(false);
            // the image of a RetroPie theme shown before
            marquee.set_image("", false);
        }

        self.basic.simple.base.sort_children();
    }

    /// The metadata components (labels, values, name, description).
    pub fn md(&self) -> &MetaDataPanel {
        &self.md
    }

    /// `mVideo`.
    pub fn video(&self) -> &Rc<RefCell<VideoComponent>> {
        &self.video
    }

    /// `mImage`.
    pub fn image(&self) -> &Rc<RefCell<ImageComponent>> {
        &self.image
    }

    /// `mThumbnail`.
    pub fn thumbnail(&self) -> &Rc<RefCell<ImageComponent>> {
        &self.thumbnail
    }

    /// `mMarquee`.
    pub fn marquee(&self) -> &Rc<RefCell<ImageComponent>> {
        &self.marquee
    }

    /// `mVideoPlaying`.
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
    fn set_theme_name(&mut self, name: &str) {
        self.basic.simple.custom_theme_name =
            (!name.is_empty()).then(|| i_game_list_view::intern_theme_name(name));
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
        for c in &self.basic.simple.base.children {
            c.borrow_mut().on_show();
        }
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
    fn get_help_style(&mut self) -> HelpStyle {
        i_game_list_view::get_help_style(&self.basic.simple.theme, self.get_name())
    }
    /// `GuiComponent::onHide`, then the info panel update of the list's
    /// STOPPED event when hiding stopped its scrolling (see
    /// `TextListComponent::on_hide`).
    fn on_hide(&mut self) {
        self.basic.simple.showing = false;
        for c in &self.basic.simple.base.children {
            c.borrow_mut().on_hide();
        }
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
}
