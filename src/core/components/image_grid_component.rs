//! Port of `es-core/src/components/ImageGridComponent.h`.
//!
//! `ImageGridComponent<T>` is a class template deriving from
//! `IList<ImageGridData, T>` in ES. Here it embeds an
//! [`IList<ImageGridData, T>`](IList) and implements [`IListComponent`]
//! (see `i_list`'s module docs). ES calls `object->getType()` on the user
//! data to pick the folder image; that is the [`ImageGridObject`] bound.
//!
//! The tiles (`std::vector<std::shared_ptr<GridTileComponent>>`) are owned
//! by value and referred to by index where ES compares pointers. They are
//! created by `buildTiles` (theme / size changes) and reused while
//! scrolling: `updateTiles` only reassigns their images and states.
//!
//! The camera animation writes `mCamera` and its finished callback calls
//! `updateTiles(false)` through `this` in ES. Here `mCamera` is an
//! `Rc<Cell<f32>>` and the callback raises a flag that the grid handles
//! right after its animations advanced (in `update`, where ES's callback
//! runs).

use std::cell::Cell;
use std::rc::Rc;

use super::component_list::CursorChangedCallback;
use super::grid_tile_component::GridTileComponent;
use super::i_list::{CursorState, Entry, IList, IListComponent};
use super::list_grouping::EntryValue;
use super::theme_ext;
use crate::app::file_data::{FileDataRef, FileType};
use crate::core::animations::LambdaAnimation;
use crate::core::gui_component::{ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base};
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{self, Transform, Vec2, Vec2i, Vec3, Vec4};
use crate::core::renderer;
use crate::core::resources::resource_manager;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::sound::Sound;
use crate::core::theme_data::{Binding, ThemeData, ThemeElement, theme_flags};

mod groups;
mod mouse;

/// `EXTRAITEMS`: tiles added before and after the visible ones (in rows or
/// columns) to buffer texture loading.
pub const EXTRAITEMS: i32 = 2;

/// The most tiles per row or column (not in ES): real grids have about
/// ten; 64 already means tiles of 30 pixels on a 1920 pixel wide screen.
pub const MAX_GRID_DIMENSION: i32 = 64;

/// The animation slot used for the camera.
const CAMERA_ANIMATION_SLOT: usize = 2;

/// `enum ScrollDirection`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollDirection {
    /// `SCROLL_VERTICALLY`
    Vertically,
    /// `SCROLL_HORIZONTALLY`
    Horizontally,
}

/// `enum ImageSource`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageSource {
    /// `THUMBNAIL`
    Thumbnail,
    /// `IMAGE`
    Image,
    /// `MARQUEE`
    Marquee,
}

/// `struct ImageGridData`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImageGridData {
    pub texture_path: String,
    /// Batocera's `sourceIndex`: the rank the entry was added at (a theme
    /// may group or sort the entries, see `groups`).
    source_index: u32,
}

/// What `ImageGridComponent` asks of its user data: ES calls
/// `object->getType() == 2` (`FOLDER`) to show the folder image.
pub trait ImageGridObject {
    /// `getType() == FOLDER`.
    fn is_folder(&self) -> bool;

    /// Batocera's `favorite` property (the tile's `gridtile.favorite`).
    fn is_favorite(&self) -> bool {
        false
    }

    /// Batocera's `cheevos` property (the tile's `gridtile.cheevos`).
    fn has_cheevos(&self) -> bool {
        false
    }

    /// Batocera's `marquee` property (the tile's `gridtile.marquee`).
    fn marquee_path(&self) -> String {
        String::new()
    }

    /// Batocera's `video` property (the tile's video, `showVideoAtDelay`).
    fn video_path(&self) -> String {
        String::new()
    }

    /// `getProperty(name).toString()`: what a grid's `groupBy` and
    /// `sortBy` read, `""` when there is no such property.
    fn property(&self, _name: &str) -> String {
        String::new()
    }

    /// `evaluateBindableExpression`: a `groupBy` that is a binding or an
    /// expression.
    fn bound(&self, _binding: &Binding) -> String {
        String::new()
    }

    /// The group of the entry.
    fn value(&self, of: &EntryValue) -> String {
        match of {
            EntryValue::Property(name) => self.property(name),
            EntryValue::Bound(binding) => self.bound(binding),
        }
    }
}

impl ImageGridObject for FileDataRef {
    fn is_folder(&self) -> bool {
        self.get_type() == FileType::Folder
    }

    fn is_favorite(&self) -> bool {
        crate::app::file_data::FileData::is_favorite(self)
    }

    fn has_cheevos(&self) -> bool {
        let id = self
            .metadata
            .borrow()
            .get_opt("cheevosId")
            .unwrap_or("")
            .to_owned();
        crate::core::utils::string_util::to_integer(&id) > 0
    }

    fn marquee_path(&self) -> String {
        self.get_marquee_path()
    }

    fn video_path(&self) -> String {
        self.get_video_path()
    }

    fn property(&self, name: &str) -> String {
        crate::app::views::gamelist::game_binding::game_property(self, name)
            .map_or(String::new(), |v| v.as_text())
    }

    fn bound(&self, binding: &Binding) -> String {
        let source =
            crate::app::views::gamelist::game_binding::GameBindingSource::new(Some(self.clone()));
        binding.resolve_string(&source, false)
    }
}

/// Batocera's `loadTile` for the tile parts of a `batocera` theme: the
/// label (without the favorite glyph when the tile shows the favorite
/// flag), the marquee when the tile has one, the favorite and cheevos
/// flags.
fn load_batocera_tile<T: ImageGridObject>(tile: &mut GridTileComponent, name: &str, object: &T) {
    let favorite = object.is_favorite();
    // Remove favorite text glyph
    let label = match name.strip_prefix("\u{F006} ") {
        Some(rest) if favorite && tile.has_favorite_media() => rest,
        _ => name,
    };
    tile.set_label(label);
    if tile.has_marquee() {
        let marquee = object.marquee_path();
        if resource_manager::file_exists(&marquee) {
            tile.set_marquee(&marquee);
        } else {
            tile.set_marquee("");
        }
    }
    tile.set_favorite(favorite);
    tile.set_cheevos(object.has_cheevos());
}

/// Batocera's `autoLayout` with a zero axis (`batocera` themes): the
/// missing count of columns (or rows) is computed from the other, the
/// proportion of the grid (its themed `size`, else the screen's) and the
/// `cellProportion` of a cell (width / height, default 1). carbon's
/// `Icons` view (`0 2`, cells of 0.99) gets 4 columns of 2 rows on a
/// 16:9 screen; ES ignores such a layout (the tiles keep their size).
fn batocera_auto_layout(layout: Vec2, elem: &ThemeElement, properties: u32, screen: Vec2) -> Vec2 {
    let mut proportion = screen.x / screen.y;
    // (the grid's parent is the screen-sized view)
    if properties & theme_flags::SIZE != 0 && elem.has("size") {
        let size = elem.get_vec2("size") * screen;
        if size.y != 0.0 {
            proportion = size.x / size.y;
        }
    }
    let mut cell = 1.0;
    if elem.has("cellProportion") {
        cell = elem.get_float("cellProportion");
        if cell == 0.0 {
            cell = 1.0;
        }
    }
    let mut layout = layout;
    if layout.y == 0.0 {
        layout.y = math::round(layout.x / proportion * cell);
    } else if layout.x == 0.0 {
        layout.x = math::round(layout.y * proportion / cell);
    }
    layout
}

/// C integer division; a zero divisor gives 0 (what ARM's run-time
/// division does, x86 traps) instead of panicking. Only reachable when the
/// theme gives a grid dimension below 1, which ES logs as an error.
fn idiv(a: i32, b: i32) -> i32 {
    if b == 0 { 0 } else { a / b }
}

/// Binds an `<itemTemplate>` instance to a grid entry (batocera themes):
/// the view resolves the entry's bindings, typically with
/// `theme_ext::update_bindings(instance, &source_of(object))`.
pub type TemplateBinder<T> = Rc<dyn Fn(&T, &ComponentRef)>;

/// An `<itemTemplate>` of a batocera theme's `imagegrid`: one instance per
/// tile (a pool, re-bound when a tile shows another entry), drawn instead
/// of the tile.
struct GridTemplate {
    theme: Rc<ThemeData>,
    element: ThemeElement,
    /// Per tile: the entry it is bound to, whether it is the selected one,
    /// the instance.
    instances: Vec<(Option<i32>, bool, ComponentRef)>,
}

/// `class ImageGridComponent<T>`.
pub struct ImageGridComponent<T> {
    base: GuiComponentBase,
    list: IList<ImageGridData, T>,

    // IMAGES & ENTRIES
    entries_dirty: bool,
    last_cursor: i32,
    default_game_texture: String,
    default_folder_texture: String,

    // TILES
    last_row_partial: bool,
    auto_layout: Vec2,
    auto_layout_zoom: f32,
    /// Batocera's `setGridSizeOverride`: the columns and rows chosen for
    /// the system (both non-zero), replacing the theme's `autoLayout`.
    grid_size_override: Vec2,

    padding: Vec4,
    margin: Vec2,
    tile_size: Vec2,
    grid_dimension: Vec2i,
    theme: Option<Rc<ThemeData>>,
    tiles: Vec<GridTileComponent>,

    start_position: i32,

    /// `mCamera`, shared with the camera animation.
    camera: Rc<Cell<f32>>,
    camera_direction: f32,

    // MISCELLANEOUS
    animate: bool,
    center_selection: bool,
    scroll_loop: bool,
    scroll_direction: ScrollDirection,
    scroll_sound: String,
    image_source: ImageSource,
    cursor_changed_callback: Option<CursorChangedCallback>,

    /// Raised by the camera animation's finished callback: run
    /// `updateTiles(false)`.
    tiles_update_pending: Rc<Cell<bool>>,
    /// `updateTiles`' `previousTextures`, kept to reuse its buffer.
    previous_textures: Vec<Option<Rc<TextureResource>>>,

    /// The `<itemTemplate>` of a batocera theme (`None` otherwise).
    template: Option<Box<GridTemplate>>,
    /// What binds the template instances to the entries, kept whether
    /// the theme has a template or not: the views set it once, before
    /// their theme is applied.
    template_binder: Option<TemplateBinder<T>>,
    /// `isShowing()`: template instances made while shown are shown.
    showing: bool,
    /// A batocera theme: the view the tiles are themed from (Batocera's
    /// `mName`, the custom view's name; ES's tiles always read `grid`).
    batocera_view: Option<String>,
    /// Batocera's `mAllowVideo` and `mVideoDelay` (`showVideoAtDelay`,
    /// milliseconds): the selected tile plays its game's video.
    allow_video: bool,
    video_delay: f32,
    /// Batocera's mouse: a press and the tile under the pointer.
    mouse: mouse::GridMouse,
    /// Not in ES: the tiles' images load visible first
    /// ([`ImageGridComponent::set_deferred_tiles`]).
    deferred_tiles: bool,
    /// The rank of the next entry added.
    next_source_index: u32,
    /// Batocera's `groupBy`, `groupBands` and `sortBy` (`None` for a theme
    /// that uses none).
    arrangement: Option<Box<groups::Arrangement>>,
}

