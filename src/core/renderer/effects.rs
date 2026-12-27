//! Effects of the `batocera` theme dialect on the renderer (Batocera's
//! shaders, re-implemented for a CPU without a GPU; see
//! `docs/porting/batocera-theme-rendering.md`).
//!
//! Batocera runs its effects as GLSL shaders on every draw or every frame.
//! Here each one is placed where it costs least on the DE10-Nano:
//!
//! * **per-image effects** (`saturation`, the `grayscale` / `negative` /
//!   `pixelate` shaders, `roundCorners`, the `shadow` shader) are baked once into a
//!   texture variant ([`bake_image`]), cached and counted in `MaxVRAM` by
//!   `TextureResource::baked`; a draw then costs a plain image draw;
//! * **text glow** is baked once into an alpha layer ([`glow_alpha`]);
//! * **screen effects** (`screenshader` elements: `grayscale`,
//!   `negative`, `scanlines`) are pointwise: they are folded into the copy
//!   of the dirty rectangle to the display ([`ScreenEffectRegion`],
//!   [`apply_row`]), so a static screen stays free and the shadow frame
//!   stays clean;
//! * **menu background blur** (`fadeShader` of the `menu` view) is computed
//!   once, on the frozen frame, at reduced resolution ([`blur_frame`],
//!   [`MenuBackgroundShader`]); the **menu frames' `menuShader`** once per
//!   frame position, on what is drawn under the frame
//!   ([`MenuShaderLayer`]);
//! * **video pictures** get their `saturation`, `roundCorners` and
//!   `grayscale` / `negative` / `pixelate` `<shader>` where the player
//!   converts them ([`PictureEffects`]);
//! * `crt`, region blurs and custom GLSL files are not rendered by the
//!   software renderer (Batocera's own GL 2.1 renderer drops them too);
//!   `pixelate` only on images and videos; [`ScreenEffect::from_shader`]
//!   returns `None` for them. One
//!   theme file is recognized by its name: carbon's `gaussianblur.glsl`,
//!   a menu blur ([`FrozenScreenEffect::Disc`]).
//!
//! Nothing here runs for a RetroPie theme: the renderer only looks at an
//! empty list of screen effects once per frame.

use super::{Rect, TextureRef};
use crate::core::math::{Vec2, Vec4};

// Shader files -------------------------------------------------------------

/// The bundled Batocera shader a path names (`:/shaders/<name>.glsl`), by
/// file name; `None` for any other file (a theme's own GLSL).
pub fn bundled_shader_name(path: &str) -> Option<&str> {
    let rest = path
        .strip_prefix(":/shaders/")
        .or_else(|| path.strip_prefix(":/shaders\\"))?;
    let name = rest.rsplit(['/', '\\']).next().unwrap_or(rest);
    Some(name.strip_suffix(".glsl").unwrap_or(name))
}

/// A shader uniform written as text (`setUniformEx`): a float.
pub fn uniform_float(params: &[(String, String)], name: &str) -> Option<f32> {
    params
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| crate::core::utils::pugixml::as_double(v.trim()) as f32)
}

/// A `vec4` shader uniform written as text, as a color: an HTML color or
/// hex value (`setUniformEx`'s color branch), `0` / `1` as all zeros / all
/// ones, else four numbers in `[0, 1]`.
pub fn uniform_color(params: &[(String, String)], name: &str) -> Option<u32> {
    let (_, value) = params.iter().find(|(n, _)| n == name)?;
    let value = value.trim();
    if value != "0" && value != "1" && !value.contains(' ') && !value.contains('.') {
        return Some(crate::core::theme_data::html_color::parse(value));
    }
    let v = crate::core::theme_data::storyboard::parse_rect_lenient(value);
    let c = |f: f32| (f.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    Some(c(v.x) << 24 | c(v.y) << 16 | c(v.z) << 8 | c(v.w))
}

// Screen effects -----------------------------------------------------------

/// A pointwise effect over a screen region (a `screenshader` element with
/// one of Batocera's bundled pointwise shaders).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScreenEffect {
    /// `grayscale.glsl`: luma, multiplied by `colorize` when it is not 0.
    Grayscale { colorize: u32 },
    /// `negative.glsl`: `1 - rgb`, then a saturation mix.
    Negative { saturation: f32 },
    /// `scanlines.glsl`: every other display row at half brightness, then a
    /// saturation mix.
    Scanlines { saturation: f32 },
}

impl ScreenEffect {
    /// The effect of a shader file on the software renderer; `None` for
    /// the shaders it does not render (`crt`, `pixelate`, `blur`, kawase,
    /// custom files: drawn without the effect).
    pub fn from_shader(path: &str, params: &[(String, String)]) -> Option<Self> {
        let saturation = || uniform_float(params, "saturation").unwrap_or(1.0);
        match bundled_shader_name(path)? {
            "grayscale" => Some(Self::Grayscale {
                colorize: uniform_color(params, "colorize").unwrap_or(0),
            }),
            "negative" => Some(Self::Negative {
                saturation: saturation(),
            }),
            "scanlines" => Some(Self::Scanlines {
                saturation: saturation(),
            }),
            _ => None,
        }
    }
}

/// A screen effect and the screen rectangle it applies to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenEffectRegion {
    pub rect: Rect,
    pub effect: ScreenEffect,
    /// The screen height, for the row parity of `scanlines` (GL counts rows
    /// from the bottom).
    pub screen_height: i32,
}

/// `dot(rgb, (0.34, 0.55, 0.11))` in 16-bit fixed point, rounded
/// (Batocera's saturation weights).
#[inline(always)]
fn sat_luma(r: i32, g: i32, b: i32) -> i32 {
    (22282 * r + 36045 * g + 7209 * b + 32768) >> 16
}

/// `mix(gray, rgb, saturation)`, clamped (saturation above 1 is kept:
/// over-saturation).
#[inline(always)]
fn saturate(rgb: [i32; 3], s256: i32) -> [i32; 3] {
    let gray = sat_luma(rgb[0], rgb[1], rgb[2]);
    rgb.map(|c| (gray + (((c - gray) * s256) >> 8)).clamp(0, 255))
}

#[inline(always)]
fn split(p: u32) -> [i32; 3] {
    [
        ((p >> 16) & 0xFF) as i32,
        ((p >> 8) & 0xFF) as i32,
        (p & 0xFF) as i32,
    ]
}

#[inline(always)]
fn join(a: u32, c: [i32; 3]) -> u32 {
    a | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32
}

/// `0.299, 0.587, 0.114` (grayscale.glsl) in 16-bit fixed point,
/// rounded like GL's conversion to 8 bits.
#[inline(always)]
fn luma(c: [i32; 3]) -> i32 {
    (19595 * c[0] + 38470 * c[1] + 7471 * c[2] + 32768) >> 16
}

impl ScreenEffectRegion {
    /// Applies the effect to `row`, the pixels `x0..` of screen row `y`
    /// (`0xAARRGGBB`, alpha kept). Only the part inside the region changes.
    #[inline]
    pub fn apply(&self, row: &mut [u32], x0: i32, y: i32) {
        let r = self.rect;
        if y < r.y || y >= r.y + r.h {
            return;
        }
        let start = (r.x - x0).max(0);
        let end = (r.x + r.w - x0).min(row.len() as i32);
        if start >= end {
            return;
        }
        let px = &mut row[start as usize..end as usize];
        match self.effect {
            ScreenEffect::Grayscale { colorize } => {
                let k = if colorize == 0 {
                    [256, 256, 256]
                } else {
                    let c = |s: u32| ((colorize >> s) & 0xFF) as i32 + 1;
                    [c(24), c(16), c(8)]
                };
                for p in px {
                    let g = luma(split(*p));
                    *p = join(
                        *p & 0xFF00_0000,
                        [(g * k[0]) >> 8, (g * k[1]) >> 8, (g * k[2]) >> 8],
                    );
                }
            }
            ScreenEffect::Negative { saturation } => {
                let s = (saturation * 256.0) as i32;
                for p in px {
                    let c = split(*p).map(|c| 255 - c);
                    let c = if s == 256 { c } else { saturate(c, s) };
                    *p = join(*p & 0xFF00_0000, c);
                }
            }
            ScreenEffect::Scanlines { saturation } => {
                // `mod(gl_FragCoord.y, 2.0) < 1.0`: rows counted from the
                // bottom of the screen
                let dark = (self.screen_height - 1 - y) & 1 == 0;
                let s = (saturation * 256.0) as i32;
                if !dark && s == 256 {
                    return;
                }
                for p in px {
                    let mut c = split(*p);
                    if dark {
                        c = c.map(|c| c / 2);
                    }
                    if s != 256 {
                        c = saturate(c, s);
                    }
                    *p = join(*p & 0xFF00_0000, c);
                }
            }
        }
    }
}

/// Applies every region to a row of pixels `x0..` of screen row `y`.
#[inline]
pub fn apply_row(effects: &[ScreenEffectRegion], row: &mut [u32], x0: i32, y: i32) {
    for e in effects {
        e.apply(row, x0, y);
    }
}

/// The union of the regions' rectangles.
pub fn regions_bounds(effects: &[ScreenEffectRegion]) -> Rect {
    effects
        .iter()
        .fold(Rect::default(), |acc, e| acc.union(&e.rect))
}

// Per-image effects ---------------------------------------------------------

/// Batocera's image `<shader>` effects the software renderer bakes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ImageTint {
    #[default]
    None,
    /// `grayscale.glsl` (`colorize` 0 = none).
    Grayscale { colorize: u32 },
    /// `negative.glsl`.
    Negative { saturation: f32 },
}

/// `shadow.glsl`: a drop shadow inside the image's quad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageShadow {
    /// `blur` (default 3; unused by the shader beyond its taps).
    pub blur: f32,
    /// `shadowOffset` in display pixels (default 6).
    pub offset: f32,
}

/// The effects baked into a texture variant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageEffects {
    /// `saturation` (1 = none; above 1 over-saturates).
    pub saturation: f32,
    pub tint: ImageTint,
    /// `roundCorners` radius in display pixels (0 = none).
    pub corner_radius: f32,
    /// How far the rounded rectangle goes beyond the image on the left,
    /// top, right and bottom, in display pixels (a negative
    /// `roundCorners`: the corners of the box the image is fitted in).
    pub corner_outset: Vec4,
    pub shadow: Option<ImageShadow>,
    /// `pixelate.glsl`'s `pixelSize` in display pixels (0 = none).
    pub pixelate: f32,
}

impl Default for ImageEffects {
    fn default() -> Self {
        Self {
            saturation: 1.0,
            tint: ImageTint::None,
            corner_radius: 0.0,
            corner_outset: Vec4::ZERO,
            shadow: None,
            pixelate: 0.0,
        }
    }
}

/// See [`ImageEffects::key`].
pub type EffectsKey = [u32; 12];

impl ImageEffects {
    /// No effect: the image is drawn from its own texture.
    pub fn is_identity(&self) -> bool {
        self.saturation == 1.0
            && self.tint == ImageTint::None
            && self.corner_radius <= 0.0
            && self.shadow.is_none()
            && self.pixelate <= 0.0
    }

    /// Whether the result depends on the display size (radii and offsets
    /// are in display pixels).
    pub fn depends_on_size(&self) -> bool {
        self.corner_radius > 0.0 || self.shadow.is_some() || self.pixelate > 0.0
    }

