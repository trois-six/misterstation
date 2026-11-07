//! Batocera's `CarouselComponent` (feature V1): a carousel of items (the
//! games of the `gamecarousel` game list view), drawn like the system
//! view's carousel. Re-implemented from Batocera's behavior, never copied.
//!
//! Each item shows, in order of preference, an instance of the theme's
//! `<itemTemplate>`, the item's image of the carousel's `imageSource`
//! (`gamecarouselLogo` element), or its name (`gamecarouselLogoText`).
//! The item components are made when first needed (the items around the
//! cursor: the visible ones and a buffer that grows with the scrolling
//! speed), their images loaded in the background.
//!
//! `CarouselComponent<T>` is generic over the item type: the view gives it
//! the media path of an item ([`CarouselComponent::set_media_path_provider`])
//! and what binds an item component to an item
//! ([`CarouselComponent::set_logo_binder`]).
//!
//! Differences from Batocera, for the target's budgets: Batocera keeps the
//! component of every item it has shown and updates all of them every
//! frame; here only the items within [`KEEP_RADIUS`] of the cursor keep
//! theirs (memory bounded whatever the list size), and the update walks
//! only those. Mouse input is not handled (no mouse support yet).

use std::cell::Cell;
use std::rc::Rc;

use super::component_list::CursorChangedCallback;
use super::i_list::{CursorState, IList, IListComponent, LIST_SCROLL_STYLE_SLOW, ListLoopType};
use super::image_component::ImageComponent;
use super::text_component::TextComponent;
use super::theme_ext::{self, Themed};
use crate::core::animations::LambdaAnimation;
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::{self, Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer::{self, Blend};
use crate::core::resources::font::{Alignment, Font, font_size_large, font_size_medium};
use crate::core::settings;
use crate::core::sound::Sound;
use crate::core::theme_data::{ThemeData, ThemeElement, environment, theme_flags};
use crate::core::utils::file_system_util;

/// The default view of the carousel (`mThemeViewName`).
pub const THEME_VIEW_NAME: &str = "gamecarousel";
/// The image element of the items (`mThemeLogoName`).
pub const THEME_LOGO_NAME: &str = "gamecarouselLogo";
/// The text element of the items (`mThemeLogoTextName`).
pub const THEME_LOGO_TEXT_NAME: &str = "gamecarouselLogoText";
/// The carousel element (`mThemeElementName`).
pub const THEME_ELEMENT_NAME: &str = "gamecarousel";
/// The carousel element type (`mThemeClass`).
pub const THEME_CLASS: &str = "gamecarousel";

/// The favorite mark of a decorated name (`GameNameFormatter`).
const FAVORITE_MARK: &str = "\u{F006} ";

// buffer values for scrolling velocity (left, stopped, right)
const LOGO_BUFFERS_LEFT: [i32; 3] = [-5, -2, -1];
const LOGO_BUFFERS_RIGHT: [i32; 3] = [1, 2, 5];

/// The items further than this from the cursor (in items, around the
/// ring) lose their component: more than the largest drawn range (the
/// visible items and a buffer of 5), so the drawn items keep theirs.
pub const KEEP_RADIUS: i32 = 16;

/// `CarouselType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarouselType {
    Horizontal,
    Vertical,
    VerticalWheel,
    HorizontalWheel,
}

/// `CarouselImageSource`: the image an item shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarouselImageSource {
    Text,
    Thumbnail,
    Image,
    Marquee,
    Fanart,
    Titleshot,
    Boxart,
    Cartridge,
    Boxback,
    Mix,
}

impl CarouselImageSource {
    /// The `imageSource` value.
    fn parse(value: &str) -> Self {
        match value {
            "text" => Self::Text,
            "image" => Self::Image,
            "marquee" => Self::Marquee,
            "fanart" => Self::Fanart,
            "titleshot" => Self::Titleshot,
            "boxart" => Self::Boxart,
            "cartridge" => Self::Cartridge,
            "boxback" => Self::Boxback,
            "mix" => Self::Mix,
            _ => Self::Thumbnail,
        }
    }

    /// The item property holding the image (`marquee` for text).
    pub fn media_name(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Thumbnail => "thumbnail",
            Self::Titleshot => "titleshot",
            Self::Boxart => "boxart",
            Self::Boxback => "boxback",
            Self::Marquee | Self::Text => "marquee",
            Self::Fanart => "fanart",
            Self::Cartridge => "cartridge",
            Self::Mix => "mix",
        }
    }
}

/// `CarouselComponentData`: the item's component, made when first needed.
#[derive(Default)]
pub struct CarouselData {
    pub logo: Option<ComponentRef>,
}

/// The path of an item's media (`getProperty(mediaName)`).
pub type MediaPathProvider<T> = Rc<dyn Fn(&T, &str) -> String>;

/// Binds an item component to its item (`updateBindings(entry.object)`),
/// with the item's label (`{grid:label}` of an item template).
pub type LogoBinder<T> = Rc<dyn Fn(&T, &str, &ComponentRef)>;

/// `class CarouselComponent : public IList<CarouselComponentData, IBindable*>`.
pub struct CarouselComponent<T> {
    base: GuiComponentBase,
    list: IList<CarouselData, T>,

    // unit is list index
    cam_offset: Rc<Cell<f32>>,

    was_rendered: bool,
    showing: bool,

    cursor_changed_callback: Option<CursorChangedCallback>,

    theme: Option<Rc<ThemeData>>,
    theme_view_name: String,

    last_cursor: i32,
    last_cursor_state: CursorState,

    carousel_type: CarouselType,
    image_source: CarouselImageSource,

    logo_scale: f32,
    logo_rotation: f32,
    logo_rotation_origin: Vec2,
    logo_alignment: Alignment,
    max_logo_count: i32,
    logo_size: Vec2,
    logo_pos: Vec2,
    default_transition: String,
    scroll_sound: String,
    transition_speed: f32,
    min_logo_opacity: f32,

    any_logo_has_scale_storyboard: bool,
    any_logo_has_opacity_storyboard: bool,

    scaled_spacing: f32,