impl<T: ImageGridObject + 'static> Default for ImageGridComponent<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: ImageGridObject + 'static> ImageGridComponent<T> {
    /// `ImageGridComponent(window)`.
    pub fn new() -> Self {
        let screen = Vec2::new(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );

        let mut base = GuiComponentBase::new();
        base.set_size_raw(screen * 0.80);

        Self {
            base,
            list: IList::default(),

            entries_dirty: true,
            last_cursor: 0,
            default_game_texture: ":/cartridge.svg".to_owned(),
            default_folder_texture: ":/folder.svg".to_owned(),

            last_row_partial: false,
            auto_layout: Vec2::ZERO,
            auto_layout_zoom: 1.0,
            grid_size_override: Vec2::ZERO,

            padding: Vec4::default(),
            margin: screen * 0.07,
            tile_size: GridTileComponent::get_default_tile_size(),
            grid_dimension: Vec2i::default(),
            theme: None,
            tiles: Vec::new(),

            start_position: 0,

            camera: Rc::new(Cell::new(0.0)),
            camera_direction: 1.0,

            animate: true,
            center_selection: false,
            scroll_loop: false,
            scroll_direction: ScrollDirection::Vertically,
            scroll_sound: String::new(),
            image_source: ImageSource::Thumbnail,
            cursor_changed_callback: None,

            tiles_update_pending: Rc::new(Cell::new(false)),
            previous_textures: Vec::new(),
            template: None,
            showing: false,
            template_binder: None,
            batocera_view: None,
            allow_video: false,
            video_delay: 750.0,
            mouse: mouse::GridMouse::default(),
            deferred_tiles: false,
            next_source_index: 0,
            arrangement: None,
        }
    }

    /// Sets what binds the `<itemTemplate>` instances to the entries
    /// (batocera themes), now or for a template a later theme brings;
    /// without one, templates show unbound values.
    pub fn set_item_template_binder(&mut self, binder: Option<TemplateBinder<T>>) {
        self.template_binder = binder;
        if let Some(t) = &mut self.template {
            for inst in &mut t.instances {
                inst.0 = None;
            }
            self.entries_dirty = true;
        }
    }

    /// Whether the theme replaced the tiles with an `<itemTemplate>`.
    #[cfg(test)]
    pub fn has_item_template(&self) -> bool {
        self.template.is_some()
    }

    /// The item template instance shown by each tile.
    #[cfg(test)]
    pub fn template_instances(&self) -> Vec<ComponentRef> {
        self.template.as_ref().map_or(Vec::new(), |t| {
            t.instances.iter().map(|i| i.2.clone()).collect()
        })
    }

    /// `GridTileComponent::setSelected`'s storyboards for the item
    /// template instance of tile `tile` (Batocera's tile holds the
    /// template's components): `activate` / `deactivate` when its state
    /// changes.
    fn select_template(&mut self, tile: usize, selected: bool) {
        if let Some(inst) = self
            .template
            .as_mut()
            .and_then(|t| t.instances.get_mut(tile))
            && inst.1 != selected
        {
            inst.1 = selected;
            theme_ext::handle_template_storyboard(&inst.2, selected);
        }
    }

    /// The item template instance showing entry `index`.
    #[cfg(test)]
    pub fn template_instance_of(&self, index: i32) -> Option<ComponentRef> {
        self.template.as_ref().and_then(|t| {
            t.instances
                .iter()
                .find(|i| i.0 == Some(index))
                .map(|i| i.2.clone())
        })
    }

    /// Creates one template instance per tile.
    fn build_template_instances(&mut self) {
        let tile_size = self.tile_size;
        let count = self.tiles.len();
        let Some(t) = &mut self.template else {
            return;
        };
        t.instances.clear();
        for _ in 0..count {
            if let Some(inst) = theme_ext::instantiate_template(&t.theme, &t.element, tile_size) {
                if self.showing {
                    theme_ext::show_template(&inst, false);
                }
                t.instances.push((None, false, inst));
            }
        }
    }

    /// `add`.
    pub fn add(&mut self, name: &str, image_path: &str, obj: T) {
        if self.list.entries.is_empty() {
            self.next_source_index = 0;
        }
        if let Some(a) = &mut self.arrangement {
            a.invalidate();
        }
        let entry = Entry {
            name: name.to_owned(),
            object: obj,
            data: ImageGridData {
                texture_path: image_path.to_owned(),
                source_index: self.next_source_index,
            },
        };
        self.next_source_index += 1;

        IListComponent::add(self, entry);
        self.entries_dirty = true;
    }

    /// `setCursorChangedCallback`.
    pub fn set_cursor_changed_callback(&mut self, func: Option<CursorChangedCallback>) {
        self.cursor_changed_callback = func;
    }

    /// `getImageSource`.
    pub fn get_image_source(&self) -> ImageSource {
        self.image_source
    }

    /// The tiles (`mTiles`).
    #[cfg(test)]
    pub fn tiles(&self) -> &[GridTileComponent] {
        &self.tiles
    }

    /// `mGridDimension` (including the extra rows or columns).
    #[cfg(test)]
    pub fn grid_dimension(&self) -> Vec2i {
        self.grid_dimension
    }

    /// `mStartPosition`.
    #[cfg(test)]
    pub fn start_position(&self) -> i32 {
        self.start_position
    }

    /// `mTileSize`.
    #[cfg(test)]
    pub fn tile_size(&self) -> Vec2 {
        self.tile_size
    }

    /// `mLastRowPartial`.
    #[cfg(test)]
    pub fn last_row_partial(&self) -> bool {
        self.last_row_partial
    }

    /// `isVertical`.
    fn is_vertical(&self) -> bool {
        self.scroll_direction == ScrollDirection::Vertically
    }

    /// Runs the `updateTiles(false)` of a finished camera animation.
    fn flush_pending_tiles_update(&mut self) {
        if self.tiles_update_pending.replace(false) {
            self.update_tiles(false, true);
        }
    }

    /// `onCursorChanged`.
    fn cursor_changed(&mut self, state: CursorState) {
        if self.arrangement.is_some() {
            if self.has_groups() {
                self.group_cursor_changed(state);
                return;
            }
            // sorted: a moved entry is reached without an animation
            if self.arrange() {
                self.last_cursor = -1;
                self.start_position = 0;
            }
        }

        let cursor = self.list.cursor;
        if self.last_cursor == cursor {
            if state == CursorState::Stopped
                && let Some(cb) = &self.cursor_changed_callback
            {
                cb(state);
            }

            return;
        }

        let mut direction = cursor >= self.last_cursor;
        let diff = if direction {
            cursor - self.last_cursor
        } else {
            self.last_cursor - cursor
        };
        if self.is_scroll_loop() && diff as usize == self.list.entries.len().wrapping_sub(1) {
            direction = !direction;
        }

        let old_start = self.start_position;

        let vert = self.is_vertical();
        let gd = self.grid_dimension;
        let dim_scrollable = (if vert { gd.y } else { gd.x }) - 2 * EXTRAITEMS;
        let dim_opposite = if vert { gd.x } else { gd.y };

        let central_col = (f64::from(dim_scrollable) - 0.5) as i32 / 2;
        let max_central_col = dim_scrollable / 2;

        let old_col = idiv(self.last_cursor, dim_opposite);
        let col = idiv(cursor, dim_opposite);

        let last_col = idiv(self.list.entries.len() as i32 - 1, dim_opposite);

        let last_scroll = 0.max(last_col + 1 - dim_scrollable);

        let mut start_pos = 0.0f32;
        let end_pos = 1.0f32;

        if self.base.is_animation_playing(CAMERA_ANIMATION_SLOT) {
            start_pos = 0.0;
            self.base.cancel_animation(CAMERA_ANIMATION_SLOT);
            self.update_tiles(false, false);
        }

        if self.animate {
            let tile_count = self.tiles.len() as i32;

            let old_idx = self.last_cursor - self.start_position + (dim_opposite * EXTRAITEMS);
            let old_tile = (old_idx >= 0 && old_idx < tile_count).then_some(old_idx as usize);

            let mut new_idx = cursor - self.start_position + (dim_opposite * EXTRAITEMS);
            if self.is_scroll_loop() {
                if new_idx < 0 {
                    new_idx += self.list.entries.len() as i32;
                } else if new_idx >= tile_count {
                    new_idx -= self.list.entries.len() as i32;
                }
            }

            let new_tile = (new_idx >= 0 && new_idx < tile_count).then_some(new_idx as usize);

            for i in 0..self.tiles.len() {
                if self.tiles[i].is_selected() && Some(i) != old_tile && Some(i) != new_tile {
                    start_pos = 0.0;
                    self.tiles[i].set_selected(false, false, None, false);
                    self.select_template(i, false);
                }
            }

            let mut old_pos = Vec3::ZERO;

            if let Some(o) = old_tile
                && old_tile != new_tile
            {
                old_pos = self.tiles[o].get_background_position();
                self.tiles[o].set_selected(false, true, None, true);
                self.select_template(o, false);
            }

            if let Some(n) = new_tile {
                let p = if old_pos == Vec3::ZERO {
                    None
                } else {
                    Some(old_pos)
                };
                self.tiles[n].set_selected(true, true, p, true);
                self.select_template(n, true);
            }
        }

        let first_visible_col = idiv(self.start_position, dim_opposite);

        if (col < central_col || (col == 0 && col == central_col)) && !self.center_selection {
            self.start_position = 0;
        } else if (col - central_col) > last_scroll
            && !self.center_selection
            && !self.is_scroll_loop()
        {
            self.start_position = last_scroll * dim_opposite;
        } else if (max_central_col != central_col && col == first_visible_col + max_central_col)
            || col == first_visible_col + central_col
        {
            if col == first_visible_col + max_central_col {
                self.start_position = (col - max_central_col) * dim_opposite;
            } else {
                self.start_position = (col - central_col) * dim_opposite;
            }
        } else if old_col == first_visible_col + max_central_col {
            self.start_position = (col - max_central_col) * dim_opposite;
        } else {
            self.start_position = (col - central_col) * dim_opposite;
        }

        let last_cursor = self.last_cursor;
        self.last_cursor = cursor;

        self.camera_direction = if direction { -1.0 } else { 1.0 };
        self.camera.set(0.0);

        if last_cursor < 0 || !self.animate {
            let allow = self.animate && (last_cursor >= 0 || self.is_scroll_loop());
            self.update_tiles(allow, true);

            if let Some(cb) = &self.cursor_changed_callback {
                cb(state);
            }

            return;
        }

        if let Some(cb) = &self.cursor_changed_callback {
            cb(state);
        }

        let move_camera = old_start != self.start_position;

        let camera = self.camera.clone();
        let func = move |t: f32| {
            if !move_camera {
                return;
            }

            let t = t - 1.0; // cubic ease out
            let pct = math::lerp(0.0, 1.0, t * t * t + 1.0);
            let t = start_pos * (1.0 - pct) + end_pos * pct;

            camera.set(t);
        };

        let camera = self.camera.clone();
        let pending = self.tiles_update_pending.clone();
        self.base.set_animation(
            Box::new(LambdaAnimation::new(func, 250)),
            0,
            Some(Box::new(move || {
                camera.set(0.0);
                pending.set(true); // updateTiles(false)
            })),
            false,
            CAMERA_ANIMATION_SLOT,
        );
    }

    /// Not in ES (the game list views' images loaded visible first): the
    /// images of the tiles built from now on read their files when first
    /// drawn, or before on the loader thread
    /// (`ImageComponent::set_deferred`): those of the rows off the grid's
    /// area load in the background.
    pub fn set_deferred_tiles(&mut self) {
        self.deferred_tiles = true;
    }

    /// Batocera's `pageup` / `pagedown` on the grid: moves by the rows (the
    /// columns of a horizontal grid) in view, until
    /// [`Self::release_input`].
    pub fn page_input(&mut self, forward: bool) {
        let gd = self.grid_dimension;
        let (length, opposite) = if self.is_vertical() {
            (gd.y, gd.x)
        } else {
            (gd.x, gd.y)
        };
        let page = (length - 2 * EXTRAITEMS).max(1);
        let page = if forward { page } else { -page };
        if self.has_groups() {
            self.group_input(0, page);
        } else {
            self.list_input(page * opposite);
        }
    }

    /// The direction or the page button is released.
    pub fn release_input(&mut self) {
        self.end_group_input();
        self.stop_scrolling(false);
    }

    /// Ends the camera's and the bands' moves at once.
    pub fn finish_moves(&mut self) {
        self.base.finish_animation(CAMERA_ANIMATION_SLOT);
        self.base.finish_animation(groups::BAND_ANIMATION_SLOT);
    }

