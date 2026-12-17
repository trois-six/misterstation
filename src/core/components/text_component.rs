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

use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::math::{self, Transform, Vec2, Vec2i, Vec3, Vec4};
use crate::core::power_saver;
use crate::core::renderer::{self, TextureRef, Vertex, effects, software};
use crate::core::resources::font::{
    Alignment, DEFAULT_LINE_SPACING, FONT_PATH_REGULAR, Font, TextCache, font_size_medium,
};
use crate::core::settings;
use crate::core::theme_data::{self, ThemeData, ThemeElement, theme_flags};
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

    /// Batocera's shared state (`None` for RetroPie themes).
    ext: Option<Box<ThemeExt>>,
    /// Batocera's text properties (`None` for RetroPie themes).
    bato: Option<Box<TextBatocera>>,

    /// Whether the layout waits for [`TextComponent::resume_layout`] (see
    /// [`TextComponent::suspend_layout`]).
    layout: Layout,
}

/// [`TextComponent`]'s layout state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// Laid out at every change (ES).
    Immediate,
    /// Suspended, nothing changed since.
    Suspended,
    /// Suspended, a layout asked for meanwhile.
    Pending,
}

/// `MultiLineType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MultiLine {
    /// ES's rule: wraps when the box is taller than one line.
    #[default]
    Auto,
    /// `true`: always wraps.
    Multi,
    /// `false`: one ellipsized line.
    Single,
}

/// `AutoScrollType`: the marquee of a text too large for its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoScroll {
    #[default]
    None,
    /// One line scrolling to the left, then wrapping around.
    Horizontal,
    /// Wrapped lines scrolling up, then starting over.
    Vertical,
}

impl AutoScroll {
    /// The theme value (`horizontal`, `vertical`, anything else: none).
    pub fn parse(value: &str) -> Self {
        match value {
            "horizontal" => Self::Horizontal,
            "vertical" => Self::Vertical,
            _ => Self::None,
        }
    }
}

/// The setting of the speed of the texts scrolling sideways because they
/// are wider than their box (Degauss's "Text Scroll Speed"): `slow`,
/// `normal` (ES's and Batocera's pace, the default) or `fast`. The
/// horizontal marquees (the game lists' selected row, Batocera's
/// `autoScroll` texts, the menus' scrolling descriptions) read it; the
/// vertical scrolls (descriptions, help) and the lists' moves keep their
/// pace.
pub const TEXT_SCROLL_SPEED: &str = "TextScrollSpeed";

/// The factor [`TEXT_SCROLL_SPEED`] applies to a horizontal marquee's
/// speed (its pixels per second; the wait before it starts and the gap
/// between its copies stay): 0.5 slow, 2 fast, exactly 1 at `normal`, so
/// that the marquee computes ES's values bit for bit. A cached settings
/// read (no allocation), made only while a text overflows.
#[must_use]
pub fn marquee_speed_factor() -> f32 {
    settings::get_string_with(TEXT_SCROLL_SPEED, |speed| match speed {
        "slow" => 0.5,
        "fast" => 2.0,
        _ => 1.0,
    })
}

/// `AUTO_SCROLL_DELAY`: ms to wait before we start to scroll.
const AUTO_SCROLL_DELAY: i32 = 6000;
/// `AUTO_SCROLL_SPEED`: ms between scrolls (vertical: per pixel).
const AUTO_SCROLL_SPEED: i32 = 150;
/// `AUTO_SCROLL_RESET_DELAY`: how long a vertical marquee stays at its
/// end before starting over.
const AUTO_SCROLL_RESET_DELAY: i32 = 6000;

/// The marquee state (`mMarqueeOffset`, `mMarqueeOffset2`,
/// `mMarqueeTime`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Marquee {
    offset: i32,
    /// Horizontal: the offset of the copy drawn after the text when it
    /// wraps around; vertical: the time spent at the end.
    offset2: i32,
    time: i32,
    /// `!mShowing` (set by `onHide`).
    hidden: bool,
    /// The horizontal speed in pixels per second (`sizeText("A..Z") *
    /// 0.247`), computed once per font.
    speed: f32,
    /// A vertical marquee's `mTextLength`: the height of the whole text
    /// wrapped at the box's width, computed once per text.
    text_length: Option<i32>,
}

/// The text properties of the `batocera` dialect.
struct TextBatocera {
    glow_color: u32,
    glow_size: i32,
    glow_offset: Vec2,
    multi_line: MultiLine,
    /// `emptyTextDefaults`.
    binding_defaults: bool,
    /// The baked glow layer (alpha texture) and its origin offset, and
    /// the glow's alpha it was baked with (the component's opacity in it).
    glow: Option<(TextureRef, Vec2)>,
    glow_alpha: u8,
    /// The text's coverage the glow is baked from (with its padding):
    /// kept with the text cache, so that a new opacity (a fade's every
    /// frame) bakes the glow again without drawing the text again.
    glow_coverage: Option<Rc<Coverage>>,
    /// `extraTextColor` (`mBonusColor` once `mHasBonusColor`): the color
    /// of the `(...)` and `[...]` segments.
    extra_color: Option<u32>,
    /// `reflexion`: the mirror's alpha next to the text (x) and at its far
    /// end (y).
    reflection: Vec2,
    /// `reflexionOnFrame`: the mirror starts under the box, not the text.
    reflect_on_frame: bool,
    /// The text's coverage (alpha texture), its position in the cache's
    /// coordinates and the bottom of its glyphs (`maxY`), drawn mirrored
    /// with a vertical alpha gradient.
    reflection_layer: Option<(TextureRef, Vec2, f32)>,
    auto_scroll: AutoScroll,
    auto_scroll_delay: i32,
    auto_scroll_speed: i32,
    marquee: Marquee,
    /// A vertical marquee's text recorded in its own coordinates, and its
    /// faded vertices: kept from frame to frame (no allocation once warm).
    fade: Option<Box<FadeScratch>>,
}

/// A text's coverage drawn offscreen ([`text_coverage`]): its alpha
/// bytes, size and position, and the padding it was drawn with.
struct Coverage {
    alpha: Vec<u8>,
    w: i32,
    h: i32,
    origin: Vec2,
    pad: i32,
}

/// The buffers of a vertical marquee's faded draw.
#[derive(Default)]
struct FadeScratch {
    list: renderer::DisplayList,
    verts: Vec<Vertex>,
}

impl Default for TextBatocera {
    fn default() -> Self {
        Self {
            glow_color: 0,
            glow_size: 2,
            glow_offset: Vec2::ZERO,
            multi_line: MultiLine::Auto,
            binding_defaults: false,
            glow: None,
            glow_alpha: 0,
            glow_coverage: None,
            extra_color: None,
            reflection: Vec2::ZERO,
            reflect_on_frame: false,
            reflection_layer: None,
            auto_scroll: AutoScroll::None,
            auto_scroll_delay: AUTO_SCROLL_DELAY,
            auto_scroll_speed: AUTO_SCROLL_SPEED,
            marquee: Marquee::default(),
            fade: None,
        }
    }
}

impl TextBatocera {
    /// The marquee time a (re)started marquee waits from
    /// (`-mAutoScrollDelay + mAutoScrollSpeed`, 0 without a marquee).
    fn marquee_start_time(&self, has_text: bool) -> i32 {
        if self.auto_scroll != AutoScroll::None && has_text {
            -self.auto_scroll_delay + self.auto_scroll_speed
        } else {
            0
        }
    }

    /// Restarts the marquee (`setText`, `onShow`, `setAutoScroll`).
    fn restart_marquee(&mut self, has_text: bool) {
        self.marquee.offset = 0;
        self.marquee.offset2 = 0;
        self.marquee.time = self.marquee_start_time(has_text);
    }

    /// The baked layers depend on the text cache.
    fn drop_layers(&mut self) {
        self.glow = None;
        self.glow_coverage = None;
        self.reflection_layer = None;
    }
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
            ext: None,
            bato: None,
            layout: Layout::Immediate,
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
            ext: None,
            bato: None,
            layout: Layout::Immediate,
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

