//! Batocera's mouse on an image grid (I8): `ImageGridComponent::hitTest`
//! (the tiles under the pointer), `onMouseClick` (a press on a tile
//! selects it; a second click on the selected tile is OK,
//! `sendMouseClick`; a press held 500 ms is the long click, the game
//! list's game menu) and `onMouseWheel` (a row or column per notch).
//!
//! A drag scrolls the grid (Batocera's `onMouseMove`): Batocera moves its
//! camera with the pointer; the grid here keeps ES's camera, which follows
//! the cursor, so the drag moves the cursor by a row (a column on a
//! horizontal grid) each time it crosses a tile's distance, the camera
//! scrolling as with the d-pad. A press that dragged is not a click.

use super::*;
use crate::core::input_manager;
use crate::core::mouse::{self, HitTest, screen_rect};
use crate::core::multi_state_input::HOLD_TIME;
use crate::core::power_saver;
use crate::core::window;

/// The mouse state of a grid (`mPressedCursor`, `mTimeHoldingButton`).
#[derive(Debug, Clone, Copy)]
pub(super) struct GridMouse {
    pressed_cursor: i32,
    /// Milliseconds the press has been held, -1 for none.
    time_holding: i32,
    /// The entry of the tile under the pointer, -1 for none.
    pub(super) hot_entry: i32,
    /// Batocera's `longMouseClick` listener.
    pub(super) long_click: Option<fn()>,
    /// `mPressedPoint`, the drag not turned into rows yet (pixels along
    /// the scrolling axis) and `mIsDragging`.
    pressed_point: Option<(i32, i32)>,
    drag: f32,
    dragging: bool,
}

impl Default for GridMouse {
    fn default() -> Self {
        Self {
            pressed_cursor: -1,
            time_holding: -1,
            hot_entry: -1,
            long_click: None,
            pressed_point: None,
            drag: 0.0,
            dragging: false,
        }
    }
}

