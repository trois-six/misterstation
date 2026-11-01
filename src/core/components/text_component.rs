//! Port of `es-core/src/components/TextComponent.{h,cpp}`.
//!
//! Used to display text. `TextComponent::setSize(x, y)` works a little
//! differently than most components:
//!  * (0, 0)                     - will automatically calculate a size that fits the text on one line (expand horizontally)
//!  * (x != 0, 0)                - wrap text so that it does not reach beyond x. Will automatically calculate a vertical size (expand vertically).
//!  * (x != 0, y <= fontHeight)  - will truncate text so it fits within this box.
//!
//! The text cache is rebuilt only when ES rebuilds it (text, font, size,
//! alignment, line spacing or case change); color changes recolor it.
//!
//! `DateTimeComponent` derives from `TextComponent` in ES and overrides the
//! virtual `onTextChanged` to set `mText` first; here it installs a
//! [`TextComponent::set_text_provider`] hook that plays that role.

use std::rc::Rc;

use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::math::{Transform, Vec2, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, DEFAULT_LINE_SPACING, FONT_PATH_REGULAR, Font, TextCache, font_size_medium,
};
use crate::core::settings;
use crate::core::theme_data::{self, ThemeData, theme_flags};
use crate::core::utils::string_util;

/// Computes the text `onTextChanged` displays (see
/// [`TextComponent::set_text_provider`]).
pub type TextProvider = Box<dyn Fn() -> String>;

/// `class TextComponent`.
pub struct TextComponent {
    base: GuiComponentBase,

    text: String,
    font: Option<Rc<Font>>,

    color: u32,
    bg_color: u32,
    color_opacity: u8,
    bg_color_opacity: u8,
    render_background: bool,

    uppercase: bool,
    /// `mAutoCalcExtent` (x, y).
    auto_calc_extent: (bool, bool),
    text_cache: Option<TextCache>,
    horizontal_alignment: Alignment,
    vertical_alignment: Alignment,
    line_spacing: f32,

    /// The derived class part of a virtual `onTextChanged`.
    text_provider: Option<TextProvider>,
}

impl Default for TextComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl TextComponent {
    /// `TextComponent(window)`.
    ///
    /// ES bug fixed: ES leaves `mColorOpacity` / `mBgColorOpacity`
    /// uninitialized here (undefined behavior); they start as the alpha of
    /// the initial colors
    /// (`0xFF` and `0x00`) so `set_opacity` before any `set_color` keeps
    /// the text visible.
    pub fn new() -> Self {
        Self {
            base: GuiComponentBase::new(),
            text: String::new(),
            font: Some(Font::get(font_size_medium() as i32, FONT_PATH_REGULAR)),
            color: 0x000000FF,
            bg_color: 0,
            color_opacity: 0xFF,
            bg_color_opacity: 0,
            render_background: false,
            uppercase: false,
            auto_calc_extent: (true, true),
            text_cache: None,
            horizontal_alignment: Alignment::Left,
            vertical_alignment: Alignment::Center,
            line_spacing: 1.5,
            text_provider: None,
        }
    }

    /// `TextComponent(window, text, font, color, align, pos, size,
    /// bgcolor)`.
    pub fn new_ex(
        text: &str,
        font: impl Into<Option<Rc<Font>>>,
        color: u32,
        align: Alignment,
        pos: Vec3,
        size: Vec2,
        bgcolor: u32,
    ) -> Self {
        let mut c = Self {
            base: GuiComponentBase::new(),
            text: String::new(),
            font: None,
            color: 0x000000FF,
            bg_color: 0,
            color_opacity: 0xFF,
            bg_color_opacity: 0,
            render_background: false,
            uppercase: false,
            auto_calc_extent: (true, true),
            text_cache: None,
            horizontal_alignment: align,
            vertical_alignment: Alignment::Center,
            line_spacing: 1.5,
            text_provider: None,
        };
        c.set_font(font.into());
        c.set_color(color);
        c.set_background_color(bgcolor);
        c.set_text(text);
        c.set_position_v(pos);
        c.set_size_v(size);
        c
    }

    /// `TextComponent(window, text, font, color, align)` with ES's default
    /// position, size (0, 0) and background color.
    pub fn with_text(
        text: &str,
        font: impl Into<Option<Rc<Font>>>,
        color: u32,
        align: Alignment,
    ) -> Self {
        Self::new_ex(text, font, color, align, Vec3::ZERO, Vec2::ZERO, 0x00000000)
    }

