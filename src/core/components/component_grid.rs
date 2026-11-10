//! Port of `es-core/src/components/ComponentGrid.{h,cpp}`.
//!
//! Used to arrange a bunch of components in a spreadsheet-esque grid.
//!
//! Cells hold [`ComponentRef`]s (`std::shared_ptr<GuiComponent>` in ES);
//! ES compares those pointers (`removeEntry`, `setCursorTo`), here the
//! comparison is on the allocation address (`std::ptr::addr_eq`), so it
//! works while a cell is borrowed.

use crate::core::gui_component::{ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer::{self, Vertex};
use crate::core::settings;

/// `namespace GridFlags`.
pub mod grid_flags {
    /// `GridFlags::UpdateType`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum UpdateType {
        /// `UPDATE_ALWAYS`
        Always,
        /// `UPDATE_WHEN_SELECTED`
        WhenSelected,
        /// `UPDATE_NEVER`
        Never,
    }

    // `GridFlags::Border`
    pub const BORDER_NONE: u32 = 0;

    pub const BORDER_TOP: u32 = 1;
    pub const BORDER_BOTTOM: u32 = 2;
    pub const BORDER_LEFT: u32 = 4;
    pub const BORDER_RIGHT: u32 = 8;
}

use grid_flags::*;

/// `ComponentGrid::GridEntry`.
struct GridEntry {
    pos: Vec2i,
    dim: Vec2i,
    component: ComponentRef,
    can_focus: bool,
    resize: bool,
    update_type: UpdateType,
    border: u32,
}

/// Same `std::shared_ptr` target (`a == b` in ES).
fn same_component(a: &ComponentRef, b: &ComponentRef) -> bool {
    std::ptr::addr_eq(std::rc::Rc::as_ptr(a), std::rc::Rc::as_ptr(b))
}

/// `class ComponentGrid`.
pub struct ComponentGrid {
    base: GuiComponentBase,

    row_heights: Vec<f32>,
    col_widths: Vec<f32>,

    lines: Vec<Vertex>,

    grid_size: Vec2i,

    cells: Vec<GridEntry>,

    cursor: Vec2i,

    /// `mSeparatorColor` (Batocera): the menu theme's
    /// `Grid.separatorColor`, else its `Text.separatorColor` (ES's
    /// `0xC6C7C6FF` by default).
    separator_color: u32,
}

impl ComponentGrid {
    /// `ComponentGrid(window, gridDimensions)`.
    pub fn new(grid_dimensions: Vec2i) -> Self {
        assert!(grid_dimensions.x > 0 && grid_dimensions.y > 0);

        Self {
            base: GuiComponentBase::new(),
            row_heights: vec![0.0; grid_dimensions.y as usize],
            col_widths: vec![0.0; grid_dimensions.x as usize],
            lines: Vec::new(),
            grid_size: grid_dimensions,
            cells: Vec::with_capacity((grid_dimensions.x * grid_dimensions.y) as usize),
            cursor: Vec2i::new(0, 0),
            separator_color: super::menu_theme::menu_theme().grid_separator_color,
        }
    }

    /// `getColWidth`.
    pub fn get_col_width(&self, col: i32) -> f32 {
        let size = self.base.size();
        if self.col_widths[col as usize] != 0.0 {
            return self.col_widths[col as usize] * size.x;
        }

        // calculate automatic width
        let mut free_width_perc = 1.0;
        let mut between = 0;
        for &w in &self.col_widths {
            free_width_perc -= w; // if it's 0 it won't do anything
            if w == 0.0 {
                between += 1;
            }
        }

        (free_width_perc * size.x) / between as f32
    }

    /// `getRowHeight`.
    pub fn get_row_height(&self, row: i32) -> f32 {
        let size = self.base.size();
        if self.row_heights[row as usize] != 0.0 {
            return self.row_heights[row as usize] * size.y;
        }

        // calculate automatic height
        let mut free_height_perc = 1.0;
        let mut between = 0;
        for &h in &self.row_heights {
            free_height_perc -= h; // if it's 0 it won't do anything
            if h == 0.0 {
                between += 1;
            }
        }

        (free_height_perc * size.y) / between as f32
    }