    /// The image `<shader>` effects of a bundled shader (`None` for the
    /// shaders the software renderer does not bake).
    pub fn with_shader(mut self, path: &str, params: &[(String, String)]) -> Option<Self> {
        match bundled_shader_name(path)? {
            "grayscale" => {
                self.tint = ImageTint::Grayscale {
                    colorize: uniform_color(params, "colorize").unwrap_or(0),
                }
            }
            "negative" => {
                self.tint = ImageTint::Negative {
                    saturation: uniform_float(params, "saturation").unwrap_or(1.0),
                }
            }
            "shadow" => {
                let or = |v: Option<f32>, d: f32| v.filter(|v| *v != 0.0).unwrap_or(d);
                self.shadow = Some(ImageShadow {
                    blur: or(uniform_float(params, "blur"), 3.0),
                    offset: or(uniform_float(params, "shadowOffset"), 6.0),
                });
            }
            // `pixelSize` 0 (unset): the shader draws the texture as is
            "pixelate" => {
                self.pixelate = uniform_float(params, "pixelSize").unwrap_or(0.0).max(0.0)
            }
            _ => return None,
        }
        Some(self)
    }

    /// A hashable key (floats by bits). `pixelate` shares the tint's slots:
    /// an image has one `<shader>`, so it never has both.
    #[must_use]
    pub fn key(&self, display: Vec2) -> EffectsKey {
        let (tint_kind, tint_value) = match self.tint {
            _ if self.pixelate > 0.0 => (3, self.pixelate.to_bits()),
            ImageTint::None => (0, 0),
            ImageTint::Grayscale { colorize } => (1, colorize),
            ImageTint::Negative { saturation } => (2, saturation.to_bits()),
        };
        let (shadow_blur, shadow_offset) = self
            .shadow
            .map_or((0, 0), |s| (s.blur.to_bits(), s.offset.to_bits()));
        let (dw, dh) = if self.depends_on_size() {
            (display.x.to_bits(), display.y.to_bits())
        } else {
            (0, 0)
        };
        [
            self.saturation.to_bits(),
            tint_kind,
            tint_value,
            self.corner_radius.to_bits(),
            shadow_blur,
            shadow_offset,
            dw,
            dh,
            self.corner_outset.x.to_bits(),
            self.corner_outset.y.to_bits(),
            self.corner_outset.z.to_bits(),
            self.corner_outset.w.to_bits(),
        ]
    }
}

/// An `0xAARRGGBB` image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgbImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

/// Box-reduces `src` by an integer `factor` (premultiplied, so transparent
/// texels don't bleed).
fn reduce(src: &[u32], w: usize, h: usize, factor: usize) -> ArgbImage {
    let (ow, oh) = ((w / factor).max(1), (h / factor).max(1));
    let mut out = Vec::with_capacity(ow * oh);
    for oy in 0..oh {
        for ox in 0..ow {
            let mut acc = [0u32; 4];
            let mut n = 0;
            for y in oy * factor..((oy + 1) * factor).min(h) {
                for x in ox * factor..((ox + 1) * factor).min(w) {
                    let c = src[y * w + x];
                    let a = c >> 24;
                    acc[0] += a;
                    acc[1] += ((c >> 16) & 0xFF) * a;
                    acc[2] += ((c >> 8) & 0xFF) * a;
                    acc[3] += (c & 0xFF) * a;
                    n += 1;
                }
            }
            let a = acc[0];
            out.push(if a == 0 {
                0
            } else {
                ((a / n) << 24) | ((acc[1] / a) << 16) | ((acc[2] / a) << 8) | (acc[3] / a)
            });
        }
    }
    ArgbImage {
        width: ow,
        height: oh,
        pixels: out,
    }
}

/// Bakes `effects` into a copy of `src` (`w` x `h`, rows bottom-up like
/// every texture), drawn at `display` pixels. The copy is reduced to about
/// the display size when the source is at least twice as large (the
/// effects already change the pixels; it keeps the cached variant small).
pub fn bake_image(src: &[u32], w: usize, h: usize, display: Vec2, fx: &ImageEffects) -> ArgbImage {
    let factor = if display.x >= 1.0 && display.y >= 1.0 {
        ((w as f32 / display.x).min(h as f32 / display.y).floor() as usize).max(1)
    } else {
        1
    };
    let mut img = if factor >= 2 {
        reduce(src, w, h, factor)
    } else {
        ArgbImage {
            width: w,
            height: h,
            pixels: src[..w * h].to_vec(),
        }
    };

    if fx.pixelate > 0.0 {
        let cell = pixel_cell(fx.pixelate, display);
        pixelate(&mut img.pixels, img.width, img.height, cell);
    }
    if fx.saturation != 1.0 {
        let s = (fx.saturation.max(0.0) * 256.0) as i32;
        for p in &mut img.pixels {
            *p = join(*p & 0xFF00_0000, saturate(split(*p), s));
        }
    }
    match fx.tint {
        ImageTint::None => {}
        ImageTint::Grayscale { .. } | ImageTint::Negative { .. } => {
            let region = ScreenEffectRegion {
                rect: Rect::new(0, 0, img.width as i32, 1),
                effect: match fx.tint {
                    ImageTint::Grayscale { colorize } => ScreenEffect::Grayscale { colorize },
                    ImageTint::Negative { saturation } => ScreenEffect::Negative { saturation },
                    ImageTint::None => unreachable!(),
                },
                screen_height: 1,
            };
            for row in img.pixels.chunks_exact_mut(img.width) {
                region.apply(row, 0, 0);
            }
            if let ImageTint::Grayscale { colorize } = fx.tint {
                // the shader multiplies the alpha by colorize's too
                if colorize != 0 {
                    let a = (colorize & 0xFF) + 1;
                    for p in &mut img.pixels {
                        *p = ((((*p >> 24) * a) >> 8) << 24) | (*p & 0x00FF_FFFF);
                    }
                }
            }
        }
    }
    if let Some(shadow) = fx.shadow {
        img = bake_shadow(&img, display, shadow);
    }
    if fx.corner_radius > 0.0 {
        round_corners(&mut img, display, fx.corner_radius, fx.corner_outset);
    }
    img
}

/// `pixelate.glsl`'s cell (`pixelSize / outputSize`) in texture
/// coordinates, for a quad drawn at `display` pixels (the texture's own
/// size counts as the display size when it is unknown: zero).
fn pixel_cell(pixel_size: f32, display: Vec2) -> Vec2 {
    let d = |v: f32| if v > 0.0 { pixel_size / v } else { 0.0 };
    Vec2::new(d(display.x), d(display.y))
}

/// The texel `pixelate.glsl` samples for texel `i` of `n`: the first one of
/// its cell (`floor(p / cell) * cell`, sampled at the nearest texel).
#[inline]
fn pixel_source(i: usize, n: usize, cell: f32) -> usize {
    if cell <= 0.0 {
        return i;
    }
    let p = (i as f32 + 0.5) / n as f32;
    let snapped = (p / cell).floor() * cell;
    ((snapped * n as f32) as usize).min(i)
}

/// `pixelate.glsl` over `w` x `h` pixels (any 4-byte pixel format), in
/// place: each texel takes the color the shader samples for it, the texel
/// at the start of its cell (`cell` in texture coordinates; 0 = full
/// resolution on that axis). The rows sampled are pixelated once, then
/// every row is copied whole from its sampled row, bottom row first (a
/// texel only ever takes the color of an earlier one, so going backwards
/// reads colors not overwritten yet). No allocation.
pub fn pixelate<P: Copy>(pixels: &mut [P], w: usize, h: usize, cell: Vec2) {
    if w == 0 || h == 0 || (cell.x <= 0.0 && cell.y <= 0.0) {
        return;
    }
    if cell.x > 0.0 {
        let mut last = usize::MAX;
        for y in 0..h {
            let src = pixel_source(y, h, cell.y);
            if src == last {
                continue;
            }
            last = src;
            let row = &mut pixels[src * w..src * w + w];
            for x in (0..w).rev() {
                let sx = pixel_source(x, w, cell.x);
                if sx != x {
                    row[x] = row[sx];
                }
            }
        }
    }
    for y in (0..h).rev() {
        let src = pixel_source(y, h, cell.y);
        if src != y {
            let (head, tail) = pixels.split_at_mut(y * w);
            tail[..w].copy_from_slice(&head[src * w..src * w + w]);
        }
    }
}

/// `shadow.glsl` evaluated once per texel: the image shrunk by the offset
/// with its alpha, blurred, black, at half alpha, behind it.
fn bake_shadow(img: &ArgbImage, display: Vec2, shadow: ImageShadow) -> ArgbImage {
    let (w, h) = (img.width, img.height);
    let out_w = if display.x > 0.0 { display.x } else { w as f32 };
    let out_h = if display.y > 0.0 { display.y } else { h as f32 };
    let decal = Vec2::new(-shadow.offset / out_w, shadow.offset / out_h);
    let step = Vec2::new(1.0 / w as f32, 1.0 / h as f32);
    let sample = |t: Vec2| -> u32 {
        if !(0.0..=1.0).contains(&t.x) || !(0.0..=1.0).contains(&t.y) {
            return 0;
        }
        let x = ((t.x * w as f32) as usize).min(w - 1);
        let y = ((t.y * h as f32) as usize).min(h - 1);
        img.pixels[y * w + x]
    };
    const SAMPLES: usize = 3;
    let dirs: [Vec2; SAMPLES] = std::array::from_fn(|i| {
        let a = i as f32 * std::f32::consts::PI * 2.0 / SAMPLES as f32;
        Vec2::new(a.cos(), a.sin())
    });
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let v_tex = Vec2::new((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
            let mut padtex = Vec2::new(
                v_tex.x / (1.0 + decal.x),
                v_tex.y * (1.0 + decal.y) - decal.y,
            );
            if decal.y < 0.0 {
                padtex.y = v_tex.y * (1.0 - decal.y);
            }
            let source = sample(padtex + decal) >> 24;
            let mut blur_a = source * SAMPLES as u32;
            let mut total = SAMPLES as u32;
            for dir in &dirs {
                for b in 1..SAMPLES {
                    let s = sample(
                        padtex
                            + Vec2::new(dir.x * b as f32 * step.x, dir.y * b as f32 * step.y)
                            + decal,
                    ) >> 24;
                    blur_a += s;
                    total += 1;
                }
            }
            let shadow_a = blur_a / total / 2;
            let tex = sample(padtex);
            let a = ((tex >> 24) + shadow_a).min(255);
            // (texColor + blurColor): the shadow adds alpha, no color
            out.push(a << 24 | (tex & 0x00FF_FFFF));
        }
    }
    ArgbImage {
        width: w,
        height: h,
        pixels: out,
    }
}

/// Multiplies the alpha of the corner areas by the coverage of a rounded
/// rectangle of radius `radius` display pixels (elliptical in texels when
/// the image is stretched), antialiased over about one pixel. The rectangle
/// goes `outset` display pixels beyond the image.
fn round_corners(img: &mut ArgbImage, display: Vec2, radius: f32, outset: Vec4) {
    let (w, h) = (img.width, img.height);
    let size = Vec2::new(w as f32, h as f32);
    let scale = |size: f32, display: f32| if display > 0.0 { size / display } else { 1.0 };
    let scale = Vec2::new(scale(size.x, display.x), scale(size.y, display.y));
    let outset = outset * Vec4::new(scale.x, scale.y, scale.x, scale.y);
    outer_corners((w, h), scale * radius, outset, |x, y, c| {
        let p = &mut img.pixels[y * w + x];
        let a = ((*p >> 24) * c) >> 8;
        *p = a << 24 | (*p & 0x00FF_FFFF);
    });
}

