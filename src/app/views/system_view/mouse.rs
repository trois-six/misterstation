//! Batocera's mouse on the system view (I8): `SystemView::hitTest`,
//! `onMouseClick`, `onMouseMove`, `onMouseWheel`, the carousel's own
//! (`CarouselComponent::onMouseClick` / `onMouseMove` / `onMouseWheel`:
//! the carousel is part of the view here) and the help prompts' actions.
//!
//! * Button 1 anywhere on the view (not taken by an extra with an
//!   `onclick` action) is the carousel's: a press and a release without a
//!   drag is OK (`sendMouseClick`), opening the selected system; a drag
//!   scrolls the carousel by a logo per logo width (twice that on a
//!   wheel), the release centering it on the system it stopped on.
//! * Button 2 opens the quick search, button 3 the navigation bar.
//! * The wheel moves the carousel by one system per notch.
//! * A text list or a grid shown instead of the carousel (see `control`)
//!   takes the clicks, the drags and the wheel as in the game lists.

use super::*;

use crate::core::mouse::{self, HitTest};

/// `CAROUSEL_MOUSE_SPEED`: pixels of drag per system without a logo
/// count.
const CAROUSEL_MOUSE_SPEED: f32 = 100.0;

/// What a press on the carousel remembers (`mPressedPoint`,
/// `mPressedCursor`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CarouselPress {
    point: Option<(i32, i32)>,
    cursor: i32,
}

impl SystemView {
    /// `SystemView::hitTest`: the view and its children, then the
    /// selected system's extras.
    pub(super) fn mouse_hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &Transform,
        hits: &mut HitTest,
    ) -> bool {
        let mut hit = mouse::default_hit_test(self, x, y, parent_trans, hits);
        // (Batocera's order: the view's transform, then the parent's)
        let trans = self.get_transform() * *parent_trans;
        let Some(entry) = self.list.entries.get(self.list.cursor.max(0) as usize) else {
            return hit;
        };
        for extra in &entry.data.background_extras {
            hit |= mouse::hit_test_child(extra, x, y, &trans, hits);
        }
        if let Some(control) = &self.control {
            hit |= mouse::hit_test_child(&control.component(), x, y, &trans, hits);
        }
        hit
    }

    /// `SystemView::onMouseClick`.
    pub(super) fn mouse_click(&mut self, button: i32, pressed: bool, x: i32, y: i32) -> bool {
        if self.carousel_mouse_click(button, pressed, x, y) {
            return true;
        }
        if button == 2 && pressed {
            self.on_action("search");
        } else if button == 3 && pressed {
            self.show_navigation_bar();
        }
        true
    }

    /// `CarouselComponent::onMouseClick`.
    fn carousel_mouse_click(&mut self, button: i32, pressed: bool, x: i32, y: i32) -> bool {
        if button != 1 {
            return false;
        }
        // (a click on a text list or a grid is theirs; one beside does
        // nothing)
        if self.control.is_some() {
            return true;
        }
        if pressed {
            self.carousel_press = CarouselPress {
                point: Some((x, y)),
                cursor: self.list.cursor,
            };
            mouse::set_mouse_capture(self.id());
        } else if mouse::has_mouse_capture(self.id()) {
            mouse::release_mouse_capture();
            self.carousel_press.point = None;
            if self.cam_offset.get() != self.list.cursor as f32 {
                self.last_cursor = -1;
                self.on_cursor_changed(CursorState::Stopped);
            }
            if self.carousel_press.cursor == self.list.cursor {
                // the view is handling this click: the OK input follows it
                window::defer(|| input_manager::send_mouse_click(1));
            }
        }
        true
    }

    /// `CarouselComponent::onMouseMove`: a drag scrolls the carousel.
    pub(super) fn mouse_move(&mut self, x: i32, y: i32) {
        let Some((px, py)) = self.carousel_press.point else {
            return;
        };
        if !mouse::has_mouse_capture(self.id()) {
            return;
        }
        self.carousel_press.cursor = -1;

        let c = &self.carousel;
        let horizontal = matches!(
            c.r#type,
            CarouselType::Horizontal | CarouselType::HorizontalWheel
        );
        let length = if horizontal { c.size.x } else { c.size.y };
        let mut speed = CAROUSEL_MOUSE_SPEED;
        if c.max_logo_count > 1 {
            speed = length / c.max_logo_count as f32;
        }
        if matches!(
            c.r#type,
            CarouselType::HorizontalWheel | CarouselType::VerticalWheel
        ) {
            speed *= 2.0;
        }
        let delta = if horizontal { px - x } else { py - y };
        let mut cam = self.cam_offset.get() + delta as f32 / speed;

        let item_count = self.list.entries.len() as f32;
        if cam < 0.0 {
            cam += item_count;
        } else if cam >= item_count {
            cam -= item_count;
        }

        let n = self.list.entries.len() as i32;
        let mut offset = math::round(cam) as i32;
        if offset < 0 {
            offset += n;
        } else if offset >= n {
            offset -= n;
        }
        if n > 0 && self.list.cursor != offset {
            if self.last_cursor == offset {
                self.last_cursor = -1;
            }
            self.list.cursor = offset;
            self.on_cursor_changed(CursorState::Stopped);
            // stopAllAnimations: the carousel follows the pointer
            self.base.cancel_all_animations();
            self.list.cursor = offset;
        }
        self.cam_offset.set(cam);
        self.carousel_press.point = Some((x, y));
    }

    /// `CarouselComponent::onMouseWheel`: one system per notch.
    /// A text list or a grid moves by its own notch, wherever the pointer
    /// is.
    pub(super) fn mouse_wheel(&mut self, delta: i32) -> bool {
        if let Some(control) = &self.control {
            control.with(|c| c.on_mouse_wheel(delta));
            self.sync_control();
            return true;
        }
        self.list_input(-delta);
        self.list.scroll_velocity = 0;
        crate::core::power_saver::set_state(true);
        true
    }

    /// The actions of Batocera's help prompts on the system view (the
    /// prompt of `button` shown now).
    pub(super) fn prompt_action(&mut self, button: &str) -> bool {
        let label = self
            .get_help_prompts()
            .into_iter()
            .find(|(b, _)| b == button)
            .map(|(_, label)| label);
        let Some(label) = label else {
            return false;
        };
        let action = match label.as_str() {
            "select" => "launch",
            "netplay" => "netplay",
            // (Batocera's X RANDOM prompt has no action, its Y RANDOM one has)
            "random" if button == "y" => "random",
            "navigation bar" => "navigationbar",
            l if l.contains(tr("search")) || l == "search" => "search",
            _ => return false,
        };
        self.on_action(action)
    }
}
