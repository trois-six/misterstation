//! Port of `es-core/src/components/ImageComponent.{h,cpp}`.
//!
//! Vertices and texture coordinates are computed exactly like ES: textures
//! are stored bottom-up (FreeImage order), so the top edge of the quad
//! samples `v = 1` (`py` for tiled textures) and the bottom edge `v = 0`.
//! They are rebuilt only when ES rebuilds them (size, crop, flip, texture
//! or color change), never per frame.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

use super::image_playlist::{ImagePlaylist, M3uPlaylist, M3uState, Playlist};
use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::help_prompt::HelpPrompt;
use crate::core::image_io::{self, MaxSizeInfo};
use crate::core::math::{self, Transform, Vec2, Vec2i, Vec3, Vec4};
use crate::core::renderer::effects::ImageEffects;
use crate::core::renderer::{self, Vertex};
use crate::core::resources::animated_image::{self, AnimatedImage};
use crate::core::resources::texture_resource::{self, BakedTexture, DrawBound, TextureResource};
use crate::core::settings;
use crate::core::theme_data::{self, ThemeData, ThemeElement, theme_flags};

/// `SDL_GetTicks`: milliseconds since the first call (only used in debug
/// logs).
fn get_ticks() -> u32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u32
}

/// `Math::min` (`a < b ? a : b`).
fn min(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

/// `Math::max` (`a > b ? a : b`).
fn max(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// `Renderer::convertColor`: the renderer takes ES colors (`0xRRGGBBAA`)
/// and each backend converts, so this is the identity.
fn convert_color(color: u32) -> u32 {
    color
}

/// Not in ES (see `docs/porting/app-views.md`): where an image that loads
/// its file later stands ([`ImageComponent::set_deferred`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Deferral {
    /// Loaded as ES loads it.
    #[default]
    No,
    /// The next file set is loaded later.
    Wanted,
    /// Its texture is not read yet (no size, not laid out). `queued`: on
    /// the loader thread's queue.
    Unread { queued: bool },
    /// Laid out; its texture's pixels (an SVG's raster at the size laid
    /// out) still to load. `queued`: on the loader thread's queue.
    Laid { queued: bool },
}

/// `class ImageComponent`.
pub struct ImageComponent {
    base: GuiComponentBase,

    target_size: Vec2,

    flip_x: bool,
    flip_y: bool,
    target_is_max: bool,
    target_is_min: bool,

    vertices: [Vertex; 4],

    color_shift: u32,
    color_shift_end: u32,
    color_gradient_horizontal: bool,

    default_path: String,
    texture_path: String,

    texture: Option<Rc<TextureResource>>,
    fade_opacity: u8,
    fading: bool,
    force_load: bool,
    dynamic: bool,
    rotate_by_target_size: bool,
    async_pending: bool,
    async_start_time: u32,
    /// Batocera's `AsyncImages`: the pending texture is queued for loading
    /// at the image's next draw (see [`ImageComponent::set_file_image`]).
    load_on_draw: bool,
    /// Batocera's `mLoadingTexture`: the next image of an image that does
    /// not fade (`autoFade` false, playlists), loading while the current
    /// one stays drawn.
    loading_texture: Option<Rc<TextureResource>>,

    top_left_crop: Vec2,
    bottom_right_crop: Vec2,

    /// `OptimizeVRAM`: the largest box the owner will size the image to
    /// (a grid tile's selected size), on top of the target size.
    draw_hint: Vec2,
    /// `OptimizeVRAM`: the draw bound told to the texture (infinite: none,
    /// kept whole), checked against the drawn size at render.
    vram_bound: Vec2,
    /// Batocera's loading: the `MaxSizeInfo` told to the texture.
    vram_max: Option<MaxSizeInfo>,
    /// `OptimizeVRAM`: the draw bound to tell the texture at the next draw
    /// (an image that is never drawn, hidden or inside a hidden video,
    /// doesn't make a texture it shares reload).
    pending_bound: Option<Option<DrawBound>>,

    /// Batocera's `mLinear`: the texture is filtered with `GL_LINEAR`
    /// both ways (`setIsLinear`, `linearSmooth`), with Batocera's
    /// rendering only (see `renderer::set_texture_linear`).
    linear: bool,

    /// Batocera's shared state (`None` for RetroPie themes).
    ext: Option<Box<ThemeExt>>,
    /// Batocera's image properties (`None` for RetroPie themes).
    bato: Option<Box<ImageBatocera>>,

    /// Not in ES: an image whose file loads later (see [`Deferral`]).
    deferral: Deferral,
    /// Not in ES: a frame met the deferred image without drawing it (off
    /// the screen, or while its view moved): its update loads it on the
    /// loader thread ([`Self::advance_deferred`]).
    deferred_met: bool,
    /// Not in ES (Degauss's artwork scale factor): the image shows a
    /// game's artwork, sized for the display's shape
    /// ([`ARTWORK_ASPECT_RATIO`]) rather than for square pixels.
    artwork: bool,
}

/// The setting of the display's shape game artwork is sized for (Degauss's
/// "Artwork Scale Factor"): `""` (FRAMEBUFFER, the default: square
/// pixels, ES's sizes), `4:3` or `16:9`. With a framebuffer of another
/// shape (a 15 kHz CRT mode such as 640x240 or 352x240 shown on a 4:3
/// screen) its pixels are not square on the display: the game lists'
/// artwork keeps its own shape there instead of the framebuffer's. A
/// framebuffer of the chosen shape (every HDMI mode at 16:9) is left as it
/// is, pixel for pixel. Logos, theme images and the screensaver are not
/// artwork.
pub const ARTWORK_ASPECT_RATIO: &str = "ArtworkAspectRatio";

/// The factor [`ARTWORK_ASPECT_RATIO`] gives the width of artwork, in
/// framebuffer pixels, to keep its shape on the display: the inverse of a
/// framebuffer pixel's aspect ratio there (`(den * w) / (num * h)` for a
/// `num:den` display and a `w`x`h` framebuffer). `None` for square pixels:
/// the setting at FRAMEBUFFER, or a framebuffer of the display's shape
/// (compared in integers, so a 16:9 framebuffer never gets a factor of
/// almost 1). Read when an image is sized, not per frame.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "screen pixels, far below 2^24")]
pub fn artwork_width_factor() -> Option<f32> {
    let (num, den) = settings::get_string_with(ARTWORK_ASPECT_RATIO, |v| match v {
        "4:3" => (4i64, 3i64),
        "16:9" => (16, 9),
        _ => (0, 0),
    });
    if num == 0 {
        return None;
    }
    let w = i64::from(renderer::get_screen_width());
    let h = i64::from(renderer::get_screen_height());
    if w <= 0 || h <= 0 || num * h == den * w {
        return None;
    }
    Some((den * w) as f32 / (num * h) as f32)
}

/// `ALIGN_LEFT` / `ALIGN_TOP`, `ALIGN_CENTER`, `ALIGN_RIGHT` /
/// `ALIGN_BOTTOM` of Batocera's image alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageAlign {
    Start,
    #[default]
    Center,
    End,
}

/// The image properties of the `batocera` dialect.
#[derive(Debug)]
struct ImageBatocera {
    /// `reflexion`: alpha of the mirror's top and bottom.
    reflection: Vec2,
    /// `reflexionOnFrame`: mirror under the target box.
    reflect_on_frame: bool,
    horizontal_alignment: ImageAlign,
    vertical_alignment: ImageAlign,
    /// `roundCorners`: < 1 a fraction of the largest side, else pixels.
    /// Negative: the corners of the box the image is fitted in (upstream
    /// d81af2da).
    round_corners: f32,
    /// `saturation` (above 1 over-saturates).
    saturation: f32,
    /// The bundled `<shader>` baked by the software renderer, if any.
    shader: Option<(String, Vec<(String, String)>)>,
    /// `shader.enabled`.
    shader_enabled: bool,
    /// `autoFade`.
    allow_fading: bool,
    /// The baked variant drawn instead of the texture, and what it was
    /// baked for (texture, size, corner outset).
    baked: Option<(Rc<BakedTexture>, usize, Vec2, Vec4)>,
    /// `mPlaylist`: the animation or `.m3u` list the image shows.
    playlist: Option<Playlist>,
    /// `shared` false: the share id of the image's textures (0: shared
    /// with every image).
    share: u64,
    /// `mShowing` (for the playlists' `onShow`).
    showing: bool,
    /// `mPath`: the file last set (`getValue`).
    path: String,
}

impl Default for ImageBatocera {
    fn default() -> Self {
        Self {
            reflection: Vec2::ZERO,
            reflect_on_frame: false,
            horizontal_alignment: ImageAlign::Center,
            vertical_alignment: ImageAlign::Center,
            round_corners: 0.0,
            saturation: 1.0,
            shader: None,
            shader_enabled: true,
            allow_fading: true,
            baked: None,
            playlist: None,
            share: 0,
            showing: false,
            path: String::new(),
        }
    }
}

/// How far a box of `target` pixels goes beyond what is drawn in `size`
/// pixels in it at `origin`: left, top, right, bottom.
pub(super) fn outset_of(target: Vec2, size: Vec2, origin: Vec2) -> Vec4 {
    let margin = Vec2::new((target.x - size.x).max(0.0), (target.y - size.y).max(0.0));
    let (left, top) = (margin.x * origin.x, margin.y * origin.y);
    Vec4::new(left, top, margin.x - left, margin.y - top)
}

impl ImageBatocera {
    /// The effects baked into the drawn texture.
    fn effects(&self, size: Vec2, corner_outset: Vec4) -> ImageEffects {
        let (radius, outset) = (self.round_corners.abs(), corner_outset);
        let rounded = size + Vec2::new(outset.x + outset.z, outset.y + outset.w);
        let mut fx = ImageEffects {
            saturation: self.saturation,
            corner_radius: if radius < 1.0 {
                rounded.x.max(rounded.y) * radius
            } else {
                radius
            },
            corner_outset,
            ..ImageEffects::default()
        };
        if self.shader_enabled
            && let Some((path, params)) = &self.shader
            && let Some(with) = fx.with_shader(path, params)
        {
            fx = with;
        }
        fx
    }
}

impl Default for ImageComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageComponent {
    /// `ImageComponent(window)`: `forceLoad = false`, `dynamic = true`.
    pub fn new() -> Self {
        Self::new_ex(false, true)
    }

    /// `ImageComponent(window, forceLoad, dynamic)`.
    pub fn new_ex(force_load: bool, dynamic: bool) -> Self {
        let mut c = Self {
            base: GuiComponentBase::new(),
            target_size: Vec2::new(0.0, 0.0),
            flip_x: false,
            flip_y: false,
            target_is_max: false,
            target_is_min: false,
            vertices: [Vertex::default(); 4],
            color_shift: 0xFFFFFFFF,
            color_shift_end: 0xFFFFFFFF,
            color_gradient_horizontal: true,
            default_path: String::new(),
            texture_path: String::new(),
            texture: None,
            fade_opacity: 0,
            fading: false,
            force_load,
            dynamic,
            rotate_by_target_size: false,
            async_pending: false,
            async_start_time: 0,
            load_on_draw: false,
            loading_texture: None,
            top_left_crop: Vec2::new(0.0, 0.0),
            bottom_right_crop: Vec2::new(1.0, 1.0),
            draw_hint: Vec2::ZERO,
            vram_bound: Vec2::new(f32::INFINITY, f32::INFINITY),
            vram_max: None,
            pending_bound: None,
            linear: false,
            ext: None,
            bato: None,
            deferral: Deferral::No,
            deferred_met: false,
            artwork: false,
        };
        c.update_colors();
        c
    }

    /// Not in ES (the system view's assets load visible first, the others
    /// in the background): the next file set is not read when it is set. It
    /// is read, the image laid out and its texture loaded as ES would have
    /// loaded it when set, at the latest before the image is drawn
    /// ([`Self::load_deferred_now`], from [`GuiComponent::render`]), or
    /// earlier on the loader thread ([`Self::advance_deferred`]): once
    /// loaded, the image is the one ES makes, pixel for pixel. Not for
    /// Batocera's `AsyncImages` loads, already made when the image is
    /// drawn.
    pub fn set_deferred(&mut self) {
        if self.deferral == Deferral::No {
            self.deferral = Deferral::Wanted;
        }
    }

    /// Not in ES: whether the image's file is still to be loaded
    /// ([`Self::set_deferred`]).
    #[must_use]
    pub fn is_deferred(&self) -> bool {
        matches!(
            self.deferral,
            Deferral::Unread { .. } | Deferral::Laid { .. }
        )
    }

    /// Not in ES: the deferred image is loaded at once, as ES loads it
    /// when its file is set: its texture read, the image laid out, and a
    /// non-dynamic texture (an SVG's raster at the size laid out) loaded;
    /// a dynamic one is then loaded by ES's own means (at its first draw,
    /// on the loader thread, as when ES sets its file).
    pub fn load_deferred_now(&mut self) {
        if !self.is_deferred() {
            return;
        }
        let Some(texture) = self.texture.clone() else {
            return;
        };
        if let Deferral::Unread { .. } = self.deferral {
            // (a texture whose size is known was read by the loader thread)
            if !texture.update_texture_size() {
                texture.load_now();
            }
            self.deferral = Deferral::Laid { queued: false };
            self.resize();
        }
        if texture.is_owned() && texture.is_load_pending() {
            texture.load_now();
        }
        self.end_deferral(&texture);
    }

    /// Not in ES: one step of the deferred image's loading on the loader
    /// thread: its texture queued, the image laid out once the texture
    /// was read, then its pixels queued (an SVG's raster at its size).
    /// Each step waits for the loader thread, which wakes the main loop
    /// when it is done. True once the image is loaded.
    pub fn advance_deferred(&mut self) -> bool {
        if !self.is_deferred() {
            return true;
        }
        let Some(texture) = self.texture.clone() else {
            return true;
        };
        // (out of the loader thread's queue while a game ran)
        if texture.take_unqueued() {
            self.deferral = match self.deferral {
                Deferral::Unread { .. } => Deferral::Unread { queued: false },
                _ => Deferral::Laid { queued: false },
            };
        }
        if let Deferral::Unread { queued } = self.deferral {
            if !texture.update_texture_size() {
                if !queued {
                    texture.load_in_background();
                    self.deferral = Deferral::Unread { queued: true };
                }
                return false;
            }
            self.deferral = Deferral::Laid { queued: false };
            self.resize();
        }
        if let Deferral::Laid { queued } = self.deferral
            && texture.is_load_pending()
        {
            if !queued {
                texture.load_in_background();
                self.deferral = Deferral::Laid { queued: true };
            }
            return false;
        }
        self.end_deferral(&texture);
        true
    }

    /// Not in ES: the deferred image's next load is put at the front of
    /// the loader thread's queue (the image is about to be drawn).
    pub fn hurry_deferred(&mut self) {
        if !self.is_deferred() {
            return;
        }
        let Some(texture) = self.texture.clone() else {
            return;
        };
        match self.deferral {
            Deferral::Unread { .. } => {
                texture.load_in_background();
                self.deferral = Deferral::Unread { queued: true };
            }
            Deferral::Laid { .. } if texture.is_load_pending() => {
                texture.load_in_background();
                self.deferral = Deferral::Laid { queued: true };
            }
            _ => {}
        }
    }

    /// The deferred image is loaded: from now on, as ES's.
    fn end_deferral(&mut self, texture: &TextureResource) {
        self.deferral = Deferral::No;
        self.deferred_met = false;
        texture.end_deferral();
    }

    /// Not in ES: whether the deferred image, drawn under `parent_trans`,
    /// can show in this frame (see `renderer::may_show`): its area once
    /// laid out, or before, the area its target size gives (its size is at
    /// most that), unbounded along an axis the target size leaves free.
    fn deferred_may_show(&mut self, parent_trans: &Transform) -> bool {
        /// Far enough on any screen.
        const FREE: f32 = 1.0e7;
        let size = self.base.size();
        let (lo, hi) = if size.x > 0.0 && size.y > 0.0 {
            (Vec2::ZERO, size)
        } else {
            let (t, o) = (self.target_size, self.base.origin);
            let axis = |t: f32, o: f32| {
                if t > 0.0 {
                    (-o * t, (1.0 - o) * t)
                } else {
                    (-FREE, FREE)
                }
            };
            let ((x0, x1), (y0, y1)) = (axis(t.x, o.x), axis(t.y, o.y));
            (Vec2::new(x0, y0), Vec2::new(x1, y1))
        };
        renderer::may_show(&(*parent_trans * self.get_transform()), lo, hi)
    }

    /// `getTextureSize`: the size of the current texture, or (0, 0) if none
    /// is loaded. May be different than drawn size (use `get_size` for
    /// that).
    pub fn get_texture_size(&self) -> Vec2i {
        match &self.texture {
            Some(texture) => texture.get_size(),
            None => Vec2i::new(0, 0),
        }
    }