    /// `setFont`.
    pub fn set_font(&mut self, font: Option<Rc<Font>>) {
        self.font = font;
        self.on_text_changed();
    }

    /// `setColor`: set the color of the font/text.
    pub fn set_color(&mut self, color: u32) {
        self.color = color;
        self.color_opacity = (self.color & 0x000000FF) as u8;
        self.on_color_changed();
    }

    /// `setBackgroundColor`: set the color of the background box.
    pub fn set_background_color(&mut self, color: u32) {
        self.bg_color = color;
        self.bg_color_opacity = (self.bg_color & 0x000000FF) as u8;
    }

    /// `setRenderBackground`.
    pub fn set_render_background(&mut self, render: bool) {
        self.render_background = render;
    }

    /// `setText`.
    pub fn set_text(&mut self, text: &str) {
        self.text = text.to_owned();
        self.on_text_changed();
    }

    /// `setUppercase`.
    pub fn set_uppercase(&mut self, uppercase: bool) {
        self.uppercase = uppercase;
        self.on_text_changed();
    }

    /// `calculateExtent`.
    fn calculate_extent(&mut self, font: &Font, allow_wrapping: bool) -> String {
        let mut text = if self.uppercase {
            string_util::to_upper(&self.text)
        } else {
            self.text.clone()
        };
        if self.auto_calc_extent.0 {
            self.base
                .set_size_raw(font.size_text(&text, self.line_spacing));
        } else if self.auto_calc_extent.1 || allow_wrapping {
            // usually a textcomponent wraps only when x > 0 and y == 0 in size (see TextComponent.h).
            // The extra flag allow_wrapping does wrapping if an textcomponent has x > 0 and y > height of
            // one line (calculated by fontsize and line spacing).
            // Some themes rely on this wrap functionality while having an fixed y (y>0) in <size/>.
            text = font.wrap_text(&text, self.get_size().x);
            if self.auto_calc_extent.1 {
                // only resize when y was 0 before
                // otherwise leave y value as defined before (i.e. theme value)
                let mut size = self.base.size();
                size.y = font.size_text(&text, self.line_spacing).y;
                self.base.set_size_raw(size);
            }
        }
        text
    }

    /// `onTextChanged` (protected virtual in ES).
    pub fn on_text_changed(&mut self) {
        if let Some(provider) = &self.text_provider {
            self.text = provider();
        }

        let Some(f) = self.font.clone() else {
            self.text_cache = None;
            return;
        };
        if self.text.is_empty() {
            self.text_cache = None;
            return;
        }

        let mut text =
            self.calculate_extent(&f, self.base.size().y > f.get_height(self.line_spacing));
        let size = self.base.size();
        let one_liner = size.y > 0.0 && size.y <= f.get_height(self.line_spacing);

        if one_liner {
            let newline = text.find('\n');
            // single line of text - stop at the first newline since it'll mess everything up
            if let Some(newline) = newline {
                text.truncate(newline);
            }
            let mut text_size = f.size_text(&text, DEFAULT_LINE_SPACING);
            let add_abbrev = newline.is_some() || text_size.x > size.x;

            if add_abbrev {
                // abbreviate text
                let abbrev = "...";
                let abbrev_size = f.size_text(abbrev, DEFAULT_LINE_SPACING);

                while !text.is_empty() && text_size.x + abbrev_size.x > size.x {
                    let new_size = string_util::prev_cursor(&text, text.len());
                    text.truncate(new_size);
                    text_size = f.size_text(&text, DEFAULT_LINE_SPACING);
                }
                text.push_str(abbrev);
            }
        }
        self.text_cache = Some(f.build_text_cache(
            &text,
            Vec2::new(0.0, 0.0),
            // ES quirk: the cache is built with the component opacity as
            // alpha, not the alpha of mColor (setColor/setOpacity fix it).
            ((self.color >> 8) << 8) | u32::from(self.base.opacity),
            size.x,
            self.horizontal_alignment,
            self.line_spacing,
        ));
    }

    /// `onColorChanged`.
    fn on_color_changed(&mut self) {
        if let Some(cache) = &mut self.text_cache {
            cache.set_color(self.color);
        }
    }

    /// `setHorizontalAlignment`.
    pub fn set_horizontal_alignment(&mut self, align: Alignment) {
        self.horizontal_alignment = align;
        self.on_text_changed();
    }

    /// `setVerticalAlignment`.
    pub fn set_vertical_alignment(&mut self, align: Alignment) {
        self.vertical_alignment = align;
    }

