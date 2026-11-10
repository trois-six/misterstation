//! Port of `es-core/src/components/ScrollableContainer.{h,cpp}`.
//!
//! A clipped container whose children (added by the owner with
//! `base_mut().add_child(...)`, ES's `addChild`) can be scrolled, and
//! optionally auto-scroll down and back to the top.

use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer;

const AUTO_SCROLL_RESET_DELAY: i32 = 3000; // ms to reset to top after we reach the bottom
const AUTO_SCROLL_DELAY: i32 = 1000; // ms to wait before we start to scroll
const AUTO_SCROLL_SPEED: i32 = 50; // ms between scrolls

/// `class ScrollableContainer`.
pub struct ScrollableContainer {
    base: GuiComponentBase,

    scroll_pos: Vec2,
    scroll_dir: Vec2,
    auto_scroll_delay: i32, // ms to wait before starting to autoscroll
    auto_scroll_speed: i32, // ms to wait before scrolling down by mScrollDir
    auto_scroll_accumulator: i32,
    at_end: bool,
    auto_scroll_reset_accumulator: i32,
}

impl Default for ScrollableContainer {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollableContainer {
    /// `ScrollableContainer(window)` (`scrollDelay = 0`).
    pub fn new() -> Self {
        Self::new_ex(0)
    }

    /// `ScrollableContainer(window, scrollDelay)`.
    ///
    /// ES leaves `mAtEnd` uninitialized until the first `update`/`reset`;
    /// it starts `false` here.
    pub fn new_ex(scroll_delay: i32) -> Self {
        Self {
            base: GuiComponentBase::new(),
            scroll_pos: Vec2::new(0.0, 0.0),
            scroll_dir: Vec2::new(0.0, 0.0),
            auto_scroll_delay: scroll_delay,
            auto_scroll_speed: 0,
            auto_scroll_accumulator: 0,
            at_end: false,
            auto_scroll_reset_accumulator: 0,
        }
    }

    /// `setAutoScroll`.
    pub fn set_auto_scroll(&mut self, auto_scroll: bool) {
        if auto_scroll {
            self.scroll_dir = Vec2::new(0.0, 1.0);
            if self.auto_scroll_delay == 0 {
                self.auto_scroll_delay = AUTO_SCROLL_DELAY;
            }
            self.auto_scroll_speed = AUTO_SCROLL_SPEED;
            self.reset();
        } else {
            self.scroll_dir = Vec2::new(0.0, 0.0);
            self.auto_scroll_delay = 0;
            self.auto_scroll_speed = 0;
            self.auto_scroll_accumulator = 0;
        }
    }

    /// `getScrollPos`.
    #[cfg(test)]
    pub fn get_scroll_pos(&self) -> Vec2 {
        self.scroll_pos
    }

    /// `setScrollPos`.
    #[cfg(test)]
    pub fn set_scroll_pos(&mut self, pos: Vec2) {
        self.scroll_pos = pos;
    }

    /// `getContentSize`: this should probably return a box to allow for
    /// when controls don't start at 0,0.
    fn get_content_size(&self) -> Vec2 {
        let mut max = Vec2::new(0.0, 0.0);
        for child in &self.base.children {
            let child = child.borrow();
            let p = child.get_position();
            let pos = Vec2::new(p.x, p.y);
            let bottom_right = child.get_size() + pos;
            if bottom_right.x > max.x {
                max.x = bottom_right.x;
            }
            if bottom_right.y > max.y {
                max.y = bottom_right.y;
            }
        }

        max
    }

    /// `reset`.
    pub fn reset(&mut self) {
        self.scroll_pos = Vec2::new(0.0, 0.0);
        self.auto_scroll_reset_accumulator = 0;
        self.auto_scroll_accumulator = -self.auto_scroll_delay + self.auto_scroll_speed;
        self.at_end = false;
    }
}

impl GuiComponent for ScrollableContainer {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }

        let mut trans = *parent_trans * self.get_transform();

        let t = trans.translation();
        let clip_pos = Vec2i::new(t.x as i32, t.y as i32);

        let size = self.base.size();
        let dim_scaled = trans * Vec3::new(size.x, size.y, 0.0);
        let clip_dim = Vec2i::new((dim_scaled.x - t.x) as i32, (dim_scaled.y - t.y) as i32);

        renderer::push_clip_rect(clip_pos, clip_dim);

        trans.translate(-Vec3::new(self.scroll_pos.x, self.scroll_pos.y, 0.0));
        renderer::set_matrix(&trans);

        self.base.render_children(&trans);

