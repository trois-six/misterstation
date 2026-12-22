//! Port of `es-app/src/views/SystemView.{h,cpp}`: the system carousel.
//!
//! `SystemView` derives from `IList<SystemViewData, SystemData*>` in ES; here
//! it embeds an [`IList`] and implements [`IListComponent`] (see
//! `core::components::i_list`).
//!
//! The values ES's animations write (`mCamOffset`, `mExtrasCamOffset`,
//! `mExtrasFadeOpacity`, `mSystemInfo`'s opacity) are shared `Rc<Cell<_>>` /
//! `Rc<RefCell<_>>` captured by the animation closures. The finished
//! callback of the system info fade-out reads the selected system: it
//! records the game count in a shared cell and the text is set right after
//! the animations advanced in `update`, which is where ES's callback runs.
//!
//! # Batocera
//!
//! ES's rendering is kept; Batocera's behavior is added (see
//! `docs/porting/batocera-views.md`):
//! * transitions: `TransitionStyle` `auto` is the theme's system view
//!   transition (`extraTransition`, the carousel's `defaultTransition`),
//!   else `slide`; `fade & slide` plays ES's fade
//!   ([`system_view_transition_style`]);
//! * navigation (N5): L2 / R2 move by one system, up / down (left / right
//!   on a vertical carousel, with `QuickSystemSelect`) and L1 / R1 jump to
//!   the next manufacturer or hardware group (by ten without system
//!   metadata), B opens a side bar listing the groups;
//! * Y (F7): a quick search of every game (the "all games" collection),
//!   a random system when that collection is off or on a long press;
//! * the focused system's media folders are listed in the background;
//! * with a `batocera` theme or on a Batocera installation
//!   ([`SystemView::batocera`]): the extras move and fade as Batocera's
//!   (`extraTransition`, `extraTransitionSpeed`,
//!   `extraTransitionDirection`; `fade` and `fade & slide` cross-fade the
//!   extras of the old and new systems, only those whose path or text
//!   differ; `extra="static"` extras don't move), the carousel moves with
//!   Batocera's curve and speed, `staticBackground*` images and videos are
//!   drawn behind the carousel for every system, and `{random:...}` image
//!   extras show random game media of their system;
//! * a `batocera` theme's `system` view shows the systems in a text list or
//!   an image grid instead of the carousel when it has a `textlist` or an
//!   `imagegrid` element (see `control`).
//!
//! # Assets loaded visible first
//!
//! Not in ES (owner's decision of 2026-12-14, see
//! `docs/research/startup-large-library.md`): ES loads every system's
//! carousel logo and image extras when the view is built, before its first
//! frame. Here their files are read later (`ImageComponent::set_deferred`):
//! what a frame draws is loaded first, at once, as ES loads it (the
//! first frame is ES's); after the first frame the others load on ES's
//! texture loader thread, nearest to the selected system first, and a
//! cursor move puts the target's at the front of its queue
//! ([`SystemView::advance_assets`]). While the carousel moves, an asset
//! not loaded yet is not drawn (it shows once the loader has it); at rest
//! it is loaded before it is drawn. Once loaded, every image is the one
//! ES makes. The loading ends with the last asset: nothing runs after it.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use crate::app::file_data::netplay;
use crate::app::guis::gui_settings::{self, GuiSettings};
use crate::app::system_data::{self, SystemData, SystemDataRef};
use crate::app::system_random_playlist::{self, MediaType, SystemRandomPlaylist};
use crate::app::views::gamelist::game_binding::SystemBindingSource;
use crate::app::views::ui_mode_controller;
use crate::app::views::view_controller;
use crate::core::animations::{Animation, LambdaAnimation};
use crate::core::audio_manager;
use crate::core::backend::keycodes::{SDLK_F1, SDLK_r};
use crate::core::backend::keymod;
use crate::core::components::i_list::{
    CursorState, Entry, IList, IListComponent, LIST_SCROLL_STYLE_SLOW, ListLoopType,
};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::components::theme_ext::{self, BoundComponents};
use crate::core::components::video_component::{M3uVideoPlaylist, VideoComponent, VideoPlaylist};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, animate_flags,
};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig};
use crate::core::locale::{self, tr};
use crate::core::math::{self, Transform, Vec2, Vec2i, Vec3};
use crate::core::multi_state_input::{HOLD_TIME, MultiStateInput};
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, Font, font_size_large, font_size_medium, font_size_small,
};
use crate::core::resources::resource_manager;
use crate::core::sound::Sound;
use crate::core::theme_data::{self, ExtraMode, ThemeData, ThemeElement, theme_flags};
use crate::core::utils::file_system_util;
use crate::core::utils::string_util;
use crate::core::{input_manager, power_saver, scripting, settings, text_to_speech, window};

mod control;
mod mouse;

/// The transparent pixels around a logo drawn into its sprite source.
const SPRITE_PAD: f32 = 4.0;

/// MiSTer's menu core (not in ES): carousel logo `index`, drawn at
/// `logo_trans` with its scale set, as a sprite candidate (see
/// `renderer::sprites`) when it is only moved and scaled (no rotation, a
/// carousel transform that only moves): where its source lies on the
/// screen, and the transform drawing it into its source, at scale 1, its
/// corner [`SPRITE_PAD`] pixels in. Its key is its entry (its content is
/// compared too).
fn logo_sprite(
    comp: &mut dyn GuiComponent,
    logo_trans: &Transform,
    index: usize,
    opacity: u8,
) -> Option<(renderer::SpriteSpec, Transform)> {
    // (the matrix's entries as set: exact values, not computed ones)
    #[allow(clippy::float_cmp)]
    let moves_only = |t: &Transform, scale: f32| {
        let m = &t.m;
        m[1] == 0.0 && m[4] == 0.0 && m[0] == scale && m[5] == scale && m[10] == 1.0
    };
    if !moves_only(logo_trans, 1.0) {
        return None;
    }
    let scale = comp.get_scale();
    let frame = comp.get_transform();
    if scale.is_nan() || scale <= 0.0 || !moves_only(&frame, scale) {
        return None;
    }
    comp.set_scale(1.0);
    let at_one = comp.get_transform().translation();
    comp.set_scale(scale);
    let size = comp.get_size();
    let corner = logo_trans.translation() + frame.translation();
    #[allow(clippy::cast_possible_truncation)] // (a logo's size)
    let padded = |v: f32| (v.max(0.0).ceil() + 2.0 * SPRITE_PAD) as i32;
    let spec = renderer::SpriteSpec {
        key: index as u64 + 1,
        x: corner.x - scale * SPRITE_PAD,
        y: corner.y - scale * SPRITE_PAD,
        scale,
        opacity,
        width: padded(size.x),
        height: padded(size.y),
    };
    let source =
        Transform::from_translation(Vec3::new(SPRITE_PAD - at_one.x, SPRITE_PAD - at_one.y, 0.0));
    Some((spec, source))
}

/// Batocera's system view transition: `TransitionStyle`, where `auto` (or
/// an empty value) is `theme_transition` (the theme's system view
/// transition) when it is one of `instant`, `fade`, `slide`,
/// `fade & slide`, else `slide`. ES's system view has no
/// `fade & slide`: it plays the fade.
pub fn system_view_transition_style(theme_transition: &str) -> String {
    let mut transition_style = batocera_transition_style(theme_transition);
    if transition_style == "fade & slide" {
        transition_style = "fade".to_owned();
    }
    transition_style
}

/// [`system_view_transition_style`] as Batocera's system view plays it
/// (`fade & slide` kept).
fn batocera_transition_style(theme_transition: &str) -> String {
    let transition_style = settings::get_string("TransitionStyle");
    if transition_style.is_empty() || transition_style == "auto" {
        return match theme_transition {
            "instant" | "fade" | "slide" | "fade & slide" => theme_transition.to_owned(),
            _ => "slide".to_owned(),
        };
    }
    transition_style
}

/// `_moveCursorInRange`: `value` moved by `count` in a ring of `size`
/// (Batocera bug fixed: a move of ten or more is wrapped only forward, a
/// backward one could leave the range on short lists; neither moves now).
fn move_cursor_in_range(value: &mut i32, count: i32, size: i32) {
    if count.abs() >= size {
        return;
    }

    *value = (*value + count).rem_euclid(size);
}

/// The system view's navigation groups (N5), from `SortSystems`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SystemGroup {
    Letter,
    Manufacturer,
    Hardware,
    Decade,
}

impl SystemGroup {
    /// The grouping of the side bar for the current `SortSystems`, when
    /// the systems have metadata.
    fn for_navigation_bar() -> Option<Self> {
        if !system_data::is_manufacturer_supported() {
            return None;
        }
        match settings::get_string("SortSystems").as_str() {
            "alpha" => Some(Self::Letter),
            "manufacturer" | "subgroup" => Some(Self::Manufacturer),
            "hardware" | "hardware-year" => Some(Self::Hardware),
            "releaseDate" => Some(Self::Decade),
            _ => None,
        }
    }

    /// The grouping of the fast moves for the current `SortSystems`.
    fn for_fast_moves() -> Option<Self> {
        if !system_data::is_manufacturer_supported() {
            return None;
        }
        match settings::get_string("SortSystems").as_str() {
            "manufacturer" => Some(Self::Manufacturer),
            "hardware" | "hardware-year" => Some(Self::Hardware),
            _ => None,
        }
    }

    /// The side bar's title.
    fn title(self) -> &'static str {
        match self {
            Self::Letter => tr("GO TO LETTER"),
            Self::Manufacturer => tr("GO TO MANUFACTURER"),
            Self::Hardware => tr("GO TO HARDWARE"),
            Self::Decade => tr("GO TO DECADE"),
        }
    }

    /// The group of `system`.
    fn key(self, system: &SystemData) -> String {
        match self {
            Self::Letter => {
                if system.is_collection() {
                    return "COLLECTIONS".to_owned();
                }
                system
                    .get_full_name()
                    .chars()
                    .next()
                    .map(|c| string_util::to_upper(c.encode_utf8(&mut [0; 4])))
                    .unwrap_or_default()
            }
            Self::Manufacturer => system.get_system_metadata_or_default().manufacturer,
            Self::Hardware => system.get_system_metadata_or_default().hardware_type,
            Self::Decade => {
                let year = system.get_system_metadata_or_default().release_year;
                if year == 0 {
                    "Unknown".to_owned()
                } else {
                    format!("{}'s", (year / 10) * 10)
                }
            }
        }
    }
}

// buffer values for scrolling velocity (left, stopped, right)
const LOGO_BUFFERS_LEFT: [i32; 3] = [-5, -2, -1];
const LOGO_BUFFERS_RIGHT: [i32; 3] = [1, 2, 5];

/// `enum CarouselType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarouselType {
    Horizontal = 0,
    Vertical = 1,
    VerticalWheel = 2,
    HorizontalWheel = 3,
}

/// `struct SystemViewData`.
pub struct SystemViewData {
    /// The carousel's logo (`None` when a text list or a grid shows the
    /// systems, see `control`).
    pub logo: Option<ComponentRef>,
    pub background_extras: Vec<ComponentRef>,
    /// Batocera themes (V12): the extras bound to the system, re-bound
    /// when it is selected (empty otherwise: nothing to do).
    pub bound_extras: BoundComponents,
    /// Batocera themes: the extras are shown (`onShow`, their storyboards
    /// start) while the system is selected and hidden otherwise
    /// (`activateExtras`); ES never shows or hides them.
    pub activate_extras: bool,
    /// Batocera's system view ([`SystemView::batocera`]): what its
    /// transitions need to know of each extra, in the order of
    /// `background_extras` (empty otherwise).
    pub extra_info: Vec<ExtraInfo>,
    /// Batocera: `{random:...}` image extras whose playlist is set when
    /// the system's extras first show.
    pub random_images_pending: bool,
    /// Not in ES: the logo and image extras whose files are still to load
    /// (see "Assets loaded visible first").
    pub deferred: Vec<ComponentRef>,
}

/// The kind of an extra, as Batocera's `renderExtras` tells them apart
/// (`isKindOf`): images and videos compare their paths, texts their text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtraKind {
    Image,
    Video,
    Text,
    Other,
}

/// What Batocera's system view knows of an extra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtraInfo {
    pub kind: ExtraKind,
    /// `extra="static"` (`isStaticExtra`): drawn in place while its
    /// system's extras slide.
    pub is_static: bool,
    /// Named `background`, `bg-*` or `bg_*`: an old system's background
    /// stays opaque under the new one while they cross-fade.
    pub background: bool,
    /// A `{random...}` image extra: the media it shows.
    pub random: Option<MediaType>,
}

impl ExtraInfo {
    /// The extra `comp` made from the system view's element `name`.
    fn of(theme: &ThemeData, name: &str, comp: &ComponentRef) -> Self {
        let elem = theme.get_element("system", name, "");
        let element_type = elem.map_or("", |e| e.r#type);
        let c = comp.borrow();
        let any = c.as_any();
        let kind = if any.is::<ImageComponent>() || element_type == "webimage" {
            ExtraKind::Image
        } else if any.is::<VideoComponent>() {
            ExtraKind::Video
        } else if any.is::<TextComponent>()
            || matches!(element_type, "datetime" | "clock" | "batteryText")
        {
            // (Batocera's date, clock and battery texts are texts)
            ExtraKind::Text
        } else {
            ExtraKind::Other
        };
        let random = (kind == ExtraKind::Image)
            .then(|| elem.filter(|e| e.has("path")).map(|e| e.get_string("path")))
            .flatten()
            .filter(|path| path.starts_with("{random"))
            .map(MediaType::of_image_path);
        ExtraInfo {
            kind,
            is_static: elem.is_some_and(|e| e.extra_mode() == ExtraMode::Static),
            background: name == "background" || name.starts_with("bg-") || name.starts_with("bg_"),
            random,
        }
    }
}

/// `struct SystemViewCarousel`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemViewCarousel {
    pub r#type: CarouselType,
    pub pos: Vec2,
    pub size: Vec2,
    pub origin: Vec2,
    pub logo_scale: f32,
    pub logo_rotation: f32,
    pub logo_rotation_origin: Vec2,
    pub logo_alignment: Alignment,
    pub color: u32,
    pub color_end: u32,
    pub color_gradient_horizontal: bool,
    /// number of logos shown on the carousel
    pub max_logo_count: i32,
    pub logo_size: Vec2,
    pub z_index: f32,
    /// Batocera's `mLogoPos`: the logos' offset in the carousel (pixels),
    /// each coordinate used when not negative; (-1, -1) by default.
    pub logo_pos: Vec2,
}

impl Default for SystemViewCarousel {
    /// ES leaves the struct uninitialized until `getDefaultElements`.
    fn default() -> Self {
        Self {
            r#type: CarouselType::Horizontal,
            pos: Vec2::ZERO,
            size: Vec2::ZERO,
            origin: Vec2::ZERO,
            logo_scale: 0.0,
            logo_rotation: 0.0,
            logo_rotation_origin: Vec2::ZERO,
            logo_alignment: Alignment::Center,
            color: 0,
            color_end: 0,
            color_gradient_horizontal: false,
            max_logo_count: 0,
            logo_size: Vec2::ZERO,
            z_index: 0.0,
            logo_pos: Vec2::new(-1.0, -1.0),
        }
    }
}

/// `class SystemView : public IList<SystemViewData, SystemData*>`.
pub struct SystemView {
    base: GuiComponentBase,
    list: IList<SystemViewData, SystemDataRef>,

    carousel: SystemViewCarousel,
    /// The text list or the grid shown instead of the carousel.
    control: Option<Box<control::SystemControl>>,
    system_info: Rc<RefCell<TextComponent>>,
    scroll_sound: String,

    // unit is list index
    cam_offset: Rc<Cell<f32>>,
    extras_cam_offset: Rc<Cell<f32>>,
    extras_fade_opacity: Rc<Cell<f32>>,

    view_needs_reload: bool,
    showing: bool,

    /// Set by the finished callback of the system info fade-out (the game
    /// count it captured); served right after the animations advanced.
    info_text_pending: Rc<Cell<Option<u32>>>,

    /// Batocera's `mExtraTransitionType`: the theme's system view
    /// transition (empty for a RetroPie theme).
    extra_transition: String,
    /// Batocera's `mYButton`: quick search, random system on a long press.
    y_button: MultiStateInput,

    /// Batocera's system view: a `batocera` theme, or a Batocera
    /// installation (owner's rule); RetroPie themes elsewhere are ES's.
    batocera: bool,
    /// Batocera's `mExtraTransitionSpeed` (ms).
    extra_transition_speed: f32,
    /// Batocera's `mExtraTransitionHorizontal`.
    extra_transition_horizontal: bool,
    /// The carousel's `transitionSpeed` (Batocera's `CarouselComponent`).
    carousel_transition_speed: f32,
    /// Batocera's `mExtrasFadeMove` (`fade & slide`).
    extras_fade_move: Rc<Cell<f32>>,
    /// Batocera's `mExtrasFadeOldCursor`: the system whose extras fade
    /// out, -1 for none.
    extras_fade_old_cursor: Rc<Cell<i32>>,
    /// Batocera's `mLastCursor`.
    last_cursor: i32,
    /// The system whose extras stay shown until the transition ends (the
    /// old one, still drawn while it slides or fades out), -1 for none.
    extras_kept: i32,
    /// Not in Batocera (MiSTer's menu core, ABI 1.7): the pictures of the
    /// next steps were named to the core ([`Self::name_next_pictures`]).
    pictures_named: bool,
    /// Set by the transition's finished callback: the extras of the
    /// systems not selected are hidden at the next update.
    extras_transition_done: Rc<Cell<bool>>,
    /// Batocera's `mStaticBackgrounds`: the `staticBackground*` images and
    /// videos, drawn behind the carousel for every system.
    static_backgrounds: Vec<ComponentRef>,
    /// Not in ES (see "Assets loaded visible first"): the deferred assets
    /// load in the background (from the first frame on).
    assets_started: bool,
    /// The entries with deferred assets still to load.
    assets_pending: Vec<usize>,
    /// Scratch flags of the cross-fade (kept between frames: no
    /// allocation per frame).
    fade_flags: Vec<bool>,
    /// Batocera (I8): a mouse press on the carousel.
    carousel_press: mouse::CarouselPress,
    /// MiSTer's menu core (not in ES): the move playing in animation slot
    /// 0 slides the extras (its style is `slide`): their lowest ones are
    /// a camera group (`extras_page`).
    extras_slide: bool,
}

