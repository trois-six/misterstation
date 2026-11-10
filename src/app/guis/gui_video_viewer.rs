//! Batocera's full-screen video viewer (`GuiVideoViewer`, J5),
//! re-implemented from its behavior; not part of RetroPie ES.
//!
//! The video fills the screen (kept in proportion, on black) and plays
//! once with its sound; the viewer closes at its end, or on A or B. It
//! uses the player the game lists use (`video::create_video_component`:
//! libVLC, FFmpeg or omxplayer, by build), so it costs what a game list
//! video costs, only while it is open.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::core::components::video_component::VideoComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{self, Input, InputConfig};
use crate::core::math::Transform;
use crate::core::renderer;
use crate::core::video::{self, VideoUse};
use crate::core::window;

/// `GuiVideoViewer::playVideo(path)`: nothing when the file is missing.
pub fn play_video(path: &str) {
    if path.is_empty() || !std::path::Path::new(path).is_file() {
        return;
    }
    window::push_gui(gui_component::make(GuiVideoViewer::new(path)));
}

/// Batocera's `class GuiVideoViewer`.
pub struct GuiVideoViewer {
    base: GuiComponentBase,
    video: Rc<RefCell<VideoComponent>>,
    /// The video reached its end.
    ended: Rc<Cell<bool>>,
}

impl GuiVideoViewer {
    /// `GuiVideoViewer(window, path)`.
    pub fn new(path: &str) -> Self {
        let (w, h) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let video = video::create_video_component(VideoUse::GameList);
        let ended = Rc::new(Cell::new(false));
        {
            let mut v = video.borrow_mut();
            v.set_origin(0.5, 0.5);
            v.set_position(w / 2.0, h / 2.0, 0.0);
            v.set_max_size(w, h);
            let flag = ended.clone();
            v.set_on_video_ended(Some(Box::new(move || {
                flag.set(true);
                false
            })));
            v.set_video(path);
            v.on_show();
            v.top_window(true);
        }
        let mut gui = Self {
            base: GuiComponentBase::new(),
            video,
            ended,
        };
        gui.set_size(w, h);
        gui
    }

    /// Whether the video ended (tests).
    #[cfg(test)]
    pub fn has_ended(&self) -> bool {
        self.ended.get()
    }

    /// `delete this`.
    fn close(&self) {
        window::remove_gui(self.id());
    }
}

impl GuiComponent for GuiVideoViewer {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value != 0
            && (config.is_mapped_to(input_config::button_back(), input)
                || config.is_mapped_to(input_config::button_ok(), input))
        {
            self.close();
            return true;
        }
        false
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.video.borrow_mut().update(delta_time);
        // `postToUiThread([&] { delete this; })` at the end
        if self.ended.get() {
            self.close();
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();
        renderer::set_matrix(&trans);
        let size = self.base.size();
        renderer::draw_rect(0.0, 0.0, size.x, size.y, 0x000000FF, 0x000000FF);
        self.video.borrow_mut().render(&trans);
    }

    fn top_window(&mut self, is_top: bool) {
        self.video.borrow_mut().top_window(is_top);
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![(input_config::button_back().to_owned(), "close".to_owned())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::views::view_controller::test_util::{keyboard, setup};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    #[test]
    fn plays_an_existing_video_and_closes() {
        let _env = setup();
        let before = window::get_gui_stack_size();
        play_video("");
        play_video("/nonexistent/video.mp4");
        assert_eq!(window::get_gui_stack_size(), before);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v.mp4");
        std::fs::write(&path, b"not a video").unwrap();
        play_video(path.to_str().unwrap());
        assert_eq!(window::get_gui_stack_size(), before + 1);
        window::update(16);
        window::render();
        assert!(crate::app::guis::gui_settings::test_util::with_top(
            |v: &GuiVideoViewer| { !v.has_ended() }
        ));

        // B closes
        for value in [1, 0] {
            window::input(
                &keyboard(),
                Input::new(DEVICE_KEYBOARD, InputType::Key, 6, value, false),
            );
        }
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), before);
    }
}