/// Calls `visit` with the position and the coverage (0 to 255, over 256) of
/// each pixel of a `w` x `h` picture cut by the corners (of `radius`) of a
/// rectangle going `outset` pixels beyond it on the left, top, right and
/// bottom.
fn outer_corners(
    (w, h): (usize, usize),
    radius: Vec2,
    outset: Vec4,
    mut visit: impl FnMut(usize, usize, u32),
) {
    let size = Vec2::new(w as f32, h as f32);
    let rx = radius.x.min((size.x + outset.x + outset.z) / 2.0);
    let ry = radius.y.min((size.y + outset.y + outset.w) / 2.0);
    if rx <= 0.0 || ry <= 0.0 {
        return;
    }
    let soft = rx.min(ry).max(1.0);
    for (right, bottom) in [(false, false), (true, false), (false, true), (true, true)] {
        let left = if right { outset.z } else { outset.x };
        let top = if bottom { outset.w } else { outset.y };
        // (nothing when the corner is beyond the picture)
        let reach = |radius: f32, size: usize| (radius.ceil().max(0.0) as usize).min(size);
        for y in 0..reach(ry - top, h) {
            let dy = (ry - (y as f32 + 0.5 + top)) / ry;
            for x in 0..reach(rx - left, w) {
                let dx = (rx - (x as f32 + 0.5 + left)) / rx;
                if dx <= 0.0 || dy <= 0.0 {
                    continue;
                }
                let dist = (dx * dx + dy * dy).sqrt();
                let cover = (((1.0 - dist) * soft + 0.5).clamp(0.0, 1.0) * 256.0) as u32;
                if cover < 256 {
                    let x = if right { w - 1 - x } else { x };
                    let y = if bottom { h - 1 - y } else { y };
                    visit(x, y, cover);
                }
            }
        }
    }
}

// Video pictures ---------------------------------------------------------

/// A video's `saturation`, `roundCorners` and `<shader>` (`batocera` themes), applied
/// to each picture where the player converts it: Batocera runs them in its
/// fragment shader on every draw. No allocation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PictureEffects {
    /// `saturation` (1: unchanged; above 1 over-saturates).
    pub saturation: f32,
    /// The corner radius over the drawn width and height (0: square).
    pub corner: Vec2,
    /// How far the rounded rectangle goes beyond the picture on the left,
    /// top, right and bottom, over the drawn width and height (a negative
    /// `roundCorners`).
    pub corner_outset: Vec4,
    /// The `grayscale` / `negative` `<shader>` of the video (as baked into
    /// images).
    pub tint: ImageTint,
    /// The fraction of the picture cut on each side, horizontally and
    /// vertically (`minSize`): the corners are rounded on the part shown.
    pub crop: Vec2,
    /// `pixelate.glsl`'s cell over the drawn width and height (`pixelSize
    /// / outputSize`; zero: none).
    pub pixelate: Vec2,
}

impl PictureEffects {
    /// Applies the effects to a `w` x `h` RGBA picture: the `pixelate`
    /// cells, the saturation mix of every pixel, the `<shader>` tint, then the alpha of the four
    /// corners multiplied by the coverage of the rounded rectangle (as
    /// [`bake_image`]).
    pub fn apply(&self, rgba: &mut [u8], w: usize, h: usize) {
        let pixels = &mut rgba[..w * h * 4];
        if self.pixelate != Vec2::ZERO {
            // the cell is a fraction of the part shown (the drawn quad's
            // texture coordinates span it)
            let shown = Vec2::new(1.0 - 2.0 * self.crop.x, 1.0 - 2.0 * self.crop.y);
            let cell = Vec2::new(self.pixelate.x * shown.x, self.pixelate.y * shown.y);
            pixelate(pixels.as_chunks_mut::<4>().0, w, h, cell);
        }
        if self.saturation != 1.0 {
            let s = (self.saturation.max(0.0) * 256.0) as i32;
            for p in pixels.as_chunks_mut::<4>().0 {
                let c = saturate([i32::from(p[0]), i32::from(p[1]), i32::from(p[2])], s);
                p[0] = c[0] as u8;
                p[1] = c[1] as u8;
                p[2] = c[2] as u8;
            }
        }
        let tint = match self.tint {
            ImageTint::None => None,
            ImageTint::Grayscale { colorize } => Some(ScreenEffect::Grayscale { colorize }),
            ImageTint::Negative { saturation } => Some(ScreenEffect::Negative { saturation }),
        };
        if let Some(effect) = tint {
            // through the screen effect's code, a few pixels at a time
            // (`0xAARRGGBB`), without allocating
            let region = ScreenEffectRegion {
                rect: Rect::new(0, 0, 64, 1),
                effect,
                screen_height: 1,
            };
            let mut buf = [0u32; 64];
            for chunk in pixels.chunks_mut(64 * 4) {
                let n = chunk.len() / 4;
                for (d, p) in buf.iter_mut().zip(chunk.as_chunks::<4>().0) {
                    *d = u32::from(p[3]) << 24
                        | u32::from(p[0]) << 16
                        | u32::from(p[1]) << 8
                        | u32::from(p[2]);
                }
                region.apply(&mut buf[..n], 0, 0);
                for (s, p) in buf.iter().zip(chunk.as_chunks_mut::<4>().0) {
                    p[0] = (s >> 16) as u8;
                    p[1] = (s >> 8) as u8;
                    p[2] = *s as u8;
                }
            }
            if let ImageTint::Grayscale { colorize } = self.tint {
                // the shader multiplies the alpha by colorize's too
                if colorize != 0 {
                    let a = (colorize & 0xFF) + 1;
                    for p in pixels.as_chunks_mut::<4>().0 {
                        p[3] = ((u32::from(p[3]) * a) >> 8) as u8;
                    }
                }
            }
        }
        self.corners(w, h, |i, c| {
            let a = &mut pixels[i * 4 + 3];
            *a = u8::try_from((u32::from(*a) * c) >> 8).unwrap_or(u8::MAX);
        });
    }

    /// Whether the effects only change the pixels' alpha (the rounded
    /// corners): they then apply to the renderer's own texels as well
    /// ([`apply_alpha`](Self::apply_alpha)).
    #[must_use]
    #[allow(clippy::float_cmp, reason = "the exact value `apply` leaves alone")]
    pub fn alpha_only(&self) -> bool {
        self.saturation == 1.0 && self.tint == ImageTint::None && self.pixelate == Vec2::ZERO
    }

    /// [`apply`](Self::apply) of effects that only change the alpha
    /// ([`alpha_only`](Self::alpha_only)) to a `w` x `h` picture of the
    /// renderer's native-endian `0xAARRGGBB` texels (FFmpeg's `RGB32`):
    /// the same alpha in each texel's alpha byte, the colors untouched.
    pub fn apply_alpha(&self, texels: &mut [u8], w: usize, h: usize) {
        debug_assert!(self.alpha_only());
        let pixels = &mut texels[..w * h * 4];
        // (the alpha byte of a native-endian `0xAARRGGBB` word)
        let alpha = if cfg!(target_endian = "little") { 3 } else { 0 };
        self.corners(w, h, |i, c| {
            let a = &mut pixels[i * 4 + alpha];
            *a = u8::try_from((u32::from(*a) * c) >> 8).unwrap_or(u8::MAX);
        });
    }

    /// Whether only the `saturation` and the `roundCorners` are applied:
    /// what MiSTer's FPGA compositor can show (the saturation in its
    /// colour matrix, the corners through the alpha of the video key).
    #[must_use]
    pub fn saturation_and_corners_only(&self) -> bool {
        self.tint == ImageTint::None && self.pixelate == Vec2::ZERO
    }

    /// The alpha [`apply`](Self::apply) leaves in a `w` x `h` picture of
    /// opaque pixels: 255, the coverage of the rounded corners in the four
    /// corners of the part shown. `None` without rounded corners.
    #[must_use]
    pub fn corner_mask(&self, w: usize, h: usize) -> Option<Vec<u8>> {
        let mut mask = Vec::new();
        self.corners(w, h, |i, c| {
            if mask.is_empty() {
                mask = vec![u8::MAX; w * h];
            }
            mask[i] = u8::try_from((u32::from(mask[i]) * c) >> 8).unwrap_or(u8::MAX);
        });
        (!mask.is_empty()).then_some(mask)
    }

    /// Calls `f` with the index and the coverage (0 to 255, over 256) of
    /// each pixel of a `w` x `h` picture the rounded corners of the part
    /// shown cut into.
    fn corners(&self, w: usize, h: usize, mut visit: impl FnMut(usize, u32)) {
        // the part shown
        let x0 = ((self.crop.x * w as f32).round() as usize).min(w / 2);
        let y0 = ((self.crop.y * h as f32).round() as usize).min(h / 2);
        let (sw, sh) = (w - 2 * x0, h - 2 * y0);
        if self.corner_outset != Vec4::ZERO {
            let size = Vec2::new(sw as f32, sh as f32);
            let outset = self.corner_outset * Vec4::new(size.x, size.y, size.x, size.y);
            outer_corners((sw, sh), self.corner * size, outset, |x, y, c| {
                visit((y0 + y) * w + x0 + x, c);
            });
            return;
        }
        let rx = (self.corner.x * sw as f32).min(sw as f32 / 2.0);
        let ry = (self.corner.y * sh as f32).min(sh as f32 / 2.0);
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let soft = rx.min(ry).max(1.0);
        for y in 0..(ry.ceil() as usize).min(sh) {
            for x in 0..(rx.ceil() as usize).min(sw) {
                let dx = (rx - (x as f32 + 0.5)) / rx;
                let dy = (ry - (y as f32 + 0.5)) / ry;
                if dx <= 0.0 || dy <= 0.0 {
                    continue;
                }
                let dist = (dx * dx + dy * dy).sqrt();
                let cover = (((1.0 - dist) * soft + 0.5).clamp(0.0, 1.0) * 256.0) as u32;
                if cover >= 256 {
                    continue;
                }
                for (px, py) in [
                    (x0 + x, y0 + y),
                    (w - 1 - x0 - x, y0 + y),
                    (x0 + x, h - 1 - y0 - y),
                    (w - 1 - x0 - x, h - 1 - y0 - y),
                ] {
                    visit(py * w + px, cover);
                }
            }
        }
    }
}

/// Makes a renderer texture of a baked image (linear, like ES's textures).
pub fn texture_of(img: ArgbImage) -> TextureRef {
    super::Texture::from_argb(img.width as u32, img.height as u32, img.pixels, true, false)
}

// Text glow -------------------------------------------------------------------

/// The largest glow ring kept, in pixels. Batocera bounds `glowSize` by
/// nothing: `Font::renderTextCacheEx` draws the text again at each of the
/// ring's `8 x glowSize + 1` points, every frame
/// (`target/ref/batocera-43/es-core/src/resources/Font.cpp:462-505`), and
/// its own uses are 1 and 2 (`Window.cpp`'s calibration text, `Splash.cpp`,
/// `GridTileComponent.cpp`); the themes found use at most 4. Baked here
/// once, a ring costs `w x h x 8 x size` for a layer of
/// `(text w + 4 x size) x (text h + 4 x size)` bytes: 900, from a theme's
/// `<helpsystem>`, is about 1e11 steps and a 13 MB layer per help label,
/// baked on the UI thread (the frontend hangs at start). 64, 16 times what
/// themes use, bounds a 100 x 30 label to about 5e7 steps and 0.1 MB.
pub const MAX_GLOW_SIZE: i32 = 64;

/// A theme's `glowSize`, as Batocera reads it (`(int)elem->get<float>`),
/// at most [`MAX_GLOW_SIZE`] (logged when the theme asks for more).
pub fn theme_glow_size(value: f32) -> i32 {
    let size = value as i32;
    if size > MAX_GLOW_SIZE {
        log::warn!("Theme: glowSize {size} reduced to {MAX_GLOW_SIZE}");
        return MAX_GLOW_SIZE;
    }
    size
}

