//! A menu row label with a description line under it (Batocera's
//! `MultiLineMenuEntry`, features A4 and P9).
//!
//! The label is drawn in the menu text font on one line (cut with "..."),
//! the description below it in the small font, in the text color at 75 %
//! opacity. The description is either:
//!
//! * single-line: cut with "..." while the row is not selected; while it
//!   is, a description wider than the row scrolls horizontally (a marquee
//!   that waits 1 s, scrolls the whole text, then wraps around);
//! * multi-line: wrapped to the row width (the row grows), used for
//!   entries summarizing the values of a submenu.
//!
//! Layout (Batocera's 1x2 grid): the label's cell is 90 % of a label line
//! high, the description's 110 % of its own height, and the entry is a
//! label line plus the description high.
//!
//! Cost: two text caches; the marquee's own cache is built only while a
//! too-wide description is selected, and dropped when it is not.

use std::rc::Rc;

use super::menu_theme::{apply_color_opacity, menu_theme};
use super::text_component::TextComponent;
use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::math::{self, Transform, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING, Font};

/// `SUBSTRING_OPACITY`.
const SUBSTRING_OPACITY: u8 = 192;

/// The first line of `text` (single-line texts stop at the first newline).
fn first_line(text: &str) -> &str {
    text.split('\n').next().unwrap_or("")
}

/// `TextComponent`'s horizontal marquee state (`mMarqueeTime`,
/// `mMarqueeOffset`, `mMarqueeOffset2`) and the full-length line it
/// scrolls.
struct Marquee {
    text: TextComponent,
    time: i32,
    offset: i32,
    offset2: i32,
}

/// `class MultiLineMenuEntry : public ComponentGrid`.
pub struct MultiLineMenuEntry {
    base: GuiComponentBase,

    multi_line: bool,
    size_changing: bool,

    text: TextComponent,
    substring: TextComponent,
    /// The description as given (`substring` shows its first line when
    /// single-line).
    substring_text_full: String,
    substring_font: Rc<Font>,
    substring_color: u32,

    /// The grid's row heights (label, description).
    row_heights: [f32; 2],

    /// Whether the row is selected (`onFocusGained`): a single-line
    /// description scrolls.
    focused: bool,
    marquee: Option<Marquee>,
}

impl MultiLineMenuEntry {
    /// `MultiLineMenuEntry(window, text, substring, multiLine = false)`.
    pub fn new(text: &str, substring: &str, multi_line: bool) -> Self {
        let theme = menu_theme();
        let text_font = theme.text_font();
        let substring_font = theme.text_small_font();
        let substring_color = apply_color_opacity(theme.text_color, SUBSTRING_OPACITY);

        let mut text_cmp = TextComponent::with_text(
            first_line(text),
            text_font.clone(),
            theme.text_color,
            Alignment::start(),
        );
        text_cmp.set_vertical_alignment(Alignment::Top);

        let mut substring_cmp = TextComponent::with_text(
            if multi_line {
                substring
            } else {
                first_line(substring)
            },
            substring_font.clone(),
            substring_color,
            Alignment::start(),
        );
        substring_cmp.set_vertical_alignment(Alignment::Top);

        let mut entry = Self {
            base: GuiComponentBase::new(),
            multi_line,
            size_changing: false,
            text: text_cmp,
            substring: substring_cmp,
            substring_text_full: substring.to_owned(),
            substring_font,
            substring_color,
            row_heights: [0.0; 2],
            focused: false,
            marquee: None,
        };

        // a single line of the label font (Batocera's SINGLELINE height)
        let th = text_font.get_height(DEFAULT_LINE_SPACING);
        let sh = entry.substring_height(0.0);
        entry.set_rows(th, sh);
        let h = entry.total_height(th, sh);
        entry.set_size(0.0, h);
        entry
    }

    /// The description's height for a width `w` (0 = not laid out yet).
    fn substring_height(&self, w: f32) -> f32 {
        let text = self.substring.text();
        if text.is_empty() {
            return 0.0;
        }
        if !self.multi_line {
            return self.substring_font.get_height(DEFAULT_LINE_SPACING);
        }
        if w > 0.0 {
            self.substring_font
                .size_wrapped_text(text, w, DEFAULT_LINE_SPACING)
                .y
        } else {
            self.substring_font.size_text(text, DEFAULT_LINE_SPACING).y
        }
    }