    /// `getColor`.
    pub fn get_color(&self) -> u32 {
        self.color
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
        if let Some(b) = &mut self.bato {
            // Batocera: a new text restarts the marquee
            if self.text != text {
                b.restart_marquee(!text.is_empty());
            }
        }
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

    /// Defers the layout ([`TextComponent::on_text_changed`]) until
    /// [`TextComponent::resume_layout`], for a long text set before its
    /// theme: the game lists' description is given its text when the view
    /// is made, then its size, alignment, line spacing and font by the
    /// theme, each of which laid the whole text out again. The layout
    /// depends only on the state it ends in, so laying it out once at the
    /// end gives the same text, size and cache. A render resumes it.
    pub fn suspend_layout(&mut self) {
        if self.layout == Layout::Immediate {
            self.layout = Layout::Suspended;
        }
    }

    /// Ends [`TextComponent::suspend_layout`], laying the text out once if
    /// anything changed meanwhile.
    pub fn resume_layout(&mut self) {
        let pending = self.layout == Layout::Pending;
        self.layout = Layout::Immediate;
        if pending {
            self.on_text_changed();
        }
    }

    /// `onTextChanged` (protected virtual in ES).
    pub fn on_text_changed(&mut self) {
        if self.layout != Layout::Immediate {
            self.layout = Layout::Pending;
            self.text_cache = None;
            return;
        }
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

        let mut allow_wrapping = self.base.size().y > f.get_height(self.line_spacing);
        let multi_line = self.bato.as_ref().map_or(MultiLine::Auto, |b| b.multi_line);
        // Batocera: a horizontal marquee keeps one line (unless multiLine
        // is forced), whole, aligned to its start when it overflows
        let horizontal = multi_line != MultiLine::Multi
            && self
                .bato
                .as_ref()
                .is_some_and(|b| b.auto_scroll == AutoScroll::Horizontal);
        match multi_line {
            MultiLine::Auto => {}
            MultiLine::Multi => allow_wrapping = true,
            MultiLine::Single => allow_wrapping = false,
        }
        if horizontal {
            allow_wrapping = false;
        }
        let mut text = self.calculate_extent(&f, allow_wrapping);
        let mut size = self.base.size();
        if let Some(ext) = &self.ext {
            // the padding shrinks the text box
            size.x -= ext.padding.x + ext.padding.z;
        }
        let one_liner = horizontal
            || match multi_line {
                MultiLine::Auto => size.y > 0.0 && size.y <= f.get_height(self.line_spacing),
                MultiLine::Multi => false,
                MultiLine::Single => size.y > 0.0,
            };
        let mut alignment = self.horizontal_alignment;

        if one_liner {
            let newline = text.find('\n');
            // single line of text - stop at the first newline since it'll mess everything up
            if let Some(newline) = newline {
                text.truncate(newline);
            }
            let mut text_size = f.size_text(&text, DEFAULT_LINE_SPACING);
            // Batocera: a scrolling text (either way) is never abbreviated,
            // only clipped to its box
            let add_abbrev = self.auto_scroll() == AutoScroll::None
                && (newline.is_some() || text_size.x > size.x);
            if horizontal && size.x > 0.0 && text_size.x > size.x + 1.0 {
                alignment = Alignment::start();
            }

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
        // ES quirk: the cache is built with the component opacity as
        // alpha, not the alpha of mColor (setColor/setOpacity fix it).
        let color = ((self.color >> 8) << 8) | u32::from(self.base.opacity);
        let extra_color = self.bato.as_ref().and_then(|b| b.extra_color);
        let mut cache = f.build_text_cache_ex(
            &text,
            Vec2::new(0.0, 0.0),
            color,
            size.x,
            alignment,
            self.line_spacing,
            extra_color.is_some(),
        );
        if let Some(extra) = extra_color {
            cache.set_colors(color, self.extra_color_now(extra));
        }
        self.text_cache = Some(cache);
        if let Some(b) = &mut self.bato {
            b.drop_layers();
            b.marquee.speed = 0.0;
            b.marquee.text_length = None;
        }
    }

    /// `extraTextColor` faded with the component.
    ///
    /// Batocera bug fixed: Batocera draws the `(...)` and `[...]` segments
    /// in `extraTextColor` without the component opacity, so they stayed
    /// opaque while the rest of the text faded; they fade with it here.
    fn extra_color_now(&self, extra: u32) -> u32 {
        let alpha = (f32::from(self.base.opacity) / 255.0 * (extra & 0xFF) as f32) as u32;
        (extra & 0xFFFFFF00) | alpha
    }

    /// `onColorChanged`.
    fn on_color_changed(&mut self) {
        let extra = self
            .bato
            .as_ref()
            .and_then(|b| b.extra_color)
            .map(|e| self.extra_color_now(e));
        if let Some(cache) = &mut self.text_cache {
            match extra {
                // Batocera's `setColors`
                Some(extra) => cache.set_colors(self.color, extra),
                None => cache.set_color(self.color),
            }
        }
    }

    /// `setHorizontalAlignment`.
    pub fn set_horizontal_alignment(&mut self, align: Alignment) {
        self.horizontal_alignment = align;
        self.on_text_changed();
    }

    /// `mHorizontalAlignment`.
    pub fn get_horizontal_alignment(&self) -> Alignment {
        self.horizontal_alignment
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

    /// `getLineSpacing`.
    pub fn get_line_spacing(&self) -> f32 {
        self.line_spacing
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
    #[cfg(test)]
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

    /// Batocera's `setColor` (only when it changes).
    fn set_menu_color(&mut self, color: u32) {
        if self.color != color {
            self.set_color(color);
        }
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

        // GuiComponent::setOpacity (first: the extra color follows it)
        // (the glow's alpha follows it: see `glow_layer`)
        self.base.opacity = opacity;
        self.on_color_changed();
        self.base.set_children_opacity(opacity);
    }

    fn get_opacity(&self) -> u8 {
        (self.color & 0x000000FF) as u8
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        if self.layout != Layout::Immediate {
            self.resume_layout();
        }
        if self.ext.is_some() {
            self.render_batocera(parent_trans);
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
            // Batocera (I15): with the mouse debug view, the box of the
            // text under the pointer too
            if debug_text || (self.base.mouse_over && crate::core::mouse::debug_mouse()) {
                // draw the "textbox" area, what we are aligned within
                renderer::set_matrix(&trans);
                renderer::draw_rect(0.0, 0.0, size.x, size.y, 0xFF000033, 0xFF000033);
            }

            trans.translate(off);
            // Batocera's `renderTextCacheEx` rounds the text's matrix even
            // where its renderer keeps sub-pixel positions (ES's
            // `setMatrix` rounds it anyway)
            trans.round();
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

    fn speech_text(&self) -> Option<String> {
        Some(self.text.clone())
    }

    fn set_value(&mut self, value: &str) {
        self.set_text(value);
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);

        let Some(elem) = theme.get_element(view, element, "text") else {
            return;
        };

        self.apply_es_element(elem, properties);
        if theme.is_batocera() {
            self.apply_batocera_element(elem, properties);
            theme_ext::apply_shared(self, theme, elem, properties);
        }
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        if self.ext.is_some() {
            theme_ext::update_storyboard(self, delta_time);
            if let Some(ext) = &self.ext {
                theme_ext::update_children(ext, delta_time);
            }
        }
        if self.bato.is_some() {
            self.update_marquee(delta_time);
        }
    }

    fn on_show(&mut self) {
        self.base.show_children();
        let has_text = !self.text.is_empty();
        if let Some(b) = &mut self.bato {
            b.marquee.hidden = false;
            b.restart_marquee(has_text);
        }
        if self.ext.is_some() {
            theme_ext::on_show(self);
        }
    }

    fn on_hide(&mut self) {
        self.base.hide_children();
        if let Some(b) = &mut self.bato {
            b.marquee.hidden = true;
        }
        if self.ext.is_some() {
            theme_ext::on_hide(self);
        }
    }
}

impl TextComponent {
    /// ES's `TextComponent::applyTheme` after `GuiComponent::applyTheme`.
    fn apply_es_element(&mut self, elem: &ThemeElement, properties: u32) {
        use theme_flags::*;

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

    /// Batocera's text properties (`batocera` dialect).
    pub fn apply_batocera_element(&mut self, elem: &ThemeElement, properties: u32) {
        use theme_flags::*;
        let b = self.bato.get_or_insert_with(Default::default);
        let mut auto_scroll = None;
        if properties & COLOR != 0 {
            // `setBonusTextColor`: kept when the element has none
            if elem.has("extraTextColor") {
                b.extra_color = Some(elem.get_uint("extraTextColor"));
            }
            b.glow_color = if elem.has("glowColor") {
                elem.get_uint("glowColor")
            } else {
                0
            };
            if elem.has("glowSize") {
                b.glow_size = effects::theme_glow_size(elem.get_float("glowSize"));
            }
            if elem.has("glowOffset") {
                b.glow_offset = elem.get_vec2("glowOffset");
            }
            b.reflection = if elem.has("reflexion") {
                elem.get_vec2("reflexion")
            } else {
                Vec2::ZERO
            };
            b.reflect_on_frame = elem.has("reflexionOnFrame") && elem.get_bool("reflexionOnFrame");
            // Batocera's `Math::clamp(value, min, max)` keeps only the
            // lower bound
            if elem.has("autoScrollDelay") {
                b.auto_scroll_delay = (elem.get_float("autoScrollDelay") as i32).max(0);
            }
            if elem.has("autoScrollSpeed") {
                b.auto_scroll_speed = (elem.get_float("autoScrollSpeed") as i32).max(10);
            }
            auto_scroll = Some(if elem.has("singleLineScroll") {
                if elem.get_bool("singleLineScroll") {
                    AutoScroll::Horizontal
                } else {
                    AutoScroll::None
                }
            } else if elem.has("autoScroll") {
                AutoScroll::parse(elem.get_string("autoScroll"))
            } else {
                AutoScroll::None
            });
        }
        if elem.has("emptyTextDefaults") {
            b.binding_defaults = elem.get_bool("emptyTextDefaults");
        }
        if elem.has("multiLine") {
            b.multi_line = match elem.get_string("multiLine") {
                "true" => MultiLine::Multi,
                "false" => MultiLine::Single,
                _ => MultiLine::Auto,
            };
        }
        b.drop_layers();
        if properties & ALIGNMENT != 0 && elem.has("verticalAlignment") {
            self.vertical_alignment = match elem.get_string("verticalAlignment") {
                "top" => Alignment::Top,
                "bottom" => Alignment::Bottom,
                _ => Alignment::Center,
            };
        }
        if let Some(auto_scroll) = auto_scroll {
            self.set_auto_scroll(auto_scroll);
        }
        self.on_text_changed();
    }

    /// The text's whole theming from an element (ES's and, for `batocera`
    /// themes, Batocera's), for the components wrapping a text (clock,
    /// battery text) and themed children.
    pub fn apply_text_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
    ) {
        self.apply_es_element(elem, properties);
        if theme.is_batocera() {
            self.apply_batocera_element(elem, properties);
        }
    }

    /// `setGlowColor`, `setGlowSize`, `setGlowOffset`; the size at most
    /// [`effects::MAX_GLOW_SIZE`] (the grid tiles' labels animate it).
    pub fn set_glow(&mut self, color: u32, size: i32, offset: Vec2) {
        let b = self.bato.get_or_insert_with(Default::default);
        b.glow_color = color;
        b.glow_size = size.min(effects::MAX_GLOW_SIZE);
        b.glow_offset = offset;
        b.glow = None;
    }

    /// `setMultiLine`.
    pub fn set_multi_line(&mut self, multi_line: MultiLine) {
        self.bato.get_or_insert_with(Default::default).multi_line = multi_line;
        self.on_text_changed();
    }

    /// `reflexion` and `reflexionOnFrame`.
    pub fn set_reflection(&mut self, reflection: Vec2, on_frame: bool) {
        let b = self.bato.get_or_insert_with(Default::default);
        b.reflection = reflection;
        b.reflect_on_frame = on_frame;
    }

    /// `getAutoScroll`.
    pub fn auto_scroll(&self) -> AutoScroll {
        self.bato
            .as_ref()
            .map_or(AutoScroll::None, |b| b.auto_scroll)
    }

    /// `setAutoScroll`: restarts the marquee and lays the text out again.
    pub fn set_auto_scroll(&mut self, value: AutoScroll) {
        let has_text = !self.text.is_empty();
        let b = self.bato.get_or_insert_with(Default::default);
        if b.auto_scroll == value {
            return;
        }
        b.auto_scroll = value;
        b.marquee.time = b.marquee_start_time(has_text);
        // Batocera quirk: `onSizeChanged`, which freezes an automatic size
        // at the current one
        self.on_size_changed();
    }

    /// The marquee offsets (`mMarqueeOffset`, `mMarqueeOffset2`).
    #[cfg(test)]
    pub fn marquee_offsets(&self) -> (i32, i32) {
        self.bato
            .as_ref()
            .map_or((0, 0), |b| (b.marquee.offset, b.marquee.offset2))
    }

    /// The text's coverage, drawn once in white offscreen with `pad`
    /// pixels around its glyphs: the alpha bytes, their size and the
    /// position of the first byte in the cache's coordinates. `None`
    /// without glyphs or for a layer larger than 4096 pixels.
    fn coverage(&mut self, pad: i32) -> Option<(Vec<u8>, i32, i32, Vec2)> {
        let font = self.font.clone()?;
        let cache = self.text_cache.as_mut()?;
        let coverage = text_coverage(&font, cache, pad);
        self.on_color_changed();
        coverage
    }

    /// The baked glow layer of the current text cache (computed once per
    /// text and glow alpha: Batocera redraws the text 8 x glowSize times
    /// per frame).
    ///
    /// The layer depends on the text's coverage and on the glow's alpha,
    /// in which the component's opacity is (`setOpacity` changes it every
    /// frame of a fade): the coverage is kept with the text cache, and the
    /// layer is baked again from it only when the alpha changes. On the
    /// DE10-Nano, carbon-batocera's glowing texts drew themselves again in
    /// every frame of its carousel's fades, about 10 ms a frame.
    fn glow_layer(&mut self) -> Option<(TextureRef, Vec2)> {
        let b = self.bato.as_ref()?;
        if b.glow_color & 0xFF == 0 || b.glow_size <= 0 {
            return None;
        }
        let (glow_color, glow_size, glow_offset) = (b.glow_color, b.glow_size, b.glow_offset);
        let opacity = f32::from(self.base.opacity) / 255.0;
        let cross = glow_size == 1 && glow_offset == Vec2::ZERO;
        let alpha = if cross {
            ((glow_color & 0xFF) * 2).min(0xFF)
        } else {
            glow_color & 0xFF
        };
        let alpha = (alpha as f32 * opacity) as u8;
        if let Some(glow) = &b.glow
            && b.glow_alpha == alpha
        {
            return Some(glow.clone());
        }
        let g = if cross { 1 } else { glow_size };
        let pad = 2 * g;
        let coverage = match &b.glow_coverage {
            Some(kept) if kept.pad == pad => Rc::clone(kept),
            _ => {
                let (alpha, w, h, origin) = self.coverage(pad)?;
                let drawn = Rc::new(Coverage {
                    alpha,
                    w,
                    h,
                    origin,
                    pad,
                });
                if let Some(b) = &mut self.bato {
                    b.glow_coverage = Some(Rc::clone(&drawn));
                }
                drawn
            }
        };
        let (width, height) = (coverage.w as usize, coverage.h as usize);
        let layer = effects::glow_alpha(&coverage.alpha, width, height, g, alpha, cross);
        let texture = effects::alpha_texture_of(width, height, layer);
        let glow = (texture, coverage.origin + glow_offset);
        if let Some(b) = &mut self.bato {
            b.glow = Some(glow.clone());
            b.glow_alpha = alpha;
        }
        Some(glow)
    }

    /// The text's coverage for the reflection and the bottom of its glyphs
    /// (`maxY` of Batocera's `renderGradientTextCache`), baked once per
    /// text: Batocera redraws the glyphs with gradient colors every frame.
    fn reflection_layer(&mut self) -> Option<(TextureRef, Vec2, f32)> {
        let b = self.bato.as_ref()?;
        if b.reflection == Vec2::ZERO {
            return None;
        }
        if let Some(layer) = &b.reflection_layer {
            return Some(layer.clone());
        }
        let (coverage, w, h, origin) = self.coverage(0)?;
        let max_y = origin.y + h as f32;
        let texture = effects::alpha_texture_of(w as usize, h as usize, coverage);
        if let Some(b) = &mut self.bato {
            b.reflection_layer = Some((texture.clone(), origin, max_y));
        }
        Some((texture, origin, max_y))
    }

    /// `TextComponent::update`'s marquee: advances it and asks the main
    /// loop for the frame of its next change (`power_saver::wake_in`), so
    /// a scrolling text keeps moving on an idle screen.
    fn update_marquee(&mut self, delta_time: i32) {
        let Some(b) = self.bato.as_deref_mut() else {
            return;
        };
        let size = self.base.size();
        let padding = self.ext.as_ref().map_or(Vec4::ZERO, |e| e.padding);
        let next = match (b.auto_scroll, &self.text_cache, &self.font) {
            _ if b.marquee.hidden => None,
            (AutoScroll::Horizontal, Some(cache), Some(font))
                if b.multi_line != MultiLine::Multi && size.x > 0.0 =>
            {
                if b.marquee.speed == 0.0 {
                    // pixels per second ( based on nes-mini font at 1920x1080 to produce a speed of 200 )
                    b.marquee.speed = font
                        .size_text("ABCDEFGHIJKLMNOPQRSTUVWXYZ", DEFAULT_LINE_SPACING)
                        .x
                        * 0.247;
                }
                let limit = size.x - padding.x - padding.z;
                Some(marquee_horizontal(
                    &mut b.marquee,
                    delta_time,
                    cache.metrics.size.x,
                    limit,
                    marquee_speed_factor(),
                ))
            }
            (AutoScroll::Vertical, Some(_), Some(font)) if size.y > 0.0 => {
                // Batocera bug fixed: Batocera subtracts the top padding
                // twice (`mPadding.y() - mPadding.y()`)
                let limit = (size.y - padding.y - padding.w) as i32;
                // Batocera quirk: the length is the whole text wrapped at
                // the box's width, even when the box shows one line (a box
                // under 1.8 lines): that line scrolls up out of the box
                let text_length = *b.marquee.text_length.get_or_insert_with(|| {
                    let upper;
                    let text = if self.uppercase {
                        upper = string_util::to_upper(&self.text);
                        &upper
                    } else {
                        &self.text
                    };
                    font.size_wrapped_text(text, size.x, self.line_spacing).y as i32
                });
                Some(marquee_vertical(
                    &mut b.marquee,
                    delta_time,
                    text_length,
                    limit,
                    b.auto_scroll_speed,
                    b.auto_scroll_delay,
                ))
            }
            _ => None,
        };
        match next {
            Some(Some(ms)) => power_saver::wake_in(ms),
            Some(None) => {}
            None => {
                let hidden = b.marquee.hidden;
                let speed = b.marquee.speed;
                b.marquee = Marquee {
                    hidden,
                    speed,
                    ..Marquee::default()
                };
            }
        }
    }

    /// `TextComponent::render` of the `batocera` dialect: Batocera's
    /// transform additions, `clipRect`, padding, the baked glow, the
    /// marquee, the reflection and themed children.
    fn render_batocera(&mut self, parent_trans: &Transform) {
        let size = self.base.size();
        let ext = self.ext.as_ref().expect("batocera");
        let padding = ext.padding;
        let pre = ext.pre_transform(parent_trans, size, self.base.scale);
        let mut trans = pre * self.get_transform();
        let clipped = self.ext.as_ref().is_some_and(|e| e.begin_clip());
        let (auto_scroll, marquee) = self
            .bato
            .as_ref()
            .map_or((AutoScroll::None, Marquee::default()), |b| {
                (b.auto_scroll, b.marquee)
            });

        if self.render_background {
            renderer::set_matrix(&trans);
            renderer::draw_rect(0.0, 0.0, size.x, size.y, self.bg_color, self.bg_color);
        }

        // a scrolling text is clipped to its box (unless rotated)
        let marquee_clip =
            auto_scroll != AutoScroll::None && self.base.rotation == 0.0 && trans.m[1] == 0.0;
        if marquee_clip {
            let top_left = trans * Vec3::new(0.0, 0.0, 0.0);
            let dim = trans * Vec3::new(size.x, size.y, 0.0) - top_left;
            renderer::push_clip_rect(
                Vec2i::new(top_left.x as i32, top_left.y as i32),
                Vec2i::new(
                    (math::round(dim.x) as i32).max(1),
                    (math::round(dim.y) as i32).max(1),
                ),
            );
        }

        let children_trans = trans;
        if self.text_cache.is_some() {
            let glow = self.glow_layer();
            let reflection = self.reflection_layer();
            let cache = self.text_cache.as_ref().expect("checked");
            let text_size = cache.metrics.size;
            let box_h = self.get_size().y - padding.y - padding.w;
            let y_off = match self.vertical_alignment {
                Alignment::Top => 0.0,
                Alignment::Bottom => box_h - text_size.y,
                _ => (box_h - text_size.y) / 2.0,
            };
            let off = Vec3::new(padding.x, padding.y + y_off, 0.0);
            let draw_trans = trans;
            let shift = match auto_scroll {
                AutoScroll::Vertical => Vec3::new(0.0, marquee.offset as f32, 0.0),
                _ => Vec3::new(marquee.offset as f32, 0.0, 0.0),
            };
            trans.translate(off - shift);
            if auto_scroll == AutoScroll::Vertical && marquee_clip {
                // Batocera's `vscrolleffect.glsl`: the text fades over the
                // top and bottom 4 px of the box (`s_offset` the marquee
                // offset, `s_height` the box's height)
                let fade = VerticalFade {
                    top: marquee.offset as f32,
                    bottom: marquee.offset as f32 + size.y,
                };
                self.draw_text_faded(&trans, glow.as_ref(), fade);
            } else {
                self.draw_text_at(&trans, glow.as_ref());
            }

            // render currently selected item text again if
            // marquee is scrolled far enough for it to repeat
            if marquee.offset2 != 0 && auto_scroll == AutoScroll::Horizontal {
                let mut again = draw_trans;
                again.translate(off - Vec3::new(marquee.offset2 as f32, 0.0, 0.0));
                self.draw_text_at(&again, glow.as_ref());
            }

            if let (Some((texture, origin, max_y)), Some(b)) = (reflection, &self.bato) {
                let mut mirror = trans;
                mirror.translate(Vec3::new(-off.x, -off.y, 0.0));
                mirror.m[5] = -mirror.m[5];
                mirror.m[13] += off.y
                    + text_size.y
                    + if b.reflect_on_frame {
                        size.y
                    } else {
                        text_size.y
                    };
                draw_reflection(
                    &mirror,
                    &texture,
                    origin,
                    max_y,
                    self.color,
                    self.base.opacity,
                    b.reflection,
                );
            }
        }

        if let Some(ext) = &self.ext {
            theme_ext::render_children(ext, &children_trans, size);
        }
        if marquee_clip {
            renderer::pop_clip_rect();
        }
        if clipped {
            renderer::pop_clip_rect();
        }
    }

    /// Draws the glow layer and the text with `trans` as the text's origin.
    fn draw_text_at(&self, trans: &Transform, glow: Option<&(TextureRef, Vec2)>) {
        // Batocera's `renderTextCacheEx` rounds the text's matrix (and the
        // glow's) even where its renderer keeps sub-pixel positions
        let mut trans = *trans;
        trans.round();
        let trans = &trans;
        if let (Some((texture, origin)), Some(b)) = (glow, &self.bato) {
            let mut glow_trans = *trans;
            glow_trans.translate(Vec3::new(origin.x, origin.y, 0.0));
            renderer::set_matrix(&glow_trans);
            renderer::bind_texture(Some(texture));
            // Batocera draws the glow with the glyph atlas (`linear`)
            renderer::set_texture_linear(true);
            let (w, h) = (texture.width() as f32, texture.height() as f32);
            let col = (b.glow_color & 0xFFFFFF00) | 0xFF;
            let v = [
                Vertex::new(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), col),
                Vertex::new(Vec2::new(0.0, h), Vec2::new(0.0, 1.0), col),
                Vertex::new(Vec2::new(w, 0.0), Vec2::new(1.0, 0.0), col),
                Vertex::new(Vec2::new(w, h), Vec2::new(1.0, 1.0), col),
            ];
            renderer::draw_triangle_strips(&v);
        }

        renderer::set_matrix(trans);
        if let Some(font) = &self.font {
            font.render_text_cache(self.text_cache.as_ref());
        }
    }

    /// [`draw_text_at`](Self::draw_text_at) through Batocera's
    /// `vscrolleffect.glsl` (a vertical marquee): the glyphs (and the glow
    /// layer) are recorded in the text's coordinates, the quads crossing
    /// the 4 px bands at the box's top and bottom are cut at the bands'
    /// edges with their alpha scaled there (the vertex colors then ramp it
    /// linearly, as the shader does per pixel), and those outside the box
    /// are dropped.
    fn draw_text_faded(
        &mut self,
        trans: &Transform,
        glow: Option<&(TextureRef, Vec2)>,
        fade: VerticalFade,
    ) {
        let mut scratch = self
            .bato
            .as_mut()
            .and_then(|b| b.fade.take())
            .unwrap_or_default();
        {
            let FadeScratch { list, verts } = &mut *scratch;
            renderer::record_offscreen_into(list, || {
                self.draw_text_at(&Transform::IDENTITY, glow);
            });
            // rounded as `renderTextCacheEx` does (see `draw_text_at`)
            let mut trans = *trans;
            trans.round();
            renderer::set_matrix(&trans);
            for (cmd, v) in list.iter() {
                verts.clear();
                let drawn = if fade_vertices(v, fade, verts) {
                    verts.as_slice()
                } else {
                    v
                };
                renderer::bind_texture(cmd.texture.as_ref());
                renderer::set_texture_linear(cmd.smooth);
                renderer::draw_triangle_strips_ex(drawn, cmd.src, cmd.dst);
            }
        }
        if let Some(b) = self.bato.as_mut() {
            b.fade = Some(scratch);
        }
    }
}

/// Batocera's `vscrolleffect.glsl` on a vertical marquee, in the text's
/// coordinates: the alpha is multiplied by `(y - top) / 4` over the band
/// below `top` and by `(bottom - y) / 4` over the band above `bottom`
/// (`s_forcetop` = `s_forcebottom` = 4), 0 outside.
#[derive(Debug, Clone, Copy, PartialEq)]
struct VerticalFade {
    top: f32,
    bottom: f32,
}

/// The height of the fading bands.
const FADE_BAND: f32 = 4.0;

impl VerticalFade {
    fn factor(&self, y: f32) -> f32 {
        ((y - self.top) / FADE_BAND).clamp(0.0, 1.0)
            * ((self.bottom - y) / FADE_BAND).clamp(0.0, 1.0)
    }
}

/// The faded vertices of a recorded command: a text cache's glyphs (6
/// vertices each: the quad with its first and last vertex repeated) or one
/// quad (the glow layer), into `out` as glyph groups. False for any other
/// shape (drawn unfaded).
fn fade_vertices(v: &[Vertex], fade: VerticalFade, out: &mut Vec<Vertex>) -> bool {
    if v.len() == 4 {
        fade_quad([v[0], v[1], v[2], v[3]], fade, out);
        return true;
    }
    if !v.len().is_multiple_of(6) {
        return false;
    }
    for g in v.as_chunks::<6>().0 {
        if g[0] != g[1] || g[4] != g[5] {
            out.clear();
            return false;
        }
        fade_quad([g[1], g[2], g[3], g[4]], fade, out);
    }
    true
}

/// Scales the alpha of a `0xRRGGBBAA` color.
fn scale_alpha(col: u32, f: f32) -> u32 {
    (col & 0xFFFF_FF00) | (((col & 0xFF) as f32 * f + 0.5) as u32).min(255)
}

/// The vertex between `a` and `b` at `t`.
fn lerp_vertex(a: &Vertex, b: &Vertex, t: f32) -> Vertex {
    let channel = |shift: u32| {
        let (ca, cb) = (
            ((a.col >> shift) & 0xFF) as f32,
            ((b.col >> shift) & 0xFF) as f32,
        );
        ((ca + (cb - ca) * t + 0.5) as u32).min(255) << shift
    };
    Vertex::new(
        a.pos + (b.pos - a.pos) * t,
        a.tex + (b.tex - a.tex) * t,
        channel(24) | channel(16) | channel(8) | channel(0),
    )
}

/// One quad (top-left, bottom-left, top-right, bottom-right) through the
/// fade: dropped outside the box, kept whole inside the bands, else cut at
/// the bands' edges with the alpha scaled at each cut.
fn fade_quad(q: [Vertex; 4], fade: VerticalFade, out: &mut Vec<Vertex>) {
    let [tl, bl, tr, br] = q;
    let (y0, y1) = (tl.pos.y, bl.pos.y);
    let (min_y, max_y) = q.iter().fold((f32::MAX, f32::MIN), |(a, b), v| {
        (a.min(v.pos.y), b.max(v.pos.y))
    });
    if max_y <= fade.top || min_y >= fade.bottom {
        // outside the box (an empty glyph included)
        return;
    }
    let axis_aligned =
        tr.pos.y == y0 && br.pos.y == y1 && bl.pos.x == tl.pos.x && br.pos.x == tr.pos.x;
    if !axis_aligned || y1 <= y0 {
        // not a glyph quad: per-vertex alpha
        let f = |v: Vertex| Vertex {
            col: scale_alpha(v.col, fade.factor(v.pos.y)),
            ..v
        };
        out.extend_from_slice(&[f(tl), f(tl), f(bl), f(tr), f(br), f(br)]);
        return;
    }
    if y0 >= fade.top + FADE_BAND && y1 <= fade.bottom - FADE_BAND {
        out.extend_from_slice(&[tl, tl, bl, tr, br, br]);
        return;
    }
    let cuts = [fade.top + FADE_BAND, fade.bottom - FADE_BAND, fade.bottom];
    let end = y1.min(fade.bottom);
    let mut a = y0.max(fade.top);
    while a < end {
        let b = cuts.iter().copied().filter(|&c| c > a).fold(end, f32::min);
        let (t0, t1) = ((a - y0) / (y1 - y0), (b - y0) / (y1 - y0));
        let (fa, fb) = (fade.factor(a), fade.factor(b));
        let mut top_l = lerp_vertex(&tl, &bl, t0);
        let mut bot_l = lerp_vertex(&tl, &bl, t1);
        let mut top_r = lerp_vertex(&tr, &br, t0);
        let mut bot_r = lerp_vertex(&tr, &br, t1);
        top_l.col = scale_alpha(top_l.col, fa);
        top_r.col = scale_alpha(top_r.col, fa);
        bot_l.col = scale_alpha(bot_l.col, fb);
        bot_r.col = scale_alpha(bot_r.col, fb);
        if fa > 0.0 || fb > 0.0 {
            out.extend_from_slice(&[top_l, top_l, bot_l, top_r, bot_r, bot_r]);
        }
        a = b;
    }
}

/// Batocera's horizontal marquee step (`TextComponent::update` with
/// `HORIZONTAL`): after a 1 s wait, the line scrolls by its length plus a
/// gap of 1.5 s of scrolling, its copy following it, then starts over.
/// Returns the ms until the offsets change again, `None` while the text
/// fits. `speed_factor` ([`marquee_speed_factor`]) scales the scrolling
/// speed, not the gap.
fn marquee_horizontal(
    m: &mut Marquee,
    delta_time: i32,
    text_length: f32,
    limit: f32,
    speed_factor: f32,
) -> Option<i32> {
    // always reset the marquee offsets
    m.offset = 0;
    m.offset2 = 0;

    // if we're not scrolling and this object's text goes outside our size, marquee it!
    if text_length <= limit || m.speed <= 0.0 {
        return None;
    }
    // loop
    // Degauss's text scroll speed: the pixels per second scaled (exactly
    // the same at NORMAL), the gap between the copies kept
    let speed = m.speed * speed_factor;
    let delay = 1000.0;
    let scroll_length = text_length;
    let return_length = m.speed * 1.5;
    let scroll_time = (scroll_length * 1000.0) / speed;
    let return_time = (return_length * 1000.0) / speed;
    let max_time = ((delay + scroll_time + return_time) as i32).max(1);

    m.time += delta_time;
    while m.time > max_time {
        m.time -= max_time;
    }

    m.offset = math::scroll::r#loop(
        delay,
        scroll_time + return_time,
        m.time as f32,
        scroll_length + return_length,
    ) as i32;

    if m.offset as f32 > scroll_length - (limit - return_length) {
        m.offset2 = (m.offset as f32 - (scroll_length + return_length)) as i32;
        if m.offset2 == 0 {
            m.offset = 0;
        }
    }

    let wait = if (m.time as f32) < delay {
        delay as i32 - m.time
    } else {
        (1000.0 / speed) as i32
    };
    Some(wait.max(1))
}

/// Batocera's vertical marquee step (`TextComponent::update` with
/// `VERTICAL`): after `delay` ms, the lines scroll up one pixel every
/// `speed` ms; the end stays `AUTO_SCROLL_RESET_DELAY` ms, then the text
/// starts over. Returns the ms until the offset changes again, `None`
/// while the text fits.
fn marquee_vertical(
    m: &mut Marquee,
    delta_time: i32,
    text_length: i32,
    limit: i32,
    speed: i32,
    delay: i32,
) -> Option<i32> {
    if text_length <= limit {
        return None;
    }
    let speed = speed.max(1);
    m.time += delta_time;

    while m.time >= speed {
        m.offset += 1;
        m.time -= speed;
    }

    let mut wait = speed - m.time;
    if m.offset + limit >= text_length {
        m.offset = text_length - limit;
        m.offset2 += delta_time;
        if m.offset2 >= AUTO_SCROLL_RESET_DELAY {
            m.offset = 0;
            m.offset2 = 0;
            m.time = -delay + speed;
            wait = speed - m.time;
        } else {
            wait = AUTO_SCROLL_RESET_DELAY - m.offset2;
        }
    }
    Some(wait.max(1))
}

/// Batocera's reflection of a text: the glyphs mirrored under it, their
/// alpha going from `reflection.x` next to the text to `reflection.y` at
/// the far end (the alpha of the text color, and the component opacity
/// once more at the far end, as Batocera computes them). `texture` is the
/// text's coverage at `origin`, `max_y` the bottom of its glyphs.
fn draw_reflection(
    mirror: &Transform,
    texture: &TextureRef,
    origin: Vec2,
    max_y: f32,
    color: u32,
    opacity: u8,
    reflection: Vec2,
) {
    let base_opacity = f32::from(opacity) / 255.0;
    let mut alpha = (color & 0xFF) as f32 / 255.0;
    let alpha2 = base_opacity * alpha * reflection.y;
    alpha *= reflection.x;
    // `renderGradientTextCache(colorB, colorT)`: the top of the glyphs
    // (y = 0) in the far color, their bottom (`maxY`) in the near one
    let at = |y: f32| {
        let t = if max_y == 0.0 {
            1.0
        } else {
            (y / max_y).clamp(0.0, 1.0)
        };
        let a = alpha2 * (1.0 - t) + alpha * t;
        (color & 0xFFFFFF00) | (255.0 * a.clamp(0.0, 1.0)) as u32
    };
    let (w, h) = (texture.width() as f32, texture.height() as f32);
    let (top, bottom) = (at(origin.y), at(origin.y + h));
    let v = [
        Vertex::new(Vec2::new(origin.x, origin.y), Vec2::new(0.0, 0.0), top),
        Vertex::new(
            Vec2::new(origin.x, origin.y + h),
            Vec2::new(0.0, 1.0),
            bottom,
        ),
        Vertex::new(Vec2::new(origin.x + w, origin.y), Vec2::new(1.0, 0.0), top),
        Vertex::new(
            Vec2::new(origin.x + w, origin.y + h),
            Vec2::new(1.0, 1.0),
            bottom,
        ),
    ];
    renderer::set_matrix(mirror);
    renderer::bind_texture(Some(texture));
    // the mirrored glyphs (Batocera's atlas is `linear`)
    renderer::set_texture_linear(true);
    renderer::draw_triangle_strips(&v);
}

impl Themed for TextComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.ext.as_deref()
    }

    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        &mut self.ext
    }

