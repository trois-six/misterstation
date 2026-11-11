//! Batocera's grid tile sub-elements (`batocera` themes only).
//!
//! Batocera's `GridTileComponent` themes the parts of a tile through
//! elements of the grid's view named after them: `gridtile.background`
//! (also ninepatch `gridtile`), `gridtile.image`, `gridtile.text` (also
//! text `gridtile`), `gridtile.marquee`, `gridtile.favorite`,
//! `gridtile.cheevos` and `gridtile.overlay`, each with a `:selected`
//! variant mixed with the default one by the selection zoom, plus the
//! `selectionMode`, `imageSizeMode` and `reflexion` properties of the
//! `gridtile` elements and the themed children of the default `gridtile`
//! (their `activate` / `deactivate` / `scroll` storyboards follow the
//! selection). Re-implemented from Batocera's behavior.
//!
//! The `gridtile` properties ES has keep ES's rendering (project
//! decisions C18 to C20: the selected tile's default size and colors, the
//! colors, padding and corner size scaling, no game name on default
//! images): they are computed by the ES port and feed Batocera's layout
//! (the padding pair as a rectangle).
//!
//! The grid's `showVideoAtDelay` gives each tile its game's video, played
//! by the selected tile only after the delay (themed by a `gridtile` or
//! `gridtile.video` video element), the `:videoplaying` variants of the
//! label, image, marquee and overlay mixed in while it fades in. The
//! video component is created when a tile with a video is first selected:
//! nothing is created, opened or decoded for the other tiles.
//!
//! A tile themed by a RetroPie theme never creates this state.
//!
//! Deferred: bindings of the default gridtile's themed children; forced
//! marquees (`logoBackgroundImage`); the background sliding from the
//! previous tile and fading in (ES's zoom is kept).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::{GridTileComponent, GridTileProperties, mix_colors};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::text_component::{AutoScroll, TextComponent};
use crate::core::components::theme_ext::{self, PropValue, Themed};
use crate::core::components::video_component::{VideoComponent, VideoEffect};
use crate::core::gui_component::{self, ComponentRef, GuiComponent};
use crate::core::math::{self, Transform, Vec2, Vec2i, Vec3, Vec4};
use crate::core::resources::font::{self, Font};
use crate::core::theme_data::{ExtraMode, ThemeData, ThemeElement, theme_flags};
use crate::core::video::{self as video_backend, VideoUse};
use crate::core::{power_saver, renderer, settings};

/// `GridImageProperties::sizeMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum SizeMode {
    #[default]
    Max,
    Min,
    Size,
}

impl SizeMode {
    fn parse(s: &str) -> Self {
        match s {
            "minSize" => SizeMode::Min,
            "size" => SizeMode::Size,
            _ => SizeMode::Max,
        }
    }
}

/// `GridImageProperties`: an image of the tile, relative to the image
/// area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ImageProps {
    loaded: bool,
    pos: Vec2,
    size: Vec2,
    origin: Vec2,
    color: u32,
    color_end: u32,
    reflexion: Vec2,
    size_mode: SizeMode,
    round_corners: f32,
}

impl Default for ImageProps {
    fn default() -> Self {
        ImageProps {
            loaded: false,
            pos: Vec2::new(0.5, 0.5),
            size: Vec2::new(1.0, 1.0),
            origin: Vec2::new(0.5, 0.5),
            color: 0xFFFFFFFF,
            color_end: 0xFFFFFFFF,
            reflexion: Vec2::ZERO,
            size_mode: SizeMode::Max,
            round_corners: 0.0,
        }
    }
}

impl ImageProps {
    /// `GridImageProperties::applyTheme`.
    fn apply(&mut self, elem: &ThemeElement) {
        self.loaded = true;
        if elem.has("origin") {
            self.origin = elem.get_vec2("origin");
        }
        if elem.has("pos") {
            self.pos = elem.get_vec2("pos");
        }
        if elem.has("size") {
            self.size_mode = SizeMode::Size;
            self.size = elem.get_vec2("size");
        } else if elem.has("minSize") {
            self.size_mode = SizeMode::Min;
            self.size = elem.get_vec2("minSize");
        } else if elem.has("maxSize") {
            self.size_mode = SizeMode::Max;
            self.size = elem.get_vec2("maxSize");
        }
        if elem.has("color") {
            self.color = elem.get_uint("color");
            self.color_end = self.color;
        }
        if elem.has("colorEnd") {
            self.color_end = elem.get_uint("colorEnd");
        }
        if elem.has("reflexion") {
            self.reflexion = elem.get_vec2("reflexion");
        }
        if elem.has("roundCorners") {
            self.round_corners = elem.get_float("roundCorners");
        }
    }

    /// `GridImageProperties::mixProperties`.
    fn mix(&mut self, def: &Self, sel: &Self, pc: f32) {
        if !def.loaded {
            return;
        }
        self.pos = mix_vec2(def.pos, sel.pos, pc);
        self.size = mix_vec2(def.size, sel.size, pc);
        self.origin = mix_vec2(def.origin, sel.origin, pc);
        self.color = mix_colors(def.color, sel.color, pc);
        self.color_end = mix_colors(def.color_end, sel.color_end, pc);
        self.reflexion = mix_vec2(def.reflexion, sel.reflexion, pc);
        self.round_corners = mix_float(def.round_corners, sel.round_corners, pc);
    }
}

/// `GridTextProperties`: the tile's label.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct TextProps {
    loaded: bool,
    visible: bool,
    pos: Vec2,
    size: Vec2,
    color: u32,
    back_color: u32,
    glow_color: u32,
    glow_size: f32,
    font_path: Rc<str>,
    font_size: f32,
    auto_scroll: bool,
}

impl Default for TextProps {
    fn default() -> Self {
        TextProps {
            loaded: false,
            visible: false,
            pos: Vec2::new(-1.0, -1.0),
            size: Vec2::new(1.0, 0.30),
            color: 0xFFFFFFFF,
            back_color: 0,
            glow_color: 0,
            glow_size: 0.0,
            font_path: Rc::from(""),
            font_size: 0.0,
            // Batocera bug fixed: `GridTextProperties` leaves `autoScroll`
            // uninitialized, so a label without `singleLineScroll` scrolls
            // on one line or wraps depending on memory (on a cabinet,
            // carbon's selected label scrolled, the others wrapped): it
            // does not scroll
            auto_scroll: false,
        }
    }
}

impl TextProps {
    /// `GridTextProperties::applyTheme`; false without an element.
    fn apply(&mut self, elem: Option<&ThemeElement>) -> bool {
        let Some(elem) = elem else {
            self.visible = false;
            return false;
        };
        self.loaded = true;
        self.visible = true;
        if elem.has("visible") {
            self.visible = elem.get_bool("visible");
        }
        if elem.has("pos") {
            self.pos = elem.get_vec2("pos");
        }
        if elem.has("size") {
            self.size = elem.get_vec2("size");
            if self.size.y == 0.0 {
                self.visible = false;
            }
        }
        if elem.has("color") {
            self.color = elem.get_uint("color");
        }
        if elem.has("backgroundColor") {
            self.back_color = elem.get_uint("backgroundColor");
        }
        if elem.has("glowColor") {
            self.glow_color = elem.get_uint("glowColor");
        }
        if elem.has("glowSize") {
            self.glow_size = elem.get_float("glowSize");
        }
        if elem.has("fontSize") {
            self.font_size = elem.get_float("fontSize");
        }
        if elem.has("fontPath") {
            self.font_path = Rc::from(elem.get_string("fontPath"));
        }
        if elem.has("singleLineScroll") {
            self.auto_scroll = elem.get_bool("singleLineScroll");
        }
        true
    }

