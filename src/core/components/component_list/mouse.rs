//! Batocera's mouse on a menu list (I8): `ComponentList::hitTest` (the
//! selectable row under the pointer is the hover row, drawn with the menu
//! theme's selector colors at a tenth of their opacity), `onMouseClick`
//! (a click on a row selects it without scrolling and is OK on it,
//! `sendMouseClick`), `onMouseMove` (a drag scrolls the rows) and
//! `onMouseWheel` (the next selectable row per notch).

use super::*;
use crate::core::input_manager;
use crate::core::math::Vec2;
use crate::core::mouse::{self, HitTest, screen_rect};

/// `mHotRow`, `mPressedRow`, `mPressedPoint`, `mIsDragging`.
#[derive(Debug, Clone, Copy)]
pub(super) struct ListMouse {
    pub(super) hot_row: i32,
    pressed_row: i32,
    pressed_point: Option<(i32, i32)>,
    dragging: bool,
}

impl Default for ListMouse {
    fn default() -> Self {
        Self {
            hot_row: -1,
            pressed_row: -1,
            pressed_point: None,
            dragging: false,
        }
    }
}

impl ComponentList {
    /// `ComponentList::hitTest`.
    pub(super) fn mouse_hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &Transform,
        hits: &mut HitTest,
    ) -> bool {
        let mut trans = *parent_trans * self.get_transform();
        let size = self.base.size();
        let mut hot = -1;
        let mut hit = false;
        if x != -1 && y != -1 && screen_rect(&trans, size).contains(x, y) {
            hit = true;
            let mut row_trans = trans;
            row_trans.translate(Vec3::new(0.0, -self.camera_offset, 0.0));
            let mut ry = 0.0;
            for (i, entry) in self.list.entries.iter().enumerate() {
                let height = row_height(&entry.data);
                if entry.data.selectable
                    && ry - self.camera_offset + height >= 0.0
                    && screen_rect(&row_trans, Vec2::new(size.x, height)).contains(x, y)
                {
                    hot = i as i32;
                    break;
                }
                row_trans.translate(Vec3::new(0.0, height, 0.0));
                ry += height;
                if ry - self.camera_offset > size.y {
                    break;
                }
            }
            hits.push_self();
        }
        if std::mem::replace(&mut self.mouse.hot_row, hot) != hot {
            hits.set_changed();
        }
        trans.translate(Vec3::new(0.0, -self.camera_offset, 0.0));
        for child in &self.base.children {
            hit |= mouse::hit_test_child(child, x, y, &trans, hits);
        }
        hit
    }

    /// `ComponentList::onMouseClick`.
    pub(super) fn mouse_click(&mut self, button: i32, pressed: bool, x: i32, y: i32) -> bool {
        if button != 1 {
            return false;
        }
        let id = self.id();
        // Owner's decision (2026-11-27), a deviation from Batocera: in a
        // menu a gun's shot that is not on a selectable row (or the end of
        // one that was not) is no element's: the GUI takes it as OK on the
        // selected row, see `mouse::gun_menu_shot`
        if mouse::gun_menu_shot()
            && if pressed {
                self.mouse.hot_row < 0
            } else {
                !mouse::has_mouse_capture(id)
            }
        {
            return false;
        }
        if pressed {
            let hot = self.mouse.hot_row;
            if hot >= 0 {
                let camera = self.camera_offset;
                self.list.cursor = hot;
                self.on_cursor_changed(CursorState::Stopped);
                self.camera_offset = camera;
                self.mouse.pressed_row = hot;
            }
            self.mouse.dragging = false;
            self.mouse.pressed_point = Some((x, y));
            mouse::set_mouse_capture(id);
        } else if mouse::has_mouse_capture(id) {
            mouse::release_mouse_capture();
            let row = std::mem::replace(&mut self.mouse.pressed_row, -1);
            self.mouse.pressed_point = None;
            let dragging = std::mem::take(&mut self.mouse.dragging);
            if !dragging && row == self.mouse.hot_row && self.list.cursor == row {
                // the menu is handling this click: the OK input follows it
                window::defer(|| input_manager::send_mouse_click(1));
            }
        }
        true
    }

    /// `ComponentList::onMouseMove`: a drag scrolls the rows.
    pub(super) fn mouse_move(&mut self, _x: i32, y: i32) {
        let Some((px, py)) = self.mouse.pressed_point else {
            return;
        };
        if !mouse::has_mouse_capture(self.id()) {
            return;
        }
        self.mouse.dragging = true;
        self.mouse.hot_row = -1;
        let total: f32 = self.list.entries.iter().map(|e| row_height(&e.data)).sum();
        let max_offset = total - self.base.size().y;
        if max_offset <= 0.0 {
            return;
        }
        self.camera_offset = (self.camera_offset + (py - y) as f32).clamp(0.0, max_offset);
        self.mouse.pressed_point = Some((px, y));
    }

    /// `ComponentList::onMouseWheel`: the next selectable row per notch.
    pub(super) fn mouse_wheel(&mut self, delta: i32) -> bool {
        let n = self.list.entries.len() as i32;
        let mut cursor = (self.list.cursor - delta).clamp(0, (n - 1).max(0));
        while (0..n).contains(&cursor) && !self.list.entries[cursor as usize].data.selectable {
            cursor += if delta > 0 { -1 } else { 1 };
        }
        if (0..n).contains(&cursor) && cursor != self.list.cursor {
            self.list.cursor = cursor;
            self.on_cursor_changed(CursorState::Stopped);
        }
        true
    }
}