    /// `resize`: calculates the correct `mSize` from our resizing
    /// information (set by `set_resize` / `set_max_size`). Used internally
    /// whenever the resizing parameters or texture change.
    fn resize(&mut self) {
        let Some(texture) = self.texture.clone() else {
            return;
        };

        let mut texture_size = texture.get_source_image_size();
        if texture_size == Vec2::ZERO {
            return;
        }
        // Degauss's artwork scale factor: the artwork's shape on the
        // display (nothing changes with square pixels)
        let artwork_factor = if self.artwork {
            artwork_width_factor()
        } else {
            None
        };
        if let Some(factor) = artwork_factor {
            texture_size.x *= factor;
        }

        // ES rounds the size (an SVG is rasterized at whole pixels); with
        // Batocera's rendering it stays as computed (Batocera commented
        // the rounding out) and only the rasterization size is rounded
        let round: fn(f32) -> f32 = if renderer::batocera_rendering() {
            |x| x
        } else {
            math::round
        };
        let mut size;
        let tiled = texture.is_tiled();
        if tiled {
            size = self.target_size;
        } else {
            // SVG rasterization is determined by height (see SVGResource.cpp), and rasterization is done in terms of pixels
            // if rounding is off enough in the rasterization step (for images with extreme aspect ratios), it can cause cutoff when the aspect ratio breaks
            // so, we always make sure the resultant height is an integer to make sure cutoff doesn't happen, and scale width from that
            // (you'll see this scattered throughout the function)
            // this is probably not the best way, so if you're familiar with this problem and have a better solution, please make a pull request!

            if self.target_is_max {
                size = texture_size;

                let resize_scale =
                    Vec2::new(self.target_size.x / size.x, self.target_size.y / size.y);

                if resize_scale.x < resize_scale.y {
                    size.x *= resize_scale.x; // this will be mTargetSize.x(). We can't exceed it, nor be lower than it.
                    // we need to make sure we're not creating an image larger than max size
                    size.y *= resize_scale.x;
                    size.y = min(round(size.y), self.target_size.y);
                } else {
                    size.y = round(size.y * resize_scale.y); // this will be mTargetSize.y(). We can't exceed it.

                    // for SVG rasterization, always calculate width from rounded height (see comment above)
                    // we need to make sure we're not creating an image larger than max size
                    size.x = min(
                        (size.y / texture_size.y) * texture_size.x,
                        self.target_size.x,
                    );
                }
            } else if self.target_is_min {
                size = texture_size;

                let resize_scale =
                    Vec2::new(self.target_size.x / size.x, self.target_size.y / size.y);

                if resize_scale.x > resize_scale.y {
                    size.x *= resize_scale.x;
                    size.y *= resize_scale.x;

                    let crop_percent = (size.y - self.target_size.y) / (size.y * 2.0);
                    self.crop(0.0, crop_percent, 0.0, crop_percent);
                } else {
                    size.x *= resize_scale.y;
                    size.y *= resize_scale.y;

                    let crop_percent = (size.x - self.target_size.x) / (size.x * 2.0);
                    self.crop(crop_percent, 0.0, crop_percent, 0.0);
                }

                // for SVG rasterization, always calculate width from rounded height (see comment above)
                // we need to make sure we're not creating an image smaller than min size
                size.y = max(round(size.y), self.target_size.y);
                size.x = max(
                    (size.y / texture_size.y) * texture_size.x,
                    self.target_size.x,
                );
            } else {
                // if both components are set, we just stretch
                // if no components are set, we don't resize at all
                size = if self.target_size == Vec2::ZERO {
                    texture_size
                } else {
                    self.target_size
                };

                // if only one component is set, we resize in a way that maintains aspect ratio
                // for SVG rasterization, we always calculate width from rounded height (see comment above)
                if self.target_size.x == 0.0 && self.target_size.y != 0.0 {
                    size.y = round(self.target_size.y);
                    size.x = (size.y / texture_size.y) * texture_size.x;
                } else if self.target_size.x != 0.0 && self.target_size.y == 0.0 {
                    size.y = round((self.target_size.x / texture_size.x) * texture_size.y);
                    size.x = (size.y / texture_size.y) * texture_size.x;
                }
            }
        }

        size.x = round(size.x);
        size.y = round(size.y);
        self.base.set_size_raw(size);
        // mSize.y() should already be rounded
        // (artwork: rasterized at the file's shape, the source size the
        // raster sets, an ES quirk, staying the file's)
        let raster_width = artwork_factor.map_or(size.x, |factor| size.x / factor);
        texture.rasterize_at(
            math::round(raster_width) as usize,
            math::round(size.y) as usize,
        );

        // OptimizeVRAM: told to the texture at the next draw
        self.pending_bound = Some(self.draw_bound(tiled, Some(size)));

        self.on_size_changed();
    }

    /// `OptimizeVRAM`: the largest box (screen pixels, vertex rounding
    /// included) this image is drawn in, known before its texture loads
    /// (`size`: the size once known, which can exceed the target by
    /// rounding); `None` when unknown (natural size, or `setMinSize`, which
    /// crops) or when the image must stay whole (tiled; Batocera effects,
    /// baked from the texels). It sizes a texture the image creates; an
    /// existing one is told at the image's next draw
    /// ([`Self::check_vram_bound`]): images that are not drawn (the grid
    /// view's hidden `md_image` and `md_video` snapshot, sharing the
    /// selected tile's texture) don't make it reload.
    ///
    /// With Batocera's loading ([`texture_resource::batocera_loading`]),
    /// Batocera's `MaxSizeInfo` instead ([`Self::batocera_max_size`]).
    fn draw_bound(&self, tiled: bool, size: Option<Vec2>) -> Option<DrawBound> {
        if texture_resource::batocera_loading() {
            return self.batocera_max_size().map(DrawBound::Max);
        }
        self.es_draw_bound(tiled, size).map(DrawBound::Box)
    }

