//! Port of `es-app/src/components/TextListComponent.h`.
//!
//! A graphical list. Supports multiple colors for rows and scrolling.
//!
//! `TextListComponent<T>` is a class template deriving from
//! `IList<TextListData, T>` in ES: gamelists use `FileData*`, other lists
//! other types. Here it embeds an [`IList<TextListData, T>`](IList) and
//! implements [`IListComponent`] (see `i_list`'s module docs), so the
//! inherited `IList` API (`set_cursor`, `get_selected`, `remove`, `clear`,
//! `stop_scrolling`, `is_scrolling`, `set_viewport_top`, ...) comes from that
//! trait.
//!
//! Per-frame cost is O(visible entries) and allocation free once the
//! visible entries' text caches exist (built lazily on first display, like
//! ES): the selected entry's marquee width (ES measures it, upper-casing a
//! copy, every frame) and the marquee speed are cached until the name, the
//! case or the font changes; a cache is only recolored when its color
//! changes; the favorite icon is only resized when its size changes.
//!
//! Batocera (V4): an entry may carry an image drawn with its text, the
//! region flag Batocera draws as a glyph ([`EntryIcon`]). The images are
//! made when first drawn (one per flag shown, resource SVGs rasterized at
//! the text's height and shared through the SVG raster cache); entries
//! without one cost one test per drawn row.
//!
//! Batocera themes get Batocera's layout of the rows (its
//! `TextListComponent::render`, [`TextListComponent::render_batocera`]):
//! from the top of the box, scrolled by a camera centering the cursor's
//! row, clipped at the box, `lines` rows per box when the theme says so.
//! So do RetroPie themes on a Batocera installation (owner's decision);
//! elsewhere they keep ES's render. Cost: the same per frame (a few
//! float operations for the camera instead of `viewportTop`).

use std::rc::Rc;

use crate::core::components::component_list::CursorChangedCallback;
use crate::core::components::i_list::{CursorState, Entry, IList, IListComponent};
use crate::core::components::image_component::ImageComponent;
use crate::core::gui_component::{GuiComponent, GuiComponentBase, apply_theme_base};
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{self, Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer::{self, Blend};
use crate::core::resources::font::{DEFAULT_LINE_SPACING, Font, TextCache, font_size_medium};
use crate::core::settings;
use crate::core::sound::Sound;
use crate::core::theme_data::{ThemeData, theme_flags};
use crate::core::utils::string_util;

/// `struct TextListData`.
#[derive(Debug, Default)]
pub struct TextListData {
    pub color_id: u32,
    /// `textCache` (`std::shared_ptr<TextCache>`), built on first display.
    pub text_cache: Option<TextCache>,
    /// The color last applied to `text_cache` (ES recolors it every frame).
    pub text_cache_color: u32,
    /// Batocera (V4): the image drawn with the text.
    pub icon: Option<EntryIcon>,
}

/// An image drawn with an entry's text at the text's height (Batocera's
/// region flag glyph, V4): before the text, or after it. Two bytes per
/// entry: the image is an index of the list's icon paths
/// ([`TextListComponent::set_icon_paths`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryIcon {
    /// The image, an index of the icon paths.
    pub index: u8,
    /// Before the text (else after it).
    pub before: bool,
}

/// The width and height of an entry icon for `font`: the height of its
/// capital letters, the 4:3 ratio of the flags.
fn entry_icon_size(font: &Font) -> Vec2 {
    let h = font.get_letter_height().round();
    Vec2::new((h * 4.0 / 3.0).round(), h)
}

/// `TextListComponent::Alignment`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    /// `ALIGN_LEFT`
    Left,
    /// `ALIGN_CENTER`
    Center,
    /// `ALIGN_RIGHT`
    Right,
}

/// `std::function<bool(const T&)>` of `setFavoriteIndicatorCallback`.
pub type FavoriteIndicatorCallback<T> = Box<dyn Fn(&T) -> bool>;

/// `REFRESH_LIST_CURSOR_POS`: flag to re-evaluate list cursor position in
/// visible list section (pass it to `set_viewport_top`).
pub const REFRESH_LIST_CURSOR_POS: i32 = -1;

/// `COLOR_ID_COUNT`.
pub const COLOR_ID_COUNT: usize = 2;

/// The selected entry's measured width (see the module docs).
struct MarqueeText {
    font: Rc<Font>,
    uppercase: bool,
    name: String,
    length: f32,
}

/// `Math::max` (`a > b ? a : b`).
fn max(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// `class TextListComponent<T>`.
pub struct TextListComponent<T> {
    base: GuiComponentBase,
    list: IList<TextListData, T>,

    marquee_offset: i32,
    marquee_offset2: i32,
    marquee_time: i32,

    alignment: Alignment,
    horizontal_margin: f32,

    cursor_changed_callback: Option<CursorChangedCallback>,

    font: Rc<Font>,
    uppercase: bool,
    line_spacing: f32,
    selector_height: f32,
    selector_offset_y: f32,
    selector_color: u32,
    selector_color_end: u32,
    selector_color_gradient_horizontal: bool,
    selected_color: u32,
    scroll_sound: String,
    favorite_indicator_callback: Option<FavoriteIndicatorCallback<T>>,
    colors: [u32; COLOR_ID_COUNT],
    viewport_height: i32,
    cursor_prev: i32,

    selector_image: ImageComponent,
    favorite_icon: ImageComponent,
    favorite_icon_visible: bool,
    /// The images of the entry icons, by index (see [`EntryIcon`]).
    icon_paths: &'static [&'static str],
    /// The entry icons drawn so far, by index (made when first drawn).
    entry_icons: Vec<(u8, ImageComponent)>,

    marquee_text: Option<MarqueeText>,
    /// The marquee speed and the font it was measured with.
    marquee_speed: Option<(Rc<Font>, f32)>,

    /// Whether the theme applied last is a Batocera theme, or any theme on
    /// a Batocera installation: Batocera's render
    /// ([`render_batocera`](Self::render_batocera)).
    batocera: bool,
    /// Batocera's `mLineCount` (`lines`): the rows per box, -1 for the
    /// font's row height.
    line_count: i32,
}

impl<T: 'static> Default for TextListComponent<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: 'static> TextListComponent<T> {
    /// `TextListComponent(window)`.
    pub fn new() -> Self {
        let font = Font::get(font_size_medium() as i32, Font::get_default_path());
        let line_spacing = 1.5;
        let selector_height = font.get_size() as f32 * line_spacing;

        let mut favorite_icon = ImageComponent::new();
        favorite_icon.set_image(":/heart_filled.svg", false);

        Self {
            base: GuiComponentBase::new(),
            list: IList::default(),

            marquee_offset: 0,
            marquee_offset2: 0,
            marquee_time: 0,

            alignment: Alignment::Center,
            horizontal_margin: 0.0,

            cursor_changed_callback: None,

            font,
            uppercase: false,
            line_spacing,
            selector_height,
            selector_offset_y: 0.0,
            selector_color: 0x000000FF,
            selector_color_end: 0x000000FF,
            selector_color_gradient_horizontal: true,
            selected_color: 0,
            scroll_sound: String::new(),
            favorite_indicator_callback: None,
            colors: [0x0000FFFF, 0x00FF00FF],
            // ES leaves it uninitialized until the first render.
            viewport_height: 0,
            cursor_prev: -1,

            selector_image: ImageComponent::new(),
            favorite_icon,
            favorite_icon_visible: true,
            icon_paths: &[],
            entry_icons: Vec::new(),

            marquee_text: None,
            marquee_speed: None,

            batocera: false,
            line_count: -1,
        }
    }

    /// `add(name, obj, colorId)`: list management stuff.
    pub fn add(&mut self, name: &str, obj: T, color_id: u32) {
        self.add_with_icon(name, obj, color_id, None);
    }

    /// `add` with an image drawn with the text (Batocera, V4).
    pub fn add_with_icon(&mut self, name: &str, obj: T, color_id: u32, icon: Option<EntryIcon>) {
        debug_assert!((color_id as usize) < COLOR_ID_COUNT);

        let entry = Entry {
            name: name.to_owned(),
            object: obj,
            data: TextListData {
                color_id,
                text_cache: None,
                text_cache_color: 0,
                icon,
            },
        };
        IListComponent::add(self, entry);
    }