    /// `GridTextProperties::mixProperties`.
    fn mix(&mut self, def: &Self, sel: &Self, pc: f32) {
        if !def.loaded {
            return;
        }
        self.pos = mix_vec2(def.pos, sel.pos, pc);
        self.size = mix_vec2(def.size, sel.size, pc);
        self.color = mix_colors(def.color, sel.color, pc);
        self.back_color = mix_colors(def.back_color, sel.back_color, pc);
        self.glow_color = mix_colors(def.glow_color, sel.glow_color, pc);
        self.glow_size = mix_float(def.glow_size, sel.glow_size, pc);
        self.font_size = mix_float(def.font_size, sel.font_size, pc);
    }
}

/// `GridNinePatchProperties`: the tile's background, from ES's gridtile
/// properties and the `gridtile.background` elements.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct BackgroundProps {
    path: Rc<str>,
    corner_size: Vec2,
    center_color: u32,
    edge_color: u32,
    animate_color: u32,
    animate_time: f32,
    padding: Vec4,
}

impl BackgroundProps {
    /// The background ES's properties give.
    fn of(p: &GridTileProperties) -> Self {
        BackgroundProps {
            path: Rc::from(p.background_image.as_str()),
            corner_size: p.background_corner_size,
            center_color: p.background_center_color,
            edge_color: p.background_edge_color,
            animate_color: 0xFFFFFFFF,
            animate_time: 0.0,
            padding: Vec4::new(0.0, 0.0, 0.0, 0.0),
        }
    }

    /// `GridNinePatchProperties::applyTheme`.
    fn apply(&mut self, elem: &ThemeElement) {
        if elem.has("color") {
            self.center_color = elem.get_uint("color");
            self.edge_color = self.center_color;
        }
        if elem.has("centerColor") {
            self.center_color = elem.get_uint("centerColor");
        }
        if elem.has("edgeColor") {
            self.edge_color = elem.get_uint("edgeColor");
        }
        if elem.has("cornerSize") {
            self.corner_size = elem.get_vec2("cornerSize");
        }
        if elem.has("path") {
            self.path = Rc::from(elem.get_string("path"));
        }
        if elem.has("animateColor") {
            self.animate_color = elem.get_uint("animateColor");
        }
        if elem.has("animateColorTime") {
            self.animate_time = elem.get_float("animateColorTime");
        }
        if elem.has("padding") {
            self.padding = elem.get_vec4("padding");
        }
    }
}

/// Batocera's `GridTileProperties` additions to ES's.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct TileProps {
    /// `selectionMode` `image`: the background frames the image.
    selection_image: bool,
    background: BackgroundProps,
    label: TextProps,
    image: ImageProps,
    marquee: ImageProps,
    favorite: ImageProps,
    cheevos: ImageProps,
    overlay: ImageProps,
}

impl TileProps {
    fn of(p: &GridTileProperties) -> Self {
        TileProps {
            selection_image: false,
            background: BackgroundProps::of(p),
            label: TextProps::default(),
            image: ImageProps {
                color: p.image_color,
                color_end: p.image_color,
                ..ImageProps::default()
            },
            marquee: ImageProps::default(),
            favorite: ImageProps::default(),
            cheevos: ImageProps::default(),
            overlay: ImageProps::default(),
        }
    }

    /// The Batocera part of `applyThemeToProperties` (the `gridtile`
    /// element's properties ES doesn't have).
    fn apply_gridtile(&mut self, elem: &ThemeElement) {
        if elem.has("selectionMode") {
            self.selection_image = elem.get_string("selectionMode") == "image";
        }
        if elem.has("reflexion") {
            self.image.reflexion = elem.get_vec2("reflexion");
        }
        if elem.has("imageSizeMode") {
            self.image.size_mode = SizeMode::parse(elem.get_string("imageSizeMode"));
        }
    }
}

/// `mixVectors` (`Vector2f`).
fn mix_vec2(def: Vec2, sel: Vec2, percent: f32) -> Vec2 {
    if def == sel || percent == 0.0 {
        return def;
    }
    if percent == 1.0 {
        return sel;
    }
    let p = f64::from(percent);
    Vec2::new(
        (f64::from(def.x) * (1.0 - p) + f64::from(sel.x) * p) as f32,
        (f64::from(def.y) * (1.0 - p) + f64::from(sel.y) * p) as f32,
    )
}

/// `mixFloat`.
fn mix_float(def: f32, sel: f32, percent: f32) -> f32 {
    if def == sel || percent == 0.0 {
        return def;
    }
    if percent == 1.0 {
        return sel;
    }
    let p = f64::from(percent);
    (f64::from(def) * (1.0 - p) + f64::from(sel) * p) as f32
}

/// An optional image part of the tile (marquee, favorite, cheevos,
/// overlay): `create*` with its default z-index.
fn create_image(default_z: f32, visible: bool) -> Box<ImageComponent> {
    let mut img = ImageComponent::new();
    img.enable_batocera();
    img.set_origin(0.5, 0.5);
    img.set_default_z_index(default_z);
    img.set_z_index(default_z);
    img.set_visible(visible);
    Box::new(img)
}

/// `mLabel` as the tile's constructor makes it: the small font, z-index 10.
fn create_label() -> Box<TextComponent> {
    let mut label = TextComponent::new();
    label.set_font(Some(Font::get(font::font_size_small() as i32, "")));
    label.set_default_z_index(10.0);
    label.set_z_index(10.0);
    Box::new(label)
}

/// What was last given to the label (its setters rebuild or re-bake).
#[derive(Debug, Clone, PartialEq)]
struct LabelApplied {
    pos: Vec2,
    size: Vec2,
    color: u32,
    back_color: u32,
    glow: (u32, i32),
    scroll: bool,
    font: (i32, Rc<str>),
}

/// The batocera state of a tile.
pub(super) struct TileBatocera {
    pub(super) default: TileProps,
    pub(super) selected: TileProps,
    /// `mLabel`: made with the theme when it has a `gridtile` text
    /// element, else the first time the tile shows a default image (the
    /// only case such a label is drawn).
    label: Option<Box<TextComponent>>,
    /// The entry's name while the tile has no label yet (no `gridtile`
    /// text element and no default image shown).
    pending_label: String,
    label_applied: Option<LabelApplied>,
    /// `mLabelMerged`: the label is drawn over the image area.
    label_merged: bool,
    marquee: Option<Box<ImageComponent>>,
    favorite: Option<Box<ImageComponent>>,
    cheevos: Option<Box<ImageComponent>>,
    overlay: Option<Box<ImageComponent>>,
    /// `mCurrentMarquee`.
    current_marquee: String,
    /// The themed children of the default `gridtile`.
    pub(super) extras: Vec<ComponentRef>,
    /// `mImageLoaded`.
    image_loaded: bool,
    /// The layout must be computed again.
    dirty: bool,
    /// What was last given to the background.
    applied_background: (Rc<str>, Vec2, u32, u32, (u32, f32), Vec3, Vec2),
    /// The image's size mode and box last given.
    applied_image: Option<(SizeMode, Vec2)>,
    showing: bool,
    /// `renderContent`'s z-ordered parts (kept to reuse its buffer).
    order: Vec<(f32, Part)>,
    /// The per-tile video (the grid's `showVideoAtDelay`), `None` without
    /// one.
    pub(super) video: Option<Box<TileVideo>>,
}