    /// `setColWidthPerc(col, width, update = true)`: if update is false,
    /// will not call an onSizeChanged() which triggers a (potentially
    /// costly) repositioning + resizing of every element.
    pub fn set_col_width_perc(&mut self, col: i32, width: f32, update: bool) {
        debug_assert!((0.0..=1.0).contains(&width));
        debug_assert!(col >= 0 && col < self.grid_size.x);
        self.col_widths[col as usize] = width;

        if update {
            self.on_size_changed();
        }
    }

    /// `setRowHeightPerc(row, height, update = true)`: if update is false,
    /// will not call an onSizeChanged() which triggers a (potentially
    /// costly) repositioning + resizing of every element.
    pub fn set_row_height_perc(&mut self, row: i32, height: f32, update: bool) {
        debug_assert!((0.0..=1.0).contains(&height));
        debug_assert!(row >= 0 && row < self.grid_size.y);
        self.row_heights[row as usize] = height;

        if update {
            self.on_size_changed();
        }
    }

    /// `setEntry(comp, pos, canFocus, resize = true)` with ES's defaults
    /// (`size = (1, 1)`, `BORDER_NONE`, `UPDATE_ALWAYS`).
    pub fn set_entry(&mut self, comp: ComponentRef, pos: Vec2i, can_focus: bool, resize: bool) {
        self.set_entry_ex(
            comp,
            pos,
            can_focus,
            resize,
            Vec2i::new(1, 1),
            BORDER_NONE,
            UpdateType::Always,
        );
    }

    /// `setEntry` with every argument.
    #[allow(clippy::too_many_arguments)]
    pub fn set_entry_ex(
        &mut self,
        comp: ComponentRef,
        pos: Vec2i,
        can_focus: bool,
        resize: bool,
        size: Vec2i,
        border: u32,
        update_type: UpdateType,
    ) {
        debug_assert!(
            pos.x >= 0 && pos.x < self.grid_size.x && pos.y >= 0 && pos.y < self.grid_size.y
        );
        debug_assert!(comp.try_borrow().map_or(true, |c| !c.base().has_parent()));

        self.cells.push(GridEntry {
            pos,
            dim: size,
            component: comp.clone(),
            can_focus,
            resize,
            update_type,
            border,
        });

        self.base.add_child(comp);

        // ES quirk: the new cell is already in mCells, so a focusable cell
        // set where the cursor is makes it valid without onCursorMoved
        // (the component is not focused).
        if !self.cursor_valid() && can_focus {
            let orig_cursor = self.cursor;
            self.cursor = pos;
            self.on_cursor_moved(orig_cursor, self.cursor);
        }

        self.update_cell_component(self.cells.len() - 1);
        self.update_separators();
    }

    /// `removeEntry`.
    pub fn remove_entry(&mut self, comp: &ComponentRef) -> bool {
        let Some(i) = self
            .cells
            .iter()
            .position(|c| same_component(&c.component, comp))
        else {
            return false;
        };
        self.base.remove_child(comp);
        self.cells.remove(i);
        true
    }

    /// `updateCellComponent`: update position & size.
    fn update_cell_component(&self, index: usize) {
        let cell = &self.cells[index];

        // size
        let mut size = Vec2::new(0.0, 0.0);
        for x in cell.pos.x..cell.pos.x + cell.dim.x {
            size.x += self.get_col_width(x);
        }
        for y in cell.pos.y..cell.pos.y + cell.dim.y {
            size.y += self.get_row_height(y);
        }

        let mut component = cell.component.borrow_mut();
        if cell.resize {
            component.set_size_v(size);
        }

        // position
        // find top left corner
        let mut pos = Vec3::new(0.0, 0.0, 0.0);
        for x in 0..cell.pos.x {
            pos.x += self.get_col_width(x);
        }
        for y in 0..cell.pos.y {
            pos.y += self.get_row_height(y);
        }

        // center component
        let comp_size = component.get_size();
        pos.x += (size.x - comp_size.x) / 2.0;
        pos.y += (size.y - comp_size.y) / 2.0;

        component.set_position_v(pos);
    }

