//! Port of `es-app/src/guis/GuiInfoPopup.{h,cpp}`. TODO: not ported yet
//! (wave 4b). The constructor below is the contract other modules code
//! against; it is installed with `window::set_info_popup`.

use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::math::Transform;
use crate::core::window::InfoPopup;

/// `class GuiInfoPopup : public GuiComponent, public Window::InfoPopup`.
pub struct GuiInfoPopup {
    base: GuiComponentBase,
}

impl GuiInfoPopup {
    /// `GuiInfoPopup(window, message, duration, fadein = 500, fadeout = 500)`.
    pub fn new(_message: &str, _duration: i32, _fadein: i32, _fadeout: i32) -> Self {
        todo!("port GuiInfoPopup")
    }
}

impl GuiComponent for GuiInfoPopup {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }
}

impl InfoPopup for GuiInfoPopup {
    fn render(&mut self, _parent_trans: &Transform) {
        todo!()
    }
    fn stop(&mut self) {
        todo!()
    }
}