/// `VIDEODELAY`: the start delay of a tile's video before the grid gives
/// its own (milliseconds).
const VIDEO_DELAY: u32 = 100;

/// Batocera's per-tile video: `mVideo`, `mVideoPath` and
/// `mVideoPlayingProperties`.
pub(super) struct TileVideo {
    /// The theme, view and element (`gridtile` or `gridtile.video`, `None`
    /// when not themed) the component is themed from when it is created.
    theme: Rc<ThemeData>,
    view: String,
    element: Option<&'static str>,
    /// `mVideo`: created when the tile first starts a video, then kept
    /// (stopped, it holds no decoder).
    component: Option<Rc<RefCell<VideoComponent>>>,
    /// `mVideoPath`.
    path: String,
    /// The start delay the grid gave with the path (`setVideo(path,
    /// defaultDelay)`).
    delay: Option<u32>,
    /// `mVideoPlayingProperties`: the `:videoplaying` variants.
    pub(super) playing: TileProps,
    /// The selection animation ended: the video starts (Batocera starts it
    /// from the animation's end callback).
    pub(super) start_pending: Rc<Cell<bool>>,
    /// The box last given by `startVideo` and the layout by `resize`
    /// (whether it covers its box, position, box, corners).
    applied_start: Option<(bool, Vec2)>,
    applied_layout: Option<(bool, Vec2, Vec2)>,
    /// Playing and fading at the last update (the layout follows them).
    state: (bool, bool),
}

impl TileVideo {
    /// The component, if it plays a picture (`mVideo->isPlaying()`).
    fn playing(&self) -> Option<&Rc<RefCell<VideoComponent>>> {
        self.component.as_ref().filter(|c| c.borrow().is_playing())
    }
}

/// Batocera's `ALLOWANIMATIONS`.
fn allow_animations() -> bool {
    power_saver::get_mode() != power_saver::Mode::Instant
        && settings::get_string_with("TransitionStyle", |s| s != "instant")
}

/// A part of the tile drawn above its image.
#[derive(Debug, Clone, Copy)]
enum Part {
    Extra(usize),
    Marquee,
    Label,
    Favorite,
    Cheevos,
    Overlay,
}

impl std::fmt::Debug for TileBatocera {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TileBatocera")
            .field("label", &self.label.is_some())
            .field("extras", &self.extras.len())
            .finish_non_exhaustive()
    }
}