impl SystemView {
    /// `SystemView(window)`.
    ///
    /// ES leaves `mShowing` uninitialized until the first `onShow` /
    /// `onHide`; it starts `false` here.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut s = Self {
            base: GuiComponentBase::new(),
            list: IList::new(&LIST_SCROLL_STYLE_SLOW, ListLoopType::AlwaysLoop),
            carousel: SystemViewCarousel::default(),
            control: None,
            system_info: gui_component::make(TextComponent::with_text(
                tr("SYSTEM INFO"),
                Font::get(font_size_small() as i32, Font::get_default_path()),
                0x33333300,
                Alignment::Center,
            )),
            scroll_sound: String::new(),
            cam_offset: Rc::new(Cell::new(0.0)),
            extras_cam_offset: Rc::new(Cell::new(0.0)),
            extras_fade_opacity: Rc::new(Cell::new(0.0)),
            view_needs_reload: true,
            showing: false,
            info_text_pending: Rc::new(Cell::new(None)),
            extra_transition: String::new(),
            y_button: MultiStateInput::new("y"),
            batocera: false,
            extra_transition_speed: 500.0,
            extra_transition_horizontal: true,
            carousel_transition_speed: 500.0,
            extras_fade_move: Rc::new(Cell::new(0.0)),
            extras_fade_old_cursor: Rc::new(Cell::new(-1)),
            extras_slide: false,
            last_cursor: 0,
            extras_kept: -1,
            pictures_named: false,
            extras_transition_done: Rc::new(Cell::new(false)),
            static_backgrounds: Vec::new(),
            fade_flags: Vec::new(),
            carousel_press: mouse::CarouselPress::default(),
            assets_started: false,
            assets_pending: Vec::new(),
        };

        s.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        s.populate();
        s
    }

    fn populate(&mut self) {
        self.list.entries.clear();
        self.extras_kept = -1;
        self.assets_started = false;
        self.assets_pending.clear();

        for it in system_data::system_vector() {
            let theme = it.get_theme();

            if self.view_needs_reload {
                self.get_view_elements(&theme);
            }

            if it.is_visible() {
                let logo = self.control.is_none().then(|| self.make_logo(&it, &theme));

                // make background extras (ES's view: their images loaded
                // when drawn or in the background; Batocera's lays them out
                // before they draw, and its themes load them when drawn)
                let defer_extras = !self.batocera;
                let mut named_extras =
                    ThemeData::make_extras_prepared(&it.get_theme(), "system", &mut |c| {
                        if defer_extras
                            && let Some(image) = c.as_any_mut().downcast_mut::<ImageComponent>()
                        {
                            image.set_deferred();
                        }
                    });

                // sort the extras by z-index
                named_extras.sort_by(|(_, a), (_, b)| {
                    let (az, bz) = (a.borrow().get_z_index(), b.borrow().get_z_index());
                    az.partial_cmp(&bz).unwrap_or(Ordering::Equal)
                });
                let extra_info: Vec<ExtraInfo> = if self.batocera {
                    named_extras
                        .iter()
                        .map(|(name, comp)| ExtraInfo::of(&theme, name, comp))
                        .collect()
                } else {
                    Vec::new()
                };
                let random_images_pending = extra_info.iter().any(|i| i.random.is_some());
                let background_extras: Vec<ComponentRef> =
                    named_extras.into_iter().map(|(_, comp)| comp).collect();

                let batocera = it.get_theme().is_batocera();
                if batocera {
                    set_video_playlists(&background_extras, &it);
                }
                let bound_extras = if batocera {
                    BoundComponents::collect(&background_extras)
                } else {
                    BoundComponents::default()
                };
                let deferred = logo
                    .iter()
                    .chain(&background_extras)
                    .filter(|c| {
                        c.borrow()
                            .as_any()
                            .downcast_ref::<ImageComponent>()
                            .is_some_and(ImageComponent::is_deferred)
                    })
                    .cloned()
                    .collect();
                let e = Entry {
                    name: it.get_name().to_owned(),
                    object: it.clone(),
                    data: SystemViewData {
                        logo,
                        background_extras,
                        bound_extras,
                        activate_extras: batocera,
                        extra_info,
                        random_images_pending,
                        deferred,
                    },
                };
                IListComponent::add(self, e);
            }
        }
        if let Some(control) = &self.control {
            for e in &self.list.entries {
                control.add(&e.object);
            }
        }
        if self.list.entries.is_empty() {
            // Something is wrong, there is not a single system to show, check if UI mode is not full
            if !ui_mode_controller::is_ui_mode_full() {
                settings::set_string("UIMode", "Full");
                window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                    "The selected UI mode has nothing to show,\n returning to UI mode: FULL",
                ))));
            }
        }
    }

    /// The carousel's logo of the system `it`, themed by `theme`.
    fn make_logo(&self, it: &SystemDataRef, theme: &Rc<ThemeData>) -> ComponentRef {
        let mut logo: Option<ComponentRef> = None;

        // Degauss: the user's picture of the system (`logos`
        // folder), with or without a logo in the theme
        let user_logo = crate::app::user_logos::find(it.get_name());

        // make logo
        if let Some(user_logo) = &user_logo {
            let mut l = ImageComponent::new_ex(false, false);
            // (loaded when drawn or in the background)
            l.set_deferred();
            l.set_max_size_v(self.carousel.logo_size * self.carousel.logo_scale);
            l.set_is_linear(true);
            if theme.get_element("system", "logo", "image").is_some() {
                // the theme's logo properties (color, Batocera's)
                l.apply_theme(
                    theme,
                    "system",
                    "logo",
                    theme_flags::PATH | theme_flags::COLOR,
                );
            }
            l.set_image(user_logo, false);
            l.set_rotate_by_target_size(true);
            logo = Some(gui_component::make(l));
        } else if let Some(logo_elem) = theme.get_element("system", "logo", "image") {
            // ES bug fixed: ES reads `path` unchecked (an exception,
            // so a crash, when the element has none: Batocera's
            // dialect leaves it out when the file is missing); no
            // path is no logo, so the default or the name's text
            let path = if logo_elem.has("path") {
                logo_elem.get_string("path")
            } else {
                ""
            };
            let default_path = if logo_elem.has("default") {
                logo_elem.get_string("default")
            } else {
                ""
            };
            if (!path.is_empty() && resource_manager::file_exists(path))
                || (!default_path.is_empty() && resource_manager::file_exists(default_path))
            {
                let mut l = ImageComponent::new_ex(false, false);
                // (loaded when drawn or in the background)
                l.set_deferred();
                l.set_max_size_v(self.carousel.logo_size * self.carousel.logo_scale);
                // Batocera's carousel logos are linear textures
                // (`CarouselComponent::ensureLogo`); only its
                // rendering filters them
                l.set_is_linear(true);
                l.apply_theme(
                    theme,
                    "system",
                    "logo",
                    theme_flags::PATH | theme_flags::COLOR,
                );
                l.set_rotate_by_target_size(true);
                logo = Some(gui_component::make(l));
            }
        }
        let logo = match logo {
            Some(logo) => logo,
            None => {
                // no logo in theme; use text (Batocera: with a
                // `batocera` theme on a small output, the medium
                // font)
                let font_size = if theme.is_batocera() && theme_data::environment().small_screen {
                    font_size_medium()
                } else {
                    font_size_large()
                };
                let mut text = TextComponent::with_text(
                    it.get_name(),
                    Font::get(font_size as i32, Font::get_default_path()),
                    0x000000FF,
                    Alignment::Center,
                );
                text.set_size_v(self.carousel.logo_size * self.carousel.logo_scale);
                text.apply_theme(
                    &it.get_theme(),
                    "system",
                    "logoText",
                    theme_flags::FONT_PATH
                        | theme_flags::FONT_SIZE
                        | theme_flags::COLOR
                        | theme_flags::FORCE_UPPERCASE
                        | theme_flags::LINE_SPACING
                        | theme_flags::TEXT,
                );

                if self.carousel.r#type == CarouselType::Vertical
                    || self.carousel.r#type == CarouselType::VerticalWheel
                {
                    text.set_horizontal_alignment(self.carousel.logo_alignment);
                    text.set_vertical_alignment(Alignment::Center);
                } else {
                    text.set_horizontal_alignment(Alignment::Center);
                    text.set_vertical_alignment(self.carousel.logo_alignment);
                }
                gui_component::make(text)
            }
        };

        {
            let mut l = logo.borrow_mut();
            if self.carousel.r#type == CarouselType::Vertical
                || self.carousel.r#type == CarouselType::VerticalWheel
            {
                if self.carousel.logo_alignment == Alignment::Left {
                    l.set_origin(0.0, 0.5);
                } else if self.carousel.logo_alignment == Alignment::Right {
                    l.set_origin(1.0, 0.5);
                } else {
                    l.set_origin(0.5, 0.5);
                }
            } else if self.carousel.logo_alignment == Alignment::Top {
                l.set_origin(0.5, 0.0);
            } else if self.carousel.logo_alignment == Alignment::Bottom {
                l.set_origin(0.5, 1.0);
            } else {
                l.set_origin(0.5, 0.5);
            }

            let denormalized = self.carousel.logo_size * l.get_origin();
            l.set_position(denormalized.x, denormalized.y, 0.0);
        }
        logo
    }

    /// Not in ES (see "Assets loaded visible first"): after the first
    /// frame, the deferred assets go to the loader thread, the farthest
    /// from the selected system first so that the nearest come first out
    /// of its queue (it takes the newest requests first).
    fn start_assets(&mut self) {
        self.assets_started = true;
        let n = self.list.entries.len();
        self.assets_pending = (0..n)
            .filter(|&i| !self.list.entries[i].data.deferred.is_empty())
            .collect();
        if self.assets_pending.is_empty() {
            return;
        }
        let cursor = usize::try_from(self.list.cursor).unwrap_or(0);
        let ring = |i: usize| {
            let d = (i + n - cursor) % n;
            d.min(n - d)
        };
        let mut order = self.assets_pending.clone();
        order.sort_by_key(|&i| std::cmp::Reverse(ring(i)));
        for i in order {
            self.advance_entry_assets(i);
        }
    }

    /// One loading step of entry `index`'s deferred assets (see
    /// `ImageComponent::advance_deferred`); the loaded ones leave the list.
    /// True once none is left.
    fn advance_entry_assets(&mut self, index: usize) -> bool {
        let deferred = &mut self.list.entries[index].data.deferred;
        deferred.retain(|c| {
            !c.borrow_mut()
                .as_any_mut()
                .downcast_mut::<ImageComponent>()
                .is_none_or(ImageComponent::advance_deferred)
        });
        deferred.is_empty()
    }

    /// Not in ES: the next loading steps of the deferred assets, at each
    /// update while some are left (the loader thread wakes the main loop
    /// at the end of each load); nothing once all are loaded.
    fn advance_assets(&mut self) {
        if !self.assets_started || self.assets_pending.is_empty() {
            return;
        }
        let mut k = 0;
        while k < self.assets_pending.len() {
            let index = self.assets_pending[k];
            if index >= self.list.entries.len() || self.advance_entry_assets(index) {
                self.assets_pending.swap_remove(k);
            } else {
                k += 1;
            }
        }
        // the pictures of the next steps (MiSTer's menu core) are named
        // from laid out extras: named again once the last is
        if self.assets_pending.is_empty() && self.showing && !self.base.is_animation_playing(0) {
            self.name_next_pictures();
        }
    }

    /// Not in ES (owner's decision of 2026-12-15): after the return from a
    /// game, the logos and image extras `reloadAll` left for later go to
    /// the front of the loader thread's queue, the farthest from the
    /// selected system first, so that the nearest load first (see
    /// `texture_resource::queue_reloads`).
    pub fn hurry_reloads(&self) {
        if let Some(control) = &self.control {
            control.hurry_reloads();
        }
        let n = self.list.entries.len();
        if n == 0 {
            return;
        }
        let cursor = usize::try_from(self.list.cursor).unwrap_or(0) % n;
        for distance in (0..=n / 2).rev() {
            for index in [(cursor + n - distance) % n, (cursor + distance) % n] {
                let data = &self.list.entries[index].data;
                for comp in data.logo.iter().chain(&data.background_extras) {
                    if let Some(texture) = comp
                        .borrow()
                        .as_any()
                        .downcast_ref::<ImageComponent>()
                        .and_then(ImageComponent::get_texture)
                    {
                        texture.hurry_reload();
                    }
                }
                if distance == 0 || 2 * distance == n {
                    break;
                }
            }
        }
    }

    /// Not in ES: the deferred assets the move to the cursor's system will
    /// draw (its extras, the logos around it) go to the front of the
    /// loader thread's queue, the nearest last (first out).
    fn hurry_assets(&mut self) {
        if !self.assets_started || self.assets_pending.is_empty() {
            return;
        }
        let Ok(n) = i32::try_from(self.list.entries.len()) else {
            return;
        };
        let reach = self.carousel.max_logo_count / 2 + LOGO_BUFFERS_RIGHT[1];
        for distance in (0..=reach).rev() {
            for side in [-distance, distance] {
                let index = (self.list.cursor + side).rem_euclid(n) as usize;
                for comp in &self.list.entries[index].data.deferred {
                    if let Some(image) = comp
                        .borrow_mut()
                        .as_any_mut()
                        .downcast_mut::<ImageComponent>()
                    {
                        image.hurry_deferred();
                    }
                }
                if distance == 0 {
                    break;
                }
            }
        }
    }

    /// Not in ES: whether the deferred assets a frame meets wait for the
    /// loader thread instead of loading in the frame: while the carousel
    /// and the extras move (a held direction or a move's animation), so
    /// that a move never waits for a file; at rest, what shows is loaded
    /// first, as ES had loaded it.
    fn assets_wait(&self) -> bool {
        self.assets_started
            && !self.assets_pending.is_empty()
            && (self.base.is_animation_playing(0) || self.is_scrolling())
    }

    /// Whether a carousel logo drawn at `logo_trans` (not rotated) can
    /// show inside the carousel's area, whatever its size once loaded: its
    /// size is at most its maximum size (`setMaxSize`) and its scale at
    /// most 1, so it is drawn within that size placed at its position by
    /// its origin (a pixel more on each side).
    fn logo_may_show(
        &self,
        logo: &dyn GuiComponent,
        logo_trans: &Transform,
        clip: (Vec2, Vec2),
    ) -> bool {
        let max = self.carousel.logo_size * self.carousel.logo_scale;
        let pos = logo.get_position();
        let origin = logo.get_origin();
        let (lo, hi) = (
            Vec2::new(
                pos.x - origin.x * max.x - 1.0,
                pos.y - origin.y * max.y - 1.0,
            ),
            Vec2::new(
                pos.x + (1.0 - origin.x) * max.x + 1.0,
                pos.y + (1.0 - origin.y) * max.y + 1.0,
            ),
        );
        let corners = [
            Vec3::new(lo.x, lo.y, 0.0),
            Vec3::new(hi.x, lo.y, 0.0),
            Vec3::new(lo.x, hi.y, 0.0),
            Vec3::new(hi.x, hi.y, 0.0),
        ];
        let (mut min, mut max) = (Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN));
        for c in corners {
            let p = *logo_trans * c;
            min = Vec2::new(min.x.min(p.x), min.y.min(p.y));
            max = Vec2::new(max.x.max(p.x), max.y.max(p.y));
        }
        let (at, size) = clip;
        max.x > at.x && max.y > at.y && min.x < at.x + size.x && min.y < at.y + size.y
    }

    /// `goToSystem(system, animate)`.
    pub fn go_to_system(&mut self, system: &SystemDataRef, animate: bool) {
        // Batocera: no transition from the previous system's extras
        self.last_cursor = -1;
        self.set_cursor_system(system);

        if !animate {
            self.base.finish_animation(0);
            if let Some(control) = &self.control {
                control.finish_moves();
            }
        }
    }

    /// `IList::setCursor(const UserData&)` (systems compare by pointer).
    fn set_cursor_system(&mut self, system: &SystemDataRef) -> bool {
        match self
            .list
            .entries
            .iter()
            .position(|e| Rc::ptr_eq(&e.object, system))
        {
            Some(i) => {
                self.move_to(i);
                true
            }
            None => false,
        }
    }

    /// `IList::getSelected()`: the system under the cursor.
    pub fn get_selected_system(&self) -> SystemDataRef {
        self.get_selected().clone()
    }

    /// Batocera's `updateExtraTextBinding`: the selected system's bound
    /// extras resolve their `{system:...}` bindings; with `stale_only`,
    /// only when a global value they may show changed (upstream 44d7861a,
    /// `BoundComponents::is_stale`).
    fn update_extra_bindings(&self, stale_only: bool) {
        let Some(entry) = self.list.entries.get(self.list.cursor as usize) else {
            return;
        };
        let bound = &entry.data.bound_extras;
        if bound.is_empty() || (stale_only && !bound.is_stale()) {
            return;
        }
        entry
            .data
            .bound_extras
            .update(&SystemBindingSource::new(entry.object.clone()));
    }

    /// Batocera's `activateExtras`: while the view shows, the selected
    /// system's extras are shown (their storyboards play) and the others
    /// hidden (paused). Only for Batocera themes.
    ///
    /// `hold_videos`: the cursor moves fast (a held direction past the
    /// first scroll tier): the selected system's videos wait until it
    /// stops (Batocera starts each one it passes).
    ///
    /// Batocera's system view: the extras of the system the cursor left
    /// ([`Self::extras_kept`]) stay as they are until the transition ends
    /// (they are drawn while they slide or fade out); the `{random:...}`
    /// image extras of the selected system get their playlists the first
    /// time they show.
    fn activate_extras(&mut self, hold_videos: bool) {
        let cursor = self.list.cursor as usize;
        let kept = self.extras_kept;
        // Not in Batocera (performance): not while the cursor moves fast
        // (`hold_videos`), only once it settles: Batocera queues the image
        // extras of the 5 systems around each system passed, mostly of
        // systems already left by the time the loader decodes them (a
        // 1080p PNG layer: 150-300 ms on the DE10-Nano), which delays the
        // selected system's own images
        if self.showing
            && !hold_videos
            && self
                .list
                .entries
                .get(cursor)
                .is_some_and(|e| e.data.activate_extras)
        {
            self.preload_extra_neighbours();
        }
        for i in 0..self.list.entries.len() {
            if !self.list.entries[i].data.activate_extras || (i as i32 == kept && i != cursor) {
                continue;
            }
            let show = i == cursor && self.showing;
            if show && self.list.entries[i].data.random_images_pending {
                self.set_random_image_playlists(i);
            }
            for extra in &self.list.entries[i].data.background_extras {
                let mut extra = extra.borrow_mut();
                if show && !(hold_videos && extra.as_any().is::<VideoComponent>()) {
                    extra.on_show();
                } else {
                    extra.on_hide();
                }
            }
        }
    }

    /// Batocera's `preloadExtraNeighbours`: the textures of the image
    /// extras (and their themed children) of the selected system and of
    /// the 2 systems on each side are queued for the loader thread, the
    /// farthest first so that the selected system's come first in the
    /// queue and last in the eviction order. Only the images that load on
    /// demand (`AsyncImages`) and are not in memory; the logos are decoded
    /// when the view is built (see `populate`).
    ///
    /// Not in Batocera: the textures of those systems first become the
    /// most recently used, in the same order, then the loads are queued.
    /// `MaxVRAM`'s eviction runs before each load here (ES's
    /// `TextureDataManager::load`; Batocera evicts in `Window::update`):
    /// without that first pass, the first loads queued evicted the
    /// selected system's own textures (drawn 4 s earlier at most, so
    /// among the oldest), loaded again right after.
    ///
    /// Batocera bugs fixed: its `ensureTexture` skipped the children of an
    /// image whose texture was loaded, and stopped at a child without a
    /// texture.
    fn preload_extra_neighbours(&self) {
        #[cfg(test)]
        PRELOAD_PASSES.with(|p| p.set(p.get() + 1));
        let Ok(n) = i32::try_from(self.list.entries.len()) else {
            return;
        };
        if n == 0 {
            return;
        }
        for queue in [false, true] {
            let mut preload = |comp: &ComponentRef| {
                if let Some(image) = comp.borrow().as_any().downcast_ref::<ImageComponent>() {
                    image.preload_texture(queue);
                }
            };
            for distance in [-2, 2, -1, 1, 0] {
                let index = (self.list.cursor + distance).rem_euclid(n) as usize;
                for extra in &self.list.entries[index].data.background_extras {
                    preload(extra);
                    theme_ext::for_each_extra_child(extra, &mut preload);
                }
            }
        }
    }

    /// Not in Batocera (MiSTer's menu core, ABI 1.7, see
    /// `mister::compositor::picture`): the pictures the next steps would
    /// draw where the selected system's large picture is, nearest first,
    /// both directions: each system's lowest visible image extra drawn over
    /// half the screen or more, when the view shows and when a transition
    /// ends (at rest). The core uploads them ahead only once a frame at
    /// rest drawn after that draws one of them as its bottom image, so that a
    /// cross-fade or a slide of two of them is composed by its two picture
    /// layers. Nothing without that core.
    fn name_next_pictures(&mut self) {
        use crate::app::mister::compositor::{self, MAX_PICTURES, PictureHint};
        let Ok(n) = i32::try_from(self.list.entries.len()) else {
            return;
        };
        if n == 0 || !compositor::pictures_possible() {
            return;
        }
        #[allow(clippy::cast_precision_loss)] // (screen sizes)
        let screen = renderer::get_screen_width() as f32 * renderer::get_screen_height() as f32;
        let picture = |index: usize| -> Option<PictureHint> {
            let data = &self.list.entries[index].data;
            data.background_extras
                .iter()
                .zip(&data.extra_info)
                .filter(|(_, info)| !info.is_static && info.kind == ExtraKind::Image)
                .find_map(|(extra, _)| {
                    let extra = extra.borrow();
                    let image = extra.as_any().downcast_ref::<ImageComponent>()?;
                    // (its size, or the theme's before its texture loaded)
                    let (size, target) = (extra.get_size(), image.target_size());
                    if !extra.is_visible()
                        || size.x.max(target.x) * size.y.max(target.y) * 2.0 < screen
                    {
                        return None;
                    }
                    let (path, tint, flipped) = image.picture_file()?;
                    Some(PictureHint {
                        path,
                        tint,
                        flipped,
                    })
                })
        };
        let mut hints: Vec<PictureHint> = Vec::new();
        let reach = i32::try_from(MAX_PICTURES / 2).unwrap_or(0).min(n / 2);
        for distance in (0..=reach).flat_map(|d| [d, -d]) {
            if hints.len() >= MAX_PICTURES {
                break;
            }
            let index = usize::try_from((self.list.cursor + distance).rem_euclid(n)).unwrap_or(0);
            if let Some(h) = picture(index)
                && !hints.contains(&h)
            {
                hints.push(h);
            }
        }
        log::debug!(
            "System view: {} pictures named for the next steps ({} systems)",
            hints.len(),
            n
        );
        compositor::name_pictures(&hints);
        self.pictures_named = true;
    }

    /// Batocera's `loadExtras` for the `{random...}` image extras of the
    /// entry `index`: each shows random game media of its system (the
    /// games are walked once per media type, Batocera's `mFileCache`).
    fn set_random_image_playlists(&mut self, index: usize) {
        let entry = &mut self.list.entries[index];
        entry.data.random_images_pending = false;
        let mut walked: HashMap<MediaType, Rc<[String]>> = HashMap::new();
        for (extra, info) in entry
            .data
            .background_extras
            .iter()
            .zip(&entry.data.extra_info)
        {
            let Some(kind) = info.random else {
                continue;
            };
            let paths = walked
                .entry(kind)
                .or_insert_with(|| system_random_playlist::collect(&entry.object, kind).into())
                .clone();
            let mut extra = extra.borrow_mut();
            if let Some(image) = extra.as_any_mut().downcast_mut::<ImageComponent>() {
                let name = match kind {
                    MediaType::Thumbnail => "{random:thumbnail}",
                    MediaType::Marquee => "{random:marquee}",
                    MediaType::Fanart => "{random:fanart}",
                    MediaType::Titleshot => "{random:titleshot}",
                    MediaType::Image | MediaType::Video => "{random}",
                };
                image.set_playlist(
                    name,
                    Box::new(SystemRandomPlaylist::with_paths(
                        entry.object.clone(),
                        kind,
                        paths,
                    )),
                );
            }
        }
    }

    /// The end of a Batocera transition: the extras of the systems not
    /// selected are hidden (`activateExtras(i, false)`).
    fn hide_unselected_extras(&mut self) {
        self.extras_kept = -1;
        let cursor = self.list.cursor as usize;
        for (i, entry) in self.list.entries.iter().enumerate() {
            if i == cursor || !entry.data.activate_extras {
                continue;
            }
            for extra in &entry.data.background_extras {
                extra.borrow_mut().on_hide();
            }
        }
    }

    /// Batocera's `updateExtras`: `f` on every extra of a Batocera theme
    /// (ES's extras are never shown or hidden).
    fn update_extras(&self, mut f: impl FnMut(&mut dyn GuiComponent)) {
        for entry in &self.list.entries {
            if entry.data.activate_extras {
                for extra in &entry.data.background_extras {
                    f(&mut *extra.borrow_mut());
                }
            }
        }
    }

    /// Moves the cursor to the entry `index` (the side bar's choice).
    pub fn select_index(&mut self, index: usize) {
        if index < self.list.entries.len() {
            self.halt();
            self.move_to(index);
        }
    }

    /// Batocera's `moveSelectionBy(count)`: the cursor moved by `count`
    /// entries, wrapping around.
    fn move_selection_by(&mut self, count: i32) {
        let n = self.list.entries.len() as i32;
        if n == 0 || count == 0 {
            return;
        }
        if self.move_control_by(count) {
            return;
        }
        self.stop_scrolling(false);
        let cursor = (self.list.cursor + count).rem_euclid(n);
        self.set_cursor_index(cursor as usize);
    }

    /// Batocera's `moveCursorFast(forward)` (N5): the first system of the
    /// next (or previous) manufacturer or hardware group when the systems
    /// are sorted that way, else ten systems further.
    fn move_cursor_fast(&self, forward: bool) -> i32 {
        let cursor0 = self.list.cursor;
        let mut cursor = cursor0;
        let size = self.list.entries.len() as i32;
        if cursor < 0 || cursor >= size {
            return cursor;
        }

        let Some(group) = SystemGroup::for_fast_moves() else {
            move_cursor_in_range(&mut cursor, if forward { 10 } else { -10 }, size);
            return cursor;
        };

        let keys: Vec<String> = self
            .list
            .entries
            .iter()
            .map(|e| group.key(&e.object))
            .collect();
        let key = |i: i32| &keys[i as usize];

        let direction = if forward { 1 } else { -1 };
        let mut man = key(cursor0).clone();
        move_cursor_in_range(&mut cursor, direction, size);
        while cursor != cursor0 && *key(cursor) == man {
            move_cursor_in_range(&mut cursor, direction, size);
        }

        if !forward && cursor != cursor0 {
            // Find first item
            man = key(cursor).clone();
            while cursor != cursor0 && *key(cursor) == man {
                move_cursor_in_range(&mut cursor, -1, size);
            }
            move_cursor_in_range(&mut cursor, 1, size);
        }
        cursor
    }

    /// Batocera's `showQuickSearch()` (F7): searches every game (the
    /// "all games" collection's gamelist, filtered by the text).
    fn show_quick_search(all: SystemDataRef) {
        let update_val = Rc::new(move |new_val: &str| {
            {
                let mut index = all.get_index().borrow_mut();
                index.reset_filters();
                index.set_text_filter(new_val, false);
            }
            let all = all.clone();
            // the popup is handling this input
            window::defer(move || {
                let vc = view_controller::get();
                vc.reload_game_list_view_for(&all, false);
                vc.go_to_game_list(&all);
            });
        });
        let popup = gui_component::make(GuiTextEditPopup::new(
            tr("QUICK SEARCH"),
            "",
            update_val,
            false,
        ));
        // the window tells the GUIs below (this view) that it is covered:
        // after this input
        window::defer(move || window::push_gui(popup));
    }

    /// Batocera's `showNetplay()` (a Batocera installation, plain ES mode): the netplay
    /// lobby, or "YOU ARE NOT CONNECTED TO A NETWORK" without an address.
    ///
    /// Batocera bug fixed: Batocera returned only when netplay was on but
    /// no system supported it, so a theme's `netplay` action opened the
    /// lobby with netplay off; it does nothing then.
    fn show_netplay() {
        if !netplay::is_available() {
            return;
        }
        if crate::app::api_system::get_ip_address() == crate::app::api_system::NOT_CONNECTED {
            let popup = gui_component::make(GuiMsgBox::new_ex(
                tr("YOU ARE NOT CONNECTED TO A NETWORK"),
                tr("OK"),
                None,
                "",
                None,
                "",
                None,
            ));
            // the window tells the GUIs below (this view) that it is
            // covered: after this input
            window::defer(move || window::push_gui(popup));
        } else {
            window::defer(crate::app::guis::gui_net_play::open);
        }
    }

    /// Batocera's `showNavigationBar()` (N5): a side bar listing the
    /// groups of the visible systems (letter, manufacturer, hardware or
    /// decade, after `SortSystems`); choosing one moves to its first
    /// system. False when the systems have no such grouping, or are
    /// already shown by groups (upstream cc7327e3).
    fn show_navigation_bar(&mut self) -> bool {
        if self.has_groups() {
            return false;
        }
        let Some(group) = SystemGroup::for_navigation_bar() else {
            return false;
        };

        self.halt();

        let mut gs = GuiSettings::new_with_button(group.title(), "-----", None);
        let gs_id = gs.id();

        let keys: Vec<String> = self
            .list
            .entries
            .iter()
            .map(|e| group.key(&e.object))
            .collect();
        let sel = keys
            .get(self.list.cursor as usize)
            .cloned()
            .unwrap_or_default();

        let mut man = "*-*";
        for (idx, mf) in keys.iter().enumerate() {
            if man != mf.as_str() {
                let names: Vec<&str> = self
                    .list
                    .entries
                    .iter()
                    .zip(&keys)
                    .filter(|(_, k)| *k == mf)
                    .map(|(e, _)| e.object.get_full_name())
                    .collect();

                let func: Rc<dyn Fn()> = Rc::new(move || {
                    view_controller::get()
                        .get_system_list_view()
                        .borrow_mut()
                        .select_index(idx);
                    // the side bar is handling this input
                    window::defer(move || gui_settings::delete_gui(gs_id));
                });
                gs.add_with_description(mf, &names.join(", "), None, Some(func), sel == *mf, false);

                man = mf;
            }
        }

        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let font = Font::get(font_size_medium() as i32, Font::get_default_path());
        let w = (sw * 0.5)
            .min(font.size_text("S", 1.5).x * 31.0)
            .max(sw / 3.0);
        {
            let menu = gs.menu().clone();
            let mut menu = menu.borrow_mut();
            menu.set_size(w, sh);
            // slides in from the left edge, fading in (Batocera's side
            // bar, with every theme: ES has none)
            menu.animate_to(
                Vec2::new(-w, 0.0),
                Vec2::ZERO,
                animate_flags::OPACITY | animate_flags::POSITION,
            );
        }

        let gs = gui_component::make(gs);
        // the window tells the GUIs below (this view) that it is covered:
        // after this input
        window::defer(move || window::push_gui(gs));
        true
    }

    /// Batocera's `onAction(action)`: the actions of theme elements (their
    /// `action` property) and mouse clicks on the system view. True if
    /// `action` is known. `netplay` (the netplay lobby) only on a
    /// Batocera installation, and in plain ES mode with netplay on: unknown
    /// elsewhere, as any other name.
    pub fn on_action(&mut self, action: &str) -> bool {
        self.sync_control();
        match action {
            "netplay" if crate::core::installation::is_batocera() || netplay::is_available() => {
                Self::show_netplay();
            }
            "navigationbar" | "back" => {
                self.show_navigation_bar();
            }
            "search" => {
                if let Some(all) = Self::all_games() {
                    Self::show_quick_search(all);
                }
            }
            "launch" | "open" => {
                self.halt();
                let selected = self.get_selected().clone();
                // the caller (a click, a theme element) is up the stack
                window::defer(move || view_controller::get().go_to_game_list(&selected));
            }
            "random" => {
                if let Some(system) = SystemData::get_random_system() {
                    self.set_cursor_system(&system);
                }
            }
            "prev" => self.move_selection_by(-1),
            "next" => self.move_selection_by(1),
            // RetroAchievements (H3): the profile
            "cheevos" => {
                // the window tells the GUIs below (this view) that it is
                // covered: after this action
                window::defer(crate::app::guis::gui_retro_achievements::open_from_system_view);
            }
            _ => return false,
        }
        true
    }

    /// `SystemData::getSystem("all")`: the "all games" collection, if on.
    fn all_games() -> Option<SystemDataRef> {
        system_data::system_vector()
            .into_iter()
            .find(|s| s.is_collection() && s.get_name() == "all")
    }

    /// The carousel geometry the theme produced.
    #[cfg(test)]
    pub fn carousel(&self) -> &SystemViewCarousel {
        &self.carousel
    }

    /// `mSystemInfo`.
    #[cfg(test)]
    pub fn system_info(&self) -> &Rc<RefCell<TextComponent>> {
        &self.system_info
    }

    /// The entries (systems with their logo and extras).
    pub fn entries(&self) -> &[Entry<SystemViewData, SystemDataRef>] {
        &self.list.entries
    }

    /// `mCamOffset`.
    #[cfg(test)]
    pub fn cam_offset(&self) -> f32 {
        self.cam_offset.get()
    }

    /// `mExtrasCamOffset`.
    #[cfg(test)]
    pub fn extras_cam_offset(&self) -> f32 {
        self.extras_cam_offset.get()
    }

    /// `mExtrasFadeOpacity`.
    #[cfg(test)]
    pub fn extras_fade_opacity(&self) -> f32 {
        self.extras_fade_opacity.get()
    }

    /// Whether the view behaves as Batocera's (a `batocera` theme, or a
    /// Batocera installation).
    #[cfg(test)]
    pub fn batocera(&self) -> bool {
        self.batocera
    }

    /// Batocera's `mStaticBackgrounds`.
    #[cfg(test)]
    pub fn static_backgrounds(&self) -> &[ComponentRef] {
        &self.static_backgrounds
    }

    /// `mShowing`.
    #[cfg(test)]
    pub fn is_showing(&self) -> bool {
        self.showing
    }

    /// The text of the system info bar, set at the end of its fade-out.
    fn set_info_text(&mut self, game_count: u32) {
        let text = if !self.get_selected().is_game_system() {
            tr("CONFIGURATION").to_owned()
        } else {
            locale::fmt(
                locale::ngettext(
                    "{} GAME AVAILABLE",
                    "{} GAMES AVAILABLE",
                    u64::from(game_count),
                ),
                &[&game_count],
            )
        };

        self.system_info.borrow_mut().set_text(&text);
    }

    //  Get the ThemeElements that make up the SystemView.
    fn get_view_elements(&mut self, theme: &Rc<ThemeData>) {
        log::debug!("SystemView::getViewElements()");

        self.get_default_elements();
        self.extra_transition.clear();
        // Batocera's system view: with a batocera theme, and on a Batocera
        // installation with every theme
        self.batocera = theme.is_batocera() || crate::core::installation::is_batocera();
        self.extra_transition_speed = 500.0;
        self.extra_transition_horizontal = true;
        self.carousel_transition_speed = 500.0;
        self.static_backgrounds.clear();
        self.control = None;

        if !theme.has_view("system") {
            return;
        }

        if let Some(control) = control::SystemControl::from_theme(theme, self.base.size()) {
            self.carousel.z_index = control.with(|c| c.get_z_index());
            control::TRANSITION.clone_into(&mut self.extra_transition);
            self.carousel_transition_speed = control::TRANSITION_SPEED;
            self.control = Some(Box::new(control));
        } else if let Some(carousel_elem) =
            theme.get_element("system", "systemcarousel", "carousel")
        {
            self.get_carousel_from_theme(carousel_elem);
            // Batocera: <carousel><defaultTransition>
            if carousel_elem.has("defaultTransition") {
                self.extra_transition = carousel_elem.get_string("defaultTransition").to_owned();
            }
            if carousel_elem.has("transitionSpeed") {
                self.carousel_transition_speed = carousel_elem.get_float("transitionSpeed");
            }
        }
        // Batocera: the extras follow the carousel's speed and direction
        // unless the view says otherwise
        self.extra_transition_speed = self.carousel_transition_speed;
        self.extra_transition_horizontal = self.control.is_none()
            && matches!(
                self.carousel.r#type,
                CarouselType::Horizontal | CarouselType::HorizontalWheel
            );
        // Batocera: <view name="system" extraTransition="...">
        if let Some(info) = theme.view_info("system") {
            if !info.extra_transition.is_empty() {
                self.extra_transition = info.extra_transition.clone();
            }
            if info.extra_transition_speed >= 0.0 {
                self.extra_transition_speed = info.extra_transition_speed;
            }
            if !info.extra_transition_direction.is_empty() {
                self.extra_transition_horizontal = info.extra_transition_direction != "vertical";
            }
        }

        // Batocera: the `staticBackground*` images then videos, by name
        // (its elements are a map), then by z-index
        if self.batocera {
            for element_type in ["image", "video"] {
                let mut names = theme.get_element_names("system", element_type);
                names.sort_unstable();
                for name in names
                    .into_iter()
                    .filter(|n| n.starts_with("staticBackground"))
                {
                    if let Some(comp) = theme_ext::create_component(element_type) {
                        comp.borrow_mut()
                            .apply_theme(theme, "system", name, theme_flags::ALL);
                        self.static_backgrounds.push(comp);
                    }
                }
            }
            self.static_backgrounds.sort_by(|a, b| {
                let (az, bz) = (a.borrow().get_z_index(), b.borrow().get_z_index());
                az.partial_cmp(&bz).unwrap_or(Ordering::Equal)
            });
        }

        if theme.get_element("system", "systemInfo", "text").is_some() {
            self.system_info.borrow_mut().apply_theme(
                theme,
                "system",
                "systemInfo",
                theme_flags::ALL,
            );
        }

        self.view_needs_reload = false;
    }

    /// The logo spacing and offsets of `renderCarousel` (the part of it
    /// that depends on the carousel type).
    fn carousel_layout(&self) -> (Vec2, f32, f32) {
        let c = &self.carousel;
        let cam_offset = self.cam_offset.get();
        let mut logo_spacing = Vec2::new(0.0, 0.0); // NB: logoSpacing will include the size of the logo itself as well!
        let x_off;
        let y_off;

        match c.r#type {
            CarouselType::VerticalWheel => {
                y_off = (c.size.y - c.logo_size.y) / 2.0 - (cam_offset * logo_spacing.y);
                x_off = if c.logo_alignment == Alignment::Left {
                    c.logo_size.x / 10.0
                } else if c.logo_alignment == Alignment::Right {
                    c.size.x - (c.logo_size.x * 1.1)
                } else {
                    (c.size.x - c.logo_size.x) / 2.0
                };
            }
            CarouselType::Vertical => {
                logo_spacing.y = ((c.size.y - (c.logo_size.y * c.max_logo_count as f32))
                    / (c.max_logo_count as f32))
                    + c.logo_size.y;
                y_off = (c.size.y - c.logo_size.y) / 2.0 - (cam_offset * logo_spacing.y);

                x_off = if c.logo_alignment == Alignment::Left {
                    c.logo_size.x / 10.0
                } else if c.logo_alignment == Alignment::Right {
                    c.size.x - (c.logo_size.x * 1.1)
                } else {
                    (c.size.x - c.logo_size.x) / 2.0
                };
            }
            CarouselType::HorizontalWheel => {
                // ES quirk: the wheels never set logoSpacing, so the logos
                // all sit at the center and only rotate around it.
                x_off = (c.size.x - c.logo_size.x) / 2.0 - (cam_offset * logo_spacing.y);
                y_off = if c.logo_alignment == Alignment::Top {
                    c.logo_size.y / 10.0
                } else if c.logo_alignment == Alignment::Bottom {
                    c.size.y - (c.logo_size.y * 1.1)
                } else {
                    (c.size.y - c.logo_size.y) / 2.0
                };
            }
            CarouselType::Horizontal => {
                logo_spacing.x = ((c.size.x - (c.logo_size.x * c.max_logo_count as f32))
                    / (c.max_logo_count as f32))
                    + c.logo_size.x;
                x_off = (c.size.x - c.logo_size.x) / 2.0 - (cam_offset * logo_spacing.x);

                y_off = if c.logo_alignment == Alignment::Top {
                    c.logo_size.y / 10.0
                } else if c.logo_alignment == Alignment::Bottom {
                    c.size.y - (c.logo_size.y * 1.1)
                } else {
                    (c.size.y - c.logo_size.y) / 2.0
                };
            }
        }

        // Batocera's `logoPos` (Batocera themes only: (-1, -1) otherwise)
        let mut x_off = x_off;
        let mut y_off = y_off;
        if c.logo_pos.x >= 0.0 {
            x_off = c.logo_pos.x
                - if c.r#type == CarouselType::Horizontal {
                    cam_offset * logo_spacing.x
                } else {
                    0.0
                };
        }
        if c.logo_pos.y >= 0.0 {
            y_off = c.logo_pos.y
                - if c.r#type == CarouselType::Vertical {
                    cam_offset * logo_spacing.y
                } else {
                    0.0
                };
        }
        (logo_spacing, x_off, y_off)
    }

    /// The logos `renderCarousel` draws: (entry index, logo transform
    /// relative to the carousel, scale, opacity, rotation in degrees for
    /// the wheels), in drawing order. Calls `f` for each.
    fn for_each_carousel_logo(
        &self,
        carousel_trans: &Transform,
        mut f: impl FnMut(usize, Transform, f32, u8, Option<f32>),
    ) {
        let (logo_spacing, x_off, y_off) = self.carousel_layout();
        let cam_offset = self.cam_offset.get();
        let n = self.list.entries.len() as i32;

        let center = cam_offset as i32;
        let logo_count = self.carousel.max_logo_count.min(n);

        // Adding texture loading buffers depending on scrolling speed and status
        let buffer_index = (self.get_scrolling_velocity() + 1) as usize;
        let mut buffer_left = LOGO_BUFFERS_LEFT[buffer_index];
        let mut buffer_right = LOGO_BUFFERS_RIGHT[buffer_index];
        if logo_count == 1 {
            buffer_left = 0;
            buffer_right = 0;
        }

        let mut i = center - logo_count / 2 + buffer_left;
        while i <= center + logo_count / 2 + buffer_right {
            let mut index = i;
            while index < 0 {
                index += n;
            }
            while index >= n {
                index -= n;
            }

            let mut logo_trans = *carousel_trans;
            logo_trans.translate(Vec3::new(
                i as f32 * logo_spacing.x + x_off,
                i as f32 * logo_spacing.y + y_off,
                0.0,
            ));

            let distance = i as f32 - cam_offset;

            let mut scale = 1.0 + ((self.carousel.logo_scale - 1.0) * (1.0 - distance.abs()));
            scale = self.carousel.logo_scale.min(scale.max(1.0));
            scale /= self.carousel.logo_scale;

            let mut opacity =
                math::round(0x80 as f32 + ((0xFF - 0x80) as f32 * (1.0 - distance.abs()))) as i32;
            opacity = opacity.max(0x80);

            let rotation = if self.carousel.r#type == CarouselType::VerticalWheel
                || self.carousel.r#type == CarouselType::HorizontalWheel
            {
                Some(self.carousel.logo_rotation * distance)
            } else {
                None
            };
            f(index as usize, logo_trans, scale, opacity as u8, rotation);
            i += 1;
        }
    }

    /// The transform of the carousel's top-left corner.
    fn carousel_trans(&self, trans: &Transform) -> Transform {
        // background box behind logos
        let mut carousel_trans = *trans;
        carousel_trans.translate(Vec3::new(self.carousel.pos.x, self.carousel.pos.y, 0.0));
        carousel_trans.translate(Vec3::new(
            -(self.carousel.origin.x * self.carousel.size.x),
            -(self.carousel.origin.y * self.carousel.size.y),
            0.0,
        ));
        carousel_trans
    }

    //  Render system carousel
    fn render_carousel(&mut self, trans: &Transform) {
        if let Some(control) = &self.control {
            control.with(|c| c.render(trans));
            return;
        }

        // background box behind logos
        let carousel_trans = self.carousel_trans(trans);

        let clip_pos = Vec2::new(
            carousel_trans.translation().x,
            carousel_trans.translation().y,
        );
        renderer::push_clip_rect(
            Vec2i::new(clip_pos.x as i32, clip_pos.y as i32),
            Vec2i::new(self.carousel.size.x as i32, self.carousel.size.y as i32),
        );

        renderer::set_matrix(&carousel_trans);
        renderer::draw_rect_ex(
            0.0,
            0.0,
            self.carousel.size.x,
            self.carousel.size.y,
            self.carousel.color,
            self.carousel.color_end,
            self.carousel.color_gradient_horizontal,
            renderer::Blend::SrcAlpha,
            renderer::Blend::OneMinusSrcAlpha,
        );

        // draw logos
        let rotation_origin = self.carousel.logo_rotation_origin;
        // MiSTer's menu core: the logos may be shown by its sprite layer
        // (not in ES; the same commands in the frame)
        let sprites = renderer::sprites_wanted();
        let clip = (clip_pos, self.carousel.size);
        let moving = self.assets_wait();
        self.for_each_carousel_logo(
            &carousel_trans,
            |index, logo_trans, scale, opacity, rotation| {
                let Some(comp) = &self.list.entries[index].data.logo else {
                    return;
                };
                let mut comp = comp.borrow_mut();
                // Not in ES: a logo still to load is loaded when it can
                // show at rest; one of ES's buffer logos outside the
                // carousel's area (no pixel drawn), or any while the
                // carousel moves, is left to the loader thread (it shows
                // once loaded)
                if comp
                    .as_any()
                    .downcast_ref::<ImageComponent>()
                    .is_some_and(ImageComponent::is_deferred)
                {
                    if moving
                        || (rotation.is_none() && !self.logo_may_show(&*comp, &logo_trans, clip))
                    {
                        return;
                    }
                    if let Some(image) = comp.as_any_mut().downcast_mut::<ImageComponent>() {
                        image.load_deferred_now();
                    }
                }
                if let Some(rotation) = rotation {
                    comp.set_rotation_degrees(rotation);
                    comp.set_rotation_origin(rotation_origin.x, rotation_origin.y);
                }
                comp.set_scale(scale);
                comp.set_opacity(opacity);
                let sprite = (sprites && rotation.is_none())
                    .then(|| logo_sprite(&mut *comp, &logo_trans, index, opacity))
                    .flatten();
                if let Some((spec, source_trans)) = sprite {
                    renderer::begin_sprite(spec, || {
                        comp.set_scale(1.0);
                        comp.set_opacity(0xFF);
                        comp.render(&source_trans);
                        comp.set_scale(scale);
                        comp.set_opacity(opacity);
                    });
                    comp.render(&logo_trans);
                    renderer::end_sprite();
                } else {
                    comp.render(&logo_trans);
                }
            },
        );
        renderer::pop_clip_rect();
    }

    fn render_info_bar(&mut self, trans: &Transform) {
        renderer::set_matrix(trans);
        self.system_info.borrow_mut().render(trans);
    }

    // Draw background extras
    fn render_extras(&mut self, trans: &Transform, lower: f32, upper: f32) {
        let extras_cam_offset = self.extras_cam_offset.get();
        let extras_center = extras_cam_offset as i32;
        let size = self.base.size();
        let n = self.list.entries.len() as i32;

        // Adding texture loading buffers depending on scrolling speed and status
        let buffer_index = (self.get_scrolling_velocity() + 1) as usize;
        let moving = self.assets_wait();

        // (MiSTer's menu core: the view's area moves with a camera that
        // slides the views, see `renderer::pages`)
        let area = Vec2i::new(size.x as i32, size.y as i32);
        let at = trans.translation();
        renderer::push_clip_rect_at(Vec2i::new(0, 0), area, Vec2::new(at.x, at.y), area);
        // MiSTer's menu core: the lowest extras slide with the camera (at
        // rest, the systems next to it are drawn already: in the page too)
        let page = (lower <= f32::from(i16::MIN))
            .then(|| self.extras_page(trans, extras_cam_offset, self.carousel_horizontal()))
            .flatten()
            .map(|(spec, _)| spec);
        if let Some(spec) = page {
            renderer::begin_page_group(spec);
        }

        let mut i = extras_center + LOGO_BUFFERS_LEFT[buffer_index];
        while i <= extras_center + LOGO_BUFFERS_RIGHT[buffer_index] {
            let mut index = i;
            while index < 0 {
                index += n;
            }
            while index >= n {
                index -= n;
            }

            //Only render selected system when not showing
            if self.showing || index == self.list.cursor {
                let mut extras_trans = *trans;
                if self.carousel.r#type == CarouselType::Horizontal
                    || self.carousel.r#type == CarouselType::HorizontalWheel
                {
                    extras_trans.translate(Vec3::new(
                        (i as f32 - extras_cam_offset) * size.x,
                        0.0,
                        0.0,
                    ));
                } else {
                    extras_trans.translate(Vec3::new(
                        0.0,
                        (i as f32 - extras_cam_offset) * size.y,
                        0.0,
                    ));
                }

                let at = extras_trans.translation();
                renderer::push_clip_rect_at(
                    Vec2i::new(at.x as i32, at.y as i32),
                    area,
                    Vec2::new(at.x, at.y),
                    area,
                );
                let data = &self.list.entries[index as usize].data;
                for extra in &data.background_extras {
                    let mut extra = extra.borrow_mut();
                    // Not in ES: an extra still to load waits for the
                    // loader thread while the view moves
                    if moving
                        && extra
                            .as_any()
                            .downcast_ref::<ImageComponent>()
                            .is_some_and(ImageComponent::is_deferred)
                    {
                        continue;
                    }
                    if extra.get_z_index() >= lower && extra.get_z_index() < upper {
                        extra.render(&extras_trans);
                    }
                }
                renderer::pop_clip_rect();
            }
            i += 1;
        }
        if page.is_some() {
            renderer::end_page_group();
        }
        renderer::pop_clip_rect();
    }

    /// The carousel moves horizontally (and so do the extras of ES's
    /// system view).
    fn carousel_horizontal(&self) -> bool {
        matches!(
            self.carousel.r#type,
            CarouselType::Horizontal | CarouselType::HorizontalWheel
        )
    }

    /// MiSTer's menu core (not in ES; stage A of the FPGA layered
    /// composition, see `renderer::pages`): while the extras slide (the
    /// move's style is `slide`, its animation playing), the camera group
    /// of their lowest ones: a page of the two systems the camera moves
    /// between (`cam`'s floor and the next), side by side or stacked, the
    /// screen at `cam`'s fraction of the way. Only for a view covering
    /// the screen at its place (not while the views slide: their own
    /// group holds it), when the renderer can show pages.
    ///
    /// At rest (the owner's decision 9 of 2026-11-29), the group of a page
    /// of the next move, drawn ahead by the renderer while nothing
    /// changes on the screen ([`renderer::pages_ahead`]): the move to the
    /// next system first (the camera at the page's start), then the move
    /// to the previous one (the camera at its second screen) when the
    /// renderer holds two pages; none once they are ready. With the
    /// system the page starts with (relative to the cursor's, unwrapped).
    #[allow(clippy::cast_possible_truncation)] // (the camera: a system's index)
    fn extras_page(
        &self,
        trans: &Transform,
        cam: f32,
        horizontal: bool,
    ) -> Option<(renderer::PageSpec, i32)> {
        if !self.extras_slide || !renderer::pages_wanted() {
            return None;
        }
        let moving = self.base.is_animation_playing(0);
        if !moving && (!self.showing || renderer::pages_ahead() == 0) {
            return None;
        }
        let at = trans.translation();
        let size = self.base.size();
        // (the view's size is the screen's, set from it)
        let screen = Vec2i::new(renderer::get_screen_width(), renderer::get_screen_height());
        let n = i32::try_from(self.list.entries.len()).unwrap_or(i32::MAX);
        if at.x.abs() > 0.0
            || at.y.abs() > 0.0
            || Vec2i::new(math::round(size.x) as i32, math::round(size.y) as i32) != screen
            || n < 2
        {
            return None;
        }
        let layout = if horizontal {
            renderer::PageLayout::Wide
        } else {
            renderer::PageLayout::Tall
        };
        // (the system view's extras of systems `a` and `a + 1`)
        let key = |first: i32| {
            let a = first.rem_euclid(n);
            let b = (a + 1).rem_euclid(n);
            1 << 56
                | u64::from(horizontal) << 48
                | u64::from(a.unsigned_abs()) << 24
                | u64::from(b.unsigned_abs())
        };
        // the camera `f` of the way from the page's first system
        let camera = |f: f32| {
            if horizontal {
                Vec2::new(f * size.x, 0.0)
            } else {
                Vec2::new(0.0, f * size.y)
            }
        };
        if moving {
            let first = math::floor(cam);
            return Some((
                renderer::PageSpec {
                    key: key(first as i32),
                    layout,
                    camera: camera(cam - first),
                    // (a held key moves the camera past these two systems
                    // first)
                    left_ms: if self.get_scrolling_velocity() == 0 {
                        self.base.animation_time_left(0)
                    } else {
                        0
                    },
                    ahead: false,
                },
                first as i32,
            ));
        }
        // at rest: the camera on a system
        let at = math::round(cam);
        if (cam - at).abs() > 1e-3 {
            return None;
        }
        let c = at as i32;
        let next = key(c);
        let first = if !renderer::page_ready(next) {
            c
        } else if renderer::pages_ahead() > 1 && !renderer::page_ready(key(c - 1)) {
            c - 1
        } else {
            return None;
        };
        Some((
            renderer::PageSpec {
                key: key(first),
                layout,
                camera: camera(if first == c { 0.0 } else { 1.0 }),
                left_ms: 0,
                ahead: true,
            },
            first,
        ))
    }

    fn render_fade(&mut self, trans: &Transform) {
        // fade extras if necessary
        let fade = self.extras_fade_opacity.get();
        if fade != 0.0 {
            let fade_color = (fade * 255.0) as u8 as u32;
            let size = self.base.size();
            renderer::set_matrix(trans);
            renderer::draw_rect(0.0, 0.0, size.x, size.y, fade_color, fade_color);
        }
    }

    /// Batocera's system view transition (`onCursorChanged`, and its
    /// `CarouselComponent`'s): the carousel moves with Batocera's
    /// `easeOutQuint` over its `transitionSpeed`; the extras over
    /// `extraTransitionSpeed`: `slide` moves them with the carousel,
    /// `fade` cross-fades the old system's extras with the new one's
    /// (`fade & slide` also moves the new ones by 1/48 of the screen),
    /// `instant` swaps them. When it ends, the old system's extras are
    /// hidden.
    fn start_batocera_transition(
        &mut self,
        transition_style: &str,
        start_pos: f32,
        end_pos: f32,
        move_carousel: bool,
    ) {
        if self.last_cursor == self.list.cursor {
            return;
        }
        let old_cursor = self.last_cursor;
        self.last_cursor = self.list.cursor;
        let pos_max = self.list.entries.len() as f32;

        #[derive(Clone, Copy, PartialEq)]
        enum Style {
            Fade,
            FadeSlide,
            Slide,
            Instant,
        }
        let style = match transition_style {
            "fade" => Style::Fade,
            "fade & slide" => Style::FadeSlide,
            "slide" => Style::Slide,
            _ => Style::Instant,
        };
        // (a speed below 1 ms is instant: Batocera divides by it)
        let carousel_ms = if self.control.is_some() || style == Style::Instant && !move_carousel {
            1
        } else {
            (self.carousel_transition_speed as i32).max(1)
        };
        let extras_ms = if style == Style::Instant && !move_carousel {
            1
        } else {
            (self.extra_transition_speed as i32).max(1)
        };
        let duration = carousel_ms.max(extras_ms);
        let (d, dc, de) = (duration as f32, carousel_ms as f32, extras_ms as f32);

        let wrap = move |mut f: f32| {
            if f < 0.0 {
                f += pos_max;
            }
            if f >= pos_max {
                f -= pos_max;
            }
            f
        };
        let cam_offset = self.cam_offset.clone();
        let extras_cam_offset = self.extras_cam_offset.clone();
        let fade_opacity = self.extras_fade_opacity.clone();
        let fade_move = self.extras_fade_move.clone();
        let fade_old_cursor = self.extras_fade_old_cursor.clone();
        let anim = LambdaAnimation::new(
            move |t| {
                let tc = (t * d / dc).min(1.0);
                let te = (t * d / de).min(1.0);
                let f = wrap(math::lerp(start_pos, end_pos, batocera_ease_out_quint(tc)));
                cam_offset.set(if move_carousel { f } else { end_pos });
                match style {
                    Style::Fade | Style::FadeSlide => {
                        fade_old_cursor.set(old_cursor);
                        fade_opacity.set(math::lerp(1.0, 0.0, batocera_ease_out_quint(te)));
                        if style == Style::FadeSlide {
                            fade_move.set(math::lerp(1.0, 0.0, batocera_ease_out_cubic(te)));
                        }
                        extras_cam_offset.set(end_pos);
                    }
                    Style::Slide => extras_cam_offset.set(wrap(math::lerp(
                        start_pos,
                        end_pos,
                        batocera_ease_out_quint(te),
                    ))),
                    Style::Instant => extras_cam_offset.set(end_pos),
                }
            },
            duration,
        );

        let fade_opacity = self.extras_fade_opacity.clone();
        let fade_move = self.extras_fade_move.clone();
        let fade_old_cursor = self.extras_fade_old_cursor.clone();
        let done = self.extras_transition_done.clone();
        self.base.set_animation(
            Box::new(anim),
            0,
            Some(Box::new(move || {
                fade_opacity.set(0.0);
                fade_move.set(0.0);
                fade_old_cursor.set(-1);
                done.set(true);
            })),
            false,
            0,
        );
    }

    /// Batocera's `renderExtras`: the extras of the systems on screen
    /// (the selected one, and its neighbor while they slide), those with
    /// a z-index in `lower..upper`. While a `fade` transition runs, the
    /// old system's extras whose path or text the new system doesn't show
    /// fade out (its backgrounds stay opaque) and the new system's own
    /// fade in, the ones they share drawn once. `extra="static"` extras
    /// are drawn in place, clipped to their system's sliding area.
    fn render_extras_batocera(&mut self, trans: &Transform, lower: f32, upper: f32) {
        let cursor = self.list.cursor;
        let n = self.list.entries.len() as i32;
        let cam = self.extras_cam_offset.get();
        let min = cam as i32;
        let max = (cam + 0.99999) as i32;
        let size = self.base.size();
        let fade = self.extras_fade_opacity.get();
        let fade_move = self.extras_fade_move.get();
        let old = self.extras_fade_old_cursor.get();
        let (screen_w, screen_h) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let in_band = |z: f32| z >= lower && z < upper;

        // (MiSTer's menu core: the view's area moves with a camera that
        // slides the views, see `renderer::pages`)
        let area = Vec2i::new(size.x as i32, size.y as i32);
        let at = trans.translation();
        renderer::push_clip_rect_at(Vec2i::new(0, 0), area, Vec2::new(at.x, at.y), area);

        // the cross-fade: which of the new system's extras are its own
        // (`paths` / `values`), drawn fading in below
        let fading = fade != 0.0 && old >= 0 && old < n && old != cursor;
        self.fade_flags.clear();
        if fading {
            let new = &self.list.entries[cursor as usize].data;
            let old_data = &self.list.entries[old as usize].data;
            // whether `value` of `kind` is shown by one of `data`'s extras
            // in the band (statics left out)
            let shows = |data: &SystemViewData, kind: ExtraKind, value: &str| {
                data.background_extras
                    .iter()
                    .zip(&data.extra_info)
                    .any(|(extra, info)| {
                        let extra = extra.borrow();
                        !info.is_static
                            && in_band(extra.get_z_index())
                            && same_values(info.kind, kind)
                            && extra_value(&*extra, info.kind) == value
                    })
            };
            for (extra, info) in new.background_extras.iter().zip(&new.extra_info) {
                let extra = extra.borrow();
                let own = info.kind != ExtraKind::Other
                    && !shows(old_data, info.kind, &extra_value(&*extra, info.kind));
                self.fade_flags.push(own);
            }

            renderer::push_clip_rect(
                Vec2i::new(trans.translation().x as i32, trans.translation().y as i32),
                Vec2i::new(size.x as i32, size.y as i32),
            );
            // the old system's extras the new one doesn't show
            for (extra, info) in old_data.background_extras.iter().zip(&old_data.extra_info) {
                let mut extra = extra.borrow_mut();
                if !in_band(extra.get_z_index()) || info.is_static || info.kind == ExtraKind::Other
                {
                    continue;
                }
                let shared = shows(new, info.kind, &extra_value(&*extra, info.kind));
                match info.kind {
                    ExtraKind::Image | ExtraKind::Video if !shared => {
                        if info.background {
                            extra.render(trans);
                        } else {
                            render_with_opacity(&mut *extra, trans, fade);
                        }
                    }
                    ExtraKind::Image | ExtraKind::Video => {
                        if is_full_screen_tile(&*extra, screen_w, screen_h) {
                            extra.render(trans);
                        }
                    }
                    _ if !shared => render_with_opacity(&mut *extra, trans, fade),
                    _ => {}
                }
            }
            renderer::pop_clip_rect();
        }

        // MiSTer's menu core: the lowest extras slide with the camera, when
        // none of the systems shown keeps an extra in place (`static`); at
        // rest, the page of the next move (`extras_page`), the system it
        // brings drawn for the page only, when neither of the two plays a
        // video (a video in the group: no page)
        let keeps = |lo: i32, hi: i32, video: bool| {
            (lo..=hi).any(|i| {
                let data = &self.list.entries[i.rem_euclid(n.max(1)) as usize].data;
                data.background_extras
                    .iter()
                    .zip(&data.extra_info)
                    .any(|(extra, info)| {
                        (info.is_static || (video && info.kind == ExtraKind::Video))
                            && in_band(extra.borrow().get_z_index())
                    })
            })
        };
        let page = (lower <= f32::from(i16::MIN) && fade <= 0.0)
            .then(|| self.extras_page(trans, cam, self.extra_transition_horizontal))
            .flatten()
            .filter(|&(spec, first)| {
                if spec.ahead {
                    !keeps(first, first + 1, true)
                } else {
                    !keeps(min, max, false)
                }
            });
        let (lo, hi) = match page {
            Some((spec, first)) if spec.ahead => (first, first + 1),
            _ => (min, max),
        };
        if let Some((spec, _)) = page {
            renderer::begin_page_group(spec);
        }
        let whole = Vec2i::new(math::round(size.x) as i32, math::round(size.y) as i32);
        for i in lo..=hi {
            let index = i.rem_euclid(n.max(1));
            // (at rest, the system the next move brings: in the page only)
            let page_only = !(min..=max).contains(&i);
            if page.is_some() && renderer::set_page_only(page_only) != page_only {
                continue;
            }
            if fade != 0.0 && (index == old || index != cursor) {
                continue;
            }
            // Only render selected system when not showing
            if !self.showing && index != cursor {
                continue;
            }

            let mut clip = Vec2::new(math::round(size.x), math::round(size.y));
            let mut extras_trans = *trans;
            if self.extra_transition_horizontal {
                extras_trans.translate(Vec3::new((i as f32 - cam) * size.x, 0.0, 0.0));
                let x = extras_trans.translation().x;
                if x >= 0.0 && x <= screen_w && x + size.x > screen_w {
                    clip.x = (screen_w - x) as i32 as f32;
                }
            } else {
                extras_trans.translate(Vec3::new(0.0, (i as f32 - cam) * size.y, 0.0));
                let y = extras_trans.translation().y;
                if y >= 0.0 && y <= screen_h && y + size.y > screen_h {
                    clip.y = (screen_h - y) as i32 as f32;
                }
            }
            if !page_only && !is_on_screen(&extras_trans, size) {
                continue;
            }
            let at = extras_trans.translation();
            // (in the page, the system's whole screen: Batocera cuts the
            // clip at the screen's edge)
            renderer::push_clip_rect_at(
                Vec2i::new(math::round(at.x) as i32, math::round(at.y) as i32),
                Vec2i::new(math::round(clip.x) as i32, math::round(clip.y) as i32),
                Vec2::new(at.x, at.y),
                whole,
            );

            let data = &self.list.entries[index as usize].data;
            for (j, (extra, info)) in data
                .background_extras
                .iter()
                .zip(&data.extra_info)
                .enumerate()
            {
                let mut extra = extra.borrow_mut();
                if !in_band(extra.get_z_index()) {
                    continue;
                }

                // the cross-fade: the new system's own extras fade in
                if fade != 0.0 && !info.is_static {
                    let mut xt = extras_trans;
                    // Fade Animation
                    if fade_move != 0.0 {
                        let mvs = 48.0;
                        let forward = (old < cursor && !(old == 0 && cursor == n - 1))
                            || (cursor == 0 && old == n - 1);
                        let step = if forward {
                            fade_move / mvs
                        } else {
                            -fade_move / mvs
                        };
                        if self.extra_transition_horizontal {
                            xt.translate(Vec3::new(step * size.x, 0.0, 0.0));
                        } else {
                            xt.translate(Vec3::new(0.0, step * size.y, 0.0));
                        }
                    }
                    let own = self.fade_flags.get(j).copied().unwrap_or(false);
                    match info.kind {
                        ExtraKind::Image | ExtraKind::Video if own => {
                            render_with_opacity(&mut *extra, &xt, 1.0 - fade);
                            continue;
                        }
                        ExtraKind::Image | ExtraKind::Video
                            if is_full_screen_tile(&*extra, screen_w, screen_h) =>
                        {
                            render_with_opacity(&mut *extra, &extras_trans, 1.0 - fade);
                            continue;
                        }
                        // Batocera quirk kept: texts fade in without the
                        // move
                        ExtraKind::Text if own => {
                            render_with_opacity(&mut *extra, &extras_trans, 1.0 - fade);
                            continue;
                        }
                        _ => {}
                    }
                }

                if info.is_static {
                    let at = extras_trans.translation();
                    let mut pop = false;
                    if at.x > screen_w || at.y > screen_h {
                        continue;
                    } else if at.x < 0.0 {
                        let x = math::round(clip.x + at.x) as i32;
                        if x == 0 {
                            continue;
                        }
                        renderer::push_clip_rect(
                            Vec2i::new(0, math::round(at.y) as i32),
                            Vec2i::new(x, math::round(clip.y) as i32),
                        );
                        pop = true;
                    } else if at.y < 0.0 {
                        let y = math::round(clip.y + at.y) as i32;
                        if y == 0 {
                            continue;
                        }
                        renderer::push_clip_rect(
                            Vec2i::new(math::round(at.x) as i32, 0),
                            Vec2i::new(math::round(clip.x) as i32, y),
                        );
                        pop = true;
                    }
                    extra.render(trans);
                    if pop {
                        renderer::pop_clip_rect();
                    }
                } else {
                    extra.render(&extras_trans);
                }
            }

            renderer::pop_clip_rect();
        }
        if page.is_some() {
            renderer::end_page_group();
        }

        renderer::pop_clip_rect();
    }

    // Populate the system carousel with the legacy values
    fn get_default_elements(&mut self) {
        let size = self.base.size();

        // Carousel
        let c = &mut self.carousel;
        c.r#type = CarouselType::Horizontal;
        c.logo_alignment = Alignment::Center;
        c.size.x = size.x;
        c.size.y = 0.2325 * size.y;
        c.pos.x = 0.0;
        c.pos.y = 0.5 * (size.y - c.size.y);
        c.origin.x = 0.0;
        c.origin.y = 0.0;
        c.color = 0xFFFFFFD8;
        c.color_end = 0xFFFFFFD8;
        c.color_gradient_horizontal = true;
        c.logo_scale = 1.2;
        c.logo_rotation = 7.5;
        c.logo_rotation_origin.x = -5.0;
        c.logo_rotation_origin.y = 0.5;
        c.logo_size.x = 0.25 * size.x;
        c.logo_size.y = 0.155 * size.y;
        c.max_logo_count = 3;
        c.z_index = 40.0;
        c.logo_pos = Vec2::new(-1.0, -1.0);

        // System Info Bar
        let (pos_y, size_y) = (c.pos.y, c.size.y);
        let mut info = self.system_info.borrow_mut();
        let letter_height = info.get_font().map_or(0.0, |f| f.get_letter_height());
        info.set_size(size.x, letter_height * 2.2);
        info.set_position(0.0, pos_y + size_y - 0.2, 0.0);
        info.set_background_color(0xDDDDDDD8);
        info.set_render_background(true);
        info.set_font(Some(Font::get(
            (0.035 * size.y) as i32,
            Font::get_default_path(),
        )));
        info.set_color(0x000000FF);
        info.set_z_index(50.0);
        info.set_default_z_index(50.0);
    }

    fn get_carousel_from_theme(&mut self, elem: &ThemeElement) {
        let size = self.base.size();
        let c = &mut self.carousel;
        if elem.has("type") {
            c.r#type = match elem.get_string("type") {
                "vertical" => CarouselType::Vertical,
                "vertical_wheel" => CarouselType::VerticalWheel,
                "horizontal_wheel" => CarouselType::HorizontalWheel,
                _ => CarouselType::Horizontal,
            };
        }
        if elem.has("size") {
            c.size = elem.get_vec2("size") * size;
        }
        if elem.has("pos") {
            c.pos = elem.get_vec2("pos") * size;
        }
        if elem.has("origin") {
            c.origin = elem.get_vec2("origin");
        }
        if elem.has("color") {
            c.color = elem.get_uint("color");
            c.color_end = c.color;
        }
        if elem.has("colorEnd") {
            c.color_end = elem.get_uint("colorEnd");
        }
        if elem.has("gradientType") {
            c.color_gradient_horizontal = elem.get_string("gradientType") == "horizontal";
        }
        if elem.has("logoScale") {
            c.logo_scale = elem.get_float("logoScale");
        }
        if elem.has("logoSize") {
            c.logo_size = elem.get_vec2("logoSize") * size;
        }
        if elem.has("maxLogoCount") {
            c.max_logo_count = math::round(elem.get_float("maxLogoCount")) as i32;
        }
        // Batocera themes (ES has no such property)
        if elem.has("logoPos") {
            c.logo_pos = elem.get_vec2("logoPos") * size;
        }
        if elem.has("zIndex") {
            c.z_index = elem.get_float("zIndex");
        }
        if elem.has("logoRotation") {
            c.logo_rotation = elem.get_float("logoRotation");
        }
        if elem.has("logoRotationOrigin") {
            c.logo_rotation_origin = elem.get_vec2("logoRotationOrigin");
        }
        if elem.has("logoAlignment") {
            c.logo_alignment = match elem.get_string("logoAlignment") {
                "left" => Alignment::Left,
                "right" => Alignment::Right,
                "top" => Alignment::Top,
                "bottom" => Alignment::Bottom,
                _ => Alignment::Center,
            };
        }
        if elem.has("scrollSound") {
            self.scroll_sound = elem.get_string("scrollSound").to_owned();
        }
    }
}