    /// Batocera's `getMaxSizeInfo`: the size the image is drawn at (its
    /// target size, else its size) minus its padding, fitted into the
    /// screen (covering with `minSize`); none at 32 pixels or less either
    /// way. An image sized by its owner up to a larger size (a grid tile's
    /// selected size, [`Self::set_draw_size_hint`]) is bounded by that
    /// size, as Batocera's grid tiles pass their selected size.
    fn batocera_max_size(&self) -> Option<MaxSizeInfo> {
        let base = if self.target_size != Vec2::ZERO {
            self.target_size
        } else {
            self.base.size()
        };
        if base == Vec2::ZERO {
            return None;
        }
        let padding = self.ext.as_ref().map_or(Vec4::ZERO, |e| e.padding);
        let mut size = Vec2::new(
            max(base.x, self.draw_hint.x) - padding.x - padding.z,
            max(base.y, self.draw_hint.y) - padding.y - padding.w,
        );
        // Make sure it's not bigger that screen res
        let screen = Vec2::new(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        if size.x > screen.x || size.y > screen.y {
            let (x, y) = image_io::adjust_picture_size_f(
                (size.x, size.y),
                (screen.x, screen.y),
                self.target_is_min,
            );
            size = Vec2::new(x, y);
        }
        (size.x > 32.0 && size.y > 32.0)
            .then(|| MaxSizeInfo::new(size.x, size.y, self.target_is_min))
    }

    /// The draw bound of ES's rendering (`OptimizeVRAM`'s 2x steps).
    fn es_draw_bound(&self, tiled: bool, size: Option<Vec2>) -> Option<Vec2> {
        if tiled || self.target_is_min || self.bakes() {
            return None;
        }
        // the owner's hint covers an image not sized yet (a grid tile sets
        // the image before its size); an axis left at 0 follows the aspect
        // ratio: unbounded
        let side = |t: f32, hint: f32| {
            let side = max(t, hint);
            if side > 0.0 {
                side + 1.0
            } else {
                f32::INFINITY
            }
        };
        let (t, hint) = (self.target_size, self.draw_hint);
        let mut bound = Vec2::new(side(t.x, hint.x), side(t.y, hint.y));
        if let Some(size) = size {
            // an axis without target is bounded by the owner's hint only
            if t.x > 0.0 {
                bound.x = max(bound.x, size.x + 1.0);
            }
            if t.y > 0.0 {
                bound.y = max(bound.y, size.y + 1.0);
            }
        }
        // natural size (drawn at the texture's size)
        (bound.x < f32::INFINITY || bound.y < f32::INFINITY).then_some(bound)
    }

    /// Tells `texture` the draw bound if it changed (`None`: whole).
    /// Batocera's `MaxSizeInfo` is told once per size; the drawn size is
    /// not checked then (Batocera reloads for the image's size only).
    fn request_vram_bound(&mut self, texture: &TextureResource, bound: Option<DrawBound>) {
        if let Some(DrawBound::Max(m)) = bound {
            if self.vram_max != Some(m) {
                texture.request_draw_bound(bound);
                self.vram_max = Some(m);
            }
            self.vram_bound = Vec2::new(f32::INFINITY, f32::INFINITY);
            return;
        }
        let b = match bound {
            Some(DrawBound::Box(b)) => b,
            _ => Vec2::new(f32::INFINITY, f32::INFINITY),
        };
        if b != self.vram_bound {
            texture.request_draw_bound(bound);
            self.vram_bound = b;
        }
    }

    /// `OptimizeVRAM`: checks the size the image is drawn at with `trans`
    /// against its draw bound before drawing it. A transform scaling it
    /// beyond (Batocera's `scale` and storyboards) widens the bound, and a
    /// rotated one asks for the whole image: the texture is reloaded at
    /// once if its pixels are reduced too much, so frames are drawn as
    /// with the whole image. Free when the bound is infinite.
    fn check_vram_bound(&mut self, trans: &Transform) {
        if let Some(bound) = self.pending_bound.take()
            && let Some(texture) = self.texture.clone()
        {
            self.request_vram_bound(&texture, bound);
        }
        if self.vram_bound.x == f32::INFINITY && self.vram_bound.y == f32::INFINITY {
            return;
        }
        let Some(texture) = self.texture.clone() else {
            return;
        };
        let m = &trans.m;
        if m[1] != 0.0 || m[4] != 0.0 {
            self.request_vram_bound(&texture, None);
            return;
        }
        let size = self.base.size();
        let drawn = Vec2::new(size.x * m[0].abs() + 1.0, size.y * m[5].abs() + 1.0);
        if drawn.x > self.vram_bound.x || drawn.y > self.vram_bound.y {
            let bound = Vec2::new(
                max(self.vram_bound.x, drawn.x),
                max(self.vram_bound.y, drawn.y),
            );
            self.request_vram_bound(&texture, Some(DrawBound::Box(bound)));
        }
    }

    /// `OptimizeVRAM`: the owner will size the image up to `size` (a grid
    /// tile's selected size minus its padding): kept in its draw bound so
    /// the texture is reduced for the largest size from the start.
    pub fn set_draw_size_hint(&mut self, size: Vec2) {
        if self.draw_hint != size {
            self.draw_hint = size;
            if self.texture.is_some() {
                self.resize();
            }
        }
    }

    /// Whether Batocera effects are baked from the texels.
    fn bakes(&self) -> bool {
        self.bato.as_ref().is_some_and(|b| {
            b.saturation != 1.0
                || b.round_corners != 0.0
                || (b.shader_enabled && b.shader.is_some())
        })
    }

    /// `OptimizeVRAM`: effects set after the image are baked from the
    /// whole image.
    fn keep_whole_if_baked(&mut self) {
        if self.bakes() {
            self.pending_bound = Some(None);
        }
    }

    /// `setDefaultImage`.
    pub fn set_default_image(&mut self, path: &str) {
        self.default_path = path.to_owned();
    }

    /// `setImage(path, tile)`: loads the image at the given filepath. Will
    /// tile if tile is true (retrieves texture as tiling, creates vertices
    /// accordingly).
    pub fn set_image(&mut self, path: &str, tile: bool) {
        if self.bato.is_some() && self.set_playlist_image(path) {
            return;
        }
        self.set_image_plain(path, tile);
    }

    /// `setImage(path, tile, ..., allowMultiImagePlaylist = false)`: the
    /// file shown as is, a `.gif`'s first frame (Batocera's web images).
    pub fn set_image_no_playlist(&mut self, path: &str, tile: bool) {
        self.set_image_plain(path, tile);
    }

    /// `setImage` of a file shown as is (not a playlist).
    fn set_image_plain(&mut self, path: &str, tile: bool) {
        // Batocera bug fixed: a playlist kept running after the image was
        // given another path (a bound path changing from a `.m3u` or `.gif`
        // to a picture), showing its images over the new one
        if let Some(b) = &mut self.bato {
            b.playlist = None;
        }
        self.set_file_image(path, tile);
    }

    /// The body of ES's `setImage(path, tile)`.
    ///
    /// Batocera's `AsyncImages` ([`texture_resource::async_images`]): the
    /// file of a dynamic image not forced to load is read when the image
    /// is first drawn (Batocera's `allowAsync`; internal resources stay
    /// loaded at once, as Batocera's are not dynamic). The image is laid
    /// out and drawn once its texture is loaded (until then nothing is
    /// drawn, see [`ImageComponent::resolve_async`]); one that does not
    /// fade keeps drawing its previous image meanwhile (Batocera's
    /// `mLoadingTexture`).
    fn set_file_image(&mut self, path: &str, tile: bool) {
        if let Some(b) = &mut self.bato
            && b.path != path
        {
            path.clone_into(&mut b.path);
        }
        self.async_pending = false;
        self.load_on_draw = false;
        self.loading_texture = None;
        let on_draw = self.dynamic && !self.force_load && texture_resource::async_images();
        // (see `set_deferred`; Batocera's `AsyncImages` loads first)
        let deferred = !on_draw && !self.force_load && self.deferral != Deferral::No;
        let bound = self.draw_bound(tile, None);
        let share = self.share();
        let (force_load, dynamic) = (self.force_load, self.dynamic);
        let get = |path: &str| {
            if deferred && !path.starts_with(":/") {
                TextureResource::get_deferred(path, tile, dynamic, bound, share)
            } else if on_draw && !path.starts_with(":/") {
                TextureResource::get_on_draw(path, tile, bound, share)
            } else {
                TextureResource::get_shared(
                    path, tile, force_load, dynamic, true, bound, false, share,
                )
            }
        };
        // Batocera: shown and not fading, the previous image stays drawn
        let previous = self
            .bato
            .as_ref()
            .filter(|b| on_draw && !b.allow_fading && b.showing)
            .and_then(|_| self.texture.clone());

        // Skip fileExists() — it calls stat64 which blocks on NAS paths.
        // TextureData::load() handles missing files gracefully (returns empty texture).
        if path.is_empty() {
            if self.default_path.is_empty() {
                self.texture = None;
            } else {
                self.texture = Some(get(&self.default_path));
            }
        } else {
            self.texture = Some(get(path));
        }

        if deferred {
            self.deferral = match &self.texture {
                Some(texture) if !texture.update_texture_size() => {
                    Deferral::Unread { queued: false }
                }
                // (none, or a texture shared with an image that loaded
                // it: the next file set before the first draw is deferred
                // too)
                _ => Deferral::Wanted,
            };
        }

        if on_draw
            && let Some(texture) = self.texture.clone()
            && !texture.update_texture_size()
        {
            if let Some(previous) = previous.filter(|p| p.get_size() != Vec2i::new(0, 0)) {
                // Batocera: `mLoadingTexture->reload()`, then no resize
                // until it is loaded (see `watch_loading`)
                texture.request_load();
                self.loading_texture = Some(texture);
                self.texture = Some(previous);
                return;
            }
            self.texture_path = path.to_owned();
            self.async_pending = true;
            self.load_on_draw = true;
            self.async_start_time = get_ticks();
        }
        // OptimizeVRAM: the bound creates the texture; an existing one is
        // told at the first draw (0: not told yet)
        self.vram_bound = Vec2::ZERO;
        self.vram_max = None;
        self.pending_bound = Some(bound);

        self.resize();
    }

    /// Batocera's `SystemView::ensureTexture` (`preloadExtraNeighbours`):
    /// the image's texture, when it loads on demand (`AsyncImages`) and
    /// its pixels are not in memory, is queued for the loader thread
    /// before the image is drawn (`queue`; otherwise it only becomes the
    /// most recently used texture). Its first draw still requests it
    /// (Batocera's `bind()`), and an image never shown keeps it queued when
    /// hidden (Batocera cancels only the loads of an image that showed).
    /// Not in ES (MiSTer's menu core): what the renderer will draw of this
    /// image, to upload it ahead as a picture: its file, the tint its quad
    /// modulates it with (`0xRRGGBB`) and whether its texels' rows are
    /// stored bottom first as drawn (not flipped vertically: ES flips an
    /// image's rows at load). `None` for an image drawn otherwise than one
    /// quad of one color from a file: tiled, mirrored horizontally, with a
    /// color gradient, or no file (an image with effects draws a baked
    /// texture, which names no file: never matched).
    #[must_use]
    pub fn picture_file(&self) -> Option<(String, u32, bool)> {
        // (`target_size`: what the theme sizes it to, before its texture
        // loaded)
        let texture = self.texture.as_ref()?;
        if self.flip_x || self.color_shift != self.color_shift_end || texture.is_tiled() {
            return None;
        }
        Some((texture.file_path()?, self.color_shift >> 8, !self.flip_y))
    }

    pub fn preload_texture(&self, queue: bool) {
        if let Some(texture) = &self.texture {
            if queue {
                texture.preload();
            } else {
                texture.touch();
            }
        }
    }

    /// The draw of an image whose texture is pending: Batocera's
    /// `AsyncImages` load starts (its `bind()` of a texture not loaded
    /// yet), and a texture loaded since the last update is laid out.
    fn resolve_async(&mut self, texture: &TextureResource) {
        if !self.async_pending {
            return;
        }
        if self.load_on_draw {
            self.load_on_draw = false;
            texture.request_load();
        }
        // ES bug fixed: ES cleared mAsyncPending here without resize(), its
        // comment meaning failed loads, but a texture loaded since the last
        // update() (an image not updated, in a view sliding in or a
        // system's extras) was then drawn with the vertices of the
        // previous image, or none. It is laid out here, then drawn.
        if texture.update_texture_size() {
            self.async_pending = false;
            self.resize();
        }
    }

    /// Batocera's `watchTextureLoading`: the next image of an image that
    /// does not fade replaces the drawn one once loaded. Batocera quirk
    /// kept: one that fails to load leaves the previous image drawn.
    fn watch_loading(&mut self) {
        if !self
            .loading_texture
            .as_ref()
            .is_some_and(|next| next.update_texture_size())
        {
            return;
        }
        let next = self.loading_texture.take();
        if next
            .as_ref()
            .is_some_and(|n| n.get_size() != Vec2i::new(0, 0))
        {
            self.texture = next;
            // OptimizeVRAM: told at the next draw
            self.vram_bound = Vec2::ZERO;
            self.vram_max = None;
            self.resize();
        }
    }

    /// `setImage(const char* image, size_t length, bool tile)`: loads an
    /// image from memory.
    pub fn set_image_data(&mut self, image: &[u8], tile: bool) {
        if let Some(b) = &mut self.bato {
            b.playlist = None;
        }
        self.texture = None;
        self.loading_texture = None;
        self.load_on_draw = false;
        self.vram_bound = Vec2::new(f32::INFINITY, f32::INFINITY);

        let texture = TextureResource::get("", tile, false, true, true);
        texture.init_from_memory(image);
        self.texture = Some(texture);

        self.resize();
    }

    /// `setImage(const std::shared_ptr<TextureResource>&)`: use an already
    /// existing texture.
    pub fn set_image_texture(&mut self, texture: Option<Rc<TextureResource>>) {
        if let Some(b) = &mut self.bato {
            b.playlist = None;
        }
        self.show_texture(texture);
    }

    /// The body of `setImage(texture)`.
    fn show_texture(&mut self, texture: Option<Rc<TextureResource>>) {
        self.texture = texture;
        // OptimizeVRAM: not told yet (resize() tells it once the texture
        // has a size, else the first render tells the drawn size)
        self.vram_bound = Vec2::ZERO;
        self.vram_max = None;
        self.async_pending = false;
        self.load_on_draw = false;
        self.loading_texture = None;
        self.resize();
    }

    /// `setImageAsync`: loads the image asynchronously in a background
    /// thread. The image will fade in when ready.
    pub fn set_image_async(&mut self, path: &str, tile: bool) {
        // batocera: playlists load synchronously (Batocera: "Disable async
        // for animated gifs")
        if !settings::get_bool("AsyncFileIO") || (self.bato.is_some() && is_playlist_path(path)) {
            self.set_image(path, tile);
            return;
        }
        if let Some(b) = &mut self.bato {
            b.playlist = None;
            path.clone_into(&mut b.path);
        }

        self.async_pending = false;
        self.load_on_draw = false;
        self.loading_texture = None;
        self.texture_path = path.to_owned();
        let bound = self.draw_bound(tile, None);
        let share = self.share();

        // Skip the fileExists() check used by setImage() — it calls stat64 which blocks
        // on NAS. Instead, just hand the path to TextureResource and let the background
        // thread's load() handle missing files gracefully.
        if path.is_empty() {
            if self.default_path.is_empty() {
                self.texture = None;
            } else {
                self.texture = Some(TextureResource::get_shared(
                    &self.default_path,
                    tile,
                    self.force_load,
                    self.dynamic,
                    false,
                    bound,
                    false,
                    share,
                ));
            }
        } else {
            self.texture = Some(TextureResource::get_shared(
                path,
                tile,
                self.force_load,
                self.dynamic,
                false,
                bound,
                false,
                share,
            ));
        }
        // OptimizeVRAM: the bound creates the texture; an existing one is
        // told at the first draw (0: not told yet)
        self.vram_bound = Vec2::ZERO;
        self.vram_max = None;
        self.pending_bound = Some(bound);

        if let Some(texture) = &self.texture {
            // Check if the texture is already loaded (e.g. cache hit)
            if texture.update_texture_size() {
                log::debug!("setImageAsync: immediate load for {path}");
                self.resize();
            } else {
                // Texture is loading in background - resize() will be called from update() when ready
                log::debug!("setImageAsync: queued async for {path}");
                self.async_pending = true;
                self.async_start_time = get_ticks();
            }
        } else {
            log::debug!("setImageAsync: no texture for {path}");
        }
    }

    /// Not in ES (`artwork_prefetch`): the texture
    /// [`Self::set_image_async`] would show for `path`, made without
    /// reading its file; `None` for what this image would not take from a
    /// shared texture (an animation, an SVG, a built-in file).
    #[must_use]
    pub fn prefetch(&self, path: &str) -> Option<Rc<TextureResource>> {
        if path.is_empty()
            || path.starts_with(":/")
            || path.rsplit('.').next() == Some("svg")
            || is_playlist_path(path)
            || !self.dynamic
            || self.force_load
        {
            return None;
        }
        let bound = self.draw_bound(false, None);
        Some(TextureResource::get_on_draw(
            path,
            false,
            bound,
            self.share(),
        ))
    }

    /// `setResize`: resize the image to fit this size. If one axis is zero,
    /// scale that axis to maintain aspect ratio. If both are non-zero,
    /// potentially break the aspect ratio. If both are zero, no resizing.
    /// Can be set before or after an image is loaded. `set_max_size` and
    /// `set_resize` are mutually exclusive.
    pub fn set_resize(&mut self, width: f32, height: f32) {
        self.target_size = Vec2::new(width, height);
        self.target_is_max = false;
        self.target_is_min = false;
        self.resize();
    }

    /// `setResize(const Vector2f&)`.
    pub fn set_resize_v(&mut self, size: Vec2) {
        self.set_resize(size.x, size.y);
    }

    /// `setMaxSize`: resize the image to be as large as possible but fit
    /// within a box of this size. Can be set before or after an image is
    /// loaded. Never breaks the aspect ratio. `set_max_size` and
    /// `set_resize` are mutually exclusive.
    pub fn set_max_size(&mut self, width: f32, height: f32) {
        self.target_size = Vec2::new(width, height);
        self.target_is_max = true;
        self.target_is_min = false;
        self.resize();
    }

    /// `setMaxSize(const Vector2f&)`.
    pub fn set_max_size_v(&mut self, size: Vec2) {
        self.set_max_size(size.x, size.y);
    }

    /// `setMinSize`.
    pub fn set_min_size(&mut self, width: f32, height: f32) {
        self.target_size = Vec2::new(width, height);
        self.target_is_max = false;
        self.target_is_min = true;
        self.resize();
    }

    /// `setMinSize(const Vector2f&)`.
    pub fn set_min_size_v(&mut self, size: Vec2) {
        self.set_min_size(size.x, size.y);
    }

    /// `setRotateByTargetSize`: flag indicating if rotation should be based
    /// on target size vs. actual size.
    pub fn set_rotate_by_target_size(&mut self, rotate: bool) {
        self.rotate_by_target_size = rotate;
    }

    // Applied AFTER image positioning and sizing
    // cropTop(0.2) will crop 20% of the top of the image.

    /// `cropLeft`.
    pub fn crop_left(&mut self, percent: f32) {
        debug_assert!((0.0..=1.0).contains(&percent));
        self.top_left_crop.x = percent;
    }

    /// `cropTop`.
    pub fn crop_top(&mut self, percent: f32) {
        debug_assert!((0.0..=1.0).contains(&percent));
        self.top_left_crop.y = percent;
    }

    /// `cropRight`.
    pub fn crop_right(&mut self, percent: f32) {
        debug_assert!((0.0..=1.0).contains(&percent));
        self.bottom_right_crop.x = 1.0 - percent;
    }

    /// `cropBot`.
    pub fn crop_bot(&mut self, percent: f32) {
        debug_assert!((0.0..=1.0).contains(&percent));
        self.bottom_right_crop.y = 1.0 - percent;
    }

    /// `crop`. ES quirk: like every crop setter, it does not rebuild the
    /// vertices; the crop shows after the next size/flip/texture change.
    pub fn crop(&mut self, left: f32, top: f32, right: f32, bot: f32) {
        self.crop_left(left);
        self.crop_top(top);
        self.crop_right(right);
        self.crop_bot(bot);
    }

    /// `uncrop`.
    #[cfg(test)]
    pub fn uncrop(&mut self) {
        self.crop(0.0, 0.0, 0.0, 0.0);
    }

    /// `setFlipX`: mirror on the X axis.
    /// Not in ES: the image shows a game's artwork, sized for the
    /// display's shape ([`ARTWORK_ASPECT_RATIO`]); sized again now if it
    /// has a texture.
    pub fn set_artwork(&mut self, artwork: bool) {
        if self.artwork != artwork {
            self.artwork = artwork;
            self.resize();
        }
    }

    /// Batocera's `setIsLinear`: filter the texture with `GL_LINEAR` both
    /// ways (Batocera's rendering only; a theme's `linearSmooth` applied
    /// afterwards overrides it).
    pub fn set_is_linear(&mut self, linear: bool) {
        self.linear = linear;
    }

    pub fn set_flip_x(&mut self, flip: bool) {
        self.flip_x = flip;
        self.update_vertices();
    }

    /// `setFlipY`: mirror on the Y axis.
    pub fn set_flip_y(&mut self, flip: bool) {
        self.flip_y = flip;
        self.update_vertices();
    }

    /// `mColorShift`.
    pub fn get_color_shift(&self) -> u32 {
        self.color_shift
    }

    /// `setColorShift`: multiply all pixels in the image by this color when
    /// rendering.
    pub fn set_color_shift(&mut self, color: u32) {
        self.color_shift = color;
        self.color_shift_end = color;
        self.update_colors();
    }

    /// `setColorShiftEnd`.
    pub fn set_color_shift_end(&mut self, color: u32) {
        self.color_shift_end = color;
        self.update_colors();
    }

    /// `setColorGradientHorizontal`.
    pub fn set_color_gradient_horizontal(&mut self, horizontal: bool) {
        self.color_gradient_horizontal = horizontal;
        self.update_colors();
    }

    /// `updateVertices`.
    fn update_vertices(&mut self) {
        let Some(texture) = &self.texture else {
            return;
        };
        if !texture.is_initialized() {
            return;
        }

        // we go through this mess to make sure everything is properly rounded
        // if we just round vertices at the end, edge cases occur near sizes of 0.5
        let size = self.base.size();
        let top_left = size * self.top_left_crop;
        let bottom_right = size * self.bottom_right_crop;
        let tiled = texture.is_tiled();
        let texture_size = texture.get_size();
        let px = if tiled {
            size.x / texture_size.x as f32
        } else {
            1.0
        };
        let py = if tiled {
            size.y / texture_size.y as f32
        } else {
            1.0
        };

        let tl = self.top_left_crop;
        let br = self.bottom_right_crop;
        self.vertices[0] = Vertex::new(
            Vec2::new(top_left.x, top_left.y),
            Vec2::new(tl.x, py - tl.y),
            0,
        );
        self.vertices[1] = Vertex::new(
            Vec2::new(top_left.x, bottom_right.y),
            Vec2::new(tl.x, 1.0 - br.y),
            0,
        );
        self.vertices[2] = Vertex::new(
            Vec2::new(bottom_right.x, top_left.y),
            Vec2::new(br.x * px, py - tl.y),
            0,
        );
        self.vertices[3] = Vertex::new(
            Vec2::new(bottom_right.x, bottom_right.y),
            Vec2::new(br.x * px, 1.0 - br.y),
            0,
        );

        // round vertices (Batocera only rounds an SVG's, "in order to be
        // precisely aligned")
        let round = !renderer::batocera_rendering() || texture.is_scalable();

        self.update_colors();

        if round {
            for v in &mut self.vertices {
                v.pos = v.pos.round();
            }
        }

        if self.flip_x {
            for v in &mut self.vertices {
                v.tex.x = px - v.tex.x;
            }
        }

        if self.flip_y {
            for v in &mut self.vertices {
                v.tex.y = py - v.tex.y;
            }
        }
    }

    /// `updateColors`.
    fn update_colors(&mut self) {
        // ES computes the factor in double and stores it in a float.
        let fade = if self.fading {
            f64::from(self.fade_opacity) / 255.0
        } else {
            1.0
        };
        let opacity = ((f64::from(self.base.opacity) * fade) / 255.0) as f32;
        let color = convert_color(
            (self.color_shift & 0xFFFFFF00)
                | u32::from(((self.color_shift & 0xFF) as f32 * opacity) as u8),
        );
        let color_end = convert_color(
            (self.color_shift_end & 0xFFFFFF00)
                | u32::from(((self.color_shift_end & 0xFF) as f32 * opacity) as u8),
        );

        self.vertices[0].col = color;
        self.vertices[1].col = if self.color_gradient_horizontal {
            color_end
        } else {
            color
        };
        self.vertices[2].col = if self.color_gradient_horizontal {
            color
        } else {
            color_end
        };
        self.vertices[3].col = color_end;
    }

    /// `fadeIn`.
    fn fade_in(&mut self, texture_loaded: bool) {
        if self.bato.as_ref().is_some_and(|b| !b.allow_fading) {
            return;
        }
        if !self.force_load {
            if !texture_loaded {
                // Start the fade if this is the first time we've encountered the unloaded texture
                if !self.fading {
                    // Start with a zero opacity and flag it as fading
                    self.fade_opacity = 0;
                    self.fading = true;
                    self.update_colors();
                }
            } else if self.fading {
                // The texture is loaded and we need to fade it in. The fade is based on the frame rate
                // and is 1/4 second if running at 60 frames per second although the actual value is not
                // that important
                let opacity = i32::from(self.fade_opacity) + 255 / 15;
                // See if we've finished fading
                if opacity >= 255 {
                    self.fade_opacity = 255;
                    self.fading = false;
                } else {
                    self.fade_opacity = opacity as u8;
                }
                self.update_colors();
            }
        }
    }

    /// `hasImage`.
    pub fn has_image(&self) -> bool {
        self.texture.is_some()
    }

    /// `getTexture`.
    pub fn get_texture(&self) -> Option<Rc<TextureResource>> {
        self.texture.clone()
    }

    /// `isAsyncPending`.
    pub fn is_async_pending(&self) -> bool {
        self.async_pending
    }

    /// The four vertices of the quad (triangle strip order), as last built.
    #[cfg(test)]
    pub fn vertices(&self) -> &[Vertex; 4] {
        &self.vertices
    }

    /// `mTargetSize`.
    pub fn target_size(&self) -> Vec2 {
        self.target_size
    }

    /// `getTargetIsMax`: sized with `setMaxSize`.
    pub fn target_is_max(&self) -> bool {
        self.target_is_max
    }
}

thread_local! {
    /// The `static int skipCount` of `ImageComponent::render`.
    static SKIP_COUNT: Cell<i32> = const { Cell::new(0) };
    /// Not in ES: see [`set_deferred_loads_wait`].
    static DEFERRED_WAIT: Cell<bool> = const { Cell::new(false) };
}

/// Not in ES (the views' assets loaded visible first): while set, a
/// deferred image not loaded yet is not drawn but left to the loader thread
/// (it shows once loaded): the view controller sets it while a view
/// transition moves the camera, after its first frame, so that a move never
/// waits for a file. At rest, what shows is loaded before it is drawn.
/// Returns the value before.
#[must_use]
pub fn set_deferred_loads_wait(on: bool) -> bool {
    DEFERRED_WAIT.replace(on)
}

impl GuiComponent for ImageComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// Batocera's `setColor`: `setColorShift` (only when it changes).
    fn set_menu_color(&mut self, color: u32) {
        if self.color_shift != color || self.color_shift_end != color {
            self.set_color_shift(color);
        }
    }

    /// `getSize`: the cropped size.
    fn get_size(&self) -> Vec2 {
        self.base.size() * (self.bottom_right_crop - self.top_left_crop)
    }

    fn on_size_changed(&mut self) {
        self.update_vertices();
    }

    /// ES quirk: unlike `GuiComponent::setOpacity`, the opacity is not
    /// propagated to the children.
    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        self.update_colors();
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        if self.ext.is_some() {
            theme_ext::update_storyboard(self, delta_time);
            if let Some(ext) = &self.ext {
                theme_ext::update_children(ext, delta_time);
            }
        }

        if self.bato.as_ref().is_some_and(|b| b.playlist.is_some()) {
            self.update_playlist(delta_time);
        }

        // Batocera: "Required when preloading"
        self.watch_loading();

        // Not in ES: a deferred image a frame met without drawing it loads
        // on the loader thread, one step per update (see
        // `advance_deferred`); nothing once loaded
        if self.deferred_met && self.is_deferred() {
            self.advance_deferred();
        }

