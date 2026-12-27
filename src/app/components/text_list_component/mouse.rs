//! Batocera's mouse on a text list: `TextListComponent::hitTest`
//! (the row under the pointer is the hover row), `onMouseClick` (a press
//! selects the row without scrolling; a second click on the selected row
//! is OK, `sendMouseClick`; a press held 500 ms is the long click, the
//! game list's game menu), `onMouseMove` (a drag scrolls the rows) and
//! `onMouseWheel` (one row per notch).
//!
//! RetroPie themes keep ES's layout (rows paged around the cursor, no
//! free camera; Batocera has only its own layout): their rows are hit
//! where ES draws them, and a drag moves the cursor by a row each time it
//! crosses a row's height, the rows paging as with the d-pad.

use super::*;
use crate::core::input_manager;
use crate::core::mouse::{self, HitTest, screen_rect};
use crate::core::multi_state_input::HOLD_TIME;

/// The mouse state of a list (`mPressedRow`, `mPressedPoint`,
/// `mTimeHoldingButton`), made by the first pointer event.
#[derive(Debug, Clone, Copy)]
pub(super) struct ListMouse {
    pressed_row: i32,
    pressed_point: Option<(i32, i32)>,
    /// Milliseconds the press has been held, -1 for none.
    time_holding: i32,
    /// ES's layout: the drag not turned into rows yet (pixels).
    drag: f32,
}

impl Default for ListMouse {
    fn default() -> Self {
        Self {
            pressed_row: -1,
            pressed_point: None,
            time_holding: -1,
            drag: 0.0,
        }
    }
}

