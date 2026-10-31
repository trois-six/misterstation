//! Port of `es-app/src/guis/GuiScraperStart.{h,cpp}`. TODO: not ported yet (wave 4b).
//! The constructor below is the contract other modules code against.

use crate::core::gui_component::{GuiComponent, GuiComponentBase};

/// `class GuiScraperStart`.
pub struct GuiScraperStart {
    base: GuiComponentBase,
}

impl GuiScraperStart {
    /// `GuiScraperStart(Window*)`.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        todo!("port GuiScraperStart")
    }
}

impl GuiComponent for GuiScraperStart {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }
}