    /// The images the return from a game left for later go to the front of
    /// the loader thread's queue, those of the rows out of view first so
    /// that the visible ones load first (`TextureResource::hurry_reload`).
    pub fn hurry_reloads(&self) {
        let hurry = |visible: bool| {
            for tile in &self.tiles {
                let p = tile.get_position();
                let p = if self.is_vertical() { p.y } else { p.x };
                let size = self.base.size();
                let size = if self.is_vertical() { size.y } else { size.x };
                if ((0.0..=size).contains(&p) || self.has_groups()) == visible
                    && let Some(texture) = tile.get_texture()
                {
                    texture.hurry_reload();
                }
            }
        };
        hurry(false);
        hurry(true);
    }

    /// Batocera's `setGridSizeOverride`: the grid's columns and rows for
    /// this system; ignored unless both are non-zero. Takes effect at the
    /// next tile build (theme application).
    pub fn set_grid_size_override(&mut self, size: Vec2) {
        self.grid_size_override = size;
    }

    /// `buildTiles`: create and position tiles (`mTiles`).
    fn build_tiles(&mut self) {
        self.start_position = 0;
        self.tiles.clear();

        if self.grid_size_override.x != 0.0 && self.grid_size_override.y != 0.0 {
            self.auto_layout = self.grid_size_override;
        }

        self.calc_grid_dimension();

        if self.center_selection {
            let gd = self.grid_dimension;
            let dim_scrollable = (if self.is_vertical() { gd.y } else { gd.x }) - 2 * EXTRAITEMS;
            // ES quirk: the offset is counted in entries, not in rows.
            self.start_position -= (dim_scrollable as f32 / 2.0).floor() as i32;
        }

        let mut tile_distance = self.tile_size + self.margin;

        if self.auto_layout.x != 0.0 && self.auto_layout.y != 0.0 {
            let size = self.base.size();
            let x = (size.x
                - (self.margin.x * (self.auto_layout.x - 1.0))
                - self.padding.x
                - self.padding.z)
                / (self.auto_layout.x as i32) as f32;
            let y = (size.y
                - (self.margin.y * (self.auto_layout.y - 1.0))
                - self.padding.y
                - self.padding.w)
                / (self.auto_layout.y as i32) as f32;

            self.tile_size = Vec2::new(x, y);
            if let Some((tile, cols)) = self.band_tile_size(self.tile_size) {
                self.tile_size = tile;
                self.grid_dimension.x = cols;
            }
            tile_distance = self.tile_size + self.margin;
        }

        if self.has_groups() {
            self.build_group_tiles();
            if self.template.is_some() {
                self.build_template_instances();
            }
            return;
        }

        let vert = self.is_vertical();

        let mut start_position = self.tile_size / 2.0;

        start_position += Vec2::new(self.padding.x, self.padding.y);

        let gd = self.grid_dimension;
        let outer = if vert { gd.y } else { gd.x };
        let inner = if vert { gd.x } else { gd.y };
        self.tiles
            .reserve(usize::try_from(outer * inner).unwrap_or(0));

        // Layout tile size and position
        for y in 0..outer {
            for x in 0..inner {
                // In Vertical mod, tiles are ordered from left to right, then from top to bottom
                // In Horizontal mod, tiles are ordered from top to bottom, then from left to right
                let tx = if vert { x } else { y - EXTRAITEMS };
                let ty = if vert { y - EXTRAITEMS } else { x };

                // Create tiles
                self.tiles.push(self.new_tile(Vec3::new(
                    tx as f32 * tile_distance.x + start_position.x,
                    ty as f32 * tile_distance.y + start_position.y,
                    0.0,
                )));
            }
        }

        if self.template.is_some() {
            self.build_template_instances();
        }
    }

    /// `buildTiles`: a tile centered on `position`.
    fn new_tile(&self, position: Vec3) -> GridTileComponent {
        let mut tile = GridTileComponent::new();

        tile.set_position_v(position);
        tile.set_origin(0.5, 0.5);
        if self.deferred_tiles {
            tile.defer_image();
        }
        tile.set_image("");

        if let Some(theme) = &self.theme {
            let view = self.batocera_view.as_deref().unwrap_or("grid");
            tile.apply_theme(theme, view, "gridtile", theme_flags::ALL);
        }

        if self.auto_layout.x != 0.0 && self.auto_layout.y != 0.0 {
            tile.force_size(self.tile_size, self.auto_layout_zoom);
        }

        tile
    }

    /// `updateTiles(allowAnimation = true, updateSelectedState = true)`.
    fn update_tiles(&mut self, allow_animation: bool, update_selected_state: bool) {
        if self.tiles.is_empty() {
            return;
        }
        if self.has_groups() {
            self.reload_group_tiles();
            return;
        }

        // Stop updating the tiles at highest scroll speed
        if self.list.scroll_tier == 3 {
            for tile in &mut self.tiles {
                tile.set_selected(false, true, None, false);
                tile.set_image(&self.default_game_texture);
                tile.set_visible(false);
            }
            return;
        }

        // Temporary store previous textures so they can't be unloaded
        self.previous_textures.clear();
        for tile in &self.tiles {
            self.previous_textures.push(tile.get_texture());
        }

        // Update the tiles
        let gd = self.grid_dimension;
        let first_img =
            self.start_position - EXTRAITEMS * (if self.is_vertical() { gd.x } else { gd.y });
        for ti in 0..self.tiles.len() as i32 {
            self.update_tile_at_pos(ti, first_img + ti, allow_animation, update_selected_state);
        }

        if update_selected_state {
            self.last_cursor = self.list.cursor;
        }

        self.last_cursor = self.list.cursor;

        self.previous_textures.clear();
    }

    /// `updateTileAtPos`.
    fn update_tile_at_pos(
        &mut self,
        tile_pos: i32,
        mut img_pos: i32,
        allow_animation: bool,
        update_selected_state: bool,
    ) {
        let size = self.list.size();

        if self.is_scroll_loop() {
            if img_pos < 0 {
                img_pos += self.list.entries.len() as i32;
            } else if img_pos >= size {
                img_pos -= self.list.entries.len() as i32;
            }
        }

        let tile_count = self.tiles.len() as i32;
        let cursor = self.list.cursor;

        // If we have more tiles than we have to display images on screen, hide them
        if img_pos < 0 || img_pos >= size || tile_pos < 0 || tile_pos >= tile_count {
            // Same for tiles out of the buffer
            self.hide_tile(tile_pos as usize, allow_animation, update_selected_state);
        } else {
            self.load_tile(tile_pos as usize, img_pos);

            if update_selected_state {
                if img_pos == cursor && cursor != self.last_cursor {
                    let dif = cursor - tile_pos;
                    let mut idx = self.last_cursor - dif;

                    if idx < 0 || idx >= tile_count {
                        idx = 0;
                    }

                    let pos = self.tiles[idx as usize].get_background_position();
                    self.tiles[tile_pos as usize].set_selected(
                        true,
                        allow_animation,
                        Some(pos),
                        false,
                    );
                } else {
                    self.tiles[tile_pos as usize].set_selected(
                        img_pos == cursor,
                        allow_animation,
                        None,
                        false,
                    );
                }
            }

            self.bind_template(tile_pos as usize, img_pos, update_selected_state);
        }
    }

    /// `updateTileAtPos` for tile `ti` when it has no entry to show.
    fn hide_tile(&mut self, ti: usize, allow_animation: bool, update_selected_state: bool) {
        let tile = &mut self.tiles[ti];
        if update_selected_state {
            tile.set_selected(false, allow_animation, None, false);
        }

        tile.reset();
        tile.set_visible(false);
        if let Some(t) = &mut self.template
            && let Some(inst) = t.instances.get_mut(ti)
        {
            inst.0 = None;
        }
    }

    /// `updateTileAtPos`: tile `ti` shows the image of entry `img_pos`.
    fn load_tile(&mut self, ti: usize, img_pos: i32) {
        let entry = &self.list.entries[math::to_index(img_pos)];
        let tile = &mut self.tiles[ti];
        tile.set_visible(true);

        let image_path = &entry.data.texture_path;

        if resource_manager::file_exists(image_path) {
            tile.set_image(image_path);
        } else if entry.object.is_folder() {
            tile.set_image(&self.default_folder_texture);
        } else {
            tile.set_image(&self.default_game_texture);
        }

        // batocera: Batocera's `loadTile` (label, marquee, favorite and
        // cheevos flags of the `gridtile.*` sub-elements, the video)
        if tile.is_batocera() {
            load_batocera_tile(tile, &entry.name, &entry.object);
            let selected = img_pos == self.list.cursor;
            self.load_tile_video(ti, selected.then_some(img_pos));
        }
    }

    /// The video of tile `ti`, of entry `selected` (`None`: not the
    /// selected tile).
    ///
    /// Batocera gives every tile its path (checking that the file exists);
    /// only the selected tile plays it, so only its path is looked up, and
    /// the player opening it is the check (as the views' videos).
    fn load_tile_video(&mut self, ti: usize, selected: Option<i32>) {
        let tile = &mut self.tiles[ti];
        if !tile.has_video() {
            return;
        }
        match selected.filter(|_| self.allow_video) {
            Some(entry) => {
                let path = self.list.entries[math::to_index(entry)].object.video_path();
                tile.set_video(&path, Some(self.video_delay as u32));
            }
            None => tile.set_video("", None),
        }
    }

    /// The template instance of tile `ti`: bound once per entry,
    /// `activate` / `deactivate` on selection changes.
    fn bind_template(&mut self, ti: usize, img_pos: i32, update_selected_state: bool) {
        if let Some(t) = &mut self.template
            && let Some(inst) = t.instances.get_mut(ti)
        {
            if inst.0 != Some(img_pos) {
                inst.0 = Some(img_pos);
                if let Some(binder) = &self.template_binder {
                    binder(&self.list.entries[img_pos as usize].object, &inst.2);
                }
            }
            // `GridTileComponent::setSelected` (only when the selected
            // states are updated, as the tiles')
            let selected = img_pos == self.list.cursor;
            if update_selected_state {
                if selected != inst.1 {
                    inst.1 = selected;
                    theme_ext::handle_template_storyboard(&inst.2, selected);
                } else if !selected {
                    theme_ext::play_template_scroll(&inst.2);
                }
            }
        }
    }

    /// Where the camera moves the tiles.
    fn camera_offset(&self) -> Vec2 {
        if let Some(a) = self.arrangement.as_ref().filter(|a| a.grouped()) {
            return Vec2::new(0.0, -a.camera());
        }
        let offset = self.camera.get() * self.camera_direction;
        if self.is_vertical() {
            Vec2::new(0.0, offset * (self.tile_size.y + self.margin.y))
        } else {
            Vec2::new(offset * (self.tile_size.x + self.margin.x), 0.0)
        }
    }

    /// Where the camera and its band move tile `ti`. `trans`: with the
    /// camera.
    fn tile_transform(&self, ti: usize, trans: &Transform) -> Transform {
        let mut trans = *trans;
        if let Some(a) = &self.arrangement {
            let width = self.tile_size.x + self.margin.x;
            trans.translate(Vec3::new(a.tile_shift(ti, width), 0.0, 0.0));
        }
        trans
    }