    /// `updateSeparators`.
    fn update_separators(&mut self) {
        self.lines.clear();

        let color = self.separator_color;
        let draw_all = settings::get_bool("DebugGrid");

        let mut lines = std::mem::take(&mut self.lines);
        let line = |x: f32, y: f32| Vertex::new(Vec2::new(x, y), Vec2::ZERO, color);
        for cell in &self.cells {
            if cell.border == 0 && !draw_all {
                continue;
            }

            // find component position + size
            let mut pos = Vec2::new(0.0, 0.0);
            let mut size = Vec2::new(0.0, 0.0);
            for x in 0..cell.pos.x {
                pos.x += self.get_col_width(x);
            }
            for y in 0..cell.pos.y {
                pos.y += self.get_row_height(y);
            }
            for x in cell.pos.x..cell.pos.x + cell.dim.x {
                size.x += self.get_col_width(x);
            }
            for y in cell.pos.y..cell.pos.y + cell.dim.y {
                size.y += self.get_row_height(y);
            }

            if cell.border & BORDER_TOP != 0 || draw_all {
                lines.push(line(pos.x, pos.y));
                lines.push(line(pos.x + size.x, pos.y));
            }
            if cell.border & BORDER_BOTTOM != 0 || draw_all {
                lines.push(line(pos.x, pos.y + size.y));
                let y = lines[lines.len() - 1].pos.y;
                lines.push(line(pos.x + size.x, y));
            }
            if cell.border & BORDER_LEFT != 0 || draw_all {
                lines.push(line(pos.x, pos.y));
                lines.push(line(pos.x, pos.y + size.y));
            }
            if cell.border & BORDER_RIGHT != 0 || draw_all {
                lines.push(line(pos.x + size.x, pos.y));
                let x = lines[lines.len() - 1].pos.x;
                lines.push(line(x, pos.y + size.y));
            }
        }
        self.lines = lines;
    }

    /// `getCellAt(x, y)`: index of the cell covering `(x, y)`.
    fn get_cell_at(&self, pos: Vec2i) -> Option<usize> {
        debug_assert!(
            pos.x >= 0 && pos.x < self.grid_size.x && pos.y >= 0 && pos.y < self.grid_size.y
        );

        self.cells.iter().position(|c| {
            let xmin = c.pos.x;
            let xmax = xmin + c.dim.x;
            let ymin = c.pos.y;
            let ymax = ymin + c.dim.y;

            pos.x >= xmin && pos.y >= ymin && pos.x < xmax && pos.y < ymax
        })
    }

    /// `resetCursor`.
    pub fn reset_cursor(&mut self) {
        if self.cells.is_empty() {
            return;
        }

        if let Some(pos) = self.cells.iter().find(|c| c.can_focus).map(|c| c.pos) {
            let orig_cursor = self.cursor;
            self.cursor = pos;
            self.on_cursor_moved(orig_cursor, self.cursor);
        }
    }

    /// `cursorValid`.
    pub fn cursor_valid(&self) -> bool {
        self.get_cell_at(self.cursor)
            .is_some_and(|i| self.cells[i].can_focus)
    }

    /// `moveCursor`.
    pub fn move_cursor(&mut self, dir: Vec2i) -> bool {
        debug_assert!(dir.x != 0 || dir.y != 0);

        let orig_cursor = self.cursor;

        let current_cursor_entry = self.get_cell_at(self.cursor);

        let search_axis = Vec2i::new(i32::from(dir.x == 0), i32::from(dir.y == 0));

        let in_bounds = |c: Vec2i, g: Vec2i| c.x >= 0 && c.y >= 0 && c.x < g.x && c.y < g.y;

        while in_bounds(self.cursor, self.grid_size) {
            self.cursor = Vec2i::new(self.cursor.x + dir.x, self.cursor.y + dir.y);

            let cur_dir_pos = self.cursor;

            //spread out on search axis+
            while in_bounds(self.cursor, self.grid_size) {
                let cursor_entry = self.get_cell_at(self.cursor);
                if let Some(e) = cursor_entry
                    && self.cells[e].can_focus
                    && cursor_entry != current_cursor_entry
                {
                    self.on_cursor_moved(orig_cursor, self.cursor);
                    return true;
                }

                self.cursor =
                    Vec2i::new(self.cursor.x + search_axis.x, self.cursor.y + search_axis.y);
            }

            //now again on search axis-
            self.cursor = cur_dir_pos;
            while in_bounds(self.cursor, self.grid_size) {
                let cursor_entry = self.get_cell_at(self.cursor);
                if let Some(e) = cursor_entry
                    && self.cells[e].can_focus
                    && cursor_entry != current_cursor_entry
                {
                    self.on_cursor_moved(orig_cursor, self.cursor);
                    return true;
                }

                self.cursor =
                    Vec2i::new(self.cursor.x - search_axis.x, self.cursor.y - search_axis.y);
            }

            self.cursor = cur_dir_pos;
        }

        //failed to find another focusable element in this direction
        self.cursor = orig_cursor;
        false
    }