        // (frame elision: the frame where the image appears; one that is
        // not drawn starts no load and shows nothing, so it asks for
        // nothing until it is shown: a theme's hidden image would keep
        // the main loop rendering frames that change nothing, 60 a
        // second, for as long as it exists)
        if self.async_pending && self.is_visible() {
            crate::core::frame_elision::request();
        }
        if self.async_pending
            && let Some(texture) = &self.texture
            && texture.update_texture_size()
        {
            let size = texture.get_size();
            log::debug!(
                "ImageComponent::update: async load complete for {} size={}x{} time={}ms",
                self.texture_path,
                size.x,
                size.y,
                get_ticks().wrapping_sub(self.async_start_time)
            );
            self.async_pending = false;
            self.resize();
        }
    }

    fn get_rotation_size(&self) -> Vec2 {
        if self.rotate_by_target_size {
            self.target_size
        } else {
            self.base.size()
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        // Not in ES: a deferred image is drawn as ES draws it, loaded
        // first; one that cannot show (off the screen), or any while its
        // view moves, is left to the loader thread (see `update`)
        if self.is_deferred() {
            if DEFERRED_WAIT.get() || !self.deferred_may_show(parent_trans) {
                self.deferred_met = true;
                return;
            }
            self.load_deferred_now();
        }
        // (its first draw: the next file set is loaded at once, as ES's)
        if self.deferral == Deferral::Wanted {
            self.deferral = Deferral::No;
        }
        // Not in ES: a texture the return from a game left for later is
        // loaded when it can show (at its bind), else left to the loader
        // thread, as a deferred image (see `TextureResource::reload`)
        if self.texture.as_ref().is_some_and(|t| t.is_reload_pending())
            && (DEFERRED_WAIT.get() || !self.deferred_may_show(parent_trans))
        {
            return;
        }
        // Batocera: "Required when hosted in a grid/list"
        self.watch_loading();
        // (before the transform, which depends on the size)
        if self.async_pending
            && let Some(texture) = self.texture.clone()
        {
            self.resolve_async(&texture);
        }
        if self.ext.is_some() {
            self.render_batocera(parent_trans);
            return;
        }

        let trans = *parent_trans * self.get_transform();
        renderer::set_matrix(&trans);

        if let Some(texture) = self.texture.clone() {
            if self.base.opacity > 0 && !self.async_pending {
                self.check_vram_bound(&trans);
                if settings::get_bool("DebugImage") {
                    let size = self.base.size();
                    let target_size_pos = (self.target_size - size) * self.base.origin * -1.0;
                    renderer::draw_rect(
                        target_size_pos.x,
                        target_size_pos.y,
                        self.target_size.x,
                        self.target_size.y,
                        0xFF000033,
                        0xFF000033,
                    );
                    renderer::draw_rect(0.0, 0.0, size.x, size.y, 0x00000033, 0x00000033);
                }
                if texture.is_initialized() {
                    // actually draw the image
                    // The bind() function returns false if the texture is not currently loaded. A blank
                    // texture is bound in this case but we want to handle a fade so it doesn't just 'jump' in
                    // when it finally loads
                    if self.bato.is_some() {
                        self.playlist_drawn();
                    }
                    let loaded = texture.bind();
                    renderer::set_texture_linear(self.linear);
                    self.fade_in(loaded);
                    renderer::draw_triangle_strips(&self.vertices);
                } else {
                    log::error!("Image texture is not initialized!");
                    self.texture = None;
                }
            } else if self.async_pending {
                // Resolve mAsyncPending for failed loads even when update() isn't being called
                // (e.g. game list rendered in background during system carousel transition).
                // (done by resolve_async above, with the layout)
                let skip_count = SKIP_COUNT.with(|c| {
                    c.set(c.get().wrapping_add(1));
                    c.get()
                });
                if skip_count % 60 == 1 {
                    // log every ~1 second at 60fps
                    let size = self.base.size();
                    log::debug!(
                        "render: skipping due to mAsyncPending for {} mSize={}x{} opacity={}",
                        self.texture_path,
                        size.x,
                        size.y,
                        self.base.opacity
                    );
                }
            }
        }

        self.base.render_children(&trans);
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        use theme_flags::*;

        // ES quirk: `properties ^ SIZE` *adds* SIZE when the caller did not
        // ask for it, so the base `<size>` is applied in that case.
        let base_properties = (properties ^ SIZE)
            | if properties & (SIZE | POSITION) != 0 {
                ORIGIN
            } else {
                0
            };
        apply_theme_base(self, theme, view, element, base_properties);

        let Some(elem) = theme.get_element(view, element, "image") else {
            return;
        };

        let scale = self.base.parent_size_or_screen();
        if theme.is_batocera() {
            // before the path: playlists and `shared` apply to it
            self.enable_batocera();
            self.apply_shared_texture(elem, Some(element));
        }
        self.apply_es_element(theme, elem, properties, scale);
        if theme.is_batocera() {
            self.apply_batocera_element(elem, properties, scale);
            theme_ext::apply_shared(self, theme, elem, properties);
        }
    }

    fn on_show(&mut self) {
        if self.bato.is_some() {
            self.playlist_on_show();
        }
        // Batocera's AsyncImages: a next image put out of the loader
        // thread's queue by on_hide loads again (Batocera reloads only
        // mTexture: the next image then waited for the one after it)
        if let Some(next) = &self.loading_texture {
            next.request_load();
        }
        self.base.show_children();
        if self.ext.is_some() {
            theme_ext::on_show(self);
        }
    }

    fn on_hide(&mut self) {
        // Batocera's AsyncImages: a texture only this image uses leaves the
        // loader thread's queue (`cancelAsync`); it is queued again at the
        // image's next draw
        if self.async_pending
            && !self.load_on_draw
            && let Some(texture) = self.texture.as_ref().filter(|t| Rc::strong_count(t) == 1)
        {
            texture.cancel_load();
            self.load_on_draw = true;
        }
        if let Some(next) = self
            .loading_texture
            .as_ref()
            .filter(|t| Rc::strong_count(t) == 1)
        {
            next.cancel_load();
        }
        if let Some(b) = &mut self.bato {
            b.showing = false;
            // an animation keeps only what it needs to go on (its
            // texture is set again at its next draw)
            if let Some(Playlist::Animated(_, anim)) = &mut b.playlist {
                anim.release();
            }
        }
        self.base.hide_children();
        if self.ext.is_some() {
            theme_ext::on_hide(self);
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![(
            crate::core::input_config::button_ok().to_owned(),
            "select".to_owned(),
        )]
    }
}

impl ImageComponent {
    /// ES's `ImageComponent::applyTheme` after `GuiComponent::applyTheme`.
    fn apply_es_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
        scale: Vec2,
    ) {
        use theme_flags::*;
        let batocera = theme.is_batocera();

        if properties & SIZE != 0 {
            if elem.has("size") {
                self.set_resize_v(elem.get_vec2("size") * scale);
            } else if elem.has("maxSize") {
                self.set_max_size_v(elem.get_vec2("maxSize") * scale);
            } else if elem.has("minSize") {
                self.set_min_size_v(elem.get_vec2("minSize") * scale);
            }
        }

        if elem.has("default") {
            self.set_default_image(elem.get_string("default"));
        }

        if properties & PATH != 0 && elem.has("path") {
            let path = elem.get_string("path");
            // a bound path (`{game:image}`) is set by the binding pass
            if !(batocera && path.starts_with('{')) {
                let tile = elem.has("tile") && elem.get_bool("tile");
                self.set_image(path, tile);
            }
        }

        if properties & COLOR != 0 {
            if elem.has("color") {
                self.set_color_shift(elem.get_uint("color"));
            }

            if elem.has("colorEnd") {
                self.set_color_shift_end(elem.get_uint("colorEnd"));
            }

            if elem.has("gradientType") {
                self.set_color_gradient_horizontal(elem.get_string("gradientType") == "horizontal");
            }
        }
    }

    /// Batocera's image properties (`batocera` dialect).
    fn apply_batocera_element(&mut self, elem: &ThemeElement, properties: u32, scale: Vec2) {
        use theme_flags::*;
        let bato = self.bato.get_or_insert_with(Default::default);

        if properties & COLOR != 0 {
            bato.reflection = if elem.has("reflexion") {
                elem.get_vec2("reflexion")
            } else {
                Vec2::ZERO
            };
            bato.reflect_on_frame =
                elem.has("reflexionOnFrame") && elem.get_bool("reflexionOnFrame");
            if elem.has("linearSmooth") {
                self.linear = elem.get_bool("linearSmooth");
            }
            if elem.has("saturation") {
                // Batocera's clamp only enforces the lower bound:
                // over-saturation is kept
                bato.saturation = elem.get_float("saturation").max(0.0);
            }
            if let Some(shader) = elem.shader("shader") {
                // `parseCustomShader`: a bound uniform starts empty (its
                // binding sets it)
                let mut params = shader.parameters;
                for (name, _) in &shader.bindings {
                    if name != "enabled" && !params.iter().any(|(n, _)| n == name) {
                        params.push((name.clone(), String::new()));
                    }
                }
                bato.shader = Some((shader.path, params));
            }
        }
        for (_, child) in elem.children() {
            if child.r#type == "shader" && child.has("enabled") {
                bato.shader_enabled = child.get_bool("enabled");
            }
        }
        if properties & ALIGNMENT != 0 {
            let align = |s: &str, start: &str, end: &str| {
                if s == start {
                    ImageAlign::Start
                } else if s == end {
                    ImageAlign::End
                } else {
                    ImageAlign::Center
                }
            };
            if elem.has("horizontalAlignment") {
                bato.horizontal_alignment =
                    align(elem.get_string("horizontalAlignment"), "left", "right");
            }
            if elem.has("verticalAlignment") {
                bato.vertical_alignment =
                    align(elem.get_string("verticalAlignment"), "top", "bottom");
            }
            if elem.has("roundCorners") {
                bato.round_corners = elem.get_float("roundCorners");
            }
        }
        if elem.has("autoFade") {
            bato.allow_fading = elem.get_bool("autoFade");
        }
        bato.baked = None;

        if properties & SIZE != 0 {
            if elem.has("w") {
                self.target_size.x = elem.get_float("w") * scale.x;
                self.resize();
            }
            if elem.has("h") {
                self.target_size.y = elem.get_float("h") * scale.y;
                self.resize();
            }
            // a themed child without a size fills its parent's client
            // rectangle (Batocera's default `size 1 1`)
            if self.ext.as_ref().is_some_and(|e| e.is_child)
                && !["size", "maxSize", "minSize", "w", "h"]
                    .iter()
                    .any(|p| elem.has(p))
            {
                self.set_resize_v(scale);
            }
        }
        if properties & ROTATION != 0 {
            if elem.has("flipX") {
                self.set_flip_x(elem.get_bool("flipX"));
            }
            if elem.has("flipY") {
                self.set_flip_y(elem.get_bool("flipY"));
            }
        }
        // OptimizeVRAM: baked effects need the whole image
        self.keep_whole_if_baked();
    }

    /// `ImageComponent::render` of the `batocera` dialect: Batocera's
    /// transform additions, `clipRect`, alignment in the target box, the
    /// baked effects, the reflection and themed children.
    fn render_batocera(&mut self, parent_trans: &Transform) {
        // Batocera: a texture not loaded yet draws nothing, not even the
        // image's children (`resolve_async` ran in `render`)
        if self.async_pending && self.texture.is_some() {
            return;
        }
        let size = self.base.size();
        let ext = self.ext.as_ref().expect("batocera");
        let mut trans =
            ext.pre_transform(parent_trans, size, self.base.scale) * self.get_transform();

        if let Some(texture) = self.texture.clone()
            && self.base.opacity > 0
            && !self.async_pending
            && texture.is_initialized()
        {
            self.check_vram_bound(&trans);
            self.playlist_drawn();
            let loaded = texture.bind();
            if !loaded {
                self.fade_in(false);
                renderer::set_matrix(&trans);
                self.base.render_children(&trans);
                return;
            }
            let clipped = self.ext.as_ref().is_some_and(|e| e.begin_clip());

            // alignment of the fitted image inside the target box
            let target_size_pos = (self.target_size - size) * self.base.origin * -1.0;
            if let Some(b) = &self.bato {
                let (mut dx, mut dy) = (0.0, 0.0);
                match b.vertical_alignment {
                    ImageAlign::Start => dy = target_size_pos.y,
                    ImageAlign::End => {
                        dx = target_size_pos.x;
                        dy = target_size_pos.y + self.target_size.y - size.y;
                    }
                    ImageAlign::Center => {}
                }
                match b.horizontal_alignment {
                    ImageAlign::Start => dx += target_size_pos.x,
                    ImageAlign::End => {
                        dx += target_size_pos.x + self.target_size.x - size.x;
                        dy += target_size_pos.y;
                    }
                    ImageAlign::Center => {}
                }
                if dx != 0.0 || dy != 0.0 {
                    trans.translate(Vec3::new(dx, dy, 0.0));
                }
            }
            renderer::set_matrix(&trans);
            self.fade_in(true);

            // baked effects: computed once, drawn like the image
            if let Some(baked) = self.baked_texture(&texture) {
                renderer::bind_texture(Some(baked.texture()));
            }
            renderer::set_texture_linear(self.linear);
            renderer::draw_triangle_strips(&self.vertices);

            if let Some(b) = &self.bato
                && b.reflection != Vec2::ZERO
            {
                self.draw_reflection(b.reflection, b.reflect_on_frame);
            }

            self.base.render_children(&trans);
            if let Some(ext) = &self.ext {
                theme_ext::render_children(ext, &trans, size);
            }
            if clipped {
                renderer::pop_clip_rect();
            }
            return;
        }
        renderer::set_matrix(&trans);
        self.base.render_children(&trans);
        if let Some(ext) = &self.ext {
            theme_ext::render_children(ext, &trans, size);
        }
    }

    /// How far the box the image is fitted in goes beyond it (left, top,
    /// right, bottom), for a negative `roundCorners`.
    fn corner_outset(&self) -> Vec4 {
        if self.bato.as_ref().is_none_or(|b| b.round_corners >= 0.0) {
            return Vec4::ZERO;
        }
        let padding = self.ext.as_ref().map_or(Vec4::ZERO, |e| e.padding);
        let padding = Vec2::new(padding.x + padding.z, padding.y + padding.w);
        outset_of(
            self.target_size - padding,
            self.base.size(),
            self.base.origin,
        )
    }

    /// The baked variant to draw, baked once per texture, size and
    /// effects (`None`: draw the texture itself).
    fn baked_texture(&mut self, texture: &Rc<TextureResource>) -> Option<Rc<BakedTexture>> {
        let size = self.base.size();
        let outset = self.corner_outset();
        let b = self.bato.as_mut()?;
        if texture.is_tiled() {
            return None;
        }
        let id = Rc::as_ptr(texture) as usize;
        if let Some((baked, for_id, for_size, for_outset)) = &b.baked
            && *for_id == id
            && *for_size == size
            && *for_outset == outset
        {
            return Some(baked.clone());
        }
        let fx = b.effects(size, outset);
        if fx.is_identity() {
            return None;
        }
        let baked = texture.baked(&fx, size)?;
        b.baked = Some((baked.clone(), id, size, outset));
        // binding the variant replaced the texture's binding
        Some(baked)
    }

    /// Batocera's mirror quad below the image, its alpha fading from
    /// `reflection.x` to `reflection.y`.
    fn draw_reflection(&self, reflection: Vec2, on_frame: bool) {
        let fade = if self.fading {
            f64::from(self.fade_opacity) / 255.0
        } else {
            1.0
        };
        let base_opacity = (f64::from(self.base.opacity) * fade) / 255.0;
        let mut alpha = base_opacity * f64::from(self.color_shift & 0xFF) / 255.0;
        let alpha2 = base_opacity * alpha * f64::from(reflection.y);
        alpha *= f64::from(reflection.x);
        let color_t = (self.color_shift & 0xFFFFFF00) | u32::from((255.0 * alpha) as u8);
        let color_b = (self.color_shift & 0xFFFFFF00) | u32::from((255.0 * alpha2) as u8);

        let v = &self.vertices;
        let h = if on_frame {
            self.target_size.y
        } else {
            v[1].pos.y - v[0].pos.y
        };
        let shift = |i: usize, tex_from: usize, col: u32| {
            Vertex::new(
                Vec2::new(v[i].pos.x, v[i].pos.y + h),
                Vec2::new(v[i].tex.x, v[tex_from].tex.y),
                col,
            )
        };
        let mirror = [
            shift(0, 1, color_t),
            shift(1, 0, color_b),
            shift(2, 3, color_t),
            shift(3, 2, color_b),
        ];
        renderer::draw_triangle_strips(&mirror);
    }

    /// `setSaturation`.
    pub fn set_saturation(&mut self, saturation: f32) {
        let b = self.bato.get_or_insert_with(Default::default);
        b.saturation = saturation.max(0.0);
        b.baked = None;
        // OptimizeVRAM: baked effects need the whole image
        self.keep_whole_if_baked();
    }

    /// `setRoundCorners`.
    pub fn set_round_corners(&mut self, round_corners: f32) {
        let b = self.bato.get_or_insert_with(Default::default);
        b.round_corners = round_corners;
        b.baked = None;
        // OptimizeVRAM: baked effects need the whole image
        self.keep_whole_if_baked();
    }

    /// Batocera's `setCustomShader`: the bundled `<shader>` baked into the
    /// image (`None` removes it); a video gives its snapshot its own.
    pub fn set_custom_shader(&mut self, shader: Option<(String, Vec<(String, String)>)>) {
        if shader.is_none() && self.bato.is_none() {
            return;
        }
        let b = self.bato.get_or_insert_with(Default::default);
        if b.shader == shader {
            return;
        }
        b.shader = shader;
        b.baked = None;
        // OptimizeVRAM: baked effects need the whole image
        self.keep_whole_if_baked();
    }

    /// The path of the `<shader>` baked into the image (tests).
    #[cfg(test)]
    pub(crate) fn custom_shader_path(&self) -> Option<&str> {
        self.bato
            .as_ref()
            .and_then(|b| b.shader.as_ref())
            .map(|(path, _)| path.as_str())
    }

    /// `setReflection`.
    pub fn set_reflection(&mut self, reflection: Vec2) {
        self.bato.get_or_insert_with(Default::default).reflection = reflection;
    }

    /// `setAllowFading` (`autoFade`).
    pub fn set_allow_fading(&mut self, allow: bool) {
        self.bato.get_or_insert_with(Default::default).allow_fading = allow;
    }

    /// The `batocera` part of the image's theming, `None` for RetroPie
    /// themes.
    pub fn has_batocera_properties(&self) -> bool {
        self.bato.is_some()
    }

    /// Gives the image Batocera's behavior without a theme element (a
    /// component of a batocera theme built by its owner, such as a grid
    /// tile's image): animated and `.m3u` paths become playlists.
    pub fn enable_batocera(&mut self) {
        self.bato.get_or_insert_with(Default::default);
    }

    /// The share id of the textures the image creates (`shared`).
    fn share(&self) -> u64 {
        self.bato.as_ref().map_or(0, |b| b.share)
    }

    /// `shared` (default true): false gives the image textures of its own,
    /// shared only with the images of the same element (`name`; the
    /// element itself for themed children and templates).
    fn apply_shared_texture(&mut self, elem: &ThemeElement, name: Option<&str>) {
        if !elem.has("shared") {
            return;
        }
        let share = if elem.get_bool("shared") {
            0
        } else {
            match name {
                Some(name) => texture_resource::share_id(name),
                None => (elem as *const ThemeElement as u64) | (1 << 63),
            }
        };
        self.bato.get_or_insert_with(Default::default).share = share;
    }

    /// Batocera's `setImage` playlists: a `.gif` / `.apng` of several
    /// frames is animated, a `.m3u` shows its images in turn. Returns false
    /// for any other path (an ordinary image).
    fn set_playlist_image(&mut self, path: &str) -> bool {
        if animated_image::is_animated_extension(path) {
            if self
                .bato
                .as_ref()
                .and_then(|b| b.playlist.as_ref())
                .is_some_and(|p| matches!(p, Playlist::Animated(..)) && p.path() == path)
            {
                return true;
            }
            let Some(anim) = AnimatedImage::open(path) else {
                return false;
            };
            // Batocera quirk kept: setAllowFading(false) stays after the
            // animation
            self.set_allow_fading(false);
            let texture = anim.texture().clone();
            if let Some(b) = &mut self.bato {
                b.playlist = Some(Playlist::Animated(path.to_owned(), Box::new(anim)));
            }
            self.async_pending = false;
            // the frames are not reduced (OptimizeVRAM): kept whole
            self.show_texture(Some(texture));
            self.pending_bound = None;
            self.vram_bound = Vec2::new(f32::INFINITY, f32::INFINITY);
            return true;
        }
        if !is_m3u(path) {
            return false;
        }
        self.set_allow_fading(false);
        let mut list = M3uPlaylist::parse(path);
        let item = list.next_item();
        if let Some(b) = &mut self.bato {
            b.playlist = Some(Playlist::M3u(
                path.to_owned(),
                Box::new(M3uState::new(Box::new(list))),
            ));
        }
        self.show_playlist_item(&item);
        true
    }

    /// Shows a `.m3u` item (the default image for none), from the
    /// playlist's cache when it was shown before.
    fn show_playlist_item(&mut self, item: &str) {
        let cached = match self.bato.as_ref().and_then(|b| b.playlist.as_ref()) {
            Some(Playlist::M3u(_, state)) if !item.is_empty() => state.cached(item),
            _ => None,
        };
        // (a cached texture still loading, AsyncImages, is set as a file:
        // drawn once loaded)
        if let Some(texture) = cached.filter(|t| t.update_texture_size()) {
            self.show_texture(Some(texture));
            return;
        }
        self.set_file_image(item, false);
        if item.is_empty() {
            return;
        }
        // (the item's texture: the next image while it loads)
        if let (Some(texture), Some(Playlist::M3u(_, state))) = (
            self.loading_texture
                .clone()
                .or_else(|| self.texture.clone()),
            self.bato.as_mut().and_then(|b| b.playlist.as_mut()),
        ) {
            state.cache(item, texture);
        }
    }

    /// The playlist's `update`: the next frame or image when it is due.
    fn update_playlist(&mut self, delta_time: i32) {
        let next = match self.bato.as_mut().and_then(|b| b.playlist.as_mut()) {
            Some(Playlist::Animated(_, anim)) => {
                // the texture was updated in place: only baked effects
                // are computed again
                if anim.update(delta_time)
                    && let Some(b) = &mut self.bato
                {
                    b.baked = None;
                }
                return;
            }
            Some(Playlist::M3u(_, state)) => state.update(delta_time),
            None => return,
        };
        if let Some(item) = next {
            self.show_playlist_item(&item);
        }
    }

    /// The image is drawn: its playlist runs.
    fn playlist_drawn(&mut self) {
        match self.bato.as_mut().and_then(|b| b.playlist.as_mut()) {
            Some(Playlist::Animated(_, anim)) => anim.on_draw(),
            Some(Playlist::M3u(_, state)) => state.on_draw(),
            None => {}
        }
    }

    /// The playlist's part of `onShow`: the time restarts and a
    /// `#RESETONSHOW` list shows its next image.
    fn playlist_on_show(&mut self) {
        let has_texture = self.texture.is_some();
        let Some(b) = self.bato.as_mut() else {
            return;
        };
        let was_showing = std::mem::replace(&mut b.showing, true);
        let next = match b.playlist.as_mut() {
            Some(Playlist::Animated(_, anim)) => {
                anim.reset_timer();
                None
            }
            Some(Playlist::M3u(_, state)) => {
                state.reset_timer();
                (!was_showing && state.list.rotate_on_show() && has_texture)
                    .then(|| state.list.next_item())
                    .filter(|item| !item.is_empty())
            }
            None => None,
        };
        if let Some(item) = next {
            self.show_playlist_item(&item);
        }
    }

    /// The playlist shown, if any.
    #[cfg(test)]
    pub fn playlist(&self) -> Option<&Playlist> {
        self.bato.as_ref().and_then(|b| b.playlist.as_ref())
    }

    /// Batocera's `setPlaylist`: the image shows the images `list` gives
    /// in turn (`name`: what the list is, such as the theme's
    /// `{random:fanart}`), starting with its first one, else the default
    /// image. Only for an image of a batocera theme (Batocera's
    /// properties); does nothing otherwise.
    pub fn set_playlist(&mut self, name: &str, mut list: Box<dyn ImagePlaylist>) {
        let Some(b) = self.bato.as_mut() else {
            return;
        };
        let item = list.next_item();
        b.playlist = Some(Playlist::M3u(
            name.to_owned(),
            Box::new(M3uState::new(list)),
        ));
        if !item.is_empty() || !self.default_path.is_empty() {
            self.show_playlist_item(&item);
        }
    }

    /// Batocera's `isTiled`: the texture shown is tiled.
    pub fn is_tiled(&self) -> bool {
        self.texture.as_ref().is_some_and(|t| t.is_tiled())
    }

    /// Batocera's `getValue`: the path of the image last set (`mPath`),
    /// else the default image's. Empty for an image of a RetroPie theme.
    pub fn value(&self) -> &str {
        match &self.bato {
            Some(b) if !b.path.is_empty() => &b.path,
            Some(_) => &self.default_path,
            None => "",
        }
    }
}