    /// `calcGridDimension`: calculate how much tiles of size `mTileSize` we
    /// can fit in a grid of size `mSize` using a margin of size `mMargin`.
    fn calc_grid_dimension(&mut self) {
        // GRID_SIZE = COLUMNS * TILE_SIZE + (COLUMNS - 1) * MARGIN
        // <=> COLUMNS = (GRID_SIZE + MARGIN) / (TILE_SIZE + MARGIN)
        let mut grid_dimension = (self.base.size() + self.margin) / (self.tile_size + self.margin);

        if self.auto_layout.x != 0.0 && self.auto_layout.y != 0.0 {
            grid_dimension = self.auto_layout;
        }

        self.last_row_partial = grid_dimension.y.floor() != grid_dimension.y;

        // Ceil y dim so we can display partial last row
        self.grid_dimension = Vec2i::new(grid_dimension.x as i32, grid_dimension.y.ceil() as i32);

        // ES bug fixed: a tile size of 0 (or a tiny one, or a huge
        // autoLayout) gave infinite or millions of columns: `(int)INFINITY`
        // is undefined, the extra tiles below overflowed, and creating a
        // million themed tiles hung the frontend until it ran out of memory
        let clamped = Vec2i::new(
            self.grid_dimension
                .x
                .clamp(-MAX_GRID_DIMENSION, MAX_GRID_DIMENSION),
            self.grid_dimension
                .y
                .clamp(-MAX_GRID_DIMENSION, MAX_GRID_DIMENSION),
        );
        if clamped != self.grid_dimension {
            log::error!(
                "Theme defined grid dimension {} x {} above {MAX_GRID_DIMENSION}",
                self.grid_dimension.x,
                self.grid_dimension.y
            );
            self.grid_dimension = clamped;
        }

        // Grid dimension validation
        if self.grid_dimension.x < 1 {
            log::error!("Theme defined grid X dimension below 1");
        }
        if self.grid_dimension.y < 1 {
            log::error!("Theme defined grid Y dimension below 1");
        }

        // Add extra tiles to both sides : Add EXTRAITEMS before, EXTRAITEMS after
        if self.is_vertical() {
            self.grid_dimension.y += 2 * EXTRAITEMS;
        } else {
            self.grid_dimension.x += 2 * EXTRAITEMS;
        }
    }

    /// `isScrollLoop`.
    fn is_scroll_loop(&self) -> bool {
        if !self.scroll_loop {
            return false;
        }
        let gd = self.grid_dimension;
        let visible = if self.is_vertical() {
            gd.x * (gd.y - 2 * EXTRAITEMS)
        } else {
            gd.y * (gd.x - 2 * EXTRAITEMS)
        };
        // compared as size_t: a negative count is never <= the entry count
        visible >= 0 && visible as usize <= self.list.entries.len()
    }
}

impl<T: ImageGridObject + 'static> IListComponent for ImageGridComponent<T> {
    type EntryData = ImageGridData;
    type UserData = T;

    fn ilist(&self) -> &IList<ImageGridData, T> {
        &self.list
    }

    fn ilist_mut(&mut self) -> &mut IList<ImageGridData, T> {
        &mut self.list
    }

    fn on_scroll(&mut self, _amt: i32) {
        if !self.scroll_sound.is_empty() {
            Sound::get(&self.scroll_sound).play();
        }
    }

    fn on_cursor_changed(&mut self, state: CursorState) {
        self.cursor_changed(state);
    }
}