impl IListComponent for SystemView {
    type EntryData = SystemViewData;
    type UserData = SystemDataRef;

    fn ilist(&self) -> &IList<SystemViewData, SystemDataRef> {
        &self.list
    }
    fn ilist_mut(&mut self) -> &mut IList<SystemViewData, SystemDataRef> {
        &mut self.list
    }

    fn on_scroll(&mut self, _amt: i32) {
        if !self.scroll_sound.is_empty() {
            Sound::get(&self.scroll_sound).play();
        }
    }

    fn on_cursor_changed(&mut self, state: CursorState) {
        // MiSTer's menu core: the pictures named while at rest stop
        // uploading (the next rest names them again)
        if self.pictures_named {
            self.pictures_named = false;
            crate::app::mister::compositor::name_pictures(&[]);
        }
        // Batocera (V14): the focused system's media folders are listed in
        // the background
        if let Some(entry) = self.list.entries.get(self.list.cursor as usize) {
            entry.object.preload_media_listings();

            // Batocera: the music of the selected system
            if audio_manager::is_initialized() {
                let system = &entry.object;
                audio_manager::change_playlist(
                    &system.get_theme(),
                    system.get_theme_folder(),
                    false,
                );
            }
        }

        // Batocera (V12): the selected system's extras are bound to it and
        // shown, the others hidden; its videos wait while the cursor moves
        // fast (only one video decodes, none per system passed). Batocera's
        // system view keeps the extras of the system left until the
        // transition ends.
        if self.batocera && self.last_cursor >= 0 && self.last_cursor != self.list.cursor {
            self.extras_kept = self.last_cursor;
        }
        self.update_extra_bindings(false);
        self.activate_extras(state == CursorState::Scrolling && self.is_scrolling());
        // Not in ES: what the move will draw loads first
        self.hurry_assets();

        // update help style
        self.update_help_prompts();

        let start_pos = self.cam_offset.get();

        let pos_max = self.list.entries.len() as f32;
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

        // animate mSystemInfo's opacity (fade out, wait, fade back in)

        self.base.cancel_animation(1);
        self.base.cancel_animation(2);

        let transition_style = if self.batocera {
            batocera_transition_style(&self.extra_transition)
        } else {
            system_view_transition_style(&self.extra_transition)
        };
        let go_fast = transition_style == "instant";
        self.extras_slide = transition_style == "slide";
        let info_start_opacity = f32::from(self.system_info.borrow().get_opacity()) / 255.0;

        let info = self.system_info.clone();
        let info_fade_out: Box<dyn Animation> = Box::new(LambdaAnimation::new(
            move |t| {
                info.borrow_mut()
                    .set_opacity((math::lerp(info_start_opacity, 0.0, t) * 255.0) as u8);
            },
            (info_start_opacity * if go_fast { 10.0 } else { 150.0 }) as i32,
        ));

        let game_count = self.get_selected().get_displayed_game_count();

        // also change the text after we've fully faded out
        let pending = self.info_text_pending.clone();
        self.base.set_animation(
            info_fade_out,
            0,
            Some(Box::new(move || pending.set(Some(game_count)))),
            false,
            1,
        );

        let info = self.system_info.clone();
        let info_fade_in: Box<dyn Animation> = Box::new(LambdaAnimation::new(
            move |t| {
                info.borrow_mut()
                    .set_opacity((math::lerp(0.0, 1.0, t) * 255.0) as u8);
            },
            if go_fast { 10 } else { 300 },
        ));

        // wait 600ms to fade in
        self.base
            .set_animation(info_fade_in, if go_fast { 0 } else { 2000 }, None, false, 2);

        // no need to animate transition, we're not going anywhere (probably mEntries.size() == 1)
        // ES bug fixed: ES returns here even while the carousel animation of
        // a previous move (not started yet: two moves in the same frame, or
        // a non-animated goToSystem right after a move) heads elsewhere; that
        // animation then lands on another system than the selected one. It
        // is replaced like for any other move.
        if end_pos == self.cam_offset.get()
            && end_pos == self.extras_cam_offset.get()
            && !self.base.is_animation_playing(0)
        {
            if self.extras_kept >= 0 {
                self.hide_unselected_extras();
            }
            // Batocera bug fixed: `mLastCursor` stayed -1 here after
            // `goToSystem` (each return to the system view), so the next
            // move had no old system: its extras popped instead of sliding
            // or fading out. The system shown is the last one.
            if self.batocera {
                self.last_cursor = self.list.cursor;
            }
            return;
        }

        // Batocera (X2): the carousel stopped on a system
        if state == CursorState::Stopped {
            // Batocera (T1): the screen reader says it
            if text_to_speech::is_enabled() {
                text_to_speech::say(self.get_selected().get_full_name(), false);
            }
            crate::core::scripting::fire_system_selected(self.get_selected().get_name());
        }

        // Batocera: the instant power saver does not move the carousel (and
        // there is none to move with a control)
        let move_carousel = self.control.is_none()
            && settings::get_bool("MoveCarousel")
            && settings::get_string("PowerSaverMode") != "instant";

        if self.batocera {
            self.start_batocera_transition(&transition_style, start_pos, end_pos, move_carousel);
            return;
        }

        let cam_offset = self.cam_offset.clone();
        let extras_cam_offset = self.extras_cam_offset.clone();
        let anim: Box<dyn Animation> = if transition_style == "fade" {
            let extras_fade_opacity = self.extras_fade_opacity.clone();
            let start_extras_fade = extras_fade_opacity.get();
            Box::new(LambdaAnimation::new(
                move |t| {
                    let mut t = t - 1.0;
                    let mut f = math::lerp(start_pos, end_pos, t * t * t + 1.0);
                    if f < 0.0 {
                        f += pos_max;
                    }
                    if f >= pos_max {
                        f -= pos_max;
                    }

                    cam_offset.set(if move_carousel { f } else { end_pos });

                    t += 1.0;
                    if t < 0.3 {
                        extras_fade_opacity.set(math::lerp(0.0, 1.0, t / 0.3 + start_extras_fade));
                    } else if t < 0.7 {
                        extras_fade_opacity.set(1.0);
                    } else {
                        extras_fade_opacity.set(math::lerp(1.0, 0.0, (t - 0.7) / 0.3));
                    }

                    if t > 0.5 {
                        extras_cam_offset.set(end_pos);
                    }
                },
                500,
            ))
        } else if transition_style == "slide" {
            // slide
            Box::new(LambdaAnimation::new(
                move |t| {
                    let t = t - 1.0;
                    let mut f = math::lerp(start_pos, end_pos, t * t * t + 1.0);
                    if f < 0.0 {
                        f += pos_max;
                    }
                    if f >= pos_max {
                        f -= pos_max;
                    }

                    cam_offset.set(if move_carousel { f } else { end_pos });
                    extras_cam_offset.set(f);
                },
                500,
            ))
        } else {
            // instant
            Box::new(LambdaAnimation::new(
                move |t| {
                    let t = t - 1.0;
                    let mut f = math::lerp(start_pos, end_pos, t * t * t + 1.0);
                    if f < 0.0 {
                        f += pos_max;
                    }
                    if f >= pos_max {
                        f -= pos_max;
                    }

                    cam_offset.set(if move_carousel { f } else { end_pos });
                    extras_cam_offset.set(end_pos);
                },
                if move_carousel { 500 } else { 1 },
            ))
        };

        self.base.set_animation(anim, 0, None, false, 0);
    }
}