/// A path Batocera turns into a playlist (`.gif`, `.apng`, `.m3u`).
fn is_playlist_path(path: &str) -> bool {
    animated_image::is_animated_extension(path) || is_m3u(path)
}

/// A `.m3u` path (any case).
fn is_m3u(path: &str) -> bool {
    path.len() > 4
        && path.is_char_boundary(path.len() - 4)
        && path[path.len() - 4..].eq_ignore_ascii_case(".m3u")
}

/// Whether a `<shader>` uniform holds a color: Batocera's
/// `isColorProperty` (the property's name contains "color").
fn is_color_uniform(name: &str) -> bool {
    name.to_ascii_lowercase().contains("color")
}

/// `mCustomShader.parameters[prop] = value` for a uniform the shader has
/// (Batocera's `setProperty` ignores the others).
fn set_uniform(params: &mut [(String, String)], prop: &str, value: String) {
    if let Some((_, v)) = params.iter_mut().find(|(n, _)| n == prop) {
        *v = value;
    }
}

impl Themed for ImageComponent {
    /// `ImageComponent::applyTheme`: the `<shader>`'s bound properties
    /// are the image's `shader.*` (carbon's tiles enable their grayscale
    /// shader per game), a color uniform's bare colors read as colors.
    fn add_bindings(&self, elem: &ThemeElement, bindings: &mut Vec<theme_ext::NamedBinding>) {
        for (_, child) in elem.children() {
            if child.r#type != "shader" {
                continue;
            }
            for (name, binding) in child.bindings() {
                let key = format!("shader.{name}");
                let binding = if is_color_uniform(name) {
                    std::sync::Arc::new(theme_data::Binding::new(binding.source(), true))
                } else {
                    binding.clone()
                };
                match bindings.iter_mut().find(|(n, _)| *n == key) {
                    Some(entry) => entry.1 = binding,
                    None => bindings.push((key.into(), binding)),
                }
            }
        }
    }

    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.ext.as_deref()
    }

    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        &mut self.ext
    }

    fn theme_type(&self) -> &'static str {
        "image"
    }

    fn get_property(&self, name: &str) -> Option<PropValue> {
        let scale = self.base.parent_size_or_screen();
        let b = self.bato.as_deref();
        Some(match name {
            "size" | "maxSize" | "minSize" => PropValue::Pair(self.base.size() / scale),
            "color" => PropValue::Color(self.color_shift),
            "colorEnd" => PropValue::Color(self.color_shift_end),
            "reflexion" => PropValue::Pair(b.map_or(Vec2::ZERO, |b| b.reflection)),
            "roundCorners" => PropValue::Float(b.map_or(0.0, |b| b.round_corners)),
            "path" => PropValue::Str(self.texture_path.clone()),
            "default" => PropValue::Str(self.default_path.clone()),
            "saturation" => PropValue::Float(b.map_or(1.0, |b| b.saturation)),
            "autoFade" => PropValue::Bool(b.is_none_or(|b| b.allow_fading)),
            "shader.enabled" => PropValue::Bool(b.is_none_or(|b| b.shader_enabled)),
            // Batocera bug fixed: Batocera gives every uniform as a float, so
            // a bound color (`colorize` of carbon's tiles) became a float
            // string its renderer cast to an `int` (overflowing for colors
            // of red 0x80 or more): a color uniform is a color here
            _ if name.starts_with("shader.") && is_color_uniform(&name[7..]) => PropValue::Color(
                b.and_then(|b| b.shader.as_ref())
                    .and_then(|(_, params)| renderer::effects::uniform_color(params, &name[7..]))
                    .unwrap_or(0),
            ),
            _ if name.starts_with("shader.") => {
                let prop = &name[7..];
                PropValue::Float(
                    b.and_then(|b| b.shader.as_ref())
                        .and_then(|(_, params)| params.iter().find(|(n, _)| n == prop))
                        .map_or(0.0, |(_, v)| v.trim().parse().unwrap_or(0.0)),
                )
            }
            _ => return theme_ext::get_shared_property(self, name),
        })
    }

    fn set_property(&mut self, name: &str, value: &PropValue) {
        let scale = self.base.parent_size_or_screen();
        match (name, value) {
            ("w", PropValue::Float(f)) => {
                self.target_size.x = f * scale.x;
                self.resize();
            }
            ("h", PropValue::Float(f)) => {
                self.target_size.y = f * scale.y;
                self.resize();
            }
            ("maxSize" | "minSize", PropValue::Pair(v)) => {
                self.target_size = *v * scale;
                self.resize();
            }
            ("color", PropValue::Color(c)) => {
                if self.color_shift == self.color_shift_end {
                    self.set_color_shift(*c);
                } else {
                    self.color_shift = *c;
                    self.update_colors();
                }
            }
            ("colorEnd", PropValue::Color(c)) => self.set_color_shift_end(*c),
            ("autoFade", PropValue::Bool(b)) => self.set_allow_fading(*b),
            ("reflexion", PropValue::Pair(v)) => self.set_reflection(*v),
            ("roundCorners", PropValue::Float(f)) => self.set_round_corners(*f),
            ("default", PropValue::Str(s)) => {
                if self.default_path != *s
                    && !s.is_empty()
                    && crate::core::utils::file_system_util::exists(s)
                    && self.texture_path.is_empty()
                {
                    self.set_default_image(s);
                    self.set_image("", false);
                } else {
                    self.default_path = s.clone();
                }
            }
            ("path", PropValue::Str(s)) => {
                if self.texture_path != *s || self.texture.is_none() {
                    self.texture_path = s.clone();
                    self.set_image(s, false);
                }
            }
            ("saturation", PropValue::Float(f)) => self.set_saturation(*f),
            ("shader.enabled", PropValue::Bool(e)) => {
                let b = self.bato.get_or_insert_with(Default::default);
                b.shader_enabled = *e;
                b.baked = None;
            }
            (_, PropValue::Float(f)) if name.starts_with("shader.") => {
                let prop = &name[7..];
                let b = self.bato.get_or_insert_with(Default::default);
                if prop == "enabled" {
                    b.shader_enabled = *f as i32 != 0;
                } else if let Some((_, params)) = &mut b.shader {
                    set_uniform(
                        params,
                        prop,
                        crate::core::theme_data::expr::std_to_string(f64::from(*f)),
                    );
                }
                b.baked = None;
            }
            (_, PropValue::Color(c)) if name.starts_with("shader.") => {
                let b = self.bato.get_or_insert_with(Default::default);
                if let Some((_, params)) = &mut b.shader {
                    set_uniform(params, &name[7..], format!("{c:08X}"));
                }
                b.baked = None;
            }
            _ => theme_ext::set_shared_property(self, name, value),
        }
    }

    fn apply_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
        scale: Vec2,
    ) {
        if theme.is_batocera() {
            self.enable_batocera();
            self.apply_shared_texture(elem, None);
        }
        self.apply_es_element(theme, elem, properties, scale);
        if theme.is_batocera() {
            self.apply_batocera_element(elem, properties, scale);
        }
    }
}

impl ImageComponent {
    /// For the wrappers (web image, battery and network icons): the image's
    /// whole `batocera` theming from an element.
    pub fn apply_theme_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
        scale: Vec2,
    ) {
        if theme.is_batocera() {
            self.enable_batocera();
            self.apply_shared_texture(elem, None);
        }
        self.apply_es_element(theme, elem, properties, scale);
        if theme.is_batocera() {
            self.apply_batocera_element(elem, properties, scale);
        }
    }
}

/// The `"image"` component of `ThemeData::makeExtras` (`new
/// ImageComponent(window)`).
fn make_extra() -> ComponentRef {
    gui_component::make(ImageComponent::new())
}

