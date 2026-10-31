//! Port of `es-app/src/guis/GuiMenu.{h,cpp}`. TODO: not ported yet (wave 4b).
//! The constructor below is the contract other modules code against.

use crate::core::gui_component::{GuiComponent, GuiComponentBase};

/// `class GuiMenu`.
pub struct GuiMenu {
    base: GuiComponentBase,
}

impl GuiMenu {
    /// `GuiMenu(Window*)`.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        todo!("port GuiMenu")
    }
}

impl GuiComponent for GuiMenu {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }
}