/// The glow alpha layer of text whose coverage is `coverage` (`w` x `h`,
/// one byte per pixel, text drawn once at `(size, size)`): Batocera draws
/// the text again in the glow color at each point of the square ring of
/// radius `size` (8 x size copies; 4 copies at doubled alpha for a size of
/// 1 without offset) with "over" blending. With one color, the copies
/// composite to one layer of alpha `1 - prod(1 - a * c)`, baked here once.
pub fn glow_alpha(
    coverage: &[u8],
    w: usize,
    h: usize,
    size: i32,
    alpha: u8,
    cross: bool,
) -> Vec<u8> {
    let mut offsets: Vec<(i32, i32)> = Vec::new();
    if cross {
        offsets.extend([(1, 0), (0, 1), (-1, 0), (0, -1)]);
    } else {
        let (mut x, mut y) = (-size, -size);
        offsets.push((x, y));
        for _ in 0..2 * size {
            x += 1;
            offsets.push((x, y));
        }
        for _ in 0..2 * size {
            y += 1;
            offsets.push((x, y));
        }
        for _ in 0..2 * size {
            x -= 1;
            offsets.push((x, y));
        }
        for _ in 0..2 * size {
            y -= 1;
            offsets.push((x, y));
        }
        // the last step comes back to the start: Batocera draws it twice
    }
    let a = u32::from(alpha);
    // The text is mostly empty: each pixel it covers keeps the transparency
    // it leaves, then is moved onto the layer's pixels one ring offset at a
    // time. A pixel of the layer gets the same compositing steps in the same
    // order (the ring's offsets) as when it gathers them (`reference` in
    // the tests), and a pixel at 0 stays there: the same layer, for the
    // work of the covered pixels only (about a seventh of a row's).
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let mut covered: Vec<(usize, u32)> = Vec::new();
    let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0, usize::MAX, 0);
    for (y, row) in coverage.chunks_exact(w).take(h).enumerate() {
        for (x, &c) in row.iter().enumerate() {
            let ca = (u32::from(c) * a + 127) / 255;
            // (a coverage too faint for the glow's alpha takes nothing)
            if ca != 0 {
                covered.push((y * w + x, 255 - ca));
                (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
            }
        }
    }
    // transparency left, 255 for none taken
    let mut out = vec![255u8; w * h];
    #[allow(
        clippy::cast_possible_truncation,
        reason = "255 * 255 + 127 over 255 is at most 255: it fits a byte"
    )]
    let mut take = |index: usize, keep: u32| {
        let left = &mut out[index];
        *left = ((u32::from(*left) * keep + 127) / 255) as u8;
    };
    let stride = isize::try_from(w).unwrap_or(isize::MAX);
    for &(ox, oy) in &offsets {
        let (ox, oy) = (ox as isize, oy as isize);
        // every covered pixel stays in the layer (the text is drawn inside
        // a margin of the ring's radius): no test on each
        let inside = !covered.is_empty()
            && x0.checked_add_signed(ox).is_some()
            && y0.checked_add_signed(oy).is_some()
            && x1.checked_add_signed(ox).is_some_and(|x| x < w)
            && y1.checked_add_signed(oy).is_some_and(|y| y < h);
        let delta = oy.wrapping_mul(stride).wrapping_add(ox);
        for &(index, keep) in &covered {
            if inside {
                take(index.wrapping_add_signed(delta), keep);
            } else if let (Some(x), Some(y)) = (
                (index % w).checked_add_signed(ox),
                (index / w).checked_add_signed(oy),
            ) && x < w
                && y < h
            {
                take(y * w + x, keep);
            }
        }
    }
    for left in &mut out {
        *left = 255 - *left;
    }
    out
}

/// Makes an alpha texture.
pub fn alpha_texture_of(w: usize, h: usize, alpha: Vec<u8>) -> TextureRef {
    super::Texture::from_alpha(w as u32, h as u32, alpha, true)
}

// Blur --------------------------------------------------------------------

/// The color channels of a reduced pixel in one `u64`: 21 bits each
/// (red at 42, green at 21, blue at 0), room for the sums of a box window
/// (`255 * 2049 < 2^21`), so one addition sums the three channels.
const LANE: u64 = (1 << 21) - 1;

#[inline(always)]
fn lanes(r: u32, g: u32, b: u32) -> u64 {
    u64::from(r) << 42 | u64::from(g) << 21 | u64::from(b)
}

/// One running-sum box blur pass of radius `r` along rows or columns, on
/// packed pixels ([`lanes`]) of `w` x `h` (edges repeated). Both walk the
/// memory in order: a column pass keeps one running sum per column and
/// moves down a row at a time.
fn box_pass(src: &[u64], dst: &mut [u64], w: usize, h: usize, r: usize, horizontal: bool) {
    if w == 0 || h == 0 {
        return;
    }
    let win = (2 * r + 1) as u64;
    // `a / win` as a multiplication: at most 1 over, exact on flat areas
    // (`255 * (win - 1) < 65536`)
    let inv = 65536u64.div_ceil(win);
    let div = |a: u64| {
        let lane = |shift: u32| (((a >> shift) & LANE) * inv) >> 16 << shift;
        lane(42) | lane(21) | lane(0)
    };
    if horizontal {
        let last = w - 1;
        for (row, out) in src.chunks_exact(w).zip(dst.chunks_exact_mut(w)) {
            let mut acc = 0u64;
            for i in 0..=2 * r {
                acc += row[i.saturating_sub(r).min(last)];
            }
            for (i, o) in out.iter_mut().enumerate() {
                *o = div(acc);
                // never below zero in a lane: the window holds the pixel
                // leaving it
                acc = acc + row[(i + r + 1).min(last)] - row[i.saturating_sub(r)];
            }
        }
    } else {
        let last = h - 1;
        let row = |y: usize| &src[y * w..(y + 1) * w];
        let mut acc = vec![0u64; w];
        for i in 0..=2 * r {
            for (a, &p) in acc.iter_mut().zip(row(i.saturating_sub(r).min(last))) {
                *a += p;
            }
        }
        for (i, out) in dst.chunks_exact_mut(w).enumerate() {
            let (add, sub) = (row((i + r + 1).min(last)), row(i.saturating_sub(r)));
            for (((o, a), &p), &q) in out.iter_mut().zip(acc.iter_mut()).zip(add).zip(sub) {
                *o = div(*a);
                *a = *a + p - q;
            }
        }
    }
}

/// Blurs a `0xFFRRGGBB` frame: reduced by `factor`, three box passes of
/// radius `radius / factor` in each direction (about a gaussian), then
/// upsampled bilinearly to the full size. Returns `w * h` pixels.
#[cfg(test)]
pub fn blur_frame(frame: &[u32], w: usize, h: usize, radius: f32, factor: usize) -> Vec<u32> {
    let all = Rect::new(0, 0, w as i32, h as i32);
    blur_area(frame, w, h, Vec2::new(radius, radius), factor, 1.0, all)
}

/// Linear interpolation of two `0x00RRGGBB` pixels, `t` in 1/256 (two
/// channels per multiplication).
#[inline(always)]
fn lerp_rgb(a: u32, b: u32, t: u32) -> u32 {
    let u = 256 - t;
    let rb = (((a & 0x00FF_00FF) * u + (b & 0x00FF_00FF) * t) >> 8) & 0x00FF_00FF;
    let g = (((a & 0x0000_FF00) * u + (b & 0x0000_FF00) * t) >> 8) & 0x0000_FF00;
    rb | g
}

/// [`blur_frame`] with a horizontal and a vertical radius, the colors
/// multiplied by `gain` (clamped), and only the pixels of `out` (inside
/// the `w` x `h` frame) returned: `out.w * out.h` pixels.
pub fn blur_area(
    frame: &[u32],
    w: usize,
    h: usize,
    radius: Vec2,
    factor: usize,
    gain: f32,
    out: Rect,
) -> Vec<u32> {
    let factor = factor.max(1);
    let (bw, bh) = ((w / factor).max(1), (h / factor).max(1));
    // downsample (box average, two channels per addition)
    let mut a = vec![0u64; bw * bh];
    for by in 0..bh {
        let rows = by * factor..((by + 1) * factor).min(h);
        for bx in 0..bw {
            let cols = bx * factor..((bx + 1) * factor).min(w);
            let (mut rb, mut g, mut n) = (0u32, 0u32, 0u32);
            for y in rows.clone() {
                for &p in &frame[y * w + cols.start..y * w + cols.end] {
                    rb += p & 0x00FF_00FF;
                    g += p & 0x0000_FF00;
                }
                n += cols.len() as u32;
            }
            let n = n.max(1);
            a[by * bw + bx] = lanes((rb >> 16) / n, (g >> 8) / n, (rb & 0xFFFF) / n);
        }
    }
    let r = |radius: f32| ((radius / factor as f32).round() as usize).max(1);
    let (rx, ry) = (r(radius.x), r(radius.y));
    let mut b = vec![0u64; bw * bh];
    for _ in 0..3 {
        box_pass(&a, &mut b, bw, bh, rx, true);
        box_pass(&b, &mut a, bw, bh, ry, false);
    }
    drop(b);
    // packed `0x00RRGGBB`, the gain applied
    let g256 = (gain * 256.0 + 0.5) as u32;
    let c = |p: u64, shift: u32| (((p >> shift & LANE) as u32 * g256) >> 8).min(255);
    let packed: Vec<u32> = a
        .iter()
        .map(|&p| c(p, 42) << 16 | c(p, 21) << 8 | c(p, 0))
        .collect();
    drop(a);
    // bilinear upsample (texel centers) of the pixels of `out`
    let at = |x: usize, n: usize| {
        let f = ((x as f32 + 0.5) / factor as f32 - 0.5).clamp(0.0, (n - 1) as f32);
        let i = f as usize;
        (i, (i + 1).min(n - 1), ((f - i as f32) * 256.0) as u32)
    };
    let (ox, oy) = (out.x.max(0) as usize, out.y.max(0) as usize);
    let (ow, oh) = (out.w.max(0) as usize, out.h.max(0) as usize);
    let columns: Vec<(usize, usize, u32)> = (ox..ox + ow).map(|x| at(x, bw)).collect();
    let mut row = vec![0u32; bw];
    let mut pixels = Vec::with_capacity(ow * oh);
    for y in oy..oy + oh {
        let (y0, y1, ty) = at(y, bh);
        let (top, bottom) = (&packed[y0 * bw..][..bw], &packed[y1 * bw..][..bw]);
        for ((r, &t), &b) in row.iter_mut().zip(top).zip(bottom) {
            *r = lerp_rgb(t, b, ty);
        }
        pixels.extend(
            columns
                .iter()
                .map(|&(x0, x1, tx)| 0xFF00_0000 | lerp_rgb(row[x0], row[x1], tx)),
        );
    }
    pixels
}

// Menu background --------------------------------------------------------

/// The processing of the frozen screen behind menus (`<fadeShader>` of the
/// `menu` view's `menubg`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FrozenScreenEffect {
    /// `blur.glsl` / `kawase_blur_*`: radius in pixels of a 720-line
    /// screen.
    Blur { radius: f32 },
    /// A theme's `gaussianblur.glsl` (Batocera's carbon): 16 directions x 4
    /// rings of taps out to `size` pixels of a screen-sized texture (the
    /// radius is `size / resolution` in texture coordinates, so a smaller
    /// area gets a proportionally smaller radius), summed with the center
    /// and divided by 49 instead of 65: the result is brightened by `gain`
    /// (`65 / 49`).
    Disc { size: f32, gain: f32 },
    /// A pointwise effect.
    Pointwise(ScreenEffect),
}

/// The standard deviation of carbon's `gaussianblur.glsl` disc over its
/// radius: the center and 16 taps on each ring at 1/4, 1/2, 3/4 and 1 of
/// the radius, equally weighted (`sqrt(8 * 1.875 / 65)`). Three box passes
/// of radius `r` have a deviation of about `r`.
const DISC_SIGMA: f32 = 0.4804;

/// The theme shader file of [`FrozenScreenEffect::Disc`], by file name
/// (carbon ships it next to its XML files).
const GAUSSIAN_BLUR_FILE: &str = "gaussianblur.glsl";