impl GuiComponent for SystemView {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_show(&mut self) {
        self.showing = true;
        // MiSTer's menu core: the extras' next move slides (pages drawn
        // ahead at rest, see `extras_page`), as the next cursor change
        // will tell
        let style = if self.batocera {
            batocera_transition_style(&self.extra_transition)
        } else {
            system_view_transition_style(&self.extra_transition)
        };
        self.extras_slide = style == "slide";
        if let Some(control) = &self.control {
            control.with(GuiComponent::on_show);
        }
        // Batocera: the selected system's extras start their storyboards
        self.activate_extras(false);
        // MiSTer's menu core: the pictures of the next steps, the view at
        // rest
        self.name_next_pictures();
        for background in &self.static_backgrounds {
            background.borrow_mut().on_show();
        }
        // Batocera (T1): the screen reader says the selected system
        if text_to_speech::is_enabled() && !self.list.entries.is_empty() {
            text_to_speech::say(self.get_selected().get_full_name(), false);
        }
    }

    fn on_hide(&mut self) {
        self.showing = false;
        if let Some(control) = &self.control {
            control.with(GuiComponent::on_hide);
            self.sync_control();
        }
        // Batocera: every extra pauses
        self.update_extras(|extra| extra.on_hide());
        for background in &self.static_backgrounds {
            background.borrow_mut().on_hide();
        }
    }

