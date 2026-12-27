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
//! Batocera: an entry may carry an image drawn with its text, the
//! region flag Batocera draws as a glyph ([`EntryIcon`]). The images are
//! made when first drawn (one per flag shown, resource SVGs rasterized at
//! the text's height and shared through the SVG raster cache); entries
//! without one cost one test per drawn row.
//!
//! Batocera themes get Batocera's layout of the rows (its
//! `TextListComponent::render`, [`TextListComponent::render_batocera`]):
//! from the top of the box, scrolled by a camera centering the cursor's
//! row, clipped at the box, `lines` rows per box when the theme says so.
//! So do RetroPie themes on a Batocera installation; elsewhere they keep
//! ES's render. Cost: the same per frame (a few float operations for the
//! camera instead of `viewportTop`).
//!
//! A Batocera theme's text list may also have an `<itemTemplate>` (rows
//! drawn as template instances, [`TemplateBinder`]), a glow, extra text
//! colors, a scrollbar, and a mouse hover row; with that render the
//! component's opacity fades the selector, the texts and the glow. That
//! state lives in a box allocated only for a theme using one of them
//! ([`TextListBatocera`]): other lists pay one `None` test.
//! So does a list with groups or an order of its own (`groupBy`, `sortBy`,
//! see `groups`).

use std::rc::Rc;

use crate::core::components::component_list::CursorChangedCallback;
use crate::core::components::i_list::{CursorState, Entry, IList, IListComponent};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::scrollbar_component::ScrollbarComponent;
use crate::core::components::text_component::{self, text_coverage};
use crate::core::components::theme_ext;
use crate::core::gui_component::{ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base};
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{self, Transform, Vec2, Vec2i, Vec3};
use crate::core::power_saver;
use crate::core::renderer::{self, Blend, TextureRef, Vertex, effects};
use crate::core::resources::font::{self, DEFAULT_LINE_SPACING, Font, TextCache, font_size_medium};
use crate::core::settings;
use crate::core::sound::Sound;
use crate::core::theme_data::{ThemeData, ThemeElement, theme_flags};
use crate::core::utils::string_util;
use crate::core::window;

pub use groups::EntryReader;
use groups::ListGroups;

mod groups;
mod mouse;

/// `struct TextListData`.
#[derive(Debug, Default)]
pub struct TextListData {
    pub color_id: u32,
    /// `textCache` (`std::shared_ptr<TextCache>`), built on first display.
    pub text_cache: Option<TextCache>,
    /// The color last applied to `text_cache` (ES recolors it every frame).
    pub text_cache_color: u32,
    /// Batocera (`extraTextColor`): what the extra color last applied to
    /// `text_cache` depended on, bit 0 the selected row, the others the
    /// list's color epoch (see [`TextListBatocera::color_epoch`]). Fits in
    /// the struct's padding.
    pub text_cache_extra: u8,
    /// Batocera: the image drawn with the text.
    pub icon: Option<EntryIcon>,
}

/// An image drawn with an entry's text at the text's height (Batocera's
/// region flag glyph): before the text, or after it. Two bytes per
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

/// Binds an `<itemTemplate>` instance to its entry (Batocera themes): the
/// entry's object, its label (`{grid:label}`, Batocera's
/// `CarouselItemTemplate` name) and the instance.
pub type TemplateBinder<T> = Rc<dyn Fn(&T, &str, &ComponentRef)>;

/// Batocera's favorite mark at the start of a decorated name (`\uF006 `),
/// dropped from the label of a template that shows the favorite itself.
const FAVORITE_MARK: &str = "\u{F006} ";

/// The opacity of the mouse hover row's rectangle, relative to the
/// selector's (Batocera's `hotOpacity`).
const HOT_ROW_OPACITY: f32 = 0.1;

/// An `<itemTemplate>` instance of an entry (Batocera's
/// `TextListData::itemTemplate`).
struct TemplateInstance {
    /// The entry's index.
    index: usize,
    comp: ComponentRef,
    /// `isShowing()`.
    showing: bool,
    /// `isVisible()`: in the rows drawn.
    visible: bool,
}

/// A Batocera theme's `<itemTemplate>`: the instances of the entries
/// drawn (Batocera keeps one per entry ever shown; here the instances of
/// rows more than a page away from the drawn ones are dropped).
struct ListTemplate {
    theme: Rc<ThemeData>,
    element: ThemeElement,
    /// The instances' size (the box's width, a row's height): a change
    /// drops them.
    size: Vec2,
    instances: Vec<TemplateInstance>,
    /// `mLastCursor` and `mLastCursorState`: the row whose instance got
    /// `activate`.
    last_cursor: i32,
    last_state: CursorState,
}

/// The baked glow of an entry's text (`glowColor`, `glowSize`): an alpha
/// texture and its origin in the text's coordinates (glow offset
/// included).
struct GlowLayer {
    index: usize,
    texture: TextureRef,
    origin: Vec2,
}

/// Batocera's text list properties beyond ES's, allocated for a theme
/// using one (`glowColor`, `extraTextColor`, `extraTextSelectedColor`,
/// `scrollbarColor`, `<itemTemplate>`) or a hover row.
struct TextListBatocera {
    /// `mGlowColor`, `mGlowSize`, `mGlowOffset`.
    glow_color: u32,
    glow_size: i32,
    glow_offset: Vec2,
    /// `mBonusColor` once `mHasBonusColor`, `mBonusSelectedColor` once
    /// `mHasBonusSelectedColor`.
    extra_color: Option<u32>,
    extra_selected_color: Option<u32>,
    /// `mScrollbar`, once enabled by the theme.
    scrollbar: Option<ScrollbarComponent>,
    /// `mItemTemplate`.
    template: Option<ListTemplate>,
    /// `mHotRow`: the row under the mouse, -1 for none.
    hot_row: i32,
    /// The glows of the rows drawn (made when first drawn, dropped when
    /// they leave the drawn rows or their text changes).
    glows: Vec<GlowLayer>,
    /// Bumped when the opacity changes, so the extra color of the rows
    /// (which `text_cache_color` does not capture) is applied again.
    color_epoch: u8,
    /// The opacity the rows' colors were last computed with.
    colored_opacity: u8,
    /// Batocera's mouse: a press, its row and its hold time.
    mouse: mouse::ListMouse,
    /// `mCameraOffset` where the mouse left it (a clicked row is not
    /// scrolled to; a drag scrolls the rows), until the cursor moves
    /// otherwise.
    camera_override: Option<f32>,
    /// `groupBy`, `sortBy`.
    groups: Option<Box<ListGroups>>,
}

impl Default for TextListBatocera {
    fn default() -> Self {
        Self {
            glow_color: 0,
            glow_size: 2,
            glow_offset: Vec2::ZERO,
            extra_color: None,
            extra_selected_color: None,
            scrollbar: None,
            template: None,
            hot_row: -1,
            glows: Vec::new(),
            color_epoch: 0,
            colored_opacity: 255,
            mouse: mouse::ListMouse::default(),
            camera_override: None,
            groups: None,
        }
    }
}

impl TextListBatocera {
    /// Whether the rows have a glow.
    fn has_glow(&self) -> bool {
        self.glow_color & 0xFF != 0 && self.glow_size > 0
    }

    /// Whether the texts mark their `(...)` and `[...]` segments.
    fn has_extra(&self) -> bool {
        self.extra_color.is_some() || self.extra_selected_color.is_some()
    }

