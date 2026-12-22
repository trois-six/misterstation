//! The groups of an image grid (Batocera's `groupBy`, `groupBands` and
//! `sortBy`, upstream 03b7455a, dcb152c7, df9d7ea1, 3f364cd4 and c61a936c):
//! the entries ordered by group ([`order`]), a header above each group, or
//! one row per group that scrolls sideways (bands).
//!
//! A grid whose theme sets neither `groupBy` nor `sortBy` has no
//! [`Arrangement`] and keeps ES's code: its cost is one test per call.
//!
//! Batocera gives every entry its own tile; the grid here keeps ES's fixed
//! set of tiles. With groups they form a ring: the entry at row `r`,
//! column `c` is shown by the tile `(r mod rows) * cols + (c mod cols)`, so
//! that scrolling loads only the tiles that enter the window, and a frame
//! in which the window does not change costs two binary searches.

use std::ops::Range;

use super::order::{self, OrderRules};
use super::{
    CAMERA_ANIMATION_SLOT, Cell, ComponentRef, CursorState, EXTRAITEMS, GuiComponent,
    IListComponent, ImageGridComponent, ImageGridObject, LambdaAnimation, MAX_GRID_DIMENSION, Rc,
    ThemeData, ThemeElement, Transform, Vec2, Vec3, Vec4, math, theme_ext, theme_flags,
};
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component;
use crate::core::resources::font::Alignment;
use crate::core::theme_data::{BindingSource, BoundValue};
use crate::core::utils::string_util;

/// The animation slot of a band's scroll.
pub(super) const BAND_ANIMATION_SLOT: usize = 3;

/// `struct ImageGridGroup`: consecutive entries with the same value.
struct Group {
    label: String,
    /// The group's first entry and their number.
    first: i32,
    count: i32,
    /// The top of the header (before the padding and the camera).
    y: f32,
    /// Bands: the first visible column.
    scroll_col: i32,
    /// The header, made when it is first drawn.
    header: Option<ComponentRef>,
}

/// What `computeLayout` finds.
#[derive(Default)]
struct Layout {
    groups: Vec<Group>,
    /// The column and row of each entry.
    cells: Vec<(i32, usize)>,
    /// The top of each row.
    row_top: Vec<f32>,
    /// What to show with each row: the header for a group's first one.
    row_reveal: Vec<f32>,
    /// The first entry of each row.
    row_first: Vec<i32>,
}

impl Layout {
    /// `computeLayout`: `keys`: the group of each entry, in order; `cols`:
    /// the columns of a row, `None` with bands (a row per group).
    fn new(
        keys: Vec<String>,
        cols: Option<i32>,
        row_height: f32,
        header: f32,
        spacing: f32,
    ) -> Self {
        let mut l = Self::default();
        l.cells.reserve(keys.len());
        let mut col = 0;
        let mut y = 0.0;
        for (i, key) in keys.into_iter().enumerate() {
            let i = math::to_i32(i);
            let mut reveal = None;
            if l.groups.last().is_none_or(|g| g.label != key) {
                // finishes the last (partial) row of the previous group
                if col != 0 {
                    col = 0;
                    y += row_height;
                }
                if !l.groups.is_empty() {
                    y += spacing;
                }
                l.groups.push(Group {
                    label: key,
                    first: i,
                    count: 0,
                    y,
                    scroll_col: 0,
                    header: None,
                });
                reveal = Some(y);
                y += header;
            }
            if let Some(g) = l.groups.last_mut() {
                g.count += 1;
            }
            if col == 0 {
                l.row_top.push(y);
                l.row_reveal.push(reveal.unwrap_or(y));
                l.row_first.push(i);
            }
            l.cells.push((col, l.row_top.len() - 1));
            col += 1;
            if Some(col) == cols {
                col = 0;
                y += row_height;
            }
        }
        l
    }

    /// The number of entries of row `row`.
    fn row_len(&self, row: usize) -> i32 {
        let end = self.row_first.get(row + 1).copied();
        end.unwrap_or(math::to_i32(self.cells.len())) - self.row_first[row]
    }
}

/// The entries the tiles show: rows, the columns of the band scrolling by
/// itself (the others only move with the layout), nothing at the highest
/// scroll speed.
#[derive(Clone, PartialEq, Eq)]
struct Window {
    rows: Range<usize>,
    band: Option<(usize, Range<i32>)>,
    hidden: bool,
}

/// How a held direction moves the cursor (`mBandAxis`): `IList` steps it by
/// one entry, `cursor_changed` turns the step into a move of this kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    /// Along a band, up to its ends.
    Band,
    /// To the row or band this many rows away (`mBandStep`).
    Rows(i32),
}

/// The kind of a mouse drag over bands (`mDragAxis`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drag {
    Undecided,
    Horizontal,
    Vertical,
}

/// The grouped or sorted entries of a grid.
pub(super) struct Arrangement {
    group_by: String,
    sort_by: String,
    rules: OrderRules,
    /// Pixels: the headers' height and the space above every group but
    /// the first.
    header_height: f32,
    spacing: f32,
    /// `hasGroups()` (only sorted otherwise) and `hasBands()`.
    grouped: bool,
    bands: bool,
    /// Where the headers' theme is read, their `<groupTemplate>`.
    theme: Rc<ThemeData>,
    view: String,
    template: Option<ThemeElement>,

    /// The entries changed: order and lay them out again.
    dirty: bool,
    layout: Layout,
    /// `mGroupCamera`, where the camera goes, and where it is (pixels).
    camera_target: f32,
    camera: Rc<Cell<f32>>,
    /// The band scrolling by itself or dragged, and its offset; the others
    /// are at their first visible column.
    moving_band: Option<usize>,
    band_x: Rc<Cell<f32>>,

    axis: Option<Axis>,
    /// `mWantedSlotCursor`, `mWantedSlot`: the visible column kept while
    /// moving from band to band, for the entry it applies to.
    wanted_slot: Option<(i32, i32)>,

    /// The ring of tiles: its rows and columns, the entry of each tile and
    /// a buffer.
    pool_rows: usize,
    pool_cols: usize,
    shown: Vec<Option<i32>>,
    wanted: Vec<Option<i32>>,
    window: Option<Window>,
    /// The groups that may have a header made.
    headers: Range<usize>,