impl FrozenScreenEffect {
    /// The software rendering of a `fadeShader` or a `menuShader`; `None`
    /// when it is not rendered (drawn without it).
    pub fn from_shader(path: &str, params: &[(String, String)]) -> Option<Self> {
        if path.rsplit(['/', '\\']).next() == Some(GAUSSIAN_BLUR_FILE) {
            // a theme's own GLSL file, recognized by its name (carbon's
            // menu blur)
            return Some(Self::Disc {
                size: 32.0,
                gain: 65.0 / 49.0,
            });
        }
        let name = if path.ends_with(".glslp") {
            path.rsplit(['/', '\\'])
                .next()
                .and_then(|n| n.strip_suffix(".glslp"))?
        } else {
            bundled_shader_name(path)?
        };
        match name {
            // kawase: offsets 0, 1, 2, 2, 3 (5 passes) or up to 7 (9
            // passes) of 4 bilinear taps at full size
            "kawase_blur_5pass" => Some(Self::Blur { radius: 10.0 }),
            "kawase_blur_9pass" => Some(Self::Blur { radius: 24.0 }),
            "blur" => Some(Self::Blur {
                radius: 1.4
                    * uniform_float(params, "blur")
                        .filter(|b| *b > 0.0)
                        .unwrap_or(3.0),
            }),
            _ => ScreenEffect::from_shader(path, params).map(Self::Pointwise),
        }
    }

    /// Processes a captured frame (`w` x `h`, `0xFFRRGGBB`).
    pub fn process(&self, frame: &[u32], w: usize, h: usize) -> Vec<u32> {
        let all = Rect::new(0, 0, w as i32, h as i32);
        self.process_area(frame, all, (w, h), all)
    }

    /// Processes the pixels of `area` of a `screen`-sized frame (`frame`
    /// holds `area.w * area.h` pixels) and returns those of `out` (screen
    /// coordinates, inside `area`): the whole frame for a `fadeShader`, the
    /// area under a menu frame and its inside for a `menuShader`. The radii
    /// follow the screen's height (`blur`, kawase) or, for the disc, the
    /// area's share of the screen (the shader's `resolution` is the
    /// screen's).
    pub fn process_area(
        &self,
        frame: &[u32],
        area: Rect,
        screen: (usize, usize),
        out: Rect,
    ) -> Vec<u32> {
        let (w, h) = (area.w.max(0) as usize, area.h.max(0) as usize);
        let local = Rect::new(out.x - area.x, out.y - area.y, out.w, out.h);
        // 1/4 of the pixels at 360 lines, 1/16 at 720
        let factor = if screen.1 > 400 { 4 } else { 2 };
        match *self {
            Self::Blur { radius } => {
                let r = radius * screen.1 as f32 / 720.0;
                blur_area(frame, w, h, Vec2::new(r, r), factor, 1.0, local)
            }
            Self::Disc { size, gain } => {
                let radius = Vec2::new(
                    DISC_SIGMA * size * w as f32 / screen.0.max(1) as f32,
                    DISC_SIGMA * size * h as f32 / screen.1.max(1) as f32,
                );
                blur_area(frame, w, h, radius, factor, gain, local)
            }
            Self::Pointwise(effect) => {
                let region = ScreenEffectRegion {
                    rect: out,
                    effect,
                    screen_height: screen.1 as i32,
                };
                let mut pixels = Vec::with_capacity(out.w.max(0) as usize * out.h.max(0) as usize);
                for y in 0..out.h.max(0) {
                    let start = pixels.len();
                    let row = ((local.y + y) as usize) * w + local.x as usize;
                    pixels.extend_from_slice(&frame[row..row + out.w as usize]);
                    region.apply(&mut pixels[start..], out.x, out.y + y);
                }
                pixels
            }
        }
    }
}

/// `Window::renderMenuBackgroundShader` / `resetMenuBackgroundShader`: the
/// processed frozen screen drawn behind menus, computed once when a menu
/// opens over the bottom GUI and kept until the stack is back to one GUI.
/// The window does not render the bottom GUI while [`is_active`] (the
/// processed copy covers it), as in Batocera.
///
/// [`is_active`]: MenuBackgroundShader::is_active
#[derive(Default)]
pub struct MenuBackgroundShader {
    texture: Option<TextureRef>,
    /// Bytes counted in the texture budget.
    bytes: usize,
}

impl MenuBackgroundShader {
    /// Whether a processed screen is cached.
    pub fn is_active(&self) -> bool {
        self.texture.is_some()
    }

    /// Draws the processed screen, computing it on first use from the
    /// frame on display (the screen before the menu opened). Does nothing
    /// (and stays inactive) when the theme has no `fadeShader`, the
    /// software renderer does not render it, or the backend cannot read
    /// its frame back.
    pub fn render(&mut self, effect: Option<FrozenScreenEffect>) {
        let Some(effect) = effect else {
            self.reset();
            return;
        };
        if self.texture.is_none() {
            let mut result = None;
            super::capture_frame(&mut |frame, w, h| {
                let (w, h) = (w as usize, h as usize);
                result = Some((effect.process(frame, w, h), w, h));
            });
            let Some((pixels, w, h)) = result else {
                return;
            };
            self.bytes = w * h * 4;
            self.texture = Some(super::Texture::from_argb(
                w as u32, h as u32, pixels, false, false,
            ));
        }
        let Some(texture) = &self.texture else { return };
        let (w, h) = (texture.width() as f32, texture.height() as f32);
        // Batocera bug fixed: inside a Sinden border's screen margin, the
        // frame read back (the UI already shrunk) was drawn through the
        // margin's viewport, shrunk a second time; it is put back in the
        // screen's pixels it was read from
        super::in_screen_pixels(|| {
            super::set_matrix(&crate::core::math::Transform::IDENTITY);
            super::bind_texture(Some(texture));
            // the captured frame is top-down: v = 0 is the top row
            let v = [
                super::Vertex::new(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), 0xFFFFFFFF),
                super::Vertex::new(Vec2::new(0.0, h), Vec2::new(0.0, 1.0), 0xFFFFFFFF),
                super::Vertex::new(Vec2::new(w, 0.0), Vec2::new(1.0, 0.0), 0xFFFFFFFF),
                super::Vertex::new(Vec2::new(w, h), Vec2::new(1.0, 1.0), 0xFFFFFFFF),
            ];
            super::draw_triangle_strips(&v);
            super::bind_texture(None);
        });
    }

    /// Frees the cached screen.
    pub fn reset(&mut self) {
        self.texture = None;
        self.bytes = 0;
    }

    /// Bytes held by the cached screen.
    #[cfg(test)]
    pub fn mem_usage(&self) -> usize {
        self.bytes
    }
}

impl std::fmt::Debug for MenuBackgroundShader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MenuBackgroundShader")
            .field("active", &self.is_active())
            .finish()
    }
}

// Menu frames ------------------------------------------------------------

/// Batocera's margin around a frame's inside for its post-process shader
/// (`NinePatchComponent::render`): the blur near the edges sees what is
/// around the frame.
const MENU_SHADER_MARGIN: i32 = 50;

/// Batocera's `NinePatchComponent` post-process shader: the `menuShader` of
/// the `menu` view's `menubg`, set on menu frames. Batocera reads back from
/// the frame buffer what was drawn under the frame when the frame is first
/// drawn (only the bottom GUI or the `fadeShader` background, and the fade
/// overlay: the window draws the bottom and top GUIs only), runs the shader
/// over the frame's inside plus a 50-pixel margin, keeps the result and
/// draws it under the frame, clipped to the frame's inside (the frame's
/// rectangle less half the corner size on each side).
///
/// Here the commands recorded so far in the frame being drawn are
/// rasterized over that area ([`super::rasterize_recorded`]: the same
/// pixels on every backend, without reading anything back), processed once
/// ([`FrozenScreenEffect::process_area`]: a reduced-resolution blur), and
/// the part under the frame's inside is kept as a texture until the frame
/// moves or changes size: drawing it is a plain opaque image draw.
pub struct MenuShaderLayer {
    effect: FrozenScreenEffect,
    texture: Option<TextureRef>,
    /// The frame's inside the texture was computed for.
    inner: Rect,
    /// The part of it on screen: where the texture is drawn.
    shown: Rect,
}

impl MenuShaderLayer {
    /// The layer of a `menuShader`; `None` when the software renderer does
    /// not render the shader (the frame is then drawn without it, as with
    /// a RetroPie theme).
    pub fn from_shader(path: &str, params: &[(String, String)]) -> Option<Self> {
        FrozenScreenEffect::from_shader(path, params).map(|effect| Self {
            effect,
            texture: None,
            inner: Rect::default(),
            shown: Rect::default(),
        })
    }

    /// Draws the processed area under a frame whose screen rectangle is
    /// `pos`, `size` (corner size `corner`), computing it at the first draw
    /// and again only when the frame's inside moves or changes size.
    /// `opacity` modulates it (Batocera's `0xFFFFFF00 | getOpacity()`).
    #[cfg(test)]
    pub fn render(&mut self, pos: Vec2, size: Vec2, corner: Vec2, opacity: u8) {
        self.render_onto(pos, size, corner, opacity, pos, size);
    }

    /// [`render`](Self::render) for a frame drawn scaled at `draw_pos`,
    /// `draw_size` (a popup zooming in or out): the area is computed for
    /// the frame at its full size (`pos`, `size`) and drawn stretched with
    /// the frame, so the zoom computes nothing (Batocera processes the
    /// scaled frame's area again on every frame).
    pub fn render_onto(
        &mut self,
        pos: Vec2,
        size: Vec2,
        corner: Vec2,
        opacity: u8,
        draw_pos: Vec2,
        draw_size: Vec2,
    ) {
        if size.x <= 0.0 || size.y <= 0.0 || draw_size.x <= 0.0 || draw_size.y <= 0.0 {
            return;
        }
        // Batocera bug fixed: inside a Sinden border's screen margin, the
        // area read back was the frame's place on the screen as laid out,
        // not where the margin shows it (and was drawn back through the
        // margin's viewport, shrunk again): the frame's place in the
        // screen's pixels is processed and drawn there
        if let Some(v) = super::viewport() {
            let (pos, size) = (v.map_point(pos), v.map_size(size));
            let corner = v.map_size(corner);
            let (draw_pos, draw_size) = (v.map_point(draw_pos), v.map_size(draw_size));
            super::in_screen_pixels(|| {
                self.render_pixels(pos, size, corner, opacity, draw_pos, draw_size);
            });
            return;
        }
        self.render_pixels(pos, size, corner, opacity, draw_pos, draw_size);
    }

