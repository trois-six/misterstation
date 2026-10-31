//! Port of `es-app/src/guis/GuiGamelistOptions.{h,cpp}`. TODO: not ported yet (wave 4b).
//! The constructor below is the contract other modules code against.

use crate::app::system_data::SystemDataRef;
use crate::core::gui_component::{GuiComponent, GuiComponentBase};

/// `class GuiGamelistOptions`.
pub struct GuiGamelistOptions {
    base: GuiComponentBase,
}

impl GuiGamelistOptions {
    /// `GuiGamelistOptions(Window*, SystemData* system)`.
    pub fn new(_system: &SystemDataRef) -> Self {
        todo!("port GuiGamelistOptions")
    }
}

impl GuiComponent for GuiGamelistOptions {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }
}