    /// `setRowHeight` / `setRowHeightPerc` of the constructor and of
    /// `onSizeChanged`.
    fn set_rows(&mut self, th: f32, sh: f32) {
        if self.substring.text().is_empty() {
            self.row_heights = [th, 0.0];
        } else {
            self.row_heights = [th * 0.9, sh * 1.1];
        }
    }

    fn total_height(&self, th: f32, sh: f32) -> f32 {
        if self.substring.text().is_empty() {
            th
        } else {
            th + sh
        }
    }

    /// `ComponentGrid::onSizeChanged`: each text fills its cell.
    fn layout_cells(&mut self) {
        let w = self.base.size().x;
        let [h0, h1] = self.row_heights;
        self.text.set_position(0.0, 0.0, 0.0);
        self.text.set_size(w, h0);
        self.substring.set_position(0.0, h0, 0.0);
        if self.multi_line {
            // Batocera's TextComponent wraps at its width in whole pixels
            // (`int sx` of `buildTextCache`): a word ending less than a
            // pixel inside the fractional width (the row's width less its
            // option list's) goes to the next line, as on Batocera, rather
            // than touching the value next to it
            self.substring.set_size(w.trunc(), h1);
        } else {
            // one line, cut with "..." (the cell is 10 % taller than the
            // line, which would let the text wrap)
            self.substring
                .set_size(w, self.substring_font.get_height(DEFAULT_LINE_SPACING));
        }
        self.marquee = None;
    }

    /// `setColor`.
    pub fn set_color(&mut self, color: u32) {
        self.text.set_color(color);
        self.substring_color = apply_color_opacity(color, SUBSTRING_OPACITY);
        self.substring.set_color(self.substring_color);
        if let Some(m) = &mut self.marquee {
            m.text.set_color(self.substring_color);
        }
    }

    /// The label.
    #[cfg(test)]
    pub fn get_text(&self) -> &str {
        self.text.text()
    }

    /// `getDescription`.
    pub fn get_description(&self) -> &str {
        &self.substring_text_full
    }

    /// `setDescription`.
    pub fn set_description(&mut self, description: &str) {
        self.substring_text_full = description.to_owned();
        self.substring.set_text(if self.multi_line {
            description
        } else {
            first_line(description)
        });
        self.on_size_changed();
    }

    /// `mMultiLine`.
    #[cfg(test)]
    pub fn is_multi_line(&self) -> bool {
        self.multi_line
    }

    /// The label and description components.
    #[cfg(test)]
    pub fn texts(&self) -> (&TextComponent, &TextComponent) {
        (&self.text, &self.substring)
    }

    /// Whether the description is scrolling, and its offsets.
    #[cfg(test)]
    pub fn marquee_offsets(&self) -> Option<(i32, i32)> {
        self.marquee.as_ref().map(|m| (m.offset, m.offset2))
    }

    /// `TextComponent::update` with `AutoScrollType::HORIZONTAL`, for the
    /// description of the selected row.
    fn update_marquee(&mut self, delta_time: i32) {
        let limit = self.base.size().x;
        let line = first_line(self.substring.text());
        if limit <= 0.0 || line.is_empty() {
            self.marquee = None;
            return;
        }

        // if we're not scrolling and this object's text goes outside our size, marquee it!
        let marquee = match &mut self.marquee {
            Some(m) => m,
            None => {
                let text_length = self.substring_font.size_text(line, DEFAULT_LINE_SPACING).x;
                if text_length <= limit {
                    return;
                }
                let mut text = TextComponent::with_text(
                    line,
                    self.substring_font.clone(),
                    self.substring_color,
                    Alignment::start(),
                );
                text.set_vertical_alignment(Alignment::Top);
                self.marquee.insert(Marquee {
                    text,
                    time: 0,
                    offset: 0,
                    offset2: 0,
                })
            }
        };

        // always reset the marquee offsets
        marquee.offset = 0;
        marquee.offset2 = 0;

        let text_length = marquee.text.get_size().x;

        // loop
        // pixels per second ( based on nes-mini font at 1920x1080 to produce a speed of 200 )
        let base_speed = self
            .substring_font
            .size_text("ABCDEFGHIJKLMNOPQRSTUVWXYZ", DEFAULT_LINE_SPACING)
            .x
            * 0.247;
        // Degauss's text scroll speed: the pixels per second scaled
        // (exactly the same at NORMAL), the gap between the copies kept
        let speed = base_speed * super::text_component::marquee_speed_factor();
        let delay = 1000.0;
        let scroll_length = text_length;
        let return_length = base_speed * 1.5;
        let scroll_time = (scroll_length * 1000.0) / speed;
        let return_time = (return_length * 1000.0) / speed;
        let max_time = (delay + scroll_time + return_time) as i32;

        marquee.time += delta_time;
        while marquee.time > max_time {
            marquee.time -= max_time;
        }

        marquee.offset = math::scroll::r#loop(
            delay,
            scroll_time + return_time,
            marquee.time as f32,
            scroll_length + return_length,
        ) as i32;