impl<T: 'static> TextListComponent<T> {
    /// Batocera's long click on the list (`longMouseClick`, which its game
    /// lists take as the long press of A): what runs it, `None` for none.
    pub fn set_long_mouse_click(&mut self, action: Option<fn()>) {
        self.long_mouse_click = action;
    }

    fn mouse_state(&mut self) -> &mut ListMouse {
        &mut self.bato.get_or_insert_with(Default::default).mouse
    }

    fn set_hot(&mut self, row: i32) -> bool {
        if row < 0 && self.bato.is_none() {
            return false;
        }
        let b = self.bato.get_or_insert_with(Default::default);
        std::mem::replace(&mut b.hot_row, row) != row
    }

    /// The row drawn at `(x, y)` (screen pixels) by the list drawn with
    /// `trans`, -1 for none.
    fn row_under(&self, trans: &Transform, x: i32, y: i32) -> i32 {
        let size = self.base.size();
        let point_y = y;
        let (start, row_height, top, count) = if self.batocera {
            let row_height = self.batocera_row_height();
            let camera = self.camera_offset(row_height);
            let start = self.first_row_at(camera, row_height);
            (
                start,
                row_height,
                start as f32 * row_height - camera,
                self.size() - start,
            )
        } else {
            let entry_size =
                max(self.font.get_height(1.0), self.font.get_size() as f32) * self.line_spacing;
            let top = (size.y - (self.viewport_height as f32 * entry_size)) * 0.5;
            let start = self.list.viewport_top.max(0);
            let count = (self.size() - start).min(self.viewport_height);
            (start, entry_size, top, count)
        };
        if row_height <= 0.0 {
            return -1;
        }
        if self.batocera && self.grouped() {
            let camera = self.camera_offset(row_height);
            return (start..start + count)
                .map(|i| (i, self.row_top(i, row_height) - camera))
                .take_while(|(_, y)| *y <= size.y)
                .find(|(_, y)| {
                    let mut row_trans = *trans;
                    row_trans.translate(Vec3::new(0.0, *y, 0.0));
                    screen_rect(&row_trans, Vec2::new(size.x, row_height)).contains(x, point_y)
                })
                .map_or(-1, |(i, _)| i);
        }
        let mut row_trans = *trans;
        row_trans.translate(Vec3::new(0.0, top, 0.0));
        let mut ry = top;
        for i in start..start + count.max(0) {
            if ry + row_height >= 0.0
                && screen_rect(&row_trans, Vec2::new(size.x, row_height)).contains(x, y)
            {
                return i;
            }
            row_trans.translate(Vec3::new(0.0, row_height, 0.0));
            ry += row_height;
            if ry > size.y {
                break;
            }
        }
        -1
    }

    /// `TextListComponent::hitTest`.
    pub(super) fn mouse_hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &Transform,
        hits: &mut HitTest,
    ) -> bool {
        self.arrange();
        let trans = *parent_trans * self.get_transform();
        let mut hot = -1;
        let mut hit = false;
        if x != -1 && y != -1 && screen_rect(&trans, self.base.size()).contains(x, y) {
            hit = true;
            hot = self.row_under(&trans, x, y);
            hits.push_self();
            for child in &self.base.children {
                hit |= mouse::hit_test_child(child, x, y, &trans, hits);
            }
        }
        if self.set_hot(hot) {
            hits.set_changed();
        }
        hit
    }

    /// `TextListComponent::onMouseClick`.
    pub(super) fn mouse_click(&mut self, button: i32, pressed: bool, x: i32, y: i32) -> bool {
        if button != 1 {
            return false;
        }
        let hot = self.hot_row();
        let id = self.id();
        if pressed {
            let cursor = self.list.cursor;
            let state = self.mouse_state();
            state.time_holding = -1;
            state.pressed_row = if hot == cursor { hot } else { -1 };
            if hot >= 0 {
                // the rows stay where they are
                let row_height = self.batocera_row_height();
                let camera = self.camera_offset(row_height);
                self.list.cursor = hot;
                self.on_cursor_changed(CursorState::Stopped);
                if self.batocera {
                    self.bato
                        .get_or_insert_with(Default::default)
                        .camera_override = Some(camera);
                }
                self.mouse_state().time_holding = 0;
                if self.long_mouse_click.is_some() {
                    power_saver::wake_in(HOLD_TIME);
                }
            }
            self.mouse_state().pressed_point = Some((x, y));
            self.mouse_state().drag = 0.0;
            mouse::set_mouse_capture(id);
        } else if mouse::has_mouse_capture(id) {
            mouse::release_mouse_capture();
            let cursor = self.list.cursor;
            let state = self.mouse_state();
            let row = std::mem::replace(&mut state.pressed_row, -1);
            state.pressed_point = None;
            state.time_holding = -1;
            if row == hot && cursor == row {
                // the view is handling this click: the OK input follows it
                window::defer(|| input_manager::send_mouse_click(1));
            }
        }
        true
    }

    /// `TextListComponent::onMouseMove`: a drag scrolls the rows.
    pub(super) fn mouse_move(&mut self, _x: i32, y: i32) {
        let Some(state) = self.bato.as_ref().map(|b| b.mouse) else {
            return;
        };
        let Some((_, py)) = state.pressed_point else {
            return;
        };
        if !mouse::has_mouse_capture(self.id()) {
            return;
        }
        let b = self.bato.get_or_insert_with(Default::default);
        b.mouse.time_holding = -1;
        b.hot_row = -1;
        if !self.batocera {
            self.drag_es_rows(py - y);
            self.mouse_state().pressed_point = Some((state.pressed_point.map_or(0, |p| p.0), y));
            return;
        }
        let row_height = self.batocera_row_height();
        let max_offset = self.total_height(row_height) - self.base.size().y;
        if max_offset <= 0.0 {
            return;
        }
        let camera = self.camera_offset(row_height);
        let camera = (camera + (py - y) as f32).clamp(0.0, max_offset);
        let b = self.bato.get_or_insert_with(Default::default);
        b.camera_override = Some(camera);
        b.mouse.pressed_point = Some((state.pressed_point.map_or(0, |p| p.0), y));
    }

    /// ES's layout: a drag of `dy` pixels (upwards positive) moves the
    /// cursor by the rows it crossed.
    fn drag_es_rows(&mut self, dy: i32) {
        let entry_size =
            max(self.font.get_height(1.0), self.font.get_size() as f32) * self.line_spacing;
        if entry_size <= 0.0 || self.size() == 0 {
            return;
        }
        let state = self.mouse_state();
        state.drag += dy as f32;
        let mut rows = 0;
        while state.drag >= entry_size {
            state.drag -= entry_size;
            rows += 1;
        }
        while state.drag <= -entry_size {
            state.drag += entry_size;
            rows -= 1;
        }
        if rows == 0 {
            return;
        }
        let cursor = (self.list.cursor + rows).clamp(0, self.size() - 1);
        if cursor != self.list.cursor {
            self.list.cursor = cursor;
            self.on_cursor_changed(CursorState::Stopped);
        }
    }

    /// `TextListComponent::onMouseWheel`: one row per notch.
    pub(super) fn mouse_wheel(&mut self, delta: i32) -> bool {
        self.list_input(-delta);
        self.list.scroll_velocity = 0;
        power_saver::set_state(true);
        if let Some(b) = &mut self.bato {
            b.mouse.time_holding = -1;
            b.hot_row = -1;
        }
        true
    }

    /// The long click's timer (`update`): held 500 ms, the long click.
    pub(super) fn update_long_click(&mut self, delta_time: i32) {
        let Some(b) = &mut self.bato else {
            return;
        };
        if b.mouse.time_holding < 0 {
            return;
        }
        b.mouse.time_holding += delta_time;
        if b.mouse.time_holding >= HOLD_TIME {
            b.mouse.time_holding = -1;
            b.hot_row = -1;
            b.mouse.pressed_point = None;
            if let Some(action) = self.long_mouse_click {
                window::defer(action);
            }
        }
    }
}
