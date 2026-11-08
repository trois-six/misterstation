//! A scrollbar for menus (Batocera's `ScrollbarComponent`, feature P10).
//!
//! A thin bar drawn along the right (or left, or outside) edge of a list,
//! showing which part of the content is visible. It appears whenever the
//! list scrolls or its cursor moves, stays visible for 1.5 s, then fades
//! out in 0.35 s.
//!
//! It is only built when the menu theme gives it a color (Batocera's
//! default: no scrollbar), see [`ScrollbarComponent::from_menu_theme`]: a
//! list without one owns no scrollbar at all.

use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::math::{Transform, Vec2, Vec3};
use crate::core::renderer;

use super::menu_theme::MenuTheme;
use crate::core::theme_data::ThemeElement;

/// `VISIBLE_TIME`, in milliseconds.
const VISIBLE_TIME: i32 = 1500;
/// `FADEOUT_TIME`, in milliseconds.
const FADEOUT_TIME: i32 = 350;

/// `SB_ALIGN_REVERSED`: left (or top) instead of right (or bottom).
pub const SB_ALIGN_REVERSED: i32 = 1;
/// `SB_ALIGN_OUTER`: outside the container instead of inside.
pub const SB_ALIGN_OUTER: i32 = 2;

/// `class ScrollbarComponent`.
pub struct ScrollbarComponent {
    base: GuiComponentBase,

    min: f32,
    max: f32,
    page: f32,
    position: f32,

    corner_size: f32,
    scroll_size: f32,

    visible_time: i32,
    fade_out_time: i32,

    color: u32,

    alignment: i32,

    vertical: bool,
    enabled: bool,
}

impl Default for ScrollbarComponent {
    fn default() -> Self {
        Self::new()
    }
}

/// The alignment flags of a `scrollbarAlignment` string.
fn parse_alignment(s: &str) -> i32 {
    let mut alignment = 0;
    if s.contains("left") || s.contains("top") || s.contains("reversed") {
        alignment = SB_ALIGN_REVERSED;
    }
    if s.contains("outer") {
        alignment |= SB_ALIGN_OUTER;
    }
    alignment
}

impl ScrollbarComponent {
    /// `ScrollbarComponent(window)`: disabled until given a color.
    pub fn new() -> Self {
        Self {
            base: GuiComponentBase::new(),
            min: 0.0,
            max: 0.0,
            page: 1.0,
            position: 0.0,
            corner_size: 0.01,
            scroll_size: 0.008,
            visible_time: 0,
            fade_out_time: 0,
            color: 0,
            alignment: 0,
            vertical: true,
            enabled: false,
        }
    }

    /// `loadFromMenuTheme`: the menu theme's scrollbar, `None` when the
    /// theme has none (`scrollbarColor` 0).
    pub fn from_menu_theme(theme: &MenuTheme) -> Option<Self> {
        let sb = &theme.scrollbar;
        if sb.color == 0 {
            return None;
        }

        let mut bar = Self::new();
        if sb.color == 1 {
            // Auto
            bar.set_color((theme.text_color & 0xFFFFFF00) | 0x00000050);
        } else {
            bar.set_color(sb.color);
        }

        bar.scroll_size = sb.size;
        bar.corner_size = sb.corner;
        bar.alignment = parse_alignment(&sb.alignment);

        bar.enabled = true;
        bar.base.visible = true;
        Some(bar)
    }

    /// `fromTheme(theme, view, element, containerType)`, given the
    /// container's element: `scrollbarColor` enables the bar (Batocera
    /// quirk kept: an element without it leaves an enabled bar enabled,
    /// with its color), `scrollbarSize`, `scrollbarCorner` and
    /// `scrollbarAlignment` (reset to the default without it).
    pub fn apply_theme_element(&mut self, elem: &ThemeElement) {
        if elem.has("scrollbarColor") {
            self.enabled = true;
            self.base.visible = true;
            self.set_color(elem.get_uint("scrollbarColor"));
        }
        if elem.has("scrollbarSize") {
            self.set_scroll_size(elem.get_float("scrollbarSize"));
        }
        if elem.has("scrollbarCorner") {
            self.set_corner_size(elem.get_float("scrollbarCorner"));
        }
        self.alignment = if elem.has("scrollbarAlignment") {
            parse_alignment(elem.get_string("scrollbarAlignment"))
        } else {
            0
        };
    }

    /// The milliseconds until the bar's look changes by itself (the fade
    /// starting, or its next step), `None` once it is hidden: what the
    /// main loop must be woken for (`power_saver::wake_in`).
    pub fn next_change_in(&self) -> Option<i32> {
        if !self.enabled || !self.base.visible {
            None
        } else if self.visible_time > 0 {
            Some(self.visible_time)
        } else if self.fade_out_time > 0 {
            // the fade's next frame
            Some(1)
        } else {
            None
        }
    }

    /// `isEnabled`.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// `setColor`.
    pub fn set_color(&mut self, color: u32) {
        self.color = color;
    }