    /// `setCursorTo`.
    pub fn set_cursor_to(&mut self, comp: &ComponentRef) {
        if let Some(pos) = self
            .cells
            .iter()
            .find(|c| same_component(&c.component, comp))
            .map(|c| c.pos)
        {
            let old_cursor = self.cursor;
            self.cursor = pos;
            self.on_cursor_moved(old_cursor, self.cursor);
            return;
        }

        // component not found!!
        debug_assert!(false, "ComponentGrid::setCursorTo: component not found");
    }

    /// `getSelectedComponent`.
    pub fn get_selected_component(&self) -> Option<ComponentRef> {
        self.get_cell_at(self.cursor)
            .map(|i| self.cells[i].component.clone())
    }

    /// `onCursorMoved`.
    fn on_cursor_moved(&mut self, from: Vec2i, to: Vec2i) {
        if let Some(cell) = self.get_cell_at(from) {
            self.cells[cell].component.borrow_mut().on_focus_lost();
        }

        if let Some(cell) = self.get_cell_at(to) {
            self.cells[cell].component.borrow_mut().on_focus_gained();
        }

        self.update_help_prompts();
    }

    /// `mGridSize`.
    pub fn grid_size(&self) -> Vec2i {
        self.grid_size
    }

    /// `mCursor`.
    pub fn cursor(&self) -> Vec2i {
        self.cursor
    }

    /// `mLines`: the cell separators (two vertices per line).
    #[cfg(test)]
    pub fn lines(&self) -> &[Vertex] {
        &self.lines
    }
}

impl GuiComponent for ComponentGrid {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        for i in 0..self.cells.len() {
            self.update_cell_component(i);
        }

        self.update_separators();
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if let Some(cursor_entry) = self.get_cell_at(self.cursor)
            && self.cells[cursor_entry]
                .component
                .borrow_mut()
                .input(config, input)
        {
            return true;
        }

        if input.value == 0 {
            return false;
        }

        if config.is_mapped_like("down", input) {
            return self.move_cursor(Vec2i::new(0, 1));
        }
        if config.is_mapped_like("up", input) {
            return self.move_cursor(Vec2i::new(0, -1));
        }
        if config.is_mapped_like("left", input) {
            return self.move_cursor(Vec2i::new(-1, 0));
        }
        if config.is_mapped_like("right", input) {
            return self.move_cursor(Vec2i::new(1, 0));
        }