    fn theme_type(&self) -> &'static str {
        "text"
    }

    fn get_property(&self, name: &str) -> Option<PropValue> {
        text_get_property(self, name)
    }

    fn set_property(&mut self, name: &str, value: &PropValue) {
        if !text_set_property(self, name, value) {
            theme_ext::set_shared_property(self, name, value);
        }
    }

    fn apply_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
        _scale: Vec2,
    ) {
        self.apply_text_element(theme, elem, properties);
    }

    fn binding_defaults(&self) -> bool {
        self.bato.as_ref().is_some_and(|b| b.binding_defaults)
    }
}

/// `TextComponent::getProperty` (also for the components wrapping a text).
pub fn text_get_property(t: &TextComponent, name: &str) -> Option<PropValue> {
    let scale = t.base.parent_size_or_screen();
    let b = t.bato.as_deref();
    Some(match name {
        "size" | "maxSize" | "minSize" => PropValue::Pair(t.base.size() / scale),
        "color" => PropValue::Color(t.color),
        "backgroundColor" => PropValue::Color(t.bg_color),
        "glowColor" => PropValue::Color(b.map_or(0, |b| b.glow_color)),
        "glowSize" => PropValue::Float(b.map_or(2.0, |b| b.glow_size as f32)),
        "glowOffset" => PropValue::Pair(b.map_or(Vec2::ZERO, |b| b.glow_offset)),
        "reflexion" => PropValue::Pair(b.map_or(Vec2::ZERO, |b| b.reflection)),
        "lineSpacing" => PropValue::Float(t.line_spacing),
        "text" | "value" => PropValue::Str(t.text.clone()),
        "fontPath" => PropValue::Str(
            t.font
                .as_ref()
                .map_or(String::new(), |f| f.get_path().to_owned()),
        ),
        "multiLine" => PropValue::Str(
            match b.map_or(MultiLine::Auto, |b| b.multi_line) {
                MultiLine::Multi => "true",
                MultiLine::Single => "false",
                MultiLine::Auto => "",
            }
            .to_owned(),
        ),
        "autoScroll" => PropValue::Str(
            match t.auto_scroll() {
                AutoScroll::Horizontal => "horizontal",
                AutoScroll::Vertical => "vertical",
                AutoScroll::None => "",
            }
            .to_owned(),
        ),
        "autoScrollDelay" => {
            PropValue::Float(b.map_or(AUTO_SCROLL_DELAY, |b| b.auto_scroll_delay) as f32)
        }
        "autoScrollSpeed" => {
            PropValue::Float(b.map_or(AUTO_SCROLL_SPEED, |b| b.auto_scroll_speed) as f32)
        }
        "singleLineScroll" => PropValue::Bool(t.auto_scroll() == AutoScroll::Horizontal),
        _ => return theme_ext::get_shared_property(t, name),
    })
}