/// Registers [`ImageComponent`] as the `"image"` theme extra (see
/// [`theme_data::register_extra_factory`]) and `batocera` component.
/// Called by `components::register_theme_extras`, which `window::init`
/// runs.
pub fn register_theme_extra() {
    theme_data::register_extra_factory("image", make_extra);
    theme_ext::register_kind::<ImageComponent>("image", make_extra);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::math::Vec3;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(w, h, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    /// A 40x20 texture decoded from memory, held by the component only.
    fn texture(tile: bool) -> Rc<TextureResource> {
        let t = TextureResource::get("", tile, false, true, true);
        t.init_from_memory(&png(40, 20));
        t
    }

    #[test]
    fn pixel_textures_have_no_source_size() {
        // (textures read whether they load as Batocera's)
        let _lock = crate::core::test_lock::lock();
        // ES quirk: initFromPixels doesn't set the source size, so the
        // component never sizes itself from such a texture.
        let t = TextureResource::get("", false, false, true, true);
        t.init_from_pixels(&[255u8; 4 * 2 * 4], 4, 2);
        let mut img = ImageComponent::new();
        img.set_image_texture(Some(t));
        assert_eq!(img.get_size(), Vec2::ZERO);
        assert_eq!(img.get_texture_size(), Vec2i::new(4, 2));
    }

    fn image() -> ImageComponent {
        let mut img = ImageComponent::new();
        img.set_image_texture(Some(texture(false)));
        img
    }

    fn pos(img: &ImageComponent) -> [(f32, f32); 4] {
        img.vertices().map(|v| (v.pos.x, v.pos.y))
    }

    fn tex(img: &ImageComponent) -> [(f32, f32); 4] {
        img.vertices().map(|v| (v.tex.x, v.tex.y))
    }

    #[test]
    fn resize_keeps_aspect_ratio_from_rounded_height() {
        // (textures read whether they load as Batocera's)
        let _lock = crate::core::test_lock::lock();
        let mut img = image();
        assert_eq!(img.get_size(), Vec2::new(40.0, 20.0));
        img.set_resize(100.0, 0.0);
        assert_eq!(img.get_size(), Vec2::new(100.0, 50.0));
        img.set_resize(0.0, 30.0);
        assert_eq!(img.get_size(), Vec2::new(60.0, 30.0));
        img.set_resize(0.0, 7.4);
        // height rounded first, width derived from it then rounded
        assert_eq!(img.get_size(), Vec2::new(14.0, 7.0));
        img.set_resize(10.0, 70.0);
        assert_eq!(img.get_size(), Vec2::new(10.0, 70.0));
        assert_eq!(img.target_size(), Vec2::new(10.0, 70.0));
    }

    #[test]
    fn artwork_keeps_its_shape_on_the_display() {
        let _lock = crate::core::test_lock::lock();
        let (sw, sh) = (renderer::get_screen_width(), renderer::get_screen_height());
        // a 640x240 CRT mode on a 4:3 screen: its pixels are twice as tall
        // as wide there, so artwork is twice as wide in pixels
        renderer::set_screen_size(640, 240);
        let mut img = image();
        img.set_artwork(true);
        img.set_resize(0.0, 30.0);
        // FRAMEBUFFER (the default): square pixels, ES's size
        assert_eq!(artwork_width_factor(), None);
        assert_eq!(img.get_size(), Vec2::new(60.0, 30.0));
        settings::set_string(ARTWORK_ASPECT_RATIO, "4:3");
        assert_eq!(artwork_width_factor(), Some(2.0));
        img.set_resize(0.0, 30.0);
        assert_eq!(img.get_size(), Vec2::new(120.0, 30.0));
        img.set_max_size(100.0, 100.0);
        assert_eq!(img.get_size(), Vec2::new(100.0, 25.0));
        // sized again and again: the same (the raster keeps the file's
        // shape)
        img.set_max_size(100.0, 100.0);
        assert_eq!(img.get_size(), Vec2::new(100.0, 25.0));
        // not artwork (a logo, a theme image): unchanged
        let mut logo = image();
        logo.set_max_size(100.0, 100.0);
        assert_eq!(logo.get_size(), Vec2::new(100.0, 50.0));
        // turned off: sized again
        img.set_artwork(false);
        assert_eq!(img.get_size(), Vec2::new(100.0, 50.0));
        // a framebuffer of the display's shape is left pixel for pixel
        renderer::set_screen_size(1920, 1080);
        settings::set_string(ARTWORK_ASPECT_RATIO, "16:9");
        assert_eq!(artwork_width_factor(), None);
        renderer::set_screen_size(320, 240);
        settings::set_string(ARTWORK_ASPECT_RATIO, "4:3");
        assert_eq!(artwork_width_factor(), None);
        // 16:9 on a 4:3 framebuffer: narrower
        settings::set_string(ARTWORK_ASPECT_RATIO, "16:9");
        assert_eq!(artwork_width_factor(), Some(0.75));
        renderer::set_screen_size(sw, sh);
    }

    #[test]
    fn max_size_fits_inside() {
        // (textures read whether they load as Batocera's)
        let _lock = crate::core::test_lock::lock();
        let mut img = image();
        img.set_max_size(100.0, 100.0);
        assert_eq!(img.get_size(), Vec2::new(100.0, 50.0));
        img.set_max_size(100.0, 30.0);
        assert_eq!(img.get_size(), Vec2::new(60.0, 30.0));
        img.set_max_size_v(Vec2::new(33.0, 33.0));
        assert_eq!(img.get_size(), Vec2::new(33.0, 17.0));
    }

    #[test]
    fn min_size_covers_and_crops() {
        // (textures read whether they load as Batocera's)
        let _lock = crate::core::test_lock::lock();
        let mut img = image();
        img.set_min_size(100.0, 100.0);
        // 200x100 scaled, a quarter cropped on each side
        assert_eq!(img.base.size(), Vec2::new(200.0, 100.0));
        assert_eq!(img.get_size(), Vec2::new(100.0, 100.0));
        assert_eq!(
            pos(&img),
            [(50.0, 0.0), (50.0, 100.0), (150.0, 0.0), (150.0, 100.0)]
        );
        // textures are bottom-up: the top edge samples v = 1
        assert_eq!(
            tex(&img),
            [(0.25, 1.0), (0.25, 0.0), (0.75, 1.0), (0.75, 0.0)]
        );
        // ES quirk: the crop stays after switching back to setResize
        img.set_resize(40.0, 20.0);
        assert_eq!(img.get_size(), Vec2::new(20.0, 20.0));
        img.uncrop();
        assert_eq!(img.get_size(), Vec2::new(40.0, 20.0));
        // ...and uncrop doesn't rebuild the vertices
        assert_eq!(pos(&img)[0], (10.0, 0.0));
    }

    #[test]
    fn plain_vertices_and_flips() {
        // (textures read whether they load as Batocera's)
        let _lock = crate::core::test_lock::lock();
        let mut img = image();
        img.set_resize(41.0, 21.0);
        assert_eq!(
            pos(&img),
            [(0.0, 0.0), (0.0, 21.0), (41.0, 0.0), (41.0, 21.0)]
        );
        assert_eq!(tex(&img), [(0.0, 1.0), (0.0, 0.0), (1.0, 1.0), (1.0, 0.0)]);
        img.set_flip_x(true);
        assert_eq!(tex(&img), [(1.0, 1.0), (1.0, 0.0), (0.0, 1.0), (0.0, 0.0)]);
        img.set_flip_y(true);
        assert_eq!(tex(&img), [(1.0, 0.0), (1.0, 1.0), (0.0, 0.0), (0.0, 1.0)]);
        img.set_flip_x(false);
        assert_eq!(tex(&img), [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)]);
    }

    #[test]
    fn crop_rounds_positions() {
        // (textures read whether they load as Batocera's)
        let _lock = crate::core::test_lock::lock();
        let mut img = image();
        img.crop(0.1, 0.25, 0.0, 0.0);
        img.set_resize(45.0, 21.0);
        // 4.5 rounds up, 5.25 down
        assert_eq!(pos(&img)[0], (5.0, 5.0));
        assert_eq!(tex(&img)[0], (0.1, 0.75));
        assert_eq!(img.get_size(), Vec2::new(45.0, 21.0) * Vec2::new(0.9, 0.75));
    }

    /// Batocera's rendering: sizes and vertices keep their fractions
    /// (Batocera commented ES's rounding out), only an SVG's vertices are
    /// rounded; `setIsLinear` / `linearSmooth` filter the draw.
    #[test]
    fn batocera_rendering_keeps_fractional_sizes_and_vertices() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(64, 48);
        renderer::set_batocera_rendering(true);
        // (images loaded at once, see `async_images_load_at_first_draw`)
        settings::set_bool("AsyncImages", false);
        let mut img = image();
        img.set_resize(0.0, 7.4);
        assert_eq!(img.get_size(), Vec2::new(14.8, 7.4));
        img.set_max_size_v(Vec2::new(33.0, 33.0));
        assert_eq!(img.get_size(), Vec2::new(33.0, 16.5));
        img.crop(0.1, 0.25, 0.0, 0.0);
        img.set_resize(45.0, 21.0);
        assert_eq!(pos(&img)[0], (4.5, 5.25));
        img.uncrop();

        // an SVG's vertices are still rounded
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.svg");
        std::fs::write(
            &path,
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="red"/></svg>"#,
        )
        .unwrap();
        let mut vector = ImageComponent::new();
        vector.set_image(path.to_str().unwrap(), false);
        assert!(vector.get_texture().is_some_and(|t| t.is_scalable()));
        vector.crop(0.1, 0.25, 0.0, 0.0);
        vector.set_resize(45.0, 21.0);
        assert_eq!(pos(&vector)[0], (5.0, 5.0));

        // the draw is filtered when the image is linear
        img.set_is_linear(true);
        img.render(&Transform::IDENTITY);
        img.set_is_linear(false);
        img.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert_eq!(
            cmds.iter().map(|c| c.smooth).collect::<Vec<_>>(),
            [true, false]
        );
        renderer::set_batocera_rendering(false);

        // ES's rendering rounds the same image and never filters it
        let mut img = image();
        img.set_resize(0.0, 7.4);
        assert_eq!(img.get_size(), Vec2::new(14.0, 7.0));
        img.set_is_linear(true);
        img.render(&Transform::IDENTITY);
        assert!(rec.frame().iter().all(|c| !c.smooth));
        drop(renderer::deinit());
    }

    #[test]
    fn tiled_texture_repeats() {
        // (textures read whether they load as Batocera's)
        let _lock = crate::core::test_lock::lock();
        // tiled: the size is the target, (0, 0) without one. ES bug fixed:
        // ES then rasterizes the texture at 0x0, which zeroed its source
        // size and stopped any later resize of it (a bitmap keeps its
        // source size now).
        let mut img = ImageComponent::new();
        img.set_image_texture(Some(texture(true)));
        assert_eq!(img.get_size(), Vec2::new(0.0, 0.0));
        img.set_resize(100.0, 50.0);
        assert_eq!(img.get_size(), Vec2::new(100.0, 50.0));

        let mut img = ImageComponent::new();
        img.set_resize(100.0, 50.0);
        img.set_image_texture(Some(texture(true)));
        assert_eq!(img.get_size(), Vec2::new(100.0, 50.0));
        assert_eq!(tex(&img), [(0.0, 2.5), (0.0, 0.0), (2.5, 2.5), (2.5, 0.0)]);
        img.set_flip_y(true);
        assert_eq!(tex(&img)[1], (0.0, 2.5));
    }

    #[test]
    fn colors_gradient_opacity_and_fade() {
        // (textures read whether they load as Batocera's)
        let _lock = crate::core::test_lock::lock();
        let mut img = image();
        img.set_color_shift(0xFF000080);
        assert!(img.vertices().iter().all(|v| v.col == 0xFF000080));
        img.set_color_shift_end(0x00FF00FF);
        let cols = img.vertices().map(|v| v.col);
        assert_eq!(cols, [0xFF000080, 0x00FF00FF, 0xFF000080, 0x00FF00FF]);
        img.set_color_gradient_horizontal(false);
        let cols = img.vertices().map(|v| v.col);
        assert_eq!(cols, [0xFF000080, 0xFF000080, 0x00FF00FF, 0x00FF00FF]);
        img.set_opacity(128);
        // 0x80 * 128/255 = 64.25, truncated
        assert_eq!(img.vertices()[0].col, 0xFF000040);

        img.set_opacity(255);
        img.fade_in(false);
        assert_eq!(img.vertices()[0].col & 0xFF, 0);
        img.fade_in(true);
        assert_eq!(img.fade_opacity, 17);
        for _ in 0..14 {
            img.fade_in(true);
        }
        assert!(!img.fading);
        assert_eq!(img.vertices()[0].col, 0xFF000080);

        // forceLoad images never fade
        let mut forced = ImageComponent::new_ex(true, true);
        forced.fade_in(false);
        assert!(!forced.fading);
    }

    #[test]
    fn rotation_size_and_help() {
        let _lock = crate::core::test_lock::lock();
        let mut img = image();
        img.set_resize(0.0, 10.0);
        assert_eq!(img.get_rotation_size(), Vec2::new(20.0, 10.0));
        img.set_rotate_by_target_size(true);
        assert_eq!(img.get_rotation_size(), Vec2::new(0.0, 10.0));
        assert_eq!(img.get_help_prompts(), vec![("a".into(), "select".into())]);
        assert!(img.has_image());
        img.set_image("", false);
        assert!(!img.has_image());
        assert_eq!(img.get_texture_size(), Vec2i::new(0, 0));
    }

    #[test]
    fn memory_image_and_default_path() {
        let _lock = crate::core::test_lock::lock();
        let mut img = ImageComponent::new();
        img.set_image_data(&png(6, 3), false);
        assert_eq!(img.get_size(), Vec2::new(6.0, 3.0));

        img.set_default_image(":/frame.png");
        img.set_image("", false);
        assert!(img.has_image());
        assert_eq!(img.get_texture_size(), Vec2i::new(48, 48));
    }

    #[test]
    fn render_draws_the_quad_with_the_transform() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let mut img = image();
        img.set_position(100.0, 50.0, 0.0);
        img.set_origin(0.5, 0.5);
        img.render(&Transform::IDENTITY);
        let frame = rec.frame();
        assert_eq!(frame.len(), 1);
        let cmd = &frame[0];
        assert!(cmd.texture.is_some());
        let p: Vec<_> = cmd.verts.iter().map(|v| (v.pos.x, v.pos.y)).collect();
        assert_eq!(
            p,
            [(80.0, 40.0), (80.0, 60.0), (120.0, 40.0), (120.0, 60.0)]
        );

        // invisible / transparent: nothing drawn
        img.set_opacity(0);
        img.render(&Transform::IDENTITY);
        img.set_opacity(255);
        img.set_visible(false);
        img.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());

        // DebugImage adds the target and size rectangles
        img.set_visible(true);
        img.set_resize(80.0, 0.0);
        settings::set_bool("DebugImage", true);
        img.render(&Transform::IDENTITY);
        settings::set_bool("DebugImage", false);
        let frame = rec.frame();
        assert_eq!(frame.len(), 3);
        assert!(frame[0].texture.is_none() && frame[1].texture.is_none());
        assert_eq!(frame[1].verts[0].col, 0x00000033);
    }

    #[test]
    fn theme_size_path_color() {
        let _lock = test_util::settings_lock();
        renderer::set_screen_size(1280, 720);
        let theme = test_util::theme(
            r#"<view name="detailed">
                <image name="md_image">
                    <pos>0.5 0.25</pos>
                    <maxSize>0.25 0.25</maxSize>
                    <origin>0.5 0.5</origin>
                    <path>:/frame.png</path>
                    <color>FF0000FF</color>
                    <colorEnd>0000FFFF</colorEnd>
                    <gradientType>vertical</gradientType>
                </image>
            </view>"#,
        );
        let mut img = ImageComponent::new();
        img.apply_theme(&theme, "detailed", "md_image", theme_flags::ALL);
        assert_eq!(img.get_position(), Vec3::new(640.0, 180.0, 0.0));
        assert_eq!(img.get_origin(), Vec2::new(0.5, 0.5));
        // 48x48 frame.png in a 320x180 box
        assert_eq!(img.get_size(), Vec2::new(180.0, 180.0));
        let cols = img.vertices().map(|v| v.col);
        assert_eq!(cols, [0xFF0000FF, 0xFF0000FF, 0x0000FFFF, 0x0000FFFF]);

        // Without SIZE in `properties`, <maxSize> is ignored and the image
        // keeps its texture size. ES quirk: `rasterizeAt` overwrote the
        // source size of the shared (cached) frame.png texture, so this
        // image takes the other one's 180x180 instead of the file's 48x48.
        let mut img2 = ImageComponent::new();
        img2.apply_theme(&theme, "detailed", "md_image", theme_flags::PATH);
        assert_eq!(img2.get_size(), Vec2::new(180.0, 180.0));
        assert_eq!(img2.get_texture_size(), Vec2i::new(48, 48));
    }

    #[test]
    fn theme_extra_factory() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        crate::core::components::register_theme_extras();
        let theme = test_util::theme(
            r#"<view name="system">
                <image name="bg" extra="true"><path>:/frame.png</path></image>
                <text name="label" extra="true"><text>Hi</text></text>
            </view>"#,
        );
        let extras = ThemeData::make_extras(&theme, "system");
        assert_eq!(extras.len(), 2);
        let first = extras[0].borrow();
        assert!(first.as_any().downcast_ref::<ImageComponent>().is_some());
        assert_eq!(first.get_z_index(), 10.0);
        let second = extras[1].borrow();
        assert_eq!(second.get_value(), "Hi");
    }

    /// `OptimizeVRAM` tests: an RGBA image `w`x`h` with detail at every
    /// scale and transparent, translucent and opaque texels, written to
    /// `name` in `dir`.
    fn detailed_png(dir: &std::path::Path, name: &str, w: u32, h: u32) -> String {
        let img = image::RgbaImage::from_fn(w, h, |x, y| {
            let n = x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503) ^ (x * y);
            let a = match (x / 7 + y / 5) % 4 {
                0 => 0,
                1 => 255,
                _ => (n >> 8) as u8,
            };
            image::Rgba([n as u8, (n >> 16) as u8, (x ^ y) as u8, a])
        });
        let path = dir.join(name);
        img.save(&path).unwrap();
        path.to_str().unwrap().to_owned()
    }

    /// Settings restored when dropped.
    struct VramSettings(bool, String);

    impl VramSettings {
        fn software() -> Self {
            let saved = VramSettings(
                settings::get_bool("OptimizeVRAM"),
                settings::get_string("Renderer"),
            );
            settings::set_string("Renderer", "software");
            saved
        }
    }

    impl Drop for VramSettings {
        fn drop(&mut self) {
            settings::set_bool("OptimizeVRAM", self.0);
            settings::set_string("Renderer", &self.1);
        }
    }

    const W: i32 = 1280;
    const H: i32 = 720;

    /// Renders `img` under `trans` with the software rasterizer.
    fn rasterize(rec: &Recorder, img: &mut ImageComponent, trans: &Transform) -> Vec<u32> {
        img.render(trans);
        let cmds = rec.frame();
        crate::core::renderer::software::rasterize(
            &crate::core::renderer::DisplayList::from_cmds(&cmds),
            W,
            H,
        )
    }

    /// An image of `path`, max-sized (or stretched) to `size`, centered
    /// at a fractional position.
    fn sized(path: &str, size: Vec2, stretch: bool) -> ImageComponent {
        let mut img = ImageComponent::new();
        img.set_origin(0.5, 0.5);
        img.set_position(640.3, 360.6, 0.0);
        if stretch {
            img.set_resize_v(size);
        } else {
            img.set_max_size_v(size);
        }
        img.set_image(path, false);
        img
    }

    /// Waits (60 s at most) for `done`, updating `img` between checks
    /// when `update` is set.
    // generous: under qemu on a loaded machine the shared texture loader
    // thread may take seconds to reach this test's file
    fn wait_for(img: &mut ImageComponent, update: bool, done: impl Fn(&ImageComponent) -> bool) {
        let start = Instant::now();
        while !done(img) && start.elapsed() < std::time::Duration::from_mins(1) {
            std::thread::sleep(std::time::Duration::from_millis(1));
            if update {
                img.update(0);
            }
        }
        assert!(done(img), "timed out");
    }

    /// The system view's deferred assets: an image whose file is read later
    /// reads nothing when set, and is laid out and drawn as the image
    /// loaded at once, whether it is loaded when drawn or on the loader
    /// thread first; dynamic or not, a bitmap or an SVG.
    #[test]
    fn deferred_images_load_when_drawn_or_in_the_background() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(W, H);
        settings::set_bool("AsyncImages", false);
        let dir = tempfile::tempdir().unwrap();
        let png = detailed_png(dir.path(), "a.png", 64, 48);
        let svg = dir.path().join("logo.svg");
        std::fs::write(
            &svg,
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="30"><rect width="90" height="30" fill="red"/><circle cx="45" cy="15" r="12" fill="blue"/></svg>"#,
        )
        .unwrap();
        let svg = svg.to_str().unwrap().to_owned();
        let size = Vec2::new(200.0, 50.0);
        let make = |path: &str, dynamic: bool, deferred: bool| {
            let mut img = ImageComponent::new_ex(false, dynamic);
            if deferred {
                img.set_deferred();
            }
            img.set_origin(0.5, 0.5);
            img.set_position(640.3, 360.6, 0.0);
            img.set_max_size_v(size);
            img.set_image(path, false);
            img
        };
        for path in [&png, &svg] {
            for dynamic in [false, true] {
                // ES's image, drawn until its texture is there
                let mut at_once = make(path, dynamic, false);
                let mut expected = rasterize(&rec, &mut at_once, &Transform::IDENTITY);
                wait_for(&mut at_once, false, |img| {
                    img.get_texture().is_some_and(|t| !t.is_load_pending())
                });
                for _ in 0..30 {
                    expected = rasterize(&rec, &mut at_once, &Transform::IDENTITY);
                }
                let expected_size = at_once.get_size();
                let expected_vertices = *at_once.vertices();
                drop(at_once);

                for background in [false, true] {
                    let mut img = make(path, dynamic, true);
                    let texture = img.get_texture().unwrap();
                    assert!(img.is_deferred(), "{path} {dynamic}");
                    assert_eq!(img.get_size(), Vec2::ZERO);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    assert!(
                        texture.is_load_pending(),
                        "read before asked: {path} {dynamic}"
                    );
                    if background {
                        let start = Instant::now();
                        while !img.advance_deferred()
                            && start.elapsed() < std::time::Duration::from_mins(1)
                        {
                            std::thread::sleep(std::time::Duration::from_millis(1));
                        }
                        assert!(!img.is_deferred(), "{path} {dynamic}");
                        assert!(!texture.is_load_pending());
                    }
                    let mut frame = Vec::new();
                    for _ in 0..30 {
                        frame = rasterize(&rec, &mut img, &Transform::IDENTITY);
                        if dynamic && !background {
                            // ES's own load of a dynamic texture
                            wait_for(&mut img, false, |img| {
                                img.get_texture().is_some_and(|t| !t.is_load_pending())
                            });
                        }
                    }
                    assert!(!img.is_deferred());
                    assert_eq!(
                        img.get_size(),
                        expected_size,
                        "{path} {dynamic} {background}"
                    );
                    assert_eq!(*img.vertices(), expected_vertices);
                    assert!(frame == expected, "{path} {dynamic} {background}");
                }
            }
        }
    }

    /// The game list views' images: a deferred image off the screen, or met
    /// while the views move, is not drawn and reads nothing; its updates
    /// then load it on the loader thread, and it is drawn as the image
    /// loaded at once. One whose first draw found no file defers the next
    /// file set until drawn.
    #[test]
    fn deferred_images_off_the_screen_or_moving_load_in_the_background() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(W, H);
        settings::set_bool("AsyncImages", false);
        let dir = tempfile::tempdir().unwrap();
        let png = detailed_png(dir.path(), "met.png", 64, 48);
        let size = Vec2::new(200.0, 50.0);
        let make = |deferred: bool| {
            let mut img = ImageComponent::new();
            if deferred {
                img.set_deferred();
            }
            img.set_origin(0.5, 0.5);
            img.set_position(640.3, 360.6, 0.0);
            img.set_max_size_v(size);
            img.set_image(&png, false);
            img
        };
        let mut at_once = make(false);
        let expected = rasterize(&rec, &mut at_once, &Transform::IDENTITY);
        drop(at_once);

        let below = Transform::from_translation(Vec3::new(0.0, 1000.0, 0.0));
        for moving in [false, true] {
            let mut img = make(true);
            let texture = img.get_texture().unwrap();
            let blank = if moving {
                let wait = set_deferred_loads_wait(true);
                let frame = rasterize(&rec, &mut img, &Transform::IDENTITY);
                let _ = set_deferred_loads_wait(wait);
                frame
            } else {
                rasterize(&rec, &mut img, &below)
            };
            assert!(img.is_deferred(), "{moving}");
            assert!(texture.is_load_pending(), "read: {moving}");
            assert!(blank.iter().all(|&p| p == blank[0]), "drawn: {moving}");
            let start = Instant::now();
            while img.is_deferred() && start.elapsed() < std::time::Duration::from_mins(1) {
                img.update(16);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert!(!img.is_deferred(), "{moving}");
            let same = rasterize(&rec, &mut img, &Transform::IDENTITY) == expected;
            assert!(same, "{moving}");
        }

        // nothing set before its first draw: the next file is deferred too
        let mut img = ImageComponent::new();
        img.set_deferred();
        img.set_image("", false);
        img.set_max_size_v(size);
        img.set_image(&png, false);
        assert!(img.is_deferred());
        rasterize(&rec, &mut img, &Transform::IDENTITY);
        assert!(!img.is_deferred());
        // drawn: the next one is loaded at once, as ES's
        let other = detailed_png(dir.path(), "next.png", 32, 32);
        img.set_image(&other, false);
        assert!(!img.is_deferred());
        assert!(!img.get_texture().unwrap().is_load_pending());
    }

    /// Batocera's `ensureTexture` (the system view's neighbours): an image
    /// left for its first draw (`AsyncImages`) is read before it, kept
    /// queued when hidden without having shown, then drawn as the image
    /// loaded at once.
    #[test]
    fn preloaded_images_load_before_their_first_draw() {
        use crate::core::resources::texture_data::LoadStatus;
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        let path = detailed_png(dir.path(), "preloaded.png", 64, 48);
        let size = Vec2::new(40.0, 40.0);

        settings::set_bool("AsyncImages", false);
        let mut at_once = sized(&path, size, false);
        let expected = rasterize(&rec, &mut at_once, &Transform::IDENTITY);
        drop(at_once);

        settings::set_bool("AsyncImages", true);
        let mut img = sized(&path, size, false);
        let texture = img.get_texture().unwrap();
        let status = |t: &TextureResource| t.texture_data().unwrap().load_status();
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(status(&texture), LoadStatus::Loading);
        img.preload_texture(true);
        img.on_hide();
        wait_for(&mut img, false, |_| status(&texture) == LoadStatus::Loaded);
        // loaded: nothing more to queue
        assert!(!texture.preload());
        assert_eq!(rasterize(&rec, &mut img, &Transform::IDENTITY), expected);
        assert!(!img.is_async_pending());
        settings::set_bool("AsyncImages", false);
    }

    /// Frame elision: a loading image that is not drawn (hidden: its load
    /// starts at its first draw, which never comes) asks for no frame, as
    /// it can show nothing; shown, it asks for the frames that start and
    /// show it.
    #[test]
    fn a_hidden_loading_image_asks_for_no_frames() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        let path = detailed_png(dir.path(), "hidden-asks.png", 64, 48);
        settings::set_bool("AsyncImages", true);
        let mut img = sized(&path, Vec2::new(40.0, 40.0), false);
        assert!(img.is_async_pending());
        img.set_visible(false);
        for _ in 0..3 {
            crate::core::frame_elision::clear_request();
            img.update(16);
            assert!(!crate::core::frame_elision::is_requested());
            assert!(img.is_async_pending());
        }
        img.set_visible(true);
        crate::core::frame_elision::clear_request();
        img.update(16);
        assert!(crate::core::frame_elision::is_requested());
    }

    /// Batocera's `AsyncImages`: a dynamic image reads its file when it is
    /// first drawn, draws nothing until then, and once loaded draws
    /// exactly what the image loaded at once draws.
    #[test]
    fn async_images_load_at_first_draw() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        let path = detailed_png(dir.path(), "a.png", 64, 48);
        let size = Vec2::new(40.0, 40.0);

        settings::set_bool("AsyncImages", false);
        let mut at_once = sized(&path, size, false);
        assert!(!at_once.is_async_pending());
        let expected = rasterize(&rec, &mut at_once, &Transform::IDENTITY);
        let expected_size = at_once.get_size();
        let expected_vertices = *at_once.vertices();
        drop(at_once);

        settings::set_bool("AsyncImages", true);
        for update in [true, false] {
            let mut img = sized(&path, size, false);
            assert!(img.is_async_pending());
            assert_eq!(img.get_texture_size(), Vec2i::new(0, 0));
            let texture = img.get_texture().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
            // a loading image asks for the frames that start and show it
            // (frame elision)
            crate::core::frame_elision::clear_request();
            img.update(0);
            assert!(crate::core::frame_elision::is_requested());
            assert_eq!(
                texture.texture_data().unwrap().load_status(),
                crate::core::resources::texture_data::LoadStatus::Loading,
                "read before its first draw"
            );

            // the first draw starts the load and draws nothing, unless the
            // loader thread finished between the request and the draw's
            // own check (a busy machine can schedule it first): then it
            // is laid out and drawn at once (that frame is taken here,
            // so the frame compared below draws the image once)
            img.render(&Transform::IDENTITY);
            let first = rec.frame();
            if img.is_async_pending() {
                assert!(first.is_empty());
                if update {
                    wait_for(&mut img, true, |img| !img.is_async_pending());
                } else {
                    // not updated (a view sliding in): laid out at its draw
                    // (ES bug fixed: drawn with the previous image's vertices)
                    wait_for(&mut img, false, |_| texture.update_texture_size());
                    assert!(img.is_async_pending());
                }
            }
            assert_eq!(
                rasterize(&rec, &mut img, &Transform::IDENTITY),
                expected,
                "update: {update}"
            );
            assert!(!img.is_async_pending());
            assert_eq!(img.get_size(), expected_size);
            assert_eq!(*img.vertices(), expected_vertices);
            drop(img);
            drop(texture);
        }

        // loaded at once: forced, not dynamic, internal resources
        let forced = detailed_png(dir.path(), "forced.png", 6, 4);
        let mut img = ImageComponent::new_ex(true, true);
        img.set_image(&forced, false);
        assert!(!img.is_async_pending());
        assert_eq!(img.get_texture_size(), Vec2i::new(6, 4));
        let fixed = detailed_png(dir.path(), "fixed.png", 5, 3);
        let mut img = ImageComponent::new_ex(false, false);
        img.set_image(&fixed, false);
        assert!(!img.is_async_pending());
        assert_eq!(img.get_texture_size(), Vec2i::new(5, 3));
        let mut img = ImageComponent::new();
        img.set_image(":/frame.png", false);
        assert!(!img.is_async_pending());
        assert_ne!(img.get_texture_size(), Vec2i::new(0, 0));

        // an image loaded at once of a file another image left for its
        // first draw: loaded now, for both
        let shared = detailed_png(dir.path(), "shared.png", 7, 9);
        let mut waiting = ImageComponent::new();
        waiting.set_image(&shared, false);
        assert!(waiting.is_async_pending());
        let mut img = ImageComponent::new_ex(false, false);
        img.set_image(&shared, false);
        assert_eq!(img.get_texture_size(), Vec2i::new(7, 9));
        waiting.update(0);
        assert!(!waiting.is_async_pending());
        assert_eq!(waiting.get_size(), Vec2::new(7.0, 9.0));

        // hidden before its texture loaded: queued again at its next draw
        let hidden = detailed_png(dir.path(), "hidden.png", 3, 3);
        let mut img = ImageComponent::new();
        img.set_image(&hidden, false);
        img.render(&Transform::IDENTITY);
        assert!(!img.load_on_draw);
        let _ = rec.frame();
        // the loader thread may already have read the 3x3 file during that
        // draw (it then laid it out): nothing is left to cancel
        let loaded = !img.is_async_pending();
        img.on_hide();
        assert_eq!(img.load_on_draw, !loaded);
        img.render(&Transform::IDENTITY);
        let _ = rec.frame();
        assert!(!img.load_on_draw);
        wait_for(&mut img, true, |img| !img.is_async_pending());
        assert_eq!(img.get_texture_size(), Vec2i::new(3, 3));
    }

    /// Batocera's `AsyncImages` with a `batocera` image that does not fade
    /// (`autoFade` false, playlists): the shown image stays drawn while
    /// the next one loads, without being drawn (`mLoadingTexture`).
    #[test]
    fn async_images_keep_the_previous_image_while_the_next_one_loads() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(W, H);
        settings::set_bool("AsyncImages", true);
        let dir = tempfile::tempdir().unwrap();
        let a = detailed_png(dir.path(), "a.png", 8, 6);
        let b = detailed_png(dir.path(), "b.png", 10, 4);
        let mut img = ImageComponent::new();
        img.enable_batocera();
        img.set_allow_fading(false);
        img.on_show();
        img.set_image(&a, false);
        assert!(img.is_async_pending());
        img.render(&Transform::IDENTITY);
        wait_for(&mut img, true, |img| !img.is_async_pending());
        assert_eq!(img.get_texture_size(), Vec2i::new(8, 6));

        img.set_image(&b, false);
        assert!(!img.is_async_pending());
        assert_eq!(img.get_texture_size(), Vec2i::new(8, 6));
        assert_eq!(img.get_size(), Vec2::new(8.0, 6.0));
        img.render(&Transform::IDENTITY);
        assert!(!rec.frame().is_empty(), "the previous image is drawn");
        wait_for(&mut img, true, |img| {
            img.get_texture_size() == Vec2i::new(10, 4)
        });
        assert_eq!(img.get_size(), Vec2::new(10.0, 4.0));

        // fading images show nothing while their next image loads
        let c = detailed_png(dir.path(), "c.png", 2, 2);
        img.set_allow_fading(true);
        img.set_image(&c, false);
        assert!(img.is_async_pending());
        img.render(&Transform::IDENTITY);
        // the image is shown, so its load may already have ended (a 2x2
        // file on a fast loader thread): what must not be drawn is the
        // previous image
        assert!(
            rec.frame().is_empty() || img.get_texture_size() == Vec2i::new(2, 2),
            "the previous image is not drawn"
        );
        wait_for(&mut img, true, |img| !img.is_async_pending());
        assert_eq!(img.get_texture_size(), Vec2i::new(2, 2));
    }

    #[test]
    fn optimize_vram_draws_the_same_pixels() {
        let _lock = test_util::settings_lock();
        let _settings = VramSettings::software();
        let rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        // even sides, then odd ones (most real box art), one side or both
        for (iw, ih) in [(640, 480), (640, 479), (641, 480), (639, 481)] {
            let on = detailed_png(dir.path(), &format!("on{iw}x{ih}.png"), iw, ih);
            let off = detailed_png(dir.path(), &format!("off{iw}x{ih}.png"), iw, ih);
            let max_reduction = draws_the_same_pixels(&rec, &on, &off);
            // 3 px (a 4 px bound): 640 / 4 = 160, 7 steps (128 texels)
            assert_eq!(max_reduction, 7, "{iw}x{ih}");
        }
    }

    /// Draws the image `off` whole and `on` with `OptimizeVRAM` (the same
    /// file) at sizes around the reduction thresholds, comparing the
    /// pixels; returns the largest reduction met.
    fn draws_the_same_pixels(rec: &Recorder, on: &str, off: &str) -> u32 {
        let mut max_reduction = 0;
        // sizes around the 2x, 4x, 8x and 16x thresholds of the 640 px
        // width and of the 480 px height, and odd ones
        let sizes = [
            (640.0, 480.0, false),
            (330.0, 330.0, false),
            (321.0, 400.0, false),
            (320.0, 400.0, false),
            (319.0, 400.0, false),
            (319.5, 239.5, false),
            (213.3, 213.3, false),
            (161.0, 161.0, false),
            (160.0, 120.0, false),
            (159.0, 119.0, false),
            (100.5, 75.25, false),
            (81.0, 81.0, false),
            (80.0, 60.0, false),
            (79.0, 59.0, false),
            (41.0, 31.0, false),
            (40.0, 30.0, false),
            (39.0, 29.0, false),
            (17.0, 13.0, false),
            (3.0, 3.0, false),
            (160.0, 400.0, true),
            (400.0, 120.0, true),
            (159.0, 239.0, true),
            (100.0, 0.0, true),
            (0.0, 61.0, true),
        ];
        for (w, h, stretch) in sizes {
            let size = Vec2::new(w, h);
            settings::set_bool("OptimizeVRAM", false);
            let mut whole = sized(off, size, stretch);
            let expected = rasterize(rec, &mut whole, &Transform::IDENTITY);
            assert_eq!(whole.get_texture().unwrap().reduction(), 0);
            settings::set_bool("OptimizeVRAM", true);
            let mut reduced = sized(on, size, stretch);
            let got = rasterize(rec, &mut reduced, &Transform::IDENTITY);
            assert_eq!(whole.get_size(), reduced.get_size());
            let reduction = reduced.get_texture().unwrap().reduction();
            max_reduction = max_reduction.max(reduction);
            assert!(
                got == expected,
                "{off}: {w}x{h} (stretch {stretch}, reduced {reduction})"
            );
        }
        max_reduction
    }

    #[test]
    fn optimize_vram_sizes_and_memory() {
        let _lock = test_util::settings_lock();
        let _settings = VramSettings::software();
        let rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        let path = detailed_png(dir.path(), "a.png", 640, 480);
        settings::set_bool("OptimizeVRAM", true);
        let mut img = sized(&path, Vec2::new(100.0, 100.0), false);
        rasterize(&rec, &mut img, &Transform::IDENTITY);
        let tex = img.get_texture().unwrap();
        // 640 / 101 = 6.3: two steps, 160x120 texels
        assert_eq!(tex.reduction(), 2);
        assert_eq!(tex.get_size(), Vec2i::new(640, 480));
        assert_eq!(img.get_size(), Vec2::new(100.0, 75.0));
        let data = tex.texture_data().unwrap();
        let texture = data.texture().unwrap();
        assert_eq!((texture.width(), texture.height()), (160, 120));
        // 6.4 texels per pixel samples level 2: the reduced base itself
        assert_eq!(data.get_vram_usage(), 160 * 120 * 4);

        // odd sides: reduced too, each step dropping the last row or
        // column as the renderer's mip chain does
        let odd = detailed_png(dir.path(), "odd.png", 641, 479);
        let mut img = sized(&odd, Vec2::new(100.0, 100.0), false);
        rasterize(&rec, &mut img, &Transform::IDENTITY);
        assert_eq!(img.get_texture().unwrap().reduction(), 2);
        assert_eq!(img.get_texture().unwrap().get_size(), Vec2i::new(641, 479));
        let data = img.get_texture().unwrap().texture_data().unwrap();
        let texture = data.texture().unwrap();
        assert_eq!((texture.width(), texture.height()), (160, 119));
        assert_eq!(
            (
                texture.full_width(),
                texture.full_height(),
                texture.reduction()
            ),
            (641, 479, 2)
        );
        assert_eq!(data.get_vram_usage(), 160 * 119 * 4);

        // GPU renderers and the setting off keep images whole
        settings::set_string("Renderer", "gl");
        let gl = detailed_png(dir.path(), "gl.png", 640, 480);
        let img = sized(&gl, Vec2::new(100.0, 100.0), false);
        assert_eq!(img.get_texture().unwrap().reduction(), 0);
        settings::set_string("Renderer", "software");
        settings::set_bool("OptimizeVRAM", false);
        let unset = detailed_png(dir.path(), "unset.png", 640, 480);
        let img = sized(&unset, Vec2::new(100.0, 100.0), false);
        assert_eq!(img.get_texture().unwrap().reduction(), 0);

        // tiled and natural-size images stay whole
        settings::set_bool("OptimizeVRAM", true);
        let mut tiled = ImageComponent::new();
        tiled.set_resize(100.0, 100.0);
        tiled.set_image(&detailed_png(dir.path(), "tile.png", 640, 480), true);
        assert_eq!(tiled.get_texture().unwrap().reduction(), 0);
        let mut natural = ImageComponent::new();
        natural.set_image(&detailed_png(dir.path(), "natural.png", 640, 480), false);
        assert_eq!(natural.get_texture().unwrap().reduction(), 0);
    }

    #[test]
    fn optimize_vram_reloads_when_drawn_larger() {
        let _lock = test_util::settings_lock();
        let _settings = VramSettings::software();
        let rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        let on = detailed_png(dir.path(), "on.png", 640, 480);
        let off = detailed_png(dir.path(), "off.png", 640, 480);
        let scaled = |k: f32| {
            let mut t = Transform::IDENTITY;
            t.m[0] = k;
            t.m[5] = k;
            t
        };
        settings::set_bool("OptimizeVRAM", false);
        let mut whole = sized(&off, Vec2::new(100.0, 100.0), false);
        settings::set_bool("OptimizeVRAM", true);
        let mut img = sized(&on, Vec2::new(100.0, 100.0), false);
        let tex = img.get_texture().unwrap();
        assert_eq!(tex.reduction(), 2);
        // a parent scaling it 1.5x: 640 / 151 = 4.2, still two steps
        let t = scaled(1.5);
        assert!(rasterize(&rec, &mut img, &t) == rasterize(&rec, &mut whole, &t));
        assert_eq!(tex.reduction(), 2);
        // 3x: 640 / 301 = 2.1, reloaded with one step before the draw
        let t = scaled(3.0);
        assert!(rasterize(&rec, &mut img, &t) == rasterize(&rec, &mut whole, &t));
        assert_eq!(tex.reduction(), 1);
        // smaller again: kept (at most one reload per step)
        let t = scaled(0.5);
        assert!(rasterize(&rec, &mut img, &t) == rasterize(&rec, &mut whole, &t));
        assert_eq!(tex.reduction(), 1);

        // another requester drawing it larger shares the texture: reloaded
        // before its first draw
        let mut big = sized(&on, Vec2::new(400.0, 400.0), false);
        assert!(Rc::ptr_eq(&big.get_texture().unwrap(), &tex));
        assert_eq!(tex.reduction(), 1);
        settings::set_bool("OptimizeVRAM", false);
        let mut big_whole = sized(&off, Vec2::new(400.0, 400.0), false);
        settings::set_bool("OptimizeVRAM", true);
        let id = Transform::IDENTITY;
        assert!(rasterize(&rec, &mut big, &id) == rasterize(&rec, &mut big_whole, &id));
        assert_eq!(tex.reduction(), 0);

        // a rotated draw (triangles, base level) asks for the whole image
        let rotated_path = detailed_png(dir.path(), "rot.png", 640, 480);
        let mut rotated = sized(&rotated_path, Vec2::new(100.0, 100.0), false);
        assert_eq!(rotated.get_texture().unwrap().reduction(), 2);
        rotated.set_rotation_degrees(30.0);
        rasterize(&rec, &mut rotated, &id);
        assert_eq!(rotated.get_texture().unwrap().reduction(), 0);

        // Batocera effects are baked from the whole image
        let fx_path = detailed_png(dir.path(), "fx.png", 640, 480);
        let mut fx = sized(&fx_path, Vec2::new(100.0, 100.0), false);
        assert_eq!(fx.get_texture().unwrap().reduction(), 2);
        fx.set_saturation(0.5);
        rasterize(&rec, &mut fx, &id);
        assert_eq!(fx.get_texture().unwrap().reduction(), 0);
    }

    #[test]
    fn optimize_vram_hidden_images_wait_for_their_first_draw() {
        let _lock = test_util::settings_lock();
        let _settings = VramSettings::software();
        let rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        let on = detailed_png(dir.path(), "on.png", 640, 480);
        let off = detailed_png(dir.path(), "off.png", 640, 480);
        settings::set_bool("OptimizeVRAM", true);
        let tile = sized(&on, Vec2::new(100.0, 100.0), false);
        let tex = tile.get_texture().unwrap();
        assert_eq!(tex.reduction(), 2);
        // a hidden, larger image of the same file (the grid view's
        // md_image): no reload while it is not drawn
        let mut hidden = ImageComponent::new();
        hidden.set_visible(false);
        hidden.set_origin(0.5, 0.5);
        hidden.set_position(640.3, 360.6, 0.0);
        hidden.set_max_size(400.0, 400.0);
        hidden.set_image(&on, false);
        assert!(Rc::ptr_eq(&hidden.get_texture().unwrap(), &tex));
        assert_eq!(tex.reduction(), 2);
        // shown: reloaded whole before its first draw
        hidden.set_visible(true);
        settings::set_bool("OptimizeVRAM", false);
        let mut whole = sized(&off, Vec2::new(400.0, 400.0), false);
        settings::set_bool("OptimizeVRAM", true);
        let id = Transform::IDENTITY;
        assert!(rasterize(&rec, &mut hidden, &id) == rasterize(&rec, &mut whole, &id));
        assert_eq!(tex.reduction(), 0);
    }

    #[test]
    fn optimize_vram_hidden_images_bound_the_textures_they_create() {
        let _lock = test_util::settings_lock();
        let _settings = VramSettings::software();
        let _rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        let path = detailed_png(dir.path(), "a.png", 640, 480);
        settings::set_bool("OptimizeVRAM", true);
        // the detailed view's hidden thumbnail loads the game's image
        // first, then its visible md_image of the same size: one load
        let mut hidden = ImageComponent::new();
        hidden.set_visible(false);
        hidden.set_max_size(100.0, 100.0);
        hidden.set_image(&path, false);
        let tex = hidden.get_texture().unwrap();
        assert_eq!(tex.reduction(), 2);
        assert!(tex.bind());
        let data = tex.texture_data().unwrap();
        let uploaded = data.texture().unwrap();
        let shown = sized(&path, Vec2::new(100.0, 100.0), false);
        assert!(Rc::ptr_eq(&shown.get_texture().unwrap(), &tex));
        // still the same uploaded texture: not reloaded
        assert!(Rc::ptr_eq(&data.texture().unwrap(), &uploaded));
        assert_eq!(tex.reduction(), 2);
    }

    /// A 4x2 GIF of two frames (red, then blue on the right half), 50 and
    /// 100 ms.
    fn two_frame_gif(dir: &std::path::Path, name: &str) -> String {
        use crate::core::resources::animated_image::tests::gif_bytes;
        let bytes = gif_bytes(
            4,
            2,
            &[
                ((0, 0, 4, 2), [255, 0, 0, 255], 5, gif::DisposalMethod::Keep),
                (
                    (2, 0, 2, 2),
                    [0, 0, 255, 255],
                    10,
                    gif::DisposalMethod::Keep,
                ),
            ],
        );
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn version(img: &ImageComponent) -> u32 {
        img.get_texture()
            .and_then(|t| t.texture_data())
            .and_then(|d| d.texture())
            .map_or(0, |t| t.version())
    }

    #[test]
    fn batocera_gifs_animate_while_drawn() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        let gif = two_frame_gif(dir.path(), "a.gif");
        let mut img = ImageComponent::new();
        img.enable_batocera();
        img.set_resize(40.0, 20.0);
        img.set_image(&gif, false);
        assert!(matches!(img.playlist(), Some(Playlist::Animated(..))));
        assert_eq!(img.get_texture_size(), Vec2i::new(4, 2));
        assert_eq!(img.get_size(), Vec2::new(40.0, 20.0));
        let texture = img.get_texture().unwrap();
        // not drawn: nothing advances
        img.update(1000);
        img.render(&Transform::IDENTITY);
        let v0 = version(&img);
        img.update(49);
        assert_eq!(version(&img), v0);
        img.render(&Transform::IDENTITY);
        img.update(1);
        // the frame changed in place
        assert_ne!(version(&img), v0);
        assert!(Rc::ptr_eq(&img.get_texture().unwrap(), &texture));
        // hidden, the texture's pixels are released; drawn again, the same
        // frame is drawn
        let expected = rasterize(&rec, &mut img, &Transform::IDENTITY);
        img.on_hide();
        assert!(!texture.has_pixels());
        img.on_show();
        assert_eq!(rasterize(&rec, &mut img, &Transform::IDENTITY), expected);
        assert!(texture.has_pixels());
        // setting the same file keeps the animation
        img.set_image(&gif, false);
        assert!(Rc::ptr_eq(&img.get_texture().unwrap(), &texture));
        // another path ends it (Batocera bug fixed)
        img.set_image(&detailed_png(dir.path(), "b.png", 8, 8), false);
        assert!(img.playlist().is_none());
    }

    #[test]
    fn retropie_images_show_the_first_frame() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        let gif = two_frame_gif(dir.path(), "a.gif");
        let theme = test_util::theme(&format!(
            r#"<view name="detailed"><image name="logo"><path>{gif}</path></image></view>"#
        ));
        let mut img = ImageComponent::new();
        img.apply_theme(&theme, "detailed", "logo", theme_flags::ALL);
        assert!(!img.has_batocera_properties());
        assert!(img.playlist().is_none());
        assert_eq!(img.get_texture_size(), Vec2i::new(4, 2));

        let theme = test_util::theme_batocera(&format!(
            r#"<view name="detailed"><image name="logo"><path>{gif}</path></image></view>"#
        ));
        let mut img = ImageComponent::new();
        img.apply_theme(&theme, "detailed", "logo", theme_flags::ALL);
        assert!(matches!(img.playlist(), Some(Playlist::Animated(..))));
        // no fade for animations (Batocera's setAllowFading(false))
        assert_eq!(img.get_property("autoFade"), Some(PropValue::Bool(false)));
    }

    #[test]
    fn m3u_playlists_cycle_their_images() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        detailed_png(dir.path(), "a.png", 8, 8);
        detailed_png(dir.path(), "b.png", 16, 8);
        let m3u = dir.path().join("l.m3u");
        std::fs::write(&m3u, "#EXT-X-TARGETDURATION:200\na.png\nb.png\n").unwrap();
        let mut img = ImageComponent::new();
        img.enable_batocera();
        img.set_image(&m3u.to_string_lossy(), false);
        assert!(matches!(img.playlist(), Some(Playlist::M3u(..))));
        assert_eq!(img.get_texture_size(), Vec2i::new(8, 8));
        let first = img.get_texture().unwrap();
        img.render(&Transform::IDENTITY);
        img.update(200);
        assert_eq!(img.get_texture_size(), Vec2i::new(16, 8));
        img.render(&Transform::IDENTITY);
        img.update(200);
        // the first image's texture comes from the playlist's cache
        assert!(Rc::ptr_eq(&img.get_texture().unwrap(), &first));
    }

    #[test]
    fn unshared_images_get_textures_of_their_own() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        let png = detailed_png(dir.path(), "a.png", 8, 8);
        let theme = test_util::theme_batocera(&format!(
            r#"<view name="detailed">
                 <image name="shared"><path>{png}</path></image>
                 <image name="own"><path>{png}</path><shared>false</shared></image>
               </view>"#
        ));
        let themed = |name: &str| {
            let mut img = ImageComponent::new();
            img.apply_theme(&theme, "detailed", name, theme_flags::ALL);
            img.get_texture().unwrap()
        };
        let mut plain = ImageComponent::new();
        plain.set_image(&png, false);
        let plain = plain.get_texture().unwrap();
        assert!(Rc::ptr_eq(&themed("shared"), &plain));
        let own = themed("own");
        assert!(!Rc::ptr_eq(&own, &plain));
        // shared by the images of the same element
        assert!(Rc::ptr_eq(&themed("own"), &own));
    }

    #[test]
    fn batocera_loading_rescales_bitmaps_as_batocera() {
        let _lock = test_util::settings_lock();
        let _settings = VramSettings::software();
        let rec = Recorder::install(W, H);
        let dir = tempfile::tempdir().unwrap();
        settings::set_bool("AsyncImages", false);
        settings::set_bool("OptimizeVRAM", true);
        renderer::set_batocera_rendering(true);

        // larger than its maximum size: rescaled to it when it loads, on
        // every renderer; laid out from the image's own size
        settings::set_string("Renderer", "gl");
        let path = detailed_png(dir.path(), "a.png", 640, 480);
        let mut img = sized(&path, Vec2::new(100.0, 100.0), false);
        rasterize(&rec, &mut img, &Transform::IDENTITY);
        let tex = img.get_texture().unwrap();
        assert_eq!(tex.get_size(), Vec2i::new(100, 75));
        assert_eq!(tex.get_source_image_size(), Vec2::new(640.0, 480.0));
        assert_eq!(tex.reduction(), 0);
        assert_eq!(img.get_size(), Vec2::new(100.0, 75.0));
        let data = tex.texture_data().unwrap();
        assert_eq!(data.get_vram_usage(), 100 * 75 * 4);
        // the texels are FreeImage's box rescale of the image's
        let (whole, w, h) = image_io::load_from_memory_rgba32(&std::fs::read(&path).unwrap());
        let expected = image_io::rescale_box(&whole, w, h, 100, 75);
        let texture = data.texture().unwrap();
        let crate::core::renderer::Pixels::Rgba(texels) = &*texture.pixels() else {
            panic!("an RGBA texture");
        };
        let texels: Vec<u8> = texels
            .iter()
            .flat_map(|&t| [(t >> 16) as u8, (t >> 8) as u8, t as u8, (t >> 24) as u8])
            .collect();
        assert_eq!(texels, expected);

        // a larger requester of the same file: rescaled again for it
        let mut large = sized(&path, Vec2::new(300.0, 300.0), false);
        rasterize(&rec, &mut large, &Transform::IDENTITY);
        assert_eq!(
            large.get_texture().unwrap().get_size(),
            Vec2i::new(300, 225)
        );
        // a smaller one afterwards leaves it
        let mut small = sized(&path, Vec2::new(50.0, 50.0), false);
        rasterize(&rec, &mut small, &Transform::IDENTITY);
        assert_eq!(
            small.get_texture().unwrap().get_size(),
            Vec2i::new(300, 225)
        );

        // a minSize image covers its box
        let cover_path = detailed_png(dir.path(), "cover.png", 640, 480);
        let mut cover = ImageComponent::new();
        cover.set_min_size(200.0, 200.0);
        cover.set_image(&cover_path, false);
        rasterize(&rec, &mut cover, &Transform::IDENTITY);
        assert_eq!(
            cover.get_texture().unwrap().get_size(),
            Vec2i::new(266, 200)
        );

        // without OptimizeVRAM, only images larger than the screen are
        // rescaled (fitted into it)
        settings::set_bool("OptimizeVRAM", false);
        let kept = detailed_png(dir.path(), "kept.png", 640, 480);
        let img = sized(&kept, Vec2::new(100.0, 100.0), false);
        assert_eq!(img.get_texture().unwrap().get_size(), Vec2i::new(640, 480));
        let huge = detailed_png(dir.path(), "huge.png", 2560, 1000);
        let mut natural = ImageComponent::new();
        natural.set_image(&huge, false);
        assert_eq!(
            natural.get_texture().unwrap().get_size(),
            Vec2i::new(1280, 500)
        );
        assert_eq!(natural.get_size(), Vec2::new(2560.0, 1000.0));

        // ES's rendering (RetroPie themes): whole images
        renderer::set_batocera_rendering(false);
        let es = detailed_png(dir.path(), "es.png", 2560, 1000);
        let mut natural = ImageComponent::new();
        natural.set_image(&es, false);
        assert_eq!(
            natural.get_texture().unwrap().get_size(),
            Vec2i::new(2560, 1000)
        );
        // a Batocera installation: Batocera's with every theme
        crate::core::installation::set_batocera_for_test(true);
        let inst = detailed_png(dir.path(), "inst.png", 2560, 1000);
        let mut natural = ImageComponent::new();
        natural.set_image(&inst, false);
        crate::core::installation::set_batocera_for_test(false);
        assert_eq!(
            natural.get_texture().unwrap().get_size(),
            Vec2i::new(1280, 500)
        );
    }

    /// Carbon's `Icons` tiles: the grayscale `<shader>`'s `enabled` and
    /// `colorize` are bound per game (`shader.*`), so only the tiles of
    /// games tagged NOT WORKING, BUGGY or SLOW are gray.
    #[test]
    fn shader_properties_are_bound_per_item() {
        use crate::core::theme_data::{BindingSource, BoundValue};
        struct Tags(&'static str);
        impl BindingSource for Tags {
            fn get(&self, ns: &str, path: &str) -> Option<BoundValue> {
                (ns == "game" && path == "tags").then(|| BoundValue::Str(self.0.to_owned()))
            }
        }

        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(W, H);
        crate::core::components::register_theme_extras();
        let theme = test_util::theme_batocera(
            r#"<view name="detailed">
                 <image name="tile" extra="true">
                   <shader name="shaderOfGame">
                     <enabled>inlist({game:tags}, 'NOT WORKING') || inlist({game:tags}, 'BUGGY')</enabled>
                     <path>:/shaders/grayscale.glsl</path>
                     <colorize>inlist({game:tags}, 'BUGGY') ? FFA040FF : FF4040FF</colorize>
                   </shader>
                 </image>
               </view>"#,
        );
        let extras = ThemeData::make_extras(&theme, "detailed");
        let tile = &extras[0];
        let get = |name: &str| {
            let c = tile.borrow();
            c.as_any()
                .downcast_ref::<ImageComponent>()
                .unwrap()
                .get_property(name)
        };
        // unbound, the shader is on (Batocera's default)
        assert_eq!(get("shader.enabled"), Some(PropValue::Bool(true)));

        theme_ext::update_bindings(tile, &Tags("ACTION"));
        assert_eq!(get("shader.enabled"), Some(PropValue::Bool(false)));

        theme_ext::update_bindings(tile, &Tags("BUGGY"));
        assert_eq!(get("shader.enabled"), Some(PropValue::Bool(true)));
        assert_eq!(get("shader.colorize"), Some(PropValue::Color(0xFFA040FF)));

        theme_ext::update_bindings(tile, &Tags("NOT WORKING"));
        assert_eq!(get("shader.colorize"), Some(PropValue::Color(0xFF4040FF)));

        theme_ext::update_bindings(tile, &Tags(""));
        assert_eq!(get("shader.enabled"), Some(PropValue::Bool(false)));
    }
}