    fn on_screen_saver_activate(&mut self) {
        for c in &self.base.children {
            c.borrow_mut().on_screen_saver_activate();
        }
        if let Some(control) = &self.control {
            control.with(GuiComponent::on_screen_saver_activate);
        }
        // Batocera: the extras' videos stop under the screensaver
        self.update_extras(|extra| extra.on_screen_saver_activate());
        for background in &self.static_backgrounds {
            background.borrow_mut().on_screen_saver_activate();
        }
    }

    fn on_screen_saver_deactivate(&mut self) {
        for c in &self.base.children {
            c.borrow_mut().on_screen_saver_deactivate();
        }
        if let Some(control) = &self.control {
            control.with(GuiComponent::on_screen_saver_deactivate);
        }
        self.update_extras(|extra| extra.on_screen_saver_deactivate());
        for background in &self.static_backgrounds {
            background.borrow_mut().on_screen_saver_deactivate();
        }
    }

    fn top_window(&mut self, is_top: bool) {
        for c in &self.base.children {
            c.borrow_mut().top_window(is_top);
        }
        if let Some(control) = &self.control {
            control.with(|c| c.top_window(is_top));
        }
        // Batocera: the extras' videos pause under a menu
        self.update_extras(|extra| extra.top_window(is_top));
        for background in &self.static_backgrounds {
            background.borrow_mut().top_window(is_top);
        }
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // (a click may have moved the control's cursor since the update)
        self.sync_control();
        // Batocera (F7): Y searches every game
        if self.y_button.is_short_pressed(config, input) {
            // Quick search needs the "all games" collection: when the user
            // disabled it, a random system instead
            match Self::all_games() {
                Some(all) => Self::show_quick_search(all),
                None => {
                    if let Some(system) = SystemData::get_random_system() {
                        self.set_cursor_system(&system);
                    }
                }
            }
            return true;
        }
        if self.y_button.is_held() && input.value != 0 {
            // the long press needs an update once the hold time is over
            power_saver::wake_in(HOLD_TIME);
        }

        // Batocera: the text list or the grid shown instead of the carousel
        let carousel = self.control.is_none();
        if !carousel && self.control_input(config, input) {
            return true;
        }

        if input.value != 0 {
            // Batocera (N5): L2 / R2 by one, fast moves by group
            let vertical = matches!(
                self.carousel.r#type,
                CarouselType::Vertical | CarouselType::VerticalWheel
            );
            if carousel && config.is_mapped_like("lefttrigger", input) {
                self.move_selection_by(-1);
                return true;
            }
            if carousel && config.is_mapped_like("righttrigger", input) {
                self.move_selection_by(1);
                return true;
            }
            let quick = settings::get_bool("QuickSystemSelect");
            let (fast_next, fast_prev) = if vertical {
                ("right", "left")
            } else {
                ("down", "up")
            };
            let forward = if !carousel {
                None
            } else if (quick && config.is_mapped_like(fast_next, input))
                || config.is_mapped_like("rightshoulder", input)
            {
                Some(true)
            } else if (quick && config.is_mapped_like(fast_prev, input))
                || config.is_mapped_like("leftshoulder", input)
            {
                Some(false)
            } else {
                None
            };
            if let Some(forward) = forward {
                let cursor = self.move_cursor_fast(forward);
                self.move_selection_by(cursor - self.list.cursor);
                return true;
            }

            if config.get_device_id() == DEVICE_KEYBOARD
                && input.value != 0
                && input.id == SDLK_r
                && input_manager::get_mod_state() & keymod::LCTRL != 0
                && settings::get_bool("Debug")
            {
                log::info!(" Reloading all");
                // the controller is dispatching this input to us
                window::defer(|| view_controller::get().reload_all(false));
                return true;
            }

            // Batocera installation (its `_ENABLE_FILEMANAGER_` build): F1
            // runs the file manager in the full UI
            if crate::core::installation::is_batocera()
                && ui_mode_controller::is_ui_mode_full()
                && config.get_device_id() == DEVICE_KEYBOARD
                && input.id == SDLK_F1
            {
                // the controller is dispatching this input to us
                window::defer(|| {
                    crate::app::api_system::launch_file_manager();
                });
                return true;
            }

            match self.carousel.r#type {
                _ if !carousel => {}
                CarouselType::Vertical | CarouselType::VerticalWheel => {
                    if config.is_mapped_like("up", input) {
                        self.list_input(-1);
                        return true;
                    }
                    if config.is_mapped_like("down", input) {
                        self.list_input(1);
                        return true;
                    }
                }
                CarouselType::Horizontal | CarouselType::HorizontalWheel => {
                    if config.is_mapped_like("left", input) {
                        self.list_input(-1);
                        return true;
                    }
                    if config.is_mapped_like("right", input) {
                        self.list_input(1);
                        return true;
                    }
                }
            }

            if config.is_mapped_to(crate::core::input_config::button_ok(), input) {
                self.halt();
                let selected = self.get_selected().clone();
                // the controller is dispatching this input to us
                window::defer(move || view_controller::get().go_to_game_list(&selected));
                return true;
            }
            if config.is_mapped_to(crate::core::input_config::button_x(), input) {
                // Batocera installation: X opens the netplay lobby when
                // netplay is on
                if netplay::is_available() {
                    Self::show_netplay();
                    return true;
                }
                // get random system
                // go to system
                if let Some(system) = SystemData::get_random_system() {
                    self.set_cursor_system(&system);
                }
                return true;
            }
            // Batocera (N5): the navigation bar
            if config.is_mapped_to(crate::core::input_config::button_back(), input)
                && self.show_navigation_bar()
            {
                return true;
            }
            // Batocera (M4): SELECT opens the QUICK ACCESS menu (LAUNCH
            // SCREENSAVER, then the quit entries) where ES launched the
            // screensaver on its release (`ScreenSaverControls`)
            if config.is_mapped_to("select", input) {
                crate::app::guis::gui_menu::open_quick_access_menu();
                return true;
            }
        } else {
            if carousel
                && (config.is_mapped_like("left", input)
                    || config.is_mapped_like("right", input)
                    || config.is_mapped_like("up", input)
                    || config.is_mapped_like("down", input))
            {
                self.list_input(0);
            }
            let name = self.get_selected().get_name().to_owned();
            scripting::fire_event("system-select", &[&name, "input"]);
        }

        self.base.input_children(config, input)
    }

    fn update(&mut self, delta_time: i32) {
        // Batocera: a long press on Y selects a random system; on a
        // Batocera installation (Batocera 43.1), only with netplay on (X is
        // its lobby then), else it searches like a short press
        if self.y_button.is_long_pressed(delta_time) {
            let search = crate::core::installation::is_batocera() && !netplay::is_available();
            match Self::all_games().filter(|_| search) {
                Some(all) => Self::show_quick_search(all),
                None => {
                    if let Some(system) = SystemData::get_random_system() {
                        self.set_cursor_system(&system);
                    }
                }
            }
        }

        // upstream 44d7861a: a global value the selected system's extras
        // show changed (`{global:ip}`)
        self.update_extra_bindings(true);

        if let Some(control) = &self.control {
            control.with(|c| c.update(delta_time));
            self.sync_control();
        } else {
            self.list_update(delta_time);
        }
        // Not in ES: the deferred assets' next loading steps
        self.advance_assets();
        // Batocera themes: the selected system's extras play their
        // storyboards (ES's extras are static and never updated), and
        // those of the system left while they slide or fade out
        let kept = Some(self.extras_kept).filter(|&k| k >= 0 && k != self.list.cursor);
        for index in std::iter::once(self.list.cursor).chain(kept) {
            if let Some(entry) = self.list.entries.get(index as usize)
                && entry.data.activate_extras
            {
                for extra in &entry.data.background_extras {
                    extra.borrow_mut().update(delta_time);
                }
            }
        }
        for background in &self.static_backgrounds {
            background.borrow_mut().update(delta_time);
        }
        // GuiComponent::update
        self.base.update_self(delta_time);
        if let Some(game_count) = self.info_text_pending.take() {
            self.set_info_text(game_count);
        }
        // Batocera: the transition ended, the old system's extras hide
        if self.extras_transition_done.take() {
            self.hide_unselected_extras();
            // MiSTer's menu core: at rest again, the pictures of the next
            // steps
            self.name_next_pictures();
        }
        self.base.update_children(delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        if self.size() == 0 {
            return; // nothing to render
        }

        // ES quirk: the component's transform is applied before the
        // parent's (`getTransform() * parentTrans`).
        let trans = self.get_transform() * *parent_trans;

        let system_info_z_index = self.system_info.borrow().get_z_index();
        let (lo, hi) = if system_info_z_index < self.carousel.z_index {
            (system_info_z_index, self.carousel.z_index)
        } else {
            (self.carousel.z_index, system_info_z_index)
        };

        if self.batocera {
            // Batocera: no fade to black; the static backgrounds over the
            // lowest extras
            self.render_extras_batocera(&trans, f32::from(i16::MIN), lo);
            for background in &self.static_backgrounds {
                background.borrow_mut().render(&trans);
            }
        } else {
            self.render_extras(&trans, f32::from(i16::MIN), lo);
            self.render_fade(&trans);
        }

        if self.carousel.z_index > system_info_z_index {
            self.render_info_bar(&trans);
        } else {
            self.render_carousel(&trans);
        }

        if self.batocera {
            self.render_extras_batocera(&trans, lo, hi);
        } else {
            self.render_extras(&trans, lo, hi);
        }

        if self.carousel.z_index > system_info_z_index {
            self.render_carousel(&trans);
        } else {
            self.render_info_bar(&trans);
        }

        if self.batocera {
            self.render_extras_batocera(&trans, hi, f32::from(i16::MAX));
        } else {
            self.render_extras(&trans, hi, f32::from(i16::MAX));
        }

        // Not in ES: the first frame drew what shows; the other assets
        // load in the background
        if !self.assets_started {
            self.start_assets();
        }
    }

    // Batocera: the mouse (I8), see `mouse`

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

    fn on_action(&mut self, action: &str) -> bool {
        SystemView::on_action(self, action)
    }

    /// Degauss's hold shortcuts in the system view (see `hold_shortcuts`):
    /// RANDOM GAME is X's random system, SEARCH Y's search of every game,
    /// OPTIONS SELECT's quick access menu; RANDOM FAVORITE shows a
    /// favorite game. The game list's other shortcuts do nothing here.
    fn hold_shortcut(&mut self, shortcut: &str, run: bool) -> bool {
        match shortcut {
            "random" => {
                if run && let Some(system) = SystemData::get_random_system() {
                    self.set_cursor_system(&system);
                }
                true
            }
            "randomfavorite" => crate::app::views::hold_shortcuts::show_random_favorite(run),
            "search" => match Self::all_games() {
                Some(all) => {
                    if run {
                        Self::show_quick_search(all);
                    }
                    true
                }
                None => false,
            },
            "options" => {
                if run {
                    crate::app::guis::gui_menu::open_quick_access_menu();
                }
                true
            }
            _ => false,
        }
    }

    fn help_prompt_action(&mut self, button: &str) -> bool {
        self.prompt_action(button)
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        if crate::core::installation::is_batocera() {
            return self.batocera_help_prompts();
        }
        let mut prompts = Vec::new();
        prompts.extend(self.choose_prompt());
        prompts.push((
            crate::core::input_config::button_ok().to_owned(),
            "select".to_owned(),
        ));
        prompts.push(("x".to_owned(), "random".to_owned()));

        // Batocera shows no prompt for its QUICK ACCESS menu; ES's place
        // and button are kept for it
        if !ui_mode_controller::is_ui_mode_kid() {
            prompts.push(("select".to_owned(), "quick access".to_owned()));
        }

        prompts
    }

    fn get_help_style(&mut self) -> HelpStyle {
        let mut style = HelpStyle::new();
        style.apply_theme(
            &self.list.entries[self.list.cursor as usize]
                .object
                .get_theme(),
            "system",
        );
        style
    }
}

impl SystemView {
    /// Whether the control shows the systems by groups (`hasGroups()`).
    fn has_groups(&self) -> bool {
        self.control.as_ref().is_some_and(|c| c.grouped())
    }

    /// The carousel's prompt (`mCarousel.getHelpPrompts()`: a text list and
    /// a grid have none).
    fn choose_prompt(&self) -> Option<HelpPrompt> {
        if self.control.is_some() {
            return None;
        }
        Some(
            if self.carousel.r#type == CarouselType::Vertical
                || self.carousel.r#type == CarouselType::VerticalWheel
            {
                ("up/down".to_owned(), "choose".to_owned())
            } else {
                ("left/right".to_owned(), "choose".to_owned())
            },
        )
    }

    /// Batocera's `SystemView::getHelpPrompts` (a Batocera installation):
    /// CHOOSE, SELECT, RANDOM on X, SEARCH on Y with the all-games
    /// collection, NAVIGATION BAR on Batocera's literal `b` (dropped as a
    /// duplicate where `b` confirms, as in Batocera; none for a grid with
    /// groups, upstream cc7327e3) and FILES on F1 in
    /// the full UI; no prompt for the QUICK ACCESS menu. With netplay on,
    /// NETPLAY on X and SEARCH/RANDOM on Y instead.
    fn batocera_help_prompts(&self) -> Vec<HelpPrompt> {
        let mut prompts = Vec::from_iter(self.choose_prompt());
        prompts.push((
            crate::core::input_config::button_ok().to_owned(),
            "select".to_owned(),
        ));
        if netplay::is_available() {
            prompts.push(("x".to_owned(), "netplay".to_owned()));
            // QUICK
            prompts.push(("y".to_owned(), format!("{}/{}", tr("search"), tr("random"))));
        } else {
            prompts.push(("x".to_owned(), "random".to_owned()));
            if Self::all_games().is_some() {
                prompts.push(("y".to_owned(), "search".to_owned()));
            }
        }
        if system_data::is_manufacturer_supported() && !self.has_groups() {
            prompts.push(("b".to_owned(), "navigation bar".to_owned()));
        }
        if ui_mode_controller::is_ui_mode_full() {
            prompts.push(("F1".to_owned(), "files".to_owned()));
        }
        prompts
    }
}

/// Batocera's `Math::easeOutQuint`: reaches 1 a little early (it eases
/// towards 1.01).
fn batocera_ease_out_quint(t: f32) -> f32 {
    let f = math::lerp(0.0, 1.01, (1.0 - (1.0 - f64::from(t)).powi(5)) as f32);
    if f >= 1.0 { 1.0 } else { f }
}

/// Batocera's `Math::easeOutCubic` (towards 1.01 too).
fn batocera_ease_out_cubic(t: f32) -> f32 {
    let f = math::lerp(0.0, 1.01, (1.0 - (1.0 - f64::from(t)).powi(3)) as f32);
    if f >= 1.0 { 1.0 } else { f }
}

