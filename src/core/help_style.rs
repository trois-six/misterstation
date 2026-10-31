//! Port of `es-core/src/HelpStyle.{h,cpp}`. TODO: not ported yet.

use std::rc::Rc;

use super::math::Vec2;
use super::resources::font::Font;
use super::theme_data::ThemeData;

/// `struct HelpStyle`.
#[derive(Clone)]
pub struct HelpStyle {
    pub position: Vec2,
    pub origin: Vec2,
    pub icon_color: u32,
    pub text_color: u32,
    pub font: Option<Rc<Font>>,
}

impl HelpStyle {
    /// `HelpStyle()`: default values.
    pub fn new() -> Self {
        todo!("port HelpStyle::HelpStyle")
    }

    pub fn apply_theme(&mut self, _theme: &Rc<ThemeData>, _view: &str) {
        todo!("port HelpStyle::applyTheme")
    }
}

impl Default for HelpStyle {
    fn default() -> Self {
        Self::new()
    }
}