/// `TextComponent::setProperty`; false for the properties it does not
/// handle (the caller passes them to the shared ones).
pub fn text_set_property(t: &mut TextComponent, name: &str, value: &PropValue) -> bool {
    match (name, value) {
        ("fontPath", PropValue::Str(path)) => {
            let size = t
                .font
                .as_ref()
                .map_or(font_size_medium() as i32, |f| f.get_size());
            t.set_font(Some(Font::get(size, path)));
        }
        ("multiLine", PropValue::Str(s)) => t.set_multi_line(match s.as_str() {
            "true" => MultiLine::Multi,
            "false" => MultiLine::Single,
            _ => MultiLine::Auto,
        }),
        ("color", PropValue::Color(c)) => t.set_color(*c),
        ("backgroundColor", PropValue::Color(c)) => {
            t.set_background_color(*c);
            t.set_render_background(*c != 0);
        }
        ("glowColor", PropValue::Color(c)) => {
            let b = t.bato.get_or_insert_with(Default::default);
            b.glow_color = *c;
            b.glow = None;
        }
        ("glowSize", PropValue::Float(f)) => {
            let b = t.bato.get_or_insert_with(Default::default);
            // a storyboard's value, bounded as the theme's
            b.glow_size = (*f as i32).min(effects::MAX_GLOW_SIZE);
            b.glow = None;
        }
        ("glowOffset", PropValue::Pair(v)) => {
            let b = t.bato.get_or_insert_with(Default::default);
            b.glow_offset = *v;
            b.glow = None;
        }
        ("reflexion", PropValue::Pair(v)) => {
            let on_frame = t.bato.as_ref().is_some_and(|b| b.reflect_on_frame);
            t.set_reflection(*v, on_frame);
        }
        ("autoScroll", PropValue::Str(s)) => t.set_auto_scroll(AutoScroll::parse(s)),
        ("singleLineScroll", PropValue::Bool(on)) => t.set_auto_scroll(if *on {
            AutoScroll::Horizontal
        } else {
            AutoScroll::None
        }),
        // Batocera takes them as given (no lower bound)
        ("autoScrollDelay", PropValue::Float(f)) => {
            t.bato
                .get_or_insert_with(Default::default)
                .auto_scroll_delay = *f as i32;
        }
        ("autoScrollSpeed", PropValue::Float(f)) => {
            t.bato
                .get_or_insert_with(Default::default)
                .auto_scroll_speed = *f as i32;
        }
        ("lineSpacing", PropValue::Float(f)) => t.set_line_spacing(*f),
        ("text", PropValue::Str(s)) => {
            if t.text != *s {
                t.set_text(s);
            }
        }
        ("value", PropValue::Str(s)) => t.set_value(s),
        _ => return false,
    }
    true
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
    theme_ext::register_kind::<TextComponent>("text", make_extra);
}

