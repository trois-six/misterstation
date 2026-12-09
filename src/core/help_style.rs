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
    /// Batocera's `glowColor`, `glowSize` and `glowOffset` of the labels
    /// (no glow: size 0).
    pub glow_color: u32,
    pub glow_size: i32,
    pub glow_offset: Vec2,
    /// Batocera's `iconMap`: a theme's own image for a button (`iconA`...
    /// keyed `a`...), replacing the bundled one.
    pub icon_map: Vec<(&'static str, String)>,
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
            glow_color: 0,
            glow_size: 0,
            glow_offset: Vec2::new(0.0, 0.0),
            icon_map: Vec::new(),
        }
    }

    /// Whether a help bar laid out with `other` looks as one laid out with
    /// this style (the same font object, colors, places, glow and icons).
    #[must_use]
    pub fn same(&self, other: &Self) -> bool {
        let fonts = match (&self.font, &other.font) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        fonts
            && self.position == other.position
            && self.origin == other.origin
            && self.icon_color == other.icon_color
            && self.text_color == other.text_color
            && self.glow_color == other.glow_color
            && self.glow_size == other.glow_size
            && self.glow_offset == other.glow_offset
            && self.icon_map == other.icon_map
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

        // Batocera's properties (only themes of the `batocera` dialect
        // have them)
        if theme.is_batocera() {
            self.glow_color = if elem.has("glowColor") {
                elem.get_uint("glowColor")
            } else {
                0
            };
            if elem.has("glowSize") {
                self.glow_size = renderer::effects::theme_glow_size(elem.get_float("glowSize"));
            }
            if elem.has("glowOffset") {
                self.glow_offset = elem.get_vec2("glowOffset");
            }
            for (property, button) in ICON_PROPERTIES {
                if elem.has(property) {
                    let path = elem.get_string(property).to_owned();
                    match self.icon_map.iter_mut().find(|(b, _)| *b == button) {
                        Some(entry) => entry.1 = path,
                        None => self.icon_map.push((button, path)),
                    }
                }
            }
        }
    }
}

/// Batocera's `helpsystem` icon properties and the buttons they draw.
const ICON_PROPERTIES: [(&str, &str); 12] = [
    ("iconUpDown", "up/down"),
    ("iconLeftRight", "left/right"),
    ("iconUpDownLeftRight", "up/down/left/right"),
    ("iconA", "a"),
    ("iconB", "b"),
    ("iconX", "x"),
    ("iconY", "y"),
    ("iconL", "l"),
    ("iconR", "r"),
    ("iconStart", "start"),
    ("iconSelect", "select"),
    ("iconF1", "F1"),
];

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