/// Batocera's `getValue` of an extra of `kind`: an image's or video's
/// path, a text's text.
fn extra_value(extra: &dyn GuiComponent, kind: ExtraKind) -> Cow<'_, str> {
    let any = extra.as_any();
    match kind {
        ExtraKind::Image => match any.downcast_ref::<ImageComponent>() {
            Some(image) => Cow::Borrowed(image.value()),
            None => Cow::Owned(extra.get_value()),
        },
        ExtraKind::Video => match any.downcast_ref::<VideoComponent>() {
            Some(video) => Cow::Borrowed(video.value()),
            None => Cow::Borrowed(""),
        },
        ExtraKind::Text => match any.downcast_ref::<TextComponent>() {
            Some(text) => Cow::Borrowed(text.text()),
            None => Cow::Owned(extra.get_value()),
        },
        ExtraKind::Other => Cow::Borrowed(""),
    }
}

/// Whether extras of kinds `a` and `b` are compared during a cross-fade:
/// images and videos by path, texts by text.
fn same_values(a: ExtraKind, b: ExtraKind) -> bool {
    match a {
        ExtraKind::Image | ExtraKind::Video => matches!(b, ExtraKind::Image | ExtraKind::Video),
        ExtraKind::Text => b == ExtraKind::Text,
        ExtraKind::Other => false,
    }
}

/// Draws `extra` with its opacity times `factor` (Batocera's
/// `setOpacity(factor * opacity)`, truncated), then restores it.
fn render_with_opacity(extra: &mut dyn GuiComponent, trans: &Transform, factor: f32) {
    let opacity = extra.get_opacity();
    extra.set_opacity((factor * f32::from(opacity)) as u8);
    extra.render(trans);
    extra.set_opacity(opacity);
}

/// A tiled image covering the screen from its corner (a pattern
/// background): Batocera never fades it out from under the new system's.
fn is_full_screen_tile(extra: &dyn GuiComponent, screen_w: f32, screen_h: f32) -> bool {
    extra
        .as_any()
        .downcast_ref::<ImageComponent>()
        .is_some_and(|image| {
            image.is_tiled()
                && image.get_position() == Vec3::ZERO
                && image.get_size() == Vec2::new(screen_w, screen_h)
        })
}

/// Batocera's `Renderer::isVisibleOnScreen(getScreenRect(trans, size))`
/// with the screen as the clip: whether the rectangle of `size` at
/// `trans`, rounded, overlaps the screen.
fn is_on_screen(trans: &Transform, size: Vec2) -> bool {
    let t = trans.translation();
    let (x, y) = (math::round(t.x) as i32, math::round(t.y) as i32);
    let w = math::round(size.x * trans.m[0]) as i32;
    let h = math::round(size.y * trans.m[5]) as i32;
    let (sw, sh) = (renderer::get_screen_width(), renderer::get_screen_height());
    if (w > 0 && x + w <= 0) || (h > 0 && y + h <= 0) || x == sw || y == sh {
        return false;
    }
    // rectOverlap, ranges inclusive
    let in_range = |v: i32, min: i32, max: i32| v >= min && v <= max;
    (in_range(x, 0, sw) || in_range(0, x, x + w)) && (in_range(y, 0, sh) || in_range(0, y, y + h))
}

/// Batocera's `loadExtras`: the `video` extras whose path is `{random}`
/// play the system's game videos, those with a `.m3u` path its list. The
/// lists are read when the system is first selected.
fn set_video_playlists(extras: &[ComponentRef], system: &SystemDataRef) {
    for extra in extras {
        let mut extra = extra.borrow_mut();
        let Some(video) = extra.as_any_mut().downcast_mut::<VideoComponent>() else {
            continue;
        };
        let path = video.themed_path();
        let playlist: Box<dyn VideoPlaylist> = if path.starts_with("{random") {
            Box::new(SystemRandomPlaylist::video(system.clone()))
        } else if file_system_util::get_extension(path).to_lowercase() == ".m3u" {
            Box::new(M3uVideoPlaylist::new(path))
        } else {
            continue;
        };
        video.set_playlist(Some(playlist));
    }
}