    /// The band under the pointer, the one dragged and how.
    hot_band: Option<usize>,
    drag_band: Option<usize>,
    drag: Drag,
}

impl Arrangement {
    /// The arrangement an `imagegrid` element asks for, if any. `groups`:
    /// whether the grid can have some (`hasGroups`: it scrolls vertically,
    /// without `centerSelection`).
    pub(super) fn from_theme(
        theme: &Rc<ThemeData>,
        view: &str,
        elem: &ThemeElement,
        groups: bool,
        screen_height: f32,
    ) -> Option<Box<Self>> {
        let text = |name: &str| {
            if elem.has(name) {
                elem.get_string(name)
            } else {
                ""
            }
        };
        let flag = |name: &str| elem.has(name) && elem.get_bool(name);
        // same convention as the margin: a part of the screen below 1
        let height = |name: &str| {
            let v = if elem.has(name) {
                elem.get_float(name)
            } else {
                0.0
            };
            if v.abs() < 1.0 { v * screen_height } else { v }
        };
        let labels = |name: &str| {
            string_util::split_entries(text(name), ';', true)
                .map(str::to_owned)
                .collect()
        };

        let group_by = text("groupBy").to_owned();
        let sort_by = text("sortBy").to_owned();
        let grouped = groups && !group_by.is_empty();
        if !grouped && sort_by.is_empty() {
            return None;
        }
        Some(Box::new(Self {
            group_by,
            sort_by,
            rules: OrderRules {
                at_start: labels("groupsAtStart"),
                at_end: labels("groupsAtEnd"),
                descending: flag("sortDescending"),
            },
            header_height: height("groupHeight"),
            spacing: height("groupSpacing"),
            grouped,
            bands: grouped && flag("groupBands"),
            theme: theme.clone(),
            view: view.to_owned(),
            template: elem.group_template().cloned(),
            dirty: true,
            layout: Layout::default(),
            camera_target: 0.0,
            camera: Rc::new(Cell::new(0.0)),
            moving_band: None,
            band_x: Rc::new(Cell::new(0.0)),
            axis: None,
            wanted_slot: None,
            pool_rows: 0,
            pool_cols: 0,
            shown: Vec::new(),
            wanted: Vec::new(),
            window: None,
            headers: 0..0,
            hot_band: None,
            drag_band: None,
            drag: Drag::Undecided,
        }))
    }

    pub(super) fn grouped(&self) -> bool {
        self.grouped
    }

    /// The entries changed.
    pub(super) fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// Where the camera is.
    pub(super) fn camera(&self) -> f32 {
        self.camera.get()
    }

    /// The entry shown by tile `ti`.
    pub(super) fn entry_of_tile(&self, ti: usize) -> Option<i32> {
        self.shown.get(ti).copied().flatten()
    }

    /// The horizontal offset of tile `ti`: its band's scroll
    /// (`getBandScrollX`).
    pub(super) fn tile_shift(&self, ti: usize, col_width: f32) -> f32 {
        if !self.bands {
            return 0.0;
        }
        let entry = self.entry_of_tile(ti);
        let cell = entry.and_then(|e| self.layout.cells.get(math::to_index(e)));
        cell.map_or(0.0, |c| -self.band_scroll(c.1, col_width))
    }

    /// The offset of band `band` (`scrollX`).
    fn band_scroll(&self, band: usize, col_width: f32) -> f32 {
        if self.moving_band == Some(band) {
            self.band_x.get()
        } else {
            math::to_f32(self.layout.groups[band].scroll_col) * col_width
        }
    }

    /// The groups with a part between `top` and `bottom` (the frame of
    /// [`Group::y`]) counting their headers only.
    fn headers_between(&self, top: f32, bottom: f32) -> Range<usize> {
        let groups = &self.layout.groups;
        let start = groups.partition_point(|g| g.y + self.header_height < top);
        let end = groups.partition_point(|g| g.y <= bottom);
        start..end.max(start)
    }

    /// The tile of entry `entry`, when it is in the window.
    fn tile_of(&self, entry: i32) -> Option<usize> {
        let &(col, row) = self.layout.cells.get(math::to_index(entry))?;
        let ti = self.slot(row, col);
        (self.entry_of_tile(ti) == Some(entry)).then_some(ti)
    }

    fn slot(&self, row: usize, col: i32) -> usize {
        (row % self.pool_rows) * self.pool_cols + math::to_index(col) % self.pool_cols
    }

    /// The entry `rows` rows or bands below `from`.
    fn move_rows(&mut self, from: i32, rows: i32, visible_cols: i32) -> i32 {
        let l = &self.layout;
        let Some(&(col, row)) = l.cells.get(math::to_index(from)) else {
            return from;
        };
        let last = math::to_i32(l.row_top.len()) - 1;
        let target = math::to_index((math::to_i32(row) + rows).clamp(0, last));
        if target == row {
            return from;
        }
        if !self.bands {
            // same column, or the last tile if the target row is partial
            return l.row_first[target] + col.min(l.row_len(target) - 1);
        }
        // the same visible column, kept over shorter bands
        let slot = match self.wanted_slot {
            Some((entry, slot)) if entry == from => slot,
            _ => col - l.groups[row].scroll_col,
        }
        .clamp(0, visible_cols - 1);
        let band = &l.groups[target];
        let entry = band.first + (band.scroll_col + slot).min(band.count - 1);
        self.wanted_slot = Some((entry, slot));
        entry
    }

    /// `remapBandMove`: where a step of the held direction goes from
    /// `from`.
    fn step(&mut self, from: i32, step: i32, visible_cols: i32) -> Option<i32> {
        match self.axis? {
            Axis::Rows(rows) => Some(self.move_rows(from, step * rows, visible_cols)),
            Axis::Band => {
                let &(_, row) = self.layout.cells.get(math::to_index(from))?;
                let g = &self.layout.groups[row];
                Some((from + step).clamp(g.first, g.first + g.count - 1))
            }
        }
    }
}

/// `class GroupBinding`: what a `<groupTemplate>` binds.
struct GroupBinding<'a>(&'a Group);

impl BindingSource for GroupBinding<'_> {
    fn get(&self, namespace: &str, path: &str) -> Option<BoundValue> {
        match (namespace, path) {
            ("group", "name") => Some(BoundValue::Str(self.0.label.clone())),
            ("group", "count") => Some(BoundValue::Int(self.0.count.into())),
            _ => None,
        }
    }
}