    color: u32,
    color_end: u32,
    color_gradient_horizontal: bool,

    media_path: Option<MediaPathProvider<T>>,
    binder: Option<LogoBinder<T>>,
    /// The entries holding a component.
    live: Vec<usize>,
}

impl<T: 'static> Default for CarouselComponent<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// `Math::easeOutQuint`.
fn ease_out_quint(t: f32) -> f32 {
    let t = t - 1.0;
    t * t * t * t * t + 1.0
}

/// The themed state of `comp`'s component, if it has one.
fn with_themed<R>(comp: &ComponentRef, f: impl FnOnce(&mut dyn Themed) -> R) -> Option<R> {
    let mut c = comp.borrow_mut();
    theme_ext::as_themed(&mut *c).map(f)
}

/// The themed children of an item component (an item template's
/// elements).
fn themed_children(comp: &ComponentRef) -> Vec<ComponentRef> {
    let c = comp.borrow();
    theme_ext::as_themed_ref(&*c)
        .and_then(|t| t.theme_ext())
        .map_or(Vec::new(), |e| e.children.clone())
}

/// `selectStoryboard(name)` of an item component and its themed children
/// (`CarouselItemTemplate::selectStoryboard`).
fn select_storyboard(comp: &ComponentRef, name: &str) -> bool {
    let mut selected = false;
    for child in themed_children(comp) {
        selected |= select_storyboard(&child, name);
    }
    with_themed(comp, |t| theme_ext::select_storyboard(t, name)).unwrap_or(false) || selected
}

/// `deselectStoryboard()` of an item component and its themed children.
fn deselect_storyboard(comp: &ComponentRef) {
    for child in themed_children(comp) {
        deselect_storyboard(&child);
    }
    with_themed(comp, |t| theme_ext::deselect_storyboard(t, true));
}

/// `startStoryboard()` of an item component and its themed children.
fn start_storyboard(comp: &ComponentRef) {
    for child in themed_children(comp) {
        start_storyboard(&child);
    }
    with_themed(comp, theme_ext::start_storyboard);
}

/// `storyBoardExists(name, propertyName)`: a storyboard of the event
/// `name` animating `property`, on the component or a themed child.
fn storyboard_exists(comp: &ComponentRef, name: &str, property: &str) -> bool {
    let own = {
        let c = comp.borrow();
        theme_ext::as_themed_ref(&*c)
            .and_then(|t| t.theme_ext())
            .is_some_and(|e| {
                e.storyboards.iter().any(|sb| {
                    sb.event == name && sb.animations.iter().any(|a| a.property == property)
                })
            })
    };
    own || themed_children(comp)
        .iter()
        .any(|c| storyboard_exists(c, name, property))
}

/// Whether a themed child of `comp` binds `{game:favorite}`.
fn binds_favorite(comp: &ComponentRef) -> bool {
    themed_children(comp).iter().any(|child| {
        let bound = {
            let c = child.borrow();
            theme_ext::as_themed_ref(&*c)
                .and_then(|t| t.theme_ext())
                .is_some_and(|e| {
                    e.bindings
                        .iter()
                        .any(|(_, b)| b.source().contains("{game:favorite}"))
                })
        };
        bound || binds_favorite(child)
    })
}

/// Sets `mShowing` of an item component's theme state.
fn set_showing(comp: &ComponentRef, showing: bool) {
    with_themed(comp, |t| {
        if let Some(ext) = t.theme_ext_slot().as_mut() {
            ext.showing = showing;
        }
    });
}

