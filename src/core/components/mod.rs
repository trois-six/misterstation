//! Port of `es-core/src/components`.

pub mod animated_image_component;
pub mod async_notification_component;
pub mod battery_icon_component;
pub mod battery_text_component;
pub mod busy_component;
pub mod button_component;
pub mod carousel_component;
pub mod clock_component;
pub mod component_grid;
pub mod component_list;
pub mod component_tab;
pub mod container_component;
pub mod controller_activity_component;
pub mod date_time_component;
pub mod date_time_edit_component;
pub mod fps_overlay;
pub mod grid_tile_component;
pub mod help_component;
pub mod i_list;
pub mod image_component;
pub mod image_grid_component;
pub mod image_playlist;
pub mod list_grouping;
pub mod menu_component;
pub mod menu_theme;
pub mod multi_line_menu_entry;
pub mod network_icon_component;
pub mod nine_patch_component;
pub mod option_list_component;
pub mod rectangle_component;
pub mod screen_shader_component;
pub mod scrollable_container;
pub mod scrollbar_component;
pub mod slider_component;
pub mod stack_panel_component;
pub mod storyboard_animator;
pub mod switch_component;
pub mod system_status;
pub mod text_component;
pub mod text_edit_component;
pub mod theme_ext;
pub mod video_component;
// ES builds VideoPlayerComponent only with _OMX_ (Raspberry Pi omxplayer).
#[cfg(feature = "omxplayer")]
pub mod video_player_component;
pub mod video_vlc_component;
pub mod volume_info_component;
pub mod web_image_component;
pub mod window_overlays;

/// Registers the components `ThemeData::makeExtras` instantiates (`image`
/// and `text`), see [`crate::core::theme_data::register_extra_factory`].
/// ES creates them directly; here the registry must be filled on the main
/// thread before any theme is applied. `window::init` calls it.
///
/// Also registers the element types of the `batocera` dialect the core
/// components handle (extras, themed children and item templates, see
/// [`theme_ext`]); the registry is a few function pointers, nothing is
/// created until a `batocera` theme uses them.
pub fn register_theme_extras() {
    image_component::register_theme_extra();
    text_component::register_theme_extra();
    battery_icon_component::register_theme_extra();
    battery_text_component::register_theme_extra();
    clock_component::register_theme_extra();
    container_component::register_theme_extra();
    date_time_component::register_theme_extra();
    network_icon_component::register_theme_extra();
    nine_patch_component::register_theme_extra();
    rectangle_component::register_theme_extra();
    screen_shader_component::register_theme_extra();
    stack_panel_component::register_theme_extra();
    web_image_component::register_theme_extra();
    video_component::register_theme_extra();
}

/// Helpers shared by the component tests.
#[cfg(test)]
pub(crate) mod test_util {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    use crate::core::renderer::{self, Backend, DrawCmd, Geometry};
    use crate::core::theme_data::ThemeData;

    /// Serializes the tests that change or depend on process-wide settings
    /// (`Debug*`, `ShowHelpPrompts`, `ScreenSaverTime`...): settings are a
    /// global like ES's singleton, while tests run in parallel.
    pub fn settings_lock() -> crate::core::test_lock::TestLock {
        crate::core::test_lock::lock()
    }

    /// Restores a 1280x720 screen before code that derives sizes from it
    /// (`FONT_SIZE_*`): the screen size is process-wide and the renderer
    /// tests install tiny screens.
    pub fn screen() {
        renderer::set_screen_size(1280, 720);
    }

    /// A backend keeping every frame's display list.
    #[derive(Clone, Default)]
    pub struct Recorder(pub Rc<RefCell<Vec<Vec<DrawCmd>>>>);

    impl Backend for Recorder {
        fn render(&mut self, cmds: &[DrawCmd], _force: bool) {
            self.0.borrow_mut().push(cmds.to_vec());
        }
    }

