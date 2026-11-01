//! Port of `es-core/src/HelpStyle.{h,cpp}`.

use std::rc::Rc;

use super::math::Vec2;
use super::renderer;
use super::resources::font::{FONT_PATH_REGULAR, Font, font_size_small};
use super::theme_data::{ThemeData, theme_flags};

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
        let position = Vec2::new(
            renderer::get_screen_width() as f32 * 0.012,
            renderer::get_screen_height() as f32 * 0.9515,
        );
        let font = if font_size_small() != 0 {
            Some(Font::get(font_size_small() as i32, FONT_PATH_REGULAR))
        } else {
            None
        };

        Self {
            position,
            origin: Vec2::new(0.0, 0.0),
            icon_color: 0x777777FF,
            text_color: 0x777777FF,
            font,
        }
    }

    /// `applyTheme`: the `help` element (type `helpsystem`) of `view`.
    pub fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str) {
        let Some(elem) = theme.get_element(view, "help", "helpsystem") else {
            return;
        };

        if elem.has("pos") {
            self.position = elem.get_vec2("pos")
                * Vec2::new(
                    renderer::get_screen_width() as f32,
                    renderer::get_screen_height() as f32,
                );
        }

        if elem.has("origin") {
            self.origin = elem.get_vec2("origin");
        }

        if elem.has("textColor") {
            self.text_color = elem.get_uint("textColor");
        }

        if elem.has("iconColor") {
            self.icon_color = elem.get_uint("iconColor");
        }

        if elem.has("fontPath") || elem.has("fontSize") {
            self.font = Font::get_from_theme(elem, theme_flags::ALL, self.font.as_ref());
        }
    }
}

impl Default for HelpStyle {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_follow_the_screen_size() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let style = HelpStyle::new();
        let (w, h) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        assert_eq!(style.position, Vec2::new(w * 0.012, h * 0.9515));
        assert_eq!(style.origin, Vec2::ZERO);
        assert_eq!(style.icon_color, 0x777777FF);
        assert_eq!(style.text_color, 0x777777FF);
        assert_eq!(
            style.font.as_ref().map(|f| f.get_size()),
            Some(font_size_small() as i32)
        );
    }

    #[test]
    fn missing_element_keeps_defaults() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let mut style = HelpStyle::new();
        let before = style.position;
        style.apply_theme(&Rc::new(ThemeData::new()), "system");
        assert_eq!(style.position, before);
    }

    #[test]
    fn helpsystem_element() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let theme = crate::core::components::test_util::theme(
            r#"<view name="system">
                <helpsystem name="help">
                    <pos>0.5 0.5</pos>
                    <origin>1 0</origin>
                    <textColor>112233FF</textColor>
                    <iconColor>445566FF</iconColor>
                    <fontSize>0.05</fontSize>
                </helpsystem>
            </view>"#,
        );
        let mut style = HelpStyle::new();
        style.apply_theme(&theme, "system");
        assert_eq!(style.position, Vec2::new(640.0, 360.0));
        assert_eq!(style.origin, Vec2::new(1.0, 0.0));
        assert_eq!(style.text_color, 0x112233FF);
        assert_eq!(style.icon_color, 0x445566FF);
        assert_eq!(style.font.as_ref().map(|f| f.get_size()), Some(36));
    }
}