impl<T: 'static> CarouselComponent<T> {
    /// `CarouselComponent(window)`.
    pub fn new() -> Self {
        let (w, h) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let mut c = Self {
            base: GuiComponentBase::new(),
            list: IList::new(&LIST_SCROLL_STYLE_SLOW, ListLoopType::AlwaysLoop),
            cam_offset: Rc::new(Cell::new(0.0)),
            was_rendered: false,
            showing: false,
            cursor_changed_callback: None,
            theme: None,
            theme_view_name: THEME_VIEW_NAME.to_owned(),
            last_cursor: 0,
            last_cursor_state: CursorState::Scrolling,
            carousel_type: CarouselType::Vertical,
            image_source: CarouselImageSource::Thumbnail,
            logo_scale: 1.2,
            logo_rotation: 7.5,
            logo_rotation_origin: Vec2::new(-5.0, 0.5),
            logo_alignment: Alignment::Center,
            max_logo_count: 3,
            logo_size: Vec2::new(0.25 * w, 0.155 * h),
            logo_pos: Vec2::new(-1.0, -1.0),
            default_transition: String::new(),
            scroll_sound: String::new(),
            transition_speed: 500.0,
            min_logo_opacity: 0.5,
            any_logo_has_scale_storyboard: false,
            any_logo_has_opacity_storyboard: false,
            scaled_spacing: 0.0,
            color: 0,
            color_end: 0,
            color_gradient_horizontal: false,
            media_path: None,
            binder: None,
            live: Vec::new(),
        };
        c.set_size(w, h);
        c
    }

    /// Sets what gives the media path of an item.
    pub fn set_media_path_provider(&mut self, provider: Option<MediaPathProvider<T>>) {
        self.media_path = provider;
    }

    /// Sets what binds an item component to its item.
    pub fn set_logo_binder(&mut self, binder: Option<LogoBinder<T>>) {
        self.binder = binder;
    }

    /// `setCursorChangedCallback`.
    pub fn set_cursor_changed_callback(&mut self, func: Option<CursorChangedCallback>) {
        self.cursor_changed_callback = func;
    }

    /// `add(name, obj)`.
    pub fn add(&mut self, name: &str, obj: T) {
        IListComponent::add(
            self,
            super::i_list::Entry {
                name: name.to_owned(),
                object: obj,
                data: CarouselData::default(),
            },
        );
    }

    /// `remove(obj)`: the entry and its component.
    pub fn remove_object(&mut self, obj: &T) -> bool
    where
        T: PartialEq,
    {
        let removed = IListComponent::remove(self, obj);
        if removed {
            // the indices after the removed entry moved
            self.live = (0..self.list.entries.len())
                .filter(|&i| self.list.entries[i].data.logo.is_some())
                .collect();
        }
        removed
    }

    /// The entries (`mEntries`).
    pub fn entries(&self) -> &[super::i_list::Entry<CarouselData, T>] {
        &self.list.entries
    }

    /// `mCursor`.
    pub fn cursor(&self) -> i32 {
        self.list.cursor
    }

    /// `getLastCursor()`.
    pub fn get_last_cursor(&self) -> i32 {
        self.last_cursor
    }

    /// `resetLastCursor()`.
    pub fn reset_last_cursor(&mut self) {
        self.last_cursor = -1;
    }

    /// `mCamOffset`.
    pub fn cam_offset(&self) -> f32 {
        self.cam_offset.get()
    }

    /// `isHorizontalCarousel()`.
    pub fn is_horizontal_carousel(&self) -> bool {
        matches!(
            self.carousel_type,
            CarouselType::Horizontal | CarouselType::HorizontalWheel
        )
    }

    /// The carousel type.
    pub fn carousel_type(&self) -> CarouselType {
        self.carousel_type
    }

    /// The image the items show.
    pub fn image_source(&self) -> CarouselImageSource {
        self.image_source
    }

    /// `getDefaultTransition()`.
    pub fn get_default_transition(&self) -> &str {
        &self.default_transition
    }

    /// `getLogo(index)`.
    pub fn get_logo(&self, index: i32) -> Option<ComponentRef> {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.list.entries.get(i))
            .and_then(|e| e.data.logo.clone())
    }

    /// The number of items holding a component.
    pub fn live_logo_count(&self) -> usize {
        self.live.len()
    }

    /// `setDefaultBackground(color, colorEnd, gradientHorizontal)`.
    pub fn set_default_background(&mut self, color: u32, color_end: u32, horizontal: bool) {
        self.color = color;
        self.color_end = color_end;
        self.color_gradient_horizontal = horizontal;
    }

    /// `moveCursorFast(forward)`: ten items away, wrapping (nothing on a
    /// list of ten items or less).
    fn move_cursor_fast(&self, forward: bool) -> i32 {
        let mut value = self.list.cursor;
        let count = if forward { 10 } else { -10 };
        let sz = self.list.size();

        if count >= sz {
            return value;
        }

        value += count;
        if value < 0 {
            value += sz;
        }
        if value >= sz {
            value -= sz;
        }

        value
    }

    /// The ring distance between two entries.
    fn ring_distance(&self, a: usize, b: usize) -> i32 {
        let n = self.list.size();
        let d = (a as i32 - b as i32).rem_euclid(n.max(1));
        d.min(n - d)
    }

    /// Drops the components of the entries far from the cursor.
    fn prune_logos(&mut self) {
        let cursor = self.list.cursor.max(0) as usize;
        let mut k = 0;
        while k < self.live.len() {
            let i = self.live[k];
            let keep = i < self.list.entries.len()
                && self.ring_distance(i, cursor) <= KEEP_RADIUS.max(self.max_logo_count);
            if keep {
                k += 1;
            } else {
                if let Some(e) = self.list.entries.get_mut(i) {
                    e.data.logo = None;
                }
                self.live.swap_remove(k);
            }
        }
    }

    /// `ensureLogos()`: the components of the items around the cursor.
    fn ensure_logos(&mut self) {
        if self.list.entries.is_empty() {
            return;
        }

        let center = self.list.cursor;
        let logo_count = self.max_logo_count.min(self.list.size());
        let mut buffer_left = LOGO_BUFFERS_LEFT[0];
        let mut buffer_right = LOGO_BUFFERS_RIGHT[0];

        if logo_count == 1 {
            buffer_left = 0;
            buffer_right = 0;
        }

        let n = self.list.size();
        for i in (center - logo_count / 2 + buffer_left)..=(center + logo_count / 2 + buffer_right)
        {
            self.ensure_logo(i.rem_euclid(n) as usize);
        }
    }

    /// `ensureLogo(entry)`: makes the item's component if it has none.
    fn ensure_logo(&mut self, index: usize) {
        if self.list.entries[index].data.logo.is_some() {
            return;
        }
        let Some(theme) = self.theme.clone() else {
            return;
        };
        let view = self.theme_view_name.clone();
        let full_size = self.logo_size * self.logo_scale;
        let mut label = self.list.entries[index].name.clone();

        // itemTemplate
        let mut logo: Option<ComponentRef> = None;
        let mut is_template = false;
        if let Some(template) = theme
            .get_element(&view, THEME_ELEMENT_NAME, THEME_CLASS)
            .and_then(ThemeElement::item_template)
        {
            logo = theme_ext::instantiate_template(&theme, template, full_size);
            if let Some(l) = &logo {
                is_template = true;
                with_themed(l, |t| t.ext_mut().scale_origin = Vec2::ZERO);
            }
        }

        let logo = match logo {
            Some(logo) => logo,
            None => {
                let media_name = self.image_source.media_name();
                let path = match (&self.media_path, self.image_source) {
                    (Some(provider), source) if source != CarouselImageSource::Text => {
                        provider(&self.list.entries[index].object, media_name)
                    }
                    _ => String::new(),
                };

                if !path.is_empty() && file_system_util::exists(&path) {
                    let mut l = ImageComponent::new();
                    l.set_max_size_v(full_size);
                    // Batocera: "If it's of type image, it's probably the
                    // systemview"
                    if self.image_source == CarouselImageSource::Image {
                        l.set_is_linear(true);
                    }
                    l.apply_theme(
                        &theme,
                        &view,
                        THEME_LOGO_NAME,
                        theme_flags::COLOR | theme_flags::ALIGNMENT | theme_flags::VISIBLE,
                    );
                    l.set_image_async(&path, false);

                    if self.image_source == CarouselImageSource::Image
                        && self.base.size().x != self.logo_size.x
                        && self.base.size().y != self.logo_size.y
                    {
                        l.set_rotate_by_target_size(true);
                    }

                    let logo: ComponentRef = gui_component::make(l);
                    logo
                } else {
                    // no logo in theme; use text
                    let font_size = if environment::environment().small_screen {
                        font_size_medium()
                    } else {
                        font_size_large()
                    };
                    let mut text = TextComponent::with_text(
                        &label,
                        Font::get(font_size as i32, Font::get_default_path()),
                        0x000000FF,
                        Alignment::Center,
                    );
                    text.set_size_v(full_size);
                    text.apply_theme(
                        &theme,
                        &view,
                        THEME_LOGO_TEXT_NAME,
                        theme_flags::FONT_PATH
                            | theme_flags::FONT_SIZE
                            | theme_flags::COLOR
                            | theme_flags::FORCE_UPPERCASE
                            | theme_flags::LINE_SPACING
                            | theme_flags::TEXT,
                    );

                    if self.is_vertical() {
                        text.set_horizontal_alignment(self.logo_alignment);
                        text.set_vertical_alignment(Alignment::Center);
                    } else {
                        text.set_horizontal_alignment(Alignment::Center);
                        text.set_vertical_alignment(self.logo_alignment);
                    }

                    gui_component::make(text)
                }
            }
        };

        // a template showing the favorite itself drops the name's mark
        if is_template && label.contains(FAVORITE_MARK) && binds_favorite(&logo) {
            label = label.replace(FAVORITE_MARK, "");
        }
        if let Some(binder) = &self.binder {
            binder(&self.list.entries[index].object, &label, &logo);
        }

        {
            let mut l = logo.borrow_mut();
            let origin = if self.is_vertical() {
                match self.logo_alignment {
                    Alignment::Left => Vec2::new(0.0, 0.5),
                    Alignment::Right => Vec2::new(1.0, 0.5),
                    _ => Vec2::new(0.5, 0.5),
                }
            } else {
                match self.logo_alignment {
                    Alignment::Top => Vec2::new(0.5, 0.0),
                    Alignment::Bottom => Vec2::new(0.5, 1.0),
                    _ => Vec2::new(0.5, 0.5),
                }
            };
            l.set_origin_v(origin);

            let denormalized = self.logo_size * origin;
            l.set_position(denormalized.x, denormalized.y, 0.0);
        }

        let has = |name: &str, property: &str| storyboard_exists(&logo, name, property);
        self.any_logo_has_scale_storyboard = ["deactivate", "activate", "scroll", ""]
            .iter()
            .any(|n| has(n, "scale"));
        self.any_logo_has_opacity_storyboard = ["deactivate", "activate", "scroll", ""]
            .iter()
            .any(|n| has(n, "opacity"));

        if !select_storyboard(&logo, "deactivate") && !select_storyboard(&logo, "") {
            deselect_storyboard(&logo);
        }
        if self.showing && self.was_rendered {
            set_showing(&logo, true);
        }

        self.list.entries[index].data.logo = Some(logo);
        self.live.push(index);
    }

    fn is_vertical(&self) -> bool {
        matches!(
            self.carousel_type,
            CarouselType::Vertical | CarouselType::VerticalWheel
        )
    }

    /// `getCarouselFromTheme(elem)`.
    fn get_carousel_from_theme(&mut self, elem: &ThemeElement) {
        // Batocera bug fixed: Batocera sizes the logos with the screen for
        // any view but "gamecarousel", so a custom view based on it got
        // logos sized for the screen instead of the carousel
        let size = self.base.size();

        if elem.has("type") {
            self.carousel_type = match elem.get_string("type") {
                "vertical" => CarouselType::Vertical,
                "vertical_wheel" => CarouselType::VerticalWheel,
                "horizontal_wheel" => CarouselType::HorizontalWheel,
                _ => CarouselType::Horizontal,
            };
        }
        if elem.has("logoScale") {
            self.logo_scale = elem.get_float("logoScale");
        }
        if elem.has("logoSize") {
            self.logo_size = elem.get_vec2("logoSize") * size;
        }
        if elem.has("logoPos") {
            self.logo_pos = elem.get_vec2("logoPos") * size;
        }
        if elem.has("maxLogoCount") {
            self.max_logo_count = math::round(elem.get_float("maxLogoCount")) as i32;
        }
        if elem.has("logoRotation") {
            self.logo_rotation = elem.get_float("logoRotation");
        }
        if elem.has("logoRotationOrigin") {
            self.logo_rotation_origin = elem.get_vec2("logoRotationOrigin");
        }
        if elem.has("logoAlignment") {
            self.logo_alignment = match elem.get_string("logoAlignment") {
                "left" => Alignment::Left,
                "right" => Alignment::Right,
                "top" => Alignment::Top,
                "bottom" => Alignment::Bottom,
                _ => Alignment::Center,
            };
        }

        if elem.has("color") {
            self.color = elem.get_uint("color");
            self.color_end = self.color;
        }
        if elem.has("colorEnd") {
            self.color_end = elem.get_uint("colorEnd");
        }
        if elem.has("gradientType") {
            // Batocera bug fixed: Batocera's test is inverted
            // (`compare("horizontal")` is 0 for "horizontal"), so a
            // horizontal gradient was drawn vertically; as ES's system
            // carousel
            self.color_gradient_horizontal = elem.get_string("gradientType") == "horizontal";
        }

        if elem.has("scrollSound") {
            self.scroll_sound = elem.get_string("scrollSound").to_owned();
        }

        if elem.has("defaultTransition") {
            self.default_transition = elem.get_string("defaultTransition").to_owned();
        }

        if elem.has("transitionSpeed") {
            self.transition_speed = elem.get_float("transitionSpeed");
        }

        if elem.has("minLogoOpacity") {
            self.min_logo_opacity = elem.get_float("minLogoOpacity");
        }

        if elem.has("scaledLogoSpacing") {
            self.scaled_spacing = elem.get_float("scaledLogoSpacing");
        }

        if elem.has("imageSource") {
            self.image_source = CarouselImageSource::parse(elem.get_string("imageSource"));
        }
    }

    /// The logo spacing and offsets of `renderCarousel`.
    fn layout(&self) -> (Vec2, f32, f32) {
        let size = self.base.size();
        let cam_offset = self.cam_offset.get();
        let max = self.max_logo_count as f32;
        let mut logo_spacing = Vec2::ZERO; // NB: logoSpacing will include the size of the logo itself as well!
        let mut x_off;
        let mut y_off;

        let vertical_x = || match self.logo_alignment {
            Alignment::Left => self.logo_size.x / 10.0,
            Alignment::Right => size.x - (self.logo_size.x * 1.1),
            _ => (size.x - self.logo_size.x) / 2.0,
        };
        let horizontal_y = || match self.logo_alignment {
            Alignment::Top => self.logo_size.y / 10.0,
            Alignment::Bottom => size.y - (self.logo_size.y * 1.1),
            _ => (size.y - self.logo_size.y) / 2.0,
        };

        match self.carousel_type {
            CarouselType::VerticalWheel => {
                y_off = (size.y - self.logo_size.y) / 2.0 - (cam_offset * logo_spacing.y);
                x_off = vertical_x();
            }
            CarouselType::Vertical => {
                logo_spacing.y = ((size.y - (self.logo_size.y * max)) / max) + self.logo_size.y;
                y_off = (size.y - self.logo_size.y) / 2.0 - (cam_offset * logo_spacing.y);
                x_off = vertical_x();
            }
            CarouselType::HorizontalWheel => {
                // Batocera quirk (as ES's system carousel): the wheels
                // never set the spacing, the items turn around the center
                x_off = (size.x - self.logo_size.x) / 2.0 - (cam_offset * logo_spacing.y);
                y_off = horizontal_y();
            }
            CarouselType::Horizontal => {
                logo_spacing.x = ((size.x - (self.logo_size.x * max)) / max) + self.logo_size.x;
                x_off = (size.x - self.logo_size.x) / 2.0 - (cam_offset * logo_spacing.x);
                y_off = horizontal_y();
            }
        }

        if self.logo_pos.x >= 0.0 {
            x_off = self.logo_pos.x
                - if self.carousel_type == CarouselType::Horizontal {
                    cam_offset * logo_spacing.x
                } else {
                    0.0
                };
        }

        if self.logo_pos.y >= 0.0 {
            y_off = self.logo_pos.y
                - if self.carousel_type == CarouselType::Vertical {
                    cam_offset * logo_spacing.y
                } else {
                    0.0
                };
        }

        (logo_spacing, x_off, y_off)
    }

    /// The range of item positions `renderCarousel` draws.
    fn drawn_range(&self) -> (i32, i32) {
        let cam_offset = self.cam_offset.get();
        let center = cam_offset as i32;
        let logo_count = self.max_logo_count.min(self.list.size());

        // Adding texture loading buffers depending on scrolling speed and status
        let buffer_index = (self.get_scrolling_velocity() + 1).clamp(0, 2) as usize;
        let mut buffer_left = LOGO_BUFFERS_LEFT[buffer_index];
        let mut buffer_right = LOGO_BUFFERS_RIGHT[buffer_index];

        if logo_count == 1 && cam_offset == 0.0 {
            buffer_left = 0;
            buffer_right = 0;
        }

        (
            center - logo_count / 2 + buffer_left,
            center + logo_count / 2 + buffer_right,
        )
    }

    /// Draws the item at position `i` (`renderLogo`).
    fn render_logo(&mut self, i: i32, carousel_trans: &Transform, layout: (Vec2, f32, f32)) {
        let (logo_spacing, x_off, y_off) = layout;
        let n = self.list.size();
        let index = i.rem_euclid(n);
        let cursor = self.list.cursor;

        let mut logo_trans = *carousel_trans;

        if self.carousel_type == CarouselType::Horizontal
            && self.logo_scale != 1.0
            && self.scaled_spacing != 0.0
        {
            let logo_diff_x =
                ((logo_spacing.x * self.logo_scale) - logo_spacing.x) / 2.0 * self.scaled_spacing;

            let x = i as f32 * logo_spacing.x + x_off;
            let y = i as f32 * logo_spacing.y + y_off;
            if index == cursor {
                logo_trans.translate(Vec3::new(x, y, 0.0));
            } else if i < cursor || (cursor == 0 && index > self.max_logo_count) {
                logo_trans.translate(Vec3::new(x - logo_diff_x, y, 0.0));
            } else {
                logo_trans.translate(Vec3::new(x + logo_diff_x, y, 0.0));
            }
        } else {
            logo_trans.translate(Vec3::new(
                i as f32 * logo_spacing.x + x_off,
                i as f32 * logo_spacing.y + y_off,
                0.0,
            ));
        }

        let distance = i as f32 - self.cam_offset.get();

        let mut scale = 1.0 + ((self.logo_scale - 1.0) * (1.0 - distance.abs()));
        scale = self.logo_scale.min(scale.max(1.0));
        scale /= self.logo_scale;

        let opref = (self.min_logo_opacity.clamp(0.0, 1.0) * 255.0) as i32;

        let mut opacity =
            math::round(opref as f32 + ((0xFF - opref) as f32 * (1.0 - distance.abs()))) as i32;
        opacity = opacity.max(opref);

        self.ensure_logo(index as usize);

        let Some(comp) = self.list.entries[index as usize].data.logo.clone() else {
            return;
        };
        let mut comp = comp.borrow_mut();
        if matches!(
            self.carousel_type,
            CarouselType::VerticalWheel | CarouselType::HorizontalWheel
        ) {
            comp.set_rotation_degrees(self.logo_rotation * distance);
            comp.set_rotation_origin(self.logo_rotation_origin.x, self.logo_rotation_origin.y);
        }

        if !self.any_logo_has_opacity_storyboard {
            comp.set_opacity(opacity.clamp(0, 255) as u8);
        }

        if !self.any_logo_has_scale_storyboard {
            comp.set_scale(scale);
        }

        comp.render(&logo_trans);
    }

    /// `renderCarousel(trans)`.
    fn render_carousel(&mut self, trans: &Transform) {
        renderer::set_matrix(trans);

        let size = self.base.size();
        if self.color != 0 || self.color_end != 0 {
            renderer::draw_rect_ex(
                0.0,
                0.0,
                size.x,
                size.y,
                self.color,
                self.color_end,
                self.color_gradient_horizontal,
                Blend::SrcAlpha,
                Blend::OneMinusSrcAlpha,
            );
        }

        // draw logos: the selected one last
        let layout = self.layout();
        let (first, last) = self.drawn_range();
        let n = self.list.size();
        let cursor = self.list.cursor;
        for i in first..=last {
            if i.rem_euclid(n) != cursor {
                self.render_logo(i, trans, layout);
            }
        }
        for i in first..=last {
            if i.rem_euclid(n) == cursor {
                self.render_logo(i, trans, layout);
            }
        }
    }

    /// The screen rectangle of the carousel (`Renderer::getScreenRect`):
    /// position and size, rounded.
    fn screen_rect(trans: &Transform, size: Vec2) -> (Vec2i, Vec2i) {
        let a = *trans * Vec3::ZERO;
        let b = *trans * Vec3::new(size.x, size.y, 0.0);
        let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
        let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
        (
            Vec2i::new(math::round(x0) as i32, math::round(y0) as i32),
            Vec2i::new(math::round(x1 - x0) as i32, math::round(y1 - y0) as i32),
        )
    }
}