    impl Recorder {
        /// Installs a recording backend on a `w`x`h` screen (this thread's
        /// renderer).
        pub fn install(w: i32, h: i32) -> Self {
            let rec = Self::default();
            renderer::init(
                Geometry {
                    window_width: w,
                    window_height: h,
                    screen_width: w,
                    screen_height: h,
                    ..Geometry::default()
                },
                Box::new(rec.clone()),
            );
            rec
        }

        /// Swaps buffers and returns the frame's draw commands.
        pub fn frame(&self) -> Vec<DrawCmd> {
            renderer::swap_buffers();
            self.0.borrow_mut().pop().unwrap_or_default()
        }
    }

    /// Loads a `batocera` theme made of `body` (inside `<theme>`, format
    /// version 7).
    pub fn theme_batocera(body: &str) -> Rc<ThemeData> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.xml");
        std::fs::write(
            &path,
            format!("<theme>\n<formatVersion>7</formatVersion>\n{body}\n</theme>\n"),
        )
        .unwrap();
        let mut t = ThemeData::new();
        t.load_file(&BTreeMap::new(), path.to_str().unwrap())
            .unwrap_or_else(|e| panic!("{}", e.what()));
        assert!(t.is_batocera());
        Rc::new(t)
    }

    /// A `batocera` theme's `menu` view as Batocera's carbon styles it on a
    /// PC: translucent frames (`242424D0`) with a blurring `menuShader`,
    /// the title in `101010`, the text in `969696`, the small text in
    /// `646464`.
    pub const BLUR_MENU_VIEW: &str = r#"<view name="menu">
         <menuBackground name="menubg"><color>242424D0</color>
           <menuShader><path>:/shaders/blur.glsl</path><blur>4</blur></menuShader>
         </menuBackground>
         <menuText name="menutitle"><color>101010</color></menuText>
         <menuText name="menutext"><color>969696</color></menuText>
         <menuTextSmall name="menutextsmall"><color>646464</color></menuTextSmall>
       </view>"#;

    /// Makes [`BLUR_MENU_VIEW`]'s theme the default theme (the menu look
    /// of the next menus and popups); `false` puts the RetroPie defaults
    /// back. Hold the test lock.
    pub fn use_blur_menu_theme(on: bool) {
        crate::core::components::menu_theme::set_menu_theme(None);
        crate::core::theme_data::menu::set_default_theme(
            on.then(|| theme_batocera(BLUR_MENU_VIEW)),
        );
    }

    /// Draws a flat screen, then `gui`; the frame's commands.
    pub fn draw_over_flat(
        rec: &Recorder,
        gui: &mut dyn crate::core::gui_component::GuiComponent,
    ) -> Vec<DrawCmd> {
        let (w, h) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        renderer::draw_rect(0.0, 0.0, w, h, 0x336699FF, 0x336699FF);
        gui.render(&crate::core::math::Transform::IDENTITY);
        rec.frame()
    }

    /// The blurred `menuShader` layers of a frame drawn by
    /// [`draw_over_flat`]: the textures holding nothing but the flat
    /// screen's color (blurring a flat area keeps it flat).
    pub fn menu_shader_layers(frame: &[DrawCmd]) -> Vec<&DrawCmd> {
        frame
            .iter()
            .filter(|c| {
                c.texture.as_ref().is_some_and(|t| {
                    let pixels = t.pixels();
                    matches!(&*pixels, renderer::Pixels::Rgba(px)
                        if !px.is_empty() && px.iter().all(|&p| p == 0xFF33_6699))
                })
            })
            .collect()
    }

    /// Loads a theme made of `body` (inside `<theme>`, format version 6).
    pub fn theme(body: &str) -> Rc<ThemeData> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.xml");
        std::fs::write(
            &path,
            format!("<theme>\n<formatVersion>6</formatVersion>\n{body}\n</theme>\n"),
        )
        .unwrap();
        let mut t = ThemeData::new();
        t.load_file(&BTreeMap::new(), path.to_str().unwrap())
            .unwrap_or_else(|e| panic!("{}", e.what()));
        Rc::new(t)
    }
}