impl<T: ImageGridObject + 'static> ImageGridComponent<T> {
    /// Batocera's long click on the grid (`longMouseClick`): what runs it.
    pub fn set_long_mouse_click(&mut self, action: Option<fn()>) {
        self.mouse.long_click = action;
    }

    /// The entry tile `ti` shows (`updateTiles`' mapping), if any.
    fn entry_of_tile(&self, ti: i32) -> Option<i32> {
        if let Some(a) = self.arrangement.as_ref().filter(|a| a.grouped()) {
            let entry = a.entry_of_tile(math::to_index(ti));
            return entry.filter(|e| *e < self.list.size());
        }
        let gd = self.grid_dimension;
        let first =
            self.start_position - EXTRAITEMS * (if self.is_vertical() { gd.x } else { gd.y });
        let mut pos = first + ti;
        let n = self.list.size();
        if self.is_scroll_loop() {
            if pos < 0 {
                pos += n;
            } else if pos >= n {
                pos -= n;
            }
        }
        (0..n).contains(&pos).then_some(pos)
    }

    /// `ImageGridComponent::hitTest`: the grid, then its visible tiles
    /// (with the camera, as drawn).
    pub(super) fn mouse_hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &Transform,
        hits: &mut HitTest,
    ) -> bool {
        let hit = mouse::default_hit_test(self, x, y, parent_trans, hits);
        // (as drawn: the grid's transform, then the parent's)
        let mut trans = self.get_transform() * *parent_trans;
        let offset = self.camera_offset();
        trans.translate(Vec3::new(offset.x, offset.y, 0.0));
        let mut hot = -1;
        if hit {
            self.hover_band(&trans, x, y);
            // (a tile is placed by its center and drawn at the grid's
            // tile size, as the render places them)
            let half = self.tile_size / 2.0;
            for ti in 0..self.tiles.len() {
                let tile = &self.tiles[ti];
                if !tile.is_visible() {
                    continue;
                }
                let p = tile.get_position();
                let mut tile_trans = self.tile_transform(ti, &trans);
                tile_trans.translate(Vec3::new(p.x - half.x, p.y - half.y, 0.0));
                if screen_rect(&tile_trans, self.tile_size).contains(x, y) {
                    hot = self.entry_of_tile(ti as i32).unwrap_or(-1);
                    break;
                }
            }
        }
        self.mouse.hot_entry = hot;
        hit
    }

    /// `ImageGridComponent::onMouseClick`.
    pub(super) fn mouse_click(&mut self, button: i32, pressed: bool, x: i32, y: i32) -> bool {
        if button != 1 {
            return false;
        }
        self.mouse.time_holding = -1;
        let id = self.id();
        if pressed {
            self.mouse.pressed_cursor = -1;
            let hot = self.mouse.hot_entry;
            if hot >= 0 {
                if hot != self.list.cursor {
                    self.list.cursor = hot;
                    self.cursor_changed(CursorState::Stopped);
                } else {
                    self.mouse.pressed_cursor = self.list.cursor;
                }
                self.mouse.time_holding = 0;
                if self.mouse.long_click.is_some() {
                    power_saver::wake_in(HOLD_TIME);
                }
            }
            self.mouse.pressed_point = Some((x, y));
            self.mouse.drag = 0.0;
            self.mouse.dragging = false;
            self.begin_band_drag();
            mouse::set_mouse_capture(id);
        } else if mouse::has_mouse_capture(id) {
            mouse::release_mouse_capture();
            let pressed_cursor = std::mem::replace(&mut self.mouse.pressed_cursor, -1);
            self.mouse.pressed_point = None;
            let dragging = std::mem::take(&mut self.mouse.dragging);
            self.end_band_drag();
            if !dragging && pressed_cursor == self.list.cursor {
                // the view is handling this click: the OK input follows it
                window::defer(|| input_manager::send_mouse_click(1));
            }
        }
        true
    }

    /// `ImageGridComponent::onMouseMove`: a drag scrolls the grid by rows.
    pub(super) fn mouse_move(&mut self, x: i32, y: i32) {
        let Some((px, py)) = self.mouse.pressed_point else {
            return;
        };
        if !mouse::has_mouse_capture(self.id()) {
            return;
        }
        match self.drag_band(px - x, py - y) {
            Some(false) => return,
            Some(true) => {
                self.mouse.dragging = true;
                self.mouse.time_holding = -1;
                self.mouse.pressed_point = Some((x, y));
                return;
            }
            None => {}
        }
        self.mouse.dragging = true;
        self.mouse.time_holding = -1;
        let vertical = self.is_vertical();
        self.mouse.drag += if vertical { py - y } else { px - x } as f32;
        self.mouse.pressed_point = Some((x, y));
        let distance = if vertical {
            self.tile_size.y + self.margin.y
        } else {
            self.tile_size.x + self.margin.x
        };
        if distance <= 0.0 {
            return;
        }
        let mut rows = 0;
        while self.mouse.drag >= distance {
            self.mouse.drag -= distance;
            rows += 1;
        }
        while self.mouse.drag <= -distance {
            self.mouse.drag += distance;
            rows -= 1;
        }
        if rows != 0 {
            // (the wheel's move: a row per notch, against the drag)
            self.mouse_wheel(-rows);
        }
    }

    /// `ImageGridComponent::onMouseWheel`: a row (a column on a
    /// horizontal grid) per notch.
    pub(super) fn mouse_wheel(&mut self, delta: i32) -> bool {
        let gd = self.grid_dimension;
        let opposite = (if self.is_vertical() { gd.x } else { gd.y }).max(1);
        let n = self.list.size();
        let mut cursor = if self.has_groups() {
            self.group_row_move(-delta)
        } else {
            self.list.cursor - delta * opposite
        };
        if self.scroll_loop {
            if cursor < 0 {
                cursor += n;
            } else if cursor >= n {
                cursor -= n;
            }
        } else {
            cursor = cursor.clamp(0, (n - 1).max(0));
        }
        if cursor != self.list.cursor && (0..n).contains(&cursor) {
            self.list.cursor = cursor;
            self.cursor_changed(CursorState::Stopped);
        }
        true
    }

    /// The long click's timer (`update`).
    pub(super) fn update_long_click(&mut self, delta_time: i32) {
        if self.mouse.time_holding < 0 {
            return;
        }
        self.mouse.time_holding += delta_time;
        if self.mouse.time_holding >= HOLD_TIME {
            // (Batocera's `mPressedCursor` and `mPressedPoint` too: the
            // release is no click in the game menu just opened)
            self.mouse.time_holding = -1;
            self.mouse.pressed_cursor = -1;
            self.mouse.pressed_point = None;
            if let Some(action) = self.mouse.long_click {
                window::defer(action);
            }
        }
    }
}