impl<T: 'static> IListComponent for CarouselComponent<T> {
    type EntryData = CarouselData;
    type UserData = T;

    fn ilist(&self) -> &IList<CarouselData, T> {
        &self.list
    }

    fn ilist_mut(&mut self) -> &mut IList<CarouselData, T> {
        &mut self.list
    }

    /// `onCursorChanged`.
    fn on_cursor_changed(&mut self, state: CursorState) {
        if self.list.entries.is_empty() {
            // cleared: no component left
            self.live.clear();
            self.was_rendered = false;
            // Batocera bug fixed: the camera stayed where the previous list
            // left it, so the new list (a folder entered) was drawn around
            // that place instead of its cursor until the next move
            self.base.cancel_animation(0);
            self.cam_offset.set(0.0);
            self.last_cursor = 0;
        }

        // update help style
        self.update_help_prompts();

        let start_pos = self.cam_offset.get();

        let pos_max = self.list.size() as f32;
        let target = self.list.cursor as f32;

        // what's the shortest way to get to our target?
        // it's one of these...

        let mut end_pos = target; // directly
        let dist = (end_pos - start_pos).abs();

        if (target + pos_max - start_pos).abs() < dist {
            end_pos = target + pos_max; // loop around the end (0 -> max)
        }
        if (target - pos_max - start_pos).abs() < dist {
            end_pos = target - pos_max; // loop around the start (max - 1 -> -1)
        }

        self.base.cancel_animation(1);
        self.base.cancel_animation(2);

        if self.last_cursor == self.list.cursor {
            if state == CursorState::Stopped
                && self.last_cursor_state != state
                && let Some(cb) = &self.cursor_changed_callback
            {
                cb(state);
            }

            self.last_cursor_state = state;
            return;
        }
        self.last_cursor_state = state;

        let mut transition_style = settings::get_string("TransitionStyle");
        if transition_style.is_empty() || transition_style == "auto" {
            transition_style = match self.default_transition.as_str() {
                "instant" | "fade" | "slide" | "fade & slide" => self.default_transition.clone(),
                _ => "slide".to_owned(),
            };
        }

        if !self.scroll_sound.is_empty() {
            Sound::get(&self.scroll_sound).play();
        }

        self.ensure_logos();
        self.prune_logos();

        let old_cursor = self.last_cursor;
        let cursor = self.list.cursor;
        let logo_at = |i: i32| {
            usize::try_from(i)
                .ok()
                .and_then(|i| self.list.entries.get(i))
                .and_then(|e| e.data.logo.clone())
        };

        let mut old_cursor_has_storyboard = false;
        if let Some(logo) = logo_at(old_cursor) {
            if select_storyboard(&logo, "deactivate") {
                start_storyboard(&logo);
                old_cursor_has_storyboard = true;
            } else {
                deselect_storyboard(&logo);
            }
        }

        let mut cursor_has_storyboard = false;
        if let Some(logo) = logo_at(cursor) {
            if select_storyboard(&logo, "activate") {
                start_storyboard(&logo);
                cursor_has_storyboard = true;
            } else {
                deselect_storyboard(&logo);
            }
        }

        for k in 0..self.live.len() {
            let i = self.live[k] as i32;
            if (cursor_has_storyboard && i == cursor)
                || (old_cursor_has_storyboard && i == old_cursor)
            {
                continue;
            }

            if let Some(logo) = logo_at(i)
                && select_storyboard(&logo, "scroll")
            {
                start_storyboard(&logo);
            }
        }

        // Batocera: the instant power saver does not move the carousel
        let move_carousel = settings::get_bool("MoveCarousel")
            && settings::get_string("PowerSaverMode") != "instant";

        // "fade", "fade & slide" and "slide" move the same way; "instant"
        // jumps when the carousel does not move
        let duration = if transition_style != "fade"
            && transition_style != "fade & slide"
            && transition_style != "slide"
            && !move_carousel
        {
            1
        } else {
            self.transition_speed as i32
        };
        let cam_offset = self.cam_offset.clone();
        let anim = LambdaAnimation::new(
            move |t| {
                let mut f = math::lerp(start_pos, end_pos, ease_out_quint(t));
                if f < 0.0 {
                    f += pos_max;
                }
                if f >= pos_max {
                    f -= pos_max;
                }

                cam_offset.set(if move_carousel { f } else { end_pos });
            },
            duration,
        );

        if let Some(cb) = &self.cursor_changed_callback {
            cb(state);
        }

        self.last_cursor = self.list.cursor;
        self.last_cursor_state = state;

        self.base.set_animation(Box::new(anim), 0, None, false, 0);
    }
}