    /// `setLineSpacing`.
    pub fn set_line_spacing(&mut self, spacing: f32) {
        self.line_spacing = spacing;
        self.on_text_changed();
    }

    /// `getFont`.
    pub fn get_font(&self) -> Option<Rc<Font>> {
        self.font.clone()
    }

    /// `mText` (protected in ES; `getValue` returns it too).
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The cache built by the last `onTextChanged`.
    pub fn text_cache(&self) -> Option<&TextCache> {
        self.text_cache.as_ref()
    }

    /// Installs the derived-class half of `onTextChanged`: when set,
    /// `onTextChanged` first assigns `mText` from it (what
    /// `DateTimeComponent::onTextChanged` does before calling
    /// `TextComponent::onTextChanged`). Call [`on_text_changed`] after
    /// installing it.
    ///
    /// [`on_text_changed`]: Self::on_text_changed
    pub fn set_text_provider(&mut self, provider: Option<TextProvider>) {
        self.text_provider = provider;
    }
}

impl GuiComponent for TextComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.get_size();
        self.auto_calc_extent = (size.x == 0.0, size.y == 0.0);
        self.on_text_changed();
    }

    /// `setOpacity`: scale the opacity.
    fn set_opacity(&mut self, opacity: u8) {
        // This method is mostly called to do fading in-out of the Text component element.
        // Therefore, we assume here that opacity is a fractional value (expressed as an int 0-255),
        // of the opacity originally set with setColor() or setBackgroundColor().

        let o = (f32::from(opacity) / 255.0 * f32::from(self.color_opacity)) as u8;
        self.color = (self.color & 0xFFFFFF00) | u32::from(o);

        let bgo = (f32::from(opacity) / 255.0 * f32::from(self.bg_color_opacity)) as u8;
        self.bg_color = (self.bg_color & 0xFFFFFF00) | u32::from(bgo);

        self.on_color_changed();

        // GuiComponent::setOpacity
        self.base.opacity = opacity;
        for c in &self.base.children {
            c.borrow_mut().set_opacity(opacity);
        }
    }

    fn get_opacity(&self) -> u8 {
        (self.color & 0x000000FF) as u8
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }

        let mut trans = *parent_trans * self.get_transform();
        let size = self.base.size();

        if self.render_background {
            renderer::set_matrix(&trans);
            renderer::draw_rect(0.0, 0.0, size.x, size.y, self.bg_color, self.bg_color);
        }

        if let Some(cache) = &self.text_cache {
            let text_size = cache.metrics.size;
            let y_off = match self.vertical_alignment {
                Alignment::Top => 0.0,
                Alignment::Bottom => self.get_size().y - text_size.y,
                Alignment::Center => (self.get_size().y - text_size.y) / 2.0,
                other => {
                    log::error!("Unknown vertical alignment: {}", other as i32);
                    0.0
                }
            };
            let off = Vec3::new(0.0, y_off, 0.0);

            let debug_text = settings::get_bool("DebugText");
            if debug_text {
                // draw the "textbox" area, what we are aligned within
                renderer::set_matrix(&trans);
                renderer::draw_rect(0.0, 0.0, size.x, size.y, 0xFF000033, 0xFF000033);
            }

            trans.translate(off);
            renderer::set_matrix(&trans);

            // draw the text area, where the text actually is going
            if debug_text {
                match self.horizontal_alignment {
                    Alignment::Left => renderer::draw_rect(
                        0.0,
                        0.0,
                        text_size.x,
                        text_size.y,
                        0x00000033,
                        0x00000033,
                    ),
                    Alignment::Center => renderer::draw_rect(
                        (size.x - text_size.x) / 2.0,
                        0.0,
                        text_size.x,
                        text_size.y,
                        0x00000033,
                        0x00000033,
                    ),
                    Alignment::Right => renderer::draw_rect(
                        size.x - text_size.x,
                        0.0,
                        text_size.x,
                        text_size.y,
                        0x00000033,
                        0x00000033,
                    ),
                    other => {
                        log::error!("Unknown horizontal alignment: {}", other as i32);
                    }
                }
            }
            if let Some(font) = &self.font {
                font.render_text_cache(Some(cache));
            }
        }
    }

    fn get_value(&self) -> String {
        self.text.clone()
    }

    fn set_value(&mut self, value: &str) {
        self.set_text(value);
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);

        use theme_flags::*;

        let Some(elem) = theme.get_element(view, element, "text") else {
            return;
        };

        if properties & COLOR != 0 && elem.has("color") {
            self.set_color(elem.get_uint("color"));
        }

        self.set_render_background(false);
        if properties & COLOR != 0 && elem.has("backgroundColor") {
            self.set_background_color(elem.get_uint("backgroundColor"));
            self.set_render_background(true);
        }

        if properties & ALIGNMENT != 0 && elem.has("alignment") {
            let str = elem.get_string("alignment");
            match str {
                "left" => self.set_horizontal_alignment(Alignment::Left),
                "center" => self.set_horizontal_alignment(Alignment::Center),
                "right" => self.set_horizontal_alignment(Alignment::Right),
                _ => log::error!("Unknown text alignment string: {str}"),
            }
        }

        if properties & TEXT != 0 && elem.has("text") {
            self.set_text(elem.get_string("text"));
        }

        if properties & FORCE_UPPERCASE != 0 && elem.has("forceUppercase") {
            self.set_uppercase(elem.get_bool("forceUppercase"));
        }

        if properties & LINE_SPACING != 0 && elem.has("lineSpacing") {
            self.set_line_spacing(elem.get_float("lineSpacing"));
        }

        let font = Font::get_from_theme(elem, properties, self.font.as_ref());
        self.set_font(font);
    }
}