#[cfg(test)]
thread_local! {
    /// The times [`SystemView::preload_extra_neighbours`] ran.
    static PRELOAD_PASSES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::views::view_controller::test_util::*;

    fn theme(carousel: &str) -> String {
        format!(
            "<theme><formatVersion>6</formatVersion><view name=\"system\">\
             <carousel name=\"systemcarousel\">{carousel}</carousel>\
             <image name=\"bg\" extra=\"true\"><path>./bg.png</path><zIndex>5</zIndex></image>\
             <image name=\"fg\" extra=\"true\"><path>./fg.png</path><zIndex>3</zIndex></image>\
             </view></theme>"
        )
    }

    fn names(v: &SystemView) -> Vec<String> {
        v.entries().iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn defaults_and_text_logos_for_visible_systems() {
        let env = setup();
        add_system(&env, "nes", &["a.nes", "b.nes"]);
        add_system(&env, "empty", &[]);
        add_system(&env, "snes", &["c.nes"]);
        let v = SystemView::new();
        assert_eq!(names(&v), ["nes", "snes"]);

        let c = v.carousel();
        assert_eq!(c.r#type, CarouselType::Horizontal);
        assert_eq!(c.size, Vec2::new(1280.0, 0.2325 * 720.0));
        assert_eq!(c.pos, Vec2::new(0.0, 0.5 * (720.0 - 0.2325 * 720.0)));
        assert_eq!(c.logo_size, Vec2::new(320.0, 0.155 * 720.0));
        assert_eq!(c.max_logo_count, 3);
        assert_eq!(c.z_index, 40.0);

        let info = v.system_info().borrow();
        assert_eq!(info.get_position().y, c.pos.y + c.size.y - 0.2);
        assert_eq!(info.get_z_index(), 50.0);

        let logo = v.entries()[0].data.logo.as_ref().unwrap().borrow();
        let text = logo.as_any().downcast_ref::<TextComponent>().unwrap();
        assert_eq!(text.text(), "nes");
        assert_eq!(logo.get_origin(), Vec2::new(0.5, 0.5));
        assert_eq!(
            logo.get_position(),
            Vec3::new(160.0, 0.155 * 720.0 / 2.0, 0.0)
        );
    }

    /// Batocera's mouse on the system view: the wheel moves one system a
    /// notch, a drag of the carousel follows the pointer, and the theme's
    /// actions move the selection.
    #[test]
    fn the_mouse_and_the_actions_move_the_carousel() {
        let env = setup();
        for name in ["nes", "snes", "md"] {
            add_system(&env, name, &["a.nes"]);
        }
        let mut v = SystemView::new();
        let selected = |v: &SystemView| v.get_selected_system().get_name().to_owned();
        assert_eq!(selected(&v), "nes");
        assert!(v.on_mouse_wheel(-1));
        assert_eq!(selected(&v), "snes");
        assert!(v.on_mouse_wheel(1));
        assert_eq!(selected(&v), "nes");

        // pressed, dragged left by a logo's width (three logos): the next
        // system
        assert_eq!(v.on_mouse_click(1, true, 640, 360), Some(true));
        v.on_mouse_move(640 - 427, 360);
        assert_eq!(selected(&v), "snes");
        assert_eq!(v.on_mouse_click(1, false, 640 - 427, 360), Some(true));
        assert!(!crate::core::mouse::has_mouse_capture(v.id()));

        assert!(v.on_action("next"));
        assert_eq!(selected(&v), "md");
        assert!(v.on_action("prev"));
        assert_eq!(selected(&v), "snes");
        assert!(!v.on_action("bogus"));
    }

    #[test]
    fn batocera_logo_pos_places_the_carousel_logos() {
        let env = setup();
        // minimal's carousel: logos at the top of the carousel (y 0), x as
        // ES computes it (-1)
        let carousel = "<type>horizontal</type><pos>0 0.41</pos><size>1 0.3925</size>\
             <logoSize>0.25 0.155</logoSize><logoPos>-1 0</logoPos>";
        env.write(
            "nes/theme.xml",
            &format!(
                "<theme><formatVersion>7</formatVersion><view name=\"system\">\
                 <carousel name=\"systemcarousel\">{carousel}</carousel></view></theme>"
            ),
        );
        add_system(&env, "nes", &["a.nes"]);
        let v = SystemView::new();
        assert_eq!(v.carousel().logo_pos, Vec2::new(-1280.0, 0.0));
        let (_, x_off, y_off) = v.carousel_layout();
        assert_eq!(x_off, (1280.0 - 320.0) / 2.0);
        assert_eq!(y_off, 0.0);

        // ES has no such property: a RetroPie theme centers the logos
        env.write(
            "nes/theme.xml",
            &theme("<type>horizontal</type><size>1 0.3925</size>"),
        );
        crate::core::theme_data::clear_dialect_cache();
        system_data::system_vector()[0].load_theme();
        let v = SystemView::new();
        assert_eq!(v.carousel().logo_pos, Vec2::new(-1.0, -1.0));
        let (_, _, y_off) = v.carousel_layout();
        assert_eq!(y_off, (282.6 - 111.6) / 2.0);
    }

    #[test]
    fn carousel_layout_for_each_type() {
        let env = setup();
        for (ty, alignment) in [
            ("horizontal", "top"),
            ("vertical", "left"),
            ("vertical_wheel", "right"),
            ("horizontal_wheel", "bottom"),
        ] {
            env.write(
                "nes/theme.xml",
                &theme(&format!(
                    "<type>{ty}</type><size>0.5 0.8</size><pos>0.25 0.1</pos>\
                     <logoSize>0.2 0.1</logoSize><maxLogoCount>4</maxLogoCount>\
                     <logoAlignment>{alignment}</logoAlignment><zIndex>60</zIndex>"
                )),
            );
            crate::app::system_data::with_system_vector(Vec::clear);
            add_system(&env, "nes", &["a.nes"]);
            let v = SystemView::new();
            let c = *v.carousel();
            assert_eq!(c.size, Vec2::new(640.0, 576.0));
            assert_eq!(c.pos, Vec2::new(320.0, 72.0));
            assert_eq!(c.z_index, 60.0);
            let (spacing, x_off, y_off) = v.carousel_layout();
            match ty {
                "horizontal" => {
                    assert_eq!(c.r#type, CarouselType::Horizontal);
                    assert_eq!(spacing, Vec2::new((640.0 - 256.0 * 4.0) / 4.0 + 256.0, 0.0));
                    assert_eq!(x_off, (640.0 - 256.0) / 2.0);
                    assert_eq!(y_off, 72.0 / 10.0);
                }
                "vertical" => {
                    assert_eq!(c.r#type, CarouselType::Vertical);
                    assert_eq!(spacing, Vec2::new(0.0, (576.0 - 72.0 * 4.0) / 4.0 + 72.0));
                    assert_eq!(y_off, (576.0 - 72.0) / 2.0);
                    assert_eq!(x_off, 256.0 / 10.0);
                }
                "vertical_wheel" => {
                    assert_eq!(c.r#type, CarouselType::VerticalWheel);
                    // ES quirk: no spacing on the wheels
                    assert_eq!(spacing, Vec2::ZERO);
                    assert_eq!(x_off, 640.0 - 256.0 * 1.1);
                }
                _ => {
                    assert_eq!(c.r#type, CarouselType::HorizontalWheel);
                    assert_eq!(spacing, Vec2::ZERO);
                    assert_eq!(y_off, 576.0 - 72.0 * 1.1);
                }
            }
            // the background extras, sorted by z-index
            let z: Vec<f32> = v.entries()[0]
                .data
                .background_extras
                .iter()
                .map(|e| e.borrow().get_z_index())
                .collect();
            assert_eq!(z, [3.0, 5.0]);
        }
    }

    #[test]
    fn cursor_changes_animate_the_carousel_and_the_info_bar() {
        let env = setup();
        add_system(&env, "nes", &["a.nes", "b.nes"]);
        add_system(&env, "snes", &["c.nes"]);
        add_system(&env, "retropie", &["d.nes"]);
        let mut v = SystemView::new();
        let config = keyboard();

        // right: slide to the next system
        assert!(v.input(&config, key("right", 1)));
        assert_eq!(v.list.cursor, 1);
        v.input(&config, key("right", 0));
        v.update(250);
        assert_eq!(v.cam_offset(), 0.875);
        assert_eq!(v.extras_cam_offset(), 0.875);
        // the info bar faded out after 150 ms and got its new text
        assert_eq!(v.system_info().borrow().text(), "1 GAME AVAILABLE");
        v.update(250);
        assert_eq!(v.cam_offset(), 1.0);

        // left twice: from 0 the shortest way to the last one wraps around
        v.input(&config, key("left", 1));
        v.input(&config, key("left", 0));
        v.update(500);
        assert_eq!(v.cam_offset(), 0.0);
        v.input(&config, key("left", 1));
        v.input(&config, key("left", 0));
        assert_eq!(v.list.cursor, 2);
        v.update(250);
        // lerp(0, -1, 0.875) wrapped into [0, 3)
        assert_eq!(v.cam_offset(), 3.0 - 0.875);
        v.update(250);
        assert_eq!(v.cam_offset(), 2.0);
        assert_eq!(v.system_info().borrow().text(), "CONFIGURATION");

        // up / down do nothing on a horizontal carousel (ES; Batocera's
        // QuickSystemSelect makes them fast moves)
        settings::set_bool("QuickSystemSelect", false);
        assert!(!v.input(&config, key("up", 1)));
        settings::set_bool("QuickSystemSelect", true);
        // the info bar fades back in after 2 s
        v.update(2000);
        v.update(300);
        assert_eq!(v.system_info().borrow().get_opacity(), 255);
    }

    #[test]
    fn the_lowest_extras_of_a_slide_are_a_camera_group() {
        use crate::core::renderer::{PageLayout, pages::spy};
        let env = setup();
        settings::set_string("TransitionStyle", "slide");
        settings::set_bool("AsyncImages", false);
        for (system, games) in [
            ("nes", &["a.nes", "b.nes"][..]),
            ("snes", &["c.nes"]),
            ("retropie", &["d.nes"]),
        ] {
            env.write(
                &format!("{system}/theme.xml"),
                &theme("<type>horizontal</type>"),
            );
            write_png(&env, &format!("{system}/bg.png"), 4, 4);
            write_png(&env, &format!("{system}/fg.png"), 4, 4);
            add_system(&env, system, games);
        }
        // (the view takes the screen's size)
        let groups = spy::install(1280, 720);
        let mut v = SystemView::new();
        v.on_show();
        let config = keyboard();
        let frame = |v: &mut SystemView| {
            v.render(&Transform::IDENTITY);
            renderer::swap_buffers();
            groups.borrow_mut().pop().unwrap()
        };
        // still: none
        assert!(frame(&mut v).is_none());
        assert!(v.input(&config, key("right", 1)));
        v.input(&config, key("right", 0));
        v.update(250);
        // systems 0 and 1 side by side, the screen 87.5 % of the way
        let (spec, start, _) = frame(&mut v).unwrap();
        assert_eq!(spec.layout, PageLayout::Wide);
        assert_eq!(spec.camera, Vec2::new(1280.0 * 0.875, 0.0));
        assert_eq!(spec.key, 1 << 56 | 1 << 48 | 1);
        assert_eq!(start, 0);
        // the move ended: none
        v.update(250);
        assert!(frame(&mut v).is_none());
        // the other way round the end: systems 2 and 0
        v.input(&config, key("left", 1));
        v.input(&config, key("left", 0));
        v.update(500);
        v.input(&config, key("left", 1));
        v.input(&config, key("left", 0));
        v.update(250);
        let (spec, _, _) = frame(&mut v).unwrap();
        assert_eq!(spec.key, 1 << 56 | 1 << 48 | 2 << 24);
        assert!((spec.camera.x - 1280.0 * 0.125).abs() < 0.01);
        v.update(250);
        // the fade style has no camera
        settings::set_string("TransitionStyle", "fade");
        v.input(&config, key("right", 1));
        v.input(&config, key("right", 0));
        v.update(100);
        assert!(frame(&mut v).is_none());
        drop(renderer::deinit());
    }

    /// At rest, the page of the next move to the right, then of the one
    /// to the left, then none: the same page as the move's (`format`: the
    /// themes' format version, 7 for Batocera's).
    fn the_extras_at_rest_record_the_pages_of_the_next_moves(format: u32) {
        use crate::core::renderer::pages::{common_prefix, spy};
        let env = setup();
        settings::set_string("TransitionStyle", "slide");
        settings::set_bool("AsyncImages", false);
        for (system, games) in [
            ("nes", &["a.nes", "b.nes"][..]),
            ("snes", &["c.nes"]),
            ("retropie", &["d.nes"]),
        ] {
            let xml = theme("<type>horizontal</type>").replace(
                "<formatVersion>6</formatVersion>",
                &format!("<formatVersion>{format}</formatVersion>"),
            );
            env.write(&format!("{system}/theme.xml"), &xml);
            write_png(&env, &format!("{system}/bg.png"), 4, 4);
            write_png(&env, &format!("{system}/fg.png"), 4, 4);
            add_system(&env, system, games);
        }
        let ready = spy::Ready::default();
        let (groups, lists) = spy::install_ahead(1280, 720, 2, &ready);
        let mut v = SystemView::new();
        v.on_show();
        let config = keyboard();
        let frame = |v: &mut SystemView| {
            v.render(&Transform::IDENTITY);
            renderer::swap_buffers();
            let list = lists.borrow_mut().pop().unwrap();
            groups.borrow_mut().pop().unwrap().map(|g| (g.0, list))
        };
        let page_key = |a: u64, b: u64| 1 << 56 | 1 << 48 | a << 24 | b;
        // the move to the right: systems 0 and 1, the camera on the first
        let (spec, rest) = frame(&mut v).unwrap();
        assert!(spec.ahead);
        assert_eq!(
            (spec.key, spec.camera),
            (page_key(0, 1), Vec2::new(0.0, 0.0))
        );
        assert!(!rest.cmds().is_empty());
        // ready: the move to the left, systems 2 and 0, the camera on the
        // second
        ready.borrow_mut().push(page_key(0, 1));
        frame(&mut v);
        let (spec, _) = frame(&mut v).unwrap();
        assert!(spec.ahead);
        assert_eq!(
            (spec.key, spec.camera),
            (page_key(2, 0), Vec2::new(1280.0, 0.0))
        );
        // both ready: none
        ready.borrow_mut().push(page_key(2, 0));
        frame(&mut v);
        assert!(frame(&mut v).is_none());
        // the move to the right draws the page drawn at rest
        assert!(v.input(&config, key("right", 1)));
        v.input(&config, key("right", 0));
        v.update(100);
        let (spec, moving) = frame(&mut v).unwrap();
        assert!(!spec.ahead && spec.key == page_key(0, 1));
        assert_eq!(common_prefix(&rest, &moving), rest.cmds().len());
        assert_eq!(moving.cmds().len(), rest.cmds().len());
        drop(renderer::deinit());
    }

    #[test]
    fn the_extras_at_rest_record_the_pages_of_the_next_moves_retropie() {
        the_extras_at_rest_record_the_pages_of_the_next_moves(6);
    }

    #[test]
    fn the_extras_at_rest_record_the_pages_of_the_next_moves_batocera() {
        the_extras_at_rest_record_the_pages_of_the_next_moves(7);
    }

    #[test]
    fn screen_reader_says_the_system_shown_and_stopped_on() {
        use crate::core::text_to_speech::test_support as tts;
        let env = setup();
        add_system(&env, "nes", &["a.nes"]);
        add_system(&env, "snes", &["c.nes"]);
        let mut v = SystemView::new();
        let config = keyboard();
        let full_names: Vec<String> = v
            .entries()
            .iter()
            .map(|e| e.object.get_full_name().to_owned())
            .collect();
        tts::start(None);
        v.on_show();
        assert_eq!(tts::take_spoken(), [(full_names[0].clone(), false)]);
        v.input(&config, key("right", 1));
        v.input(&config, key("right", 0));
        assert_eq!(tts::take_spoken(), [(full_names[1].clone(), false)]);
        tts::finish();
        v.on_show();
        assert!(tts::take_spoken().is_empty());
    }

    #[test]
    fn the_selected_system_changes_the_music_playlist() {
        let env = setup();
        add_system(&env, "nes", &["a.nes"]);
        add_system(&env, "snes", &["c.nes"]);
        let _music = Music::install(&["snes"]);
        settings::set_bool("audio.persystem", true);
        let mut v = SystemView::new();
        let config = keyboard();
        v.select_index(0);
        assert_eq!(Music::playing(), None);
        v.input(&config, key("right", 1));
        v.input(&config, key("right", 0));
        assert_eq!(Music::playing().as_deref(), Some("snes"));

        // no music between deinit and resume_music (a game runs)
        audio_manager::deinit();
        v.input(&config, key("left", 1));
        v.input(&config, key("left", 0));
        v.input(&config, key("right", 1));
        v.input(&config, key("right", 0));
        assert_eq!(Music::playing(), None);
    }

    #[test]
    fn instant_transition_without_moving_carousel() {
        let env = setup();
        settings::set_string("TransitionStyle", "instant");
        settings::set_bool("MoveCarousel", false);
        add_system(&env, "nes", &["a.nes", "b.nes"]);
        add_system(&env, "snes", &["c.nes"]);
        let mut v = SystemView::new();
        v.input(&keyboard(), key("right", 1));
        v.update(1);
        assert_eq!(v.cam_offset(), 1.0);
        assert_eq!(v.extras_cam_offset(), 1.0);
        // the info bar is updated within 10 ms
        v.update(10);
        assert_eq!(v.system_info().borrow().text(), "1 GAME AVAILABLE");

        // ES bug fixed: left then right in the same frame: the carousel
        // stays on the selected system instead of moving to the other one
        v.input(&keyboard(), key("right", 0));
        v.update(1000);
        assert_eq!(v.cam_offset(), 1.0);
        v.input(&keyboard(), key("left", 1));
        v.input(&keyboard(), key("left", 0));
        v.input(&keyboard(), key("right", 1));
        v.input(&keyboard(), key("right", 0));
        v.update(1000);
        assert_eq!(v.cam_offset(), 1.0);
        assert_eq!(v.extras_cam_offset(), 1.0);
    }

    #[test]
    fn help_prompts_and_go_to_system() {
        let env = setup();
        env.write("nes/theme.xml", &theme("<type>vertical</type>"));
        let nes = add_system(&env, "nes", &["a.nes"]);
        let snes = add_system(&env, "snes", &["c.nes"]);
        let mut v = SystemView::new();
        let buttons: Vec<String> = v.get_help_prompts().into_iter().map(|p| p.0).collect();
        assert_eq!(buttons, ["up/down", "a", "x", "select"]);
        assert!(v.input(&keyboard(), key("down", 1)));
        assert!(Rc::ptr_eq(&v.get_selected_system(), &snes));

        v.go_to_system(&nes, false);
        assert!(Rc::ptr_eq(&v.get_selected_system(), &nes));
        // ES bug fixed: the camera is still on nes, but the carousel
        // animation heading for snes is replaced (ES kept it, and the
        // non-animated goToSystem finished it: the carousel showed snes with
        // nes selected)
        assert_eq!(v.cam_offset(), 0.0);
        assert_eq!(v.extras_cam_offset(), 0.0);
        assert!(!v.base.is_animation_playing(0));

        // render: the carousel background then the logos, clipped
        v.on_show();
        v.render(&Transform::IDENTITY);
        assert!(!env.rec.frame().is_empty());
    }

    // Batocera --------------------------------------------------------------

    #[test]
    fn batocera_installation_help_prompts() {
        let env = setup();
        crate::core::installation::set_batocera_for_test(true);
        env.write("nes/theme.xml", &theme("<type>vertical</type>"));
        add_system(&env, "nes", &["a.nes"]);
        let mut v = SystemView::new();
        // Batocera's: no QUICK ACCESS prompt, FILES on F1 in the full UI;
        // `b` confirms there
        assert_eq!(
            v.get_help_prompts(),
            [
                ("up/down".to_owned(), "choose".to_owned()),
                ("b".to_owned(), "select".to_owned()),
                ("x".to_owned(), "random".to_owned()),
                ("F1".to_owned(), "files".to_owned()),
            ]
        );
        settings::set_bool("ForceKiosk", true);
        let buttons: Vec<String> = v.get_help_prompts().into_iter().map(|p| p.0).collect();
        assert_eq!(buttons, ["up/down", "b", "x"]);
        settings::set_bool("ForceKiosk", false);

        // a click on the prompts (I8): X RANDOM has no action in
        // Batocera (review W2-10), a prompt not shown none either
        let cursor = v.list.cursor;
        assert!(!GuiComponent::help_prompt_action(&mut v, "x"));
        assert!(!GuiComponent::help_prompt_action(&mut v, "y"));
        assert_eq!(v.list.cursor, cursor);
    }

    #[test]
    fn batocera_installation_netplay() {
        use crate::app::api_system::{NOT_CONNECTED, runner};
        use crate::app::guis::gui_settings::test_util::{clear_stack, top_is};
        use crate::app::system_data::SystemEnvironmentData;

        let env = setup();
        env.write("nes/theme.xml", &theme("<type>vertical</type>"));
        env.write("nes/a.nes", "");
        let nes = SystemData::new(
            "nes",
            "nes full",
            Rc::new(SystemEnvironmentData {
                start_path: format!("{}/nes", env.roms),
                search_extensions: vec![".nes".to_owned()],
                launch_command: "emulatorlauncher %ROM% %NETPLAY%".to_owned(),
                ..SystemEnvironmentData::default()
            }),
            "nes",
            false,
        );
        system_data::with_system_vector(|v| v.push(nes));
        crate::core::installation::set_batocera_for_test(true);
        crate::core::system_conf::set("global.netplay", "1");
        let mut v = SystemView::new();
        // NETPLAY on X, SEARCH/RANDOM on Y
        assert_eq!(
            v.get_help_prompts(),
            [
                ("up/down".to_owned(), "choose".to_owned()),
                ("b".to_owned(), "select".to_owned()),
                ("x".to_owned(), "netplay".to_owned()),
                ("y".to_owned(), "search/random".to_owned()),
                ("F1".to_owned(), "files".to_owned()),
            ]
        );

        // X: the lobby, here without an address
        runner::reset();
        runner::set_ip_address(NOT_CONNECTED);
        clear_stack();
        assert!(v.input(&keyboard(), key("x", 1)));
        window::flush_deferred();
        assert!(top_is::<GuiMsgBox>());
        clear_stack();
        // a theme's `netplay` action too
        assert!(v.on_action("netplay"));
        window::flush_deferred();
        assert!(top_is::<GuiMsgBox>());
        clear_stack();

        // netplay off: X is RANDOM again, `netplay` does nothing
        crate::core::system_conf::set("global.netplay", "0");
        let buttons: Vec<String> = v.get_help_prompts().into_iter().map(|p| p.1).collect();
        assert_eq!(buttons, ["choose", "select", "random", "files"]);
        assert!(v.on_action("netplay"));
        window::flush_deferred();
        assert!(window::peek_gui().is_none());

        // elsewhere than on a Batocera installation: unknown action
        crate::core::installation::set_batocera_for_test(false);
        assert!(!v.on_action("netplay"));
        runner::reset();
    }

    #[test]
    fn transition_style_of_the_system_view() {
        let _env = setup();
        for (style, theme, expected) in [
            ("auto", "", "slide"),
            ("", "", "slide"),
            ("auto", "fade", "fade"),
            ("auto", "fade & slide", "fade"),
            ("auto", "instant", "instant"),
            ("auto", "bogus", "slide"),
            ("fade & slide", "", "fade"),
            ("fade", "slide", "fade"),
            ("instant", "", "instant"),
        ] {
            settings::set_string("TransitionStyle", style);
            assert_eq!(
                system_view_transition_style(theme),
                expected,
                "{style} {theme}"
            );
        }
    }

    #[test]
    fn select_opens_the_quick_access_menu() {
        let env = setup();
        add_system(&env, "nes", &["a.nes"]);
        let mut v = SystemView::new();
        let stack = window::get_gui_stack_size();
        assert!(v.input(&keyboard(), key("select", 1)));
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        let top = window::peek_gui().unwrap();
        {
            let top = top.borrow();
            let s = top.as_any().downcast_ref::<GuiSettings>().unwrap();
            assert_eq!(s.menu().borrow().title().borrow().text(), "QUICK ACCESS");
        }
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
    }

    #[test]
    fn batocera_extras_are_bound_and_shown_with_their_system() {
        let env = setup();
        let theme = "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <text name=\"label\" extra=\"true\"><text>{system:name}</text></text>\
             </view></theme>";
        env.write("nes/theme.xml", theme);
        env.write("snes/theme.xml", theme);
        add_system(&env, "nes", &["a.nes"]);
        add_system(&env, "snes", &["a.nes"]);
        let mut v = SystemView::new();
        assert!(v.list.entries.iter().all(|e| e.data.activate_extras));
        assert_eq!(v.list.entries[0].data.bound_extras.len(), 1);
        let label = |v: &SystemView, i: usize| {
            let extra = v.list.entries[i].data.background_extras[0].clone();
            let extra = extra.borrow();
            extra
                .as_any()
                .downcast_ref::<TextComponent>()
                .unwrap()
                .text()
                .to_owned()
        };
        v.on_show();
        assert!(v.input(&keyboard(), key("right", 1)));
        v.input(&keyboard(), key("right", 0));
        // the selected system's extras resolve its bindings
        assert_eq!(label(&v, 1), "snes");
        v.update(16);
        // upstream 44d7861a: a changed global value binds them again
        assert!(!v.list.entries[1].data.bound_extras.is_stale());
        crate::core::components::theme_ext::global_ip::bump_for_test();
        assert!(v.list.entries[1].data.bound_extras.is_stale());
        v.update(16);
        assert!(!v.list.entries[1].data.bound_extras.is_stale());
        v.on_hide();
    }

    /// The video extra `i` of system `entry`.
    fn video_extra(
        v: &SystemView,
        entry: usize,
        i: usize,
    ) -> std::cell::RefMut<'_, VideoComponent> {
        std::cell::RefMut::map(
            v.list.entries[entry].data.background_extras[i].borrow_mut(),
            |c| c.as_any_mut().downcast_mut::<VideoComponent>().unwrap(),
        )
    }

    /// Whether the player of a video extra was asked to play (it decodes).
    fn decoding(v: &SystemView, entry: usize, i: usize) -> bool {
        let c = video_extra(v, entry, i);
        !c.video().video_path().is_empty() && c.v.playing_video_path == c.video().video_path()
    }

    #[test]
    fn batocera_video_extras_play_for_the_selected_system_only() {
        let env = setup();
        // the playback logic, whatever player the build has
        let _starts = crate::core::video::NullPlayerStarts::new();
        // NeoGeo's console video
        let theme = "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <video name=\"console\" extra=\"true\"><path>./system.mp4</path>\
             <pos>0.5 0.17</pos><size>0.475 0.62</size><zIndex>-100</zIndex></video>\
             </view></theme>";
        for system in ["nes", "snes", "md"] {
            env.write(&format!("{system}/theme.xml"), theme);
            env.write(&format!("{system}/system.mp4"), "");
            add_system(&env, system, &["a.nes"]);
        }
        let mut v = SystemView::new();
        assert_eq!(
            video_extra(&v, 1, 0).video().video_path(),
            format!("{}/snes/system.mp4", env.roms)
        );
        // nothing decodes before the view shows
        assert!((0..3).all(|i| !decoding(&v, i, 0)));
        v.on_show();
        assert!(decoding(&v, 0, 0));
        assert!(!decoding(&v, 1, 0) && !decoding(&v, 2, 0));

        // the selection moves: the new system's video decodes, the old
        // one's until the transition ends (Batocera: it slides out)
        assert!(v.input(&keyboard(), key("right", 1)));
        v.input(&keyboard(), key("right", 0));
        v.update(16);
        assert!(decoding(&v, 1, 0) && decoding(&v, 0, 0));
        assert!(!decoding(&v, 2, 0));
        v.update(600);
        v.update(16);
        assert!(decoding(&v, 1, 0));
        assert!(!decoding(&v, 0, 0) && !decoding(&v, 2, 0));

        // under a menu, under the screensaver and hidden: stopped (the
        // null player cannot pause), back on top: playing again
        v.top_window(false);
        assert!(!decoding(&v, 1, 0));
        v.top_window(true);
        assert!(decoding(&v, 1, 0));
        v.on_screen_saver_activate();
        assert!(!decoding(&v, 1, 0));
        v.on_screen_saver_deactivate();
        assert!(decoding(&v, 1, 0));
        v.on_hide();
        assert!((0..3).all(|i| !decoding(&v, i, 0)));
    }

    #[test]
    fn batocera_video_extras_wait_while_the_carousel_moves_fast() {
        let env = setup();
        let _starts = crate::core::video::NullPlayerStarts::new();
        let theme = "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <video name=\"console\" extra=\"true\"><path>./system.mp4</path></video>\
             </view></theme>";
        let names = ["a", "b", "c", "d", "e", "f"];
        for system in names {
            env.write(&format!("{system}/theme.xml"), theme);
            env.write(&format!("{system}/system.mp4"), "");
            add_system(&env, system, &["a.nes"]);
        }
        let mut v = SystemView::new();
        v.on_show();
        // a press: the next system's video at once
        assert!(v.input(&keyboard(), key("right", 1)));
        assert!(decoding(&v, 1, 0));
        // held past the first scroll tier: no video while it moves
        for _ in 0..40 {
            v.update(16);
        }
        let cursor = v.list.cursor as usize;
        assert!(cursor > 1);
        assert!((0..names.len()).all(|i| !decoding(&v, i, 0)));
        // released: the system it stopped on
        v.input(&keyboard(), key("right", 0));
        assert!(decoding(&v, cursor, 0));
        v.on_hide();
    }

    /// The neighbours' image extras are queued once the cursor settles,
    /// not at each system passed while it moves fast.
    #[test]
    fn batocera_neighbour_extras_are_preloaded_once_the_cursor_settles() {
        let env = setup();
        let theme = "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <image name=\"layer\" extra=\"true\"><path>./layer.png</path></image>\
             </view></theme>";
        let names = ["a", "b", "c", "d", "e", "f"];
        for system in names {
            env.write(&format!("{system}/theme.xml"), theme);
            add_system(&env, system, &["a.nes"]);
        }
        let passes = || PRELOAD_PASSES.with(std::cell::Cell::get);
        let mut v = SystemView::new();
        v.on_show();
        let shown = passes();
        assert!(shown > 0);
        // a press: the next system's neighbours at once
        assert!(v.input(&keyboard(), key("right", 1)));
        assert_eq!(passes(), shown + 1);
        // held past the first scroll tier: none while it moves fast
        for _ in 0..40 {
            v.update(16);
        }
        let (held, cursor) = (passes(), v.list.cursor);
        for _ in 0..20 {
            v.update(16);
        }
        assert_ne!(v.list.cursor, cursor);
        assert_eq!(passes(), held);
        // released: once, for the system it stopped on
        v.input(&keyboard(), key("right", 0));
        assert_eq!(passes(), held + 1);
        v.on_hide();
    }

    #[test]
    fn batocera_random_and_m3u_video_extras() {
        let env = setup();
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><video>./videos/a.mp4</video></game></gameList>",
        );
        env.write("nes/videos/a.mp4", "");
        env.write("nes/1.mp4", "");
        env.write("nes/list.m3u", "1.mp4\n");
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <video name=\"random\" extra=\"true\"><path>{random}</path></video>\
             <video name=\"list\" extra=\"true\"><path>./list.m3u</path></video>\
             </view></theme>",
        );
        add_system(&env, "nes", &["a.nes"]);
        let mut v = SystemView::new();
        // the lists are read when the system shows
        assert_eq!(video_extra(&v, 0, 0).video().video_path(), "");
        assert!(
            video_extra(&v, 0, 1)
                .video()
                .video_path()
                .ends_with("list.m3u")
        );
        v.on_show();
        assert_eq!(
            video_extra(&v, 0, 0).video().video_path(),
            format!("{}/nes/videos/a.mp4", env.roms)
        );
        assert_eq!(
            video_extra(&v, 0, 1).video().video_path(),
            format!("{}/nes/1.mp4", env.roms)
        );
        v.on_hide();
    }

    /// `count` systems `s0`... whose themes have an SVG logo (a width of
    /// its own each) and a bitmap image extra (a dynamic SVG extra is
    /// rasterized again at its size on ES's loader thread after it is laid
    /// out: when it first shows would depend on that thread).
    fn write_systems_with_svg_assets(env: &Env, count: usize) {
        let names: Vec<String> = (0..count).map(|i| format!("s{i}")).collect();
        for (i, name) in names.iter().enumerate() {
            env.write(
                &format!("{name}/theme.xml"),
                "<theme><formatVersion>6</formatVersion><view name=\"system\">\
                 <image name=\"logo\"><path>./logo.svg</path></image>\
                 <image name=\"bg\" extra=\"true\"><path>./bg.png</path>\
                 <size>0.3 0</size><pos>0.5 0.2</pos></image>\
                 </view></theme>",
            );
            env.write(
                &format!("{name}/logo.svg"),
                &format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"30\">\
                     <rect width=\"100%\" height=\"30\" fill=\"#{i}0{i}0{i}0\"/></svg>",
                    60 + 10 * i
                ),
            );
            write_png(env, &format!("{name}/bg.png"), 40, 20);
            add_system(env, name, &["a.nes"]);
        }
    }

    /// The deferred assets of the logos and extras of every system: built
    /// unread, the first frame loads what it draws, the others load in the
    /// background (the target of a move first), and the view once loaded
    /// is the one built with every asset loaded at once (ES's).
    #[test]
    fn assets_load_visible_first_then_in_the_background() {
        let env = setup();
        settings::set_bool("AsyncImages", false);
        write_systems_with_svg_assets(&env, 9);
        let deferred = |v: &SystemView, i: usize| {
            let logo = v.entries()[i].data.logo.as_ref().unwrap().borrow();
            logo.as_any()
                .downcast_ref::<ImageComponent>()
                .unwrap()
                .is_deferred()
        };

        // ES's view: every asset loaded when built
        let mut at_once = SystemView::new();
        for e in &at_once.list.entries {
            for c in &e.data.deferred {
                let mut c = c.borrow_mut();
                c.as_any_mut()
                    .downcast_mut::<ImageComponent>()
                    .unwrap()
                    .load_deferred_now();
            }
        }
        let pixels = |v: &mut SystemView| {
            v.render(&Transform::IDENTITY);
            crate::core::renderer::software::rasterize(
                &crate::core::renderer::DisplayList::from_cmds(&env.rec.frame()),
                1280,
                720,
            )
        };
        // the frames once the extras (loaded by ES's loader, then faded
        // in) settled
        let settled = |v: &mut SystemView| {
            let start = std::time::Instant::now();
            // (the selected system's: the only ones drawn)
            let extras_pending = |v: &SystemView| {
                v.entries()[usize::try_from(v.list.cursor).unwrap()]
                    .data
                    .background_extras
                    .iter()
                    .any(|c| {
                        c.borrow()
                            .as_any()
                            .downcast_ref::<ImageComponent>()
                            .and_then(ImageComponent::get_texture)
                            .is_some_and(|t| t.is_load_pending())
                    })
            };
            while extras_pending(v) && start.elapsed() < std::time::Duration::from_mins(1) {
                pixels(v);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            (0..20).map(|_| pixels(v)).last().unwrap()
        };
        let expected_first = pixels(&mut at_once);
        let expected = settled(&mut at_once);
        let sizes = |v: &SystemView| {
            v.entries()
                .iter()
                .map(|e| e.data.logo.as_ref().unwrap().borrow().get_size())
                .collect::<Vec<_>>()
        };
        let expected_sizes = sizes(&at_once);
        assert!(expected_sizes.iter().all(|s| s.x > 0.0));
        drop(at_once);

        let mut v = SystemView::new();
        assert!((0..9).all(|i| deferred(&v, i)));
        assert_eq!(v.entries()[0].data.deferred.len(), 2);
        // the first frame: the logos that show are loaded and drawn as ES
        // draws them; ES's buffer logos outside the carousel are not
        assert_eq!(pixels(&mut v), expected_first);
        assert!(!deferred(&v, 0) && !deferred(&v, 1) && !deferred(&v, 8));
        assert!(deferred(&v, 4), "a logo far from the selected one");
        assert!(v.assets_started);

        // a move: its target's assets go first; the others load in the
        // background
        v.select_index(4);
        let start = std::time::Instant::now();
        while !v.assets_pending.is_empty() && start.elapsed() < std::time::Duration::from_mins(1) {
            std::thread::sleep(std::time::Duration::from_millis(1));
            v.update(0);
        }
        assert!(v.assets_pending.is_empty(), "timed out");
        assert!((0..9).all(|i| !deferred(&v, i)));
        assert_eq!(sizes(&v), expected_sizes);
        // once loaded, the view is ES's
        v.select_index(0);
        v.base.finish_animation(0);
        v.update(0);
        assert_eq!(settled(&mut v), expected);
    }

    /// Degauss's `logos` folder: a picture named after a system replaces
    /// its logo, the theme's or the text; the other systems keep theirs.
    #[test]
    fn a_user_logo_replaces_the_system_logo() {
        let env = setup();
        add_system(&env, "nes", &["a.nes"]);
        add_system(&env, "snes", &["c.nes"]);
        let dir = crate::app::user_logos::folder();
        std::fs::create_dir_all(&dir).unwrap();
        // (loaded when drawn: the contents are not read here)
        std::fs::write(format!("{dir}/NES.png"), b"png").unwrap();
        crate::app::user_logos::reset();
        let v = SystemView::new();
        let logo = v.entries()[0].data.logo.as_ref().unwrap().borrow();
        let image = logo.as_any().downcast_ref::<ImageComponent>().unwrap();
        let path = image.get_texture().and_then(|t| t.file_path());
        assert_eq!(path, Some(format!("{dir}/NES.png")));
        // placed like the theme's logos
        assert_eq!(logo.get_origin(), Vec2::new(0.5, 0.5));
        let other = v.entries()[1].data.logo.as_ref().unwrap().borrow();
        let text = other.as_any().downcast_ref::<TextComponent>().unwrap();
        assert_eq!(text.text(), "snes");
        drop((logo, other));
        crate::app::user_logos::reset();
    }

    #[test]
    fn a_logo_without_path_falls_back_to_the_text() {
        let env = setup();
        // a Batocera theme naming a missing logo file: no `path` property
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <image name=\"logo\"><path>./missing.svg</path></image>\
             </view></theme>",
        );
        add_system(&env, "nes", &["a.nes"]);
        let v = SystemView::new();
        let theme = v.get_selected().get_theme();
        let elem = theme.get_element("system", "logo", "image").unwrap();
        assert!(!elem.has("path"));
        let logo = v.entries()[0].data.logo.as_ref().unwrap().borrow();
        let text = logo.as_any().downcast_ref::<TextComponent>().unwrap();
        assert_eq!(text.text(), "nes");
    }

    #[test]
    fn text_logos_take_the_medium_font_on_small_screens_with_batocera_themes() {
        use crate::core::theme_data::environment::{self as env_mod, ThemeEnvironment};
        let env = setup();
        env_mod::set_environment(ThemeEnvironment {
            small_screen: true,
            ..ThemeEnvironment::default()
        });
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <image name=\"logo\"><path>./missing.svg</path></image>\
             </view></theme>",
        );
        add_system(&env, "nes", &["a.nes"]);
        env.write("snes/theme.xml", &theme(""));
        add_system(&env, "snes", &["a.nes"]);
        let v = SystemView::new();
        let font_size = |i: usize| {
            let logo = v.entries()[i].data.logo.as_ref().unwrap().borrow();
            let text = logo.as_any().downcast_ref::<TextComponent>().unwrap();
            text.get_font().unwrap().get_size()
        };
        assert!(v.entries()[0].object.get_theme().is_batocera());
        assert_eq!(font_size(0), font_size_medium() as i32);
        // a RetroPie theme keeps ES's large font
        assert!(!v.entries()[1].object.get_theme().is_batocera());
        assert_eq!(font_size(1), font_size_large() as i32);
        env_mod::set_environment(ThemeEnvironment::default());
    }

    #[test]
    fn theme_transitions_of_a_batocera_theme() {
        let env = setup();
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"system\" extraTransition=\"instant\">\
             <carousel name=\"systemcarousel\"><defaultTransition>fade</defaultTransition></carousel>\
             </view></theme>",
        );
        add_system(&env, "nes", &["a.nes"]);
        let v = SystemView::new();
        // the view's extraTransition wins over the carousel's
        assert_eq!(v.extra_transition, "instant");
        // a RetroPie theme has none
        crate::app::system_data::with_system_vector(Vec::clear);
        env.write("snes/theme.xml", &theme(""));
        add_system(&env, "snes", &["a.nes"]);
        assert_eq!(SystemView::new().extra_transition, "");
    }

    #[test]
    fn cursor_moves_in_range() {
        let mut v = 1;
        move_cursor_in_range(&mut v, -3, 5);
        assert_eq!(v, 3);
        move_cursor_in_range(&mut v, 4, 5);
        assert_eq!(v, 2);
        // a move of the list's size or more: no move (Batocera wrapped the
        // backward ones out of range)
        move_cursor_in_range(&mut v, -10, 5);
        assert_eq!(v, 2);
        move_cursor_in_range(&mut v, 10, 5);
        assert_eq!(v, 2);
    }

    #[test]
    fn triggers_and_fast_moves_without_metadata() {
        let env = setup();
        for i in 0..12 {
            add_system(&env, &format!("s{i:02}"), &["a.nes"]);
        }
        let mut v = SystemView::new();
        let config = keyboard();
        let key13 = |value| {
            Input::new(
                DEVICE_KEYBOARD,
                crate::core::input_config::InputType::Key,
                13,
                value,
                true,
            )
        };
        let key14 = |value| {
            Input::new(
                DEVICE_KEYBOARD,
                crate::core::input_config::InputType::Key,
                14,
                value,
                true,
            )
        };
        config.map_input("lefttrigger", key13(1));
        config.map_input("righttrigger", key14(1));

        // L2 / R2: one system
        assert!(v.input(&config, key14(1)));
        assert_eq!(v.list.cursor, 1);
        assert!(v.input(&config, key13(1)));
        assert!(v.input(&config, key13(1)));
        assert_eq!(v.list.cursor, 11);

        // down / R1: ten systems on, up / L1: ten back
        assert!(v.input(&config, key("down", 1)));
        assert_eq!(v.list.cursor, 9);
        assert!(v.input(&config, key("leftshoulder", 1)));
        assert_eq!(v.list.cursor, 11);
        assert!(v.input(&config, key("rightshoulder", 1)));
        assert_eq!(v.list.cursor, 9);
        assert!(v.input(&config, key("up", 1)));
        assert_eq!(v.list.cursor, 11);

        // without QuickSystemSelect, up and down are ES's (nothing)
        settings::set_bool("QuickSystemSelect", false);
        assert!(!v.input(&config, key("down", 1)));
        assert_eq!(v.list.cursor, 11);
        settings::set_bool("QuickSystemSelect", true);

        // B: no navigation bar without system metadata
        assert!(!v.input(&config, key("b", 1)));
    }

    #[test]
    fn manufacturer_groups_and_the_navigation_bar() {
        let env = setup();
        for name in ["nes", "snes", "md", "sms", "pce"] {
            env.write(&format!("{name}/a.nes"), "");
        }
        let maker = |m: &str| format!("<manufacturer>{m}</manufacturer>");
        let (nintendo, sega, nec) = (maker("Nintendo"), maker("Sega"), maker("NEC"));
        settings::set_string("SortSystems", "manufacturer");
        load_systems(
            &env,
            &[
                ("nes", &nintendo),
                ("snes", &nintendo),
                ("md", &sega),
                ("sms", &sega),
                ("pce", &nec),
            ],
        );
        assert!(system_data::is_manufacturer_supported());
        crate::app::guis::gui_settings::test_util::clear_stack();
        view_controller::init();
        let vc = view_controller::get();
        let first = system_data::system_vector()[0].clone();
        vc.go_to_system_view(&first);
        let sv = vc.get_system_list_view();
        let makers: Vec<String> = sv
            .borrow()
            .entries()
            .iter()
            .map(|e| e.object.get_system_metadata().manufacturer.clone())
            .collect();
        // grouped by manufacturer
        assert_eq!(makers, ["Nintendo", "Nintendo", "Sega", "Sega", "NEC"]);

        let config = keyboard();
        let cursor = || sv.borrow().list.cursor;
        // down: the first system of the next manufacturer
        assert!(sv.borrow_mut().input(&config, key("down", 1)));
        assert_eq!(cursor(), 2);
        assert!(sv.borrow_mut().input(&config, key("down", 1)));
        assert_eq!(cursor(), 4);
        // up: the first system of the previous one
        assert!(sv.borrow_mut().input(&config, key("up", 1)));
        assert_eq!(cursor(), 2);
        sv.borrow_mut().select_index(1);
        assert!(sv.borrow_mut().input(&config, key("up", 1)));
        assert_eq!(cursor(), 4);
        // R1 from the last group wraps to the first
        assert!(sv.borrow_mut().input(&config, key("rightshoulder", 1)));
        assert_eq!(cursor(), 0);

        // B: the side bar, one entry per manufacturer, the current one
        // selected; choosing one moves there and closes it
        let stack = window::get_gui_stack_size();
        assert!(sv.borrow_mut().input(&config, key("b", 1)));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        let top = window::peek_gui().unwrap();
        {
            let top = top.borrow();
            let gs = top.as_any().downcast_ref::<GuiSettings>().unwrap();
            let menu = gs.menu().borrow();
            assert_eq!(menu.list().borrow().size(), 3);
            assert_eq!(menu.get_size().y, 720.0);
            // sliding in from the left edge (Batocera's `animateTo`)
            assert!(menu.is_opening());
            assert_eq!(menu.get_position().x, -menu.get_size().x);
            assert_eq!(menu.get_opacity(), 0);
        }
        top.borrow_mut().update(400);
        {
            let top = top.borrow();
            let gs = top.as_any().downcast_ref::<GuiSettings>().unwrap();
            let menu = gs.menu().borrow();
            assert!(!menu.is_opening());
            assert_eq!(menu.get_position(), Vec3::ZERO);
            assert_eq!(menu.get_opacity(), 255);
        }
        // down then A: Sega
        window::input(&config, key("down", 1));
        window::input(&config, key("down", 0));
        window::input(&config, key("a", 1));
        window::input(&config, key("a", 0));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack);
        assert_eq!(cursor(), 2);

        view_controller::deinit();
        window::flush_deferred();
        unload_systems();
        settings::set_string("SortSystems", "");
    }

    #[test]
    fn batocera_theme_actions() {
        let env = setup();
        add_system(&env, "nes", &["a.nes"]);
        add_system(&env, "snes", &["b.nes"]);
        add_system(&env, "gb", &["c.nes"]);
        let mut v = SystemView::new();
        let selected = |v: &SystemView| v.get_selected().get_name().to_owned();
        let first = selected(&v);

        // next / prev wrap around
        assert!(v.on_action("next"));
        assert_ne!(selected(&v), first);
        assert!(v.on_action("prev"));
        assert_eq!(selected(&v), first);
        assert!(v.on_action("prev"));
        assert_eq!(v.list.cursor, 2);
        assert!(v.on_action("next"));
        assert_eq!(selected(&v), first);

        assert!(v.on_action("random"));
        // no "all games" collection: the search does nothing
        crate::app::guis::gui_settings::test_util::clear_stack();
        assert!(v.on_action("search"));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 0);
        // no system metadata: no navigation bar
        assert!(v.on_action("navigationbar"));
        assert!(v.on_action("back"));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 0);

        // unknown, and Batocera's netplay lobby (not part of MiSTerStation)
        assert!(!v.on_action("netplay"));
        assert!(!v.on_action("unknown"));
    }

    #[test]
    fn y_searches_every_game_or_picks_a_random_system() {
        let env = setup();
        add_system(&env, "nes", &["a.nes"]);
        add_system(&env, "snes", &["b.nes"]);
        let mut v = SystemView::new();
        let config = keyboard();

        // no "all games" collection: a random system on release
        crate::app::guis::gui_settings::test_util::clear_stack();
        assert!(!v.input(&config, key("y", 1)));
        assert!(v.input(&config, key("y", 0)));
        assert_eq!(window::get_gui_stack_size(), 0);

        // a long press: a random system, the release does nothing
        v.input(&config, key("y", 1));
        v.update(HOLD_TIME);
        assert!(!v.input(&config, key("y", 0)));

        // with the collection: the quick search popup
        let all = SystemData::new(
            "all",
            "all games",
            Rc::new(crate::app::system_data::SystemEnvironmentData::default()),
            "auto-allgames",
            true,
        );
        crate::app::system_data::with_system_vector(|s| s.push(all));
        v.input(&config, key("y", 1));
        assert!(v.input(&config, key("y", 0)));
        window::flush_deferred();
        let top = window::peek_gui().unwrap();
        assert!(top.borrow().as_any().is::<GuiTextEditPopup>());
        crate::app::guis::gui_settings::test_util::clear_stack();
    }

    /// A PNG of `w` x `h` pixels (tests tell textures apart by size).
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(w, h, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    fn write_png(env: &Env, rel: &str, w: u32, h: u32) {
        let p = format!("{}/{rel}", env.roms);
        std::fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap();
        std::fs::write(p, png(w, h)).unwrap();
    }

    /// The draws of a frame of `v` whose texture is `w` texels wide:
    /// (draw index, left edge, vertex alpha).
    fn draws_of(env: &Env, v: &mut SystemView, w: u32) -> Vec<(usize, f32, u32)> {
        v.render(&Transform::IDENTITY);
        env.rec
            .frame()
            .iter()
            .enumerate()
            .filter(|(_, c)| c.texture.as_ref().is_some_and(|t| t.width() == w))
            .map(|(i, c)| {
                let left = c
                    .verts
                    .iter()
                    .map(|v| v.pos.x)
                    .fold(f32::INFINITY, f32::min);
                (i, left, c.verts[0].col & 0xFF)
            })
            .collect()
    }

    #[test]
    fn batocera_fade_cross_fades_the_extras_that_differ() {
        let env = setup();
        settings::set_string("TransitionStyle", "fade");
        settings::set_bool("AsyncImages", false);
        write_png(&env, "nes/bg.png", 4, 4);
        write_png(&env, "snes/bg.png", 6, 6);
        write_png(&env, "nes/logo.png", 10, 10);
        write_png(&env, "snes/logo.png", 12, 12);
        write_png(&env, "shared.png", 8, 8);
        let theme = format!(
            "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <image name=\"background\" extra=\"true\"><path>./bg.png</path>\
             <size>1 1</size><zIndex>1</zIndex></image>\
             <image name=\"art\" extra=\"true\"><path>{}/shared.png</path>\
             <pos>0.1 0.1</pos><size>0.1 0.1</size><zIndex>2</zIndex></image>\
             <image name=\"emblem\" extra=\"true\"><path>./logo.png</path>\
             <pos>0.5 0.1</pos><size>0.1 0.1</size><zIndex>2</zIndex></image>\
             </view></theme>",
            env.roms
        );
        let systems: Vec<SystemDataRef> = ["nes", "snes"]
            .iter()
            .map(|system| {
                env.write(&format!("{system}/theme.xml"), &theme);
                add_system(&env, system, &["a.nes"])
            })
            .collect();
        let mut v = SystemView::new();
        assert!(v.batocera());
        assert_eq!(v.entries()[0].data.extra_info.len(), 3);
        assert!(v.entries()[0].data.extra_info[0].background);
        v.on_show();
        // (as each return to the system view: the first move fades too,
        // Batocera bug fixed)
        v.go_to_system(&systems[0], false);
        assert_eq!(draws_of(&env, &mut v, 4).len(), 1);

        assert!(v.input(&keyboard(), key("right", 1)));
        v.input(&keyboard(), key("right", 0));
        v.update(50);
        // Batocera's easeOutQuint at 50 of 500 ms
        let fade = 1.0 - batocera_ease_out_quint(0.1);
        assert_eq!(v.extras_fade_opacity(), fade);
        let fade_in = ((1.0 - fade) * 255.0) as u32;
        let fade_out = (fade * 255.0) as u32;
        // the old background stays opaque under the new one, fading in
        // above it
        let old_bg = draws_of(&env, &mut v, 4);
        let new_bg = draws_of(&env, &mut v, 6);
        assert_eq!(old_bg.iter().map(|d| d.2).collect::<Vec<_>>(), [255]);
        assert_eq!(new_bg.iter().map(|d| d.2).collect::<Vec<_>>(), [fade_in]);
        // the other extras that differ cross-fade
        assert_eq!(
            draws_of(&env, &mut v, 10)
                .iter()
                .map(|d| d.2)
                .collect::<Vec<_>>(),
            [fade_out]
        );
        assert_eq!(
            draws_of(&env, &mut v, 12)
                .iter()
                .map(|d| d.2)
                .collect::<Vec<_>>(),
            [fade_in]
        );
        // the shared one is drawn once, opaque
        assert_eq!(
            draws_of(&env, &mut v, 8)
                .iter()
                .map(|d| d.2)
                .collect::<Vec<_>>(),
            [255]
        );

        // over: only the new system's, at their opacity
        v.update(500);
        assert_eq!(v.extras_fade_opacity(), 0.0);
        assert!(draws_of(&env, &mut v, 4).is_empty());
        assert!(draws_of(&env, &mut v, 10).is_empty());
        assert_eq!(
            draws_of(&env, &mut v, 6)
                .iter()
                .map(|d| d.2)
                .collect::<Vec<_>>(),
            [255]
        );
        assert_eq!(
            draws_of(&env, &mut v, 12)
                .iter()
                .map(|d| d.2)
                .collect::<Vec<_>>(),
            [255]
        );

        // `fade & slide`: the new extras also come in from 1/48 of the
        // screen
        settings::set_string("TransitionStyle", "fade & slide");
        assert!(v.input(&keyboard(), key("left", 1)));
        v.input(&keyboard(), key("left", 0));
        v.update(50);
        let shift = (1.0 - batocera_ease_out_cubic(0.1)) / 48.0 * 1280.0;
        let logo = draws_of(&env, &mut v, 10);
        assert_eq!(logo.len(), 1);
        // (back to the first system: from the right, as Batocera moves
        // the new extras towards the previous ones)
        assert!((logo[0].1 - (640.0 + shift)).abs() <= 0.5, "{logo:?}");
        v.update(500);
        v.on_hide();
    }

    #[test]
    fn batocera_slide_moves_the_extras_with_the_theme_speed() {
        let env = setup();
        settings::set_bool("AsyncImages", false);
        write_png(&env, "nes/bg.png", 4, 4);
        write_png(&env, "snes/bg.png", 6, 6);
        let theme = "<theme><formatVersion>7</formatVersion>\
             <view name=\"system\" extraTransitionSpeed=\"200\">\
             <image name=\"background\" extra=\"true\"><path>./bg.png</path>\
             <size>1 1</size></image>\
             </view></theme>";
        for system in ["nes", "snes"] {
            env.write(&format!("{system}/theme.xml"), theme);
            add_system(&env, system, &["a.nes"]);
        }
        let mut v = SystemView::new();
        v.on_show();
        assert!(v.input(&keyboard(), key("right", 1)));
        v.input(&keyboard(), key("right", 0));
        v.update(100);
        // the extras over 200 ms, the carousel over its 500
        assert_eq!(v.extras_cam_offset(), batocera_ease_out_quint(0.5));
        assert_eq!(v.cam_offset(), batocera_ease_out_quint(0.2));
        let old = draws_of(&env, &mut v, 4);
        let new = draws_of(&env, &mut v, 6);
        let x = -batocera_ease_out_quint(0.5) * 1280.0;
        assert!(
            (old[0].1 - x).abs() <= 0.5 && (new[0].1 - (x + 1280.0)).abs() <= 0.5,
            "{old:?} {new:?} {x}"
        );
        v.update(400);
        assert_eq!(v.extras_cam_offset(), 1.0);
        assert!(draws_of(&env, &mut v, 4).is_empty());
        v.on_hide();
    }

    #[test]
    fn static_backgrounds_stay_behind_the_carousel() {
        let env = setup();
        settings::set_bool("AsyncImages", false);
        write_png(&env, "nes/low.png", 4, 4);
        write_png(&env, "snes/low.png", 4, 4);
        write_png(&env, "nes/sb.png", 6, 6);
        write_png(&env, "snes/sb.png", 6, 6);
        let theme = "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <image name=\"staticBackground2\"><path>./sb.png</path><size>1 1</size>\
             <zIndex>3</zIndex></image>\
             <image name=\"staticBackground1\"><path>./sb.png</path><size>0.5 0.5</size>\
             <zIndex>5</zIndex></image>\
             <video name=\"staticBackgroundVideo\"><path>./sb.mp4</path><zIndex>4</zIndex></video>\
             <image name=\"low\" extra=\"true\"><path>./low.png</path><size>1 1</size>\
             <zIndex>1</zIndex></image>\
             </view></theme>";
        for system in ["nes", "snes"] {
            env.write(&format!("{system}/theme.xml"), theme);
            add_system(&env, system, &["a.nes"]);
        }
        let mut v = SystemView::new();
        // by name, then by z-index
        let z: Vec<f32> = v
            .static_backgrounds()
            .iter()
            .map(|c| c.borrow().get_z_index())
            .collect();
        assert_eq!(z, [3.0, 4.0, 5.0]);
        assert!(
            v.static_backgrounds()[1]
                .borrow()
                .as_any()
                .is::<VideoComponent>()
        );
        v.on_show();

        // mid-slide: the extras move, the static backgrounds don't, drawn
        // over the lowest extras
        assert!(v.input(&keyboard(), key("right", 1)));
        v.input(&keyboard(), key("right", 0));
        v.update(100);
        let low = draws_of(&env, &mut v, 4);
        let sb = draws_of(&env, &mut v, 6);
        assert_eq!(low.len(), 2);
        assert!(low.iter().all(|d| d.1 != 0.0));
        assert_eq!(sb.iter().map(|d| d.1).collect::<Vec<_>>(), [0.0, 0.0]);
        assert!(low.iter().all(|l| sb.iter().all(|s| l.0 < s.0)));
        v.on_hide();

        // a RetroPie theme: none, unless on a Batocera installation
        let retropie = theme
            .replace("<formatVersion>7</formatVersion>", "<formatVersion>6</formatVersion>")
            .replace(
                "<video name=\"staticBackgroundVideo\"><path>./sb.mp4</path><zIndex>4</zIndex></video>",
                "",
            );
        SystemData::delete_systems();
        env.write("md/theme.xml", &retropie);
        add_system(&env, "md", &["a.nes"]);
        let v = SystemView::new();
        assert!(!v.batocera());
        assert!(v.static_backgrounds().is_empty());
        crate::core::installation::set_batocera_for_test(true);
        let v = SystemView::new();
        crate::core::installation::set_batocera_for_test(false);
        assert!(v.batocera());
        assert_eq!(v.static_backgrounds().len(), 2);
    }

    #[test]
    fn batocera_neighbour_extras_load_before_they_show() {
        use crate::core::resources::texture_data::LoadStatus;
        let env = setup();
        settings::set_bool("AsyncImages", true);
        let names = ["s0", "s1", "s2", "s3", "s4", "s5"];
        for name in names {
            env.write(
                &format!("{name}/theme.xml"),
                "<theme><formatVersion>7</formatVersion><view name=\"system\">\
                 <image name=\"bg\" extra=\"true\"><path>./bg.png</path>\
                 <size>0.2 0.2</size>\
                 <image name=\"kid\"><path>./kid.png</path></image></image>\
                 </view></theme>",
            );
            write_png(&env, &format!("{name}/bg.png"), 6, 6);
            write_png(&env, &format!("{name}/kid.png"), 4, 4);
            add_system(&env, name, &["a.nes"]);
        }
        let mut v = SystemView::new();
        // the status of system i's extra and of its themed child
        let status = |v: &SystemView, i: usize| {
            let extra = &v.entries()[i].data.background_extras[0];
            let child = theme_ext::template_extra_children(extra);
            assert_eq!(child.len(), 1);
            [extra, &child[0]].map(|c| {
                let c = c.borrow();
                let image = c.as_any().downcast_ref::<ImageComponent>().unwrap();
                image
                    .get_texture()
                    .and_then(|t| t.texture_data())
                    .map(|d| d.load_status())
            })
        };
        let loaded = [Some(LoadStatus::Loaded); 2];
        let wait_loaded = |v: &SystemView, systems: &[usize]| {
            let start = std::time::Instant::now();
            while !systems.iter().all(|&i| status(v, i) == loaded)
                && start.elapsed() < std::time::Duration::from_secs(60)
            {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            for &i in systems {
                assert_eq!(status(v, i), loaded, "system {i}");
            }
        };
        // nothing is read before the view shows
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!((0..6).all(|i| status(&v, i) == [Some(LoadStatus::Loading); 2]));

        // shown: the selected system and the 2 on each side, their
        // extras' themed children too, none drawn
        v.on_show();
        wait_loaded(&v, &[0, 1, 2, 4, 5]);
        // 3 systems away, s3 waits for its first draw (the queue is
        // empty once the others are loaded)
        assert_eq!(status(&v, 3), [Some(LoadStatus::Loading); 2]);

        // one system on: s3 comes within 2 systems of the cursor
        assert!(v.input(&keyboard(), key("right", 1)));
        v.input(&keyboard(), key("right", 0));
        wait_loaded(&v, &[3]);
        v.update(16);
        v.on_hide();
        settings::set_bool("AsyncImages", false);
    }

    #[test]
    fn random_image_extras_show_game_media_once_selected() {
        let env = setup();
        settings::set_bool("AsyncImages", false);
        env.write(
            "nes/gamelist.xml",
            "<gameList>\
             <game><path>./a.nes</path><thumbnail>./t/a.png</thumbnail></game>\
             <game><path>./b.nes</path><thumbnail>./t/missing.png</thumbnail></game>\
             </gameList>",
        );
        write_png(&env, "nes/t/a.png", 6, 6);
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <image name=\"shot\" extra=\"true\"><path>{random:thumbnail}</path>\
             <size>0.2 0.2</size></image>\
             </view></theme>",
        );
        add_system(&env, "nes", &["a.nes", "b.nes"]);
        let mut v = SystemView::new();
        let info = v.entries()[0].data.extra_info[0];
        assert_eq!(info.random, Some(MediaType::Thumbnail));
        let value = |v: &SystemView| {
            let extra = v.entries()[0].data.background_extras[0].borrow();
            extra
                .as_any()
                .downcast_ref::<ImageComponent>()
                .unwrap()
                .value()
                .to_owned()
        };
        // nothing walked before the system shows
        assert!(v.entries()[0].data.random_images_pending);
        assert_eq!(value(&v), "");
        v.on_show();
        assert!(!v.entries()[0].data.random_images_pending);
        assert_eq!(value(&v), format!("{}/nes/t/a.png", env.roms));
        assert_eq!(draws_of(&env, &mut v, 6).len(), 1);
        {
            let extra = v.entries()[0].data.background_extras[0].borrow();
            let image = extra.as_any().downcast_ref::<ImageComponent>().unwrap();
            assert!(matches!(
                image.playlist(),
                Some(crate::core::components::image_playlist::Playlist::M3u(name, _)) if name == "{random:thumbnail}"
            ));
        }
        // a new draw every 10 s while shown (the only existing one here)
        v.update(10000);
        assert_eq!(value(&v), format!("{}/nes/t/a.png", env.roms));
        v.on_hide();
    }
}