/// The coverage of `cache`'s text, drawn once in white offscreen with
/// `pad` pixels around its glyphs: the alpha bytes, their size and the
/// position of the first byte in the cache's coordinates. `None` without
/// glyphs or for a layer larger than 4096 pixels. The cache is left white
/// (the caller recolors it).
pub(crate) fn text_coverage(
    font: &Font,
    cache: &mut TextCache,
    pad: i32,
) -> Option<(Vec<u8>, i32, i32, Vec2)> {
    // the glyphs' bounds: aligned texts start inside their box
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for list in cache.vertex_lists() {
        for v in list.iter() {
            x0 = x0.min(v.pos.x);
            y0 = y0.min(v.pos.y);
            x1 = x1.max(v.pos.x);
            y1 = y1.max(v.pos.y);
        }
    }
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let (x0, y0) = (x0.floor(), y0.floor());
    let w = (x1.ceil() - x0) as i32 + 2 * pad;
    let h = (y1.ceil() - y0) as i32 + 2 * pad;
    if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
        return None;
    }
    cache.set_color(0xFFFFFFFF);
    let cmds = renderer::record_offscreen(|| {
        let mut t = Transform::IDENTITY;
        t.translate(Vec3::new(pad as f32 - x0, pad as f32 - y0, 0.0));
        renderer::set_matrix(&t);
        font.render_text_cache(Some(cache));
    });
    let frame = software::rasterize(&cmds, w, h);
    let coverage = frame.iter().map(|p| ((p >> 16) & 0xFF) as u8).collect();
    Some((coverage, w, h, Vec2::new(x0 - pad as f32, y0 - pad as f32)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::renderer::{TextureType, Vertex};

    fn font() -> Rc<Font> {
        Font::get(32, FONT_PATH_REGULAR)
    }

    fn text(s: &str) -> TextComponent {
        TextComponent::with_text(s, font(), 0x112233FF, Alignment::Left)
    }

    /// The glow layer baked for an opacity is the one a text at that
    /// opacity bakes from scratch; the text's coverage is kept, and the
    /// layer of an unchanged alpha is reused.
    #[test]
    fn the_glow_follows_the_opacity_from_the_kept_coverage() {
        let _lock = test_util::settings_lock();
        let alpha_of = |g: &(TextureRef, Vec2)| match &*g.0.pixels() {
            crate::core::renderer::Pixels::Alpha(a) => (a.clone(), g.1),
            crate::core::renderer::Pixels::Rgba(_) => unreachable!(),
        };
        let glowing = |s: &str, opacity: u8| {
            let mut t = text(s);
            t.set_glow(0x00FF_00C0, 2, Vec2::new(1.0, 1.0));
            t.set_opacity(opacity);
            t
        };
        let mut t = glowing("Glow 42", 255);
        let full = t.glow_layer().unwrap();
        // the same alpha: the same layer
        t.set_opacity(255);
        assert!(Rc::ptr_eq(&t.glow_layer().unwrap().0, &full.0));
        for opacity in [200, 77, 0, 255] {
            t.set_opacity(opacity);
            let kept = t.glow_layer().map(|g| alpha_of(&g));
            let fresh = glowing("Glow 42", opacity)
                .glow_layer()
                .map(|g| alpha_of(&g));
            assert_eq!(kept, fresh, "opacity {opacity}");
        }
        assert!(t.bato.as_ref().unwrap().glow_coverage.is_some());
        // a new text draws its coverage again
        t.set_text("Other");
        assert!(t.bato.as_ref().unwrap().glow_coverage.is_none());
        let other = glowing("Other", 255).glow_layer().map(|g| alpha_of(&g));
        assert_eq!(t.glow_layer().map(|g| alpha_of(&g)), other);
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

    /// A layout suspended over the description's sequence (its text, then
    /// the theme's size, alignment, line spacing and font) ends in the
    /// size and cache of laying out after every step, laid out once.
    #[test]
    fn suspended_layout_ends_as_the_step_by_step_one() {
        let _lock = crate::core::test_lock::lock();
        let long = "one two three four five six seven eight nine ten\n\neleven twelve";
        let small = Font::get(20, FONT_PATH_REGULAR);
        let steps = |t: &mut TextComponent| {
            t.set_text(long);
            t.set_size(180.0, 0.0);
            t.set_horizontal_alignment(Alignment::Center);
            t.set_line_spacing(1.2);
            t.set_font(Some(small.clone()));
        };
        let mut each = text("");
        each.set_size(300.0, 0.0);
        steps(&mut each);

        let mut once = text("");
        once.set_size(300.0, 0.0);
        once.suspend_layout();
        steps(&mut once);
        assert!(once.text_cache().is_none());
        assert_eq!(once.get_size(), Vec2::new(180.0, 0.0));
        once.resume_layout();

        assert_eq!(once.get_size(), each.get_size());
        assert_eq!(
            once.text_cache().unwrap().metrics.size,
            each.text_cache().unwrap().metrics.size
        );
        // nothing pending: resuming again lays nothing out
        once.resume_layout();
        assert!(once.text_cache().is_some());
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
    fn vertical_scroll_one_liner_is_clipped_not_abbreviated() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let mut t = text("A rather long title that will not fit\nsecond line");
        t.set_size(150.0, f.get_height(1.5) * 1.5);
        t.set_multi_line(MultiLine::Single);
        t.set_auto_scroll(AutoScroll::Vertical);
        // Batocera: the first line, whole (the box clips it)
        assert_eq!(
            t.text_cache().unwrap().metrics.size,
            f.size_text("A rather long title that will not fit", 1.5)
        );
        assert_eq!(t.get_line_spacing(), 1.5);
    }

    #[test]
    fn vertical_scroll_one_liner_scrolls_the_whole_wrapped_length() {
        let _lock = crate::core::test_lock::lock();
        let f = font();
        let long = "Think like Bond, act like Bond, and experience an entirely new Bond adventure";
        let mut t = text(long);
        let line = f.get_height(1.5);
        t.set_size(150.0, line * 1.5);
        t.set_multi_line(MultiLine::Single);
        t.set_auto_scroll(AutoScroll::Vertical);
        t.on_show();
        // one line in the cache, but Batocera's `mTextLength` is the whole
        // text wrapped at the box's width: taller than the box, it scrolls
        assert_eq!(t.text_cache().unwrap().metrics.size.y, line);
        let wrapped = f.size_wrapped_text(long, 150.0, 1.5).y as i32;
        assert!(wrapped > (line * 1.5) as i32);
        // the 6 s delay, then 1 px every 150 ms
        t.update(AUTO_SCROLL_DELAY - AUTO_SCROLL_SPEED);
        assert_eq!(t.marquee_offsets().0, 0);
        t.update(3 * AUTO_SCROLL_SPEED);
        assert_eq!(t.marquee_offsets().0, 3);
        assert_eq!(t.bato.as_ref().unwrap().marquee.text_length, Some(wrapped));
        // a new text measures again
        t.set_text("Short");
        t.update(1);
        assert_eq!(t.marquee_offsets().0, 0);
        assert_eq!(
            t.bato.as_ref().unwrap().marquee.text_length,
            Some(line as i32)
        );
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
                .flat_map(|l| l.to_vec())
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
                .flat_map(|l| l.to_vec())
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

    /// Batocera's properties of a text (storyboards, bindings): the
    /// defaults, then what was set.
    #[test]
    fn batocera_properties_read_back() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut t = TextComponent::default();
        assert_eq!(t.get_property("glowSize"), Some(PropValue::Float(2.0)));
        assert_eq!(
            t.get_property("reflexion"),
            Some(PropValue::Pair(Vec2::ZERO))
        );
        let path = PropValue::Str(FONT_PATH_REGULAR.to_owned());
        assert_eq!(t.get_property("fontPath"), Some(path.clone()));
        t.set_glow(0xFF00_00FF, 4, Vec2::new(1.0, 2.0));
        t.set_reflection(Vec2::new(0.25, 0.5), true);
        assert_eq!(t.get_property("glowSize"), Some(PropValue::Float(4.0)));
        assert_eq!(
            t.get_property("reflexion"),
            Some(PropValue::Pair(Vec2::new(0.25, 0.5)))
        );
        // a font path keeps the font's size, the medium one without a font
        t.set_font(Some(Font::get(20, FONT_PATH_REGULAR)));
        t.set_property("fontPath", &path);
        assert_eq!(t.get_font().unwrap().get_size(), 20);
        assert_eq!(t.get_property("fontPath"), Some(path.clone()));
        t.set_font(None);
        assert_eq!(
            t.get_property("fontPath"),
            Some(PropValue::Str(String::new()))
        );
        t.set_property("fontPath", &path);
        assert_eq!(
            t.get_font().unwrap().get_size(),
            i32::try_from(font_size_medium()).unwrap()
        );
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

    /// A text extra of a `batocera` theme (`body`: its properties).
    fn bato_text(body: &str) -> ComponentRef {
        test_util::screen();
        crate::core::components::register_theme_extras();
        let theme = test_util::theme_batocera(&format!(
            r#"<view name="detailed"><text name="t" extra="true">{body}</text></view>"#
        ));
        ThemeData::make_extras(&theme, "detailed").remove(0)
    }

    fn with_text<R>(c: &ComponentRef, f: impl FnOnce(&mut TextComponent) -> R) -> R {
        let mut c = c.borrow_mut();
        f(c.as_any_mut()
            .downcast_mut::<TextComponent>()
            .expect("text"))
    }

    #[test]
    fn horizontal_marquee_waits_scrolls_and_wraps_around() {
        let mut m = Marquee {
            speed: 100.0,
            ..Marquee::default()
        };
        // text 300 px in a 200 px box: 1 s wait, then 100 px/s
        assert_eq!(
            marquee_horizontal(&mut m, 500, 300.0, 200.0, 1.0),
            Some(500)
        );
        assert_eq!((m.offset, m.offset2), (0, 0));
        assert_eq!(
            marquee_horizontal(&mut m, 1000, 300.0, 200.0, 1.0),
            Some(10)
        );
        assert_eq!(m.offset, 50);
        // past `scrollLength - (limit - returnLength)` = 250, the copy
        // follows `scrollLength + returnLength` = 450 px behind
        marquee_horizontal(&mut m, 2100, 300.0, 200.0, 1.0);
        assert_eq!(m.offset, 260);
        assert_eq!(m.offset2, 260 - 450);
        // the loop lasts 1 s + 4.5 s, then starts over
        marquee_horizontal(&mut m, 2000, 300.0, 200.0, 1.0);
        assert_eq!(m.time, 100);
        assert_eq!(m.offset, 0);
        // a text that fits does not move
        let mut fits = Marquee {
            speed: 100.0,
            ..Marquee::default()
        };
        assert_eq!(marquee_horizontal(&mut fits, 5000, 150.0, 200.0, 1.0), None);
        assert_eq!(fits.offset, 0);
    }

    #[test]
    fn horizontal_marquee_follows_the_text_scroll_speed() {
        let _lock = crate::core::test_lock::lock();
        // NORMAL (the default) is ES's pace
        assert_eq!(marquee_speed_factor().to_bits(), 1.0f32.to_bits());
        settings::set_string(TEXT_SCROLL_SPEED, "slow");
        assert_eq!(marquee_speed_factor(), 0.5);
        settings::set_string(TEXT_SCROLL_SPEED, "fast");
        assert_eq!(marquee_speed_factor(), 2.0);
        settings::set_string(TEXT_SCROLL_SPEED, "normal");
        assert_eq!(marquee_speed_factor(), 1.0);

        // FAST: 200 px/s after the same 1 s wait, the same 150 px gap
        let mut m = Marquee {
            speed: 100.0,
            ..Marquee::default()
        };
        assert_eq!(
            marquee_horizontal(&mut m, 500, 300.0, 200.0, 2.0),
            Some(500)
        );
        assert_eq!(marquee_horizontal(&mut m, 1000, 300.0, 200.0, 2.0), Some(5));
        assert_eq!(m.offset, 100);
        // the copy still follows 300 + 150 px behind
        marquee_horizontal(&mut m, 1050, 300.0, 200.0, 2.0);
        assert_eq!(m.offset, 310);
        assert_eq!(m.offset2, 310 - 450);
        // SLOW: 50 px/s
        let mut m = Marquee {
            speed: 100.0,
            ..Marquee::default()
        };
        marquee_horizontal(&mut m, 2000, 300.0, 200.0, 0.5);
        assert_eq!(m.offset, 50);
    }

    #[test]
    fn vertical_marquee_scrolls_pauses_and_restarts() {
        let mut m = Marquee {
            time: -1000 + 100,
            ..Marquee::default()
        };
        // 1 px every 100 ms after the 1 s delay; 50 px to scroll
        assert_eq!(
            marquee_vertical(&mut m, 500, 150, 100, 100, 1000),
            Some(500)
        );
        assert_eq!(m.offset, 0);
        marquee_vertical(&mut m, 650, 150, 100, 100, 1000);
        assert_eq!(m.offset, 2);
        // the end is held 6 s
        assert_eq!(
            marquee_vertical(&mut m, 4800, 150, 100, 100, 1000),
            Some(1200)
        );
        assert_eq!((m.offset, m.offset2), (50, 4800));
        let mut m = Marquee {
            offset: 50,
            offset2: 5_000,
            ..Marquee::default()
        };
        assert_eq!(
            marquee_vertical(&mut m, 500, 150, 100, 100, 1000),
            Some(500)
        );
        marquee_vertical(&mut m, 600, 150, 100, 100, 1000);
        // then starts over after the delay
        assert_eq!((m.offset, m.offset2, m.time), (0, 0, -900));
        assert_eq!(marquee_vertical(&mut m, 0, 100, 100, 100, 1000), None);
    }

    #[test]
    fn single_line_scroll_keeps_the_whole_line_and_scrolls_it_clipped() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        let long = "A title much longer than its box, scrolling as a marquee";
        let c = bato_text(&format!(
            "<pos>0.1 0.1</pos><size>0.1 0.05</size><text>{long}</text>\
             <singleLineScroll>true</singleLineScroll><autoScrollDelay>0</autoScrollDelay>"
        ));
        c.borrow_mut().on_show();
        let (width, box_w) = with_text(&c, |t| {
            assert_eq!(t.auto_scroll(), AutoScroll::Horizontal);
            let f = t.get_font().unwrap();
            // not abbreviated
            assert_eq!(t.text_cache().unwrap().metrics.size, f.size_text(long, 1.5));
            (t.text_cache().unwrap().metrics.size.x, t.get_size().x)
        });
        assert!(width > box_w);
        // the wait: 1 s from -autoScrollDelay + autoScrollSpeed
        c.borrow_mut().update(800);
        assert_eq!(with_text(&c, |t| t.marquee_offsets()), (0, 0));
        c.borrow_mut().update(1000);
        let (offset, _) = with_text(&c, |t| t.marquee_offsets());
        assert!(offset > 0);
        c.borrow_mut().render(&Transform::IDENTITY);
        let frame = rec.frame();
        let text = frame.iter().find(|cmd| cmd.texture.is_some()).unwrap();
        // clipped to the box, the text moved left by the offset
        assert_eq!(
            text.clip,
            crate::core::renderer::Rect::new(128, 72, 128, 36)
        );
        let x0 = text.verts.iter().map(|v| v.pos.x).fold(f32::MAX, f32::min);
        assert!(x0 < 128.0 - offset as f32 + 8.0, "{x0}");
        // hidden: the marquee rests
        c.borrow_mut().on_hide();
        c.borrow_mut().update(16);
        assert_eq!(with_text(&c, |t| t.marquee_offsets()), (0, 0));
        // a storyboard turns it off: abbreviated again
        with_text(&c, |t| {
            t.set_property("singleLineScroll", &PropValue::Bool(false));
            assert_eq!(t.auto_scroll(), AutoScroll::None);
            assert!(t.text_cache().unwrap().metrics.size.x <= box_w + 1.0);
            t.set_property("autoScroll", &PropValue::Str("vertical".to_owned()));
            assert_eq!(
                t.get_property("autoScroll"),
                Some(PropValue::Str("vertical".to_owned()))
            );
        });
    }

    #[test]
    fn extra_text_color_colors_the_bracketed_segments() {
        let _lock = crate::core::test_lock::lock();
        let c = bato_text(
            "<text>Game (USA)</text><color>112233FF</color><extraTextColor>AABBCC80</extraTextColor>",
        );
        let cols = |c: &ComponentRef| {
            with_text(c, |t| {
                let mut cols: Vec<u32> = t
                    .text_cache()
                    .unwrap()
                    .vertex_lists()
                    .flat_map(|l| {
                        l.as_chunks::<6>()
                            .0
                            .iter()
                            .map(|g| g[0].col)
                            .collect::<Vec<_>>()
                    })
                    .collect();
                cols.dedup();
                cols
            })
        };
        assert_eq!(cols(&c), vec![0x112233FF, 0xAABBCC80]);
        // it fades with the text
        c.borrow_mut().set_opacity(128);
        assert_eq!(cols(&c), vec![0x11223380, 0xAABBCC40]);
        // a RetroPie theme never marks glyphs
        let mut plain = text("Game (USA)");
        plain.set_color(0x112233FF);
        assert!(!plain.text_cache().unwrap().has_extra());
    }

    #[test]
    fn reflexion_is_one_mirrored_gradient_quad() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        let c = bato_text(
            "<pos>0 0</pos><size>0.5 0.1</size><text>Mirror</text><color>FFFFFFFF</color>\
             <verticalAlignment>top</verticalAlignment><reflexion>0.5 0</reflexion>",
        );
        c.borrow_mut().render(&Transform::IDENTITY);
        let frame = rec.frame();
        let mirror = frame.last().unwrap();
        let tex = mirror.texture.as_ref().unwrap();
        assert_eq!(tex.kind(), TextureType::Alpha);
        // below the text, flipped: alpha 0.5 next to the text, 0 far away
        let text = &frame[frame.len() - 2];
        let text_bottom = text.verts.iter().map(|v| v.pos.y).fold(f32::MIN, f32::max);
        let near = mirror.verts.iter().find(|v| v.tex.y == 1.0).unwrap();
        let far = mirror.verts.iter().find(|v| v.tex.y == 0.0).unwrap();
        assert!(near.pos.y <= far.pos.y);
        // mirrored around the bottom of the text's line box
        let line_h = with_text(&c, |t| t.text_cache().unwrap().metrics.size.y);
        assert!(
            (near.pos.y + text_bottom - 2.0 * line_h).abs() <= 1.0,
            "{} {text_bottom} {line_h}",
            near.pos.y
        );
        assert_eq!(near.col & 0xFF, 127);
        // the gradient runs from the top of the line (0) to the glyphs'
        // bottom: the glyphs' top is already partly opaque
        assert!(far.col & 0xFF < 127 / 2, "{:x}", far.col);
        // baked once
        c.borrow_mut().render(&Transform::IDENTITY);
        let again = rec.frame();
        assert!(Rc::ptr_eq(
            tex,
            again.last().unwrap().texture.as_ref().unwrap()
        ));
        assert_eq!(
            with_text(&c, |t| t.get_property("reflexion")),
            Some(PropValue::Pair(Vec2::new(0.5, 0.0)))
        );
    }

    /// A glyph quad (top-left, bottom-left, top-right, bottom-right) of a
    /// 10 x `h` texel area at (0, `y`).
    fn glyph(y: f32, h: f32, col: u32) -> [Vertex; 4] {
        [
            Vertex::new(Vec2::new(0.0, y), Vec2::new(0.0, 0.0), col),
            Vertex::new(Vec2::new(0.0, y + h), Vec2::new(0.0, 1.0), col),
            Vertex::new(Vec2::new(10.0, y), Vec2::new(1.0, 0.0), col),
            Vertex::new(Vec2::new(10.0, y + h), Vec2::new(1.0, 1.0), col),
        ]
    }

    #[test]
    fn vscrolleffect_cuts_glyphs_at_the_bands_and_ramps_their_alpha() {
        let fade = VerticalFade {
            top: 2.0,
            bottom: 12.0,
        };
        // the shader's factor at pixel centers
        assert_eq!(fade.factor(2.5), 0.125);
        assert_eq!(fade.factor(5.5), 0.875);
        assert_eq!(fade.factor(7.0), 1.0);
        assert_eq!(fade.factor(11.5), 0.125);
        assert_eq!(fade.factor(1.0), 0.0);

        // a glyph over the whole box: [2, 6] ramps up, [6, 8] is whole,
        // [8, 12] ramps down; what is outside is dropped
        let mut out = Vec::new();
        fade_quad(glyph(0.0, 20.0, 0x102030FF), fade, &mut out);
        assert_eq!(out.len(), 18);
        let pieces: Vec<(f32, f32, u32, u32, f32, f32)> = out
            .as_chunks::<6>()
            .0
            .iter()
            .map(|g| {
                // the glyph layout: first and last vertex repeated
                assert!(g[0] == g[1] && g[4] == g[5]);
                (
                    g[1].pos.y,
                    g[2].pos.y,
                    g[1].col & 0xFF,
                    g[2].col & 0xFF,
                    g[1].tex.y,
                    g[2].tex.y,
                )
            })
            .collect();
        assert_eq!(
            pieces,
            vec![
                (2.0, 6.0, 0, 255, 0.1, 0.3),
                (6.0, 8.0, 255, 255, 0.3, 0.4),
                (8.0, 12.0, 255, 0, 0.4, 0.6),
            ]
        );
        assert!(out.iter().all(|v| v.col >> 8 == 0x102030));

        // inside the bands' edges: kept whole; outside the box: dropped
        out.clear();
        fade_quad(glyph(6.0, 2.0, 0x102030FF), fade, &mut out);
        assert_eq!(out.len(), 6);
        assert_eq!(out[1].col, 0x102030FF);
        out.clear();
        fade_quad(glyph(12.0, 5.0, 0x102030FF), fade, &mut out);
        fade_quad(glyph(-6.0, 8.0, 0x102030FF), fade, &mut out);
        assert!(out.is_empty());

        // a text cache's glyphs and a glow quad are faded, anything else
        // is drawn as recorded
        let g = glyph(0.0, 4.0, 0xFFFFFF80);
        let strip = [g[0], g[0], g[1], g[2], g[3], g[3]];
        out.clear();
        assert!(fade_vertices(&strip, fade, &mut out));
        assert_eq!(out.len(), 6);
        assert_eq!(out[1].pos.y, 2.0);
        assert_eq!(out[2].col & 0xFF, 64); // half of 0x80 at y = 4
        out.clear();
        assert!(fade_vertices(&g, fade, &mut out));
        assert!(!fade_vertices(&g[..3], fade, &mut out));
        assert!(!fade_vertices(
            &[g[0], g[1], g[1], g[2], g[3], g[3]],
            fade,
            &mut out
        ));
    }

    #[test]
    fn vertical_marquee_fades_its_top_and_bottom_4_px() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        let long = "A long description wrapping over many lines. ".repeat(12);
        let c = bato_text(&format!(
            "<pos>0.1 0.1</pos><size>0.2 0.1</size><text>{long}</text><color>FFFFFFFF</color>\
             <verticalAlignment>top</verticalAlignment><autoScroll>vertical</autoScroll>"
        ));
        c.borrow_mut().on_show();
        c.borrow_mut().render(&Transform::IDENTITY);
        let frame = rec.frame();
        let glyphs: Vec<&Vertex> = frame
            .iter()
            .filter(|cmd| cmd.texture.is_some())
            .flat_map(|cmd| {
                assert_eq!(cmd.clip, crate::core::renderer::Rect::new(128, 72, 256, 72));
                cmd.verts.iter()
            })
            .collect();
        assert!(!glyphs.is_empty());
        // nothing outside the box; the edges at alpha 0, ramping up to the
        // text's alpha 4 px inside
        assert!(glyphs.iter().all(|v| (72.0..=144.0).contains(&v.pos.y)));
        for v in &glyphs {
            let expected = if v.pos.y <= 76.0 {
                ((v.pos.y - 72.0) / 4.0 * 255.0).round() as u32
            } else if v.pos.y >= 140.0 {
                ((144.0 - v.pos.y) / 4.0 * 255.0).round() as u32
            } else {
                255
            };
            assert!(
                (v.col & 0xFF).abs_diff(expected) <= 1,
                "{} {:x}",
                v.pos.y,
                v.col
            );
        }
        assert!(glyphs.iter().any(|v| v.col & 0xFF == 0));
        // the buffers are kept for the next frames
        assert!(with_text(&c, |t| t.bato.as_ref().unwrap().fade.is_some()));

        // a horizontal marquee is not faded
        let c = bato_text(&format!(
            "<pos>0.1 0.1</pos><size>0.2 0.1</size><text>{long}</text><color>FFFFFFFF</color>\
             <autoScroll>horizontal</autoScroll>"
        ));
        c.borrow_mut().on_show();
        c.borrow_mut().render(&Transform::IDENTITY);
        let frame = rec.frame();
        assert!(
            frame
                .iter()
                .filter(|cmd| cmd.texture.is_some())
                .flat_map(|cmd| cmd.verts.iter())
                .all(|v| v.col == 0xFFFFFFFF)
        );
    }
}