    /// `setCornerSize`.
    pub fn set_corner_size(&mut self, corner: f32) {
        self.corner_size = corner;
    }

    /// `setScrollSize`.
    pub fn set_scroll_size(&mut self, size: f32) {
        self.scroll_size = size;
    }

    /// `setRange`.
    pub fn set_range(&mut self, min: f32, max: f32, page_size: f32) {
        self.min = min;
        self.max = max;
        self.page = page_size;
    }

    /// `setContainerBounds(position, size, vertical = true)`.
    pub fn set_container_bounds(&mut self, position: Vec3, size: Vec2, vertical: bool) {
        self.vertical = vertical;

        if self.vertical {
            let width = (renderer::get_screen_width() as f32 * self.scroll_size) as i32 as f32;

            if self.alignment & SB_ALIGN_REVERSED == SB_ALIGN_REVERSED {
                if self.alignment & SB_ALIGN_OUTER == SB_ALIGN_OUTER {
                    self.set_position(position.x - width - 2.0, position.y, 0.0);
                } else {
                    self.set_position(position.x, position.y, 0.0);
                }
            } else if self.alignment & SB_ALIGN_OUTER == SB_ALIGN_OUTER {
                self.set_position(position.x + size.x + 2.0, position.y, 0.0);
            } else {
                self.set_position(position.x + size.x - width, position.y, 0.0);
            }

            self.set_size(width, size.y);
        } else {
            let height = (renderer::get_screen_height() as f32 * self.scroll_size) as i32 as f32;

            self.set_position(position.x, position.y + size.y - height, 0.0);
            self.set_size(size.x, height);
        }
    }

    /// `onCursorChanged`: shows the bar again.
    pub fn on_cursor_changed(&mut self) {
        if !self.enabled {
            return;
        }

        self.base.visible = true;
        self.visible_time = VISIBLE_TIME;
        self.fade_out_time = 0;
    }

    /// `setScrollPosition`.
    pub fn set_scroll_position(&mut self, position: f32) {
        if self.position == position {
            return;
        }

        self.position = position;
        self.on_cursor_changed();
    }

    /// The color drawn this frame (the fade-out scales its alpha).
    fn current_color(&self) -> u32 {
        let opacity = if self.fade_out_time == 0 {
            1.0
        } else {
            self.fade_out_time as f32 / FADEOUT_TIME as f32
        };
        (self.color & 0xFFFFFF00) | ((((self.color & 0xFF) as f32) * opacity) as u8 as u32)
    }
}