    /// Sets the images of the entry icons (Batocera, V4).
    pub fn set_icon_paths(&mut self, paths: &'static [&'static str]) {
        self.icon_paths = paths;
        self.entry_icons.clear();
    }

    /// `setAlignment`.
    pub fn set_alignment(&mut self, align: Alignment) {
        self.alignment = align;
    }

    /// `setCursorChangedCallback`.
    pub fn set_cursor_changed_callback(&mut self, func: Option<CursorChangedCallback>) {
        self.cursor_changed_callback = func;
    }

    /// `setFavoriteIndicatorCallback`.
    pub fn set_favorite_indicator_callback(&mut self, func: Option<FavoriteIndicatorCallback<T>>) {
        self.favorite_indicator_callback = func;
    }

    /// `setFont`.
    pub fn set_font(&mut self, font: Rc<Font>) {
        self.font = font;
        for e in &mut self.list.entries {
            e.data.text_cache = None;
        }
    }

    /// `setUppercase`.
    pub fn set_uppercase(&mut self, uppercase: bool) {
        self.uppercase = uppercase;
        for e in &mut self.list.entries {
            e.data.text_cache = None;
        }
    }

    /// `setSelectorHeight`.
    pub fn set_selector_height(&mut self, selector_scale: f32) {
        self.selector_height = selector_scale;
    }

    /// `setSelectorOffsetY`.
    pub fn set_selector_offset_y(&mut self, selector_offset_y: f32) {
        self.selector_offset_y = selector_offset_y;
    }

    /// `setSelectorColor`.
    pub fn set_selector_color(&mut self, color: u32) {
        self.selector_color = color;
    }

    /// `setSelectorColorEnd`.
    pub fn set_selector_color_end(&mut self, color: u32) {
        self.selector_color_end = color;
    }

    /// `setSelectorColorGradientHorizontal`.
    pub fn set_selector_color_gradient_horizontal(&mut self, horizontal: bool) {
        self.selector_color_gradient_horizontal = horizontal;
    }

    /// `setSelectedColor`.
    pub fn set_selected_color(&mut self, color: u32) {
        self.selected_color = color;
    }

    /// `setColor`.
    pub fn set_color(&mut self, id: u32, color: u32) {
        self.colors[id as usize] = color;
    }

    /// `setLineSpacing`.
    pub fn set_line_spacing(&mut self, line_spacing: f32) {
        self.line_spacing = line_spacing;
    }

    /// `mFont`.
    pub fn get_font(&self) -> &Rc<Font> {
        &self.font
    }

    /// The entries (`mEntries`).
    pub fn entries(&self) -> &[Entry<TextListData, T>] {
        &self.list.entries
    }

    /// `mCursor`.
    pub fn cursor(&self) -> i32 {
        self.list.cursor
    }

    /// `viewportTop`.
    fn viewport_top(&mut self) -> i32 {
        let viewport_top_max = self.size() - self.viewport_height;
        let mut top_new = self.list.viewport_top;

        if self.cursor_prev == -1 {
            self.cursor_prev = self.list.cursor;
        }

        let cursor = self.list.cursor;
        let height = self.viewport_height;
        let delta = cursor - self.cursor_prev;

        if settings::get_bool("UseFullscreenPaging") {
            // delta may be greater/less than +/-mViewportHeight on re-sorting of list
            if delta <= -height
                || delta >= height
                // keep cursor sticky at position unless the user navigates
                // to the middle of the viewport
                || (delta < 0 && cursor - self.list.viewport_top < height / 2)
                || (delta > 0 && cursor - self.list.viewport_top > height / 2)
            {
                top_new += delta;
            }
            // no match above will place the cursor more towards the middle
        } else {
            // put cursor in middle of visible list
            top_new = cursor - height / 2;
        }

        if cursor <= height / 2 {
            top_new = 0;
        } else if cursor >= viewport_top_max + height / 2 {
            top_new = viewport_top_max;
        }

        // ES bug fixed: with UseFullscreenPaging, a page from the bottom row
        // can move the top out of [0, viewportTopMax] while the cursor is
        // outside the clamped zones above: below 0 the list draws no row at
        // all (`render` compares it as unsigned), above the maximum it
        // leaves blank rows at the end. Without paging the top is always in
        // range already.
        top_new.clamp(0, viewport_top_max)
    }

    /// The width of the selected entry's text, as `update` measures it.
    fn cursor_text_length(&mut self) -> f32 {
        let name = &self.list.entries[self.list.cursor as usize].name;
        if let Some(m) = &self.marquee_text
            && Rc::ptr_eq(&m.font, &self.font)
            && m.uppercase == self.uppercase
            && m.name == *name
        {
            return m.length;
        }

        let length = if self.uppercase {
            self.font
                .size_text(&string_util::to_upper(name), DEFAULT_LINE_SPACING)
                .x
        } else {
            self.font.size_text(name, DEFAULT_LINE_SPACING).x
        };
        match &mut self.marquee_text {
            Some(m) => {
                m.font = self.font.clone();
                m.uppercase = self.uppercase;
                m.name.clear();
                m.name.push_str(name);
                m.length = length;
            }
            None => {
                self.marquee_text = Some(MarqueeText {
                    font: self.font.clone(),
                    uppercase: self.uppercase,
                    name: name.clone(),
                    length,
                });
            }
        }
        length
    }

    /// The marquee speed: `mFont->sizeText("ABCDEFGHIJKLMNOPQRSTUVWXYZ").x() *
    /// 0.247f`.
    fn marquee_speed(&mut self) -> f32 {
        if let Some((font, speed)) = &self.marquee_speed
            && Rc::ptr_eq(font, &self.font)
        {
            return *speed;
        }

        let speed = self
            .font
            .size_text("ABCDEFGHIJKLMNOPQRSTUVWXYZ", DEFAULT_LINE_SPACING)
            .x
            * 0.247;
        self.marquee_speed = Some((self.font.clone(), speed));
        speed
    }

    /// Draws the selector at `y`, the box's width: the selector image, or
    /// the rectangle of the selector colors.
    fn render_selector(&mut self, trans: &Transform, y: f32) {
        if self.selector_image.has_image() {
            self.selector_image.set_position(0.0, y, 0.0);
            self.selector_image.render(trans);
        } else {
            renderer::set_matrix(trans);
            renderer::draw_rect_ex(
                0.0,
                y,
                self.base.size().x,
                self.selector_height,
                self.selector_color,
                self.selector_color_end,
                self.selector_color_gradient_horizontal,
                Blend::SrcAlpha,
                Blend::OneMinusSrcAlpha,
            );
        }
    }

    /// Batocera's `getRowHeight`: the box's height over `lines`, else the
    /// font's row (ES's entry size).
    fn batocera_row_height(&self) -> f32 {
        if self.line_count > 0 {
            self.base.size().y / self.line_count as f32
        } else {
            max(self.font.get_height(1.0), self.font.get_size() as f32) * self.line_spacing
        }
    }

    /// Batocera's `updateCameraOffset`: how far the rows are scrolled up,
    /// the cursor's row centered in the box, clamped to the list's ends; 0
    /// when the list fits. Computed for each frame from the cursor (Batocera
    /// updates it on cursor and size changes: the same value, also right
    /// after a font or list change).
    fn camera_offset(&self, row_height: f32) -> f32 {
        let height = self.base.size().y;
        let total_height = row_height * self.size() as f32;
        let cursor = self.list.cursor;

        // move the camera to scroll
        if total_height > height && cursor < self.size() {
            let offset = (row_height * cursor as f32) + ((row_height - height) / 2.0);
            if offset < 0.0 {
                0.0
            } else if offset + height > total_height {
                total_height - height
            } else {
                offset
            }
        } else {
            0.0
        }
    }

    /// Batocera's `TextListComponent::render` (a `batocera` theme, or any
    /// theme on a Batocera installation): the rows start at the top of the
    /// box and scroll with the camera
    /// ([`camera_offset`](Self::camera_offset), partial rows at the edges),
    /// clipped at the box itself (ES clips inside the horizontal margins
    /// and centers the rows vertically); the selector is drawn under the
    /// cursor's row, inside the clip, at its row (`selectorOffsetY` below
    /// it); with `lines`, each text is centered in its row.
    ///
    /// Not drawn: Batocera's item templates, glow, extra text colors,
    /// scrollbar, mouse hover row and opacity (see the porting notes).
    fn render_batocera(&mut self, trans: &Transform, font: &Rc<Font>) {
        let size = self.base.size();

        let entry_size = self.batocera_row_height();
        let camera_offset = self.camera_offset(entry_size);
        let start_entry = (camera_offset / entry_size) as i32;
        let screen_count = if self.line_count > 0 {
            self.line_count
        } else {
            (size.y / entry_size) as i32
        };
        let last_entry = self.size().min(start_entry + screen_count + 1);
        // (ES's `UseFullscreenPaging` pages by the rows shown)
        self.viewport_height = screen_count;

        // `Renderer::getScreenRect(trans, mSize)`: the box, rounded
        let a = *trans * Vec3::ZERO;
        let b = *trans * Vec3::new(size.x, size.y, 0.0);
        renderer::push_clip_rect(
            Vec2i::new(math::round(a.x) as i32, math::round(a.y) as i32),
            Vec2i::new(math::round(b.x - a.x) as i32, math::round(b.y - a.y) as i32),
        );

        let mut y = start_entry as f32 * entry_size - camera_offset;
        for i in start_entry..last_entry {
            if i == self.list.cursor {
                self.render_selector(trans, y + self.selector_offset_y);
            }
            self.render_entry(trans, font, i, y, entry_size);

            y += entry_size;
            if y > size.y {
                break;
            }
        }

        renderer::pop_clip_rect();

        self.list_render_title_overlay(trans);

        self.base.render_children(trans);
    }

    /// Draws the row of entry `i` at `y` (`render`'s loop body): its text,
    /// the favorite icon and the entry's icon, the marquee's second copy.
    fn render_entry(
        &mut self,
        trans: &Transform,
        font: &Rc<Font>,
        i: i32,
        y: f32,
        entry_size: f32,
    ) {
        let trans = *trans;
        let size = self.base.size();
        let cursor = self.list.cursor;

        let entry = &mut self.list.entries[i as usize];

        let color = if cursor == i && self.selected_color != 0 {
            self.selected_color
        } else {
            self.colors[entry.data.color_id as usize]
        };

        let cache = entry.data.text_cache.get_or_insert_with(|| {
            entry.data.text_cache_color = 0x000000FF;
            if self.uppercase {
                font.build_text_cache_at(&string_util::to_upper(&entry.name), 0.0, 0.0, 0x000000FF)
            } else {
                font.build_text_cache_at(&entry.name, 0.0, 0.0, 0x000000FF)
            }
        });

        if entry.data.text_cache_color != color {
            cache.set_color(color);
            entry.data.text_cache_color = color;
        }

        let show_favorite = self.favorite_icon_visible
            && self.favorite_icon.has_image()
            && self
                .favorite_indicator_callback
                .as_ref()
                .is_some_and(|cb| cb(&entry.object));
        let icon_size = entry_size * 0.60;
        let icon_gap = if show_favorite { icon_size * 0.35 } else { 0.0 };
        let text_width = cache.metrics.size.x;
        // Batocera (V4): the entry's image takes the width of its glyph
        let entry_icon = entry
            .data
            .icon
            .filter(|icon| usize::from(icon.index) < self.icon_paths.len());
        let entry_icon_dim = entry_icon.map_or(Vec2::ZERO, |_| entry_icon_size(font));
        let line_width = if show_favorite {
            icon_size + icon_gap + text_width
        } else {
            text_width
        } + entry_icon_dim.x;

        let mut offset = Vec3::new(0.0, y, 0.0);

        // Batocera (`lines`): the text centered vertically in its row
        if self.line_count > 0 {
            offset.y += ((entry_size - cache.metrics.size.y) / 2.0) as i32 as f32;
        }

        match self.alignment {
            Alignment::Left => {
                offset.x = self.horizontal_margin;
            }
            Alignment::Center => {
                offset.x = ((size.x - line_width) / 2.0) as i32 as f32;
                if offset.x < self.horizontal_margin {
                    offset.x = self.horizontal_margin;
                }
            }
            Alignment::Right => {
                offset.x = size.x - line_width;
                offset.x -= self.horizontal_margin;
                if offset.x < self.horizontal_margin {
                    offset.x = self.horizontal_margin;
                }
            }
        }

        let mut row_scroll_offset = 0.0f32;
        if cursor == i && self.marquee_offset > 0 {
            row_scroll_offset = self.marquee_offset as f32;
        }

        if show_favorite {
            let mut icon_trans = trans;
            icon_trans.translate(offset - Vec3::new(row_scroll_offset, 0.0, 0.0));
            self.favorite_icon
                .set_position(0.0, (entry_size - icon_size) * 0.5, 0.0);
            // ES calls setResize every frame; it is idempotent
            if self.favorite_icon.target_size() != Vec2::splat(icon_size) {
                self.favorite_icon.set_resize(icon_size, icon_size);
            }
            self.favorite_icon.render(&icon_trans);
        }

        let mut text_offset = offset
            + Vec3::new(
                if show_favorite {
                    icon_size + icon_gap
                } else {
                    0.0
                },
                0.0,
                0.0,
            );

        // Batocera (V4): the entry's image, before or after the text,
        // centered on the text's height; it scrolls with the text
        let mut entry_icon_offset = None;
        if let Some(icon) = entry_icon {
            let x = if icon.before {
                let x = text_offset.x;
                text_offset.x += entry_icon_dim.x;
                x
            } else {
                text_offset.x + text_width
            };
            let y = offset.y + ((font.get_height(1.0) - entry_icon_dim.y) * 0.5).round();
            let index = match self.entry_icons.iter().position(|(i, _)| *i == icon.index) {
                Some(index) => index,
                None => {
                    let mut image = ImageComponent::new_ex(false, false);
                    image.set_image(self.icon_paths[usize::from(icon.index)], false);
                    self.entry_icons.push((icon.index, image));
                    self.entry_icons.len() - 1
                }
            };
            let image = &mut self.entry_icons[index].1;
            if image.target_size() != entry_icon_dim {
                image.set_resize(entry_icon_dim.x, entry_icon_dim.y);
            }
            entry_icon_offset = Some((index, Vec3::new(x, y, 0.0)));
        }
        let render_entry_icon = |icons: &mut Vec<(u8, ImageComponent)>, scroll: f32| {
            if let Some((index, pos)) = entry_icon_offset {
                let mut icon_trans = trans;
                icon_trans.translate(pos - Vec3::new(scroll, 0.0, 0.0));
                icons[index].1.render(&icon_trans);
            }
        };

        // render text
        let mut draw_trans = trans;

        // currently selected item text might be scrolling
        if cursor == i && self.marquee_offset > 0 {
            draw_trans.translate(text_offset - Vec3::new(self.marquee_offset as f32, 0.0, 0.0));
        } else {
            draw_trans.translate(text_offset);
        }

        // Batocera's `renderTextCacheEx` rounds the text's matrix even
        // where its renderer keeps sub-pixel positions (ES's `setMatrix`
        // rounds it anyway)
        draw_trans.round();
        renderer::set_matrix(&draw_trans);
        font.render_text_cache(Some(cache));
        render_entry_icon(
            &mut self.entry_icons,
            if cursor == i && self.marquee_offset > 0 {
                self.marquee_offset as f32
            } else {
                0.0
            },
        );

        // render currently selected item text again if
        // marquee is scrolled far enough for it to repeat
        if cursor == i && self.marquee_offset2 < 0 {
            // also render the favorite icon alongside the wrap-around copy of the text
            if show_favorite {
                let mut icon_trans2 = trans;
                icon_trans2.translate(offset - Vec3::new(self.marquee_offset2 as f32, 0.0, 0.0));
                self.favorite_icon.render(&icon_trans2);
            }

            let mut draw_trans = trans;
            draw_trans.translate(text_offset - Vec3::new(self.marquee_offset2 as f32, 0.0, 0.0));
            draw_trans.round();
            renderer::set_matrix(&draw_trans);
            font.render_text_cache(Some(cache));
            render_entry_icon(&mut self.entry_icons, self.marquee_offset2 as f32);
        }
    }
}