        false
    }

    fn on_focus_lost(&mut self) {
        if let Some(cursor_entry) = self.get_cell_at(self.cursor) {
            self.cells[cursor_entry]
                .component
                .borrow_mut()
                .on_focus_lost();
        }
    }

    fn on_focus_gained(&mut self) {
        if let Some(cursor_entry) = self.get_cell_at(self.cursor) {
            self.cells[cursor_entry]
                .component
                .borrow_mut()
                .on_focus_gained();
        }
    }

    fn update(&mut self, delta_time: i32) {
        // update ALL THE THINGS
        let cursor_entry = self.get_cell_at(self.cursor);
        for (i, cell) in self.cells.iter().enumerate() {
            if cell.update_type == UpdateType::Always
                || (cell.update_type == UpdateType::WhenSelected && cursor_entry == Some(i))
            {
                cell.component.borrow_mut().update(delta_time);
            }
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();

        self.base.render_children(&trans);

        // draw cell separators
        if !self.lines.is_empty() {
            renderer::set_matrix(&trans);
            renderer::bind_texture(None);
            renderer::draw_lines(&self.lines);
        }
    }

    fn text_input(&mut self, text: &str) {
        if let Some(selected_entry) = self.get_cell_at(self.cursor) {
            let cell = &self.cells[selected_entry];
            if cell.can_focus {
                cell.component.borrow_mut().text_input(text);
            }
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = Vec::new();
        if let Some(e) = self.get_cell_at(self.cursor) {
            prompts = self.cells[e].component.borrow_mut().get_help_prompts();
        }

        let mut can_scroll_vert = self.grid_size.y > 1;
        let mut can_scroll_horiz = self.grid_size.x > 1;
        for (button, _) in &prompts {
            if button == "up/down/left/right" {
                can_scroll_horiz = false;
                can_scroll_vert = false;
                break;
            } else if button == "up/down" {
                can_scroll_vert = false;
            } else if button == "left/right" {
                can_scroll_horiz = false;
            }
        }

        if can_scroll_horiz && can_scroll_vert {
            prompts.push(("up/down/left/right".to_owned(), "choose".to_owned()));
        } else if can_scroll_horiz {
            prompts.push(("left/right".to_owned(), "choose".to_owned()));
        } else if can_scroll_vert {
            prompts.push(("up/down".to_owned(), "choose".to_owned()));
        }

        prompts
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::core::backend::keycodes::{SDLK_DOWN, SDLK_LEFT, SDLK_RIGHT, SDLK_UP};
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::gui_component::{self, BasicComponent};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    /// A focusable probe recording focus changes and updates.
    #[derive(Default)]
    struct Probe {
        base: GuiComponentBase,
        focused: bool,
        updates: i32,
        consume: bool,
        prompts: Vec<HelpPrompt>,
        text: String,
    }

    impl GuiComponent for Probe {
        fn base(&self) -> &GuiComponentBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut GuiComponentBase {
            &mut self.base
        }
        fn on_focus_gained(&mut self) {
            self.focused = true;
        }
        fn on_focus_lost(&mut self) {
            self.focused = false;
        }
        fn update(&mut self, _delta_time: i32) {
            self.updates += 1;
        }
        fn input(&mut self, _config: &InputConfig, _input: Input) -> bool {
            self.consume
        }
        fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
            self.prompts.clone()
        }
        fn text_input(&mut self, text: &str) {
            self.text.push_str(text);
        }
    }

    fn probe() -> Rc<RefCell<Probe>> {
        gui_component::make(Probe::default())
    }

    fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        for (name, id) in [
            ("up", SDLK_UP),
            ("down", SDLK_DOWN),
            ("left", SDLK_LEFT),
            ("right", SDLK_RIGHT),
        ] {
            c.map_input(
                name,
                Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true),
            );
        }
        c
    }

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true)
    }

    #[test]
    fn auto_sizes_share_the_free_space() {
        let _lock = crate::core::test_lock::lock();
        let mut grid = ComponentGrid::new(Vec2i::new(4, 2));
        grid.set_size(200.0, 100.0);
        grid.set_col_width_perc(0, 0.25, true);
        grid.set_row_height_perc(1, 0.3, true);
        assert_eq!(grid.get_col_width(0), 50.0);
        assert_eq!(grid.get_col_width(1), 50.0);
        assert!((grid.get_row_height(0) - 70.0).abs() < 1e-4);

        let c = gui_component::make(BasicComponent::default());
        grid.set_entry(c.clone(), Vec2i::new(2, 1), false, true);
        assert_eq!(c.borrow().get_size().x, 50.0);
        assert!((c.borrow().get_size().y - 30.0).abs() < 1e-4);
        assert!((c.borrow().get_position().y - 70.0).abs() < 1e-4);
        assert_eq!(c.borrow().get_position().x, 100.0);

        // spanning cells, not resized: centered in the span
        let d = gui_component::make(BasicComponent::default());
        d.borrow_mut().set_size(10.0, 10.0);
        grid.set_entry_ex(
            d.clone(),
            Vec2i::new(0, 0),
            false,
            false,
            Vec2i::new(2, 1),
            BORDER_NONE,
            UpdateType::Always,
        );
        assert_eq!(d.borrow().get_size(), Vec2::new(10.0, 10.0));
        assert_eq!(d.borrow().get_position().x, 45.0);
        assert!((d.borrow().get_position().y - 30.0).abs() < 1e-4);
    }

    #[test]
    fn navigation_skips_non_focusable_cells_and_spreads() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut grid = ComponentGrid::new(Vec2i::new(3, 3));
        grid.set_size(300.0, 300.0);
        let a = probe();
        let b = probe();
        let c = probe();
        let label = probe();
        grid.set_entry(label.clone(), Vec2i::new(1, 0), false, true);
        // ES quirk: a focusable cell set where the cursor already is makes
        // the cursor valid without an onCursorMoved (no focus)
        grid.set_entry(a.clone(), Vec2i::new(0, 0), true, true);
        assert_eq!(grid.cursor(), Vec2i::new(0, 0));
        assert!(!a.borrow().focused);
        grid.on_focus_gained();
        assert!(a.borrow().focused);
        grid.set_entry(b.clone(), Vec2i::new(2, 0), true, true);
        assert_eq!(grid.cursor(), Vec2i::new(0, 0));
        grid.set_entry(c.clone(), Vec2i::new(1, 2), true, true);

        let cfg = keyboard();
        // right: (1, 0) is the non-focusable label, the search spreads down
        // column 1 before going further right, and finds c
        assert!(grid.input(&cfg, key(SDLK_RIGHT, 1)));
        assert_eq!(grid.cursor(), Vec2i::new(1, 2));
        assert!(!a.borrow().focused);
        assert!(c.borrow().focused);
        // right from c: column 2 spreads down (nothing) then up to b
        assert!(grid.input(&cfg, key(SDLK_RIGHT, 1)));
        assert_eq!(grid.cursor(), Vec2i::new(2, 0));
        assert!(!c.borrow().focused);
        assert!(b.borrow().focused);
        // right again: nothing
        assert!(!grid.input(&cfg, key(SDLK_RIGHT, 1)));
        assert_eq!(grid.cursor(), Vec2i::new(2, 0));
        // down: row 1 is empty, row 2 spreads on x+ (out), then x- finds (1, 2)
        assert!(grid.input(&cfg, key(SDLK_DOWN, 1)));
        assert_eq!(grid.cursor(), Vec2i::new(1, 2));
        assert!(c.borrow().focused);
        // releases do nothing
        assert!(!grid.input(&cfg, key(SDLK_UP, 0)));
        // up: row 1 empty; row 0 spreads x+ from (1, 0): label no, (2, 0) yes
        assert!(grid.input(&cfg, key(SDLK_UP, 1)));
        assert_eq!(grid.cursor(), Vec2i::new(2, 0));

        // the cursor cell gets the input first
        b.borrow_mut().consume = true;
        assert!(grid.input(&cfg, key(SDLK_LEFT, 1)));
        assert_eq!(grid.cursor(), Vec2i::new(2, 0));

        grid.reset_cursor();
        assert_eq!(grid.cursor(), Vec2i::new(0, 0));
        let cc: ComponentRef = c.clone();
        grid.set_cursor_to(&cc);
        assert_eq!(grid.cursor(), Vec2i::new(1, 2));
        assert!(c.borrow().focused);
        grid.on_focus_lost();
        assert!(!c.borrow().focused);
        grid.on_focus_gained();
        assert!(c.borrow().focused);
        let sel = grid.get_selected_component().unwrap();
        assert!(same_component(&sel, &cc));

        grid.text_input("x");
        assert_eq!(c.borrow().text, "x");
    }

    #[test]
    fn spanning_cell_is_not_reselected() {
        let _lock = crate::core::test_lock::lock();
        let mut grid = ComponentGrid::new(Vec2i::new(3, 1));
        grid.set_size(300.0, 100.0);
        let wide = probe();
        grid.set_entry_ex(
            wide.clone(),
            Vec2i::new(0, 0),
            true,
            true,
            Vec2i::new(2, 1),
            BORDER_NONE,
            UpdateType::Always,
        );
        // moving right from (0,0) lands in (1,0), still the same cell
        assert!(!grid.move_cursor(Vec2i::new(1, 0)));
        assert_eq!(grid.cursor(), Vec2i::new(0, 0));
        let other = probe();
        grid.set_entry(other.clone(), Vec2i::new(2, 0), true, true);
        assert!(grid.move_cursor(Vec2i::new(1, 0)));
        assert_eq!(grid.cursor(), Vec2i::new(2, 0));
    }

    #[test]
    fn update_types_and_remove_entry() {
        let _lock = crate::core::test_lock::lock();
        let mut grid = ComponentGrid::new(Vec2i::new(3, 1));
        let always = probe();
        let selected = probe();
        let never = probe();
        grid.set_entry_ex(
            always.clone(),
            Vec2i::new(0, 0),
            true,
            true,
            Vec2i::new(1, 1),
            BORDER_NONE,
            UpdateType::Always,
        );
        grid.set_entry_ex(
            selected.clone(),
            Vec2i::new(1, 0),
            true,
            true,
            Vec2i::new(1, 1),
            BORDER_NONE,
            UpdateType::WhenSelected,
        );
        grid.set_entry_ex(
            never.clone(),
            Vec2i::new(2, 0),
            true,
            true,
            Vec2i::new(1, 1),
            BORDER_NONE,
            UpdateType::Never,
        );
        grid.update(16);
        assert_eq!(
            (
                always.borrow().updates,
                selected.borrow().updates,
                never.borrow().updates
            ),
            (1, 0, 0)
        );
        grid.move_cursor(Vec2i::new(1, 0));
        grid.update(16);
        assert_eq!(
            (
                always.borrow().updates,
                selected.borrow().updates,
                never.borrow().updates
            ),
            (2, 1, 0)
        );

        let n: ComponentRef = never.clone();
        assert!(grid.remove_entry(&n));
        assert!(!grid.remove_entry(&n));
        assert_eq!(grid.base().get_child_count(), 2);
        assert!(!never.borrow().base().has_parent());
    }

    #[test]
    fn help_prompts_add_the_free_directions() {
        let _lock = crate::core::test_lock::lock();
        let mut grid = ComponentGrid::new(Vec2i::new(2, 2));
        let a = probe();
        grid.set_entry(a.clone(), Vec2i::new(0, 0), true, true);
        assert_eq!(
            grid.get_help_prompts(),
            vec![("up/down/left/right".to_owned(), "choose".to_owned())]
        );
        a.borrow_mut().prompts = vec![("up/down".into(), "x".into())];
        assert_eq!(
            grid.get_help_prompts(),
            vec![
                ("up/down".into(), "x".into()),
                ("left/right".into(), "choose".into())
            ]
        );
        let mut row = ComponentGrid::new(Vec2i::new(1, 3));
        assert_eq!(
            row.get_help_prompts(),
            vec![("up/down".into(), "choose".into())]
        );
        let mut one = ComponentGrid::new(Vec2i::new(1, 1));
        assert!(one.get_help_prompts().is_empty());
    }

    #[test]
    fn borders_and_debug_grid_lines() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(640, 480);
        let mut grid = ComponentGrid::new(Vec2i::new(2, 1));
        grid.set_size(100.0, 50.0);
        let a = probe();
        grid.set_entry_ex(
            a,
            Vec2i::new(1, 0),
            false,
            true,
            Vec2i::new(1, 1),
            BORDER_TOP | BORDER_RIGHT,
            UpdateType::Always,
        );
        let v = |x: f32, y: f32| Vertex::new(Vec2::new(x, y), Vec2::ZERO, 0xC6C7C6FF);
        assert_eq!(
            grid.lines(),
            &[v(50.0, 0.0), v(100.0, 0.0), v(100.0, 0.0), v(100.0, 50.0)]
        );
        grid.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].kind, renderer::Primitive::Lines);

        // DebugGrid: all four sides of every cell
        settings::set_bool("DebugGrid", true);
        grid.set_entry(probe(), Vec2i::new(0, 0), false, true);
        settings::set_bool("DebugGrid", false);
        assert_eq!(grid.lines().len(), 16);
        assert_eq!(&grid.lines()[8..10], &[v(0.0, 0.0), v(50.0, 0.0)]);
        assert_eq!(&grid.lines()[10..12], &[v(0.0, 50.0), v(50.0, 50.0)]);
        // the next layout without DebugGrid keeps only the borders
        grid.on_size_changed();
        assert_eq!(grid.lines().len(), 4);
    }
}