impl GuiComponent for ScrollbarComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn update(&mut self, delta_time: i32) {
        // GuiComponent::update
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);

        if !self.enabled {
            return;
        }

        if self.fade_out_time > 0 {
            self.fade_out_time -= delta_time;
            if self.fade_out_time <= 0 {
                self.base.visible = false;
                self.fade_out_time = 0;
            }
        }

        if self.visible_time > 0 {
            self.visible_time -= delta_time;

            if self.visible_time <= 0 {
                self.fade_out_time = FADEOUT_TIME;
                self.visible_time = 0;
            }
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.enabled || !self.base.visible || self.min == self.max || self.color == 0 {
            return;
        }

        if self.page >= self.max {
            return;
        }

        let trans = *parent_trans * self.get_transform();
        renderer::set_matrix(&trans);

        let size = self.base.size();
        let min_height = if self.vertical {
            (renderer::get_screen_width() as f32 * 0.01) as i32
        } else {
            (renderer::get_screen_height() as f32 * 0.01) as i32
        };

        let reference = if self.vertical { size.y } else { size.x } as i32;
        let mut thumb_height = ((reference as f32 * self.page) / (self.max + 1.0)) as i32;
        if thumb_height < min_height {
            thumb_height = min_height;
        }

        let mut top = 0.0;
        if (self.max - self.page) + 1.0 > 0.0 {
            top = ((reference - thumb_height) as f32 * self.position)
                / ((self.max - self.page) + 1.0);
        }

        let bottom = (reference as f32).min(top + thumb_height as f32) as i32 as f32;

        let color = self.current_color();

        // Batocera rounds the corners (radius = corner * bar thickness, a
        // fraction of a pixel with its defaults): the bar is drawn square.
        if self.vertical {
            renderer::draw_rect(0.0, top, size.x, bottom - top, color, color);
        } else {
            renderer::draw_rect(top, 0.0, bottom - top, size.y, color, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::{self, Recorder};

    fn themed(color: u32, alignment: &str) -> Option<ScrollbarComponent> {
        let mut theme = MenuTheme::default();
        theme.scrollbar.color = color;
        theme.scrollbar.alignment = alignment.to_owned();
        ScrollbarComponent::from_menu_theme(&theme)
    }

    #[test]
    fn built_only_when_the_theme_has_a_color() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        assert!(themed(0, "innerright").is_none());
        let auto = themed(1, "innerright").unwrap();
        assert!(auto.is_enabled());
        assert_eq!(auto.color, 0x77777750);
        assert_eq!(themed(0xFF0000FF, "").unwrap().color, 0xFF0000FF);
    }

    #[test]
    fn theme_elements_enable_and_style_the_bar() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let theme = test_util::theme_batocera(
            r#"<view name="basic">
                <textlist name="a"><scrollbarColor>96969620</scrollbarColor>
                  <scrollbarSize>0.0065</scrollbarSize><scrollbarCorner>0.49</scrollbarCorner>
                  <scrollbarAlignment>outerright</scrollbarAlignment></textlist>
                <textlist name="b"><scrollbarSize>0.01</scrollbarSize></textlist>
            </view>"#,
        );
        let elem = |n: &str| theme.get_element("basic", n, "textlist").unwrap().clone();
        let mut bar = ScrollbarComponent::new();
        assert!(!bar.is_enabled());
        bar.apply_theme_element(&elem("b"));
        assert!(!bar.is_enabled());
        bar.apply_theme_element(&elem("a"));
        assert!(bar.is_enabled());
        assert_eq!(
            (bar.color, bar.scroll_size, bar.corner_size, bar.alignment),
            (0x96969620, 0.0065, 0.49, SB_ALIGN_OUTER)
        );
        // Batocera quirk: still enabled without a color, the alignment reset
        bar.apply_theme_element(&elem("b"));
        assert!(bar.is_enabled());
        assert_eq!(
            (bar.color, bar.scroll_size, bar.alignment),
            (0x96969620, 0.01, 0)
        );
        // shown on a move, then woken until it is hidden
        bar.on_cursor_changed();
        assert_eq!(bar.next_change_in(), Some(VISIBLE_TIME));
        bar.update(VISIBLE_TIME);
        assert_eq!(bar.next_change_in(), Some(1));
        bar.update(FADEOUT_TIME);
        assert_eq!(bar.next_change_in(), None);
    }

    #[test]
    fn container_bounds_follow_the_alignment() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let pos = Vec3::new(100.0, 50.0, 0.0);
        let size = Vec2::new(400.0, 300.0);
        // 1280 * 0.0025 = 3.2 -> 3 px
        let mut bar = themed(1, "innerright").unwrap();
        bar.set_container_bounds(pos, size, true);
        assert_eq!(bar.get_position(), Vec3::new(497.0, 50.0, 0.0));
        assert_eq!(bar.get_size(), Vec2::new(3.0, 300.0));

        let mut bar = themed(1, "outerright").unwrap();
        bar.set_container_bounds(pos, size, true);
        assert_eq!(bar.get_position().x, 502.0);
        let mut bar = themed(1, "innerleft").unwrap();
        bar.set_container_bounds(pos, size, true);
        assert_eq!(bar.get_position().x, 100.0);
        let mut bar = themed(1, "outerleft").unwrap();
        bar.set_container_bounds(pos, size, true);
        assert_eq!(bar.get_position().x, 95.0);

        // horizontal: along the bottom edge, 720 * 0.0025 = 1.8 -> 1 px
        bar.set_container_bounds(pos, size, false);
        assert_eq!(bar.get_position(), Vec3::new(100.0, 349.0, 0.0));
        assert_eq!(bar.get_size(), Vec2::new(400.0, 1.0));
    }

    #[test]
    fn shows_on_move_then_fades_out() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut bar = themed(0x000000FF, "").unwrap();
        bar.set_scroll_position(10.0);
        assert_eq!(bar.visible_time, VISIBLE_TIME);
        bar.update(1000);
        assert!(bar.is_visible());
        assert_eq!(bar.current_color(), 0x000000FF);
        bar.update(500);
        assert_eq!(bar.fade_out_time, FADEOUT_TIME);
        bar.update(175);
        assert_eq!(bar.current_color(), 0x0000007F);
        bar.update(175);
        assert!(!bar.is_visible());
        // the same position does not show it again
        bar.set_scroll_position(10.0);
        assert!(!bar.is_visible());
        bar.set_scroll_position(20.0);
        assert!(bar.is_visible());
    }

    #[test]
    fn thumb_size_and_position() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        test_util::screen();
        let mut bar = themed(0x000000FF, "").unwrap();
        bar.set_container_bounds(Vec3::ZERO, Vec2::new(400.0, 300.0), true);
        // content 900 px, page 300 px: thumb = 300 * 300 / 901 = 99
        bar.set_range(0.0, 900.0, 300.0);
        bar.set_scroll_position(0.0);
        bar.on_cursor_changed();
        bar.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].verts[0].pos, Vec2::new(397.0, 0.0));
        assert_eq!(cmds[0].verts[3].pos, Vec2::new(400.0, 99.0));

        // at the end: top = (300 - 99) * 600 / 601
        bar.set_scroll_position(600.0);
        bar.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        let top = (201.0f32 * 600.0 / 601.0).round();
        assert_eq!(cmds[0].verts[0].pos.y, top);

        // a page as big as the content: nothing drawn
        bar.set_range(0.0, 300.0, 300.0);
        bar.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());
    }
}