impl<T: 'static> IListComponent for TextListComponent<T> {
    type EntryData = TextListData;
    type UserData = T;

    fn ilist(&self) -> &IList<TextListData, T> {
        &self.list
    }

    fn ilist_mut(&mut self) -> &mut IList<TextListData, T> {
        &mut self.list
    }

    fn on_scroll(&mut self, _amt: i32) {
        if !self.scroll_sound.is_empty() {
            Sound::get(&self.scroll_sound).play();
        }
    }

    /// `onCursorChanged`.
    fn on_cursor_changed(&mut self, state: CursorState) {
        self.marquee_offset = 0;
        self.marquee_offset2 = 0;
        self.marquee_time = 0;

        if let Some(cb) = &self.cursor_changed_callback {
            cb(state);
        }
    }
}

impl<T: 'static> GuiComponent for TextListComponent<T> {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// ES quirk: `isVisible()` is not checked.
    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();

        let font = self.font.clone();

        if self.size() == 0 {
            return;
        }

        if self.batocera {
            self.render_batocera(&trans, &font);
            return;
        }

        let entry_size = max(font.get_height(1.0), font.get_size() as f32) * self.line_spacing;

        let size = self.base.size();

        // number of listentries that can fit on the screen
        self.viewport_height = (size.y / entry_size) as i32;

        if self.list.viewport_top == REFRESH_LIST_CURSOR_POS {
            // returning from screen saver activated game launch or screensaver press 'A'
            self.list.viewport_top = self.list.cursor - self.viewport_height / 2;
            self.cursor_prev = -1; // reset to pristine to calc viewportTop() right when jumping to game with 'A' pressed
        }
        if self.list.cursor != self.cursor_prev {
            self.list.viewport_top = if self.size() > self.viewport_height {
                self.viewport_top()
            } else {
                0
            };
            self.cursor_prev = self.list.cursor;
        }

        // ES compares as unsigned: a negative viewport top renders nothing
        // (only reachable through `set_viewport_top` now, see `viewport_top`)
        let viewport_top = self.list.viewport_top;
        let mut list_cutoff = (viewport_top + self.viewport_height) as u32;
        if list_cutoff > self.size() as u32 {
            list_cutoff = self.size() as u32;
        }

        let mut y = (size.y - (self.viewport_height as f32 * entry_size)) * 0.5;

        let cursor = self.list.cursor;
        let selector_y = y + (cursor - viewport_top) as f32 * entry_size + self.selector_offset_y;
        self.render_selector(&trans, selector_y);

        // clip to inside margins
        let mut dim = Vec3::new(size.x, size.y, 0.0);
        dim = trans * dim - trans.translation();
        renderer::push_clip_rect(
            Vec2i::new(
                (trans.translation().x + self.horizontal_margin) as i32,
                trans.translation().y as i32,
            ),
            Vec2i::new((dim.x - self.horizontal_margin * 2.0) as i32, dim.y as i32),
        );

        let mut i = viewport_top;
        while (i as u32) < list_cutoff {
            self.render_entry(&trans, &font, i, y, entry_size);
            y += entry_size;
            i += 1;
        }

        renderer::pop_clip_rect();

        self.list_render_title_overlay(&trans);

        self.base.render_children(&trans);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        let is_single_step =
            config.is_mapped_like("down", input) || config.is_mapped_like("up", input);
        let is_page_step = config.is_mapped_like("rightshoulder", input)
            || config.is_mapped_like("leftshoulder", input);

        if self.size() > 0 && (is_single_step || is_page_step) {
            if input.value != 0 {
                self.cursor_prev = self.list.cursor;
                let delta = if is_single_step {
                    if config.is_mapped_like("down", input) {
                        1
                    } else {
                        -1
                    }
                } else {
                    let delta = if settings::get_bool("UseFullscreenPaging") {
                        self.viewport_height
                    } else {
                        10
                    };
                    if config.is_mapped_like("leftshoulder", input) {
                        -delta
                    } else {
                        delta
                    }
                };
                self.list_input(delta);
                return true;
            } else {
                self.stop_scrolling(false);
            }
        }

        // GuiComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }
        false
    }

    /// ES bug fixed: ES keeps the inherited `GuiComponent::onHide`, so a
    /// list scrolling when its view is hidden keeps its velocity. The
    /// release is lost when the view is left while the key is held
    /// (`mLockInput` during the launch animation, the input manager closed
    /// during the game), and the list scrolls by itself on return. Stop the
    /// scrolling first, then hide the children as ES does.
    fn on_hide(&mut self) {
        if self.get_scrolling_velocity() != 0 {
            self.stop_scrolling(false);
        }

        // GuiComponent::onHide
        for c in &self.base.children {
            c.borrow_mut().on_hide();
        }
    }

    fn update(&mut self, delta_time: i32) {
        self.list_update(delta_time);

        if !self.is_scrolling() && self.size() > 0 {
            // always reset the marquee offsets
            self.marquee_offset = 0;
            self.marquee_offset2 = 0;

            // if we're not scrolling and this object's text goes outside our size, marquee it!
            // Batocera (V4): the entry's image scrolls with the text
            let icon_width = self.list.entries[self.list.cursor as usize]
                .data
                .icon
                .map_or(0.0, |_| entry_icon_size(&self.font).x);
            let text_length = self.cursor_text_length() + icon_width;
            let limit = self.base.size().x - self.horizontal_margin * 2.0;

            if text_length > limit {
                // loop
                // pixels per second ( based on nes-mini font at 1920x1080 to produce a speed of 200 )
                let speed = self.marquee_speed();
                let delay = 3000.0f32;
                let scroll_length = text_length;
                let return_length = speed * 1.5;
                let scroll_time = (scroll_length * 1000.0) / speed;
                let return_time = (return_length * 1000.0) / speed;
                let max_time = (delay + scroll_time + return_time) as i32;

                self.marquee_time += delta_time;
                while self.marquee_time > max_time {
                    self.marquee_time -= max_time;
                }

                self.marquee_offset = math::scroll::r#loop(
                    delay,
                    scroll_time + return_time,
                    self.marquee_time as f32,
                    scroll_length + return_length,
                ) as i32;

                if self.marquee_offset as f32 > (scroll_length - (limit - return_length)) {
                    self.marquee_offset2 =
                        (self.marquee_offset as f32 - (scroll_length + return_length)) as i32;
                }
            }
        }

        // GuiComponent::update
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        if settings::get_bool("UseFullscreenPaging") {
            self.list.viewport_top = REFRESH_LIST_CURSOR_POS;
        }

        apply_theme_base(self, theme, view, element, properties);

        // Batocera themes, and every theme on a Batocera installation
        // (owner's decision): Batocera's layout of the rows
        self.batocera = theme.is_batocera() || crate::core::installation::is_batocera();

        let Some(elem) = theme.get_element(view, element, "textlist") else {
            return;
        };

        use theme_flags::*;
        if properties & COLOR != 0 {
            if elem.has("selectorColor") {
                self.set_selector_color(elem.get_uint("selectorColor"));
                self.set_selector_color_end(elem.get_uint("selectorColor"));
            }
            if elem.has("selectorColorEnd") {
                self.set_selector_color_end(elem.get_uint("selectorColorEnd"));
            }
            if elem.has("selectorGradientType") {
                self.set_selector_color_gradient_horizontal(
                    elem.get_string("selectorGradientType") == "horizontal",
                );
            }
            if elem.has("selectedColor") {
                self.set_selected_color(elem.get_uint("selectedColor"));
            }
            if elem.has("primaryColor") {
                self.set_color(0, elem.get_uint("primaryColor"));
            }
            if elem.has("secondaryColor") {
                self.set_color(1, elem.get_uint("secondaryColor"));
            }
        }

        let font = Font::get_from_theme(elem, properties, Some(&self.font))
            .unwrap_or_else(|| self.font.clone());
        self.set_font(font);
        // ES quirk: the selector height uses the line spacing before this
        // theme's lineSpacing is applied below.
        let selector_height =
            max(self.font.get_height(1.0), self.font.get_size() as f32) * self.line_spacing;
        self.set_selector_height(selector_height);

        if properties & SOUND != 0 && elem.has("scrollSound") {
            self.scroll_sound = elem.get_string("scrollSound").to_owned();
        }

        if properties & ALIGNMENT != 0 {
            if elem.has("alignment") {
                let str = elem.get_string("alignment");
                if str == "left" {
                    self.set_alignment(Alignment::Left);
                } else if str == "center" {
                    self.set_alignment(Alignment::Center);
                } else if str == "right" {
                    self.set_alignment(Alignment::Right);
                } else {
                    log::error!("Unknown TextListComponent alignment \"{str}\"!");
                }
            }
            if elem.has("horizontalMargin") {
                // ES quirk: relative to the parent's width (the screen's
                // without a parent), unlike the other sizes.
                self.horizontal_margin =
                    elem.get_float("horizontalMargin") * self.base.parent_size_or_screen().x;
            }
        }

        if properties & FORCE_UPPERCASE != 0 && elem.has("forceUppercase") {
            self.set_uppercase(elem.get_bool("forceUppercase"));
        }

        if properties & LINE_SPACING != 0 {
            // Batocera: the rows per box (a property of Batocera themes)
            if elem.has("lines") {
                self.line_count = elem.get_float("lines") as i32;
                if self.line_count > 0 {
                    self.set_selector_height(self.base.size().y / self.line_count as f32);
                }
            } else {
                self.line_count = -1;
            }
            if elem.has("lineSpacing") {
                self.set_line_spacing(elem.get_float("lineSpacing"));
            }
            if elem.has("selectorHeight") {
                self.set_selector_height(
                    elem.get_float("selectorHeight") * renderer::get_screen_height() as f32,
                );
            }
            if elem.has("selectorOffsetY") {
                let scale = self.base.parent_size_or_screen().y;
                self.set_selector_offset_y(elem.get_float("selectorOffsetY") * scale);
            } else {
                self.set_selector_offset_y(0.0);
            }
        }

        if elem.has("selectorImagePath") {
            let path = elem.get_string("selectorImagePath");
            let tile = elem.has("selectorImageTile") && elem.get_bool("selectorImageTile");
            self.selector_image.set_image(path, tile);
            let width = self.base.size().x;
            self.selector_image.set_size(width, self.selector_height);
            self.selector_image.set_color_shift(self.selector_color);
            self.selector_image
                .set_color_shift_end(self.selector_color_end);
        } else {
            self.selector_image.set_image("", false);
        }

        if elem.has("favoriteIconPath") {
            self.favorite_icon
                .set_image(elem.get_string("favoriteIconPath"), false);
        } else {
            self.favorite_icon.set_image(":/heart_filled.svg", false);
        }

        if elem.has("favoriteIconColor") {
            self.favorite_icon
                .set_color_shift(elem.get_uint("favoriteIconColor"));
        } else {
            self.favorite_icon.set_color_shift(0xFFFFFFFF);
        }

        {
            let var = theme.get_variable("favoriteIconVisible");
            self.favorite_icon_visible = var == "true";
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::core::backend::keycodes::{SDLK_DOWN, SDLK_PAGEDOWN, SDLK_PAGEUP, SDLK_UP};
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::gui_component::{BasicComponent, make};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};
    use crate::core::renderer::{DrawCmd, Rect};
    use crate::core::resources::font::FONT_PATH_REGULAR;

    type List = TextListComponent<i32>;

    fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        for (name, id) in [
            ("up", SDLK_UP),
            ("down", SDLK_DOWN),
            ("pageup", SDLK_PAGEUP),
            ("pagedown", SDLK_PAGEDOWN),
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

    fn font() -> Rc<Font> {
        Font::get(font_size_medium() as i32, FONT_PATH_REGULAR)
    }

    fn entry_size(font: &Font, line_spacing: f32) -> f32 {
        max(font.get_height(1.0), font.get_size() as f32) * line_spacing
    }

    /// A list of `n` entries ("entry i", color id i % 2) sized to show
    /// `rows` rows exactly.
    fn list(n: i32, rows: i32) -> List {
        let mut l = List::new();
        for i in 0..n {
            l.add(&format!("entry {i}"), i, (i % 2) as u32);
        }
        let es = entry_size(&font(), 1.5);
        l.set_size(600.0, es * rows as f32);
        l
    }

    /// The minimum x and y of a draw command.
    fn top_left(c: &DrawCmd) -> Vec2 {
        Vec2::new(
            c.verts.iter().map(|v| v.pos.x).fold(f32::MAX, f32::min),
            c.verts.iter().map(|v| v.pos.y).fold(f32::MAX, f32::min),
        )
    }

    /// The minimum x and y of a text cache's vertices.
    fn cache_top_left(cache: &TextCache) -> Vec2 {
        let verts = || cache.vertex_lists().flatten();
        Vec2::new(
            verts().map(|v| v.pos.x).fold(f32::MAX, f32::min),
            verts().map(|v| v.pos.y).fold(f32::MAX, f32::min),
        )
    }

    /// The text commands of a frame (everything after the selector).
    fn texts(cmds: &[DrawCmd]) -> &[DrawCmd] {
        &cmds[1..]
    }

    #[test]
    fn defaults() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let l = List::new();
        assert_eq!(l.alignment, Alignment::Center);
        assert_eq!(l.line_spacing, 1.5);
        assert_eq!(l.selector_height, l.font.get_size() as f32 * 1.5);
        assert_eq!(l.selector_color, 0x000000FF);
        assert_eq!(l.colors, [0x0000FFFF, 0x00FF00FF]);
        assert_eq!(l.selected_color, 0);
        assert!(l.favorite_icon.has_image());
        assert!(l.favorite_icon_visible);
        assert_eq!(l.size(), 0);
    }

    #[test]
    fn renders_selector_and_centered_rows_with_their_colors() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let mut l = list(3, 5);
        l.set_position(100.0, 50.0, 0.0);
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        let f = font();
        let es = entry_size(&f, 1.5);
        // selector + 3 rows (one text command each)
        assert_eq!(cmds.len(), 4);
        // the selector covers row 0 of a 5 row list (y = 0)
        assert_eq!(cmds[0].verts[0].pos, Vec2::new(100.0, 50.0));
        assert_eq!(
            cmds[0].verts[3].pos,
            Vec2::new(700.0, (50.0 + l.selector_height).round())
        );
        assert_eq!(cmds[0].verts[0].col, 0x000000FF);
        // primary, secondary, primary
        let t = texts(&cmds);
        assert_eq!(t[0].verts[0].col, 0x0000FFFF);
        assert_eq!(t[1].verts[0].col, 0x00FF00FF);
        assert_eq!(t[2].verts[0].col, 0x0000FFFF);
        // all clipped to the list
        let clip = Rect::new(100, 50, 600, (es * 5.0) as i32);
        assert!(t.iter().all(|c| c.clip == clip));
        // centered, truncated to integers
        let w = f.size_text("entry 1", 1.5).x;
        let cache = f.build_text_cache_at("entry 1", 0.0, 0.0, 0);
        let first = cache_top_left(&cache);
        let x = 100.0 + ((600.0 - w) / 2.0) as i32 as f32;
        assert_eq!(top_left(&t[1]).x, (x + first.x).round());
        assert_eq!(top_left(&t[1]).y, (50.0 + es + first.y).round());

        // the selected color replaces the cursor row's color
        l.set_selected_color(0x112233FF);
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert_eq!(texts(&cmds)[0].verts[0].col, 0x112233FF);
        assert_eq!(texts(&cmds)[1].verts[0].col, 0x00FF00FF);
    }

    #[test]
    fn alignment_and_margins() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let f = font();
        let w = f.size_text("entry 0", 1.5).x;
        let cache = f.build_text_cache_at("entry 0", 0.0, 0.0, 0);
        let first = cache_top_left(&cache).x;
        for (align, margin, x) in [
            (Alignment::Left, 0.0, 0.0),
            (Alignment::Left, 20.0, 20.0),
            (Alignment::Right, 0.0, 600.0 - w),
            (Alignment::Right, 20.0, 600.0 - w - 20.0),
            (Alignment::Center, 0.0, ((600.0 - w) / 2.0) as i32 as f32),
            // clamped to the margin
            (Alignment::Center, 295.0, 295.0),
            (Alignment::Right, 295.0, 295.0),
        ] {
            let mut l = list(1, 3);
            l.set_alignment(align);
            l.horizontal_margin = margin;
            l.render(&Transform::IDENTITY);
            let cmds = rec.frame();
            let t = texts(&cmds);
            assert_eq!(top_left(&t[0]).x, (x + first).round(), "{align:?} {margin}");
            // the margins narrow the clip rect
            assert_eq!(t[0].clip.x, margin as i32);
            assert_eq!(t[0].clip.w, (600.0 - margin * 2.0) as i32);
        }
    }

    #[test]
    fn viewport_follows_the_cursor_in_the_middle() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        let _rec = Recorder::install(1280, 720);
        let mut l = list(20, 5);
        l.render(&Transform::IDENTITY);
        assert_eq!(l.viewport_height, 5);
        assert_eq!(l.get_viewport_top(), 0);
        for (cursor, top) in [
            (1, 0),
            (2, 0),
            (3, 1),
            (10, 8),
            (17, 15),
            (18, 15),
            (19, 15),
        ] {
            l.set_cursor_index(cursor);
            l.render(&Transform::IDENTITY);
            assert_eq!(l.get_viewport_top(), top, "cursor {cursor}");
        }

        // fewer entries than rows: always at the top
        let mut l = list(3, 5);
        l.set_cursor_index(2);
        l.render(&Transform::IDENTITY);
        assert_eq!(l.get_viewport_top(), 0);

        // refresh: recentered on the cursor
        let mut l = list(20, 5);
        l.render(&Transform::IDENTITY);
        l.set_cursor_index(10);
        l.set_viewport_top(REFRESH_LIST_CURSOR_POS);
        l.render(&Transform::IDENTITY);
        assert_eq!(l.get_viewport_top(), 8);
    }

    #[test]
    fn fullscreen_paging_keeps_the_cursor_sticky() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", true);
        let _rec = Recorder::install(1280, 720);
        let cfg = keyboard();
        let mut l = list(40, 6);
        l.render(&Transform::IDENTITY);
        // moving down inside the top half: no scroll
        for cursor in 1..=3 {
            l.input(&cfg, key(SDLK_DOWN, 1));
            l.input(&cfg, key(SDLK_DOWN, 0));
            l.render(&Transform::IDENTITY);
            assert_eq!(l.cursor(), cursor);
            assert_eq!(l.get_viewport_top(), 0);
        }
        // past the middle: the viewport moves with the cursor
        l.input(&cfg, key(SDLK_DOWN, 1));
        l.input(&cfg, key(SDLK_DOWN, 0));
        l.render(&Transform::IDENTITY);
        assert_eq!(l.get_viewport_top(), 1);
        // a page moves by the viewport height, and so does the viewport
        l.input(&cfg, key(SDLK_PAGEDOWN, 1));
        l.input(&cfg, key(SDLK_PAGEDOWN, 0));
        assert_eq!(l.cursor(), 10);
        l.render(&Transform::IDENTITY);
        assert_eq!(l.get_viewport_top(), 7);
        // moving up into the top half scrolls up
        l.input(&cfg, key(SDLK_UP, 1));
        l.input(&cfg, key(SDLK_UP, 0));
        l.render(&Transform::IDENTITY);
        assert_eq!(l.cursor(), 9);
        assert_eq!(l.get_viewport_top(), 6);
        // moving down from the middle row scrolls down
        l.input(&cfg, key(SDLK_DOWN, 1));
        l.input(&cfg, key(SDLK_DOWN, 0));
        l.render(&Transform::IDENTITY);
        assert_eq!(l.cursor(), 10);
        assert_eq!(l.get_viewport_top(), 7);
        l.input(&cfg, key(SDLK_PAGEUP, 1));
        l.input(&cfg, key(SDLK_PAGEUP, 0));
        assert_eq!(l.cursor(), 4);
        l.render(&Transform::IDENTITY);
        assert_eq!(l.get_viewport_top(), 1);
        settings::set_bool("UseFullscreenPaging", false);
    }

    #[test]
    fn fullscreen_paging_keeps_the_viewport_in_the_list() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", true);
        let rec = Recorder::install(1280, 720);
        let cfg = keyboard();
        // 41 entries, 6 rows: the last top is 35
        let mut l = list(41, 6);
        l.render(&Transform::IDENTITY);
        l.input(&cfg, key(SDLK_UP, 1));
        l.input(&cfg, key(SDLK_UP, 0));
        l.render(&Transform::IDENTITY);
        assert_eq!((l.cursor(), l.get_viewport_top()), (40, 35));
        // pages up keep the cursor on the bottom row...
        for _ in 0..5 {
            l.input(&cfg, key(SDLK_PAGEUP, 1));
            l.input(&cfg, key(SDLK_PAGEUP, 0));
            l.render(&Transform::IDENTITY);
            assert_eq!(l.cursor() - l.get_viewport_top(), 5);
        }
        assert_eq!(l.cursor(), 10);
        rec.frame();
        // ES bug fixed: ...until the top would be -1 (ES: no row drawn)
        l.input(&cfg, key(SDLK_PAGEUP, 1));
        l.input(&cfg, key(SDLK_PAGEUP, 0));
        l.render(&Transform::IDENTITY);
        assert_eq!((l.cursor(), l.get_viewport_top()), (4, 0));
        // the selector and the 6 rows
        assert_eq!(rec.frame().len(), 7);

        // pages down from the top row: the top stops at the last one (ES:
        // 36, a blank row at the end)
        l.set_cursor_index(0);
        l.render(&Transform::IDENTITY);
        for _ in 0..6 {
            l.input(&cfg, key(SDLK_PAGEDOWN, 1));
            l.input(&cfg, key(SDLK_PAGEDOWN, 0));
            l.render(&Transform::IDENTITY);
        }
        assert_eq!((l.cursor(), l.get_viewport_top()), (36, 35));
        settings::set_bool("UseFullscreenPaging", false);
    }

    #[test]
    fn input_steps_and_pages() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        test_util::screen();
        let cfg = keyboard();
        let mut l = list(30, 5);
        assert!(l.input(&cfg, key(SDLK_DOWN, 1)));
        assert_eq!(l.cursor(), 1);
        assert!(!l.input(&cfg, key(SDLK_DOWN, 0)));
        assert_eq!(l.get_scrolling_velocity(), 0);
        assert!(l.input(&cfg, key(SDLK_PAGEDOWN, 1)));
        assert_eq!(l.cursor(), 11);
        l.input(&cfg, key(SDLK_PAGEDOWN, 0));
        assert!(l.input(&cfg, key(SDLK_PAGEUP, 1)));
        assert_eq!(l.cursor(), 1);
        l.input(&cfg, key(SDLK_PAGEUP, 0));
        // up from 0 loops (single step at tier 0)
        assert!(l.input(&cfg, key(SDLK_UP, 1)));
        assert!(l.input(&cfg, key(SDLK_UP, 1)));
        assert_eq!(l.cursor(), 29);

        // an empty list doesn't take the input
        let mut l = List::new();
        assert!(!l.input(&cfg, key(SDLK_DOWN, 1)));
    }

    #[test]
    fn hiding_stops_the_scrolling() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let mut l = list(30, 5);
        let calls = Rc::new(RefCell::new(Vec::new()));
        let c = calls.clone();
        l.set_cursor_changed_callback(Some(Rc::new(move |s| c.borrow_mut().push(s))));
        // held down past the first tier, then hidden: the release is lost
        assert!(l.input(&cfg, key(SDLK_DOWN, 1)));
        l.update(600);
        assert!(l.is_scrolling());
        calls.borrow_mut().clear();
        l.on_hide();
        // ES bug fixed: the list stopped (with its STOPPED event) and stays
        let cursor = l.cursor();
        assert_eq!(l.get_scrolling_velocity(), 0);
        assert_eq!(calls.borrow().first(), Some(&CursorState::Stopped));
        l.update(2000);
        assert_eq!(l.cursor(), cursor);

        // a list that isn't scrolling gets no event
        calls.borrow_mut().clear();
        l.on_hide();
        assert!(calls.borrow().is_empty());
    }

    #[test]
    fn cursor_callback_resets_the_marquee() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut l = list(5, 5);
        let calls = Rc::new(RefCell::new(Vec::new()));
        let c = calls.clone();
        l.set_cursor_changed_callback(Some(Rc::new(move |s| c.borrow_mut().push(s))));
        l.marquee_offset = 5;
        l.marquee_offset2 = -3;
        l.marquee_time = 100;
        l.list_input(1);
        assert_eq!(*calls.borrow(), vec![CursorState::Stopped]);
        assert_eq!(
            (l.marquee_offset, l.marquee_offset2, l.marquee_time),
            (0, 0, 0)
        );
        l.stop_scrolling(false);
        assert_eq!(calls.borrow().len(), 3);
    }

    #[test]
    fn marquee_scrolls_long_names_after_a_delay() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let long = "a very long game name that cannot fit in the list at all";
        let mut l = List::new();
        l.add(long, 0, 0);
        l.add("short", 1, 0);
        l.set_size(300.0, 200.0);

        let f = font();
        let text_length = f.size_text(long, 1.5).x;
        let speed = f.size_text("ABCDEFGHIJKLMNOPQRSTUVWXYZ", 1.5).x * 0.247;
        let return_length = speed * 1.5;
        let scroll_time = (text_length * 1000.0) / speed;
        let return_time = (return_length * 1000.0) / speed;
        let max_time = (3000.0 + scroll_time + return_time) as i32;
        let expected = |time: i32| {
            math::scroll::r#loop(
                3000.0,
                scroll_time + return_time,
                time as f32,
                text_length + return_length,
            ) as i32
        };

        // the 3 s delay
        l.update(2000);
        assert_eq!(l.marquee_offset, 0);
        l.update(1000);
        assert_eq!(l.marquee_offset, 0);
        l.update(500);
        assert_eq!(l.marquee_offset, expected(3500));
        assert!(l.marquee_offset > 0);
        assert_eq!(l.marquee_offset2, 0);

        // near the end the wrap-around copy appears
        let t = max_time - 100;
        l.update(t - 3500);
        assert_eq!(l.marquee_time, t);
        assert_eq!(l.marquee_offset, expected(t));
        let limit = 300.0;
        assert!(l.marquee_offset as f32 > text_length - (limit - return_length));
        assert_eq!(
            l.marquee_offset2,
            (l.marquee_offset as f32 - (text_length + return_length)) as i32
        );
        assert!(l.marquee_offset2 < 0);

        // loops back
        l.update(200);
        assert_eq!(l.marquee_time, t + 200 - max_time);
        assert_eq!(l.marquee_offset, 0);

        // the uppercase text is measured
        l.set_uppercase(true);
        l.update(0);
        assert_eq!(
            l.marquee_text.as_ref().unwrap().length,
            f.size_text(&long.to_ascii_uppercase(), 1.5).x
        );

        // a short entry doesn't scroll, nor does a moving cursor reset
        l.list_input(1);
        l.list_input(0);
        assert_eq!(l.marquee_time, 0);
        l.update(10_000);
        assert_eq!((l.marquee_offset, l.marquee_time), (0, 0));
    }

    #[test]
    fn marquee_renders_the_selected_row_shifted_and_wrapped() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let long = "a very long game name that cannot fit in the list at all";
        let mut l = List::new();
        l.set_alignment(Alignment::Left);
        l.add(long, 0, 0);
        l.set_size(300.0, 200.0);
        l.render(&Transform::IDENTITY);
        let base_x = top_left(&rec.frame()[1]).x;
        l.marquee_offset = 40;
        l.marquee_offset2 = -10;
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // selector, text, wrapped copy
        assert_eq!(cmds.len(), 3);
        assert_eq!(top_left(&cmds[1]).x, base_x - 40.0);
        assert_eq!(top_left(&cmds[2]).x, base_x + 10.0);
    }

    #[test]
    fn favorite_icon_before_the_text() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let mut l = list(2, 5);
        l.set_alignment(Alignment::Left);
        l.set_favorite_indicator_callback(Some(Box::new(|i: &i32| *i == 1)));
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // selector, row 0 text, row 1 icon + text
        assert_eq!(cmds.len(), 4);
        let es = entry_size(&font(), 1.5);
        let icon = es * 0.6;
        assert_eq!(l.favorite_icon.target_size(), Vec2::splat(icon));
        let icon_tl = top_left(&cmds[2]);
        assert_eq!(icon_tl.x, 0.0);
        assert_eq!(icon_tl.y, (es + (es - icon) * 0.5).round());
        let t0 = top_left(&cmds[1]).x;
        let t1 = top_left(&cmds[3]).x;
        assert_eq!(t1, (t0 + icon + icon * 0.35).round());

        // the theme variable hides it
        let theme = test_util::theme(r#"<view name="basic"><textlist name="gamelist"/></view>"#);
        l.apply_theme(&theme, "basic", "gamelist", 0);
        assert!(!l.favorite_icon_visible);
        l.render(&Transform::IDENTITY);
        assert_eq!(rec.frame().len(), 3);
    }

    #[test]
    fn entry_icons_before_and_after_the_text() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let mut l = List::new();
        l.set_icon_paths(&[":/flags/us.svg"]);
        let flag = |before| Some(EntryIcon { index: 0, before });
        l.add_with_icon(" a", 0, 0, flag(true));
        l.add_with_icon("b  ", 1, 0, flag(false));
        l.add("c", 2, 0);
        l.set_size(600.0, entry_size(&font(), 1.5) * 3.0);
        l.set_alignment(Alignment::Left);
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // selector, " a" + its flag, "b  " + its flag, "c" (a row's text
        // is drawn before its flag)
        assert_eq!(cmds.len(), 6);
        let dim = entry_icon_size(&font());
        assert_eq!(dim.y, font().get_letter_height().round());
        assert_eq!(dim.x, (dim.y * 4.0 / 3.0).round());
        // one image per flag
        assert_eq!(l.entry_icons.len(), 1);
        assert_eq!(l.entry_icons[0].1.target_size(), dim);

        let text0 = l.entries()[0].data.text_cache.as_ref().unwrap();
        let text1 = l.entries()[1].data.text_cache.as_ref().unwrap();
        // before: the flag at the start, the text after it
        assert_eq!(top_left(&cmds[2]).x, 0.0);
        assert_eq!(
            top_left(&cmds[1]).x,
            (dim.x + cache_top_left(text0).x).round()
        );
        // after: the flag at the end of the text
        assert_eq!(top_left(&cmds[4]).x, text1.metrics.size.x.round());
        assert_eq!(
            top_left(&cmds[3]).x.round(),
            cache_top_left(text1).x.round()
        );
    }

    #[test]
    fn negative_viewport_top_renders_no_rows() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        let rec = Recorder::install(1280, 720);
        let mut l = list(20, 5);
        l.render(&Transform::IDENTITY);
        rec.frame();
        l.list.viewport_top = -2;
        // the cursor didn't move: the viewport top is kept
        l.render(&Transform::IDENTITY);
        // only the selector
        assert_eq!(rec.frame().len(), 1);
    }

    #[test]
    fn theme_application() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        let rec = Recorder::install(1280, 720);
        let theme1 = test_util::theme(
            r#"<variables><favoriteIconVisible>true</favoriteIconVisible></variables>
            <view name="basic">
                <textlist name="gamelist">
                    <pos>0.1 0.2</pos>
                    <size>0.5 0.5</size>
                    <selectorColor>11111111</selectorColor>
                    <selectorColorEnd>22222222</selectorColorEnd>
                    <selectorGradientType>vertical</selectorGradientType>
                    <selectedColor>33333333</selectedColor>
                    <primaryColor>44444444</primaryColor>
                    <secondaryColor>55555555</secondaryColor>
                    <fontSize>0.05</fontSize>
                    <scrollSound>/nonexistent.wav</scrollSound>
                    <alignment>right</alignment>
                    <horizontalMargin>0.1</horizontalMargin>
                    <forceUppercase>true</forceUppercase>
                    <lineSpacing>2</lineSpacing>
                    <selectorOffsetY>0.1</selectorOffsetY>
                    <favoriteIconColor>66666666</favoriteIconColor>
                </textlist>
            </view>"#,
        );
        // inside a 640x360 parent
        let mut parent = BasicComponent::default();
        parent.set_size(640.0, 360.0);
        let l = make(List::new());
        parent.base_mut().add_child(l.clone());
        let mut l = l.borrow_mut();
        l.add("x", 0, 0);
        l.apply_theme(&theme1, "basic", "gamelist", theme_flags::ALL);
        assert_eq!(l.get_position(), Vec3::new(64.0, 72.0, 0.0));
        assert_eq!(l.get_size(), Vec2::new(320.0, 180.0));
        assert_eq!(l.selector_color, 0x11111111);
        assert_eq!(l.selector_color_end, 0x22222222);
        assert!(!l.selector_color_gradient_horizontal);
        assert_eq!(l.selected_color, 0x33333333);
        assert_eq!(l.colors, [0x44444444, 0x55555555]);
        assert_eq!(l.font.get_size(), 36);
        assert_eq!(l.scroll_sound, "/nonexistent.wav");
        assert_eq!(l.alignment, Alignment::Right);
        // ES quirk: the parent's width
        assert_eq!(l.horizontal_margin, 0.1 * 640.0);
        assert!(l.uppercase);
        assert_eq!(l.line_spacing, 2.0);
        // ES quirk: computed with the previous line spacing (1.5)
        let es = max(l.font.get_height(1.0), 36.0);
        assert_eq!(l.selector_height, es * 1.5);
        assert_eq!(l.selector_offset_y, 0.1 * 360.0);
        assert!(l.favorite_icon_visible);
        assert!(!l.selector_image.has_image());

        // the uppercase text is rendered
        l.render(&Transform::IDENTITY);
        rec.frame();
        let f = l.font.clone();
        assert_eq!(
            l.entries()[0]
                .data
                .text_cache
                .as_ref()
                .unwrap()
                .metrics
                .size
                .x,
            f.size_text("X", 1.5).x
        );

        // selectorHeight is relative to the screen; no selectorOffsetY: 0
        let theme = test_util::theme(
            r#"<view name="basic">
                <textlist name="gamelist">
                    <selectorHeight>0.1</selectorHeight>
                    <selectorImagePath>:/frame.png</selectorImagePath>
                    <selectorImageTile>true</selectorImageTile>
                    <alignment>diagonal</alignment>
                </textlist>
            </view>"#,
        );
        l.apply_theme(&theme, "basic", "gamelist", theme_flags::ALL);
        assert_eq!(l.selector_height, 72.0);
        assert_eq!(l.selector_offset_y, 0.0);
        // an unknown alignment is ignored
        assert_eq!(l.alignment, Alignment::Right);
        assert!(l.selector_image.has_image());
        assert_eq!(l.selector_image.get_size(), Vec2::new(320.0, 72.0));
        // the selector image replaces the rectangle
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert!(cmds[0].texture.is_some());
        assert_eq!(cmds[0].verts[0].col, 0x11111111);

        // without COLOR the colors are kept; the font always resets caches
        l.set_selected_color(0);
        l.apply_theme(&theme1, "basic", "gamelist", theme_flags::FONT_PATH);
        assert_eq!(l.selected_color, 0);
        assert!(l.entries()[0].data.text_cache.is_none());
    }

    #[test]
    fn fullscreen_paging_theme_refreshes_the_viewport() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", true);
        test_util::screen();
        let theme = test_util::theme(r#"<view name="basic"/>"#);
        let mut l = list(3, 5);
        l.apply_theme(&theme, "basic", "gamelist", theme_flags::ALL);
        assert_eq!(l.get_viewport_top(), REFRESH_LIST_CURSOR_POS);
        settings::set_bool("UseFullscreenPaging", false);
    }

    #[test]
    fn set_font_and_uppercase_drop_the_text_caches() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1280, 720);
        let mut l = list(3, 5);
        l.render(&Transform::IDENTITY);
        assert!(l.entries().iter().all(|e| e.data.text_cache.is_some()));
        l.set_uppercase(true);
        assert!(l.entries().iter().all(|e| e.data.text_cache.is_none()));
        l.render(&Transform::IDENTITY);
        l.set_font(Font::get(20, FONT_PATH_REGULAR));
        assert!(l.entries().iter().all(|e| e.data.text_cache.is_none()));
    }

    /// A Batocera theme's list of `n` entries in a box 5.5 rows tall at
    /// (100, 50), 20 px horizontal margins.
    fn batocera_list(n: i32) -> List {
        let mut l = list(n, 5);
        let es = entry_size(&font(), 1.5);
        l.set_size(600.0, es * 5.5);
        l.set_position(100.0, 50.0, 0.0);
        l.horizontal_margin = 20.0;
        l.batocera = true;
        l
    }

    #[test]
    fn batocera_rows_start_at_the_top_and_clip_at_the_box() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let f = font();
        let es = entry_size(&f, 1.5);
        let top = |name: &str| cache_top_left(&f.build_text_cache_at(name, 0.0, 0.0, 0)).y;

        let mut l = batocera_list(3);
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // the selector under row 0, then the 3 rows
        assert_eq!(cmds.len(), 4);
        assert_eq!(cmds[0].verts[0].pos, Vec2::new(100.0, 50.0));
        let t = texts(&cmds);
        // from the top of the box (ES centers them: a quarter row lower)
        assert_eq!(top_left(&t[0]).y, (50.0 + top("entry 0")).round());
        assert_eq!(top_left(&t[1]).y, (50.0 + es + top("entry 1")).round());
        // clipped at the box, not inside the margins; so is the selector
        let clip = Rect::new(100, 50, 600, (es * 5.5).round() as i32);
        assert!(cmds.iter().all(|c| c.clip == clip), "{:?}", cmds[0].clip);

        // a RetroPie theme: ES's render
        l.batocera = false;
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        let t = texts(&cmds);
        assert_eq!(
            top_left(&t[0]).y,
            (50.0 + es * 0.25 + top("entry 0")).round()
        );
        assert_eq!(t[0].clip, Rect::new(120, 50, 560, (es * 5.5) as i32));
    }

    #[test]
    fn batocera_camera_centers_the_cursor_row() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let es = entry_size(&font(), 1.5);
        let mut l = batocera_list(20);

        // the top: no scrolling
        assert_eq!(l.camera_offset(es), 0.0);
        l.list_input(2);
        l.stop_scrolling(false);
        assert_eq!(l.cursor(), 2);
        assert_eq!(l.camera_offset(es), 0.0);

        // the middle: the cursor's row centered, partial rows at both
        // edges (rows 7 to 12, row 7 three quarters above the box)
        l.list_input(8);
        l.stop_scrolling(false);
        assert_eq!(l.cursor(), 10);
        assert_eq!(l.camera_offset(es), es * 7.75);
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // rows 7 to 9, the selector, rows 10 to 12
        assert_eq!(cmds.len(), 7);
        let selector = &cmds[3];
        assert!(selector.texture.is_none());
        assert_eq!(selector.verts[0].pos.y, (50.0 + es * 2.25).round());
        assert_eq!(top_left(selector).y, (50.0 + (es * 5.5 - es) / 2.0).round());
        assert_eq!(l.viewport_height, 5);

        // the end: the last row at the bottom of the box
        l.list_input(9);
        l.stop_scrolling(false);
        assert_eq!(l.cursor(), 19);
        assert_eq!(l.camera_offset(es), es * 14.5);
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // rows 14 to 18, the selector, row 19
        assert_eq!(cmds.len(), 7);
        assert_eq!(cmds[5].verts[0].pos.y, (50.0 + es * 4.5).round());
    }

    #[test]
    fn batocera_theme_lines_split_the_box() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        let rec = Recorder::install(1280, 720);
        let theme = test_util::theme_batocera(
            r#"<view name="basic">
                <textlist name="gamelist">
                    <pos>0 0</pos>
                    <size>0.5 0.5</size>
                    <lines>4</lines>
                    <horizontalMargin>0.1</horizontalMargin>
                </textlist>
            </view>"#,
        );
        let mut l = List::new();
        for i in 0..6 {
            l.add(&format!("entry {i}"), i, 0);
        }
        l.apply_theme(&theme, "basic", "gamelist", theme_flags::ALL);
        assert!(l.batocera);
        assert_eq!(l.line_count, 4);
        // the selector is a row tall
        assert_eq!(l.selector_height, 90.0);
        assert_eq!(l.batocera_row_height(), 90.0);

        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // the selector, rows 0 to 3 (row 4 starts below the box)
        assert_eq!(cmds.len(), 5);
        assert_eq!(cmds[0].verts[3].pos.y, 90.0);
        // each text centered in its row
        let f = l.font.clone();
        let cache = f.build_text_cache_at("entry 1", 0.0, 0.0, 0);
        let dy = ((90.0 - cache.metrics.size.y) / 2.0) as i32 as f32;
        let first = cache_top_left(&cache);
        assert_eq!(top_left(&texts(&cmds)[1]).y, (90.0 + dy + first.y).round());
        assert!(cmds.iter().all(|c| c.clip == Rect::new(0, 0, 640, 360)));

        // a RetroPie theme afterwards: ES's render again, no lines
        let retropie = test_util::theme(
            r#"<view name="basic"><textlist name="gamelist"><size>0.5 0.5</size></textlist></view>"#,
        );
        l.apply_theme(&retropie, "basic", "gamelist", theme_flags::ALL);
        assert!(!l.batocera);
        assert_eq!(l.line_count, -1);
    }

    #[test]
    fn batocera_installation_lays_out_every_theme_as_batocera() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        let rec = Recorder::install(1280, 720);
        let retropie = test_util::theme(
            r#"<view name="basic"><textlist name="gamelist">
                <pos>0 0</pos><size>0.5 0.5</size><horizontalMargin>0.1</horizontalMargin>
            </textlist></view>"#,
        );
        assert!(!retropie.is_batocera());
        let mut l = List::new();
        for i in 0..3 {
            l.add(&format!("entry {i}"), i, 0);
        }

        // elsewhere: ES's render (clipped inside the margins)
        l.apply_theme(&retropie, "basic", "gamelist", theme_flags::ALL);
        assert!(!l.batocera);
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert_eq!(texts(&cmds)[0].clip, Rect::new(128, 0, 384, 360));

        // a Batocera installation: Batocera's layout with the RetroPie theme
        // too (rows from the top, clipped at the box)
        crate::core::installation::set_batocera_for_test(true);
        l.apply_theme(&retropie, "basic", "gamelist", theme_flags::ALL);
        assert!(l.batocera);
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert!(cmds.iter().all(|c| c.clip == Rect::new(0, 0, 640, 360)));
        assert_eq!(cmds[0].verts[0].pos, Vec2::new(0.0, 0.0));
        crate::core::installation::set_batocera_for_test(false);
    }
}