impl<T: ImageGridObject + 'static> ImageGridComponent<T> {
    /// `hasGroups()`.
    pub(super) fn has_groups(&self) -> bool {
        self.arrangement.as_ref().is_some_and(|a| a.grouped)
    }

    fn has_bands(&self) -> bool {
        self.arrangement.as_ref().is_some_and(|a| a.bands)
    }

    /// The headers made so far (none without groups).
    pub(super) fn group_headers(&self) -> impl Iterator<Item = &ComponentRef> {
        self.arrangement
            .iter()
            .flat_map(|a| &a.layout.groups[a.headers.clone()])
            .filter_map(|g| g.header.as_ref())
    }

    /// The columns fully visible (`mGridDimension.x()`).
    fn visible_cols(&self) -> i32 {
        self.grid_dimension.x.max(1)
    }

    /// The objects in the order they were added in (`getObjects`), the
    /// one the list was sorted in: the groups only change the display.
    #[must_use]
    pub fn objects_in_source_order(&self) -> Vec<&T> {
        let mut entries: Vec<_> = self.list.entries.iter().collect();
        if self.arrangement.is_some() {
            entries.sort_by_key(|e| e.data.source_index);
        }
        entries.into_iter().map(|e| &e.object).collect()
    }

    /// `applyEntryOrder`: `order`: the current index of each entry in the
    /// new order. The cursor follows its entry.
    fn reorder(&mut self, order: &[usize]) {
        let mut old: Vec<_> = std::mem::take(&mut self.list.entries)
            .into_iter()
            .map(Some)
            .collect();
        self.list.entries = order.iter().filter_map(|&i| old[i].take()).collect();
        let cursor = usize::try_from(self.list.cursor).ok();
        if let Some(cursor) = order.iter().position(|i| Some(*i) == cursor) {
            self.list.cursor = math::to_i32(cursor);
        }
        for inst in self.template.iter_mut().flat_map(|t| &mut t.instances) {
            inst.0 = None;
        }
        self.entries_dirty = true;
    }

    /// Replaces the arrangement (a theme applied); without one, the
    /// entries get back to the order they were added in
    /// (`restoreEntryOrder`).
    pub(super) fn set_arrangement(&mut self, arrangement: Option<Box<Arrangement>>) {
        let old = std::mem::replace(&mut self.arrangement, arrangement);
        if old.is_none() {
            return;
        }
        self.base.cancel_animation(BAND_ANIMATION_SLOT);
        self.base.cancel_animation(CAMERA_ANIMATION_SLOT);
        self.camera.set(0.0);
        if self.arrangement.is_none() {
            let entries = &self.list.entries;
            let mut order: Vec<usize> = (0..entries.len()).collect();
            order.sort_by_key(|&i| entries[i].data.source_index);
            if !order.is_sorted() {
                self.reorder(&order);
                self.last_cursor = self.list.cursor;
            }
        }
    }

    /// Orders and lays out the entries when they changed. Returns whether
    /// some moved.
    pub(super) fn arrange(&mut self) -> bool {
        let entries = &self.list.entries;
        let Some(a) = &mut self.arrangement else {
            return false;
        };
        // (IList removes an entry without a call to the grid)
        let removed = a.grouped && a.layout.cells.len() != entries.len();
        if !a.dirty && !removed {
            return false;
        }
        a.dirty = false;

        let values = |property: &str| -> Vec<String> {
            entries
                .iter()
                .map(|e| e.object.property(property))
                .collect()
        };
        let mut keys = if a.grouped {
            values(&a.group_by)
        } else {
            Vec::new()
        };
        let sort_values = if a.sort_by.is_empty() {
            Vec::new()
        } else {
            values(&a.sort_by)
        };
        let source: Vec<u32> = entries.iter().map(|e| e.data.source_index).collect();
        let order = order::arrange(&keys, &sort_values, &source, &a.rules);
        let moved = !order.is_sorted();
        if moved {
            if a.grouped {
                keys = order
                    .iter()
                    .map(|&i| std::mem::take(&mut keys[i]))
                    .collect();
            }
            self.reorder(&order);
        }
        if self.has_groups() {
            self.lay_out(keys);
        }
        moved
    }

    /// `computeLayout` for the groups of the ordered entries, the camera
    /// on the selected one.
    fn lay_out(&mut self, keys: Vec<String>) {
        let row_height = self.tile_size.y + self.margin.y;
        let visible_cols = self.visible_cols();
        self.base.cancel_animation(BAND_ANIMATION_SLOT);
        let Some(a) = &mut self.arrangement else {
            return;
        };
        let cols = (!a.bands).then_some(visible_cols);
        let mut layout = Layout::new(keys, cols, row_height, a.header_height, a.spacing);
        if a.bands {
            // a band keeps its scroll
            let old: std::collections::HashMap<&str, i32> = a
                .layout
                .groups
                .iter()
                .map(|g| (g.label.as_str(), g.scroll_col))
                .collect();
            for g in &mut layout.groups {
                let scroll = old.get(g.label.as_str()).copied().unwrap_or(0);
                g.scroll_col = scroll.clamp(0, (g.count - visible_cols).max(0));
            }
        }
        a.layout = layout;
        a.headers = 0..0;
        a.moving_band = None;
        a.wanted_slot = None;
        a.hot_band = None;
        a.drag_band = None;
        a.shown.fill(None);
        a.window = None;
        self.scroll_band_to_cursor(false);
        self.move_camera_to_cursor(false);
    }

    /// The tile size and the visible columns of bands with an `autoLayout`
    /// (`calcGridDimension`): `rows` bands with their headers fill the
    /// grid, the tiles keep the shape they have without bands.
    pub(super) fn band_tile_size(&self, tile: Vec2) -> Option<(Vec2, i32)> {
        let a = self.arrangement.as_ref().filter(|a| a.bands)?;
        let ratio = if tile.y > 0.0 { tile.x / tile.y } else { 1.0 };
        let rows = self.auto_layout.y.trunc();
        let size = self.base.size();
        let width = size.x - self.padding.x - self.padding.z;
        let height = size.y - self.padding.y - self.padding.w;

        let y =
            (height - rows * a.header_height - (rows - 1.0) * (self.margin.y + a.spacing)) / rows;
        let x = ((height - (rows - 1.0) * self.margin.y) / rows * ratio).min(width);
        let cols = math::trunc_i32(math::floor((width + self.margin.x) / (x + self.margin.x)));
        Some((Vec2::new(x, y.max(1.0)), cols.clamp(1, MAX_GRID_DIMENSION)))
    }

    /// `buildTiles` with groups: the ring of tiles, placed when they are
    /// loaded.
    pub(super) fn build_group_tiles(&mut self) {
        let distance = self.tile_distance();
        // the rows or columns of a window and one partly scrolled in
        let count = |view: f32, tile: f32, distance: f32| {
            let visible = math::trunc_i32(math::ceil((view + tile) / distance));
            let pool = visible.saturating_add(2 * EXTRAITEMS + 1);
            math::to_index(pool.clamp(1, MAX_GRID_DIMENSION))
        };
        let size = self.base.size();
        let rows = count(size.y, self.tile_size.y, distance.y);
        let cols = if self.has_bands() {
            count(size.x, self.tile_size.x, distance.x)
        } else {
            math::to_index(self.visible_cols())
        };
        self.tiles.reserve(rows * cols);
        for _ in 0..rows * cols {
            self.tiles.push(self.new_tile(Vec3::ZERO));
        }
        if let Some(a) = &mut self.arrangement {
            a.pool_rows = rows;
            a.pool_cols = cols;
            a.shown = vec![None; rows * cols];
            a.wanted = vec![None; rows * cols];
            a.window = None;
            a.camera_target = 0.0;
            a.dirty = true;
        }
    }

    /// The distance between two tiles (never 0: it divides).
    fn tile_distance(&self) -> Vec2 {
        let d = self.tile_size + self.margin;
        Vec2::new(d.x.max(1.0), d.y.max(1.0))
    }

    /// Loads every tile again (the entries or the tiles changed).
    pub(super) fn reload_group_tiles(&mut self) {
        if self.arrange() {
            self.last_cursor = self.list.cursor;
        }
        if let Some(a) = &mut self.arrangement {
            a.shown.fill(None);
            a.window = None;
        }
        self.sync_group_tiles();
        self.last_cursor = self.list.cursor;
    }

    /// Before a frame is updated or drawn: orders the new entries, shows
    /// those of the window.
    pub(super) fn prepare_arrangement(&mut self) {
        if self.has_groups() {
            if self.entries_dirty && !self.tiles.is_empty() {
                self.reload_group_tiles();
                self.entries_dirty = false;
            } else {
                if self.arrange() {
                    self.last_cursor = self.list.cursor;
                }
                self.sync_group_tiles();
            }
        } else if self.arrange() {
            // ES's camera follows the entry; the selected one is the same,
            // the view has nothing to update
            let callback = self.cursor_changed_callback.take();
            self.last_cursor = -1;
            self.start_position = 0;
            self.cursor_changed(CursorState::Stopped);
            self.cursor_changed_callback = callback;
        }
    }

    /// `getVisibleRange` and `isInBandWindow`: the rows shown, with
    /// [`EXTRAITEMS`] more on both sides.
    fn group_window(&self, a: &Arrangement) -> Window {
        let distance = self.tile_distance();
        let size = self.base.size();
        let camera = a.camera.get();
        let l = &a.layout;
        let extra = math::to_f32(EXTRAITEMS) * distance.y;
        let top = camera - extra - self.tile_size.y;
        let start = l.row_top.partition_point(|y| *y < top);
        let end = l.row_top.partition_point(|y| *y <= camera + size.y + extra);
        // (never more rows than the ring has)
        let end = end.clamp(start, start + a.pool_rows);
        let band = a.moving_band.filter(|b| (start..end).contains(b));
        Window {
            rows: start..end,
            band: band.map(|b| (b, self.band_window(a, b))),
            // Stop updating the tiles at highest scroll speed (as ES)
            hidden: self.list.scroll_tier == 3,
        }
    }

    /// The columns of band `band` around its visible ones.
    fn band_window(&self, a: &Arrangement, band: usize) -> Range<i32> {
        let width = self.tile_distance().x;
        let x = a.band_scroll(band, width);
        let extra = math::to_f32(EXTRAITEMS) * width;
        let count = a.layout.groups[band].count;
        let start = math::trunc_i32(math::ceil((x - extra - self.tile_size.x) / width));
        let end = math::trunc_i32(math::floor((x + self.base.size().x + extra) / width)) + 1;
        let start = start.clamp(0, count);
        start..end.clamp(start, count.min(start + math::to_i32(a.pool_cols)))
    }

    /// `ensureVisibleTileExist`: loads the tiles that entered the window.
    /// Free when it did not change.
    fn sync_group_tiles(&mut self) {
        let Some(mut a) = self.arrangement.take() else {
            return;
        };
        let window = self.group_window(&a);
        if self.tiles.is_empty() || a.window.as_ref() == Some(&window) {
            self.arrangement = Some(a);
            return;
        }

        a.wanted.fill(None);
        if !window.hidden {
            for row in window.rows.clone() {
                let cols = if a.bands {
                    self.band_window(&a, row)
                } else {
                    0..a.layout.row_len(row)
                };
                for col in cols {
                    let ti = a.slot(row, col);
                    a.wanted[ti] = Some(a.layout.row_first[row] + col);
                }
            }
        }

        let distance = self.tile_size + self.margin;
        let first = self.tile_size / 2.0 + Vec2::new(self.padding.x, self.padding.y);
        for ti in 0..self.tiles.len() {
            let wanted = a.wanted[ti];
            // (a tile hidden from the start has never been reset)
            if a.shown[ti] == wanted && (wanted.is_some() || a.window.is_some()) {
                continue;
            }
            a.shown[ti] = wanted;
            let Some(entry) = wanted else {
                self.hide_tile(ti, false, true);
                continue;
            };
            let (col, row) = a.layout.cells[math::to_index(entry)];
            self.tiles[ti].set_position(
                first.x + math::to_f32(col) * distance.x,
                first.y + a.layout.row_top[row],
                0.0,
            );
            self.load_tile(ti, entry);
            self.tiles[ti].set_selected(entry == self.list.cursor, false, None, false);
            self.bind_template(ti, entry, true);
        }

        // the headers far from the window are made again when they come back
        let camera = a.camera.get() - self.padding.y;
        let extra = math::to_f32(EXTRAITEMS) * distance.y;
        let near = a.headers_between(camera - extra, camera + self.base.size().y + extra);
        for i in a.headers.clone() {
            if !near.contains(&i) {
                a.layout.groups[i].header = None;
            }
        }
        a.headers = near;
        a.window = Some(window);
        self.arrangement = Some(a);
    }

    /// `onCursorChanged` with groups.
    pub(super) fn group_cursor_changed(&mut self, state: CursorState) {
        if self.arrange() {
            self.last_cursor = -1;
        }
        let visible_cols = self.visible_cols();
        let last = self.last_cursor;
        // IList moved the cursor by one entry: the move of the direction
        // held
        if last >= 0
            && (self.list.cursor - last).abs() == 1
            && let Some(a) = &mut self.arrangement
            && let Some(cursor) = a.step(last, self.list.cursor - last, visible_cols)
        {
            self.list.cursor = cursor;
            if cursor == last {
                // the end of the band or of the grid: stop, as IList does
                // at the ends of the list
                self.list.scroll_velocity = 0;
                self.list.scroll_tier = 0;
            }
        }

        let changed = self.list.cursor != last;
        if changed {
            self.select_group_tile();
            let animate = self.animate && last >= 0;
            self.scroll_band_to_cursor(animate);
            self.move_camera_to_cursor(animate);
            self.last_cursor = self.list.cursor;
        }
        if (changed || state == CursorState::Stopped)
            && let Some(cb) = &self.cursor_changed_callback
        {
            cb(state);
        }
    }

    /// The selection goes to the cursor's tile, from the one that had it.
    fn select_group_tile(&mut self) {
        let cursor = self.list.cursor;
        let selected = self.arrangement.as_ref().and_then(|a| a.tile_of(cursor));
        let animate = self.animate;
        let mut from = None;
        for ti in 0..self.tiles.len() {
            if self.tiles[ti].is_selected() && Some(ti) != selected {
                let position = self.tiles[ti].get_background_position();
                from = from.or(Some(position).filter(|p| *p != Vec3::ZERO));
                self.tiles[ti].set_selected(false, animate, None, true);
                self.load_tile_video(ti, None);
                self.select_template(ti, false);
            }
        }
        // (otherwise it is when its tile is loaded)
        if let Some(ti) = selected {
            self.load_tile_video(ti, Some(cursor));
            self.tiles[ti].set_selected(true, animate, from, true);
            self.select_template(ti, true);
        }
    }

    /// `getGroupedCameraOffset`: the selected tile fully visible, with the
    /// header when it is in the group's first row.
    fn move_camera_to_cursor(&mut self, animate: bool) {
        let view = self.base.size().y - self.padding.y - self.padding.w;
        let tile = self.tile_size.y;
        let cursor = math::to_index(self.list.cursor);
        let Some(a) = &mut self.arrangement else {
            return;
        };
        if let Some(&(_, row)) = a.layout.cells.get(cursor) {
            let top = a.layout.row_reveal[row];
            let bottom = a.layout.row_top[row] + tile;
            if top < a.camera_target {
                a.camera_target = top;
            } else if bottom > a.camera_target + view {
                a.camera_target = bottom - view;
            }
        }
        a.camera_target = a.camera_target.max(0.0);
        let (camera, target) = (a.camera.clone(), a.camera_target);
        self.slide(&camera, target, 250, CAMERA_ANIMATION_SLOT, animate);
    }

    /// `scrollBandToCursor`: the selected tile is among the visible columns
    /// of its band.
    fn scroll_band_to_cursor(&mut self, animate: bool) {
        let visible_cols = self.visible_cols();
        let Some(a) = self.arrangement.as_ref().filter(|a| a.bands) else {
            return;
        };
        let Some(&(col, band)) = a.layout.cells.get(math::to_index(self.list.cursor)) else {
            return;
        };
        let g = &a.layout.groups[band];
        let scroll = g
            .scroll_col
            .clamp((col - visible_cols + 1).min(col), col)
            .clamp(0, (g.count - visible_cols).max(0));
        self.scroll_band(band, scroll, animate);
    }

    /// `animateBandTo`: band `band` scrolls to its column `col`; one band
    /// moves at a time, the others are where they go.
    fn scroll_band(&mut self, band: usize, col: i32, animate: bool) {
        let width = self.tile_distance().x;
        let Some(a) = &mut self.arrangement else {
            return;
        };
        let from = a.band_scroll(band, width);
        a.layout.groups[band].scroll_col = col;
        let target = math::to_f32(col) * width;
        // the band's tiles follow its offset, the other's their column
        a.window = a.window.take().filter(|_| a.moving_band == Some(band));
        a.moving_band = Some(band);
        a.band_x.set(from);
        let x = a.band_x.clone();
        self.slide(&x, target, 200, BAND_ANIMATION_SLOT, animate);
    }

    /// Moves `value` to `target`, in `duration` milliseconds when
    /// `animate`.
    fn slide(
        &mut self,
        value: &Rc<Cell<f32>>,
        target: f32,
        duration: i32,
        slot: usize,
        animate: bool,
    ) {
        self.base.cancel_animation(slot);
        let from = value.get();
        if !animate || (from - target).abs() <= f32::EPSILON {
            value.set(target);
            return;
        }
        let moving = value.clone();
        let func = move |t: f32| {
            let t = t - 1.0; // cubic ease out
            let pct = math::lerp(0.0, 1.0, t * t * t + 1.0);
            moving.set(target * pct + from * (1.0 - pct));
        };
        let end = value.clone();
        self.base.set_animation(
            Box::new(LambdaAnimation::new(func, duration)),
            0,
            Some(Box::new(move || end.set(target))),
            false,
            slot,
        );
    }

    /// A direction or a page pressed (`input`): `rows` rows or `cols`
    /// columns.
    ///
    /// Batocera bug fixed: without bands, a held up or down repeated the
    /// index difference of its first step, which drifts to other columns
    /// over the partial rows it was computed to avoid. Every step moves by
    /// a row, as with bands.
    pub(super) fn group_input(&mut self, cols: i32, rows: i32) {
        self.arrange_for_move();
        let (cursor, visible_cols) = (self.list.cursor, self.visible_cols());
        let Some(a) = &mut self.arrangement else {
            return;
        };
        a.axis = match (rows != 0, a.bands) {
            (true, _) => Some(Axis::Rows(rows.abs())),
            (false, true) => Some(Axis::Band),
            (false, false) => None,
        };
        // IList would wrap from the first entry to the last one
        // (Batocera's bands do, against its "bounded to the band")
        let step = rows.signum() + cols;
        if a.step(cursor, step, visible_cols) != Some(cursor) {
            self.list_input(step);
        }
    }

    /// The cursor's entry in the order they were added in
    /// (`getCursorIndex`), as [`Self::objects_in_source_order`].
    #[must_use]
    pub fn source_cursor(&self) -> i32 {
        let cursor = self.list.cursor;
        let entry = self.list.entries.get(math::to_index(cursor));
        entry.map_or(cursor, |e| i32::try_from(e.data.source_index).unwrap_or(0))
    }

    /// The direction is released.
    pub(super) fn end_group_input(&mut self) {
        if let Some(a) = &mut self.arrangement {
            a.axis = None;
        }
    }

    /// The entry `rows` rows below the selected one (`moveByRows`).
    pub(super) fn group_row_move(&mut self, rows: i32) -> i32 {
        self.arrange_for_move();
        let (cursor, visible_cols) = (self.list.cursor, self.visible_cols());
        let a = self.arrangement.as_mut();
        a.map_or(cursor, |a| a.move_rows(cursor, rows, visible_cols))
    }

    fn arrange_for_move(&mut self) {
        if self.arrange() {
            self.last_cursor = self.list.cursor;
        }
    }

    /// The headers in the view, under the tiles so that the zoomed
    /// selected tile passes over them. `trans`: with the camera.
    pub(super) fn render_group_headers(&mut self, trans: &Transform) {
        let size = self.base.size();
        let (padding, showing) = (self.padding, self.showing);
        let Some(a) = self.arrangement.as_mut().filter(|a| a.grouped) else {
            return;
        };
        let top = a.camera.get() - padding.y;
        let visible = a.headers_between(top, top + size.y);
        if visible.is_empty() {
            return;
        }
        a.headers = if a.headers.is_empty() {
            visible.clone()
        } else {
            a.headers.start.min(visible.start)..a.headers.end.max(visible.end)
        };
        for i in visible {
            if a.layout.groups[i].header.is_none() {
                let header = a.new_header(i, size, padding);
                if showing {
                    header.borrow_mut().on_show();
                }
                a.layout.groups[i].header = Some(header);
            }
            if let Some(header) = &a.layout.groups[i].header {
                header.borrow_mut().render(trans);
            }
        }
    }

    /// The pointer is over the grid (`hitTest`): remembers its band.
    /// `trans`: with the camera.
    pub(super) fn hover_band(&mut self, trans: &Transform, x: i32, y: i32) {
        let size = self.base.size();
        let (padding, view) = (self.padding, size.y);
        let Some(a) = self.arrangement.as_mut().filter(|a| a.bands) else {
            return;
        };
        let groups = &a.layout.groups;
        a.hot_band = (0..groups.len()).find(|&b| {
            let top = groups[b].y;
            let bottom = groups.get(b + 1).map_or(top + view, |g| g.y);
            let mut band = *trans;
            band.translate(Vec3::new(0.0, top + padding.y, 0.0));
            let size = Vec2::new(size.x, bottom - top);
            crate::core::mouse::screen_rect(&band, size).contains(x, y)
        });
    }

    /// A press on the grid: a drag may follow.
    pub(super) fn begin_band_drag(&mut self) {
        if let Some(a) = &mut self.arrangement {
            a.drag = Drag::Undecided;
            a.drag_band = a.hot_band;
        }
    }

    /// `onMouseMove` over bands: `dx`, `dy`: from the pointer back to the
    /// press or the last drag. `None`: a vertical drag, the grid's own;
    /// else whether the band follows the pointer (the gesture's direction
    /// is decided after a few pixels, until then it may be a click).
    pub(super) fn drag_band(&mut self, dx: i32, dy: i32) -> Option<bool> {
        let width = self.tile_distance().x;
        let visible_cols = self.visible_cols();
        let a = self.arrangement.as_mut().filter(|a| a.bands)?;
        if a.drag == Drag::Undecided {
            if dx.abs() < 8 && dy.abs() < 8 {
                return Some(false);
            }
            a.drag = if dx.abs() > dy.abs() {
                Drag::Horizontal
            } else {
                Drag::Vertical
            };
        }
        if a.drag == Drag::Vertical {
            return None;
        }
        let Some(band) = a.drag_band else {
            return Some(true);
        };
        let max = math::to_f32((a.layout.groups[band].count - visible_cols).max(0)) * width;
        let x = (a.band_scroll(band, width) + math::to_f32(dx)).clamp(0.0, max);
        a.window = a.window.take().filter(|_| a.moving_band == Some(band));
        a.moving_band = Some(band);
        a.band_x.set(x);
        self.base.cancel_animation(BAND_ANIMATION_SLOT);
        crate::core::frame_elision::request();
        Some(true)
    }

    /// `endBandDrag`: the band goes to the nearest column, the selection
    /// stays among the visible ones.
    pub(super) fn end_band_drag(&mut self) {
        let width = self.tile_distance().x;
        let visible_cols = self.visible_cols();
        let Some(a) = self.arrangement.as_mut().filter(|a| a.bands) else {
            return;
        };
        let drag = std::mem::replace(&mut a.drag, Drag::Undecided);
        let Some(band) = a.drag_band.take().filter(|_| drag == Drag::Horizontal) else {
            return;
        };
        let g = &a.layout.groups[band];
        let (first, count) = (g.first, g.count);
        let col = math::trunc_i32(math::round(a.band_scroll(band, width) / width));
        let col = col.clamp(0, (count - visible_cols).max(0));
        let cell = a
            .layout
            .cells
            .get(math::to_index(self.list.cursor))
            .copied();
        self.scroll_band(band, col, self.animate);
        if let Some((cursor_col, row)) = cell
            && row == band
        {
            let last = (col + visible_cols).min(count) - 1;
            let cursor = first + cursor_col.clamp(col, last);
            if cursor != self.list.cursor {
                self.end_group_input();
                self.list.cursor = cursor;
                self.cursor_changed(CursorState::Stopped);
            }
        }
    }
}

