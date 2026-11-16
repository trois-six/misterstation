//! Batocera's mouse on the game carousel (I8, and the follow-up V1):
//! `CarouselComponent::onMouseClick` (a press and a release without a
//! drag is OK, `sendMouseClick`), `onMouseMove` (a drag scrolls the
//! carousel by a logo per logo width, twice that on a wheel) and
//! `onMouseWheel` (one game per notch).

use super::*;
use crate::core::input_manager;
use crate::core::mouse;
use crate::core::power_saver;
use crate::core::window;

/// `CAROUSEL_MOUSE_SPEED`: pixels of drag per item without a logo count.
const CAROUSEL_MOUSE_SPEED: f32 = 100.0;

/// `mPressedPoint`, `mPressedCursor`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct CarouselMouse {
    point: Option<(i32, i32)>,
    cursor: i32,
}

impl<T: 'static> CarouselComponent<T> {
    /// `CarouselComponent::onMouseClick`.
    pub(super) fn mouse_click(&mut self, button: i32, pressed: bool, x: i32, y: i32) -> bool {
        if button != 1 {
            return false;
        }
        let id = self.id();
        if pressed {
            self.mouse = CarouselMouse {
                point: Some((x, y)),
                cursor: self.list.cursor,
            };
            mouse::set_mouse_capture(id);
        } else if mouse::has_mouse_capture(id) {
            mouse::release_mouse_capture();
            self.mouse.point = None;
            if self.cam_offset.get() != self.list.cursor as f32 {
                self.last_cursor = -1;
                self.last_cursor_state = CursorState::Stopped;
                self.on_cursor_changed(CursorState::Stopped);
            }
            if self.mouse.cursor == self.list.cursor {
                // the view is handling this click: the OK input follows it
                window::defer(|| input_manager::send_mouse_click(1));
            }
        }
        true
    }

    /// `CarouselComponent::onMouseMove`: a drag scrolls the carousel.
    pub(super) fn mouse_move(&mut self, x: i32, y: i32) {
        let Some((px, py)) = self.mouse.point else {
            return;
        };
        if !mouse::has_mouse_capture(self.id()) {
            return;
        }
        self.mouse.cursor = -1;
        let horizontal = self.is_horizontal_carousel();
        let size = self.base.size();
        let mut speed = CAROUSEL_MOUSE_SPEED;
        if self.max_logo_count > 1 {
            speed = (if horizontal { size.x } else { size.y }) / self.max_logo_count as f32;
        }
        if matches!(
            self.carousel_type,
            CarouselType::HorizontalWheel | CarouselType::VerticalWheel
        ) {
            speed *= 2.0;
        }
        let delta = if horizontal { px - x } else { py - y };
        let mut cam = self.cam_offset.get() + delta as f32 / speed;
        let n = self.list.entries.len() as i32;
        if cam < 0.0 {
            cam += n as f32;
        } else if cam >= n as f32 {
            cam -= n as f32;
        }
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
        self.mouse.point = Some((x, y));
    }

    /// `CarouselComponent::onMouseWheel`: one item per notch.
    pub(super) fn mouse_wheel(&mut self, delta: i32) -> bool {
        self.list_input(-delta);
        self.list.scroll_velocity = 0;
        power_saver::set_state(true);
        true
    }
}