    /// Forgets the instances and glows of the entries (the entries
    /// changed).
    fn forget_entries(&mut self) {
        self.glows.clear();
        if let Some(t) = &mut self.template {
            t.instances.clear();
            t.last_cursor = -1;
        }
    }
}

/// `color` with its alpha scaled by `opacity` (Batocera's `color & 0xFFFFFF00
/// | (unsigned char)((color & 0xFF) * opacity)`).
fn faded(color: u32, opacity: u8) -> u32 {
    if opacity == 255 {
        return color;
    }
    let alpha = ((color & 0xFF) as f32 * (f32::from(opacity) / 255.0)) as u8;
    (color & 0xFFFFFF00) | u32::from(alpha)
}

/// Sets `mShowing` of an item template instance's theme state.
fn set_instance_showing(comp: &ComponentRef, showing: bool) {
    let mut c = comp.borrow_mut();
    if let Some(t) = theme_ext::as_themed(&mut *c)
        && let Some(ext) = t.theme_ext_slot().as_mut()
    {
        ext.showing = showing;
    }
}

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
    /// Batocera's additions of a theme using them (see the module docs).
    bato: Option<Box<TextListBatocera>>,
    /// Batocera's `longMouseClick` listener: what a press held on a row
    /// runs, `None` for none.
    long_mouse_click: Option<fn()>,
    /// Binds the `<itemTemplate>` instances (set by the view; only used
    /// when the theme has a template).
    template_binder: Option<TemplateBinder<T>>,
    /// Reads what `groupBy` and `sortBy` ask for (set by the view).
    entry_reader: Option<EntryReader<T>>,
    /// `isShowing()`.
    showing: bool,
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
            bato: None,
            long_mouse_click: None,
            template_binder: None,
            entry_reader: None,
            showing: false,
        }
    }

    /// `add(name, obj, colorId)`: list management stuff.
    pub fn add(&mut self, name: &str, obj: T, color_id: u32) {
        self.add_with_icon(name, obj, color_id, None);
    }

    /// `add` with an image drawn with the text (Batocera).
    pub fn add_with_icon(&mut self, name: &str, obj: T, color_id: u32, icon: Option<EntryIcon>) {
        debug_assert!((color_id as usize) < COLOR_ID_COUNT);

        let entry = Entry {
            name: name.to_owned(),
            object: obj,
            data: TextListData {
                color_id,
                text_cache: None,
                text_cache_color: 0,
                text_cache_extra: 0,
                icon,
            },
        };
        IListComponent::add(self, entry);
    }

    /// Sets the images of the entry icons (Batocera).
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
        if let Some(b) = &mut self.bato {
            b.glows.clear();
        }
    }

    /// `setUppercase`.
    pub fn set_uppercase(&mut self, uppercase: bool) {
        self.uppercase = uppercase;
        for e in &mut self.list.entries {
            e.data.text_cache = None;
        }
        if let Some(b) = &mut self.bato {
            b.glows.clear();
        }
    }

    /// Sets what binds the `<itemTemplate>` instances to their entries
    /// (Batocera themes; Batocera only makes templates for lists of
    /// bindable objects: without a binder the rows stay texts).
    pub fn set_item_template_binder(&mut self, binder: Option<TemplateBinder<T>>) {
        self.template_binder = binder;
        if let Some(t) = self.bato.as_mut().and_then(|b| b.template.as_mut()) {
            t.instances.clear();
            t.last_cursor = -1;
        }
    }

    /// Whether the rows are drawn as `<itemTemplate>` instances.
    pub fn has_item_template(&self) -> bool {
        self.template_binder.is_some()
            && self.batocera
            && self.bato.as_ref().is_some_and(|b| b.template.is_some())
    }

    /// The item template instances made so far, with their entries.
    #[cfg(test)]
    pub fn template_instances(&self) -> Vec<(usize, ComponentRef)> {
        self.bato
            .as_ref()
            .and_then(|b| b.template.as_ref())
            .map_or(Vec::new(), |t| {
                t.instances
                    .iter()
                    .map(|i| (i.index, i.comp.clone()))
                    .collect()
            })
    }

    /// Batocera's `mHotRow`: the row drawn as hovered by the mouse (the
    /// selector's colors at a tenth of their opacity), -1 for none. Only
    /// drawn with Batocera's render.
    #[cfg(test)]
    pub fn set_hot_row(&mut self, row: i32) {
        if row < 0 && self.bato.is_none() {
            return;
        }
        self.bato.get_or_insert_with(Default::default).hot_row = row;
    }

    /// `mHotRow`.
    pub fn hot_row(&self) -> i32 {
        self.bato.as_ref().map_or(-1, |b| b.hot_row)
    }

    /// The row at the screen point `(x, y)` (Batocera's `hitTest` rows),
    /// `parent_trans` being the transform `render` gets; `None` outside
    /// the box or the rows. Batocera's layout only.
    #[cfg(test)]
    pub fn row_at(&mut self, parent_trans: &Transform, x: f32, y: f32) -> Option<i32> {
        if !self.batocera || self.size() == 0 {
            return None;
        }
        let trans = *parent_trans * self.get_transform();
        let size = self.base.size();
        // the box on the screen (an unrotated list)
        let a = trans * Vec3::ZERO;
        let b = trans * Vec3::new(size.x, size.y, 0.0);
        let (left, right) = (a.x.min(b.x), a.x.max(b.x));
        let (top, bottom) = (a.y.min(b.y), a.y.max(b.y));
        if x < left || x >= right || y < top || y >= bottom || size.y <= 0.0 {
            return None;
        }
        let row_height = self.batocera_row_height();
        let scale = (b.y - a.y) / size.y;
        let local = (y - a.y) / scale + self.camera_offset(row_height);
        let row = (local / row_height).floor() as i32;
        (0..self.size()).contains(&row).then_some(row)
    }

    /// The scrollbar of a Batocera theme (`scrollbarColor`).
    #[cfg(test)]
    pub fn scrollbar(&self) -> Option<&ScrollbarComponent> {
        self.bato.as_ref().and_then(|b| b.scrollbar.as_ref())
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

    /// The entries (`mEntries`).
    #[cfg(test)]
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

    /// The Batocera properties of `elem` (a `batocera` theme), in the order
    /// of Batocera's `applyTheme`: `opacity` (`GuiComponent::applyTheme`),
    /// the scrollbar, the `<itemTemplate>`, then with `COLOR` the extra
    /// colors and the glow. Nothing is allocated for an element using none
    /// of them.
    ///
    /// Batocera quirks kept: an element without `<itemTemplate>`,
    /// `extraTextColor`, `extraTextSelectedColor`, `glowSize`, `glowOffset`
    /// or `scrollbarColor` keeps the previous value (`glowColor` goes back
    /// to none).
    fn apply_batocera_theme(
        &mut self,
        theme: &Rc<ThemeData>,
        view: &str,
        elem: &ThemeElement,
        properties: u32,
    ) {
        if elem.has("opacity") {
            self.set_opacity((elem.get_float("opacity") * 255.0) as u8);
        }

        let template = elem.item_template();
        let color = properties & theme_flags::COLOR != 0;
        let grouping = ListGroups::from_theme(theme, view, elem);
        let uses = template.is_some()
            || grouping.is_some()
            || elem.has("scrollbarColor")
            || (color
                && (elem.has("glowColor")
                    || elem.has("extraTextColor")
                    || elem.has("extraTextSelectedColor")));
        if !uses && self.bato.is_none() {
            return;
        }
        self.set_groups(grouping);
        let b = self.bato.get_or_insert_with(Default::default);

        if elem.has("scrollbarColor") || b.scrollbar.is_some() {
            b.scrollbar
                .get_or_insert_with(ScrollbarComponent::new)
                .apply_theme_element(elem);
        }

        if let Some(template) = template {
            b.template = Some(ListTemplate {
                theme: theme.clone(),
                element: template.clone(),
                size: Vec2::ZERO,
                instances: Vec::new(),
                last_cursor: -1,
                last_state: CursorState::Stopped,
            });
        }

        if color {
            if elem.has("extraTextColor") {
                b.extra_color = Some(elem.get_uint("extraTextColor"));
            }
            if elem.has("extraTextSelectedColor") {
                b.extra_selected_color = Some(elem.get_uint("extraTextSelectedColor"));
            }
            b.glow_color = if elem.has("glowColor") {
                elem.get_uint("glowColor")
            } else {
                0
            };
            if elem.has("glowSize") {
                b.glow_size = effects::theme_glow_size(elem.get_float("glowSize"));
            }
            if elem.has("glowOffset") {
                b.glow_offset = elem.get_vec2("glowOffset");
            }
            b.glows.clear();
        }
    }

    /// Draws the selector at `y`, the box's width: the selector image, or
    /// the rectangle of the selector colors, faded by `opacity` (Batocera's
    /// render; ES's passes 255).
    ///
    /// Batocera bug fixed: Batocera fades the selector rectangle with the
    /// list but not the selector image, which stayed opaque while the list
    /// faded; both fade.
    fn render_selector(&mut self, trans: &Transform, y: f32, opacity: u8) {
        if self.selector_image.has_image() {
            if self.selector_image.get_opacity() != opacity {
                self.selector_image.set_opacity(opacity);
            }
            self.selector_image.set_position(0.0, y, 0.0);
            self.selector_image.render(trans);
        } else {
            renderer::set_matrix(trans);
            renderer::draw_rect_ex(
                0.0,
                y,
                self.base.size().x,
                self.selector_height,
                faded(self.selector_color, opacity),
                faded(self.selector_color_end, opacity),
                self.selector_color_gradient_horizontal,
                Blend::SrcAlpha,
                Blend::OneMinusSrcAlpha,
            );
        }
    }

    /// Batocera's hover row (`mHotRow`): the selector's colors at a tenth
    /// of their opacity, a row tall.
    fn render_hot_row(&self, trans: &Transform, y: f32, entry_size: f32, opacity: u8) {
        let fade = |c: u32| {
            let alpha = ((c & 0xFF) as f32 * (f32::from(opacity) / 255.0) * HOT_ROW_OPACITY) as u8;
            (c & 0xFFFFFF00) | u32::from(alpha)
        };
        renderer::set_matrix(trans);
        renderer::draw_rect_ex(
            0.0,
            y + self.selector_offset_y,
            self.base.size().x,
            entry_size,
            fade(self.selector_color),
            fade(self.selector_color_end),
            self.selector_color_gradient_horizontal,
            Blend::SrcAlpha,
            Blend::OneMinusSrcAlpha,
        );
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
        // Batocera: where the mouse left the rows
        if let Some(camera) = self.bato.as_ref().and_then(|b| b.camera_override) {
            return camera;
        }
        let height = self.base.size().y;
        let total_height = self.total_height(row_height);
        let cursor = self.list.cursor;

        // move the camera to scroll
        if total_height > height && cursor < self.size() {
            let offset = self.row_top(cursor, row_height) + ((row_height - height) / 2.0);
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
    /// A theme's `<itemTemplate>` draws each row as its instance (no
    /// selector), from two rows above the visible ones to two below; the
    /// hover row, the glow, the extra colors and the scrollbar follow
    /// Batocera; the component's opacity fades the selector, the hover row,
    /// the texts and the glow.
    fn render_batocera(&mut self, parent_trans: &Transform, trans: &Transform, font: &Rc<Font>) {
        self.arrange();
        let size = self.base.size();
        let opacity = self.base.opacity;

        let entry_size = self.batocera_row_height();
        let camera_offset = self.camera_offset(entry_size);
        let mut start_entry = self.first_row_at(camera_offset, entry_size);
        let screen_count = if self.line_count > 0 {
            self.line_count
        } else {
            (size.y / entry_size) as i32
        };
        let mut last_entry = self.size().min(start_entry + screen_count + 1);
        // (ES's `UseFullscreenPaging` pages by the rows shown)
        self.viewport_height = screen_count;

        let template = self.has_item_template();
        if template {
            start_entry = (start_entry - 2).max(0);
            last_entry = self.size().min(last_entry + 2);
        }

        if let Some(b) = &mut self.bato
            && b.colored_opacity != opacity
        {
            // the extra colors depend on it too
            b.colored_opacity = opacity;
            b.color_epoch = b.color_epoch.wrapping_add(1);
        }

        // `Renderer::getScreenRect(trans, mSize)`: the box, rounded
        let a = *trans * Vec3::ZERO;
        let b = *trans * Vec3::new(size.x, size.y, 0.0);
        renderer::push_clip_rect(
            Vec2i::new(math::round(a.x) as i32, math::round(a.y) as i32),
            Vec2i::new(math::round(b.x - a.x) as i32, math::round(b.y - a.y) as i32),
        );

        self.render_group_headers(trans, camera_offset, entry_size);
        let grouped = self.grouped();
        let mut y = start_entry as f32 * entry_size - camera_offset;
        if template {
            self.render_templates(
                trans,
                start_entry,
                last_entry,
                screen_count,
                camera_offset,
                entry_size,
            );
        } else {
            let hot_row = self.hot_row();
            for i in start_entry..last_entry {
                if grouped {
                    y = self.row_top(i, entry_size) - camera_offset;
                }
                if i == self.list.cursor {
                    self.render_selector(trans, y + self.selector_offset_y, opacity);
                } else if i == hot_row {
                    self.render_hot_row(trans, y, entry_size, opacity);
                }
                self.render_entry(trans, font, i, y, entry_size);

                y += entry_size;
                if y > size.y {
                    break;
                }
            }
            // the glows of the rows no longer drawn
            if let Some(b) = &mut self.bato
                && !b.glows.is_empty()
            {
                let drawn = start_entry.max(0) as usize..last_entry.max(0) as usize;
                b.glows.retain(|g| drawn.contains(&g.index));
            }
        }

        renderer::pop_clip_rect();

        self.list_render_title_overlay(trans);

        self.base.render_children(trans);

        let position = self.base.position;
        let total_height = self.total_height(entry_size);
        if let Some(bar) = self.bato.as_mut().and_then(|b| b.scrollbar.as_mut())
            && bar.is_enabled()
        {
            bar.set_container_bounds(position, size, true);
            bar.set_range(0.0, total_height, size.y);
            // Batocera quirk: with a template, the position of the first
            // row made, two above the visible ones
            bar.set_scroll_position(if grouped {
                camera_offset
            } else {
                start_entry as f32 * entry_size
            });
            bar.render(parent_trans);
        }
    }

    /// The `<itemTemplate>` rows of Batocera's render: the instances of the
    /// entries `start..end` (made, bound and, for the cursor's, activated
    /// when first drawn) shown at their rows; the others hidden, and
    /// dropped more than a page away.
    fn render_templates(
        &mut self,
        trans: &Transform,
        start: i32,
        end: i32,
        screen_count: i32,
        camera_offset: f32,
        entry_size: f32,
    ) {
        let size = Vec2::new(self.base.size().x, entry_size);
        let cursor = self.list.cursor;
        let showing = self.showing;
        let opacity = self.base.opacity;
        let Some(binder) = self.template_binder.clone() else {
            return;
        };
        let Some(b) = &mut self.bato else {
            return;
        };
        let groups = b.groups.as_ref().filter(|g| g.grouped());
        let Some(t) = &mut b.template else {
            return;
        };
        if t.size != size {
            t.instances.clear();
            t.size = size;
        }

        // the rows no longer drawn: hidden, dropped beyond a page
        let keep = (start - screen_count).max(0) as usize..(end + screen_count).max(0) as usize;
        t.instances.retain(|inst| keep.contains(&inst.index));
        let drawn = start.max(0) as usize..end.max(0) as usize;
        for inst in &mut t.instances {
            if drawn.contains(&inst.index) {
                continue;
            }
            if inst.showing {
                inst.comp.borrow_mut().on_hide();
                inst.showing = false;
            }
            if inst.visible {
                inst.comp.borrow_mut().set_visible(false);
                inst.visible = false;
            }
        }

        let mut y = start as f32 * entry_size - camera_offset;
        for i in drawn {
            if let Some(groups) = groups {
                y = groups.row_top(i) - camera_offset;
            }
            let position = match t.instances.iter().position(|inst| inst.index == i) {
                Some(position) => position,
                None => {
                    let Some(comp) = theme_ext::instantiate_template(&t.theme, &t.element, size)
                    else {
                        y += entry_size;
                        continue;
                    };
                    {
                        let mut c = comp.borrow_mut();
                        if let Some(th) = theme_ext::as_themed(&mut *c) {
                            th.ext_mut().scale_origin = Vec2::ZERO;
                        }
                    }
                    set_instance_showing(&comp, showing);
                    if opacity != 255 {
                        comp.borrow_mut().set_opacity(opacity);
                    }
                    // the label, without the favorite mark when the
                    // template shows the favorite itself
                    let entry = &self.list.entries[i];
                    let mut label = std::borrow::Cow::Borrowed(entry.name.as_str());
                    if label.contains(FAVORITE_MARK)
                        && theme_ext::template_binds(&comp, "{game:favorite}")
                    {
                        label = std::borrow::Cow::Owned(label.replace(FAVORITE_MARK, ""));
                    }
                    binder(&entry.object, &label, &comp);
                    if i as i32 == cursor {
                        theme_ext::play_template_activation(&comp, true);
                        // (Batocera's `mLastCursor` follows every cursor
                        // change, template or not)
                        if t.last_cursor < 0 {
                            t.last_cursor = cursor;
                        }
                    }
                    t.instances.push(TemplateInstance {
                        index: i,
                        comp,
                        showing,
                        visible: true,
                    });
                    t.instances.len() - 1
                }
            };
            let inst = &mut t.instances[position];
            if !inst.visible {
                inst.comp.borrow_mut().set_visible(true);
                inst.visible = true;
            }
            if showing && !inst.showing {
                inst.comp.borrow_mut().on_show();
                inst.showing = true;
            }
            let mut c = inst.comp.borrow_mut();
            c.set_position(0.0, y, 0.0);
            c.render(trans);
            drop(c);

            y += entry_size;
        }
    }

    /// The glow layer of entry `i`'s text cache (baked when first drawn:
    /// Batocera draws the text 8 x `glowSize` times per frame, 4 times at
    /// twice the alpha for a size of 1 without offset). Leaves the cache to
    /// be recolored.
    fn glow_layer(&mut self, i: usize) -> Option<(TextureRef, Vec2)> {
        let b = self.bato.as_deref_mut()?;
        if !b.has_glow() {
            return None;
        }
        if let Some(g) = b.glows.iter().find(|g| g.index == i) {
            return Some((g.texture.clone(), g.origin));
        }
        let entry = &mut self.list.entries[i];
        let cache = entry.data.text_cache.as_mut()?;
        let cross = b.glow_size == 1 && b.glow_offset == Vec2::ZERO;
        let alpha = if cross {
            ((b.glow_color & 0xFF) * 2).min(0xFF)
        } else {
            b.glow_color & 0xFF
        } as u8;
        let g = if cross { 1 } else { b.glow_size };
        let coverage = text_coverage(&self.font, cache, 2 * g);
        // the cache was drawn white: recolor it
        entry.data.text_cache_color = !entry.data.text_cache_color;
        let (coverage, w, h, origin) = coverage?;
        let layer = effects::glow_alpha(&coverage, w as usize, h as usize, g, alpha, cross);
        let texture = effects::alpha_texture_of(w as usize, h as usize, layer);
        let origin = origin + b.glow_offset;
        b.glows.push(GlowLayer {
            index: i,
            texture: texture.clone(),
            origin,
        });
        Some((texture, origin))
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
        // Batocera's render: the opacity, the extra colors and the glow
        let bato = if self.batocera {
            self.bato.as_deref()
        } else {
            None
        };
        let opacity = if self.batocera {
            self.base.opacity
        } else {
            255
        };
        let mark_extra = bato.is_some_and(TextListBatocera::has_extra);
        let has_glow = bato.is_some_and(TextListBatocera::has_glow);

        {
            let entry = &mut self.list.entries[i as usize];
            if entry.data.text_cache.is_none() {
                entry.data.text_cache_color = 0x000000FF;
                entry.data.text_cache_extra = 0;
                let upper;
                let text = if self.uppercase {
                    upper = string_util::to_upper(&entry.name);
                    &upper
                } else {
                    &entry.name
                };
                entry.data.text_cache = Some(if mark_extra {
                    font.build_text_cache_ex(
                        text,
                        Vec2::ZERO,
                        0x000000FF,
                        0.0,
                        font::Alignment::Left,
                        DEFAULT_LINE_SPACING,
                        true,
                    )
                } else {
                    font.build_text_cache_at(text, 0.0, 0.0, 0x000000FF)
                });
            }
        }
        let glow = if has_glow {
            self.glow_layer(i as usize)
        } else {
            None
        };
        let glow_rgb = self.bato.as_ref().map_or(0, |b| b.glow_color & 0xFFFFFF00);

        // Batocera: `extraTextSelectedColor` on the cursor's row, else
        // `extraTextColor`; the key of what the extra color depends on
        let (extra, extra_key) = match self.bato.as_deref() {
            Some(b) if mark_extra => {
                let selected = cursor == i;
                let extra = match b.extra_selected_color {
                    Some(c) if selected => Some(c),
                    _ => b.extra_color,
                };
                (
                    extra.map(|c| faded(c, opacity)),
                    u8::from(selected) | (b.color_epoch << 1),
                )
            }
            _ => (None, 0),
        };

        let entry = &mut self.list.entries[i as usize];

        let color = if cursor == i && self.selected_color != 0 {
            self.selected_color
        } else {
            self.colors[entry.data.color_id as usize]
        };
        // Batocera bug fixed: Batocera fades the selector and the glow with
        // the list's opacity but not the texts, which stayed opaque while
        // the list faded out; they fade too (as Batocera's texts do)
        let color = faded(color, opacity);

        let Some(cache) = entry.data.text_cache.as_mut() else {
            return;
        };

        if entry.data.text_cache_color != color
            || (mark_extra && entry.data.text_cache_extra != extra_key)
        {
            match extra {
                // Batocera's `setColors`: the `(...)` and `[...]` segments
                Some(extra) => cache.set_colors(color, extra),
                None => cache.set_color(color),
            }
            entry.data.text_cache_color = color;
            entry.data.text_cache_extra = extra_key;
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
        // Batocera: the entry's image takes the width of its glyph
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

        // Batocera: the entry's image, before or after the text,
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
        if let Some(glow) = &glow {
            draw_glow(&draw_trans, glow, glow_rgb | u32::from(opacity));
        }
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
            if let Some(glow) = &glow {
                draw_glow(&draw_trans, glow, glow_rgb | u32::from(opacity));
            }
            renderer::set_matrix(&draw_trans);
            font.render_text_cache(Some(cache));
            render_entry_icon(&mut self.entry_icons, self.marquee_offset2 as f32);
        }
    }
}

/// Draws a baked glow layer (`(texture, origin)`) under a text drawn with
/// `trans`, in `color` (Batocera draws it with the glyph atlas, `linear`).
fn draw_glow(trans: &Transform, glow: &(TextureRef, Vec2), color: u32) {
    let (texture, origin) = glow;
    let mut glow_trans = *trans;
    glow_trans.translate(Vec3::new(origin.x, origin.y, 0.0));
    renderer::set_matrix(&glow_trans);
    renderer::bind_texture(Some(texture));
    renderer::set_texture_linear(true);
    let (w, h) = (texture.width() as f32, texture.height() as f32);
    let v = [
        Vertex::new(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), color),
        Vertex::new(Vec2::new(0.0, h), Vec2::new(0.0, 1.0), color),
        Vertex::new(Vec2::new(w, 0.0), Vec2::new(1.0, 0.0), color),
        Vertex::new(Vec2::new(w, h), Vec2::new(1.0, 1.0), color),
    ];
    renderer::draw_triangle_strips(&v);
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
    ///
    /// Batocera: the scrollbar shows again, and with an `<itemTemplate>`
    /// the cursor's instance plays `activate` and the previous one's
    /// `deactivate` (when the cursor or its state changed).
    fn on_cursor_changed(&mut self, state: CursorState) {
        self.marquee_offset = 0;
        self.marquee_offset2 = 0;
        self.marquee_time = 0;
        // (`updateCameraOffset`: the cursor's row is scrolled to)
        if let Some(b) = &mut self.bato {
            b.camera_override = None;
        }

        if let Some(b) = &mut self.bato {
            if let Some(bar) = &mut b.scrollbar {
                bar.on_cursor_changed();
            }
            let cursor = self.list.cursor;
            if let Some(t) = &mut b.template
                && (t.last_cursor != cursor || t.last_state != state)
            {
                if let Some(inst) = t.instances.iter().find(|i| i.index as i32 == cursor) {
                    theme_ext::play_template_activation(&inst.comp, true);
                }
                if t.last_cursor >= 0
                    && t.last_cursor != cursor
                    && let Some(inst) = t.instances.iter().find(|i| i.index as i32 == t.last_cursor)
                {
                    theme_ext::play_template_activation(&inst.comp, false);
                }
                t.last_cursor = cursor;
                t.last_state = state;
            }
        }

        if let Some(cb) = &self.cursor_changed_callback {
            cb(state);
        }
    }

    /// `clear`: Batocera's instances and glows go with the entries.
    fn clear(&mut self) {
        if let Some(b) = &mut self.bato {
            b.forget_entries();
            if let Some(g) = &mut b.groups {
                g.clear();
            }
        }
        let l = self.ilist_mut();
        l.entries.clear();
        l.cursor = 0;
        self.list_input(0);
        self.on_cursor_changed(CursorState::Stopped);
    }

    /// `remove(const_iterator&)`: the instances and glows of the entries
    /// after it move up with them.
    ///
    /// ES quirk: `onCursorChanged` runs before the entry is erased, so it
    /// still sees the removed entry.
    fn remove_at(&mut self, index: usize) {
        let l = self.ilist_mut();
        if l.cursor > 0 && index as i32 <= l.cursor {
            l.cursor -= 1;
            self.on_cursor_changed(CursorState::Stopped);
        }

        self.ilist_mut().entries.remove(index);

        if let Some(b) = &mut self.bato {
            if let Some(g) = &mut b.groups {
                g.remove(index);
            }
            b.glows.retain(|g| g.index != index);
            for g in &mut b.glows {
                if g.index > index {
                    g.index -= 1;
                }
            }
            if let Some(t) = &mut b.template {
                t.instances.retain(|i| i.index != index);
                for i in &mut t.instances {
                    if i.index > index {
                        i.index -= 1;
                    }
                }
                t.last_cursor = -1;
            }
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

    /// ES quirk: `isVisible()` is not checked.
    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();

        let font = self.font.clone();

        if self.size() == 0 {
            return;
        }

        if self.batocera {
            self.render_batocera(parent_trans, &trans, &font);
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
        self.render_selector(&trans, selector_y, 255);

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

        self.arrange();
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
        self.base.input_children(config, input)
    }

    /// ES bug fixed: ES keeps the inherited `GuiComponent::onHide`, so a
    /// list scrolling when its view is hidden keeps its velocity. The
    /// release is lost when the view is left while the key is held
    /// (`mLockInput` during the launch animation, the input manager closed
    /// during the game), and the list scrolls by itself on return. Stop the
    /// scrolling first, then hide the children as ES does.
    ///
    /// Batocera: the `<itemTemplate>` instances are hidden too.
    fn on_hide(&mut self) {
        if self.get_scrolling_velocity() != 0 {
            self.stop_scrolling(false);
        }

        // GuiComponent::onHide
        self.showing = false;
        self.base.hide_children();

        if let Some(t) = self.bato.as_mut().and_then(|b| b.template.as_mut()) {
            for inst in &mut t.instances {
                inst.comp.borrow_mut().on_hide();
                inst.showing = false;
            }
        }
        self.show_group_headers(false);
    }

    /// Batocera: the `<itemTemplate>` instances are shown, the marquee
    /// starts over and the scrollbar shows (Batocera's render).
    fn on_show(&mut self) {
        // GuiComponent::onShow
        self.showing = true;
        self.base.show_children();

        if !self.batocera {
            return;
        }
        if let Some(b) = &mut self.bato {
            if let Some(t) = &mut b.template {
                for inst in &mut t.instances {
                    inst.comp.borrow_mut().on_show();
                    inst.showing = true;
                }
            }
            if let Some(bar) = &mut b.scrollbar {
                bar.on_cursor_changed();
            }
        }
        self.show_group_headers(true);
        self.marquee_offset = 0;
        self.marquee_offset2 = 0;
        self.marquee_time = 0;
    }

    /// Batocera: the `<itemTemplate>` instances and the group headers take
    /// the list's opacity.
    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        self.base.set_children_opacity(opacity);
        if let Some(t) = self.bato.as_mut().and_then(|b| b.template.as_mut()) {
            for inst in &t.instances {
                inst.comp.borrow_mut().set_opacity(opacity);
            }
        }
        for header in self.group_headers() {
            header.borrow_mut().set_opacity(opacity);
        }
    }

    fn update(&mut self, delta_time: i32) {
        // Batocera: the scrollbar's fade (the main loop is woken for its
        // steps) and the shown `<itemTemplate>` instances' storyboards
        if let Some(b) = &mut self.bato {
            if let Some(bar) = &mut b.scrollbar {
                bar.update(delta_time);
                if let Some(ms) = bar.next_change_in() {
                    power_saver::wake_in(ms);
                }
            }
            if let Some(t) = &b.template {
                for inst in &t.instances {
                    if inst.showing {
                        inst.comp.borrow_mut().update(delta_time);
                    }
                }
            }
        }

        self.arrange();
        for header in self.group_headers() {
            header.borrow_mut().update(delta_time);
        }

        self.list_update(delta_time);
        // Batocera: a press held on a row
        self.update_long_click(delta_time);

        if !self.is_scrolling() && self.size() > 0 {
            // always reset the marquee offsets
            self.marquee_offset = 0;
            self.marquee_offset2 = 0;

            // if we're not scrolling and this object's text goes outside our size, marquee it!
            // Batocera: the entry's image scrolls with the text
            let icon_width = self.list.entries[self.list.cursor as usize]
                .data
                .icon
                .map_or(0.0, |_| entry_icon_size(&self.font).x);
            let text_length = self.cursor_text_length() + icon_width;
            let limit = self.base.size().x - self.horizontal_margin * 2.0;

            if text_length > limit {
                // loop
                // pixels per second ( based on nes-mini font at 1920x1080 to produce a speed of 200 )
                let base_speed = self.marquee_speed();
                // Degauss's text scroll speed: the pixels per second scaled
                // (exactly the same at NORMAL), the gap between the copies
                // kept
                let speed = base_speed * text_component::marquee_speed_factor();
                let delay = 3000.0f32;
                let scroll_length = text_length;
                let return_length = base_speed * 1.5;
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

        // Batocera themes, and every theme on a Batocera installation:
        // Batocera's layout of the rows
        self.batocera = theme.is_batocera() || crate::core::installation::is_batocera();

        let Some(elem) = theme.get_element(view, element, "textlist") else {
            return;
        };

        if theme.is_batocera() {
            self.apply_batocera_theme(theme, view, elem, properties);
        }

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
        let mut top_left = Vec2::new(f32::MAX, f32::MAX);
        for list in cache.vertex_lists() {
            for v in list.iter() {
                top_left = Vec2::new(top_left.x.min(v.pos.x), top_left.y.min(v.pos.y));
            }
        }
        top_left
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
    fn es_layout_drag_moves_the_cursor_by_rows_and_is_no_click() {
        use crate::core::mouse::test_util as mouse;
        let _home = crate::test_support::TempHome::new();
        settings::set_bool("UseFullscreenPaging", false);
        let _rec = Recorder::install(1280, 720);
        mouse::init();
        let log = mouse::push_input_log();
        let mut l = list(20, 5);
        l.render(&Transform::IDENTITY);
        let es = entry_size(&font(), 1.5) as i32;
        let row_y = |l: &List, i: i32| (i - l.get_viewport_top()) * es + es / 2;
        let hit = |l: &mut List, y: i32| {
            let mut hits = crate::core::mouse::HitTest::new();
            l.hit_test(10, y, &Transform::IDENTITY, &mut hits);
        };

        // a press on the selected row, then a drag upwards
        let y0 = row_y(&l, 0);
        hit(&mut l, y0);
        assert_eq!(l.hot_row(), 0);
        assert_eq!(l.on_mouse_click(1, true, 10, y0), Some(true));
        l.on_mouse_move(10, y0 - es / 2);
        assert_eq!(l.list.cursor, 0, "half a row");
        l.on_mouse_move(10, y0 - es - es / 4);
        assert_eq!(l.list.cursor, 1);
        l.on_mouse_move(10, y0 - 4 * es - es / 4);
        assert_eq!(l.list.cursor, 4);
        // the rows page after the cursor, as with the d-pad
        l.render(&Transform::IDENTITY);
        assert_eq!(l.get_viewport_top(), 2);
        // released: a press that dragged is no click
        l.on_mouse_click(1, false, 10, y0 - 4 * es);
        window::flush_deferred();
        assert!(log.borrow().is_empty(), "{:?}", log.borrow());

        // a click on the selected row without a drag: OK
        let y = row_y(&l, 4);
        hit(&mut l, y);
        l.on_mouse_click(1, true, 10, y);
        hit(&mut l, y);
        l.on_mouse_click(1, false, 10, y);
        window::flush_deferred();
        assert_eq!(*log.borrow(), ["1=a", "0=a"]);
        mouse::deinit();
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

    /// A Batocera theme's `gamelist` text list at (0, 0), 0.5 x 0.5 of the
    /// 1280x720 screen, with `props`.
    fn batocera_themed(n: i32, props: &str) -> List {
        let theme = test_util::theme_batocera(&format!(
            r#"<view name="basic"><textlist name="gamelist">
                <pos>0 0</pos><size>0.5 0.5</size>{props}
            </textlist></view>"#
        ));
        let mut l = List::new();
        for i in 0..n {
            l.add(&format!("entry {i}"), i, 0);
        }
        l.apply_theme(&theme, "basic", "gamelist", theme_flags::ALL);
        assert!(l.batocera);
        l
    }

    /// The commands of a frame drawing an alpha texture (the glows).
    fn glows(cmds: &[DrawCmd]) -> Vec<&DrawCmd> {
        cmds.iter()
            .filter(|c| {
                // (not a glyph atlas: 2048 texels wide)
                c.texture
                    .as_ref()
                    .is_some_and(|t| t.kind() == renderer::TextureType::Alpha && t.width() < 2048)
            })
            .collect()
    }

    #[test]
    fn batocera_extras_cost_nothing_unused() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1280, 720);
        // the extra color key sits in the entry data's padding
        #[allow(dead_code)]
        struct Before {
            color_id: u32,
            text_cache: Option<TextCache>,
            text_cache_color: u32,
            icon: Option<EntryIcon>,
        }
        assert_eq!(
            std::mem::size_of::<TextListData>(),
            std::mem::size_of::<Before>()
        );
        // a Batocera theme using none of them: nothing allocated
        let l = batocera_themed(3, "<lines>4</lines><selectorColor>FF0000FF</selectorColor>");
        assert!(l.bato.is_none());
        assert!(l.scrollbar().is_none());
        assert!(!l.has_item_template());
        // nor with a RetroPie theme
        let retropie = test_util::theme(
            r#"<view name="basic"><textlist name="gamelist"><size>0.5 0.5</size></textlist></view>"#,
        );
        let mut l = List::new();
        l.apply_theme(&retropie, "basic", "gamelist", theme_flags::ALL);
        assert!(l.bato.is_none());
    }

    #[test]
    fn batocera_glow_is_baked_once_under_each_row() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        let rec = Recorder::install(1280, 720);
        // carbon's detailed view on ARM: glowSize stays at its default, 2
        let mut l = batocera_themed(3, "<glowColor>000000A0</glowColor>");
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // the selector, then each row's glow and text
        assert_eq!(cmds.len(), 1 + 3 * 2);
        let g = glows(&cmds);
        assert_eq!(g.len(), 3);
        for row in 0..3 {
            let glow = &cmds[1 + row * 2];
            assert!(
                glow.texture
                    .as_ref()
                    .is_some_and(|t| t.kind() == renderer::TextureType::Alpha && t.height() < 200),
                "{:?}",
                cmds.iter()
                    .map(|c| (
                        c.texture.as_ref().map(|t| t.height()),
                        top_left(c),
                        c.smooth
                    ))
                    .collect::<Vec<_>>()
            );
            // the glow color, the list's opacity as the vertex alpha
            assert_eq!(glow.verts[0].col, 0x000000FF);
            // the glow reaches 2 px (and the pad) around the glyphs
            let text = &cmds[2 + row * 2];
            assert!(top_left(glow).x <= top_left(text).x - 2.0);
            assert!(top_left(glow).y <= top_left(text).y - 2.0);
            assert!(text.texture.as_ref().unwrap().width() == 2048, "the atlas");
        }
        // the layer, in the glow alpha
        let layer = g[0].texture.as_ref().unwrap();
        let pixels = layer.pixels();
        let renderer::Pixels::Alpha(alpha) = &*pixels else {
            panic!("an alpha layer");
        };
        let top = *alpha.iter().max().unwrap();
        // (the copies composite: at least one copy's alpha where they overlap)
        assert!(top >= 0xA0, "{top:#x}");
        drop(pixels);

        // baked once: the same layers next frame
        let first = g[0].texture.clone().unwrap();
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert!(Rc::ptr_eq(
            glows(&cmds)[0].texture.as_ref().unwrap(),
            &first
        ));
        assert_eq!(l.bato.as_ref().unwrap().glows.len(), 3);

        // a size of 1 without offset: the 4 neighbours at twice the alpha
        let mut l = batocera_themed(1, "<glowColor>00000060</glowColor><glowSize>1</glowSize>");
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        let layer = glows(&cmds)[0].texture.clone().unwrap();
        let pixels = layer.pixels();
        let renderer::Pixels::Alpha(alpha) = &*pixels else {
            panic!("an alpha layer");
        };
        assert!(*alpha.iter().max().unwrap() >= 0xC0);
        drop(pixels);

        // no glow color: no layer (Batocera's default size alone draws none)
        let mut l = batocera_themed(
            2,
            "<glowSize>3</glowSize><scrollbarColor>FFFFFFFF</scrollbarColor>",
        );
        l.render(&Transform::IDENTITY);
        assert!(glows(&rec.frame()).is_empty());
    }

    #[test]
    fn batocera_extra_text_colors_follow_the_cursor() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        let rec = Recorder::install(1280, 720);
        let theme = test_util::theme_batocera(
            r#"<view name="basic"><textlist name="gamelist">
                <pos>0 0</pos><size>0.5 0.5</size>
                <primaryColor>C0C0C0FF</primaryColor><selectedColor>C0C0C0FF</selectedColor>
                <extraTextColor>606060</extraTextColor>
                <extraTextSelectedColor>A0A0A0</extraTextSelectedColor>
            </textlist></view>"#,
        );
        let mut l = List::new();
        l.add("Game (USA)", 0, 0);
        l.add("Game [b]", 1, 0);
        l.apply_theme(&theme, "basic", "gamelist", theme_flags::ALL);

        // the first and the last glyph's colors of each row
        let colors = |l: &mut List| {
            l.render(&Transform::IDENTITY);
            let cmds = rec.frame();
            cmds.iter()
                .filter(|c| c.texture.is_some())
                .map(|c| (c.verts[0].col, c.verts.last().unwrap().col))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            colors(&mut l),
            [(0xC0C0C0FF, 0xA0A0A0FF), (0xC0C0C0FF, 0x606060FF)]
        );
        // the cursor moves: the extra colors follow, the main color being
        // the same
        l.list_input(1);
        l.stop_scrolling(false);
        assert_eq!(
            colors(&mut l),
            [(0xC0C0C0FF, 0x606060FF), (0xC0C0C0FF, 0xA0A0A0FF)]
        );
    }

    #[test]
    fn batocera_opacity_fades_the_selector_texts_and_glow() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        let rec = Recorder::install(1280, 720);
        let mut l = batocera_themed(
            2,
            "<opacity>0.5</opacity><selectorColor>000000FF</selectorColor>\
             <primaryColor>0000FFFF</primaryColor><glowColor>FF000080</glowColor>",
        );
        assert_eq!(l.get_opacity(), 127);
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // the selector, then glow and text per row
        assert_eq!(cmds[0].verts[0].col, 0x0000007F);
        assert_eq!(cmds[1].verts[0].col, 0xFF00007F);
        assert_eq!(cmds[2].verts[0].col, 0x0000FF7F);

        // back to opaque: recolored
        l.set_opacity(255);
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert_eq!(cmds[0].verts[0].col, 0x000000FF);
        assert_eq!(cmds[2].verts[0].col, 0x0000FFFF);

        // ES's render ignores the opacity, as ES
        l.set_opacity(127);
        l.batocera = false;
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert_eq!(cmds[0].verts[0].col, 0x000000FF);
        assert_eq!(texts(&cmds)[0].verts[0].col, 0x0000FFFF);
    }

    #[test]
    fn batocera_scrollbar_shows_on_moves_then_fades() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        let rec = Recorder::install(1280, 720);
        // carbon's
        let props = "<scrollbarColor>96969620</scrollbarColor><scrollbarCorner>0.49</scrollbarCorner>\
                     <scrollbarSize>0.0065</scrollbarSize><scrollbarAlignment>outerright</scrollbarAlignment>";
        let mut l = batocera_themed(40, props);
        l.on_show();
        let bar = l.scrollbar().unwrap();
        assert!(bar.is_enabled());
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // the last command: the bar, 2 px right of the box, 1280 * 0.0065
        // = 8 px wide, at the top
        let last = cmds.last().unwrap();
        assert!(last.texture.is_none());
        assert_eq!(top_left(last), Vec2::new(642.0, 0.0));
        assert_eq!(last.verts[3].pos.x, 650.0);
        assert_eq!(last.verts[0].col, 0x96969620);

        // visible 1.5 s, then fading 350 ms, the loop woken for both
        l.update(1500);
        l.update(175);
        l.render(&Transform::IDENTITY);
        assert_eq!(rec.frame().last().unwrap().verts[0].col, 0x96969610);
        l.update(200);
        assert!(l.scrollbar().unwrap().next_change_in().is_none());
        l.render(&Transform::IDENTITY);
        let hidden = rec.frame();
        assert!(hidden.last().unwrap().texture.is_some(), "a text, no bar");

        // a move shows it again, lower
        l.list_input(1);
        l.stop_scrolling(false);
        assert_eq!(l.scrollbar().unwrap().next_change_in(), Some(1500));
        for _ in 0..10 {
            l.list_input(1);
            l.stop_scrolling(false);
        }
        l.render(&Transform::IDENTITY);
        let bar = rec.frame().last().unwrap().clone();
        assert!(bar.texture.is_none());
        assert!(top_left(&bar).y > 0.0);

        // a list that fits: no bar
        let mut l = batocera_themed(3, props);
        l.on_show();
        l.render(&Transform::IDENTITY);
        assert!(rec.frame().last().unwrap().texture.is_some());
    }

    #[test]
    fn batocera_hover_row_and_hit_rows() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        let rec = Recorder::install(1280, 720);
        let mut l = batocera_themed(
            20,
            "<lines>4</lines><selectorColor>FF0000FF</selectorColor><selectorColorEnd>00FF00FF</selectorColorEnd>",
        );
        assert_eq!(l.hot_row(), -1);
        assert!(l.bato.is_none());
        l.set_hot_row(1);
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // the selector, row 0, the hover rectangle, row 1, rows 2 and 3
        assert_eq!(cmds.len(), 1 + 1 + 1 + 3);
        let hot = &cmds[2];
        assert!(hot.texture.is_none());
        assert_eq!(top_left(hot), Vec2::new(0.0, 90.0));
        assert_eq!(hot.verts[3].pos, Vec2::new(640.0, 180.0));
        // a tenth of the selector's alpha (25.5)
        assert_eq!(hot.verts[0].col, 0xFF000019);
        // the cursor's row has the selector instead
        l.set_hot_row(0);
        l.render(&Transform::IDENTITY);
        assert_eq!(rec.frame().len(), 1 + 4);
        l.set_hot_row(-1);

        // rows under a point, with the camera
        assert_eq!(l.row_at(&Transform::IDENTITY, 10.0, 10.0), Some(0));
        assert_eq!(l.row_at(&Transform::IDENTITY, 10.0, 200.0), Some(2));
        assert_eq!(l.row_at(&Transform::IDENTITY, 700.0, 10.0), None);
        assert_eq!(l.row_at(&Transform::IDENTITY, 10.0, 400.0), None);
        l.list_input(10);
        l.stop_scrolling(false);
        // cursor 10 centered: rows 8.5 to 12.5 shown
        assert_eq!(l.row_at(&Transform::IDENTITY, 10.0, 10.0), Some(8));
        assert_eq!(l.row_at(&Transform::IDENTITY, 10.0, 170.0), Some(10));
        let mut moved = Transform::IDENTITY;
        moved.translate(Vec3::new(100.0, 100.0, 0.0));
        assert_eq!(l.row_at(&moved, 50.0, 150.0), None);
        assert_eq!(l.row_at(&moved, 150.0, 270.0), Some(10));
    }

    #[test]
    fn batocera_item_template_rows() {
        let _lock = test_util::settings_lock();
        settings::set_bool("UseFullscreenPaging", false);
        crate::core::components::register_theme_extras();
        let rec = Recorder::install(1280, 720);
        let theme = test_util::theme_batocera(
            r#"<view name="basic"><textlist name="gamelist">
                <pos>0 0</pos><size>0.5 0.5</size><lines>4</lines>
                <scrollbarColor>FFFFFFFF</scrollbarColor>
                <itemTemplate>
                  <text name="label"><text>{grid:label}</text>
                    <storyboard event="activate"><animation property="opacity" to="0.5" duration="100"/></storyboard>
                    <storyboard event="deactivate"><animation property="opacity" to="0.8" duration="100"/></storyboard>
                  </text>
                  <text name="fav"><text>{game:favorite}</text></text>
                </itemTemplate>
            </textlist></view>"#,
        );
        let mut l = List::new();
        for i in 0..30 {
            let name = if i == 3 {
                "\u{F006} fav".to_owned()
            } else {
                format!("entry {i}")
            };
            l.add(&name, i, 0);
        }
        l.apply_theme(&theme, "basic", "gamelist", theme_flags::ALL);
        // without a binder (no bindable objects) the rows stay texts
        assert!(!l.has_item_template());
        l.on_show();
        l.render(&Transform::IDENTITY);
        assert!(l.template_instances().is_empty());
        let _ = rec.frame();

        /// `{grid:label}`, and the 4th entry as a favorite.
        struct Source<'a>(i32, &'a str);
        impl crate::core::theme_data::BindingSource for Source<'_> {
            fn get(
                &self,
                namespace: &str,
                path: &str,
            ) -> Option<crate::core::theme_data::BoundValue> {
                use crate::core::theme_data::BoundValue;
                match (namespace, path) {
                    ("grid", "label") => Some(BoundValue::Str(self.1.to_owned())),
                    ("game", "favorite") => Some(BoundValue::Bool(self.0 == 3)),
                    _ => None,
                }
            }
        }
        let bound = Rc::new(RefCell::new(Vec::new()));
        let b = bound.clone();
        l.set_item_template_binder(Some(Rc::new(
            move |o: &i32, label: &str, inst: &ComponentRef| {
                b.borrow_mut().push((*o, label.to_owned()));
                theme_ext::update_bindings(inst, &Source(*o, label));
            },
        )));
        assert!(l.has_item_template());
        l.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // rows 0 to 4 shown (4 lines and the next), 2 more below: 0 to 6
        let made: Vec<i32> = bound.borrow().iter().map(|(o, _)| *o).collect();
        assert_eq!(made, (0..7).collect::<Vec<_>>());
        // the label: the row's name, without the favorite mark when the
        // template shows the favorite itself
        assert_eq!(bound.borrow()[0].1, "entry 0");
        assert_eq!(bound.borrow()[3].1, "fav");
        // no selector: the first command is a text
        assert!(
            cmds[0].texture.is_some(),
            "{:?}",
            cmds.iter()
                .map(|c| (c.texture.is_some(), top_left(c), c.verts[0].col))
                .collect::<Vec<_>>()
        );
        // the cursor's instance plays `activate`
        let running = |l: &List, index: usize, event: &str| {
            let (_, comp) = l
                .template_instances()
                .into_iter()
                .find(|(i, _)| *i == index)
                .unwrap();
            let label = {
                let c = comp.borrow();
                theme_ext::as_themed_ref(&*c)
                    .and_then(|t| t.theme_ext())
                    .map(|e| e.children[0].clone())
                    .unwrap()
            };
            let c = label.borrow();
            theme_ext::as_themed_ref(&*c)
                .is_some_and(|t| theme_ext::is_storyboard_running(t, event))
        };
        assert!(running(&l, 0, "activate"));
        assert!(!running(&l, 1, "activate"));

        // the cursor moves: activate on the new row, deactivate on the old
        l.list_input(1);
        l.stop_scrolling(false);
        assert!(running(&l, 1, "activate"));
        assert!(running(&l, 0, "deactivate"));
        // drawn again: nothing bound again
        l.render(&Transform::IDENTITY);
        let _ = rec.frame();
        assert_eq!(bound.borrow().len(), 7);

        // far away: the rows more than a page from the drawn ones dropped
        for _ in 0..19 {
            l.list_input(1);
            l.stop_scrolling(false);
        }
        assert_eq!(l.cursor(), 20);
        l.render(&Transform::IDENTITY);
        let _ = rec.frame();
        let mut kept: Vec<usize> = l.template_instances().iter().map(|(i, _)| *i).collect();
        kept.sort_unstable();
        // the camera shows rows 18.5 to 22.5: 16 to 24 made, the first ones
        // dropped
        assert_eq!(kept, (16..25).collect::<Vec<_>>());
        assert!(running(&l, 20, "activate"));
        // two rows further: 18 to 26 drawn, 16 and 17 kept hidden
        for _ in 0..2 {
            l.list_input(1);
            l.stop_scrolling(false);
        }
        l.render(&Transform::IDENTITY);
        let _ = rec.frame();
        let t = l.bato.as_ref().unwrap().template.as_ref().unwrap();
        let mut states: Vec<(usize, bool)> =
            t.instances.iter().map(|i| (i.index, i.visible)).collect();
        states.sort_unstable();
        assert_eq!(states.len(), 11);
        assert_eq!(states[0], (16, false));
        assert_eq!(states[1], (17, false));
        assert!(states[2..].iter().all(|s| s.1));

        // hidden with the list
        l.on_hide();
        let t = l.bato.as_ref().unwrap().template.as_ref().unwrap();
        assert!(t.instances.iter().all(|i| !i.showing));
        l.on_show();
        let t = l.bato.as_ref().unwrap().template.as_ref().unwrap();
        assert!(t.instances.iter().all(|i| i.showing));

        // clearing the list drops them
        l.clear();
        assert!(l.template_instances().is_empty());
    }
}