impl Arrangement {
    /// `ensureGroupText`: the header of group `i`, an instance of the
    /// `<groupTemplate>` or a text themed by `gridgroup`.
    fn new_header(&self, i: usize, grid: Vec2, padding: Vec4) -> ComponentRef {
        let group = &self.layout.groups[i];
        let size = Vec2::new(grid.x - padding.x - padding.z, self.header_height);
        let template = self
            .template
            .as_ref()
            .and_then(|t| theme_ext::instantiate_template(&self.theme, t, size));
        let header = if let Some(header) = template {
            theme_ext::update_bindings(&header, &GroupBinding(group));
            header
        } else {
            let mut text = TextComponent::new();
            text.set_vertical_alignment(Alignment::Center);
            let properties = theme_flags::ALL & !(theme_flags::POSITION | theme_flags::SIZE);
            text.apply_theme(&self.theme, &self.view, "gridgroup", properties);
            text.set_size(size.x, size.y);
            text.set_text(&group.label);
            gui_component::make(text)
        };
        header
            .borrow_mut()
            .set_position(padding.x, group.y + padding.y, 0.0);
        header
    }
}

#[cfg(test)]
mod tests {
    use super::super::GridTileComponent;
    use super::*;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::renderer;

    /// An entry `name|group|sort`.
    #[derive(Debug, Clone, PartialEq)]
    struct Obj(&'static str);

    impl ImageGridObject for Obj {
        fn is_folder(&self) -> bool {
            false
        }
        fn property(&self, name: &str) -> String {
            let i = ["name", "group", "sort"].iter().position(|n| *n == name);
            i.and_then(|i| self.0.split('|').nth(i))
                .unwrap_or("")
                .to_owned()
        }
    }

    type Grid = ImageGridComponent<Obj>;

    /// A 1000x1000 screen; a grid of 300x250 of 100x100 tiles.
    fn grid(objects: &[&'static str], extra: &str) -> Grid {
        test_util::screen();
        renderer::set_screen_size(1000, 1000);
        crate::core::components::register_theme_extras();
        let mut g = Grid::new();
        apply(&mut g, extra);
        for o in objects {
            g.add(o, "", Obj(o));
        }
        g
    }

    fn apply(g: &mut Grid, extra: &str) {
        let theme = test_util::theme_batocera(&format!(
            r#"<view name="grid">
                <imagegrid name="gamegrid">
                    <margin>0 0</margin><size>0.3 0.25</size>{extra}
                </imagegrid>
                <gridtile name="default"><size>0.1 0.1</size></gridtile>
            </view>"#
        ));
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
    }

    fn names(g: &Grid) -> Vec<&str> {
        g.list
            .entries
            .iter()
            .map(|e| e.object.0.split('|').next().unwrap_or(""))
            .collect()
    }

    fn selected(g: &Grid) -> &'static str {
        g.get_selected().0.split('|').next().unwrap_or("")
    }

    fn draw(g: &mut Grid) {
        g.render(&Transform::IDENTITY);
    }

    /// The tiles shown: the entry's name and its top left corner on the
    /// grid, in the entries' order.
    fn shown(grid: &Grid) -> Vec<(&str, i32, i32)> {
        let names = names(grid);
        let arranged = grid.arrangement.as_ref().unwrap();
        let mut tiles: Vec<_> = (0..grid.tiles.len())
            .filter_map(|ti| Some((arranged.entry_of_tile(ti)?, ti)))
            .collect();
        tiles.sort_unstable();
        tiles
            .into_iter()
            .map(|(entry, ti)| {
                let tile = &grid.tiles[ti];
                assert!(tile.is_visible());
                assert_eq!(tile.is_selected(), entry == grid.list.cursor);
                let center = tile.get_position();
                let left = center.x + arranged.tile_shift(ti, 100.0) - 50.0;
                let top = center.y - arranged.camera() - 50.0;
                (
                    names[math::to_index(entry)],
                    math::trunc_i32(left),
                    math::trunc_i32(top),
                )
            })
            .collect()
    }

    fn step(g: &mut Grid, cols: i32, rows: i32) -> &'static str {
        g.group_input(cols, rows);
        g.end_group_input();
        g.stop_scrolling(false);
        selected(g)
    }