    /// [`render_onto`](Self::render_onto) with the frame's places in the
    /// screen's pixels.
    fn render_pixels(
        &mut self,
        pos: Vec2,
        size: Vec2,
        corner: Vec2,
        opacity: u8,
        draw_pos: Vec2,
        draw_size: Vec2,
    ) {
        // Batocera's integer conversions of the frame's inside
        let inner = Rect::new(
            (pos.x + corner.x / 2.0) as i32,
            (pos.y + corner.y / 2.0) as i32,
            (size.x - corner.x) as i32,
            (size.y - corner.y) as i32,
        );
        let (sw, sh) = (super::screen_width(), super::screen_height());
        let screen = Rect::new(0, 0, sw, sh);
        if self.texture.is_none() || inner != self.inner {
            self.reset();
            self.inner = inner;
            self.shown = inner.intersect(&screen);
            if self.shown.is_empty() {
                return;
            }
            // Batocera bug fixed: its margin area was clamped to the
            // screen's left and top edges only (reading past the right and
            // bottom ones near them); it is the screen's part of it here
            let source = Rect::new(
                inner.x - MENU_SHADER_MARGIN,
                inner.y - MENU_SHADER_MARGIN,
                inner.w + 2 * MENU_SHADER_MARGIN,
                inner.h + 2 * MENU_SHADER_MARGIN,
            )
            .intersect(&screen);
            let Some(under) = super::rasterize_recorded(source) else {
                return;
            };
            let shown = self.shown;
            let screen = (sw.max(0) as usize, sh.max(0) as usize);
            let processed = self.effect.process_area(&under, source, screen, shown);
            drop(under);
            self.texture = Some(super::Texture::from_argb(
                shown.w as u32,
                shown.h as u32,
                processed,
                false,
                false,
            ));
        }
        let Some(texture) = &self.texture else { return };
        let s = self.shown;
        // the shown area, mapped from the frame at full size to the frame
        // drawn (the identity unless it is scaled)
        let (kx, ky) = (draw_size.x / size.x, draw_size.y / size.y);
        let map_x = |x: i32| draw_pos.x + (x as f32 - pos.x) * kx;
        let map_y = |y: i32| draw_pos.y + (y as f32 - pos.y) * ky;
        let (x0, y0, x1, y1) = if draw_pos == pos && draw_size == size {
            (
                s.x as f32,
                s.y as f32,
                (s.x + s.w) as f32,
                (s.y + s.h) as f32,
            )
        } else {
            (map_x(s.x), map_y(s.y), map_x(s.x + s.w), map_y(s.y + s.h))
        };
        let color = 0xFFFFFF00 | u32::from(opacity);
        super::set_matrix(&crate::core::math::Transform::IDENTITY);
        super::bind_texture(Some(texture));
        let v = [
            super::Vertex::new(Vec2::new(x0, y0), Vec2::new(0.0, 0.0), color),
            super::Vertex::new(Vec2::new(x0, y1), Vec2::new(0.0, 1.0), color),
            super::Vertex::new(Vec2::new(x1, y0), Vec2::new(1.0, 0.0), color),
            super::Vertex::new(Vec2::new(x1, y1), Vec2::new(1.0, 1.0), color),
        ];
        super::draw_triangle_strips(&v);
        super::bind_texture(None);
    }

    /// Frees the processed area (computed again at the next draw).
    pub fn reset(&mut self) {
        self.texture = None;
    }

    /// Bytes held by the processed area.
    #[cfg(test)]
    pub fn mem_usage(&self) -> usize {
        self.texture.as_ref().map_or(0, |t| t.mem_usage())
    }
}