/// The `"text"` component of `ThemeData::makeExtras` (`new
/// TextComponent(window)`).
fn make_extra() -> ComponentRef {
    gui_component::make(TextComponent::new())
}

/// Registers [`TextComponent`] as the `"text"` theme extra (see
/// [`theme_data::register_extra_factory`]). Called by
/// `components::register_theme_extras`, which `window::init` runs.
pub fn register_theme_extra() {
    theme_data::register_extra_factory("text", make_extra);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::renderer::Vertex;

    fn font() -> Rc<Font> {
        Font::get(32, FONT_PATH_REGULAR)
    }

    fn text(s: &str) -> TextComponent {
        TextComponent::with_text(s, font(), 0x112233FF, Alignment::Left)
    }

    #[test]
    fn autosize_fits_one_line() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let t = text("Hello");
        assert_eq!(t.get_size(), f.size_text("Hello", 1.5));
        assert_eq!(t.get_value(), "Hello");
        let mut e = text("");
        assert!(e.text_cache().is_none());
        e.set_value("x");
        assert!(e.text_cache().is_some());
    }

    #[test]
    fn fixed_width_wraps_and_grows_vertically() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let mut t = text("one two three four five six");
        t.set_size(100.0, 0.0);
        let wrapped = f.wrap_text("one two three four five six", 100.0);
        assert!(wrapped.contains('\n'));
        assert_eq!(t.get_size(), Vec2::new(100.0, f.size_text(&wrapped, 1.5).y));
        // line spacing changes the height
        t.set_line_spacing(1.0);
        assert_eq!(t.get_size().y, f.size_text(&wrapped, 1.0).y);
    }

    #[test]
    fn one_liner_is_abbreviated() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let line_height = f.get_height(1.5);
        let mut t = text("A rather long title that will not fit\nsecond line");
        t.set_size(150.0, line_height);
        // the expected text: the longest prefix that leaves room for "..."
        let mut expected = String::from("A rather long title that will not fit");
        let abbrev = f.size_text("...", 1.5).x;
        while f.size_text(&expected, 1.5).x + abbrev > 150.0 {
            expected.pop();
        }
        expected.push_str("...");
        let cache = t.text_cache().unwrap();
        assert_eq!(cache.metrics.size, f.size_text(&expected, 1.5));

        // a single fitting line followed by a newline is abbreviated too
        t.set_text("Short\nmore");
        assert_eq!(
            t.text_cache().unwrap().metrics.size,
            f.size_text("Short...", 1.5)
        );
        // size is kept (not auto)
        assert_eq!(t.get_size(), Vec2::new(150.0, line_height));
    }

    #[test]
    fn uppercase_changes_the_cache_not_the_value() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let mut t = text("hello");
        t.set_uppercase(true);
        assert_eq!(t.get_value(), "hello");
        assert_eq!(t.get_size(), f.size_text("HELLO", 1.5));
    }

    #[test]
    fn opacity_scales_color_alpha() {
        let _lock = crate::core::test_lock::lock();
        let mut t = text("x");
        t.set_color(0xFF000080);
        t.set_opacity(128);
        // 128/255 * 0x80 = 64.25
        assert_eq!(t.get_opacity(), 64);
        assert!(
            t.text_cache()
                .unwrap()
                .vertex_lists()
                .flatten()
                .all(|v| v.col == 0xFF000040)
        );
        t.set_opacity(255);
        assert_eq!(t.get_opacity(), 0x80);
    }

    #[test]
    fn cache_alpha_is_the_component_opacity() {
        let _lock = crate::core::test_lock::lock();
        // ES quirk: onTextChanged builds the cache with mOpacity as alpha
        let mut t = TextComponent::with_text("x", font(), 0x11223380, Alignment::Left);
        t.set_text("y");
        assert!(
            t.text_cache()
                .unwrap()
                .vertex_lists()
                .flatten()
                .all(|v| v.col == 0x112233FF)
        );
    }

    fn extent(frame: &[crate::core::renderer::DrawCmd]) -> (f32, f32) {
        let verts = || frame.iter().flat_map(|c| c.verts.iter());
        let x = verts().fold(f32::MAX, |a, v: &Vertex| a.min(v.pos.x));
        let y = verts().fold(f32::MAX, |a, v: &Vertex| a.min(v.pos.y));
        (x, y)
    }

    #[test]
    fn alignment_and_render_offsets() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let f = font();
        let mut t = text("Hi");
        let text_size = f.size_text("Hi", 1.5);
        t.set_size(300.0, 200.0);

        let draw = |t: &mut TextComponent| {
            t.render(&Transform::IDENTITY);
            extent(&rec.frame())
        };

        let (left_x, center_y) = draw(&mut t);
        t.set_horizontal_alignment(Alignment::Right);
        let (right_x, _) = draw(&mut t);
        t.set_horizontal_alignment(Alignment::Center);
        let (center_x, _) = draw(&mut t);
        assert!((right_x - left_x - (300.0 - text_size.x)).abs() <= 1.0);
        assert!((center_x - left_x - (300.0 - text_size.x) / 2.0).abs() <= 1.0);

        t.set_vertical_alignment(Alignment::Top);
        let (_, top_y) = draw(&mut t);
        t.set_vertical_alignment(Alignment::Bottom);
        let (_, bottom_y) = draw(&mut t);
        assert!((center_y - top_y - (200.0 - text_size.y) / 2.0).abs() <= 1.0);
        assert!((bottom_y - top_y - (200.0 - text_size.y)).abs() <= 1.0);

        // DebugText: the box and the text area
        settings::set_bool("DebugText", true);
        t.render(&Transform::IDENTITY);
        settings::set_bool("DebugText", false);
        let frame = rec.frame();
        assert_eq!(frame[0].verts[0].col, 0xFF000033);
        assert_eq!(frame[1].verts[0].col, 0x00000033);
        assert_eq!(frame[0].verts[3].pos, Vec2::new(300.0, 200.0));

        // invisible: nothing
        t.set_visible(false);
        t.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());
    }

    #[test]
    fn theme_properties() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let theme = test_util::theme(
            r#"<view name="detailed">
                <text name="md_lbl">
                    <pos>0 0</pos>
                    <size>0.5 0</size>
                    <text>hello</text>
                    <color>FF0000FF</color>
                    <backgroundColor>00FF0080</backgroundColor>
                    <alignment>center</alignment>
                    <forceUppercase>true</forceUppercase>
                    <lineSpacing>1.2</lineSpacing>
                    <fontSize>0.05</fontSize>
                </text>
            </view>"#,
        );
        let mut t = TextComponent::new();
        t.apply_theme(&theme, "detailed", "md_lbl", theme_flags::ALL);
        assert_eq!(t.get_value(), "hello");
        let f = t.get_font().unwrap();
        assert_eq!(f.get_size(), 36);
        // width fixed by the theme, height from the wrapped text
        assert_eq!(t.get_size(), Vec2::new(640.0, f.size_text("HELLO", 1.2).y));
        assert!(t.render_background);
        assert_eq!(t.bg_color, 0x00FF0080);
        assert_eq!(t.horizontal_alignment, Alignment::Center);

        // without COLOR the background is switched off
        t.apply_theme(&theme, "detailed", "md_lbl", theme_flags::TEXT);
        assert!(!t.render_background);
    }

    #[test]
    fn text_provider_plays_the_derived_on_text_changed() {
        let _lock = crate::core::test_lock::lock();
        let mut t = text("ignored");
        t.set_text_provider(Some(Box::new(|| "from provider".to_owned())));
        t.on_text_changed();
        assert_eq!(t.get_value(), "from provider");
        t.set_text("again ignored");
        assert_eq!(t.get_value(), "from provider");
    }
}