    /// Two groups of 4 and 2 entries, added mixed.
    const GAMES: [&str; 6] = ["a1|a|3", "b1|B|2", "a2|a|10", "a3|a|", "b2|B|1", "a4|a|1"];

    const GROUPS: &str = "<groupBy>group</groupBy><groupHeight>20</groupHeight>\
                          <groupSpacing>10</groupSpacing>";

    #[test]
    fn groups_order_and_place_the_tiles() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1000, 1000);
        let mut g = grid(&GAMES, GROUPS);
        assert!(g.set_cursor(&Obj(GAMES[1])));
        // the cursor follows its entry
        assert_eq!(names(&g), ["a1", "a2", "a3", "a4", "b1", "b2"]);
        assert_eq!(selected(&g), "b1");
        assert_eq!(
            g.objects_in_source_order()
                .iter()
                .map(|o| o.0)
                .collect::<Vec<_>>(),
            GAMES
        );
        // rows at 20, 120 and (a spacing and a header below) 250: the
        // camera shows the selected one, 350 - 250 = 100 lower
        draw(&mut g);
        assert_eq!(
            shown(&g),
            [
                ("a1", 0, -80),
                ("a2", 100, -80),
                ("a3", 200, -80),
                ("a4", 0, 20),
                ("b1", 0, 150),
                ("b2", 100, 150),
            ]
        );
        // (the first header is above the view)
        assert_eq!(g.group_headers().count(), 1);

        // without groups: the order they were added in
        apply(&mut g, "");
        assert_eq!(names(&g), ["a1", "b1", "a2", "a3", "b2", "a4"]);
        assert_eq!(selected(&g), "b1");
    }

    #[test]
    fn sort_applies_with_and_without_groups() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1000, 1000);
        let sort = "<sortBy>sort</sortBy><sortDescending>true</sortDescending>";
        let mut g = grid(
            &GAMES,
            &format!("{GROUPS}{sort}<groupsAtStart>b</groupsAtStart>"),
        );
        draw(&mut g);
        assert_eq!(names(&g), ["b1", "b2", "a2", "a1", "a4", "a3"]);

        // (`centerSelection`: no groups)
        let center = "<centerSelection>partial</centerSelection>";
        let mut g = grid(&GAMES, &format!("{GROUPS}{sort}{center}"));
        assert!(!g.has_groups());
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        g.set_cursor_changed_callback(Some(Rc::new(move |_| count.set(count.get() + 1))));
        draw(&mut g);
        assert_eq!(names(&g), ["a2", "a1", "b1", "b2", "a4", "a3"]);
        assert_eq!(selected(&g), "a1");
        assert!(g.tiles.iter().any(GridTileComponent::is_selected));
        // the selected entry is the same: the view is not told
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn rows_are_walked_over_the_partial_ones() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1000, 1000);
        let mut g = grid(&GAMES, GROUPS);
        draw(&mut g);
        assert_eq!(selected(&g), "a1");
        // up at the top does not wrap
        assert_eq!(step(&mut g, 0, -1), "a1");
        assert_eq!(step(&mut g, 1, 0), "a2");
        assert_eq!(step(&mut g, 1, 0), "a3");
        // a partial row: its last tile
        assert_eq!(step(&mut g, 0, 1), "a4");
        assert_eq!(step(&mut g, 0, 1), "b1");
        assert_eq!(step(&mut g, 0, 1), "b1");
        assert_eq!(step(&mut g, 0, -1), "a4");
        assert_eq!(step(&mut g, 0, -1), "a1");

        // held: a row per step, to the last one
        g.group_input(0, 1);
        for _ in 0..10 {
            g.update(600);
        }
        assert_eq!(selected(&g), "b1");
        assert_eq!(g.get_scrolling_velocity(), 0);
        g.update(300);
        draw(&mut g);
        // the camera went down to it
        assert_eq!(g.arrangement.as_ref().unwrap().camera(), 100.0);
        shown(&g);
        // the wheel
        assert!(g.on_mouse_wheel(2));
        assert_eq!(selected(&g), "a1");
    }

    #[test]
    fn bands_scroll_sideways() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1000, 1000);
        let games = [
            "a1|a", "a2|a", "a3|a", "a4|a", "a5|a", "b1|b", "b2|b", "b3|b", "b4|b",
        ];
        let mut g = grid(&games, &format!("{GROUPS}<groupBands>true</groupBands>"));
        draw(&mut g);
        // left at the start does not leave the band
        assert_eq!(step(&mut g, -1, 0), "a1");
        for name in ["a2", "a3", "a4"] {
            assert_eq!(step(&mut g, 1, 0), name);
        }
        g.update(300);
        draw(&mut g);
        // the first band is scrolled by one column
        let tiles = shown(&g);
        assert!(tiles.contains(&("a4", 200, 20)), "{tiles:?}");
        assert!(tiles.contains(&("b1", 0, 150)), "{tiles:?}");
        assert_eq!(step(&mut g, 1, 0), "a5");
        assert_eq!(step(&mut g, 1, 0), "a5");
        // the same visible column, there and back
        assert_eq!(step(&mut g, 0, 1), "b3");
        assert_eq!(step(&mut g, 0, -1), "a5");
        assert_eq!(step(&mut g, 0, 1), "b3");

        // a drag: the band follows, then stops at a column with the
        // selection among the visible ones
        g.update(300);
        draw(&mut g);
        let a = g.arrangement.as_mut().unwrap();
        a.hot_band = Some(1);
        g.begin_band_drag();
        assert_eq!(g.drag_band(-3, 2), Some(false));
        assert_eq!(g.drag_band(70, 2), Some(true));
        draw(&mut g);
        assert!(shown(&g).contains(&("b3", 130, 150)));
        g.end_band_drag();
        g.update(300);
        draw(&mut g);
        assert!(shown(&g).contains(&("b3", 100, 150)));
        assert_eq!(selected(&g), "b3");
        // a vertical drag is the grid's
        g.begin_band_drag();
        assert_eq!(g.drag_band(3, 20), None);
    }

    /// An `autoLayout` of 2 bands: they fill the height with their headers.
    #[test]
    fn bands_with_an_auto_layout_keep_the_tiles_shape() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1000, 1000);
        let layout = "<autoLayout>3 2</autoLayout><groupBands>true</groupBands>";
        let g = grid(&GAMES, &format!("{GROUPS}{layout}"));
        // (250 - 2 * 20 - 10) / 2; 125 * (100 / 125)
        assert_eq!(g.tile_size, Vec2::new(100.0, 100.0));
        assert_eq!(g.grid_dimension.x, 3);
    }

    #[test]
    fn headers_follow_the_template_and_the_window() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1000, 1000);
        // one group per entry
        let games: Vec<&'static str> = (0..40)
            .map(|i| &*Box::leak(format!("g{i:02}|{i:02}").into_boxed_str()))
            .collect();
        let template = "<groupTemplate><text name=\"title\">\
                        <text>{group:name} ({group:count})</text></text></groupTemplate>";
        let mut g = grid(&games, &format!("{GROUPS}{template}"));
        g.on_show();
        draw(&mut g);
        // two rows of 130 in the 250 of the view
        assert_eq!(g.group_headers().count(), 2);
        g.set_cursor(&Obj(games[39]));
        g.update(300);
        draw(&mut g);
        // the first ones are gone
        assert_eq!(g.group_headers().count(), 2);
        assert_eq!(shown(&g).last().map(|t| t.0), Some("g39"));
        let window = g.arrangement.as_ref().unwrap().window.clone();
        // nothing is loaded again while the window stays
        draw(&mut g);
        assert!(g.arrangement.as_ref().unwrap().window == window);
        g.on_hide();
    }

    /// Entries added, removed and cleared: the layout follows.
    #[test]
    fn the_layout_follows_the_entries() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1000, 1000);
        let mut g = grid(&GAMES, GROUPS);
        draw(&mut g);
        assert!(g.remove(&Obj(GAMES[0])));
        draw(&mut g);
        assert_eq!(names(&g), ["a2", "a3", "a4", "b1", "b2"]);
        assert_eq!(shown(&g).len(), 5);
        g.add("0", "", Obj("0|0"));
        draw(&mut g);
        assert_eq!(names(&g)[0], "0");
        assert_eq!(selected(&g), "a2");
        shown(&g);
        g.clear();
        draw(&mut g);
        assert!(shown(&g).is_empty());
        // (no entry to move from)
        g.group_input(0, 1);
        g.end_group_input();
    }
}