impl<T: ImageGridObject + 'static> GuiComponent for ImageGridComponent<T> {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value != 0 {
            let idx = if self.is_vertical() { 0 } else { 1 };

            let mut dir = [0i32; 2];
            if config.is_mapped_like("up", input) {
                dir[1 ^ idx] = -1;
            } else if config.is_mapped_like("down", input) {
                dir[1 ^ idx] = 1;
            } else if config.is_mapped_like("left", input) {
                dir[idx] = -1;
            } else if config.is_mapped_like("right", input) {
                dir[idx] = 1;
            }

            if dir != [0, 0] {
                if self.has_groups() {
                    self.group_input(dir[0], dir[1]);
                } else if self.is_vertical() {
                    self.list_input(dir[0] + dir[1] * self.grid_dimension.x);
                } else {
                    self.list_input(dir[0] + dir[1] * self.grid_dimension.y);
                }
                return true;
            }
        } else if config.is_mapped_like("up", input)
            || config.is_mapped_like("down", input)
            || config.is_mapped_like("left", input)
            || config.is_mapped_like("right", input)
        {
            self.release_input();
        }

        // GuiComponent::input
        self.base.input_children(config, input)
    }

    /// ES bug fixed: ES keeps the inherited `GuiComponent::onHide`, so a
    /// grid scrolling when its view is hidden keeps its velocity. The
    /// release is lost when the view is left while the key is held
    /// (`mLockInput` during the launch animation, the input manager closed
    /// during the game), and the grid scrolls by itself on return. Stop the
    /// scrolling first, then hide the children as ES does.
    fn on_hide(&mut self) {
        if self.get_scrolling_velocity() != 0 {
            self.release_input();
        }

        // GuiComponent::onHide
        self.base.hide_children();
        if self.batocera_view.is_some() {
            for tile in &mut self.tiles {
                tile.on_hide();
            }
        }
        self.showing = false;
        if let Some(t) = &self.template {
            for inst in &t.instances {
                theme_ext::hide_template(&inst.2, inst.1);
            }
        }
        for header in self.group_headers() {
            header.borrow_mut().on_hide();
        }
    }

    fn on_show(&mut self) {
        // GuiComponent::onShow
        self.base.show_children();
        // batocera: Batocera's tiles are children (their storyboards and
        // playlists run while shown)
        if self.batocera_view.is_some() {
            for tile in &mut self.tiles {
                tile.on_show();
            }
        }
        // the item template instances are the tiles' children in Batocera
        // (`GridTileComponent::onShow`): their videos play only while shown
        self.showing = true;
        if let Some(t) = &self.template {
            for inst in &t.instances {
                theme_ext::show_template(&inst.2, inst.1);
            }
        }
        for header in self.group_headers() {
            header.borrow_mut().on_show();
        }
    }

    fn top_window(&mut self, is_top: bool) {
        for c in &self.base.children {
            c.borrow_mut().top_window(is_top);
        }
        for inst in self.template.iter().flat_map(|t| &t.instances) {
            inst.2.borrow_mut().top_window(is_top);
        }
        for header in self.group_headers() {
            header.borrow_mut().top_window(is_top);
        }
    }

    fn on_screen_saver_activate(&mut self) {
        for c in &self.base.children {
            c.borrow_mut().on_screen_saver_activate();
        }
        for inst in self.template.iter().flat_map(|t| &t.instances) {
            inst.2.borrow_mut().on_screen_saver_activate();
        }
        for header in self.group_headers() {
            header.borrow_mut().on_screen_saver_activate();
        }
    }

    fn on_screen_saver_deactivate(&mut self) {
        for c in &self.base.children {
            c.borrow_mut().on_screen_saver_deactivate();
        }
        for inst in self.template.iter().flat_map(|t| &t.instances) {
            inst.2.borrow_mut().on_screen_saver_deactivate();
        }
        for header in self.group_headers() {
            header.borrow_mut().on_screen_saver_deactivate();
        }
    }

    // Batocera: the mouse, see `mouse`
    fn hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &Transform,
        hits: &mut crate::core::mouse::HitTest,
    ) -> bool {
        self.mouse_hit_test(x, y, parent_trans, hits)
    }
    fn on_mouse_click(&mut self, button: i32, pressed: bool, x: i32, y: i32) -> Option<bool> {
        Some(self.mouse_click(button, pressed, x, y))
    }
    fn on_mouse_move(&mut self, x: i32, y: i32) {
        self.mouse_move(x, y);
    }
    fn on_mouse_wheel(&mut self, delta: i32) -> bool {
        self.mouse_wheel(delta)
    }

    fn update(&mut self, delta_time: i32) {
        // GuiComponent::update
        self.base.update_self(delta_time);
        self.flush_pending_tiles_update();
        self.base.update_children(delta_time);

        self.list_update(delta_time);
        // Batocera: a press held on a tile
        self.update_long_click(delta_time);

        for tile in &mut self.tiles {
            tile.update(delta_time);
        }
        if let Some(t) = &self.template {
            for inst in &t.instances {
                inst.2.borrow_mut().update(delta_time);
                theme_ext::release_finished_template_storyboards(&inst.2);
            }
        }
        for header in self.group_headers() {
            header.borrow_mut().update(delta_time);
        }
    }

    /// ES quirk: the transform is `getTransform() * parentTrans` (reversed)
    /// and `isVisible()` is not checked. With a `batocera` theme, as
    /// Batocera: a hidden grid draws nothing, and the selected tile is
    /// clipped to the grid's box like the others.
    fn render(&mut self, parent_trans: &Transform) {
        let batocera = self.batocera_view.is_some();
        if batocera && !self.is_visible() {
            return;
        }
        self.flush_pending_tiles_update();

        // batocera: the entries grouped or sorted
        if self.arrangement.is_some() {
            self.prepare_arrangement();
        }

        let trans = self.get_transform() * *parent_trans;
        let mut tile_trans = trans;

        let offset = self.camera_offset();
        tile_trans.translate(Vec3::new(offset.x, offset.y, 0.0));

        // ES bug fixed: the entries are marked loaded only once tiles show
        // them (ES cleared the flag with no tiles yet, and tiles built
        // later without `updateTiles` stayed empty)
        if self.entries_dirty && !self.tiles.is_empty() {
            self.update_tiles(true, true);
            self.entries_dirty = false;
        }

        // Create a clipRect to hide tiles used to buffer texture loading
        let scale_x = trans.m[0];
        let scale_y = trans.m[5];

        let size = self.base.size();
        let pos = Vec2i::new(
            math::round(trans.translation().x) as i32,
            math::round(trans.translation().y) as i32,
        );
        let clip_size = Vec2i::new(
            math::round(size.x * scale_x) as i32,
            math::round(size.y * scale_y) as i32,
        );

        renderer::push_clip_rect(pos, clip_size);

        if self.arrangement.is_some() {
            self.render_group_headers(&tile_trans);
        }

        if let Some(t) = &self.template {
            // batocera `<itemTemplate>`: the instances replace the tiles
            let half = self.tile_size / 2.0;
            let mut selected = None;
            for (i, tile) in self.tiles.iter().enumerate() {
                let Some(inst) = t.instances.get(i) else {
                    continue;
                };
                if !tile.is_visible() || inst.0.is_none() {
                    continue;
                }
                if inst.1 {
                    selected = Some(i);
                    continue;
                }
                let p = tile.get_position();
                let mut it = self.tile_transform(i, &tile_trans);
                it.translate(Vec3::new(p.x - half.x, p.y - half.y, 0.0));
                inst.2.borrow_mut().render(&it);
            }
            // (batocera themes only: the selected instance is clipped too)
            if let Some(i) = selected {
                let p = self.tiles[i].get_position();
                let mut it = self.tile_transform(i, &tile_trans);
                it.translate(Vec3::new(p.x - half.x, p.y - half.y, 0.0));
                t.instances[i].2.borrow_mut().render(&it);
            }
            renderer::pop_clip_rect();
            self.list_render_title_overlay(&trans);
            self.base.render_children(&trans);
            return;
        }

        // Render all the tiles but the selected one
        let mut selected_tile = None;
        for i in 0..self.tiles.len() {
            // If it's the selected image, keep it for later, otherwise render it now
            if self.tiles[i].is_selected() {
                selected_tile = Some(i);
            } else if self.arrangement.is_none() {
                self.tiles[i].render(&tile_trans);
            } else {
                let trans = self.tile_transform(i, &tile_trans);
                self.tiles[i].render(&trans);
            }
        }

        // batocera: the selected tile is drawn inside the clip rectangle
        if !batocera {
            renderer::pop_clip_rect();
        }

        // Render the selected image on top of the others
        if let Some(i) = selected_tile {
            let trans = self.tile_transform(i, &tile_trans);
            self.tiles[i].render(&trans);
        }

        if batocera {
            renderer::pop_clip_rect();
        }

        self.list_render_title_overlay(&trans);

        self.base.render_children(&trans);
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        use theme_flags::*;

        // Apply theme to GuiComponent but not size property, which will be applied at the end of this function
        apply_theme_base(self, theme, view, element, properties ^ SIZE);

        // Keep the theme pointer to apply it on the tiles later on
        self.theme = Some(theme.clone());
        self.batocera_view = theme.is_batocera().then(|| view.to_owned());

        let screen = Vec2::new(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );

        let mut arrangement = None;
        if let Some(elem) = theme.get_element(view, element, "imagegrid") {
            if elem.has("margin") {
                self.margin = elem.get_vec2("margin") * screen;
            }

            if elem.has("padding") {
                self.padding =
                    elem.get_vec4("padding") * Vec4::new(screen.x, screen.y, screen.x, screen.y);
            }

            if elem.has("autoLayout") {
                self.auto_layout = elem.get_vec2("autoLayout");
                if theme.is_batocera() {
                    self.auto_layout =
                        batocera_auto_layout(self.auto_layout, elem, properties, screen);
                }
            }

            if elem.has("autoLayoutSelectedZoom") {
                self.auto_layout_zoom = elem.get_float("autoLayoutSelectedZoom");
            }

            if elem.has("imageSource") {
                let direction = elem.get_string("imageSource");
                self.image_source = if direction == "image" {
                    ImageSource::Image
                } else if direction == "marquee" {
                    ImageSource::Marquee
                } else {
                    ImageSource::Thumbnail
                };
            } else {
                self.image_source = ImageSource::Thumbnail;
            }

            if elem.has("scrollDirection") {
                self.scroll_direction = if elem.get_string("scrollDirection") == "horizontal" {
                    ScrollDirection::Horizontally
                } else {
                    ScrollDirection::Vertically
                };
            }

            if elem.has("centerSelection") {
                self.center_selection = elem.get_bool("centerSelection");

                if elem.has("scrollLoop") {
                    self.scroll_loop = elem.get_bool("scrollLoop");
                }
            }

            if elem.has("animate") {
                self.animate = elem.get_bool("animate");
            } else {
                self.animate = true;
            }

            if elem.has("gameImage") {
                let path = elem.get_string("gameImage");

                if !resource_manager::file_exists(path) {
                    log::warn!("Could not replace default game image, check path: {path}");
                } else {
                    let old_default_game_texture =
                        std::mem::replace(&mut self.default_game_texture, path.to_owned());

                    // mEntries are already loaded at this point,
                    // so we need to update them with new game image texture
                    for e in &mut self.list.entries {
                        if e.data.texture_path == old_default_game_texture {
                            e.data.texture_path.clone_from(&self.default_game_texture);
                        }
                    }
                }
            }

            if elem.has("folderImage") {
                let path = elem.get_string("folderImage");

                if !resource_manager::file_exists(path) {
                    log::warn!("Could not replace default folder image, check path: {path}");
                } else {
                    let old_default_folder_texture =
                        std::mem::replace(&mut self.default_folder_texture, path.to_owned());

                    // mEntries are already loaded at this point,
                    // so we need to update them with new folder image texture
                    for e in &mut self.list.entries {
                        if e.data.texture_path == old_default_folder_texture {
                            e.data.texture_path.clone_from(&self.default_folder_texture);
                        }
                    }
                }
            }

            if elem.has("scrollSound") {
                self.scroll_sound = elem.get_string("scrollSound").to_owned();
            }

            // batocera: the selected tile plays its video
            if theme.is_batocera() && elem.has("showVideoAtDelay") {
                self.video_delay = elem.get_float("showVideoAtDelay");
                self.allow_video = self.video_delay >= 0.0;
            } else {
                self.allow_video = false;
            }

            // batocera `<itemTemplate>`: replaces the tile drawing
            self.template = None;
            if theme.is_batocera()
                && let Some(template) = elem.item_template()
            {
                self.template = Some(Box::new(GridTemplate {
                    theme: theme.clone(),
                    element: template.clone(),
                    instances: Vec::new(),
                }));
            }

            // batocera: groups, on a vertical grid whose camera follows the
            // selection (`centerSelection` neither true nor `partial`)
            if theme.is_batocera() {
                let partial =
                    elem.has("centerSelection") && elem.get_string("centerSelection") == "partial";
                let groups = self.is_vertical() && !self.center_selection && !partial;
                arrangement = groups::Arrangement::from_theme(theme, view, elem, groups, screen.y);
            }
        }
        self.set_arrangement(arrangement);

        // We still need to manually get the grid tile size here,
        // so we can recalculate the new grid dimension, and THEN (re)build the tiles
        let elem = theme.get_element(view, "default", "gridtile");

        self.tile_size = match elem {
            Some(e) if e.has("size") => e.get_vec2("size") * screen,
            _ => GridTileComponent::get_default_tile_size(),
        };

        // Apply size property, will trigger a call to onSizeChanged() which will build the tiles
        // ES quirk: this second pass also resets the z-index to the default
        // and the visibility to true. Batocera's applies the z-index too
        // (a `batocera` theme's `zIndex` places the grid among the view's elements) and leaves
        // the visibility the first pass set.
        let second_pass = if theme.is_batocera() {
            SIZE | Z_INDEX | (properties & VISIBLE)
        } else {
            SIZE
        };
        apply_theme_base(self, theme, view, element, second_pass);

        // Trigger the call manually if the theme have no "imagegrid" element
        // ES quirk: `elem` is the "default" gridtile element by now, so the
        // tiles are built when the theme has no default gridtile.
        if elem.is_none() {
            self.build_tiles();
            // ES bug fixed: these tiles were never loaded (no
            // `updateTiles` after this `buildTiles`): they are at the next
            // frame
            self.entries_dirty = true;
        }
    }

    fn on_size_changed(&mut self) {
        self.build_tiles();
        self.update_tiles(true, true);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use super::*;
    use crate::core::backend::keycodes::{SDLK_DOWN, SDLK_LEFT, SDLK_RIGHT, SDLK_UP};
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    #[derive(Debug, Clone, PartialEq)]
    struct Obj {
        id: i32,
        folder: bool,
    }

    impl ImageGridObject for Obj {
        fn is_folder(&self) -> bool {
            self.folder
        }
    }

    type Grid = ImageGridComponent<Obj>;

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

    /// `n` PNG images of width `i + 1` (to recognize them on the tiles).
    fn images(n: usize) -> (tempfile::TempDir, Vec<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        let paths = (0..n)
            .map(|i| {
                let p = dir.path().join(format!("{i}.png"));
                image::RgbaImage::from_pixel(i as u32 + 1, 1, image::Rgba([1, 2, 3, 255]))
                    .save(&p)
                    .unwrap();
                p
            })
            .collect();
        (dir, paths)
    }

    /// The entry index shown by each tile (`None`: hidden).
    fn shown(g: &Grid) -> Vec<Option<i32>> {
        g.tiles()
            .iter()
            .map(|t| {
                t.is_tile_visible()
                    .then(|| t.get_texture().map_or(-1, |tex| tex.get_size().x - 1))
            })
            .collect()
    }

    fn selected(g: &Grid) -> Vec<usize> {
        g.tiles()
            .iter()
            .enumerate()
            .filter(|(_, t)| t.is_selected())
            .map(|(i, _)| i)
            .collect()
    }

    /// A theme with 128x72 tiles (10% of the screen), no margin, and the
    /// given extra imagegrid properties.
    fn grid_theme(extra: &str) -> Rc<ThemeData> {
        test_util::theme(&format!(
            r#"<view name="grid">
                <imagegrid name="gamegrid">
                    <margin>0 0</margin>
                    {extra}
                </imagegrid>
                <gridtile name="default"><size>0.1 0.1</size></gridtile>
            </view>"#
        ))
    }

    /// A themed grid of 512x288 (4x4 tiles) with `n` image entries.
    fn grid(n: usize, extra: &str) -> (Grid, tempfile::TempDir) {
        test_util::screen();
        let (dir, paths) = images(n);
        let mut g = Grid::new();
        for (i, p) in paths.iter().enumerate() {
            g.add(
                &format!("game {i}"),
                p.to_str().unwrap(),
                Obj {
                    id: i as i32,
                    folder: false,
                },
            );
        }
        let theme = grid_theme(&format!("<size>0.4 0.4</size>{extra}"));
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        (g, dir)
    }

    fn frame(g: &mut Grid, ms: i32) {
        g.update(ms);
    }

    /// A batocera theme's item template replaces the tiles: one pooled
    /// instance per tile, bound once per shown entry.
    #[test]
    fn item_templates_replace_the_tiles() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        crate::core::components::register_theme_extras();
        let rec = Recorder::install(1280, 720);
        let (dir, paths) = images(3);
        let mut g = Grid::new();
        for (i, p) in paths.iter().enumerate() {
            g.add(
                &format!("game {i}"),
                p.to_str().unwrap(),
                Obj {
                    id: i as i32,
                    folder: false,
                },
            );
        }
        let theme = test_util::theme_batocera(
            r#"<view name="grid">
                <imagegrid name="gamegrid">
                    <margin>0 0</margin><size>0.4 0.4</size>
                    <itemTemplate>
                        <text name="label"><text>x</text></text>
                    </itemTemplate>
                </imagegrid>
                <gridtile name="default"><size>0.1 0.1</size></gridtile>
            </view>"#,
        );
        let bound = Rc::new(RefCell::new(Vec::new()));
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        assert!(g.has_item_template());
        assert_eq!(g.template_instances().len(), g.tiles().len());
        let b = bound.clone();
        g.set_item_template_binder(Some(Rc::new(move |o: &Obj, _: &ComponentRef| {
            b.borrow_mut().push(o.id)
        })));
        g.render(&Transform::IDENTITY);
        assert_eq!(*bound.borrow(), vec![0, 1, 2]);
        let cmds = rec.frame();
        assert!(!cmds.is_empty(), "the instances are drawn");
        // the same entries are not bound again
        g.render(&Transform::IDENTITY);
        assert_eq!(bound.borrow().len(), 3);
        drop(dir);
    }

    /// Carbon's `Icons` view: the selection frame is a nine-patch two
    /// containers down the item template; the selected tile plays
    /// `activate` on every themed child at any depth, the tile losing the
    /// selection `deactivate`.
    #[test]
    fn item_template_children_play_the_selection_storyboards() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        crate::core::components::register_theme_extras();
        let _rec = Recorder::install(1280, 720);
        let (dir, paths) = images(2);
        let mut g = Grid::new();
        for (i, p) in paths.iter().enumerate() {
            g.add(
                &format!("game {i}"),
                p.to_str().unwrap(),
                Obj {
                    id: i as i32,
                    folder: false,
                },
            );
        }
        let theme = test_util::theme_batocera(
            r#"<view name="grid">
                <imagegrid name="gamegrid">
                    <margin>0 0</margin><size>0.4 0.4</size>
                    <itemTemplate>
                      <container name="inside">
                        <container name="selection">
                          <ninepatch>
                            <path>:/frame.png</path>
                            <color>000000B0</color>
                            <storyboard event="activate">
                              <animation property="color" to="FF0000FF"/>
                            </storyboard>
                            <storyboard event="deactivate">
                              <animation property="color" to="000000B0"/>
                            </storyboard>
                          </ninepatch>
                        </container>
                      </container>
                    </itemTemplate>
                </imagegrid>
                <gridtile name="default"><size>0.1 0.1</size></gridtile>
            </view>"#,
        );
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        g.on_show();
        g.render(&Transform::IDENTITY);
        use crate::core::components::i_list::IListComponent as _;
        use theme_ext::PropValue;
        let frame_color = |g: &Grid, i: i32| {
            let inst = g.template_instance_of(i).unwrap();
            let frame = theme_ext::template_extra_children(&inst)
                .into_iter()
                .find(|c| {
                    theme_ext::as_themed_ref(&*c.borrow())
                        .is_some_and(|t| t.theme_type() == "ninepatch")
                })
                .unwrap();
            let c = frame.borrow();
            theme_ext::as_themed_ref(&*c).unwrap().get_property("color")
        };
        assert_eq!(frame_color(&g, 0), Some(PropValue::Color(0xFF0000FF)));
        assert_eq!(frame_color(&g, 1), Some(PropValue::Color(0x000000B0)));

        g.set_cursor_index(1);
        g.update(16);
        g.render(&Transform::IDENTITY);
        assert_eq!(frame_color(&g, 0), Some(PropValue::Color(0x000000B0)));
        assert_eq!(frame_color(&g, 1), Some(PropValue::Color(0xFF0000FF)));
        drop(dir);
    }

    /// Batocera: the system's grid size replaces the theme's layout when
    /// the tiles are built.
    #[test]
    fn grid_size_override_sets_the_layout() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let (dir, paths) = images(10);
        let mut g = Grid::new();
        for (i, p) in paths.iter().enumerate() {
            g.add(
                &format!("game {i}"),
                p.to_str().unwrap(),
                Obj {
                    id: i as i32,
                    folder: false,
                },
            );
        }
        g.set_grid_size_override(Vec2::new(3.0, 2.0));
        let theme = grid_theme("<size>0.4 0.4</size>");
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        // 3 columns, 2 rows + 2 above + 2 below
        assert_eq!(g.grid_dimension(), Vec2i::new(3, 6));
        drop(dir);
    }

    #[test]
    fn tile_counts_are_bounded() {
        // ES bug fixed: a tile size of 0 gave infinite columns
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        for (tile, layout) in [
            ("0 0", ""),
            ("0.0001 0.0001", ""),
            ("0.1 0.1", "<autoLayout>100000 1000000</autoLayout>"),
        ] {
            let theme = test_util::theme(&format!(
                r#"<view name="grid">
                    <imagegrid name="gamegrid">
                        <margin>0 0</margin><size>0.4 0.4</size>{layout}
                    </imagegrid>
                    <gridtile name="default"><size>{tile}</size></gridtile>
                </view>"#
            ));
            let mut g = Grid::new();
            g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
            let gd = g.grid_dimension();
            assert_eq!(
                gd,
                Vec2i::new(MAX_GRID_DIMENSION, MAX_GRID_DIMENSION + 2 * EXTRAITEMS),
                "{tile} {layout}"
            );
            assert_eq!(g.tiles().len(), (gd.x * gd.y) as usize);
        }
    }

    #[test]
    fn defaults() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let g = Grid::new();
        assert_eq!(g.get_size(), Vec2::new(1280.0, 720.0) * 0.8);
        assert_eq!(g.margin, Vec2::new(1280.0, 720.0) * 0.07);
        assert_eq!(g.tile_size(), GridTileComponent::get_default_tile_size());
        assert_eq!(g.get_image_source(), ImageSource::Thumbnail);
        assert!(g.tiles().is_empty());
        assert!(g.animate);
        assert!(!g.center_selection);
        assert!(!g.scroll_loop);
    }

    #[test]
    fn vertical_layout_with_extra_rows() {
        let _lock = crate::core::test_lock::lock();
        let (g, _dir) = grid(10, "");
        assert_eq!(g.get_size(), Vec2::new(512.0, 288.0));
        assert_eq!(g.tile_size(), Vec2::new(128.0, 72.0));
        // 4 columns, 4 rows + 2 above + 2 below
        assert_eq!(g.grid_dimension(), Vec2i::new(4, 8));
        assert!(!g.last_row_partial());
        assert_eq!(g.tiles().len(), 32);
        // left to right, then top to bottom; the first two rows are above
        assert_eq!(
            g.tiles()[0].get_position(),
            Vec3::new(64.0, -2.0 * 72.0 + 36.0, 0.0)
        );
        assert_eq!(
            g.tiles()[9].get_position(),
            Vec3::new(64.0 + 128.0, 36.0, 0.0)
        );
        let mut expected = vec![None; 32];
        for (i, e) in expected.iter_mut().enumerate().skip(8).take(10) {
            *e = Some(i as i32 - 8);
        }
        assert_eq!(shown(&g), expected);
        assert_eq!(selected(&g), vec![8]);
    }

    #[test]
    fn horizontal_layout_with_extra_columns() {
        let _lock = crate::core::test_lock::lock();
        let (g, _dir) = grid(6, "<scrollDirection>horizontal</scrollDirection>");
        assert_eq!(g.grid_dimension(), Vec2i::new(8, 4));
        assert_eq!(g.tiles().len(), 32);
        // top to bottom, then left to right; the first two columns are left
        assert_eq!(
            g.tiles()[0].get_position(),
            Vec3::new(-2.0 * 128.0 + 64.0, 36.0, 0.0)
        );
        assert_eq!(
            g.tiles()[9].get_position(),
            Vec3::new(64.0, 72.0 + 36.0, 0.0)
        );
        let s = shown(&g);
        assert_eq!(
            s[8..14],
            [Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)]
        );
        assert!(s[..8].iter().all(Option::is_none));
        assert!(s[14..].iter().all(Option::is_none));

        // down moves one entry, right one column (4 entries)
        let cfg = keyboard();
        let mut g = g;
        assert!(g.input(&cfg, key(SDLK_DOWN, 1)));
        assert_eq!(g.list.cursor, 1);
        g.input(&cfg, key(SDLK_DOWN, 0));
        assert!(g.input(&cfg, key(SDLK_RIGHT, 1)));
        assert_eq!(g.list.cursor, 5);
        // releasing stops the scrolling
        g.input(&cfg, key(SDLK_RIGHT, 0));
        assert_eq!(g.get_scrolling_velocity(), 0);
    }

    #[test]
    fn partial_rows_and_grid_sizes() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        for (size, dim, partial) in [
            ("0.4 0.4", Vec2i::new(4, 8), false),
            ("0.5 0.45", Vec2i::new(5, 9), true),
            ("0.2 0.1", Vec2i::new(2, 5), false),
        ] {
            let mut g = Grid::new();
            let theme = grid_theme(&format!("<size>{size}</size>"));
            g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
            assert_eq!(g.grid_dimension(), dim, "{size}");
            assert_eq!(g.last_row_partial(), partial, "{size}");
            assert_eq!(g.tiles().len() as i32, dim.x * dim.y);
        }
    }

    /// Batocera's mouse: a drag moves the cursor a row per tile
    /// distance crossed, the rows scrolling after it; a press that dragged
    /// is no click, a click on the selected tile is OK.
    #[test]
    fn a_drag_scrolls_by_rows_and_is_no_click() {
        use crate::core::mouse::test_util as mouse;
        let _home = crate::test_support::TempHome::new();
        mouse::init();
        let log = mouse::push_input_log();
        let (mut g, _dir) = grid(40, "");
        let row = (g.tile_size.y + g.margin.y) as i32;
        assert!(row > 0);

        // half a row: nothing; past one row: the next row
        assert_eq!(g.on_mouse_click(1, true, 100, 400), Some(true));
        g.on_mouse_move(100, 400 - row / 2);
        assert_eq!(g.list.cursor, 0);
        g.on_mouse_move(100, 400 - row - row / 4);
        assert_eq!(g.list.cursor, 4);
        // two more rows: the camera scrolls after the cursor
        g.on_mouse_move(100, 400 - 3 * row - row / 4);
        assert_eq!(g.list.cursor, 12);
        frame(&mut g, 250);
        let start = g.start_position();
        assert!(start > 0 && start <= 12 && 12 < start + 16, "start {start}");
        // dragged back down a row
        g.on_mouse_move(100, 400 - row - 3 * row / 4);
        assert_eq!(g.list.cursor, 8);
        assert_eq!(
            g.on_mouse_click(1, false, 100, 400 - row - 3 * row / 4),
            Some(true)
        );
        crate::core::window::flush_deferred();
        assert!(log.borrow().is_empty(), "a drag is no click");

        // the selected tile clicked without a drag: OK
        frame(&mut g, 250);
        // the center of the selected tile, where it is drawn
        let tile = selected(&g)[0];
        let center = g.tiles[tile].get_position();
        let mut t = g.get_transform();
        let camera = g.camera.get() * g.camera_direction * (g.tile_size.y + g.margin.y);
        t.translate(Vec3::new(0.0, camera, 0.0));
        let p = t * Vec3::new(center.x, center.y, 0.0);
        let (x, y) = (p.x as i32, p.y as i32);
        let mut hits = crate::core::mouse::HitTest::new();
        assert!(g.hit_test(x, y, &Transform::IDENTITY, &mut hits));
        assert_eq!(g.mouse.hot_entry, 8);
        g.on_mouse_click(1, true, x, y);
        g.on_mouse_click(1, false, x, y);
        crate::core::window::flush_deferred();
        assert_eq!(*log.borrow(), ["1=a", "0=a"]);

        // held 500 ms on the selected tile: the long click, and the
        // release is no OK (it pressed the game menu's first row)
        thread_local! {
            static LONG_CLICKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        }
        fn long_click() {
            LONG_CLICKS.with(|c| c.set(c.get() + 1));
        }
        g.set_long_mouse_click(Some(long_click));
        let mut hits = crate::core::mouse::HitTest::new();
        g.hit_test(x, y, &Transform::IDENTITY, &mut hits);
        g.on_mouse_click(1, true, x, y);
        g.update(499);
        crate::core::window::flush_deferred();
        assert_eq!(LONG_CLICKS.with(std::cell::Cell::get), 0);
        g.update(1);
        crate::core::window::flush_deferred();
        assert_eq!(LONG_CLICKS.with(std::cell::Cell::get), 1);
        g.on_mouse_click(1, false, x, y);
        crate::core::window::flush_deferred();
        assert_eq!(*log.borrow(), ["1=a", "0=a"]);
        mouse::deinit();
    }

    #[test]
    fn cursor_moves_scroll_the_rows_and_reuse_tiles() {
        let _lock = crate::core::test_lock::lock();
        let (mut g, _dir) = grid(40, "");
        let ids: Vec<_> = g.tiles().iter().map(|t| t.id()).collect();
        let cfg = keyboard();

        // row 1 and 2: no scroll
        for (cursor, start) in [(4, 0), (8, 0), (12, 4), (16, 8), (20, 12)] {
            assert!(g.input(&cfg, key(SDLK_DOWN, 1)));
            g.input(&cfg, key(SDLK_DOWN, 0));
            assert_eq!(g.list.cursor, cursor);
            assert_eq!(g.start_position(), start, "cursor {cursor}");
            // the tiles are updated at the end of the camera animation
            frame(&mut g, 250);
            let s = shown(&g);
            assert_eq!(s[8], Some(start), "cursor {cursor}");
            let sel = selected(&g);
            assert_eq!(sel, vec![(cursor - start + 8) as usize]);
        }
        // the same tile objects are reused
        assert_eq!(g.tiles().iter().map(|t| t.id()).collect::<Vec<_>>(), ids);

        // the last rows stop scrolling: last column 9, last scroll 6
        g.set_cursor_index(39);
        frame(&mut g, 250);
        assert_eq!(g.start_position(), 24);
        let s = shown(&g);
        // 2 buffered rows above, rows 6..9, then nothing below
        assert_eq!(s[0], Some(16));
        assert_eq!(s[8], Some(24));
        assert_eq!(s[23], Some(39));
        assert!(s[24..].iter().all(Option::is_none));
        assert_eq!(selected(&g), vec![23]);

        // back to the top
        g.set_cursor_index(0);
        frame(&mut g, 250);
        assert_eq!(g.start_position(), 0);
        assert_eq!(selected(&g), vec![8]);
    }

    #[test]
    fn camera_animates_while_scrolling() {
        let _lock = crate::core::test_lock::lock();
        let (mut g, _dir) = grid(40, "");
        g.set_cursor_index(4);
        frame(&mut g, 250);
        g.set_cursor_index(8);
        frame(&mut g, 250);
        // moving down to row 3 scrolls by one row
        g.set_cursor_index(12);
        assert_eq!(g.camera_direction, -1.0);
        assert!(g.base().is_animation_playing(CAMERA_ANIMATION_SLOT));
        frame(&mut g, 125);
        assert_eq!(g.camera.get(), 0.875);
        // the tiles still show the old rows
        assert_eq!(shown(&g)[8], Some(0));
        frame(&mut g, 125);
        assert_eq!(g.camera.get(), 0.0);
        assert_eq!(shown(&g)[8], Some(4));

        // a move that doesn't scroll leaves the camera at 0
        g.set_cursor_index(13);
        frame(&mut g, 125);
        assert_eq!(g.camera.get(), 0.0);
        frame(&mut g, 125);

        // moving up: positive direction
        g.set_cursor_index(1);
        assert_eq!(g.camera_direction, 1.0);
    }

    #[test]
    fn interrupted_animation_updates_tiles_at_once() {
        let _lock = crate::core::test_lock::lock();
        let (mut g, _dir) = grid(40, "");
        g.set_cursor_index(12);
        frame(&mut g, 100);
        assert!(g.base().is_animation_playing(CAMERA_ANIMATION_SLOT));
        g.set_cursor_index(16);
        // the previous animation was cancelled and the tiles updated
        // (without the selected state): the camera restarts
        assert_eq!(g.camera.get(), 0.0);
        frame(&mut g, 250);
        assert_eq!(g.start_position(), 8);
        assert_eq!(shown(&g)[8], Some(8));
        assert_eq!(selected(&g), vec![16]);
    }

    #[test]
    fn without_animation_tiles_update_immediately() {
        let _lock = crate::core::test_lock::lock();
        let (mut g, _dir) = grid(40, "<animate>false</animate>");
        assert!(!g.animate);
        let calls = Rc::new(RefCell::new(Vec::new()));
        let c = calls.clone();
        g.set_cursor_changed_callback(Some(Rc::new(move |s| c.borrow_mut().push(s))));
        // jumping from row 0 to row 4 puts it on the central row (1)
        g.set_cursor_index(16);
        assert_eq!(g.start_position(), 12);
        assert_eq!(shown(&g)[8], Some(12));
        assert_eq!(selected(&g), vec![12]);
        assert_eq!(*calls.borrow(), vec![CursorState::Stopped]);
        assert!(!g.base().is_animation_playing(CAMERA_ANIMATION_SLOT));
    }

    #[test]
    fn cursor_callback_on_stop_without_move() {
        let _lock = crate::core::test_lock::lock();
        let (mut g, _dir) = grid(10, "");
        let calls = Rc::new(RefCell::new(Vec::new()));
        let c = calls.clone();
        g.set_cursor_changed_callback(Some(Rc::new(move |s| c.borrow_mut().push(s))));
        let cfg = keyboard();
        g.input(&cfg, key(SDLK_RIGHT, 1));
        assert_eq!(*calls.borrow(), vec![CursorState::Stopped]);
        // release: the cursor didn't move since, the STOPPED events (from
        // listInput(0) and stopScrolling) are passed on
        g.input(&cfg, key(SDLK_RIGHT, 0));
        assert_eq!(*calls.borrow(), vec![CursorState::Stopped; 3]);
        // a scrolling event without a move is dropped
        g.on_cursor_changed(CursorState::Scrolling);
        assert_eq!(calls.borrow().len(), 3);
    }

    #[test]
    fn hiding_stops_the_scrolling() {
        let _lock = crate::core::test_lock::lock();
        let (mut g, _dir) = grid(40, "");
        let calls = Rc::new(RefCell::new(Vec::new()));
        let c = calls.clone();
        g.set_cursor_changed_callback(Some(Rc::new(move |s| c.borrow_mut().push(s))));
        let cfg = keyboard();
        // held right past the first tier, then hidden: the release is lost
        g.input(&cfg, key(SDLK_RIGHT, 1));
        frame(&mut g, 600);
        assert!(g.is_scrolling());
        calls.borrow_mut().clear();
        g.on_hide();
        // ES bug fixed: the grid stopped (with its STOPPED event) and stays
        let cursor = g.list.cursor;
        assert_eq!(g.get_scrolling_velocity(), 0);
        assert_eq!(calls.borrow().first(), Some(&CursorState::Stopped));
        frame(&mut g, 2000);
        assert_eq!(g.list.cursor, cursor);

        // a grid that isn't scrolling gets no event
        calls.borrow_mut().clear();
        g.on_hide();
        assert!(calls.borrow().is_empty());
    }

    #[test]
    fn center_selection_and_scroll_loop() {
        let _lock = crate::core::test_lock::lock();
        let (mut g, _dir) = grid(
            20,
            "<centerSelection>true</centerSelection><scrollLoop>true</scrollLoop>",
        );
        assert!(g.is_scroll_loop());
        // ES quirk: floor(4 / 2) entries, not rows
        assert_eq!(g.start_position(), -2);
        // first image: -2 - 8 = -10, wrapped
        let s = shown(&g);
        assert_eq!(s[0], Some(10));
        assert_eq!(s[10], Some(0));
        // entry 0 is shown twice (wrapped), both tiles are selected
        assert_eq!(s[30], Some(0));
        assert_eq!(selected(&g), vec![10, 30]);

        // left from entry 0 wraps to the last entry, the direction is
        // reversed (a move of one back)
        let cfg = keyboard();
        g.input(&cfg, key(SDLK_LEFT, 1));
        g.input(&cfg, key(SDLK_LEFT, 0));
        assert_eq!(g.list.cursor, 19);
        assert_eq!(g.camera_direction, 1.0);
        frame(&mut g, 250);
        // row 4 goes to the central row: start at (4 - 1) * 4
        assert_eq!(g.start_position(), 12);
        let s = shown(&g);
        // the rows after the last one wrap around to the first entries
        assert_eq!(s[8], Some(12));
        assert_eq!(s[16], Some(0));
        assert!(s.iter().all(Option::is_some));
        assert_eq!(selected(&g), vec![15]);

        // not enough entries to fill the grid: no loop
        let (g, _dir) = grid(
            15,
            "<centerSelection>true</centerSelection><scrollLoop>true</scrollLoop>",
        );
        assert!(!g.is_scroll_loop());
        // scrollLoop is only read with centerSelection
        let (g, _dir) = grid(20, "<scrollLoop>true</scrollLoop>");
        assert!(!g.scroll_loop);
    }

    #[test]
    fn highest_scroll_tier_hides_tiles() {
        let _lock = crate::core::test_lock::lock();
        let (mut g, _dir) = grid(10, "");
        g.list.scroll_tier = 3;
        g.update_tiles(true, true);
        assert!(g.tiles().iter().all(|t| !t.is_tile_visible()));
        assert!(selected(&g).is_empty());
        // every tile gets the default game image
        assert!(g.tiles().iter().all(|t| t.get_texture().is_some()));
        g.list.scroll_tier = 0;
        g.update_tiles(true, true);
        assert_eq!(shown(&g)[8], Some(0));
        assert_eq!(selected(&g), vec![8]);
    }

    #[test]
    fn missing_images_use_the_default_textures() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let dir = tempfile::tempdir().unwrap();
        let folder_png = dir.path().join("folder.png");
        let game_png = dir.path().join("game.png");
        for (p, w) in [(&folder_png, 7), (&game_png, 9)] {
            image::RgbaImage::from_pixel(w, 1, image::Rgba([0, 0, 0, 255]))
                .save(p)
                .unwrap();
        }
        let mut g = Grid::new();
        g.add(
            "missing game",
            "/nonexistent/a.png",
            Obj {
                id: 0,
                folder: false,
            },
        );
        g.add(
            "missing folder",
            "/nonexistent/b.png",
            Obj {
                id: 1,
                folder: true,
            },
        );
        g.add(
            "default game",
            ":/cartridge.svg",
            Obj {
                id: 2,
                folder: false,
            },
        );
        let theme = grid_theme(&format!(
            "<size>0.4 0.4</size><gameImage>{}</gameImage><folderImage>{}</folderImage>",
            game_png.display(),
            folder_png.display()
        ));
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        assert_eq!(g.default_game_texture, game_png.to_str().unwrap());
        // entries using the old default are switched to the new one
        assert_eq!(
            g.list.entries[2].data.texture_path,
            game_png.to_str().unwrap()
        );
        let s = shown(&g);
        assert_eq!(s[8..11], [Some(8), Some(6), Some(8)]);

        // a missing replacement keeps the default
        let theme = grid_theme("<size>0.4 0.4</size><gameImage>/nonexistent.png</gameImage>");
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        assert_eq!(g.default_game_texture, game_png.to_str().unwrap());
    }

    #[test]
    fn theme_properties() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut g = Grid::new();
        let theme = grid_theme(
            r#"<pos>0.1 0.2</pos>
               <size>0.5 0.5</size>
               <padding>0.01 0.02 0.03 0.04</padding>
               <autoLayout>4 2</autoLayout>
               <autoLayoutSelectedZoom>1.5</autoLayoutSelectedZoom>
               <imageSource>marquee</imageSource>
               <scrollSound>/nonexistent.wav</scrollSound>
               <zIndex>12</zIndex>"#,
        );
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        assert_eq!(g.get_position(), Vec3::new(128.0, 144.0, 0.0));
        assert_eq!(g.get_image_source(), ImageSource::Marquee);
        assert_eq!(g.scroll_sound, "/nonexistent.wav");
        // ES quirk: the SIZE-only pass resets the z-index
        assert_eq!(g.get_z_index(), 0.0);
        // auto layout: 4x2 tiles filling the size minus the padding
        assert_eq!(g.grid_dimension(), Vec2i::new(4, 6));
        let screen = Vec2::new(1280.0, 720.0);
        let size = Vec2::new(0.5, 0.5) * screen;
        let pad = Vec4::new(0.01, 0.02, 0.03, 0.04) * Vec4::new(1280.0, 720.0, 1280.0, 720.0);
        let tile = Vec2::new(
            (size.x - pad.x - pad.z) / 4.0,
            (size.y - pad.y - pad.w) / 2.0,
        );
        assert_eq!(g.tile_size(), tile);
        assert_eq!(g.tiles()[0].default_properties().size, tile);
        assert_eq!(g.tiles()[0].selected_properties().size, tile * 1.5);
        // padding shifts the first tile
        assert_eq!(
            g.tiles()[8].get_position(),
            Vec3::new(tile.x / 2.0 + pad.x, tile.y / 2.0 + pad.y, 0.0)
        );

        // no imageSource: back to thumbnail
        let theme = grid_theme("<size>0.5 0.5</size>");
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        assert_eq!(g.get_image_source(), ImageSource::Thumbnail);
    }

    #[test]
    fn theme_without_default_gridtile_builds_tiles() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut g = Grid::new();
        let theme = test_util::theme(
            r#"<view name="grid">
                <imagegrid name="gamegrid"><margin>0 0</margin></imagegrid>
            </view>"#,
        );
        // no size, no gridtile: the tiles are built with the default size
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        assert_eq!(g.tile_size(), GridTileComponent::get_default_tile_size());
        assert!(!g.tiles().is_empty());
    }

    /// Tiles built after the entries were first drawn (a theme without
    /// default gridtile applied again, or entries drawn before any theme)
    /// are loaded at the next frame (ES left them empty).
    #[test]
    fn tiles_built_after_the_first_frame_are_loaded() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1280, 720);
        test_util::screen();
        let (dir, paths) = images(3);
        let mut g = Grid::new();
        for (i, p) in paths.iter().enumerate() {
            g.add(
                &format!("game {i}"),
                p.to_str().unwrap(),
                Obj {
                    id: i as i32,
                    folder: false,
                },
            );
        }
        // drawn before any theme: no tiles, the entries wait for them
        g.render(&Transform::IDENTITY);
        let theme = test_util::theme(
            r#"<view name="grid">
                <imagegrid name="gamegrid"><margin>0 0</margin><size>0.4 0.4</size></imagegrid>
            </view>"#,
        );
        let loaded =
            |g: &Grid| -> Vec<i32> { shown(g).into_iter().flatten().filter(|&i| i >= 0).collect() };
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        g.render(&Transform::IDENTITY);
        assert_eq!(loaded(&g), [0, 1, 2]);
        // applied again: rebuilt without `updateTiles`, loaded at the next
        // frame
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        assert!(loaded(&g).is_empty());
        g.render(&Transform::IDENTITY);
        assert_eq!(loaded(&g), [0, 1, 2]);
        drop(dir);
    }

    #[test]
    fn renders_clipped_tiles_then_the_selected_one() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        let (mut g, _dir) = grid(3, "");
        g.set_position(100.0, 50.0, 0.0);
        frame(&mut g, 16);
        g.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // 3 visible tiles x (background + image)
        assert_eq!(cmds.len(), 6);
        let clip = renderer::Rect::new(100, 50, 512, 288);
        assert!(cmds[..4].iter().all(|c| c.clip == clip));
        // the selected tile comes last, outside the clip rect
        let full = renderer::Rect::new(0, 0, 1280, 720);
        assert!(cmds[4..].iter().all(|c| c.clip == full));
        let x0 = cmds[4]
            .verts
            .iter()
            .map(|v| v.pos.x)
            .fold(f32::MAX, f32::min);
        // the selected (bigger) tile is centered on the first tile's center
        let sel = g.tiles()[8].selected_properties().size;
        // (setMatrix rounds the translation)
        assert_eq!(x0, (100.0 + 64.0 - sel.x / 2.0).round());
    }

    /// A batocera theme's `gridtile.*` elements: each shown tile gets its
    /// entry's name (without the favorite glyph when the tile shows the
    /// favorite flag) and favorite flag; the tiles are themed from the
    /// grid's (custom) view.
    #[test]
    fn batocera_tiles_get_labels_and_flags() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1280, 720);
        test_util::screen();

        #[derive(Debug, Clone, PartialEq)]
        struct Game(bool);
        impl ImageGridObject for Game {
            fn is_folder(&self) -> bool {
                false
            }
            fn is_favorite(&self) -> bool {
                self.0
            }
        }

        let (dir, paths) = images(2);
        let fav = paths[0].to_str().unwrap();
        let theme = test_util::theme_batocera(&format!(
            r#"<view name="grid">
                <imagegrid name="gamegrid"><margin>0 0</margin><size>0.4 0.4</size></imagegrid>
                <gridtile name="default"><size>0.1 0.1</size></gridtile>
               </view>
               <customView name="Tiles" inherits="grid">
                <text name="gridtile"><size>1 0.3</size></text>
                <image name="gridtile.favorite"><path>{fav}</path></image>
               </customView>"#
        ));
        let mut g: ImageGridComponent<Game> = ImageGridComponent::new();
        g.add("\u{F006} Sonic", paths[0].to_str().unwrap(), Game(true));
        g.add("Tails", paths[1].to_str().unwrap(), Game(false));
        g.apply_theme(&theme, "Tiles", "gamegrid", theme_flags::ALL);
        g.on_show();
        g.update(16);
        g.render(&Transform::IDENTITY);
        let tiles = g.tiles();
        let shown: Vec<_> = tiles.iter().filter(|t| t.is_tile_visible()).collect();
        assert_eq!(shown.len(), 2);
        assert!(shown.iter().all(|t| t.is_batocera()));
        assert_eq!(shown[0].label().unwrap().text(), "Sonic");
        assert!(shown[0].favorite().unwrap().is_visible());
        assert_eq!(shown[1].label().unwrap().text(), "Tails");
        assert!(!shown[1].favorite().unwrap().is_visible());
        drop(dir);

        // a RetroPie theme keeps ES's tiles
        let (g, _dir) = grid(2, "");
        assert!(g.tiles().iter().all(|t| !t.is_batocera()));
    }

    /// A batocera theme's grid takes its `zIndex` (ARTFLIX's `CoinOps
    /// Details` strip, z-index 8, goes under the info panel's bar at 9)
    /// and clips its selected tile to its box; a RetroPie theme's keeps
    /// ES's default z-index and draws the selected tile unclipped.
    #[test]
    fn batocera_grid_takes_its_z_index_and_clips_the_selected_tile() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        test_util::screen();
        let (dir, paths) = images(3);
        let theme = test_util::theme_batocera(
            r#"<view name="grid">
                <imagegrid name="gamegrid">
                    <margin>0 0</margin><size>0.4 0.4</size><zIndex>8</zIndex>
                </imagegrid>
                <gridtile name="default"><size>0.1 0.1</size></gridtile>
               </view>"#,
        );
        let mut g = Grid::new();
        g.set_default_z_index(20.0);
        for (i, p) in paths.iter().enumerate() {
            let obj = Obj {
                id: i as i32,
                folder: false,
            };
            g.add(&format!("game {i}"), p.to_str().unwrap(), obj);
        }
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        assert_eq!(g.get_z_index(), 8.0);
        g.set_position(100.0, 50.0, 0.0);
        frame(&mut g, 16);
        g.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert!(!cmds.is_empty());
        let clip = renderer::Rect::new(100, 50, 512, 288);
        assert!(cmds.iter().all(|c| c.clip == clip));
        // hidden, it draws nothing
        g.set_visible(false);
        g.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());
        drop(dir);

        // ES: the second pass resets the z-index to the default
        let (mut g, _dir) = grid(3, "<zIndex>8</zIndex>");
        g.set_default_z_index(20.0);
        let theme = grid_theme("<size>0.4 0.4</size><zIndex>8</zIndex>");
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        assert_eq!(g.get_z_index(), 20.0);
    }

    /// Batocera's `mIsDefaultImage`: a tile showing the default cartridge
    /// draws its entry's name in white over it, centered in the tile's
    /// box from 10 % / 20 % (80 % x 70 %), even when the theme hides the
    /// label (ARTFLIX's `gridtile` text of height 0) or has none; a tile
    /// with its own picture keeps the label hidden.
    #[test]
    fn batocera_default_images_show_the_name() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1280, 720);
        test_util::screen();
        let (dir, paths) = images(1);
        for label in [
            "<text name=\"gridtile\"><color>80808080</color><size>1 0</size></text>",
            "",
        ] {
            let theme = test_util::theme_batocera(&format!(
                r#"<view name="grid">
                    <imagegrid name="gamegrid"><margin>0 0</margin><size>0.4 0.4</size></imagegrid>
                    <gridtile name="default"><size>0.1 0.1</size></gridtile>
                    {label}
                   </view>"#
            ));
            let mut g = Grid::new();
            g.add(
                "10-Yard Fight [nes]",
                "/nonexistent/a.png",
                Obj {
                    id: 0,
                    folder: false,
                },
            );
            g.add(
                "Zynax [nes]",
                paths[0].to_str().unwrap(),
                Obj {
                    id: 1,
                    folder: false,
                },
            );
            g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
            g.on_show();
            frame(&mut g, 16);
            let shown: Vec<_> = g.tiles().iter().filter(|t| t.is_tile_visible()).collect();
            assert_eq!(shown.len(), 2);

            let tile = shown[0];
            let l = tile.label().expect("a label for the default image");
            assert!(l.is_visible());
            assert_eq!(l.text(), "10-Yard Fight [nes]");
            assert_eq!(l.get_color(), 0xFFFFFFFF);
            let size = tile.get_size();
            let pos = l.get_position();
            assert_eq!((pos.x, pos.y), (size.x * 0.1, size.y * 0.2));
            assert_eq!(l.get_size(), Vec2::new(size.x * 0.8, size.y * 0.7));

            // a picture of its own: no name
            assert!(shown[1].label().is_none_or(|l| !l.is_visible()));
        }
        drop(dir);
    }

    /// Batocera's `autoLayout` with a zero axis: computed from the grid's
    /// proportion and `cellProportion` (carbon's `Icons` view: 4 columns
    /// of 2 rows); ES ignores it.
    #[test]
    fn batocera_auto_layout_computes_a_zero_axis() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1280, 720);
        test_util::screen();
        let grid = |batocera: bool, layout: &str| {
            let xml = format!(
                r#"<view name="grid">
                    <imagegrid name="gamegrid"><margin>0 0</margin>
                    <pos>0.025 0.16</pos><size>0.950 0.84</size>
                    <autoLayout>{layout}</autoLayout><cellProportion>0.99</cellProportion>
                    </imagegrid>
                    <gridtile name="default"><size>0.1 0.1</size></gridtile>
                   </view>"#
            );
            let theme = if batocera {
                test_util::theme_batocera(&xml)
            } else {
                test_util::theme(&xml.replace("<cellProportion>0.99</cellProportion>", ""))
            };
            let mut g: ImageGridComponent<Obj> = ImageGridComponent::new();
            g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
            g
        };
        // 0.95 x 0.84 of 16:9: proportion 2.01, columns round(2 x 2.01 / 0.99)
        let g = grid(true, "0 2");
        assert_eq!(g.grid_dimension(), Vec2i::new(4, 2 + 2 * EXTRAITEMS));
        let w = (1280.0 * 0.95f32) / 4.0;
        assert!((g.tile_size().x - w).abs() < 0.01);
        // rows from columns
        let g = grid(true, "4 0");
        assert_eq!(g.grid_dimension(), Vec2i::new(4, 2 + 2 * EXTRAITEMS));
        // ES: the tiles keep their size
        let g = grid(false, "0 2");
        assert_eq!(g.tile_size(), Vec2::new(128.0, 72.0));
    }

    /// Batocera's `showVideoAtDelay`: the selected tile gets its game's
    /// video with the grid's delay, the others none; the fastest scroll
    /// stops it.
    #[test]
    fn batocera_selected_tile_gets_its_video() {
        let _env = crate::core::components::video_component::tests::TestEnv::new();
        let _rec = Recorder::install(1280, 720);
        test_util::screen();

        #[derive(Debug, Clone, PartialEq)]
        struct Game(&'static str);
        impl ImageGridObject for Game {
            fn is_folder(&self) -> bool {
                false
            }
            fn video_path(&self) -> String {
                self.0.to_owned()
            }
        }

        let (dir, paths) = images(3);
        let theme = test_util::theme_batocera(
            r#"<view name="grid">
                <imagegrid name="gamegrid"><margin>0 0</margin><size>0.4 0.4</size>
                    <showVideoAtDelay>250</showVideoAtDelay></imagegrid>
                <gridtile name="default"><size>0.1 0.1</size></gridtile>
               </view>"#,
        );
        let mut g: ImageGridComponent<Game> = ImageGridComponent::new();
        g.add("A", paths[0].to_str().unwrap(), Game("/v/a.mp4"));
        g.add("B", paths[1].to_str().unwrap(), Game("/v/b.mp4"));
        g.add("C", paths[2].to_str().unwrap(), Game(""));
        g.apply_theme(&theme, "grid", "gamegrid", theme_flags::ALL);
        g.on_show();
        g.update(16);
        let players = |g: &ImageGridComponent<Game>| {
            g.tiles()
                .iter()
                .filter_map(|t| t.video())
                .map(|v| v.borrow().video().video_path().to_owned())
                .collect::<Vec<_>>()
        };
        // only the selected tile has a player, playing its game's video
        // after the grid's delay
        let playing = players(&g);
        assert_eq!(playing, ["/v/a.mp4"]);
        let tile = g.tiles().iter().find(|t| t.video().is_some()).unwrap();
        assert!(tile.is_selected());
        assert_eq!(
            tile.video().unwrap().borrow().video().config().start_delay,
            250
        );

        // the next game: the first tile's video stops, the second plays
        IListComponent::list_input(&mut g, 1);
        IListComponent::list_input(&mut g, 0);
        g.update(300);
        let mut playing = players(&g);
        playing.sort();
        assert_eq!(playing, ["", "/v/b.mp4"]);

        // a game without a video: nothing plays
        IListComponent::list_input(&mut g, 1);
        IListComponent::list_input(&mut g, 0);
        g.update(300);
        assert!(players(&g).iter().all(String::is_empty));
        drop(dir);

        // without `showVideoAtDelay`, or with a RetroPie theme: no video
        let (g, _dir) = grid(2, "");
        assert!(g.tiles().iter().all(|t| !t.has_video()));
    }
}