impl<T: 'static> GuiComponent for CarouselComponent<T> {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // Batocera's `l2` / `r2`, `pageup` / `pagedown`
        const L2: &str = "lefttrigger";
        const R2: &str = "righttrigger";
        const PAGE_UP: &str = "leftshoulder";
        const PAGE_DOWN: &str = "rightshoulder";

        if input.value != 0 {
            let (prev, next) = if self.is_vertical() {
                ("up", "down")
            } else {
                ("left", "right")
            };
            if config.is_mapped_like(prev, input) || config.is_mapped_like(L2, input) {
                self.list_input(-1);
                return true;
            }
            if config.is_mapped_like(next, input) || config.is_mapped_like(R2, input) {
                self.list_input(1);
                return true;
            }
            if config.is_mapped_to(PAGE_DOWN, input) {
                let cursor = self.move_cursor_fast(true);
                self.list_input(cursor - self.list.cursor);
                return true;
            }
            if config.is_mapped_to(PAGE_UP, input) {
                let cursor = self.move_cursor_fast(false);
                self.list_input(cursor - self.list.cursor);
                return true;
            }
        } else if ["left", "right", "up", "down", PAGE_DOWN, PAGE_UP, L2, R2]
            .iter()
            .any(|name| config.is_mapped_like(name, input))
        {
            self.list_input(0);
        }

        // GuiComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }
        false
    }

    fn update(&mut self, delta_time: i32) {
        for k in 0..self.live.len() {
            let logo = self
                .list
                .entries
                .get(self.live[k])
                .and_then(|e| e.data.logo.clone());
            if let Some(logo) = logo {
                logo.borrow_mut().update(delta_time);
            }
        }

        self.list_update(delta_time);

        // GuiComponent::update
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        if self.list.size() == 0 || !self.is_visible() {
            return; // nothing to render
        }

        let trans = *parent_trans * self.get_transform();

        let (pos, size) = Self::screen_rect(&trans, self.base.size());
        let (sw, sh) = (renderer::get_screen_width(), renderer::get_screen_height());
        if size.x <= 0
            || size.y <= 0
            || pos.x + size.x <= 0
            || pos.y + size.y <= 0
            || pos.x >= sw
            || pos.y >= sh
        {
            return;
        }

        renderer::push_clip_rect(pos, size);
        self.render_carousel(&trans);
        renderer::pop_clip_rect();

        if !self.was_rendered && self.showing {
            self.was_rendered = true;
            self.on_show();
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        if self.is_vertical() {
            vec![("up/down".to_owned(), tr("CHOOSE").to_owned())]
        } else {
            vec![("left/right".to_owned(), tr("CHOOSE").to_owned())]
        }
    }

    fn on_show(&mut self) {
        // GuiComponent::onShow
        self.showing = true;
        for c in &self.base.children {
            c.borrow_mut().on_show();
        }

        if !self.was_rendered {
            // If it's not rendered yet, every logo is null. Do defer storyboarding to the 1st render()
            return;
        }

        let logos: Vec<(usize, ComponentRef)> = self
            .live
            .iter()
            .filter_map(|&i| {
                self.list
                    .entries
                    .get(i)
                    .and_then(|e| e.data.logo.clone())
                    .map(|l| (i, l))
            })
            .collect();

        for (_, logo) in &logos {
            set_showing(logo, true);
        }

        let cursor = self.list.cursor;
        let mut cursor_storyboard_set = false;
        if let Some((_, logo)) = logos.iter().find(|(i, _)| *i as i32 == cursor) {
            if select_storyboard(logo, "activate") || select_storyboard(logo, "") {
                start_storyboard(logo);
                cursor_storyboard_set = true;
            } else {
                deselect_storyboard(logo);
            }
        }

        for (i, logo) in &logos {
            if cursor_storyboard_set && *i as i32 == cursor {
                continue;
            }

            if select_storyboard(logo, "scroll") || select_storyboard(logo, "") {
                start_storyboard(logo);
            }
        }
    }

    fn on_hide(&mut self) {
        // GuiComponent::onHide
        self.showing = false;
        for c in &self.base.children {
            c.borrow_mut().on_hide();
        }

        for &i in &self.live {
            if let Some(logo) = self.list.entries.get(i).and_then(|e| e.data.logo.as_ref()) {
                set_showing(logo, false);
            }
        }
    }

    /// `applyTheme`: the items' components are made again with the theme.
    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        self.theme = Some(theme.clone());
        self.theme_view_name = view.to_owned();

        // the components of the previous theme
        for e in &mut self.list.entries {
            e.data.logo = None;
        }
        self.live.clear();
        self.was_rendered = false;

        apply_theme_base(self, theme, view, element, properties);

        if let Some(elem) = theme.get_element(view, element, THEME_CLASS) {
            self.get_carousel_from_theme(elem);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::keycodes::{
        SDLK_DOWN, SDLK_LEFT, SDLK_PAGEDOWN, SDLK_RIGHT, SDLK_UP,
    };
    use crate::core::components::test_util;
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    type Carousel = CarouselComponent<i32>;

    fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        for (name, id) in [
            ("up", SDLK_UP),
            ("down", SDLK_DOWN),
            ("left", SDLK_LEFT),
            ("right", SDLK_RIGHT),
            ("rightshoulder", SDLK_PAGEDOWN),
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

    /// A `batocera` theme with a `gamecarousel` element of `props`.
    fn theme(props: &str) -> Rc<ThemeData> {
        crate::core::components::register_theme_extras();
        test_util::theme_batocera(&format!(
            "<view name=\"gamecarousel\"><gamecarousel name=\"gamecarousel\">{props}\
             </gamecarousel></view>"
        ))
    }

    fn carousel(n: i32, xml: &str) -> Carousel {
        let mut c = Carousel::new();
        for i in 0..n {
            c.add(&format!("game {i}"), i);
        }
        c.apply_theme(
            &theme(xml),
            "gamecarousel",
            "gamecarousel",
            theme_flags::ALL,
        );
        c
    }

    const VERTICAL: &str = "<type>vertical</type><size>1 1</size><logoSize>0.5 0.2</logoSize>\
        <maxLogoCount>3</maxLogoCount><gradientType>horizontal</gradientType>";

    const HORIZONTAL: &str = "<type>horizontal</type><imageSource>text</imageSource>";

    #[test]
    fn theme_properties() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let c = carousel(3, VERTICAL);
        assert_eq!(c.carousel_type(), CarouselType::Vertical);
        assert!(!c.is_horizontal_carousel());
        assert_eq!(c.logo_size, Vec2::new(640.0, 144.0));
        assert_eq!(c.max_logo_count, 3);
        // Batocera bug fixed: "horizontal" is a horizontal gradient
        assert!(c.color_gradient_horizontal);
        assert_eq!(c.image_source(), CarouselImageSource::Thumbnail);

        let c = carousel(3, HORIZONTAL);
        assert!(c.is_horizontal_carousel());
        assert_eq!(c.image_source(), CarouselImageSource::Text);
        assert_eq!(CarouselImageSource::parse("boxart").media_name(), "boxart");
        assert_eq!(CarouselImageSource::parse("x").media_name(), "thumbnail");
    }

    #[test]
    fn input_follows_the_orientation() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        settings::set_string("TransitionStyle", "slide");
        let config = keyboard();
        let mut c = carousel(20, VERTICAL);
        assert!(c.input(&config, key(SDLK_DOWN, 1)));
        assert!(!c.input(&config, key(SDLK_DOWN, 0)));
        assert_eq!(c.cursor(), 1);
        assert!(!c.input(&config, key(SDLK_RIGHT, 1)));
        assert!(c.input(&config, key(SDLK_UP, 1)));
        c.input(&config, key(SDLK_UP, 0));
        // wraps
        assert!(c.input(&config, key(SDLK_UP, 1)));
        c.input(&config, key(SDLK_UP, 0));
        assert_eq!(c.cursor(), 19);
        // page down: ten further, wrapping
        assert!(c.input(&config, key(SDLK_PAGEDOWN, 1)));
        c.input(&config, key(SDLK_PAGEDOWN, 0));
        assert_eq!(c.cursor(), 9);
        assert_eq!(c.get_help_prompts()[0].0, "up/down");

        let mut c = carousel(5, HORIZONTAL);
        assert!(c.input(&config, key(SDLK_RIGHT, 1)));
        c.input(&config, key(SDLK_RIGHT, 0));
        assert_eq!(c.cursor(), 1);
        assert!(!c.input(&config, key(SDLK_DOWN, 1)));
        // a short list: no page move
        assert!(c.input(&config, key(SDLK_PAGEDOWN, 1)));
        c.input(&config, key(SDLK_PAGEDOWN, 0));
        assert_eq!(c.cursor(), 1);
        assert_eq!(c.get_help_prompts()[0].0, "left/right");
    }

    #[test]
    fn camera_slides_to_the_cursor_the_short_way() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        settings::set_string("TransitionStyle", "slide");
        settings::set_bool("MoveCarousel", true);
        settings::set_string("PowerSaverMode", "disabled");
        let changes = Rc::new(Cell::new(0));
        let mut c = carousel(10, VERTICAL);
        let ch = changes.clone();
        c.set_cursor_changed_callback(Some(Rc::new(move |_| ch.set(ch.get() + 1))));
        c.set_cursor_index(9);
        assert_eq!(changes.get(), 1);
        // halfway through: from 0 to -1 (the short way), wrapped
        c.update(250);
        let mid = c.cam_offset();
        assert!(mid > 9.0 && mid < 10.0, "{mid}");
        c.update(250);
        c.update(10);
        assert_eq!(c.cam_offset(), 9.0);
        // the same cursor again: no new move, no callback
        c.set_cursor_index(9);
        assert_eq!(changes.get(), 1);
    }

    #[test]
    fn items_are_made_lazily_and_dropped_far_away() {
        let _lock = crate::core::test_lock::lock();
        let rec = test_util::Recorder::install(1280, 720);
        settings::set_string("TransitionStyle", "instant");
        settings::set_bool("MoveCarousel", false);
        let labels = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let mut c = carousel(100, HORIZONTAL);
        let l = labels.clone();
        c.set_logo_binder(Some(Rc::new(
            move |_: &i32, label: &str, _: &ComponentRef| l.borrow_mut().push(label.to_owned()),
        )));
        assert_eq!(c.live_logo_count(), 0);
        c.on_show();
        c.render(&Transform::IDENTITY);
        // the three shown and a buffer of two on each side
        assert_eq!(c.live_logo_count(), 7);
        assert!(labels.borrow().contains(&"game 0".to_owned()));
        assert!(labels.borrow().contains(&"game 98".to_owned()));
        assert!(!rec.frame().is_empty());

        // far away: the old ones are dropped
        c.set_cursor_index(50);
        assert!(c.get_logo(0).is_none());
        assert!(c.get_logo(50).is_some());
        assert!(c.live_logo_count() <= (2 * KEEP_RADIUS + 1) as usize);

        // removing an entry keeps the components on their entries
        assert!(c.remove_object(&10));
        assert!(c.get_logo(49).is_some());
        c.clear();
        assert_eq!(c.live_logo_count(), 0);
    }

    #[test]
    fn item_template_instances_are_bound_with_their_label() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        settings::set_string("TransitionStyle", "instant");
        let _rec = test_util::Recorder::install(1280, 720);
        let xml = "<type>horizontal</type>\
            <itemTemplate><text name=\"label\"><text>{grid:label}</text></text>\
            <image name=\"fav\"><visible>{game:favorite}</visible></image></itemTemplate>";
        let mut c = Carousel::new();
        c.add("\u{F006} game 0  ", 0);
        c.add("game 1  ", 1);
        c.apply_theme(
            &theme(xml),
            "gamecarousel",
            "gamecarousel",
            theme_flags::ALL,
        );
        let labels = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let l = labels.clone();
        c.set_logo_binder(Some(Rc::new(
            move |_: &i32, label: &str, _: &ComponentRef| l.borrow_mut().push(label.to_owned()),
        )));
        c.render(&Transform::IDENTITY);
        // the template shows the favorite: no mark in its label
        assert!(labels.borrow().contains(&"game 0  ".to_owned()));
        assert!(labels.borrow().contains(&"game 1  ".to_owned()));
        let logo = c.get_logo(0).unwrap();
        assert_eq!(themed_children(&logo).len(), 2);
    }
}