        renderer::pop_clip_rect();
    }

    fn update(&mut self, delta_time: i32) {
        if self.auto_scroll_speed != 0 {
            self.auto_scroll_accumulator += delta_time;

            // ES computes `widthMod` (680 / width, "scale speed by our
            // width! more text per line = slower scrolling") here but
            // never uses it.
            while self.auto_scroll_accumulator >= self.auto_scroll_speed {
                self.scroll_pos += self.scroll_dir;
                self.auto_scroll_accumulator -= self.auto_scroll_speed;
            }
        }

        //clip scrolling within bounds
        if self.scroll_pos.x < 0.0 {
            self.scroll_pos.x = 0.0;
        }
        if self.scroll_pos.y < 0.0 {
            self.scroll_pos.y = 0.0;
        }

        let size = self.get_size();
        let content_size = self.get_content_size();
        if self.scroll_pos.x + size.x > content_size.x {
            self.scroll_pos.x = content_size.x - size.x;
            self.at_end = true;
        }

        if content_size.y < size.y {
            self.scroll_pos.y = 0.0;
        } else if self.scroll_pos.y + size.y > content_size.y {
            self.scroll_pos.y = content_size.y - size.y;
            self.at_end = true;
        }

        if self.at_end {
            self.auto_scroll_reset_accumulator += delta_time;
            if self.auto_scroll_reset_accumulator >= AUTO_SCROLL_RESET_DELAY {
                self.reset();
            }
        }

        // GuiComponent::update
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::Recorder;
    use crate::core::components::text_component::TextComponent;
    use crate::core::gui_component::{self, BasicComponent};

    fn container_with_content(w: f32, h: f32, content_h: f32) -> ScrollableContainer {
        let mut c = ScrollableContainer::new();
        c.set_size(w, h);
        let child = gui_component::make(BasicComponent::default());
        child.borrow_mut().set_size(w, content_h);
        c.base_mut().add_child(child);
        c
    }

    #[test]
    fn auto_scroll_waits_scrolls_and_resets() {
        let mut c = container_with_content(100.0, 50.0, 60.0);
        c.set_auto_scroll(true);
        // accumulator starts at -1000 + 50: the first scroll after 1 s
        c.update(999);
        assert_eq!(c.get_scroll_pos(), Vec2::new(0.0, 0.0));
        c.update(1);
        assert_eq!(c.get_scroll_pos(), Vec2::new(0.0, 1.0));
        c.update(50 * 4);
        assert_eq!(c.get_scroll_pos().y, 5.0);
        // the bottom: clamped to content - size; the frame that reaches it
        // counts toward the 3 s before going back to the top
        c.update(50 * 20);
        assert_eq!(c.get_scroll_pos().y, 10.0);
        c.update(1999);
        assert_eq!(c.get_scroll_pos().y, 10.0);
        c.update(1);
        assert_eq!(c.get_scroll_pos().y, 0.0);
    }

    #[test]
    fn manual_scroll_is_clamped_to_the_content() {
        let mut c = container_with_content(100.0, 50.0, 30.0);
        c.set_scroll_pos(Vec2::new(-5.0, 20.0));
        c.update(16);
        // content shorter than the container: y = 0; x = 100 - 100
        assert_eq!(c.get_scroll_pos(), Vec2::new(0.0, 0.0));
        // ES quirk: content narrower than the box scrolls x negative
        c.base_mut().clear_children();
        c.update(16);
        assert_eq!(c.get_scroll_pos(), Vec2::new(-100.0, 0.0));

        let mut c = ScrollableContainer::new_ex(200);
        c.set_auto_scroll(true);
        assert_eq!(c.auto_scroll_accumulator, -150);
        c.set_auto_scroll(false);
        assert_eq!(c.auto_scroll_accumulator, 0);
        assert_eq!(c.auto_scroll_delay, 0);
    }

    #[test]
    fn render_clips_and_offsets_children() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(640, 480);
        let mut c = ScrollableContainer::new();
        c.set_position(10.0, 20.0, 0.0);
        c.set_size(100.0, 50.0);
        let child = gui_component::make(TextComponent::new());
        child.borrow_mut().set_render_background(true);
        child.borrow_mut().set_background_color(0xFF0000FF);
        child.borrow_mut().set_size(100.0, 200.0);
        c.base_mut().add_child(child);
        c.set_scroll_pos(Vec2::new(0.0, 30.0));
        c.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].clip, renderer::Rect::new(10, 20, 100, 50));
        assert_eq!(cmds[0].verts[0].pos, Vec2::new(10.0, -10.0));
    }
}
