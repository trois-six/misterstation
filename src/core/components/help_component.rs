//! Port of `es-core/src/components/HelpComponent.{h,cpp}`.
//!
//! ES lays the prompts out with a `ComponentGrid`. `ComponentGrid` is ported
//! in a later wave, so [`CellGrid`] reproduces the part of it the help bar
//! and `BusyComponent` use (column/row percentages, centered cells,
//! `DebugGrid` separators, update/render/input routing) with ES's exact
//! arithmetic. Replace it with `ComponentGrid` once that port lands.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::image_component::ImageComponent;
use super::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{self, Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer::{self, Vertex};
use crate::core::resources::font::Alignment;
use crate::core::resources::resource_manager;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::settings;
use crate::core::utils::string_util;

#[allow(dead_code)]
const OFFSET_X: i32 = 12; // move the entire thing right by this amount (px)
#[allow(dead_code)]
const OFFSET_Y: i32 = 12; // move the entire thing up by this amount (px)

const ICON_TEXT_SPACING: f32 = 8.0; // space between [icon] and [text] (px)
const ENTRY_SPACING: f32 = 16.0; // space between [text] and next [icon] (px)

/// `ICON_PATH_MAP`.
const ICON_PATH_MAP: &[(&str, &str)] = &[
    ("up/down", ":/help/dpad_updown.svg"),
    ("left/right", ":/help/dpad_leftright.svg"),
    ("up/down/left/right", ":/help/dpad_all.svg"),
    ("a", ":/help/button_a.svg"),
    ("b", ":/help/button_b.svg"),
    ("x", ":/help/button_x.svg"),
    ("y", ":/help/button_y.svg"),
    ("l", ":/help/button_l.svg"),
    ("r", ":/help/button_r.svg"),
    ("lr", ":/help/button_lr.svg"),
    ("start", ":/help/button_start.svg"),
    ("select", ":/help/button_select.svg"),
];

// ---------------------------------------------------------------------------
// CellGrid: the subset of ComponentGrid used by HelpComponent and
// BusyComponent.

/// `ComponentGrid::GridEntry` with `dim = (1, 1)`, `canFocus = false`,
/// `updateType = UPDATE_ALWAYS` and `border = BORDER_NONE`.
struct GridEntry {
    pos: Vec2i,
    dim: Vec2i,
    component: ComponentRef,
    resize: bool,
}

/// A `ComponentGrid` without focusable cells (see the module docs).
pub struct CellGrid {
    base: GuiComponentBase,
    grid_size: Vec2i,
    cells: Vec<GridEntry>,
    col_widths: Vec<f32>,
    row_heights: Vec<f32>,
    lines: Vec<Vertex>,
    /// `mCursor`: never moves (no cell can take the focus).
    cursor: Vec2i,
}

impl CellGrid {
    /// `ComponentGrid(window, gridDimensions)`.
    pub fn new(grid_dimensions: Vec2i) -> Self {
        assert!(grid_dimensions.x > 0 && grid_dimensions.y > 0);
        Self {
            base: GuiComponentBase::new(),
            grid_size: grid_dimensions,
            cells: Vec::with_capacity((grid_dimensions.x * grid_dimensions.y) as usize),
            col_widths: vec![0.0; grid_dimensions.x as usize],
            row_heights: vec![0.0; grid_dimensions.y as usize],
            lines: Vec::new(),
            cursor: Vec2i::new(0, 0),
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

    /// `setColWidthPerc`: if update is false, will not call an
    /// onSizeChanged() which triggers a (potentially costly) repositioning
    /// + resizing of every element.
    pub fn set_col_width_perc(&mut self, col: i32, width: f32, update: bool) {
        debug_assert!((0.0..=1.0).contains(&width));
        debug_assert!(col >= 0 && col < self.grid_size.x);
        self.col_widths[col as usize] = width;

        if update {
            self.on_size_changed();
        }
    }

    /// `setRowHeightPerc`.
    pub fn set_row_height_perc(&mut self, row: i32, height: f32, update: bool) {
        debug_assert!((0.0..=1.0).contains(&height));
        debug_assert!(row >= 0 && row < self.grid_size.y);
        self.row_heights[row as usize] = height;

        if update {
            self.on_size_changed();
        }
    }

    /// `setEntry(comp, pos, canFocus = false, resize)`.
    pub fn set_entry(&mut self, comp: ComponentRef, pos: Vec2i, resize: bool) {
        debug_assert!(
            pos.x >= 0 && pos.x < self.grid_size.x && pos.y >= 0 && pos.y < self.grid_size.y
        );

        self.cells.push(GridEntry {
            pos,
            dim: Vec2i::new(1, 1),
            component: comp.clone(),
            resize,
        });

        self.base.add_child(comp);

        self.update_cell_component(self.cells.len() - 1);
        self.update_separators();
    }

    /// `updateCellComponent`.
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

    /// `updateSeparators`: only `DebugGrid` draws lines (no cell has a
    /// border).
    fn update_separators(&mut self) {
        self.lines.clear();

        let color = 0xC6C7C6FF;
        let draw_all = settings::get_bool("DebugGrid");
        if !draw_all {
            return;
        }

        for cell in &self.cells {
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

            let line = |x: f32, y: f32| Vertex::new(Vec2::new(x, y), Vec2::ZERO, color);
            // top
            self.lines.push(line(pos.x, pos.y));
            self.lines.push(line(pos.x + size.x, pos.y));
            // bottom
            self.lines.push(line(pos.x, pos.y + size.y));
            self.lines.push(line(pos.x + size.x, pos.y + size.y));
            // left
            self.lines.push(line(pos.x, pos.y));
            self.lines.push(line(pos.x, pos.y + size.y));
            // right
            self.lines.push(line(pos.x + size.x, pos.y));
            self.lines.push(line(pos.x + size.x, pos.y + size.y));
        }
    }

    /// `getCellAt`.
    fn get_cell_at(&self, pos: Vec2i) -> Option<&GridEntry> {
        self.cells.iter().find(|c| {
            pos.x >= c.pos.x
                && pos.y >= c.pos.y
                && pos.x < c.pos.x + c.dim.x
                && pos.y < c.pos.y + c.dim.y
        })
    }
}

impl GuiComponent for CellGrid {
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

    /// `ComponentGrid::input`: the cursor cell, then cursor moves, which
    /// never succeed without focusable cells.
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if let Some(cell) = self.get_cell_at(self.cursor) {
            if cell.component.borrow_mut().input(config, input) {
                return true;
            }
        }
        false
    }

    /// `ComponentGrid::update`: update ALL THE THINGS (every cell is
    /// `UPDATE_ALWAYS`).
    fn update(&mut self, delta_time: i32) {
        for cell in &self.cells {
            cell.component.borrow_mut().update(delta_time);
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

    fn on_focus_lost(&mut self) {
        if let Some(cell) = self.get_cell_at(self.cursor) {
            cell.component.borrow_mut().on_focus_lost();
        }
    }

    fn on_focus_gained(&mut self) {
        if let Some(cell) = self.get_cell_at(self.cursor) {
            cell.component.borrow_mut().on_focus_gained();
        }
    }
}

// ---------------------------------------------------------------------------

/// `class HelpComponent`.
pub struct HelpComponent {
    base: GuiComponentBase,
    icon_cache: BTreeMap<String, Rc<TextureResource>>,
    grid: Option<Rc<RefCell<CellGrid>>>,
    prompts: Vec<HelpPrompt>,
    style: HelpStyle,
}

impl Default for HelpComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl HelpComponent {
    /// `HelpComponent(window)`.
    pub fn new() -> Self {
        Self {
            base: GuiComponentBase::new(),
            icon_cache: BTreeMap::new(),
            grid: None,
            prompts: Vec::new(),
            style: HelpStyle::new(),
        }
    }

    /// `clearPrompts`.
    pub fn clear_prompts(&mut self) {
        self.prompts.clear();
        self.update_grid();
    }

    /// `setPrompts`.
    pub fn set_prompts(&mut self, prompts: &[HelpPrompt]) {
        self.prompts = prompts.to_vec();
        self.update_grid();
    }

    /// `setStyle`.
    pub fn set_style(&mut self, style: &HelpStyle) {
        self.style = style.clone();
        self.update_grid();
    }

    /// The prompts shown.
    pub fn prompts(&self) -> &[HelpPrompt] {
        &self.prompts
    }

    /// `mGrid`.
    pub fn grid(&self) -> Option<&Rc<RefCell<CellGrid>>> {
        self.grid.as_ref()
    }

    /// `updateGrid`.
    fn update_grid(&mut self) {
        if !settings::get_bool("ShowHelpPrompts") || self.prompts.is_empty() {
            self.grid = None;
            return;
        }

        // ES dereferences a null font here (FONT_SIZE_SMALL == 0); no grid
        // instead.
        let Some(font) = self.style.font.clone() else {
            log::error!("HelpComponent: no help font");
            self.grid = None;
            return;
        };

        let mut grid = CellGrid::new(Vec2i::new(self.prompts.len() as i32 * 4, 1));
        // [icon] [spacer1] [text] [spacer2]

        let mut icons = Vec::with_capacity(self.prompts.len());
        let mut labels = Vec::with_capacity(self.prompts.len());

        let mut width = 0.0;
        let height = math::round(font.get_letter_height() * 1.25);
        let prompts = std::mem::take(&mut self.prompts);
        for (button, action) in &prompts {
            let icon = gui_component::make(ImageComponent::new());
            {
                let texture = self.get_icon_texture(button);
                let mut icon = icon.borrow_mut();
                icon.set_image_texture(texture);
                icon.set_color_shift(self.style.icon_color);
                icon.set_resize(0.0, height);
            }

            let lbl = gui_component::make(TextComponent::with_text(
                &string_util::to_upper(action),
                font.clone(),
                self.style.text_color,
                Alignment::Left,
            ));

            width += icon.borrow().get_size().x
                + lbl.borrow().get_size().x
                + ICON_TEXT_SPACING
                + ENTRY_SPACING;

            icons.push(icon);
            labels.push(lbl);
        }
        self.prompts = prompts;

        grid.set_size(width, height);
        for (i, (icon, label)) in icons.into_iter().zip(labels).enumerate() {
            let col = i as i32 * 4;
            let icon_width = icon.borrow().get_size().x;
            let label_width = label.borrow().get_size().x;
            grid.set_col_width_perc(col, icon_width / width, true);
            grid.set_col_width_perc(col + 1, ICON_TEXT_SPACING / width, true);
            grid.set_col_width_perc(col + 2, label_width / width, true);

            grid.set_entry(icon, Vec2i::new(col, 0), false);
            grid.set_entry(label, Vec2i::new(col + 2, 0), false);
        }

        grid.set_position_v(Vec3::new(self.style.position.x, self.style.position.y, 0.0));
        //mGrid->setPosition(OFFSET_X, Renderer::getScreenHeight() - mGrid->getSize().y() - OFFSET_Y);
        grid.set_origin_v(self.style.origin);

        self.grid = Some(gui_component::make(grid));
    }

    /// `getIconTexture`.
    fn get_icon_texture(&mut self, name: &str) -> Option<Rc<TextureResource>> {
        if let Some(tex) = self.icon_cache.get(name) {
            return Some(tex.clone());
        }

        let Some(&(_, path)) = ICON_PATH_MAP.iter().find(|(n, _)| *n == name) else {
            log::error!("Unknown help icon \"{name}\"!");
            return None;
        };
        if !resource_manager::file_exists(path) {
            log::error!("Help icon \"{name}\" - corresponding image file \"{path}\" misisng!");
            return None;
        }

        let tex = TextureResource::get(path, false, false, true, true);
        self.icon_cache.insert(name.to_owned(), tex.clone());
        Some(tex)
    }
}

impl GuiComponent for HelpComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn set_opacity(&mut self, opacity: u8) {
        // GuiComponent::setOpacity
        self.base.opacity = opacity;
        for c in &self.base.children {
            c.borrow_mut().set_opacity(opacity);
        }

        // ES dereferences a null mGrid when there are no prompts.
        if let Some(grid) = &self.grid {
            let grid = grid.borrow();
            for i in 0..grid.base().get_child_count() {
                grid.base().get_child(i).borrow_mut().set_opacity(opacity);
            }
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();

        if let Some(grid) = &self.grid {
            grid.borrow_mut().render(&trans);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;

    fn p(a: &str, b: &str) -> HelpPrompt {
        (a.to_owned(), b.to_owned())
    }

    #[test]
    fn grid_columns_follow_es_layout() {
        let _lock = test_util::settings_lock();
        let mut help = HelpComponent::new();
        let mut style = HelpStyle::new();
        style.font = Some(crate::core::resources::font::Font::get(
            25,
            crate::core::resources::font::FONT_PATH_REGULAR,
        ));
        style.position = Vec2::new(10.0, 600.0);
        style.origin = Vec2::new(0.0, 0.5);
        help.set_style(&style);
        assert!(help.grid().is_none());

        help.set_prompts(&[p("a", "launch"), p("b", "back")]);
        let grid = help.grid().unwrap().clone();
        let grid = grid.borrow();
        assert_eq!(grid.grid_size, Vec2i::new(8, 1));
        assert_eq!(grid.base().get_child_count(), 4);

        let font = style.font.clone().unwrap();
        let height = math::round(font.get_letter_height() * 1.25);
        assert_eq!(grid.get_size().y, height);

        let size = |i: usize| grid.base().get_child(i).borrow().get_size();
        let pos = |i: usize| grid.base().get_child(i).borrow().get_position();
        // icon: square svg resized to the row height
        assert_eq!(size(0).y, height);
        // label: one line of the help font
        assert_eq!(size(1), font.size_text("LAUNCH", 1.5));
        let width = size(0).x + size(1).x + size(2).x + size(3).x + 2.0 * (8.0 + 16.0);
        assert!((grid.get_size().x - width).abs() < 1e-3);

        // [icon][8][text][16][icon][8][text][16], each centered in its cell
        assert!((pos(0).x - 0.0).abs() < 1e-3);
        assert!((pos(1).x - (size(0).x + 8.0)).abs() < 1e-3);
        assert!((pos(2).x - (size(0).x + 8.0 + size(1).x + 16.0)).abs() < 1e-3);
        assert!((pos(1).y - (height - size(1).y) / 2.0).abs() < 1e-3);

        assert_eq!(grid.get_position(), Vec3::new(10.0, 600.0, 0.0));
        assert_eq!(grid.get_origin(), Vec2::new(0.0, 0.5));
    }

    #[test]
    fn icons_are_cached_and_unknown_icons_have_no_texture() {
        let _lock = test_util::settings_lock();
        let mut help = HelpComponent::new();
        let a1 = help.get_icon_texture("a").unwrap();
        let a2 = help.get_icon_texture("a").unwrap();
        assert!(Rc::ptr_eq(&a1, &a2));
        assert!(help.get_icon_texture("hotkey").is_none());

        help.set_prompts(&[p("hotkey", "x")]);
        let grid = help.grid().unwrap().clone();
        let icon_size = grid.borrow().base().get_child(0).borrow().get_size();
        assert_eq!(icon_size, Vec2::ZERO);
    }

    #[test]
    fn show_help_prompts_off_means_no_grid() {
        let _lock = test_util::settings_lock();
        settings::set_bool("ShowHelpPrompts", false);
        let mut help = HelpComponent::new();
        help.set_prompts(&[p("a", "ok")]);
        assert!(help.grid().is_none());
        settings::set_bool("ShowHelpPrompts", true);
        help.clear_prompts();
        assert!(help.grid().is_none());
        // no grid: setOpacity must not crash
        help.set_opacity(10);
    }

    #[test]
    fn cell_grid_auto_columns_share_the_free_width() {
        let mut grid = CellGrid::new(Vec2i::new(4, 2));
        grid.set_size(200.0, 100.0);
        grid.set_col_width_perc(0, 0.25, true);
        grid.set_row_height_perc(1, 0.3, true);
        assert_eq!(grid.get_col_width(0), 50.0);
        assert_eq!(grid.get_col_width(1), 50.0);
        assert!((grid.get_row_height(0) - 70.0).abs() < 1e-4);

        let c = gui_component::make(gui_component::BasicComponent::default());
        grid.set_entry(c.clone(), Vec2i::new(2, 1), true);
        assert_eq!(c.borrow().get_size().x, 50.0);
        assert!((c.borrow().get_size().y - 30.0).abs() < 1e-4);
        assert!((c.borrow().get_position().y - 70.0).abs() < 1e-4);
        assert_eq!(c.borrow().get_position().x, 100.0);
    }
}