        if marquee.offset as f32 > scroll_length - (limit - return_length) {
            marquee.offset2 = (marquee.offset as f32 - (scroll_length + return_length)) as i32;
            if marquee.offset2 == 0 {
                marquee.offset = 0;
            }
        }
    }
}

impl GuiComponent for MultiLineMenuEntry {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// Batocera's `setColor` (only when it changes).
    fn set_menu_color(&mut self, color: u32) {
        if self.text.get_color() != color {
            self.set_color(color);
        }
    }

    fn on_size_changed(&mut self) {
        self.layout_cells();

        let w = self.base.size().x;
        if self.multi_line && w > 0.0 && !self.size_changing {
            self.size_changing = true;

            let th = self
                .text
                .get_font()
                .map_or(0.0, |f| f.get_height(DEFAULT_LINE_SPACING));
            let sh = self.substring_height(w);
            self.set_rows(th, sh);
            let h = self.total_height(th, sh);
            self.set_size(w, h);

            self.size_changing = false;
        }
    }

    fn on_focus_gained(&mut self) {
        // mSubstring->setAutoScroll(HORIZONTAL)
        self.focused = !self.multi_line;
    }

    fn on_focus_lost(&mut self) {
        // mSubstring->setAutoScroll(NONE)
        self.focused = false;
        self.marquee = None;
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        if self.focused {
            self.update_marquee(delta_time);
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();

        self.text.render(&trans);

        let Some(marquee) = &mut self.marquee else {
            self.substring.render(&trans);
            return;
        };

        // clip the scrolling line to the description's cell
        let size = self.base.size();
        let [h0, h1] = self.row_heights;
        let top_left = trans * Vec3::new(0.0, h0, 0.0);
        let dim = trans * Vec3::new(size.x, h0 + h1, 0.0) - top_left;
        renderer::push_clip_rect(
            Vec2i::new(top_left.x as i32, top_left.y as i32),
            Vec2i::new(
                (math::round(dim.x) as i32).max(1),
                (math::round(dim.y) as i32).max(1),
            ),
        );

        marquee.text.set_position(-(marquee.offset as f32), h0, 0.0);
        marquee.text.render(&trans);

        // render currently selected item text again if
        // marquee is scrolled far enough for it to repeat
        if marquee.offset2 != 0 {
            marquee
                .text
                .set_position(-(marquee.offset2 as f32), h0, 0.0);
            marquee.text.render(&trans);
        }

        renderer::pop_clip_rect();
    }

    fn get_value(&self) -> String {
        self.text.text().to_owned()
    }

    /// Batocera bug fixed: Batocera's screen reader skips a row's label
    /// when the row has a description (its entry is not a text).
    fn speech_text(&self) -> Option<String> {
        Some(self.text.text().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::math::Vec2;
    use crate::core::resources::font::{font_size_medium, font_size_small};

    fn fonts() -> (Rc<Font>, Rc<Font>) {
        (
            Font::get(font_size_medium() as i32, Font::get_default_path()),
            Font::get(font_size_small() as i32, Font::get_default_path()),
        )
    }

    #[test]
    fn label_only_is_one_label_line_high() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let (medium, _) = fonts();
        let mut e = MultiLineMenuEntry::new("VOLUME", "", false);
        let th = medium.get_height(1.5);
        assert_eq!(e.get_size(), Vec2::new(0.0, th));
        e.set_size(500.0, th);
        assert_eq!(e.texts().0.get_size(), Vec2::new(500.0, th));
        assert_eq!(e.get_text(), "VOLUME");
    }

    #[test]
    fn label_and_single_line_description() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let (medium, small) = fonts();
        let th = medium.get_height(1.5);
        let sh = small.get_height(1.5);
        let mut e = MultiLineMenuEntry::new("LABEL", "first line\nsecond line", false);
        assert_eq!(e.get_size().y, th + sh);
        assert_eq!(e.get_description(), "first line\nsecond line");
        e.set_size(400.0, th + sh);
        let (text, sub) = e.texts();
        assert_eq!(text.get_size(), Vec2::new(400.0, th * 0.9));
        assert_eq!(sub.get_position(), Vec3::new(0.0, th * 0.9, 0.0));
        // one line, the first
        assert_eq!(sub.text(), "first line");
        assert_eq!(sub.get_size(), Vec2::new(400.0, sh));
        // 75 % of the text color
        e.set_color(0x777777FF);
        assert_eq!(e.texts().1.get_value(), "first line");
    }

    #[test]
    fn multi_line_description_grows_with_the_width() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let (medium, small) = fonts();
        let th = medium.get_height(1.5);
        let desc =
            "a long description that has to be wrapped on several lines when the row is narrow";
        let mut e = MultiLineMenuEntry::new("LABEL", desc, true);
        assert!(e.is_multi_line());
        e.set_size(200.0, 0.0);
        let sh = small.size_wrapped_text(desc, 200.0, 1.5).y;
        assert!(sh > small.get_height(1.5));
        assert_eq!(e.get_size(), Vec2::new(200.0, th + sh));
        let (_, sub) = e.texts();
        assert_eq!(sub.get_size(), Vec2::new(200.0, sh * 1.1));

        // a new description: laid out again
        e.set_description("short");
        assert_eq!(e.get_size(), Vec2::new(200.0, th + small.get_height(1.5)));
        // no description: a label line
        e.set_description("");
        assert_eq!(e.get_size(), Vec2::new(200.0, th));
    }