impl std::fmt::Debug for MenuShaderLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MenuShaderLayer")
            .field("effect", &self.effect)
            .field("inner", &self.inner)
            .field("cached", &self.texture.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::super::Pixels;
    use super::*;

    fn params(p: &[(&str, &str)]) -> Vec<(String, String)> {
        p.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    }

    #[test]
    fn bundled_shaders_only() {
        assert_eq!(
            bundled_shader_name(":/shaders/grayscale.glsl"),
            Some("grayscale")
        );
        assert_eq!(bundled_shader_name("/themes/x/my.glsl"), None);
        assert_eq!(
            ScreenEffect::from_shader(":/shaders/grayscale.glsl", &[]),
            Some(ScreenEffect::Grayscale { colorize: 0 })
        );
        assert_eq!(
            ScreenEffect::from_shader(":/shaders/negative.glsl", &params(&[("saturation", "0.5")])),
            Some(ScreenEffect::Negative { saturation: 0.5 })
        );
        // not pointwise or not bundled: not rendered
        assert_eq!(ScreenEffect::from_shader(":/shaders/crt.glsl", &[]), None);
        assert_eq!(
            ScreenEffect::from_shader(":/shaders/pixelate.glsl", &[]),
            None
        );
        assert_eq!(
            ScreenEffect::from_shader("./custom/grayscale.glsl", &[]),
            None
        );
    }

    #[test]
    fn uniforms() {
        let p = params(&[("c", "red"), ("v", "1 0 0 1"), ("f", "2.5")]);
        assert_eq!(uniform_color(&p, "c"), Some(0xFF0000FF));
        assert_eq!(uniform_color(&p, "v"), Some(0xFF0000FF));
        assert_eq!(uniform_float(&p, "f"), Some(2.5));
        assert_eq!(uniform_float(&p, "x"), None);
    }

    fn region(effect: ScreenEffect, h: i32) -> ScreenEffectRegion {
        ScreenEffectRegion {
            rect: Rect::new(1, 0, 2, h),
            effect,
            screen_height: h,
        }
    }

    #[test]
    fn grayscale_is_luma_inside_the_region_only() {
        let mut row = [0xFFFF0000u32, 0xFFFF0000, 0xFF00FF00, 0xFF0000FF];
        region(ScreenEffect::Grayscale { colorize: 0 }, 1).apply(&mut row, 0, 0);
        assert_eq!(row[0], 0xFFFF0000);
        assert_eq!(row[1], 0xFF4C4C4C); // 0.299 * 255
        assert_eq!(row[2], 0xFF969696); // 0.587 * 255
        assert_eq!(row[3], 0xFF0000FF);
        // colorize multiplies
        let mut row = [0xFFFFFFFFu32; 2];
        region(
            ScreenEffect::Grayscale {
                colorize: 0xFF000080,
            },
            1,
        )
        .apply(&mut row, 0, 0);
        assert_eq!(row[1], 0xFFFF0000);
    }

    #[test]
    fn negative_and_scanlines() {
        let mut row = [0xFF102030u32; 3];
        region(ScreenEffect::Negative { saturation: 1.0 }, 1).apply(&mut row, 0, 0);
        assert_eq!(row[1], 0xFFEFDFCF);
        // 4 rows: GL's row 0 is the bottom one, darkened
        let h = 4;
        let mut rows = [[0xFFC8C8C8u32; 3]; 4];
        for (y, row) in rows.iter_mut().enumerate() {
            region(ScreenEffect::Scanlines { saturation: 1.0 }, h).apply(row, 0, y as i32);
        }
        assert_eq!(rows[3][1], 0xFF646464);
        assert_eq!(rows[2][1], 0xFFC8C8C8);
        assert_eq!(rows[1][1], 0xFF646464);
        assert_eq!(rows[1][0], 0xFFC8C8C8);
    }

    #[test]
    fn saturation_bake_keeps_alpha_and_gray() {
        let src = [0x80FF0000u32, 0xFF808080];
        let fx = ImageEffects {
            saturation: 0.0,
            ..ImageEffects::default()
        };
        let out = bake_image(&src, 2, 1, Vec2::new(2.0, 1.0), &fx);
        assert_eq!(out.pixels[0] >> 24, 0x80);
        let r = (out.pixels[0] >> 16) & 0xFF;
        assert_eq!(r, (out.pixels[0] >> 8) & 0xFF);
        assert_eq!(out.pixels[1], 0xFF808080);
        // over-saturation is kept (clamped per channel)
        let fx = ImageEffects {
            saturation: 2.0,
            ..ImageEffects::default()
        };
        let out = bake_image(&[0xFF806060], 1, 1, Vec2::new(1.0, 1.0), &fx);
        assert!(((out.pixels[0] >> 16) & 0xFF) > 0x80);
    }

    /// `pixelate.glsl` evaluated per texel, as a GPU would (each texel from
    /// the untouched source).
    fn pixelate_reference(src: &[u32], w: usize, h: usize, cell: Vec2) -> Vec<u32> {
        let snap = |i: usize, n: usize, c: f32| {
            if c <= 0.0 {
                return i;
            }
            let p = (i as f32 + 0.5) / n as f32;
            (((p / c).floor() * c) * n as f32) as usize
        };
        (0..w * h)
            .map(|i| src[snap(i / w, h, cell.y) * w + snap(i % w, w, cell.x)])
            .collect()
    }

    #[test]
    fn pixelate_takes_the_color_of_each_cells_first_texel() {
        // 4 x 2, cells of half the width: the first texel of each half
        let mut px = [1u32, 2, 3, 4, 5, 6, 7, 8];
        pixelate(&mut px, 4, 2, Vec2::new(0.5, 0.0));
        assert_eq!(px, [1, 1, 3, 3, 5, 5, 7, 7]);
        // whole-height cells: the first row everywhere
        let mut px = [1u32, 2, 3, 4, 5, 6];
        pixelate(&mut px, 2, 3, Vec2::new(0.0, 1.0));
        assert_eq!(px, [1, 2, 1, 2, 1, 2]);
        // in place, matches the shader on cells not aligned with the texels
        let src: Vec<u32> = (0..37 * 23).collect();
        for cell in [
            Vec2::new(0.13, 0.21),
            Vec2::new(0.07, 0.0),
            Vec2::new(0.031, 0.29),
        ] {
            let mut px = src.clone();
            pixelate(&mut px, 37, 23, cell);
            assert_eq!(px, pixelate_reference(&src, 37, 23, cell), "{cell:?}");
        }
    }

    #[test]
    fn pixelate_is_baked_into_images_and_applied_to_pictures() {
        // `pixelSize` 4 on a 16 x 8 image drawn at its size
        let fx = ImageEffects::default()
            .with_shader(":/shaders/pixelate.glsl", &params(&[("pixelSize", "4")]))
            .expect("baked");
        assert_eq!(fx.pixelate, 4.0);
        assert!(!fx.is_identity() && fx.depends_on_size());
        let src: Vec<u32> = (0..16 * 8).map(|i| 0xFF00_0000 | i).collect();
        let out = bake_image(&src, 16, 8, Vec2::new(16.0, 8.0), &fx);
        let cell = Vec2::new(4.0 / 16.0, 4.0 / 8.0);
        assert_eq!(out.pixels, pixelate_reference(&src, 16, 8, cell));
        assert_eq!(out.pixels[5 * 16 + 6], src[4 * 16 + 4]);
        // no `pixelSize`: the shader draws the image as is
        let none = ImageEffects::default()
            .with_shader(":/shaders/pixelate.glsl", &[])
            .expect("known");
        assert!(none.is_identity());
        // the key tells the variants apart
        let d = Vec2::new(16.0, 8.0);
        assert_ne!(fx.key(d), none.key(d));

        // a video picture: the same cells over the drawn size
        let mut rgba: Vec<u8> = src.iter().flat_map(|p| p.to_le_bytes()).collect();
        let pfx = PictureEffects {
            saturation: 1.0,
            corner: Vec2::ZERO,
            corner_outset: Vec4::ZERO,
            tint: ImageTint::None,
            crop: Vec2::ZERO,
            pixelate: cell,
        };
        pfx.apply(&mut rgba, 16, 8);
        let got: Vec<u32> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u32::from_le_bytes(*p))
            .collect();
        assert_eq!(got, out.pixels);
    }

    #[test]
    fn round_corners_clear_the_corners_only() {
        let src = vec![0xFFFFFFFFu32; 20 * 20];
        let fx = ImageEffects {
            corner_radius: 6.0,
            ..ImageEffects::default()
        };
        let out = bake_image(&src, 20, 20, Vec2::new(20.0, 20.0), &fx);
        let a = |x: usize, y: usize| out.pixels[y * 20 + x] >> 24;
        for (x, y) in [(0, 0), (19, 0), (0, 19), (19, 19)] {
            assert_eq!(a(x, y), 0, "corner {x},{y}");
        }
        assert_eq!(a(10, 0), 255);
        assert_eq!(a(0, 10), 255);
        assert_eq!(a(10, 10), 255);
        // radius in display pixels: a 2x larger texture has 2x larger corners
        let src = vec![0xFFFFFFFFu32; 40 * 40];
        let out2 = bake_image(&src, 40, 40, Vec2::new(40.0, 40.0), &fx);
        assert_eq!(out2.pixels[2 * 40 + 2] >> 24, a(2, 2));
    }

    #[test]
    fn outer_corners_cut_only_what_reaches_the_box() {
        let src = vec![0xFFFF_FFFFu32; 20 * 20];
        let bake = |outset: Vec4| {
            let fx = ImageEffects {
                corner_radius: 6.0,
                corner_outset: outset,
                ..ImageEffects::default()
            };
            bake_image(&src, 20, 20, Vec2::new(20.0, 20.0), &fx).pixels
        };
        // almost no outset: the image's own corners
        assert_eq!(bake(Vec4::new(1e-6, 0.0, 0.0, 0.0)), bake(Vec4::ZERO));
        // the box is wider on the right: its corners there are too far
        let pixels = bake(Vec4::new(0.0, 0.0, 10.0, 0.0));
        let a = |x: usize, y: usize| pixels[y * 20 + x] >> 24;
        assert_eq!((a(0, 0), a(0, 19), a(19, 0), a(19, 19)), (0, 0, 255, 255));
        // 3 pixels on each side: a smaller cut
        let near = bake(Vec4::new(3.0, 0.0, 3.0, 0.0));
        let cut = |p: &[u32]| p.iter().filter(|p| **p >> 24 < 255).count();
        assert!(cut(&near) > 0 && cut(&near) < cut(&bake(Vec4::ZERO)));

        // the same for a video's picture
        let mut rgba = vec![255u8; 20 * 20 * 4];
        let fx = PictureEffects {
            saturation: 1.0,
            corner: Vec2::new(0.3, 0.3),
            corner_outset: Vec4::new(0.0, 0.0, 0.5, 0.0),
            tint: ImageTint::None,
            crop: Vec2::ZERO,
            pixelate: Vec2::ZERO,
        };
        fx.apply(&mut rgba, 20, 20);
        let alpha = |x: usize, y: usize| rgba[(y * 20 + x) * 4 + 3];
        assert_eq!((alpha(0, 0), alpha(19, 0)), (0, 255));
    }

    #[test]
    fn large_sources_are_reduced_to_the_display_size() {
        let src = vec![0xFF00FF00u32; 64 * 32];
        let fx = ImageEffects {
            saturation: 0.5,
            ..ImageEffects::default()
        };
        let out = bake_image(&src, 64, 32, Vec2::new(16.0, 8.0), &fx);
        assert_eq!((out.width, out.height), (16, 8));
        assert_eq!(out.pixels.len(), 16 * 8);
    }

    #[test]
    fn shadow_adds_alpha_below_and_right() {
        // an opaque 20x20 square in a 40x40 transparent texture
        let mut src = vec![0u32; 40 * 40];
        for y in 10..30 {
            for x in 10..30 {
                src[y * 40 + x] = 0xFFFFFFFF;
            }
        }
        let fx = ImageEffects::default()
            .with_shader(":/shaders/shadow.glsl", &[])
            .unwrap();
        let out = bake_image(&src, 40, 40, Vec2::new(40.0, 40.0), &fx);
        // the shadow lands where the image was transparent, black
        let shadowed = out
            .pixels
            .iter()
            .filter(|p| **p >> 24 > 0 && **p & 0xFFFFFF == 0);
        assert!(shadowed.count() > 20);
    }

    #[test]
    fn theme_glow_size_is_bounded() {
        // `(int)` of the float, as Batocera reads it
        assert_eq!(theme_glow_size(2.9), 2);
        assert_eq!(theme_glow_size(0.8), 0);
        assert_eq!(theme_glow_size(-3.0), -3);
        assert_eq!(theme_glow_size(f32::NAN), 0);
        assert_eq!(theme_glow_size(64.0), 64);
        assert_eq!(theme_glow_size(900.0), MAX_GLOW_SIZE);
        assert_eq!(theme_glow_size(f32::INFINITY), MAX_GLOW_SIZE);
    }

    /// `glow_alpha` as it was first written (each pixel of the layer takes
    /// the copies of the ring that reach it): the layer the scattered
    /// version must give to the last byte.
    fn glow_alpha_reference(
        coverage: &[u8],
        (width, height): (usize, usize),
        size: i32,
        alpha: u8,
        cross: bool,
    ) -> Vec<u8> {
        let mut offsets: Vec<(i32, i32)> = Vec::new();
        if cross {
            offsets.extend([(1, 0), (0, 1), (-1, 0), (0, -1)]);
        } else {
            let (mut dx, mut dy) = (-size, -size);
            offsets.push((dx, dy));
            for _ in 0..2 * size {
                dx += 1;
                offsets.push((dx, dy));
            }
            for _ in 0..2 * size {
                dy += 1;
                offsets.push((dx, dy));
            }
            for _ in 0..2 * size {
                dx -= 1;
                offsets.push((dx, dy));
            }
            for _ in 0..2 * size {
                dy -= 1;
                offsets.push((dx, dy));
            }
        }
        let opacity = u32::from(alpha);
        let mut out = vec![0u8; width * height];
        for row in 0..height {
            for col in 0..width {
                let mut left: u32 = 255;
                for &(ox, oy) in &offsets {
                    let source = col
                        .checked_add_signed(-(ox as isize))
                        .zip(row.checked_add_signed(-(oy as isize)));
                    let Some((sx, sy)) = source.filter(|&(sx, sy)| sx < width && sy < height)
                    else {
                        continue;
                    };
                    let covered = u32::from(coverage[sy * width + sx]);
                    if covered == 0 {
                        continue;
                    }
                    let taken = (covered * opacity + 127) / 255;
                    left = (left * (255 - taken) + 127) / 255;
                    if left == 0 {
                        break;
                    }
                }
                out[row * width + col] = u8::try_from(255 - left).unwrap();
            }
        }
        out
    }

    #[test]
    fn glow_layer_is_the_ring_of_copies_of_the_reference() {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut below = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for round in 0..60 {
            let width = 1 + usize::try_from(below(70)).unwrap();
            let height = 1 + usize::try_from(below(24)).unwrap();
            // sparse like a text, with every coverage level, or dense
            let density = [3, 8, 2, 1][round % 4];
            let cov: Vec<u8> = (0..width * height)
                .map(|_| {
                    if below(16) < density {
                        u8::try_from(below(256)).unwrap()
                    } else {
                        0
                    }
                })
                .collect();
            let size = 1 + i32::try_from(below(4)).unwrap();
            let alpha = [255, 128, 77, 3, 0][round % 5];
            for cross in [false, true] {
                assert_eq!(
                    glow_alpha(&cov, width, height, size, alpha, cross),
                    glow_alpha_reference(&cov, (width, height), size, alpha, cross),
                    "{width}x{height} size {size} alpha {alpha} cross {cross}"
                );
            }
        }
        assert_eq!(glow_alpha(&[], 0, 0, 2, 255, false), Vec::<u8>::new());
    }

    /// The bake of one text list row's glow at 1080p (about 700 x 50
    /// pixels of coverage, a fifth of them covered, glow size 2) with the
    /// scattered version and the reference. For instruction counts under
    /// qemu (`tools/guard/guard.py insn`, key `glow_alpha`): `BENCH_N`
    /// bakes (1 by default; the count of one bake is the run with 1 minus
    /// the run with 0), `BENCH_MODE=reference` the reference's.
    #[test]
    #[ignore = "benchmark"]
    fn bench_glow_alpha() {
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        let reference = std::env::var("BENCH_MODE").is_ok_and(|m| m == "reference");
        let (width, height) = (700usize, 50usize);
        // strokes of a few pixels, as the glyphs of a line of text
        let cov: Vec<u8> = (0..width * height)
            .map(|i| {
                let (col, row) = (i % width, i / width);
                if (10..38).contains(&row) && col % 14 < 5 && (col / 14 + row) % 3 != 0 {
                    255
                } else if (10..38).contains(&row) && col % 14 == 5 {
                    96
                } else {
                    0
                }
            })
            .collect();
        let start = std::time::Instant::now();
        let mut sum = 0u64;
        for _ in 0..n {
            let layer = if reference {
                glow_alpha_reference(&cov, (width, height), 2, 255, false)
            } else {
                glow_alpha(&cov, width, height, 2, 255, false)
            };
            sum += layer.iter().map(|&v| u64::from(v)).sum::<u64>();
        }
        if n > 0 {
            println!(
                "glow bake: {:.2} ms per row ({sum})",
                start.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
            );
        }
    }

    #[test]
    fn glow_ring_alpha() {
        // one opaque pixel in a 5x5 layer, glow size 1 with offset: the
        // 3x3 ring around it lights, the center (drawn twice by Batocera
        // only on the ring) stays clear
        let mut cov = vec![0u8; 25];
        cov[12] = 255;
        let out = glow_alpha(&cov, 5, 5, 1, 255, false);
        assert_eq!(out[12], 0);
        for i in [6, 7, 8, 11, 13, 16, 17, 18] {
            assert_eq!(out[i], 255, "{i}");
        }
        assert_eq!(out[0], 0);
        // half alpha: overlaps compound
        let mut cov = vec![0u8; 9];
        cov[3] = 255;
        cov[5] = 255;
        let out = glow_alpha(&cov, 3, 3, 1, 128, true);
        // the center is reached from both sides: 1 - 0.5 * 0.5
        assert!((190..=192).contains(&out[4]), "{}", out[4]);
    }

    #[test]
    fn blur_keeps_flat_areas_and_softens_edges() {
        let (w, h) = (64, 32);
        let mut frame = vec![0xFF000000u32; w * h];
        for y in 0..h {
            for x in w / 2..w {
                frame[y * w + x] = 0xFFFFFFFF;
            }
        }
        let out = blur_frame(&frame, w, h, 4.0, 2);
        assert_eq!(out.len(), w * h);
        assert_eq!(out[16 * w] & 0xFF, 0);
        assert_eq!(out[16 * w + w - 1] & 0xFF, 255);
        let mid = out[16 * w + w / 2] & 0xFF;
        assert!(mid > 40 && mid < 215, "{mid}");
    }

    #[test]
    fn box_passes_average_their_window_with_repeated_edges() {
        let (w, h, r) = (7usize, 5usize, 2usize);
        let mut seed = 12345u32;
        let src: Vec<u64> = (0..w * h)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                lanes(seed >> 24, (seed >> 16) & 0xFF, (seed >> 8) & 0xFF)
            })
            .collect();
        let lane = |p: u64, shift: u32| (p >> shift) & LANE;
        for horizontal in [true, false] {
            let mut dst = vec![0u64; w * h];
            box_pass(&src, &mut dst, w, h, r, horizontal);
            for y in 0..h {
                for x in 0..w {
                    for shift in [42, 21, 0] {
                        let sum: u64 = (-(r as isize)..=r as isize)
                            .map(|d| {
                                let (sx, sy) = if horizontal {
                                    ((x as isize + d).clamp(0, w as isize - 1) as usize, y)
                                } else {
                                    (x, (y as isize + d).clamp(0, h as isize - 1) as usize)
                                };
                                lane(src[sy * w + sx], shift)
                            })
                            .sum();
                        let got = lane(dst[y * w + x], shift);
                        let want = sum / (2 * r as u64 + 1);
                        assert!(got == want || got == want + 1, "{x} {y} {got} {want}");
                    }
                }
            }
        }
    }

    #[test]
    fn carbon_gaussian_blur_is_a_brightened_disc() {
        let disc = FrozenScreenEffect::from_shader("/themes/carbon/subsets/gaussianblur.glsl", &[]);
        assert_eq!(
            disc,
            Some(FrozenScreenEffect::Disc {
                size: 32.0,
                gain: 65.0 / 49.0
            })
        );
        // a bundled shader of that name does not exist; other theme files
        // are not rendered
        assert_eq!(FrozenScreenEffect::from_shader("./blurcrt.glsl", &[]), None);
        let disc = disc.unwrap();
        // flat areas stay flat, brightened by 65 / 49 (clamped)
        let (w, h) = (40, 30);
        let all = Rect::new(0, 0, w as i32, h as i32);
        let flat = vec![0xFF60_6060u32; w * h];
        let out = disc.process_area(&flat, all, (80, 60), all);
        assert!(out.iter().all(|&p| p == 0xFF7F_7F7F), "{:08X}", out[0]);
        let white = vec![0xFFFF_FFFFu32; w * h];
        let out = disc.process_area(&white, all, (80, 60), all);
        assert!(out.iter().all(|&p| p == 0xFFFF_FFFF));
        // only the pixels asked for (screen coordinates)
        let area = Rect::new(100, 50, w as i32, h as i32);
        let part = disc.process_area(&flat, area, (80, 60), Rect::new(110, 55, 5, 4));
        assert_eq!(part, vec![0xFF7F_7F7F; 20]);
        // an edge is softened over about the disc's deviation: 32 pixels
        // of a screen-sized texture, 16 for an area half the screen wide
        let (w, h) = (160usize, 8usize);
        let edge: Vec<u32> = (0..w * h)
            .map(|i| {
                if i % w < w / 2 {
                    0xFF00_0000
                } else {
                    0xFFFF_FFFF
                }
            })
            .collect();
        let gray = |out: &[u32], x: usize| out[4 * w + x] & 0xFF;
        let all = Rect::new(0, 0, w as i32, h as i32);
        let full = disc.process_area(&edge, all, (w, 720), all);
        let half = disc.process_area(&edge, all, (2 * w, 720), all);
        // 8 pixels left of the edge: lighter with the larger radius
        assert!(gray(&full, w / 2 - 8) > gray(&half, w / 2 - 8));
        assert_eq!(gray(&half, 4), 0);
        assert_eq!(gray(&half, w - 4), 255);
    }

    /// A software renderer drawing into nothing.
    struct NoSurface;

    impl super::super::software::Surface for NoSurface {
        fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
    }

    fn software_renderer(w: i32, h: i32) {
        super::super::init(
            super::super::Geometry {
                window_width: w,
                window_height: h,
                screen_width: w,
                screen_height: h,
                ..Default::default()
            },
            Box::new(super::super::software::SoftwareBackend::new(
                w,
                h,
                Box::new(NoSurface),
            )),
        );
    }

    #[test]
    fn menu_shader_layer_is_computed_once_per_frame_position() {
        software_renderer(320, 240);
        let mut layer =
            MenuShaderLayer::from_shader(":/shaders/blur.glsl", &params(&[("blur", "4")]))
                .expect("rendered");
        assert!(MenuShaderLayer::from_shader(":/shaders/crt.glsl", &[]).is_none());
        let frame = |layer: &mut MenuShaderLayer, x: f32| {
            // under the frame: the left half of the screen white
            super::super::draw_rect(0.0, 0.0, 160.0, 240.0, 0xFFFFFFFF, 0xFFFFFFFF);
            layer.render(
                Vec2::new(x, 40.0),
                Vec2::new(116.0, 160.0),
                Vec2::new(16.0, 16.0),
                128,
            );
            super::super::swap_buffers();
        };
        frame(&mut layer, 100.0);
        // the frame's inside: less half the corner size on each side
        assert_eq!(layer.inner, Rect::new(108, 48, 100, 144));
        assert_eq!(layer.shown, layer.inner);
        let texture = layer.texture.clone().expect("computed");
        assert_eq!((texture.width(), texture.height()), (100, 144));
        assert_eq!(layer.mem_usage(), 100 * 144 * 4);
        {
            let px = texture.pixels();
            let Pixels::Rgba(px) = &*px else {
                panic!("rgba")
            };
            // white well inside the white half, black well outside, the
            // edge at x = 160 (52 in the texture) softened
            assert_eq!(px[50 * 100] & 0xFF, 255);
            assert_eq!(px[50 * 100 + 99] & 0xFF, 0);
            let edge = px[50 * 100 + 52] & 0xFF;
            assert!(edge > 20 && edge < 235, "{edge}");
        }
        // drawn again: the same texture
        frame(&mut layer, 100.0);
        assert!(Rc::ptr_eq(&texture, layer.texture.as_ref().unwrap()));
        // moved: computed again, clipped to the screen
        frame(&mut layer, 260.0);
        assert!(!Rc::ptr_eq(&texture, layer.texture.as_ref().unwrap()));
        assert_eq!(layer.shown, Rect::new(268, 48, 52, 144));
        layer.reset();
        assert_eq!(layer.mem_usage(), 0);
        super::super::deinit();
    }

    #[test]
    fn frozen_screen_effects() {
        assert_eq!(
            FrozenScreenEffect::from_shader(":/shaders/kawase_blur_5pass.glslp", &[]),
            Some(FrozenScreenEffect::Blur { radius: 10.0 })
        );
        assert!(matches!(
            FrozenScreenEffect::from_shader(":/shaders/negative.glsl", &[]),
            Some(FrozenScreenEffect::Pointwise(_))
        ));
        assert_eq!(
            FrozenScreenEffect::from_shader(":/shaders/crt.glsl", &[]),
            None
        );
    }

    #[test]
    fn the_corner_mask_is_the_alpha_the_corners_leave() {
        for (w, h, corner, crop) in [
            (32, 24, Vec2::new(0.25, 0.33), Vec2::ZERO),
            (1037, 778, Vec2::new(0.018, 0.024), Vec2::ZERO),
            (40, 30, Vec2::new(0.1, 0.2), Vec2::new(0.1, 0.05)),
            (3, 3, Vec2::new(0.5, 0.5), Vec2::ZERO),
        ] {
            let fx = PictureEffects {
                saturation: 0.75,
                corner,
                corner_outset: Vec4::ZERO,
                tint: ImageTint::None,
                crop,
                pixelate: Vec2::ZERO,
            };
            assert!(fx.saturation_and_corners_only());
            let mut rgba = vec![255u8; w * h * 4];
            fx.apply(&mut rgba, w, h);
            let alpha: Vec<u8> = rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
            assert_eq!(fx.corner_mask(w, h), Some(alpha), "{w}x{h}");
        }
        let square = PictureEffects {
            saturation: 0.75,
            corner: Vec2::ZERO,
            corner_outset: Vec4::ZERO,
            tint: ImageTint::None,
            crop: Vec2::ZERO,
            pixelate: Vec2::ZERO,
        };
        assert_eq!(square.corner_mask(8, 8), None);
        let tinted = PictureEffects {
            tint: ImageTint::Grayscale { colorize: 0 },
            ..square
        };
        assert!(!tinted.saturation_and_corners_only());
    }

    /// The rounded corners alone change the alpha only: applied to the
    /// renderer's `0xAARRGGBB` texels (a video picture converted to them),
    /// each texel is the one `apply` makes of the same RGBA pixel.
    #[test]
    fn the_corners_alone_apply_to_the_renderers_texels() {
        let (w, h) = (37, 23);
        let fx = PictureEffects {
            saturation: 1.0,
            corner: Vec2::new(0.2, 0.3),
            corner_outset: Vec4::ZERO,
            tint: ImageTint::None,
            crop: Vec2::new(0.05, 0.0),
            pixelate: Vec2::ZERO,
        };
        assert!(fx.alpha_only());
        let rgba: Vec<u8> = (0..w * h * 4)
            .map(|i| u8::try_from(i * 37 % 251).unwrap_or(0) | 1)
            .collect();
        let mut texels: Vec<u8> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                (u32::from(p[3]) << 24
                    | u32::from(p[0]) << 16
                    | u32::from(p[1]) << 8
                    | u32::from(p[2]))
                .to_ne_bytes()
            })
            .collect();
        let mut want = rgba;
        fx.apply(&mut want, w, h);
        fx.apply_alpha(&mut texels, w, h);
        for (p, t) in want
            .as_chunks::<4>()
            .0
            .iter()
            .zip(texels.as_chunks::<4>().0)
        {
            let t = u32::from_ne_bytes(*t);
            let p = u32::from(p[3]) << 24
                | u32::from(p[0]) << 16
                | u32::from(p[1]) << 8
                | u32::from(p[2]);
            assert_eq!(t, p);
        }
        // a saturation, a tint or cells change the colors
        assert!(
            !PictureEffects {
                saturation: 0.5,
                ..fx
            }
            .alpha_only()
        );
        assert!(
            !PictureEffects {
                pixelate: Vec2::new(0.1, 0.1),
                ..fx
            }
            .alpha_only()
        );
    }

    #[test]
    fn picture_effects_saturate_and_round_the_corners_in_place() {
        // 8x8 opaque red-ish picture
        let mut rgba: Vec<u8> = (0..64).flat_map(|_| [200u8, 100, 50, 255]).collect();
        let fx = PictureEffects {
            saturation: 0.0,
            corner: Vec2::ZERO,
            corner_outset: Vec4::ZERO,
            tint: ImageTint::None,
            crop: Vec2::ZERO,
            pixelate: Vec2::ZERO,
        };
        fx.apply(&mut rgba, 8, 8);
        // gray: Batocera's weights
        let gray = sat_luma(200, 100, 50) as u8;
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [gray, gray, gray, 255])
        );

        let fx = PictureEffects {
            saturation: 1.0,
            corner: Vec2::new(0.25, 0.25),
            corner_outset: Vec4::ZERO,
            tint: ImageTint::None,
            crop: Vec2::ZERO,
            pixelate: Vec2::ZERO,
        };
        fx.apply(&mut rgba, 8, 8);
        let alpha = |x: usize, y: usize| rgba[(y * 8 + x) * 4 + 3];
        // the four corner pixels are cut, the middle and the edges' centers kept
        for (x, y) in [(0, 0), (7, 0), (0, 7), (7, 7)] {
            assert!(alpha(x, y) < 128, "{x} {y}: {}", alpha(x, y));
        }
        assert_eq!(alpha(4, 4), 255);
        assert_eq!(alpha(4, 0), 255);
        assert_eq!(alpha(0, 4), 255);
        // the color is untouched
        assert_eq!(&rgba[..3], &[gray, gray, gray]);
    }

    #[test]
    fn picture_effects_tint_and_round_the_shown_part() {
        // 70 pixels (more than one chunk of 64), half alpha
        let mut rgba: Vec<u8> = (0..70).flat_map(|_| [200u8, 100, 50, 128]).collect();
        let fx = PictureEffects {
            saturation: 1.0,
            corner: Vec2::ZERO,
            corner_outset: Vec4::ZERO,
            tint: ImageTint::Negative { saturation: 1.0 },
            crop: Vec2::ZERO,
            pixelate: Vec2::ZERO,
        };
        fx.apply(&mut rgba, 10, 7);
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [55, 155, 205, 128])
        );
        let fx = PictureEffects {
            tint: ImageTint::Grayscale { colorize: 0 },
            ..fx
        };
        fx.apply(&mut rgba, 10, 7);
        let g = luma([55, 155, 205]) as u8;
        assert!(rgba.as_chunks::<4>().0.iter().all(|p| *p == [g, g, g, 128]));

        // `minSize`: a quarter cut on the left and right, the corners of
        // the middle half rounded
        let mut rgba: Vec<u8> = (0..64).flat_map(|_| [10u8, 20, 30, 255]).collect();
        let fx = PictureEffects {
            saturation: 1.0,
            corner: Vec2::new(0.5, 0.25),
            corner_outset: Vec4::ZERO,
            tint: ImageTint::None,
            crop: Vec2::new(0.25, 0.0),
            pixelate: Vec2::ZERO,
        };
        fx.apply(&mut rgba, 8, 8);
        let alpha = |x: usize, y: usize| rgba[(y * 8 + x) * 4 + 3];
        for (x, y) in [(2, 0), (5, 0), (2, 7), (5, 7)] {
            assert!(alpha(x, y) < 128, "{x} {y}: {}", alpha(x, y));
        }
        // the cut parts and the picture's own corners are not touched
        for (x, y) in [(0, 0), (1, 0), (7, 7), (3, 3)] {
            assert_eq!(alpha(x, y), 255, "{x} {y}");
        }
    }
}
