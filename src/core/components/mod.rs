//! Port of `es-core/src/components`.

pub mod animated_image_component;
pub mod async_notification_component;
pub mod busy_component;
pub mod button_component;
pub mod component_grid;
pub mod component_list;
pub mod component_tab;
pub mod date_time_component;
pub mod date_time_edit_component;
pub mod grid_tile_component;
pub mod help_component;
pub mod i_list;
pub mod image_component;
pub mod image_grid_component;
pub mod menu_component;
pub mod menu_theme;
pub mod multi_line_menu_entry;
pub mod nine_patch_component;
pub mod option_list_component;
pub mod scrollable_container;
pub mod scrollbar_component;
pub mod slider_component;
pub mod switch_component;
pub mod text_component;
pub mod text_edit_component;
pub mod video_component;
// ES builds VideoPlayerComponent only with _OMX_ (Raspberry Pi omxplayer).
#[cfg(feature = "omxplayer")]
pub mod video_player_component;
pub mod video_vlc_component;
pub mod web_image_component;

/// Registers the components `ThemeData::makeExtras` instantiates (`image`
/// and `text`), see [`crate::core::theme_data::register_extra_factory`].
/// ES creates them directly; here the registry must be filled on the main
/// thread before any theme is applied. `window::init` calls it.
pub fn register_theme_extras() {
    image_component::register_theme_extra();
    text_component::register_theme_extra();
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