impl GridTileComponent {
    /// Batocera's part of `applyTheme` (`batocera` themes).
    pub(super) fn apply_batocera_theme(&mut self, theme: &Rc<ThemeData>, view: &str) {
        let el = |name: &str, kind: &str| theme.get_element(view, name, kind);
        // a grid with an `<itemTemplate>` draws its instances instead
        let grid = el(
            if view == "system" {
                "imagegrid"
            } else {
                "gamegrid"
            },
            "imagegrid",
        );
        if grid.is_some_and(|g| g.item_template().is_some()) {
            if let Some(c) = self
                .bato
                .take()
                .and_then(|b| b.video)
                .and_then(|v| v.component)
            {
                bato_remove_video(&mut self.base, &c);
            }
            return;
        }
        let mut default = TileProps::of(&self.default_properties);
        let mut selected = TileProps::of(&self.selected_properties);

        // the `gridtile` elements' Batocera properties (the default ones
        // apply to the selected tile too)
        if let Some(elem) = el("default", "gridtile") {
            default.apply_gridtile(elem);
            selected.apply_gridtile(elem);
        }
        if let Some(elem) = el("selected", "gridtile") {
            selected.apply_gridtile(elem);
        }

        // <image name="gridtile.image">
        self.image.borrow_mut().enable_batocera();
        if let Some(elem) = el("gridtile.image", "image") {
            self.image.borrow_mut().apply_theme(
                theme,
                view,
                "gridtile.image",
                theme_flags::ALL ^ theme_flags::PATH,
            );
            default.image.apply(elem);
            selected.image.apply(elem);
        }
        if let Some(elem) = el("gridtile.image:selected", "image") {
            selected.image.apply(elem);
        }

        let mut bato = TileBatocera {
            default,
            selected,
            label: None,
            pending_label: String::new(),
            label_applied: None,
            label_merged: false,
            marquee: None,
            favorite: None,
            cheevos: None,
            overlay: None,
            current_marquee: String::new(),
            extras: Vec::new(),
            image_loaded: false,
            dirty: true,
            applied_background: (
                Rc::from(""),
                Vec2::ZERO,
                0,
                0,
                (0xFFFFFFFF, 0.0),
                Vec3::ZERO,
                Vec2::ZERO,
            ),
            applied_image: None,
            showing: false,
            order: Vec::new(),
            video: None,
        };

        // the optional images: created only when themed
        let part = |name: &str, z: f32, visible: bool, flags: u32, size_mode: bool| {
            let elem = el(name, "image")?;
            let mut img = create_image(z, visible);
            img.apply_theme(theme, view, name, flags);
            let mut def = ImageProps::default();
            if size_mode {
                def.size_mode = SizeMode::Size;
            }
            def.apply(elem);
            let mut sel = def;
            if let Some(elem) = el(&format!("{name}:selected"), "image") {
                sel.apply(elem);
            }
            Some((img, def, sel))
        };
        if let Some((img, d, s)) = part(
            "gridtile.marquee",
            20.0,
            true,
            theme_flags::ALL ^ theme_flags::PATH,
            false,
        ) {
            bato.marquee = Some(img);
            (bato.default.marquee, bato.selected.marquee) = (d, s);
        }
        if let Some((img, d, s)) = part("gridtile.favorite", 15.0, false, theme_flags::ALL, true) {
            bato.favorite = Some(img);
            (bato.default.favorite, bato.selected.favorite) = (d, s);
        }
        if let Some((img, d, s)) = part("gridtile.cheevos", 15.0, false, theme_flags::ALL, true) {
            bato.cheevos = Some(img);
            (bato.default.cheevos, bato.selected.cheevos) = (d, s);
        }
        if let Some((img, d, s)) = part("gridtile.overlay", 25.0, false, theme_flags::ALL, true) {
            bato.overlay = Some(img);
            (bato.default.overlay, bato.selected.overlay) = (d, s);
        }
        // createImageOverlay: hidden until themed visible
        if let Some(o) = &mut bato.overlay {
            let visible = el("gridtile.overlay", "image")
                .is_none_or(|e| !e.has("visible") || e.get_bool("visible"));
            o.set_visible(visible);
        }

        // <text name="gridtile"> or <text name="gridtile.text">
        if let Some(elem) = el("gridtile", "text").or_else(|| el("gridtile.text", "text")) {
            let mut label = create_label();
            label.apply_theme(theme, view, "gridtile", theme_flags::ALL);
            bato.label = Some(label);

            bato.default.label.apply(Some(elem));
            bato.selected.label.apply(Some(elem));
            let has_visible = elem.has("visible");
            bato.label_merged = elem.has("pos");
            if !bato.label_merged && elem.has("size") {
                bato.label_merged = bato.default.label.size.x == 0.0;
            }
            let sel = el("gridtile_selected", "text")
                .or_else(|| el("gridtile:selected", "text"))
                .or_else(|| el("gridtile.text:selected", "text"));
            if let Some(sel) = sel {
                bato.selected.label.apply(Some(sel));
                if has_visible && !sel.has("visible") {
                    bato.selected.label.visible = bato.default.label.visible;
                }
            }
        }

        // <ninepatch name="gridtile"> or <ninepatch name="gridtile.background">
        if let Some(elem) =
            el("gridtile", "ninepatch").or_else(|| el("gridtile.background", "ninepatch"))
        {
            bato.default.background.apply(elem);
            bato.selected.background.apply(elem);
        }
        if let Some(elem) = el("gridtile:selected", "ninepatch")
            .or_else(|| el("gridtile.background:selected", "ninepatch"))
        {
            bato.selected.background.apply(elem);
        }
        // the background is placed from its top-left corner
        self.background.borrow_mut().set_origin(0.0, 0.0);

        // the default gridtile's themed children (`loadThemedChildren`)
        if let Some(elem) = el("default", "gridtile") {
            let size = self.default_properties.size;
            let client = Vec4::new(0.0, 0.0, size.x, size.y);
            for (_, child) in elem.children() {
                if matches!(child.r#type, "shader" | "menuShader" | "fadeShader")
                    || child.extra_mode() == ExtraMode::Template
                {
                    continue;
                }
                if let Some(comp) = theme_ext::create_component(child.r#type) {
                    theme_ext::apply_child(&comp, theme, child, client);
                    bato.extras.push(comp);
                }
            }
            bato.extras.sort_by(|a, b| {
                a.borrow()
                    .get_z_index()
                    .total_cmp(&b.borrow().get_z_index())
            });
        }

        // the per-tile video: `showVideoAtDelay` on the grid (Batocera's
        // `createVideo`; the component itself is created at the first start)
        if grid.is_some_and(|g| g.has("showVideoAtDelay")) {
            let element = if el("gridtile", "video").is_some() {
                Some("gridtile")
            } else if el("gridtile.video", "video").is_some() {
                Some("gridtile.video")
            } else {
                None
            };
            let mut playing = bato.selected.clone();
            if !playing.label.apply(el("gridtile:videoplaying", "text"))
                && !playing
                    .label
                    .apply(el("gridtile.text:videoplaying", "text"))
            {
                playing.label = bato.selected.label.clone();
            }
            if let Some(elem) = el("gridtile.image:videoplaying", "image") {
                playing.image.apply(elem);
            }
            if let Some(elem) = el("gridtile.marquee:videoplaying", "image") {
                playing.marquee.apply(elem);
            }
            // Batocera reads the favorite and cheevos flags' `:selected`
            // variants again: the selected ones
            if let Some(elem) = el("gridtile.overlay:videoplaying", "image") {
                playing.overlay.apply(elem);
            }
            // a video started before keeps its path (the grid gives it
            // again when it changes)
            let (component, path, delay) = match self.bato.take().and_then(|b| b.video) {
                Some(v) => {
                    if let Some(c) = &v.component {
                        bato_remove_video(&mut self.base, c);
                    }
                    (None, v.path, v.delay)
                }
                None => (None, String::new(), None),
            };
            bato.video = Some(Box::new(TileVideo {
                theme: theme.clone(),
                view: view.to_owned(),
                element,
                component,
                path,
                delay,
                playing,
                start_pending: Rc::new(Cell::new(false)),
                applied_start: None,
                applied_layout: None,
                state: (false, false),
            }));
        } else if let Some(c) = self
            .bato
            .take()
            .and_then(|b| b.video)
            .and_then(|v| v.component)
        {
            bato_remove_video(&mut self.base, &c);
        }

        bato.image_loaded = self.image.borrow().get_texture_size() != Vec2i::new(0, 0);
        self.bato = Some(Box::new(bato));
        self.resize();
    }

    /// Batocera's `getCurrentProperties(mixValues)`.
    fn current_batocera(&self, mix: bool) -> TileProps {
        let b = self.bato.as_ref().expect("batocera tile");
        let prop = if self.selected {
            &b.selected
        } else {
            &b.default
        };
        let zoom = self.selected_zoom_percent.get();
        // the selected tile's video: its `:videoplaying` properties, mixed
        // in while it fades in (a cubic ease in)
        let playing = b
            .video
            .as_ref()
            .filter(|v| self.selected && v.playing().is_some());
        if (zoom == 0.0 || zoom == 1.0) && playing.is_none() || !mix {
            return prop.clone();
        }
        let mut m = prop.clone();
        let (mut from, mut to, mut pc) = (&b.default, &b.selected, zoom);
        if let Some(v) = playing {
            let fade = v.component.as_ref().map(|c| {
                let c = c.borrow();
                (c.is_fading(), c.get_fade())
            });
            match fade {
                Some((true, fade)) if allow_animations() => {
                    (from, to) = (&b.selected, &v.playing);
                    let t = fade - 1.0; // cubic ease in
                    pc = math::lerp(0.0, 1.0, t * t * t + 1.0);
                }
                _ => return v.playing.clone(),
            }
        }
        m.label.mix(&from.label, &to.label, pc);
        m.image.mix(&from.image, &to.image, pc);
        m.marquee.mix(&from.marquee, &to.marquee, pc);
        m.favorite.mix(&from.favorite, &to.favorite, pc);
        m.cheevos.mix(&from.cheevos, &to.cheevos, pc);
        m.overlay.mix(&from.overlay, &to.overlay, pc);
        m
    }

    /// Batocera's `resize`: lays the parts out in the tile (top-left
    /// origin) from the current properties.
    pub(super) fn resize_batocera(&mut self) {
        self.calc_current_properties();
        let es = self.current_properties;
        let m = self.current_batocera(true);
        let size = es.size;
        if self.base.size() != size {
            self.base.set_size_raw(size);
        }
        let is_default = self.is_default_image;
        let pad = Vec4::new(es.padding.x, es.padding.y, es.padding.x, es.padding.y);
        let selected_padding = self.selected_properties.padding;
        let b = self.bato.as_mut().expect("batocera tile");
        b.dirty = false;

        let label_height = (size.y * m.label.size.y) as i32 as f32;
        let mut height = label_height;
        if b.label.is_none() || !m.label.visible || b.label_merged || m.label.size.x == 0.0 {
            height = 0.0;
        }
        let top = pad.y;
        let bottom = pad.w.max(height);
        let mut offset = Vec2::new(pad.x, pad.y);
        let mut area = Vec2::new(size.x - pad.x - pad.z, size.y - top - bottom);

        // Image
        {
            let mut img = self.image.borrow_mut();
            let (mode, box_size) = if m.image.loaded {
                if is_default {
                    offset.x += area.x * 0.05;
                    area.x *= 0.90;
                }
                update_image(&mut img, &m.image, offset, area, false);
                if is_default && img.get_property("roundCorners") != Some(PropValue::Float(0.0)) {
                    img.set_round_corners(0.0);
                }
                // a default image is fitted, whatever the size mode
                // (`update_image` sized it by the mode: the cache below
                // must apply the fit again)
                if is_default && m.image.size_mode != SizeMode::Max {
                    b.applied_image = None;
                    (SizeMode::Max, area)
                } else {
                    (m.image.size_mode, m.image.size * area)
                }
            } else {
                // Retrocompatibility: imagegrid.image is not defined
                img.set_origin(0.5, 0.5);
                img.set_position(offset.x + area.x / 2.0, offset.y + area.y / 2.0, 0.0);
                img.set_color_shift(es.image_color);
                img.set_reflection(m.image.reflexion);
                // a default image is fitted, never cropped
                if is_default && m.image.size_mode == SizeMode::Min {
                    (SizeMode::Max, area)
                } else {
                    (m.image.size_mode, area)
                }
            };
            // Batocera bug fixed: `size` mode sized the image from the
            // area's width twice
            if b.applied_image != Some((mode, box_size)) {
                b.applied_image = Some((mode, box_size));
                match mode {
                    SizeMode::Min => img.set_min_size_v(box_size),
                    SizeMode::Size => img.set_resize_v(box_size),
                    SizeMode::Max => img.set_max_size_v(box_size),
                }
            }

            // Recompute final image size if necessary
            if m.image.size_mode == SizeMode::Max {
                let overlay_below = b.overlay.as_ref().is_some_and(|o| {
                    o.has_image() && o.is_visible() && o.get_z_index() < img.get_z_index()
                });
                if !overlay_below {
                    let origin = img.get_origin();
                    let pos = img.get_position();
                    area = img.get_size();
                    offset = Vec2::new(pos.x - area.x * origin.x, pos.y - area.y * origin.y);
                }
            }
        }

        // Text
        // (the label of a theme without `gridtile` text is made for the
        // first default image)
        if b.label.is_none() && is_default && !b.pending_label.is_empty() {
            let mut label = create_label();
            label.set_text(&std::mem::take(&mut b.pending_label));
            b.label = Some(label);
        }
        if let Some(label) = &mut b.label {
            label.set_visible(!label.text().is_empty() && (m.label.visible || is_default));
            if m.label.visible {
                let reference = if b.label_merged { size - offset } else { size };
                let mut pos = m.label.pos * reference;
                let mut lsize = m.label.size * reference;
                // Automatic layout for not merged labels
                if m.label.pos.x < 0.0 {
                    if pad.x == 0.0 && !b.label_merged {
                        let img = self.image.borrow();
                        let (p, s) = (img.get_position(), img.get_size());
                        pos = Vec2::new(p.x - s.x / 2.0, s.y);
                        lsize = Vec2::new(s.x, label_height);
                    } else {
                        pos = Vec2::new(0.0, reference.y - label_height);
                        lsize = Vec2::new(size.x, label_height);
                    }
                }
                apply_label(label, &mut b.label_applied, &m.label, pos, lsize);
            } else if is_default {
                // the name, in white, over a default image (Batocera draws
                // it whatever the theme says of the label)
                b.label_applied = None;
                label.set_color(0xFFFFFFFF);
                label.set_glow(0x00000010, 2, Vec2::ZERO);
                label.set_opacity(255);
                label.set_position(size.x * 0.1, size.y * 0.2, 0.0);
                label.set_size(size.x - size.x * 0.2, size.y - size.y * 0.3);
            }
        }

        // Other controls (Favorite / Marquee / Overlay)
        if m.favorite.loaded
            && let Some(i) = &mut b.favorite
        {
            update_image(i, &m.favorite, offset, area, false);
        }
        if m.cheevos.loaded
            && let Some(i) = &mut b.cheevos
        {
            update_image(i, &m.cheevos, offset, area, false);
        }
        if m.marquee.loaded
            && let Some(i) = &mut b.marquee
        {
            update_image(i, &m.marquee, offset, area, true);
        }
        if m.overlay.loaded
            && let Some(i) = &mut b.overlay
        {
            update_image(i, &m.overlay, offset, area, false);
        }

        // Video
        if let Some(v) = &mut b.video
            && let Some(c) = v.playing().cloned()
        {
            let mut c = c.borrow_mut();
            let layout = if m.image.size_mode != SizeMode::Size {
                // covers the image area, its corners rounded like the image
                (true, offset + area / 2.0, area)
            } else {
                (
                    false,
                    Vec2::new(size.x / 2.0, (size.y - height) / 2.0),
                    Vec2::new(area.x, size.y - top - bottom),
                )
            };
            if v.applied_layout != Some(layout) {
                v.applied_layout = Some(layout);
                c.set_origin(0.5, 0.5);
                c.set_position(layout.1.x, layout.1.y, 0.0);
                if layout.0 {
                    c.set_min_size(layout.2.x, layout.2.y);
                } else {
                    c.set_resize(layout.2.x, layout.2.y);
                }
            }
            if layout.0
                && let Some(PropValue::Float(corners)) =
                    self.image.borrow().get_property("roundCorners")
            {
                c.set_round_corners(corners);
            }
        }

        // Background when SelectionMode == "image"
        let mut bk_pos = Vec2::ZERO;
        let mut bk_size = size;
        let image_size = self.image.borrow().get_size();
        if m.selection_image && image_size != Vec2::ZERO {
            if m.image.size_mode == SizeMode::Min {
                if !b.label_merged && b.label.is_some() && m.label.visible {
                    bk_size = Vec2::new(size.x, size.y - bottom + top);
                }
            } else {
                bk_pos = offset - selected_padding;
                bk_size = area + selected_padding * 2.0;
            }
        }

        // the background: ES's mixed colors and corner size
        let (d, s) = (&b.default.background, &b.selected.background);
        let cur = &m.background;
        let zoom = self.selected_zoom_percent.get();
        let mixing = zoom != 0.0 && zoom != 1.0;
        let center = if mixing && d.center_color != s.center_color {
            mix_colors(d.center_color, s.center_color, zoom)
        } else {
            cur.center_color
        };
        let edge = if mixing && d.edge_color != s.edge_color {
            mix_colors(d.edge_color, s.edge_color, zoom)
        } else {
            cur.edge_color
        };
        let corner = if mixing && d.corner_size != s.corner_size {
            d.corner_size * (1.0 - zoom) + s.corner_size * zoom
        } else {
            cur.corner_size
        };
        // ninepatch padding: the frame shrinks (grows when negative)
        let p = cur.padding;
        let position = Vec3::new(bk_pos.x + p.x, bk_pos.y + p.y, 0.0);
        let bg_size = Vec2::new(bk_size.x - p.x - p.z, bk_size.y - p.y - p.w);
        let animate = (cur.animate_color, cur.animate_time);
        let applied = &mut b.applied_background;
        let mut bg = self.background.borrow_mut();
        if *applied.0 != *cur.path {
            bg.set_image_path(&cur.path);
            applied.0 = cur.path.clone();
        }
        if applied.1 != corner {
            bg.set_corner_size_v(corner);
            applied.1 = corner;
        }
        if applied.2 != center {
            bg.set_center_color(center);
            applied.2 = center;
        }
        if applied.3 != edge {
            bg.set_edge_color(edge);
            applied.3 = edge;
        }
        if applied.4 != animate {
            bg.set_animate_color(animate.0);
            bg.set_animate_timing(animate.1);
            applied.4 = animate;
        }
        if applied.5 != position {
            bg.set_position(position.x, position.y, 0.0);
            applied.5 = position;
        }
        if applied.6 != bg_size {
            bg.set_size_v(bg_size);
            applied.6 = bg_size;
        }
    }

    /// Batocera's `update` part: the parts' animations, the image's late
    /// load, and the layout when it changed.
    pub(super) fn update_batocera(&mut self, delta_time: i32) {
        let image_loaded = self.image.borrow().get_texture_size() != Vec2i::new(0, 0);
        let b = self.bato.as_mut().expect("batocera tile");
        for i in [
            &mut b.marquee,
            &mut b.favorite,
            &mut b.cheevos,
            &mut b.overlay,
        ]
        .into_iter()
        .flatten()
        {
            i.update(delta_time);
        }
        if let Some(l) = &mut b.label {
            l.update(delta_time);
        }
        for e in &b.extras {
            e.borrow_mut().update(delta_time);
        }
        if image_loaded != b.image_loaded {
            b.image_loaded = image_loaded;
            b.dirty = true;
        }
        // the video (a child: updated with the tile's children) moves the
        // layout while it fades in, and when it starts or stops
        if let Some(v) = &mut b.video
            && let Some(c) = &v.component
        {
            let state = {
                let c = c.borrow();
                (c.is_playing(), c.is_fading())
            };
            if state.0 && state.1 || state != v.state {
                b.dirty = true;
            }
            if !state.0 {
                v.applied_layout = None;
            }
            v.state = state;
        }
        if b.dirty {
            self.resize_batocera();
        }
    }

    /// Batocera's `render` / `renderContent`.
    pub(super) fn render_batocera(&mut self, parent_trans: &Transform) {
        if !self.visible {
            return;
        }
        // ES quirk kept: the tile's transform is reversed
        let trans = self.get_transform() * *parent_trans;
        let m = self.current_batocera(false);
        let size = self.base.size();
        let b = self.bato.as_mut().expect("batocera tile");

        let is_max = m.image.size_mode == SizeMode::Max;
        if is_max && b.image_loaded || !is_max {
            self.background.borrow_mut().render(&trans);
        }

        let is_min = !self.is_default_image && m.image.size_mode == SizeMode::Min;
        if is_min {
            let padding = m_padding(&self.current_properties);
            let top = padding.y;
            let mut bottom = top;
            if b.label.is_some() && m.label.visible && !b.label_merged {
                bottom = (top as i32).max((size.y * m.label.size.y) as i32) as f32;
            }
            let mut tx = trans;
            tx.translate(Vec3::new(padding.x, top, 0.0));
            let t = tx.translation();
            let x = math::round(t.x) as i32;
            let y = math::round(t.y) as i32;
            let w = math::round((size.x - 2.0 * padding.x) * tx.m[0]) as i32;
            let h = math::round((size.y - top - bottom) * tx.m[5]) as i32;
            renderer::push_clip_rect(Vec2i::new(x, y), Vec2i::new(w, h));
        }

        let ref_z = self.image.borrow().get_z_index();
        let mut overlay_drawn = false;
        if let Some(o) = &mut b.overlay
            && o.has_image()
            && o.is_visible()
            && o.get_z_index() < ref_z
        {
            o.render(&trans);
            overlay_drawn = true;
        }
        for e in &b.extras {
            let mut e = e.borrow_mut();
            if e.is_visible() && e.get_z_index() < ref_z {
                e.render(&trans);
            }
        }
        let video = b.video.as_ref().and_then(|v| {
            v.component
                .as_ref()
                .filter(|_| self.selected && !v.path.is_empty())
        });
        let covered = video.is_some_and(|c| {
            let c = c.borrow();
            c.is_playing() && !c.is_fading()
        });
        if !is_min || !covered {
            self.image.borrow_mut().render(&trans);
        }
        if let Some(c) = video {
            c.borrow_mut().render(&trans);
        }
        if !b.label_merged && is_min {
            renderer::pop_clip_rect();
        }

        // the parts above the image, by z-index (stable; the list's buffer
        // is kept between frames)
        let mut parts = std::mem::take(&mut b.order);
        parts.clear();
        for (i, e) in b.extras.iter().enumerate() {
            let e = e.borrow();
            if e.is_visible() && e.get_z_index() >= ref_z {
                parts.push((e.get_z_index(), Part::Extra(i)));
            }
        }
        match &b.marquee {
            Some(mq) if mq.has_image() => parts.push((mq.get_z_index(), Part::Marquee)),
            _ => {
                if let Some(l) = &b.label {
                    parts.push((l.get_z_index(), Part::Label));
                }
            }
        }
        if let Some(f) = b
            .favorite
            .as_ref()
            .filter(|f| f.has_image() && f.is_visible())
        {
            parts.push((f.get_z_index(), Part::Favorite));
        }
        if let Some(c) = b
            .cheevos
            .as_ref()
            .filter(|c| c.has_image() && c.is_visible())
        {
            parts.push((c.get_z_index(), Part::Cheevos));
        }
        if let Some(o) = b
            .overlay
            .as_ref()
            .filter(|o| o.has_image() && o.is_visible() && !overlay_drawn)
        {
            parts.push((o.get_z_index(), Part::Overlay));
        }
        parts.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(_, part) in &parts {
            match part {
                Part::Extra(i) => b.extras[i].borrow_mut().render(&trans),
                Part::Marquee => b.marquee.as_mut().unwrap().render(&trans),
                Part::Label => b.label.as_mut().unwrap().render(&trans),
                Part::Favorite => b.favorite.as_mut().unwrap().render(&trans),
                Part::Cheevos => b.cheevos.as_mut().unwrap().render(&trans),
                Part::Overlay => b.overlay.as_mut().unwrap().render(&trans),
            }
        }
        b.order = parts;

        if b.label_merged && is_min {
            renderer::pop_clip_rect();
        }
    }

    /// Whether the tile is themed by a `batocera` theme.
    pub fn is_batocera(&self) -> bool {
        self.bato.is_some()
    }

    /// `setLabel` (batocera themes).
    pub fn set_label(&mut self, name: &str) {
        let Some(b) = &mut self.bato else {
            return;
        };
        let Some(label) = &mut b.label else {
            // no label yet: kept for a default image
            if b.pending_label != name {
                b.pending_label.clear();
                b.pending_label.push_str(name);
                b.dirty |= self.is_default_image;
            }
            return;
        };
        if label.text() == name {
            return;
        }
        label.set_text(name);
        b.dirty = true;
    }

    /// `setMarquee` (batocera themes with a `gridtile.marquee`).
    pub fn set_marquee(&mut self, path: &str) {
        let Some(b) = &mut self.bato else {
            return;
        };
        let Some(marquee) = &mut b.marquee else {
            return;
        };
        if b.current_marquee == path {
            return;
        }
        b.current_marquee.clear();
        b.current_marquee.push_str(path);
        marquee.set_image(path, false);
        b.dirty = true;
    }

    /// `setVideo(path, defaultDelay)`: the video the tile plays once
    /// selected (batocera grids with `showVideoAtDelay`), and its start
    /// delay in milliseconds (`None` keeps it).
    pub fn set_video(&mut self, path: &str, default_delay: Option<u32>) {
        let Some(v) = self.bato.as_mut().and_then(|b| b.video.as_mut()) else {
            return;
        };
        if v.path == path {
            return;
        }
        v.path.clear();
        v.path.push_str(path);
        if let Some(delay) = default_delay {
            v.delay = Some(delay);
            if let Some(c) = &v.component {
                c.borrow_mut().set_start_delay(delay);
            }
        }
        if path.is_empty() {
            self.stop_video();
        }
        if let Some(b) = &mut self.bato {
            b.dirty = true;
        }
    }

    /// Whether the tile has a per-tile video (the grid's
    /// `showVideoAtDelay`).
    pub fn has_video(&self) -> bool {
        self.bato.as_ref().is_some_and(|b| b.video.is_some())
    }

    /// The per-tile video component, once created.
    #[cfg(test)]
    pub fn video(&self) -> Option<&Rc<RefCell<VideoComponent>>> {
        self.bato
            .as_ref()
            .and_then(|b| b.video.as_ref())
            .and_then(|v| v.component.as_ref())
    }

    /// `startVideo`: the selected tile plays its video (the component is
    /// created the first time), sized for the selected tile so the player
    /// decodes at that size.
    pub(super) fn start_video(&mut self) {
        let size = self.selected_properties.size;
        let Some(b) = &mut self.bato else {
            return;
        };
        let cover = b.selected.image.size_mode == SizeMode::Min;
        let showing = b.showing;
        let Some(v) = &mut b.video else {
            return;
        };
        if v.component.is_none() {
            if v.path.is_empty() {
                return;
            }
            let c = create_tile_video(v);
            if showing {
                c.borrow_mut().on_show();
            }
            self.base.add_child(gui_component::as_ref(&c));
            v.component = Some(c);
        }
        let Some(c) = &v.component else {
            return;
        };
        let mut c = c.borrow_mut();
        // Inform video component about size before staring in order to be
        // able to use OptimizeVideo parameter
        if v.applied_start != Some((cover, size)) {
            v.applied_start = Some((cover, size));
            v.applied_layout = None;
            if cover {
                c.set_min_size(size.x, size.y);
            } else {
                c.set_resize(size.x, size.y);
            }
        }
        c.set_video(&v.path);
    }

    /// `stopVideo`.
    pub(super) fn stop_video(&mut self) {
        if let Some(c) = self
            .bato
            .as_ref()
            .and_then(|b| b.video.as_ref())
            .and_then(|v| v.component.as_ref())
        {
            c.borrow_mut().set_video("");
        }
    }

    /// The flag the selection animation raises when it ends, for the
    /// video to start (a batocera tile with a video only).
    pub(super) fn video_start_flag(&self) -> Option<Rc<Cell<bool>>> {
        self.bato
            .as_ref()
            .and_then(|b| b.video.as_ref())
            .map(|v| v.start_pending.clone())
    }

    /// `hasMarquee`.
    pub fn has_marquee(&self) -> bool {
        self.bato.as_ref().is_some_and(|b| b.marquee.is_some())
    }

    /// `setFavorite`.
    pub fn set_favorite(&mut self, favorite: bool) {
        if let Some(f) = self.bato.as_mut().and_then(|b| b.favorite.as_mut())
            && f.is_visible() != favorite
        {
            f.set_visible(favorite);
            self.bato.as_mut().unwrap().dirty = true;
        }
    }

    /// `setCheevos`.
    pub fn set_cheevos(&mut self, cheevos: bool) {
        if let Some(c) = self.bato.as_mut().and_then(|b| b.cheevos.as_mut())
            && c.is_visible() != cheevos
        {
            c.set_visible(cheevos);
            self.bato.as_mut().unwrap().dirty = true;
        }
    }

    /// `hasFavoriteMedia`: the favorite flag is drawn by the tile (or a
    /// themed child bound to it).
    pub fn has_favorite_media(&self) -> bool {
        self.bato.as_ref().is_some_and(|b| {
            b.favorite.is_some()
                || b.extras.iter().any(|e| {
                    let mut e = e.borrow_mut();
                    theme_ext::as_themed(&mut *e).is_some_and(|t| {
                        t.theme_ext().is_some_and(|x| {
                            x.bindings
                                .iter()
                                .any(|(_, binding)| binding.source() == "{game:favorite}")
                        })
                    })
                })
        })
    }

    /// Marks the layout to compute again (an image or a size changed).
    pub(super) fn invalidate_batocera(&mut self) {
        if let Some(b) = &mut self.bato {
            b.dirty = true;
            b.image_loaded = self.image.borrow().get_texture_size() != Vec2i::new(0, 0);
        }
    }

    /// `handleStoryBoard`: the selection plays the themed children's
    /// `activate` / `deactivate` storyboards (`scroll` when deselected
    /// without one).
    pub(super) fn handle_storyboard(&mut self, activate: bool) {
        let Some(b) = &self.bato else {
            return;
        };
        let event = if activate { "activate" } else { "deactivate" };
        for comp in &b.extras {
            let mut c = comp.borrow_mut();
            let Some(t) = theme_ext::as_themed(&mut *c) else {
                continue;
            };
            if theme_ext::is_storyboard_running(t, "activate")
                || theme_ext::is_storyboard_running(t, "deactivate")
            {
                theme_ext::deselect_storyboard(t, false);
            }
            if theme_ext::select_storyboard(t, event) {
                theme_ext::start_storyboard(t);
                c.update(0);
            } else if theme_ext::select_storyboard(t, "") {
                if !theme_ext::is_storyboard_running(t, "") {
                    theme_ext::start_storyboard(t);
                    c.update(0);
                }
            } else if !activate {
                if theme_ext::is_storyboard_running(t, "scroll") {
                    theme_ext::deselect_storyboard(t, false);
                }
                if theme_ext::select_storyboard(t, "scroll") {
                    theme_ext::start_storyboard(t);
                    c.update(0);
                }
            }
        }
    }

    /// Batocera's `onShow`.
    pub(super) fn on_show_batocera(&mut self) {
        let selected = self.selected;
        let Some(b) = &mut self.bato else {
            return;
        };
        b.showing = true;
        for i in [
            &mut b.marquee,
            &mut b.favorite,
            &mut b.cheevos,
            &mut b.overlay,
        ]
        .into_iter()
        .flatten()
        {
            i.on_show();
        }
        if let Some(l) = &mut b.label {
            l.on_show();
        }
        for e in &b.extras {
            e.borrow_mut().on_show();
        }
        if selected {
            self.handle_storyboard(true);
        } else if let Some(b) = &self.bato {
            for comp in &b.extras {
                let mut c = comp.borrow_mut();
                if let Some(t) = theme_ext::as_themed(&mut *c)
                    && (theme_ext::select_storyboard(t, "")
                        || theme_ext::select_storyboard(t, "scroll"))
                {
                    theme_ext::start_storyboard(t);
                }
            }
        }
        self.resize();
    }

    /// Batocera's `onHide`.
    pub(super) fn on_hide_batocera(&mut self) {
        let selected = self.selected;
        let Some(b) = &mut self.bato else {
            return;
        };
        b.showing = false;
        for i in [
            &mut b.marquee,
            &mut b.favorite,
            &mut b.cheevos,
            &mut b.overlay,
        ]
        .into_iter()
        .flatten()
        {
            i.on_hide();
        }
        if let Some(l) = &mut b.label {
            l.on_hide();
        }
        for e in &b.extras {
            let mut c = e.borrow_mut();
            c.on_hide();
            if selected
                && let Some(t) = theme_ext::as_themed(&mut *c)
                && theme_ext::is_storyboard_running(t, "")
            {
                theme_ext::deselect_storyboard(t, true);
            }
        }
    }

    /// The label (batocera themes with a `gridtile` text).
    #[cfg(test)]
    pub fn label(&self) -> Option<&TextComponent> {
        self.bato.as_ref().and_then(|b| b.label.as_deref())
    }

    /// The favorite flag image (batocera themes with a
    /// `gridtile.favorite`).
    #[cfg(test)]
    pub fn favorite(&self) -> Option<&ImageComponent> {
        self.bato.as_ref().and_then(|b| b.favorite.as_deref())
    }
}

/// Batocera's `createVideo` and the theming of `applyTheme`: a video
/// player growing from its center (`SIZE` effect) after a short delay,
/// above the image, themed by the tile's video element (its path aside),
/// then given the grid's delay.
fn create_tile_video(v: &TileVideo) -> Rc<RefCell<VideoComponent>> {
    let c = video_backend::create_video_component(VideoUse::GameList);
    {
        let mut c = c.borrow_mut();
        c.set_effect(VideoEffect::Size);
        c.set_origin(0.5, 0.5);
        c.set_start_delay(VIDEO_DELAY);
        c.set_default_z_index(11.0);
        c.set_z_index(11.0);
        if let Some(element) = v.element {
            c.apply_theme(
                &v.theme,
                &v.view,
                element,
                theme_flags::ALL ^ theme_flags::PATH,
            );
            // Batocera's theming keeps the effect unless the element sets
            // one (the views' videos default to `bump`)
            let has_effect = v
                .theme
                .get_element(&v.view, element, "video")
                .is_some_and(|e| e.has("effect"));
            if !has_effect {
                c.set_effect(VideoEffect::Size);
            }
        }
        if let Some(delay) = v.delay {
            c.set_start_delay(delay);
        }
    }
    c
}

/// `removeChild(mVideo); delete mVideo;`
fn bato_remove_video(
    base: &mut crate::core::gui_component::GuiComponentBase,
    c: &Rc<RefCell<VideoComponent>>,
) {
    base.remove_child(&gui_component::as_ref(c));
}

/// The current padding as a rectangle (ES's pair: left = right, top =
/// bottom).
fn m_padding(cur: &super::CurrentProperties) -> Vec4 {
    Vec4::new(cur.padding.x, cur.padding.y, cur.padding.x, cur.padding.y)
}

/// `GridImageProperties::updateImageComponent`.
fn update_image(
    image: &mut ImageComponent,
    p: &ImageProps,
    offset: Vec2,
    parent: Vec2,
    disable_size: bool,
) {
    image.set_position(
        offset.x + p.pos.x * parent.x,
        offset.y + p.pos.y * parent.y,
        0.0,
    );
    let size = p.size * parent;
    let mode = (image.target_size(), image.target_is_max());
    if !disable_size && p.size_mode == SizeMode::Size {
        if mode != (size, false) {
            image.set_resize_v(size);
        }
    } else if p.size_mode == SizeMode::Min {
        image.set_min_size_v(size);
    } else if mode != (size, true) {
        image.set_max_size_v(size);
    }
    image.set_origin(p.origin.x, p.origin.y);
    image.set_color_shift(p.color);
    image.set_color_shift_end(p.color_end);
    image.set_reflection(p.reflexion);
    if image.get_property("roundCorners") != Some(PropValue::Float(p.round_corners)) {
        image.set_round_corners(p.round_corners);
    }
}

/// `GridTextProperties::updateTextComponent`, each setter called only when
/// its value changed (they rebuild the text or its glow).
fn apply_label(
    label: &mut TextComponent,
    applied: &mut Option<LabelApplied>,
    p: &TextProps,
    pos: Vec2,
    size: Vec2,
) {
    let current = label.get_font();
    let font_size = if p.font_size > 0.0 {
        // ES's font size rule (project decision C2): the screen height
        ((p.font_size * renderer::get_screen_height() as f32) as i32).max(1)
    } else {
        current
            .as_ref()
            .map_or(font::font_size_medium() as i32, |f| f.get_size())
    };
    let font_path: Rc<str> = if !p.font_path.is_empty() {
        p.font_path.clone()
    } else {
        Rc::from(
            current
                .as_ref()
                .map_or(Font::get_default_path(), |f| f.get_path()),
        )
    };
    let next = LabelApplied {
        pos,
        size,
        color: p.color,
        back_color: p.back_color,
        glow: (p.glow_color, p.glow_size as i32),
        scroll: p.auto_scroll,
        font: (font_size, font_path),
    };
    let old = applied.take();
    if old.as_ref().is_none_or(|o| o.font != next.font) {
        let font = Font::get(next.font.0, &next.font.1);
        if current.as_ref().is_none_or(|c| !Rc::ptr_eq(c, &font)) {
            label.set_font(Some(font));
        }
    }
    if old.as_ref().is_none_or(|o| o.pos != next.pos) {
        label.set_position(pos.x, pos.y, 0.0);
    }
    if old.as_ref().is_none_or(|o| o.size != next.size) {
        label.set_size(size.x, size.y);
    }
    if old.as_ref().is_none_or(|o| o.color != next.color) {
        label.set_color(next.color);
    }
    if old.as_ref().is_none_or(|o| o.back_color != next.back_color) {
        label.set_background_color(next.back_color);
    }
    if old.as_ref().is_none_or(|o| o.glow != next.glow) {
        label.set_glow(next.glow.0, next.glow.1, Vec2::ZERO);
    }
    if old.as_ref().is_none_or(|o| o.scroll != next.scroll) {
        label.set_auto_scroll(if next.scroll {
            AutoScroll::Horizontal
        } else {
            AutoScroll::None
        });
    }
    *applied = Some(next);
}