    /// Batocera wraps a description at its width in whole pixels: a word
    /// ending in the last fraction of a pixel goes to the next line (the
    /// keyboard variant's description next to "‹ AUCUN ›" on a cabinet:
    /// "pour" touched the arrow).
    #[test]
    fn multi_line_description_wraps_at_whole_pixels() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let (_, small) = fonts();
        let desc = "aaa bbb ccc";
        let w = small.size_text("aaa bbb", 1.5).x;
        assert_eq!(w, w.trunc());
        let mut e = MultiLineMenuEntry::new("LABEL", desc, true);
        e.set_size(w + 0.5, 0.0);
        let (_, sub) = e.texts();
        assert_eq!(sub.get_size().x, w);
        // "bbb" ends exactly at the whole-pixel width: it goes down
        let cache = sub.text_cache().unwrap();
        assert_eq!(
            cache.metrics.size,
            small.size_text(&small.wrap_text(desc, w), 1.5)
        );
        assert_eq!(small.wrap_text(desc, w), "aaa \nbbb ccc");
        assert_eq!(small.wrap_text(desc, w + 0.5), "aaa bbb \nccc");
    }

    #[test]
    fn selected_long_description_scrolls() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        test_util::screen();
        let (_, small) = fonts();
        let desc = "a description much wider than the row it is drawn in, so it scrolls";
        let mut e = MultiLineMenuEntry::new("LABEL", desc, false);
        let h = e.get_size().y;
        e.set_size(100.0, h);

        // not selected: no marquee
        e.update(500);
        assert_eq!(e.marquee_offsets(), None);

        e.on_focus_gained();
        e.update(500);
        // waits 1 s first
        assert_eq!(e.marquee_offsets(), Some((0, 0)));
        e.update(1000);
        let speed = small.size_text("ABCDEFGHIJKLMNOPQRSTUVWXYZ", 1.5).x * 0.247;
        let (offset, _) = e.marquee_offsets().unwrap();
        assert_eq!(offset, (speed * 0.5) as i32);

        // drawn clipped to the description's cell
        e.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        let last = cmds.last().unwrap();
        assert_eq!(last.clip.w, 100);

        e.on_focus_lost();
        assert_eq!(e.marquee_offsets(), None);

        // a short description never scrolls
        let mut e = MultiLineMenuEntry::new("LABEL", "short", false);
        let h = e.get_size().y;
        e.set_size(400.0, h);
        e.on_focus_gained();
        e.update(5000);
        assert_eq!(e.marquee_offsets(), None);

        // multi-line descriptions never scroll
        let mut e = MultiLineMenuEntry::new("LABEL", desc, true);
        e.set_size(100.0, 0.0);
        e.on_focus_gained();
        e.update(5000);
        assert_eq!(e.marquee_offsets(), None);
    }
}
