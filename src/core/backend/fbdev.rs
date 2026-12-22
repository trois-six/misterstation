//! `backend::fbdev`: Linux framebuffer display (software renderer only) with
//! evdev input. Not an ES file; it stands in for `Renderer::createWindow` /
//! `Renderer::init` with SDL on boards without a GPU (MiSTer's DE10-Nano).
//!
//! The software renderer draws a `0xFFRRGGBB` frame of `ScreenWidth` x
//! `ScreenHeight` pixels; [`Blitter`] puts its dirty rectangle into the
//! framebuffer, converting to the device's pixel layout and applying
//! `ScreenOffsetX/Y` and `ScreenRotate` exactly where ES's viewport and
//! projection would put each pixel. See `docs/porting/backend-native.md`.

use super::{Platform, VideoConfig};

mod pacing;
use crate::core::renderer::effects::{self, ScreenEffectRegion};
use crate::core::renderer::software::DirtyRects;
use crate::core::renderer::{Geometry, Rect};

#[cfg(any(target_os = "linux", test))]
mod half_pages;

/// A color channel of `struct fb_bitfield` (`msb_right` is assumed 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Bitfield {
    pub offset: u32,
    pub length: u32,
}

impl Bitfield {
    pub const fn new(offset: u32, length: u32) -> Self {
        Self { offset, length }
    }
}

/// Pixel layout of a framebuffer (`fb_var_screeninfo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PixelFormat {
    pub bits_per_pixel: u32,
    pub red: Bitfield,
    pub green: Bitfield,
    pub blue: Bitfield,
    pub transp: Bitfield,
}

impl PixelFormat {
    /// `XRGB8888`: the renderer's own layout, copied as is.
    pub const XRGB8888: Self = Self::new32(16, 8, 0, Bitfield::new(0, 0));
    /// `ARGB8888`.
    #[cfg(test)]
    pub const ARGB8888: Self = Self::new32(16, 8, 0, Bitfield::new(24, 8));
    /// `ABGR8888`: bytes R, G, B, A in memory, what MiSTer_fb exposes in its
    /// default `8888 1` mode (red/blue swapped).
    #[cfg(test)]
    pub const ABGR8888: Self = Self::new32(0, 8, 16, Bitfield::new(24, 8));
    /// `RGBA8888`.
    #[cfg(test)]
    pub const RGBA8888: Self = Self::new32(24, 16, 8, Bitfield::new(0, 8));
    /// `RGB565`.
    #[cfg(test)]
    pub const RGB565: Self = Self {
        bits_per_pixel: 16,
        red: Bitfield::new(11, 5),
        green: Bitfield::new(5, 6),
        blue: Bitfield::new(0, 5),
        transp: Bitfield::new(0, 0),
    };
    /// `ARGB1555`.
    #[cfg(test)]
    pub const ARGB1555: Self = Self {
        bits_per_pixel: 16,
        red: Bitfield::new(10, 5),
        green: Bitfield::new(5, 5),
        blue: Bitfield::new(0, 5),
        transp: Bitfield::new(15, 1),
    };
    /// `RGB888` (24 bpp, bytes B, G, R in memory).
    #[cfg(test)]
    pub const RGB888: Self = Self {
        bits_per_pixel: 24,
        red: Bitfield::new(16, 8),
        green: Bitfield::new(8, 8),
        blue: Bitfield::new(0, 8),
        transp: Bitfield::new(0, 0),
    };

    const fn new32(r: u32, g: u32, b: u32, transp: Bitfield) -> Self {
        Self {
            bits_per_pixel: 32,
            red: Bitfield::new(r, 8),
            green: Bitfield::new(g, 8),
            blue: Bitfield::new(b, 8),
            transp,
        }
    }

    /// Bytes per pixel.
    pub fn bytes(&self) -> usize {
        self.bits_per_pixel as usize / 8
    }

    /// Picks the conversion for this layout, once.
    fn converter(&self) -> Result<Converter, String> {
        let fields = [self.red, self.green, self.blue];
        let fits = |f: &Bitfield| {
            (1..=8).contains(&f.length) && f.offset + f.length <= self.bits_per_pixel
        };
        if !fields.iter().all(fits) || (self.transp.length > 0 && !fits(&self.transp)) {
            return Err(format!("unsupported framebuffer pixel format {self:?}"));
        }
        let alpha = if self.transp.length > 0 {
            ((1u32 << self.transp.length) - 1) << self.transp.offset
        } else {
            0
        };
        let shift = |f: &Bitfield| (8 - f.length, f.offset);
        let all8 = fields.iter().all(|f| f.length == 8);
        Ok(match self.bits_per_pixel {
            32 if all8 && (self.red.offset, self.green.offset, self.blue.offset) == (16, 8, 0) => {
                // The renderer's pixels already have 0xFF in the top byte.
                if alpha == 0 || alpha == 0xFF00_0000 {
                    Converter::Copy32
                } else {
                    Converter::Shift32(Shifts::new(
                        shift(&self.red),
                        shift(&self.green),
                        shift(&self.blue),
                        alpha,
                    ))
                }
            }
            32 if all8 && (self.red.offset, self.green.offset, self.blue.offset) == (0, 8, 16) => {
                Converter::Swap32 { alpha }
            }
            32 => Converter::Shift32(Shifts::new(
                shift(&self.red),
                shift(&self.green),
                shift(&self.blue),
                alpha,
            )),
            24 => Converter::Pack24(Shifts::new(
                shift(&self.red),
                shift(&self.green),
                shift(&self.blue),
                alpha,
            )),
            16 => Converter::Pack16(Shifts::new(
                shift(&self.red),
                shift(&self.green),
                shift(&self.blue),
                alpha,
            )),
            bpp => return Err(format!("unsupported framebuffer depth: {bpp} bpp")),
        })
    }
}

/// Per-channel `(right shift of the 8-bit value, left shift into place)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shifts {
    r: (u32, u32),
    g: (u32, u32),
    b: (u32, u32),
    alpha: u32,
}

impl Shifts {
    fn new(r: (u32, u32), g: (u32, u32), b: (u32, u32), alpha: u32) -> Self {
        Self { r, g, b, alpha }
    }

    /// `0x??RRGGBB` -> device pixel value. Branch-free.
    #[inline(always)]
    fn pack(&self, p: u32) -> u32 {
        ((p >> 16 & 0xFF) >> self.r.0) << self.r.1
            | ((p >> 8 & 0xFF) >> self.g.0) << self.g.1
            | ((p & 0xFF) >> self.b.0) << self.b.1
            | self.alpha
    }
}

/// Row conversion picked once per format; each variant's inner loop has no
/// branch on the format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Converter {
    Copy32,
    Swap32 { alpha: u32 },
    Shift32(Shifts),
    Pack24(Shifts),
    Pack16(Shifts),
}

/// Runs `f` on `dst` viewed as `T`s (aligned framebuffer rows), or on a
/// scratch copy written back bytewise when `dst` isn't aligned.
fn with_words<T: bytemuck::Pod + Default, const N: usize>(
    dst: &mut [u8],
    to_bytes: impl Fn(T) -> [u8; N],
    f: impl FnOnce(&mut [T]),
) {
    let (pre, mid, post) = bytemuck::pod_align_to_mut::<u8, T>(dst);
    if pre.is_empty() && post.is_empty() {
        f(mid);
    } else {
        let mut tmp = vec![T::default(); dst.len() / N];
        f(&mut tmp);
        for (chunk, v) in dst.as_chunks_mut::<N>().0.iter_mut().zip(tmp) {
            chunk.copy_from_slice(&to_bytes(v));
        }
    }
}

impl Converter {
    /// Converts `src` (`0xFFRRGGBB`) into `dst` (`src.len()` device pixels).
    fn convert_row(&self, src: &[u32], dst: &mut [u8]) {
        match *self {
            Converter::Copy32 => with_words(dst, u32::to_ne_bytes, |d: &mut [u32]| {
                crate::core::renderer::software::copy_pixels(d, src);
            }),
            Converter::Swap32 { alpha } => with_words(dst, u32::to_ne_bytes, |d: &mut [u32]| {
                for (d, &p) in d.iter_mut().zip(src) {
                    *d = (p & 0x0000_FF00) | (p >> 16 & 0xFF) | (p & 0xFF) << 16 | alpha;
                }
            }),
            Converter::Shift32(s) => with_words(dst, u32::to_ne_bytes, |d: &mut [u32]| {
                for (d, &p) in d.iter_mut().zip(src) {
                    *d = s.pack(p);
                }
            }),
            Converter::Pack16(s) => with_words(dst, u16::to_ne_bytes, |d: &mut [u16]| {
                for (d, &p) in d.iter_mut().zip(src) {
                    *d = s.pack(p) as u16;
                }
            }),
            Converter::Pack24(s) => {
                for (d, &p) in dst.as_chunks_mut::<3>().0.iter_mut().zip(src) {
                    d.copy_from_slice(&s.pack(p).to_le_bytes()[..3]);
                }
            }
        }
    }
}

/// Where the ES window sits in the framebuffer and how the screen is
/// placed in it (`Renderer::createWindow` geometry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Placement {
    /// Visible framebuffer size (`xres`, `yres`).
    pub fb_width: i32,
    pub fb_height: i32,
    /// ES window size (top-left of the framebuffer).
    pub window_width: i32,
    pub window_height: i32,
    pub screen_offset_x: i32,
    pub screen_offset_y: i32,
    /// `ScreenRotate`, 0-3 (quarter turns clockwise).
    pub screen_rotate: i32,
    /// MiSTer's CRT output at 15 kHz (`mister::crt`): the window has
    /// twice the framebuffer's rows (640x480 laid out for Main's 640x240
    /// console), each framebuffer row the average of two window rows.
    pub line_pairs: bool,
}

/// Copies the dirty part of rendered frames into a framebuffer-like memory
/// area, with pixel conversion and ES's screen placement / rotation.
#[derive(Debug)]
pub struct Blitter {
    converter: Converter,
    bytes_per_pixel: usize,
    line_length: usize,
    placement: Placement,
    row: Vec<u32>,
    /// The second row of a pair ([`Placement::line_pairs`]; empty
    /// otherwise).
    pair: Vec<u32>,
    /// Pointwise screen effects folded into the copy (batocera themes'
    /// `screenshader`s); empty for RetroPie themes.
    effects: Vec<ScreenEffectRegion>,
}

impl Blitter {
    pub fn new(
        format: PixelFormat,
        line_length: usize,
        placement: Placement,
    ) -> Result<Self, String> {
        let converter = format.converter()?;
        let bytes_per_pixel = format.bytes();
        if line_length < placement.fb_width.max(0) as usize * bytes_per_pixel {
            return Err(format!(
                "framebuffer line length {line_length} too small for {} pixels",
                placement.fb_width
            ));
        }
        Ok(Self {
            converter,
            bytes_per_pixel,
            line_length,
            placement,
            row: Vec::new(),
            pair: Vec::new(),
            effects: Vec::new(),
        })
    }

    /// The screen effects applied while copying the next dirty areas: each
    /// dirty pixel already streams through the CPU once on its way to the
    /// framebuffer, so a pointwise effect costs a few operations per
    /// pixel, only for the rows that changed.
    pub fn set_screen_effects(&mut self, effects: &[ScreenEffectRegion]) {
        self.effects.clear();
        self.effects.extend_from_slice(effects);
    }

    /// Whether the frame's top byte reaches the framebuffer as is (32 bpp,
    /// red, green and blue where the renderer has them): MiSTer's FPGA
    /// compositor reads it as the UI's alpha.
    pub fn passes_alpha(&self) -> bool {
        self.converter == Converter::Copy32
    }

    /// Bytes of memory the blitter writes into (`line_length * fb_height`).
    pub fn memory_size(&self) -> usize {
        self.line_length * self.placement.fb_height.max(0) as usize
    }

    /// Where a `width` x `height` frame lies in the framebuffer when it is
    /// copied as is (32-bit pixels passed through, no rotation, no screen
    /// effect, the whole screen inside the visible window): the byte
    /// offset of its first pixel and the pixels from a row to the next.
    /// `None` otherwise ([`blit`](Self::blit) converts, turns or clips).
    #[must_use]
    pub fn plain_origin(&self, width: i32, height: i32) -> Option<(usize, usize)> {
        let p = &self.placement;
        let (ox, oy) = (p.screen_offset_x, p.screen_offset_y);
        let fits = ox >= 0
            && oy >= 0
            && ox + width <= p.window_width.min(p.fb_width)
            && oy + height <= p.window_height.min(p.fb_height);
        let plain = self.converter == Converter::Copy32
            && p.screen_rotate == 0
            && !p.line_pairs
            && self.effects.is_empty()
            && self.line_length.is_multiple_of(4);
        if !(fits && plain) {
            return None;
        }
        let (x, y) = (usize::try_from(ox).ok()?, usize::try_from(oy).ok()?);
        Some((y * self.line_length + x * 4, self.line_length / 4))
    }

    /// Fills the visible framebuffer with black.
    pub fn clear(&mut self, dst: &mut [u8]) {
        let w = self.placement.fb_width.max(0) as usize;
        self.row.clear();
        self.row.resize(w, 0xFF00_0000);
        for y in 0..self.placement.fb_height.max(0) as usize {
            let start = y * self.line_length;
            self.converter
                .convert_row(&self.row, &mut dst[start..start + w * self.bytes_per_pixel]);
        }
    }

    /// The window rectangle a screen rectangle lands on: the mapping of
    /// ES's `Renderer::pushClipRect`, which matches its viewport and
    /// projection for each `ScreenRotate`.
    pub fn screen_to_window(&self, r: Rect) -> Rect {
        let p = &self.placement;
        // the screen size plays no part in the transform
        Geometry {
            window_width: p.window_width,
            window_height: p.window_height,
            screen_offset_x: p.screen_offset_x,
            screen_offset_y: p.screen_offset_y,
            screen_rotate: p.screen_rotate,
            ..Geometry::default()
        }
        .screen_rect_to_window(r)
    }

    /// Writes the `dirty` part of `frame` (`width` x `height`, `0xFFRRGGBB`)
    /// into `dst` (the visible framebuffer, `line_length` bytes per row).
    pub fn blit(&mut self, frame: &[u32], width: i32, height: i32, dirty: Rect, dst: &mut [u8]) {
        if self.placement.line_pairs {
            self.blit_pairs(frame, width, height, dirty, dst);
            return;
        }
        let p = self.placement;
        let dirty = dirty.intersect(&Rect::new(0, 0, width, height));
        let visible = Rect::new(
            0,
            0,
            p.window_width.min(p.fb_width),
            p.window_height.min(p.fb_height),
        );
        let out = self.screen_to_window(dirty).intersect(&visible);
        if out.is_empty() || frame.len() < (width * height) as usize {
            return;
        }
        let n = out.w as usize;
        let fw = width as isize;
        let (ww, wh, ox, oy) = (
            p.window_width,
            p.window_height,
            p.screen_offset_x,
            p.screen_offset_y,
        );
        let bpp = self.bytes_per_pixel;
        self.row.resize(n, 0);
        #[cfg(feature = "perf-stats")]
        let _write =
            crate::core::perf_stats::DdrWrite::start("blit", (n * bpp) as u64 * out.h as u64);
        for wy in out.y..out.y + out.h {
            let start = wy as usize * self.line_length + out.x as usize * bpp;
            let dst_row = &mut dst[start..start + n * bpp];
            // Source of window pixel (out.x, wy) and the step between
            // consecutive window pixels, in frame indices.
            let (x, y, step): (i32, i32, isize) = match p.screen_rotate {
                1 => (wy - ox, ww - oy - 1 - out.x, -fw),
                2 => (ww - ox - 1 - out.x, wh - oy - 1 - wy, -1),
                3 => (wh - ox - 1 - wy, out.x - oy, fw),
                _ => (out.x - ox, wy - oy, 1),
            };
            let first = y as isize * fw + x as isize;
            if !self.effects.is_empty() {
                // gather, apply the effects at their frame coordinates,
                // convert
                let mut i = first;
                for px in &mut self.row {
                    *px = frame[i as usize];
                    i += step;
                }
                if step == 1 {
                    effects::apply_row(&self.effects, &mut self.row, x, y);
                } else {
                    for (k, px) in self.row.iter_mut().enumerate() {
                        let idx = first + k as isize * step;
                        let (fx, fy) = ((idx % fw) as i32, (idx / fw) as i32);
                        effects::apply_row(&self.effects, std::slice::from_mut(px), fx, fy);
                    }
                }
                self.converter.convert_row(&self.row, dst_row);
            } else if step == 1 {
                let first = first as usize;
                self.converter
                    .convert_row(&frame[first..first + n], dst_row);
            } else {
                let mut i = first;
                for px in &mut self.row {
                    *px = frame[i as usize];
                    i += step;
                }
                self.converter.convert_row(&self.row, dst_row);
            }
        }
    }

    /// [`blit`](Self::blit) with [`Placement::line_pairs`]: each
    /// framebuffer row covering the dirty window rows is the average of
    /// its two window rows (rounded down per channel), the other row of a
    /// pair outside the screen counting as black. The frame is complete
    /// outside its dirty part (the renderer keeps it), so a pair's other
    /// row is read from it as it is.
    #[allow(clippy::cast_sign_loss)] // (rows and columns inside the visible window)
    fn blit_pairs(&mut self, frame: &[u32], width: i32, height: i32, dirty: Rect, dst: &mut [u8]) {
        let p = self.placement;
        let dirty = dirty.intersect(&Rect::new(0, 0, width, height));
        let visible = Rect::new(
            0,
            0,
            p.window_width.min(p.fb_width),
            p.window_height.min(p.fb_height.saturating_mul(2)),
        );
        let out = self.screen_to_window(dirty).intersect(&visible);
        if out.is_empty() || frame.len() < (width * height) as usize {
            return;
        }
        // the window rows the screen covers
        let screen = self
            .screen_to_window(Rect::new(0, 0, width, height))
            .intersect(&visible);
        let n = out.w as usize;
        let bpp = self.bytes_per_pixel;
        let mut row = std::mem::take(&mut self.row);
        let mut pair = std::mem::take(&mut self.pair);
        row.resize(n, 0);
        pair.resize(n, 0);
        for fy in out.y / 2..=(out.y + out.h - 1) / 2 {
            self.window_row(frame, width, out.x, 2 * fy, &screen, &mut row);
            self.window_row(frame, width, out.x, 2 * fy + 1, &screen, &mut pair);
            for (a, &b) in row.iter_mut().zip(&pair) {
                *a = average(*a, b);
            }
            let start = fy as usize * self.line_length + out.x as usize * bpp;
            self.converter
                .convert_row(&row, &mut dst[start..start + n * bpp]);
        }
        self.row = row;
        self.pair = pair;
    }

    /// The pixels of window row `wy` from column `x0` (`row.len()` of
    /// them, inside the screen's columns), with the screen effects; black
    /// when the screen does not cover that row.
    #[allow(
        clippy::cast_sign_loss,
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap
    )] // (frame indices inside the frame, as `blit` computes them)
    fn window_row(&self, frame: &[u32], fw: i32, x0: i32, wy: i32, screen: &Rect, row: &mut [u32]) {
        if wy < screen.y || wy >= screen.y + screen.h {
            row.fill(0xFF00_0000);
            return;
        }
        let p = &self.placement;
        let (ww, wh, ox, oy) = (
            p.window_width,
            p.window_height,
            p.screen_offset_x,
            p.screen_offset_y,
        );
        let fwi = fw as isize;
        let (x, y, step): (i32, i32, isize) = match p.screen_rotate {
            1 => (wy - ox, ww - oy - 1 - x0, -fwi),
            2 => (ww - ox - 1 - x0, wh - oy - 1 - wy, -1),
            3 => (wh - ox - 1 - wy, x0 - oy, fwi),
            _ => (x0 - ox, wy - oy, 1),
        };
        let first = y as isize * fwi + x as isize;
        let mut i = first;
        for px in row.iter_mut() {
            *px = frame[i as usize];
            i += step;
        }
        if self.effects.is_empty() {
            return;
        }
        if step == 1 {
            effects::apply_row(&self.effects, row, x, y);
        } else {
            for (k, px) in row.iter_mut().enumerate() {
                let idx = first + k as isize * step;
                let (fx, fy) = ((idx % fwi) as i32, (idx / fwi) as i32);
                effects::apply_row(&self.effects, std::slice::from_mut(px), fx, fy);
            }
        }
    }
}

/// The average of two `0xAARRGGBB` pixels, each channel rounded down
/// (opaque pixels stay opaque).
const fn average(a: u32, b: u32) -> u32 {
    (a & b) + (((a ^ b) & 0xFEFE_FEFE) >> 1)
}

/// The timings of a framebuffer video mode (`struct fb_var_screeninfo`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModeTimings {
    /// Pixel clock period in picoseconds; 0 when the driver gives none.
    pub pixclock: u32,
    pub xres: u32,
    pub left_margin: u32,
    pub right_margin: u32,
    pub hsync_len: u32,
    pub yres: u32,
    pub upper_margin: u32,
    pub lower_margin: u32,
    pub vsync_len: u32,
    /// `FB_VMODE_*`.
    pub vmode: u32,
}

/// `FB_VMODE_INTERLACED`.
const FB_VMODE_INTERLACED: u32 = 1;
/// `FB_VMODE_DOUBLE`.
const FB_VMODE_DOUBLE: u32 = 2;
/// `FB_VMODE_MASK`.
const FB_VMODE_MASK: u32 = 255;

/// The refresh rate of a framebuffer mode in Hz, rounded, computed from its
/// timings like the kernel's `fb_var_to_videomode`; 0 when the driver gives
/// no pixel clock (MiSTer_fb, whose mode is the FPGA's).
pub fn refresh_rate(t: &ModeTimings) -> i32 {
    if t.pixclock == 0 {
        return 0;
    }
    let htotal = u64::from(t.xres)
        + u64::from(t.left_margin)
        + u64::from(t.right_margin)
        + u64::from(t.hsync_len);
    let mut vtotal = u64::from(t.yres)
        + u64::from(t.upper_margin)
        + u64::from(t.lower_margin)
        + u64::from(t.vsync_len);
    match t.vmode & FB_VMODE_MASK {
        FB_VMODE_INTERLACED => vtotal /= 2,
        FB_VMODE_DOUBLE => vtotal *= 2,
        _ => {}
    }
    if htotal == 0 || vtotal == 0 {
        return 0;
    }
    // PICOS2KHZ, in Hz
    let pixel_hz = 1_000_000_000 / u64::from(t.pixclock) * 1000;
    let hfreq = pixel_hz / htotal;
    i32::try_from((hfreq + vtotal / 2) / vtotal).unwrap_or(0)
}

/// Window / screen geometry from the settings, as `Renderer::createWindow`
/// computes it (0 means "use the display mode" / "same as the window").
pub fn geometry_for(config: &VideoConfig, mode_width: i32, mode_height: i32) -> Geometry {
    let or = |v: i32, d: i32| if v != 0 { v } else { d };
    let window_width = or(config.window_width, mode_width);
    let window_height = or(config.window_height, mode_height);
    // ES quirk: an out-of-range `ScreenRotate` is kept; `Renderer::init`
    // then sets no viewport or projection and nothing is drawn (see
    // `renderer::swap_buffers`). The placement treats it as 0, which only
    // ever copies black.
    let screen_rotate = config.screen_rotate;
    // MiSTer's SCREEN ROTATION: a quarter turn turns the screen's size too
    // (`VideoConfig::turn_screen_size`)
    let (screen_width, screen_height) = if config.turn_screen_size
        && matches!(screen_rotate, 1 | 3)
        && config.screen_width == 0
        && config.screen_height == 0
    {
        (window_height, window_width)
    } else {
        (
            or(config.screen_width, window_width),
            or(config.screen_height, window_height),
        )
    };
    Geometry {
        window_width,
        window_height,
        screen_width,
        screen_height,
        screen_offset_x: config.screen_offset_x,
        screen_offset_y: config.screen_offset_y,
        screen_rotate,
    }
}

/// A wait for the vertical blank that returns sooner than this did not
/// wait for anything (the Raspberry Pi's vc4 DRM framebuffer answers
/// `FBIO_WAITFORVSYNC` at once: about 6 µs a call).
const NON_BLOCKING_WAIT: std::time::Duration = std::time::Duration::from_micros(200);

/// After this many waits in a row that did not block, the presents are no
/// longer reported as synced, so the main loop's pacing timer applies; one
/// wait that blocks reports them synced again. A real wait (the
/// DE10-Nano's `MiSTer_fb`) shorter than [`NON_BLOCKING_WAIT`] needs a
/// frame ending within that time before the blank: eight in a row do not
/// happen, and if they did, the timer would only take over until the next
/// blocking wait.
const NON_BLOCKING_WAITS_LIMIT: u32 = 8;

/// What the `FBIO_WAITFORVSYNC` waits tell the presents.
#[derive(Debug, Default)]
struct VsyncWaits {
    /// The waits in a row that returned without blocking.
    non_blocking: u32,
}

/// The outcome of one wait.
#[derive(Debug, PartialEq, Eq)]
enum VsyncWait {
    /// The present waited for the vertical blank.
    Synced,
    /// It did not this time (a signal, a busy device, a wait that does
    /// not block): the pacing timer applies to this frame.
    NotSynced,
    /// The device has no such wait: VSync off for the session.
    Unsupported,
}

impl VsyncWaits {
    /// Records one wait: its `result` and how long it took.
    fn record(&mut self, result: std::io::Result<()>, waited: std::time::Duration) -> VsyncWait {
        match result {
            Ok(()) => {
                if waited >= NON_BLOCKING_WAIT {
                    self.non_blocking = 0;
                    return VsyncWait::Synced;
                }
                self.non_blocking = self.non_blocking.saturating_add(1);
                if self.non_blocking == NON_BLOCKING_WAITS_LIMIT {
                    log::info!("FBIO_WAITFORVSYNC does not wait, frames paced by a timer");
                }
                if self.non_blocking < NON_BLOCKING_WAITS_LIMIT {
                    VsyncWait::Synced
                } else {
                    VsyncWait::NotSynced
                }
            }
            // A signal (the MiSTer's SIGUSR1 / SIGTERM handlers have no
            // SA_RESTART) only cuts this wait short; the DRM framebuffer
            // answers EBUSY while another process holds the DRM device:
            // VSync stays on.
            Err(e)
                if e.kind() == std::io::ErrorKind::Interrupted
                    || matches!(e.raw_os_error(), Some(libc::EBUSY | libc::EAGAIN)) =>
            {
                VsyncWait::NotSynced
            }
            Err(_) => VsyncWait::Unsupported,
        }
    }
}

// ---------------------------------------------------------------------------
// The console under a screen owner (MiSTer's `FbOwner`)

/// Whether the display takes a console guard of its own (`KD_GRAPHICS`,
/// cursor hidden): always without a screen owner; with one, only while the
/// owner holds no console (its first acquisition failed), so that fbcon
/// does not draw over the UI.
pub(crate) fn takes_console() -> bool {
    use crate::app::mister::fb_pages;
    !fb_pages::console_managed() || !fb_pages::console_held()
}

/// Whether that guard gives the console back when the display closes: not
/// while the screen owner holds it. The owner may have doubled the
/// driver's mode meanwhile: `KD_TEXT` then makes fbcon draw past the
/// driver's mapping (a kernel oops); the owner gives the console back
/// itself, in the safe order.
pub(crate) fn gives_console_back() -> bool {
    use crate::app::mister::fb_pages;
    !(fb_pages::console_managed() && fb_pages::console_held())
}

// ---------------------------------------------------------------------------
// Two UI pages (MiSTer's menu core, P1080-1)

/// Blanks a frame waits at most for the core to leave the page it is about
/// to be written into. The core ignores the table while Main hides the
/// framebuffer (and when it rejects it): frames then go to page 0, Main's
/// own framebuffer, which the core shows without a table.
const FLIP_WAITS: u32 = 3;

/// Reads of the status block after a blank (the core writes it a few
/// microseconds after the blank), [`FlipCore::settle`] apart.
const FLIP_CHECKS: u32 = 10;

/// What the page flip reads of the core's status block (one read).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CoreState {
    /// Main shows the framebuffer: the core applies tables. Otherwise Main
    /// shows its OSD, and may draw its menu background over page 1.
    pub shown: bool,
    /// The core applied the table that moved the UI to the page last
    /// shown: it no longer reads the other page.
    pub applied: bool,
    /// The core's output frame counter (the frame pacing's clock).
    pub frame: u32,
}

/// Waits until the core's frame counter reached `target` (at most
/// [`pacing::MAX_REFRESHES`] blanks; not while Main hides the framebuffer):
/// the frame pacing's hold (P1080-5).
pub(crate) fn wait_for_frame(core: &mut dyn FlipCore, target: u32) {
    for _ in 0..pacing::MAX_REFRESHES {
        let s = core.state();
        if !s.shown || pacing::reached(s.frame, target) {
            return;
        }
        core.wait_vsync();
        // the counter moves a few microseconds after the blank
        for _ in 0..FLIP_CHECKS {
            if core.state().frame != s.frame {
                break;
            }
            core.settle();
        }
    }
}

/// What the page flip asks of the core (MiSTer's compositor; a fake in
/// tests).
pub(crate) trait FlipCore {
    fn state(&mut self) -> CoreState;
    /// Waits for the next vertical blank.
    fn wait_vsync(&mut self);
    /// Waits a moment (between two reads of the status block).
    fn settle(&mut self);
}

/// Where the next frame goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NextPage {
    /// Into `page`, which the core no longer reads (`waited`: for a blank
    /// first); the core shows it from the next table on.
    Flip { page: usize, waited: bool },
    /// Into page 0 as with one page (the vertical blank waited for as
    /// before): Main does not show the framebuffer, or the core applies no
    /// table.
    Single,
}

/// The two pages' state: which one the core shows, and what each one
/// misses of the frame. Each frame is copied into the page the core does
/// not read, then the table moves the UI there: that page last got the
/// frame before the previous one, so it gets the rectangles this frame
/// and the previous one changed; the frame being complete (the renderer
/// draws into its own cached frame), any page can be brought up to date
/// by copying more of it.
#[derive(Debug, Default)]
pub(crate) struct PageFlip {
    /// The page the last frame went to.
    front: usize,
    /// Each page holds the frame it last got (false: never written since
    /// the mapping, or it missed more than one frame).
    valid: [bool; 2],
    /// The rectangles the last frame changed.
    last: DirtyRects,
    /// The core applied no table within [`FLIP_WAITS`] blanks: frames go to
    /// page 0 until it applies one again.
    stalled: bool,
    /// Main did not show the framebuffer at the last [`next`](Self::next)
    /// (its OSD): no half-size frame is drawn meanwhile (P1080-6).
    hidden: bool,
}

impl PageFlip {
    /// Where the next frame goes: the page the core does not show, once
    /// the core applied the table that moved it off it (waiting for up to
    /// [`FLIP_WAITS`] blanks: only when the previous frame was published
    /// less than a refresh ago).
    /// Page 0 at once while Main does not show the framebuffer: page 1
    /// overlaps Main's buffers 1 and 2, where it draws its menu background.
    pub(crate) fn next(&mut self, core: &mut dyn FlipCore) -> NextPage {
        let page = 1 - self.front;
        let s = core.state();
        self.hidden = !s.shown;
        if !s.shown {
            return NextPage::Single;
        }
        if s.applied {
            if self.stalled {
                log::info!("MiSTer compositor: the core applies the tables again");
                self.stalled = false;
            }
            return NextPage::Flip {
                page,
                waited: false,
            };
        }
        if !self.stalled {
            for _ in 0..FLIP_WAITS {
                core.wait_vsync();
                for _ in 0..FLIP_CHECKS {
                    let s = core.state();
                    if !s.shown {
                        self.hidden = true;
                        return NextPage::Single;
                    }
                    if s.applied {
                        return NextPage::Flip { page, waited: true };
                    }
                    core.settle();
                }
            }
            log::info!("MiSTer compositor: the core applies no table, drawing on page 0");
            self.stalled = true;
        }
        NextPage::Single
    }

    /// The page the next frame goes to when the core no longer reads it,
    /// without waiting (the frame's bands are copied into it as they are
    /// drawn, see `renderer::software::stream`): `None` when Main does not
    /// show the framebuffer or the core has not applied the last table
    /// yet ([`next`](Self::next) then decides, after the frame is drawn).
    pub(crate) fn ready(&mut self, core: &mut dyn FlipCore) -> Option<usize> {
        let s = core.state();
        self.hidden = !s.shown;
        if !s.shown || !s.applied {
            return None;
        }
        if self.stalled {
            log::info!("MiSTer compositor: the core applies the tables again");
            self.stalled = false;
        }
        Some(1 - self.front)
    }

    /// The rectangles (screen coordinates) to copy into `page` for a
    /// frame that changed `rects`; `screen` is the whole frame.
    pub(crate) fn plan(&self, page: usize, rects: &[Rect], screen: Rect) -> DirtyRects {
        let mut copy = DirtyRects::default();
        if !self.valid[page] {
            copy.add(screen);
            return copy;
        }
        for &r in rects {
            copy.add(r);
        }
        if page != self.front {
            for &r in self.last.rects() {
                copy.add(r);
            }
        }
        copy
    }

    /// `page` got the frame that changed `rects` ([`Self::plan`]'s copy).
    pub(crate) fn presented(&mut self, page: usize, rects: &[Rect]) {
        if page == self.front {
            // the other page now misses two frames
            self.valid[1 - page] = false;
        }
        self.valid[page] = true;
        self.front = page;
        self.last = DirtyRects::default();
        for &r in rects {
            self.last.add(r);
        }
    }
}

/// Opens the framebuffer and the input devices.
#[cfg(target_os = "linux")]
pub fn create(config: &VideoConfig) -> Result<Platform, String> {
    device::create(config)
}

#[cfg(not(target_os = "linux"))]
pub fn create(_config: &VideoConfig) -> Result<Platform, String> {
    Err("the fbdev video driver needs Linux".into())
}

#[cfg(target_os = "linux")]
mod device {
    use std::fs::File;
    use std::io::Write;

    use super::half_pages::HalfPages;
    use super::{
        Blitter, CoreState, FlipCore, ModeTimings, NextPage, PageFlip, PixelFormat, Placement,
        Platform, VideoConfig, VsyncWait, VsyncWaits, geometry_for, pacing, refresh_rate,
        wait_for_frame,
    };
    use crate::app::mister::{compositor, fb_pages};
    use crate::core::backend::evdev::{EvdevEventSource, EvdevOptions};
    #[cfg(feature = "perf-stats")]
    use crate::core::perf_stats::{self, Timer};
    use crate::core::renderer::Rect;
    use crate::core::renderer::software::{SoftwareBackend, Surface};

    use crate::core::sys::fb::{self, FbBitfield};
    use crate::core::sys::kd;
    use crate::core::sys::mmap::DeviceMap;

    /// `open(path, O_RDWR | O_CLOEXEC)`.
    fn open(path: &str) -> std::io::Result<File> {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
    }

    /// Puts the console in graphics mode (no text, no cursor) and restores
    /// it when dropped.
    struct ConsoleGuard {
        tty: File,
        old_mode: libc::c_int,
    }

    impl ConsoleGuard {
        fn new() -> Option<Self> {
            for path in ["/dev/tty", "/dev/tty0", "/dev/console"] {
                let Ok(tty) = open(path) else {
                    continue;
                };
                let Ok(old_mode) = kd::get_mode(&tty) else {
                    continue;
                };
                write_all(&tty, b"\x1b[?25l");
                if kd::set_mode(&tty, kd::KD_GRAPHICS).is_err() {
                    log::warn!("KDSETMODE KD_GRAPHICS failed on {path}");
                }
                return Some(Self { tty, old_mode });
            }
            log::warn!("No console found to switch to graphics mode");
            None
        }
    }

    impl Drop for ConsoleGuard {
        fn drop(&mut self) {
            if !super::gives_console_back() {
                return;
            }
            let _ = kd::set_mode(&self.tty, self.old_mode);
            write_all(&self.tty, b"\x1b[?25h");
        }
    }

    /// One `write(2)` of `data`, best effort.
    fn write_all(mut file: &File, data: &[u8]) {
        let _ = file.write(data);
    }

    /// The mapped framebuffer.
    struct FbSurface {
        blitter: Blitter,
        fd: File,
        map: DeviceMap,
        /// Byte offset of the visible area (`yoffset` / `xoffset`).
        origin: usize,
        vsync: bool,
        /// What the waits for the vertical blank did so far.
        waits: VsyncWaits,
        /// The last present waited for the vertical blank.
        synced: bool,
        /// MiSTer's menu core with two UI pages (P1080-1): page `n` starts
        /// at `origin + n * blitter.memory_size()`.
        flip: Option<PageFlip>,
        /// The frame pacing of the flips (P1080-5) and its clock.
        pacer: pacing::Pacer,
        clock: std::time::Instant,
        /// The half-size motion frames on those pages (P1080-6), when the
        /// screen is the whole framebuffer.
        half: Option<HalfPages>,
        /// The page the frame being drawn is copied into band by band
        /// ([`Surface::band_page`]).
        banded: Option<usize>,
        /// The half-size frame the core's rasterizer draws, shown when the
        /// next frame is presented ([`FbSurface::finish_raster`]).
        raster: Option<RasterPending>,
        _console: Option<ConsoleGuard>,
    }

    /// A frame given to the core's rasterizer
    /// ([`compositor::raster_start`]): its page, where it is shown, its
    /// size and the wait for the core to leave the page.
    struct RasterPending {
        page: usize,
        place: crate::core::renderer::HalfPlace,
        size: (i32, i32),
        flip_wait: std::time::Duration,
    }

    /// The visible part of the mapping (`create` checked that it lies
    /// inside).
    fn visible(map: &mut DeviceMap, origin: usize, len: usize) -> &mut [u8] {
        &mut map.as_mut_slice()[origin..origin + len]
    }

    /// The page flip's view of MiSTer's compositor and of the vertical
    /// blank.
    struct CoreFlip<'a> {
        fd: &'a File,
    }

    impl FlipCore for CoreFlip<'_> {
        fn state(&mut self) -> CoreState {
            let s = compositor::page_status();
            CoreState {
                shown: s.fb_shown,
                applied: s.applied,
                frame: s.frame,
            }
        }

        fn wait_vsync(&mut self) {
            // an error (a signal) only shortens this wait
            let _ = fb::wait_for_vsync(self.fd, 0);
        }

        fn settle(&mut self) {
            std::thread::sleep(std::time::Duration::from_micros(100));
        }
    }

    impl FbSurface {
        /// P1080-5: a flip's table held until its frame on the grid
        /// (written right after this, at the end of the frame);
        /// `flip_wait`: the wait for the core to leave the page (not the
        /// frame's own time). A present on page 0 resets the pacing.
        fn pace(&mut self, flipped: bool, flip_wait: std::time::Duration) {
            if !flipped {
                self.pacer.reset();
                return;
            }
            let mut core = CoreFlip { fd: &self.fd };
            let now = self.clock.elapsed();
            if let Some(target) = self.pacer.plan(core.state().frame, now, flip_wait) {
                #[cfg(feature = "perf-stats")]
                let start = std::time::Instant::now();
                wait_for_frame(&mut core, target);
                #[cfg(feature = "perf-stats")]
                perf_stats::add_spent(Timer::Vsync, || start.elapsed());
            }
            self.pacer
                .published(core.state().frame, self.clock.elapsed());
        }

        /// The frame the core's rasterizer draws, if any: waited for
        /// ([`compositor::raster_finish`]), then shown with `show`, as
        /// [`Surface::present_half`] shows a copied frame (paced as one);
        /// without `show` (a frame of the CPU's comes next, into either
        /// page) it is left in its page, which the core no longer writes.
        fn finish_raster(&mut self, show: bool) {
            let Some(p) = self.raster.take() else {
                return;
            };
            #[cfg(feature = "perf-stats")]
            let start = std::time::Instant::now();
            let drawn = compositor::raster_finish() == Some(true);
            #[cfg(feature = "perf-stats")]
            perf_stats::add_spent(Timer::Blit, || start.elapsed());
            if !drawn && let Some(half) = &mut self.half {
                // (its page holds a frame the core did not draw, or part
                // of one)
                half.drawn_lost();
            }
            if !(drawn && show) {
                return;
            }
            let (Some(flip), Some(half)) = (&mut self.flip, &mut self.half) else {
                return;
            };
            half.shown_drawn(flip, p.size, p.page, &mut |page| {
                compositor::show_half_page(page, p.place);
            });
            self.pace(true, p.flip_wait);
        }
    }

    impl Surface for FbSurface {
        fn set_screen_effects(
            &mut self,
            effects: &[crate::core::renderer::effects::ScreenEffectRegion],
        ) -> bool {
            self.blitter.set_screen_effects(effects);
            true
        }

        fn present(&mut self, frame: &[u32], width: i32, height: i32, dirty: Rect) {
            self.present_rects(frame, width, height, &[dirty], dirty);
        }

        /// One wait for the vertical blank, then only the changed
        /// rectangles copied: the framebuffer keeps the pixels between
        /// them.
        ///
        /// With two pages (MiSTer's menu core, P1080-1): the frame goes to
        /// the page the core does not show (after a wait only while the
        /// core still reads it), with what that page misses, and the
        /// table moves the UI there at the end of the frame.
        fn present_rects(
            &mut self,
            frame: &[u32],
            width: i32,
            height: i32,
            rects: &[Rect],
            _bounds: Rect,
        ) {
            self.finish_raster(false);
            // (a frame of the CPU's goes into a page)
            if let Some(half) = &mut self.half {
                half.drawn_lost();
            }
            self.synced = false;
            let screen = Rect::new(0, 0, width, height);
            // the page and what to copy into it (`None`: `rects`)
            let mut page = 0;
            let mut flipped = false;
            let mut copy = None;
            // the wait for the core to leave the page (not the frame's
            // own time, for the pacing)
            let mut flip_wait = std::time::Duration::ZERO;
            if let Some(flip) = &mut self.flip {
                if compositor::pages_in_use() {
                    let start = std::time::Instant::now();
                    let next = flip.next(&mut CoreFlip { fd: &self.fd });
                    flip_wait = start.elapsed();
                    #[cfg(feature = "perf-stats")]
                    perf_stats::add_spent(Timer::Vsync, || flip_wait);
                    if let NextPage::Flip { page: p, .. } = next {
                        (page, flipped) = (p, true);
                        // shown at a blank, and the next frame waits for it
                        self.synced = true;
                    }
                }
                copy = Some(flip.plan(page, rects, screen));
            }
            if self.vsync && !flipped {
                let start = std::time::Instant::now();
                let result = fb::wait_for_vsync(&self.fd, 0);
                #[cfg(feature = "perf-stats")]
                perf_stats::add_spent(Timer::Vsync, || start.elapsed());
                match self.waits.record(result, start.elapsed()) {
                    VsyncWait::Synced => self.synced = true,
                    VsyncWait::NotSynced => {}
                    VsyncWait::Unsupported => {
                        log::warn!("FBIO_WAITFORVSYNC is not supported, VSync disabled");
                        self.vsync = false;
                    }
                }
            }
            #[cfg(feature = "perf-stats")]
            let blit_start = std::time::Instant::now();
            let size = self.blitter.memory_size();
            let dst = visible(&mut self.map, self.origin + page * size, size);
            let copy_rects = copy.as_ref().map_or(rects, |c| c.rects());
            for &dirty in copy_rects {
                self.blitter.blit(frame, width, height, dirty, dst);
            }
            if let Some(flip) = &mut self.flip {
                flip.presented(page, rects);
                if compositor::pages_in_use() {
                    compositor::show_page(page);
                }
            }
            self.pace(flipped, flip_wait);
            #[cfg(feature = "perf-stats")]
            perf_stats::add_spent(Timer::Blit, || blit_start.elapsed());
        }

        /// With two pages, the page the core no longer reads
        /// ([`PageFlip::ready`], no wait) when the frame is copied as is
        /// ([`Blitter::plain_origin`]): the frame's bands go into it with
        /// what it misses ([`PageFlip::plan`]).
        fn band_page(
            &mut self,
            width: i32,
            height: i32,
            rects: &[Rect],
        ) -> Option<crate::core::renderer::software::BandPage<'_>> {
            self.finish_raster(false);
            // (a frame of the CPU's goes into a page)
            if let Some(half) = &mut self.half {
                half.drawn_lost();
            }
            let flip = self.flip.as_mut()?;
            if !compositor::pages_in_use() {
                return None;
            }
            let (offset, stride) = self.blitter.plain_origin(width, height)?;
            let page = flip.ready(&mut CoreFlip { fd: &self.fd })?;
            let copy = flip.plan(page, rects, Rect::new(0, 0, width, height));
            let size = self.blitter.memory_size();
            let dst = &mut visible(&mut self.map, self.origin + page * size, size)[offset..];
            let n = dst.len() / 4 * 4;
            let px = bytemuck::try_cast_slice_mut(&mut dst[..n]).ok()?;
            let band_page = crate::core::renderer::software::BandPage::new(
                px,
                stride,
                width,
                height,
                copy.rects(),
            )?;
            self.banded = Some(page);
            Some(band_page)
        }

        /// The page [`band_page`](Self::band_page) gave holds the frame:
        /// the table moves the UI there at the end of the frame, paced as
        /// the frames [`present_rects`](Self::present_rects) flips.
        fn band_page_done(&mut self, rects: &[Rect]) {
            let Some(page) = self.banded.take() else {
                return;
            };
            if let Some(flip) = &mut self.flip {
                flip.presented(page, rects);
            }
            if compositor::pages_in_use() {
                compositor::show_page(page);
            }
            // shown at a blank, and the next frame waits for it
            self.synced = true;
            self.pace(true, std::time::Duration::ZERO);
        }

        fn synced(&self) -> bool {
            self.synced
        }

        /// With two pages while the core applies the tables (the frames
        /// paced on the refreshes, P1080-5): one `FBIO_WAITFORVSYNC`. The
        /// main loop's frames that change nothing (an animation's frames
        /// between two of its steps: an infinite storyboard steps every
        /// second refresh) end on a refresh, as ES's swap with `VSync`
        /// does, and the next frame starts on one: without it they waited
        /// a frame period from their own start, so a step came a frame's
        /// time late and missed its refresh. The next frame's own time,
        /// for its pacing, starts at the end of the wait
        /// ([`pacing::Pacer::refreshed`]): the frames that changed nothing
        /// before it are not its work.
        fn wait_refresh(&mut self) -> bool {
            #[cfg(feature = "perf-stats")]
            if perf_stats::off("refresh") {
                return false;
            }
            if !self.vsync || self.flip.is_none() || !compositor::pages_in_use() {
                return false;
            }
            #[cfg(feature = "perf-stats")]
            let start = std::time::Instant::now();
            if fb::wait_for_vsync(&self.fd, 0).is_err() {
                return false;
            }
            self.pacer.refreshed(self.clock.elapsed());
            #[cfg(feature = "perf-stats")]
            perf_stats::add_spent(Timer::Vsync, || start.elapsed());
            true
        }

        /// What the pacing measured ([`pacing::Pacer::take_measured`]).
        fn frame_time(&mut self) -> Option<(std::time::Duration, std::time::Duration)> {
            self.pacer.take_measured()
        }

        /// With two pages, while the core applies the tables and Main shows
        /// the framebuffer (P1080-6, [`HalfPages::eligible`]).
        fn half_frames(&self) -> bool {
            self.half.as_ref().is_some_and(|half| {
                self.flip
                    .as_ref()
                    .is_some_and(|flip| half.eligible(flip, compositor::pages_in_use()))
            })
        }

        /// With the UI window covering the whole output
        /// ([`compositor::half_border`]).
        fn half_border(&self) -> bool {
            self.half.is_some() && compositor::half_border()
        }

        /// With two pages and the video layer free
        /// ([`compositor::background_possible`]).
        fn background_layer(&self) -> bool {
            self.half.is_some() && compositor::background_possible()
        }

        /// In the video layer ([`compositor::show_background`]).
        fn show_background(
            &mut self,
            quad: &crate::core::renderer::BackgroundQuad<'_>,
            upload: bool,
        ) -> bool {
            compositor::show_background(quad, upload)
        }

        /// Its picture made now ([`compositor::prepare_background`]).
        fn prepare_background(&mut self, quad: &crate::core::renderer::BackgroundQuad<'_>) {
            compositor::prepare_background(quad);
        }

        /// In the background layer and layer 2 ([`compositor::show_pair`]).
        fn show_pair(
            &mut self,
            lower: &crate::core::renderer::BackgroundQuad<'_>,
            upper: &crate::core::renderer::BackgroundQuad<'_>,
        ) -> bool {
            compositor::show_pair(lower, upper)
        }

        /// [`compositor::picture_motion`].
        fn picture_motion(&mut self) {
            compositor::picture_motion();
        }

        /// [`compositor::picture_at_rest`].
        fn picture_at_rest(&mut self, quad: Option<&crate::core::renderer::BackgroundQuad<'_>>) {
            compositor::picture_at_rest(quad);
        }

        /// With two pages, the screen the whole framebuffer and the video
        /// layer free ([`compositor::page_possible`]).
        fn page_layer(&self) -> bool {
            self.half.is_some() && compositor::page_possible()
        }

        fn page_free(&mut self) -> bool {
            compositor::page_free()
        }

        /// The background layer's ([`compositor::page_format`]).
        fn page_format(&mut self) -> crate::core::renderer::software::page::PageFormat {
            compositor::page_format()
        }

        /// Into the background layer's buffer ([`compositor::upload_page`]).
        fn upload_page(&mut self, page: crate::core::renderer::software::page::PageImage) -> bool {
            compositor::upload_page(page)
        }

        /// In the background layer ([`compositor::show_camera_page`]).
        fn show_page(&mut self, id: u64, x: i32, y: i32) -> bool {
            compositor::show_camera_page(id, x, y)
        }

        /// The background layer's slots ([`compositor::page_slots`]).
        fn page_slots(&mut self) -> usize {
            compositor::page_slots()
        }

        fn page_held(&mut self, id: u64) -> bool {
            compositor::page_held(id)
        }

        /// Into a slot of the background layer
        /// ([`compositor::write_page_rows`]).
        fn write_page_rows(
            &mut self,
            id: u64,
            width: u32,
            height: u32,
            top: u32,
            rows: crate::core::renderer::software::page::PageRows<'_>,
        ) -> bool {
            compositor::write_page_rows(id, width, height, top, rows)
        }

        fn drop_page(&mut self, id: u64) {
            compositor::drop_page(id);
        }

        /// The sprite layer's ([`compositor::sprite_window`], ABI 1.6),
        /// with the two pages only.
        fn sprite_window(&mut self) -> Option<compositor::SpriteWindow> {
            self.half.as_ref()?;
            compositor::sprite_window()
        }

        fn upload_sprite_source(
            &mut self,
            source: &crate::core::renderer::software::sprite::SpriteSource,
        ) -> bool {
            compositor::upload_sprite_source(source)
        }

        fn sprite_source_held(&mut self, id: u64) -> bool {
            compositor::sprite_source_held(id)
        }

        fn drop_sprite_source(&mut self, id: u64) {
            compositor::drop_sprite_source(id);
        }

        /// In the sprite layer ([`compositor::show_sprites`]).
        fn show_sprites(&mut self, sprites: &[(u64, compositor::abi::Sprite)]) -> bool {
            compositor::show_sprites(sprites)
        }

        /// [`HalfPages::present`] into the two pages, the table showing
        /// the page at the end of the frame (as `place` says: inside the
        /// border's window, over its color, if any, scaled 2x along the axes
        /// it halves, or scaled into a screen margin's window), paced as a
        /// full-size flip (P1080-5).
        fn present_half(
            &mut self,
            frame: &[u32],
            width: i32,
            height: i32,
            rects: &[Rect],
            place: crate::core::renderer::HalfPlace,
        ) -> bool {
            self.finish_raster(false);
            // (a frame of the CPU's goes into a page)
            if let Some(half) = &mut self.half {
                half.drawn_lost();
            }
            let (Some(flip), Some(half)) = (&mut self.flip, &mut self.half) else {
                return false;
            };
            if !compositor::pages_in_use() {
                return false;
            }
            #[cfg(feature = "perf-stats")]
            let start = std::time::Instant::now();
            let size = self.blitter.memory_size();
            let pages = visible(&mut self.map, self.origin, 2 * size);
            let mut flip_wait = std::time::Duration::ZERO;
            let shown = half.present(
                flip,
                &mut CoreFlip { fd: &self.fd },
                pages,
                (frame, width, height, rects),
                &mut |page| compositor::show_half_page(page, place),
                &mut flip_wait,
            );
            // (declined: the full-size present that follows paces)
            if shown {
                self.pace(true, flip_wait);
            }
            #[cfg(feature = "perf-stats")]
            perf_stats::add_spent(Timer::Blit, || start.elapsed());
            // shown at a blank, and the next frame waits for it
            self.synced |= shown;
            shown
        }

        /// The core's rasterizer, with the two pages
        /// ([`compositor::raster_ready`]).
        fn raster_frames(&mut self) -> bool {
            self.half.is_some() && self.flip.is_some() && compositor::raster_ready()
        }

        /// The frame given to the core's rasterizer last, if it is not
        /// shown yet: waited for and shown ([`FbSurface::finish_raster`]),
        /// as the next motion frame would show it. The frame after the
        /// pause is not paced against it (P1080-5): the pause is not its
        /// work, which would count it slow and raise the pace.
        fn raster_shown(&mut self) {
            self.finish_raster(true);
            self.pacer.reset();
        }

        /// The core's AFFINE op ([`compositor::raster_turned`]).
        fn raster_turned(&mut self) -> bool {
            compositor::raster_turned()
        }

        /// The part of the next frame its page misses
        /// ([`HalfPages::drawn_area`]).
        fn raster_area(
            &mut self,
            changed: Option<Rect>,
            size: (i32, i32),
            place: crate::core::renderer::HalfPlace,
        ) -> Option<Rect> {
            self.half.as_mut()?.drawn_area(changed, size, place)
        }

        fn raster_lookup(
            &mut self,
            key: crate::core::renderer::raster::RasterKey,
        ) -> Option<crate::core::renderer::raster::RasterTexture> {
            compositor::raster_lookup(key)
        }

        fn raster_texture(
            &mut self,
            key: crate::core::renderer::raster::RasterKey,
            texels: crate::core::renderer::raster::RasterTexels<'_>,
        ) -> Option<crate::core::renderer::raster::RasterTexture> {
            compositor::raster_texture(key, texels)
        }

        /// The rasterizer starts drawing `frame` into the page the core
        /// does not show ([`compositor::raster_start`]) and the frame
        /// returns: the next frame's list, translation and uploads go on
        /// while the core draws. The frame before, if the core drew one, is
        /// shown first ([`FbSurface::finish_raster`]), as
        /// [`present_half`](Self::present_half) shows a copied frame; this
        /// one is shown when the next frame is presented (or left in its
        /// page when the CPU's frame comes next).
        fn present_half_raster(
            &mut self,
            frame: &crate::core::renderer::raster::RasterFrame<'_>,
            place: crate::core::renderer::HalfPlace,
        ) -> bool {
            self.finish_raster(true);
            let Some(flip) = &mut self.flip else {
                return false;
            };
            if self.half.is_none() || !compositor::pages_in_use() {
                return false;
            }
            #[cfg(feature = "perf-stats")]
            let start = std::time::Instant::now();
            let mut flip_wait = std::time::Duration::ZERO;
            let page =
                HalfPages::page_for_drawn(flip, &mut CoreFlip { fd: &self.fd }, &mut flip_wait);
            let Some(half) = self.half.as_mut() else {
                return false;
            };
            // a part of the frame goes only into the page that holds the
            // rest ([`HalfPages::drawn_area`])
            let whole = frame.area == Rect::new(0, 0, frame.width, frame.height);
            let page = page.filter(|&p| whole || half.drawn_planned(p));
            let started = page.and_then(|page| compositor::raster_start(frame, page));
            match (page, started) {
                (Some(page), Some(_)) => {
                    half.drawn_started(page, (frame.width, frame.height), place);
                }
                _ => half.drawn_lost(),
            }
            #[cfg(feature = "perf-stats")]
            perf_stats::add_spent(Timer::Blit, || start.elapsed().saturating_sub(flip_wait));
            let (Some(page), Some(capped)) = (page, started) else {
                return false;
            };
            self.raster = Some(RasterPending {
                page,
                place,
                size: (frame.width, frame.height),
                flip_wait,
            });
            // a motion's first frame, drawn under the full-size page (the
            // rate cap's), is finished at once: the next frame's work
            // beside it made the scanout of the 1080p page lose up to 122
            // lines on the board
            if capped {
                self.finish_raster(true);
            }
            // shown at a blank, and the next frame waits for it
            self.synced = true;
            true
        }
    }

    pub(super) fn create(config: &VideoConfig) -> Result<Platform, String> {
        let path = if config.fb_device.is_empty() {
            "/dev/fb0"
        } else {
            config.fb_device.as_str()
        };
        log::info!("Creating window...");
        let fd = open(path).map_err(|e| format!("Error opening {path}: {e}"))?;
        let (var, fix) = fb::get_var_screeninfo(&fd)
            .and_then(|var| Ok((var, fb::get_fix_screeninfo(&fd)?)))
            .map_err(|e| format!("Error reading the mode of {path}: {e}"))?;
        let field = |b: FbBitfield| super::Bitfield::new(b.offset, b.length);
        let format = PixelFormat {
            bits_per_pixel: var.bits_per_pixel,
            red: field(var.red),
            green: field(var.green),
            blue: field(var.blue),
            transp: field(var.transp),
        };
        // MiSTer's menu core with two UI pages (P1080-1): the driver's mode
        // has twice the rows Main set, the visible size is one page
        // (or Main's mode, while the doubled one could not be undone)
        let page_mode = compositor::page_mode()
            .or_else(|| fb_pages::kept_mode().map(|m| (m.width, m.height)))
            .filter(|&(w, h)| w <= var.xres && h <= var.yres);
        let (xres, yres) = page_mode.unwrap_or((var.xres, var.yres));
        // MiSTer's CRT output at 15 kHz: laid out with twice the rows (the
        // window is the framebuffer's, whatever `WindowWidth/Height` say)
        let line_pairs = page_mode.is_none() && crate::app::mister::crt::line_pairs();
        let paired;
        let (layout, mode_height) = if line_pairs {
            log::info!(
                "CRT output: the screen laid out at {xres}x{}, rows paired",
                yres * 2
            );
            paired = VideoConfig {
                window_width: 0,
                window_height: 0,
                ..config.clone()
            };
            (&paired, yres * 2)
        } else {
            (config, yres)
        };
        let geometry = geometry_for(layout, xres as i32, mode_height as i32);
        let placement = Placement {
            fb_width: xres as i32,
            fb_height: yres as i32,
            window_width: geometry.window_width,
            window_height: geometry.window_height,
            screen_offset_x: geometry.screen_offset_x,
            screen_offset_y: geometry.screen_offset_y,
            screen_rotate: geometry.screen_rotate,
            line_pairs,
        };
        let mut blitter = Blitter::new(format, fix.line_length as usize, placement)?;
        // MiSTer: where the FPGA compositor finds the screen in the
        // framebuffer (nothing without its menu core)
        compositor::set_display(compositor::Display {
            fb_width: xres,
            fb_height: yres,
            offset_x: geometry.screen_offset_x,
            offset_y: geometry.screen_offset_y,
            rotate: geometry.screen_rotate,
            alpha: blitter.passes_alpha(),
        });

        let map_len = if fix.smem_len > 0 {
            fix.smem_len as usize
        } else {
            fix.line_length as usize * var.yres_virtual.max(var.yres) as usize
        };
        let origin =
            var.yoffset as usize * fix.line_length as usize + var.xoffset as usize * format.bytes();
        let page_size = blitter.memory_size();
        if origin + page_size > map_len {
            return Err(format!(
                "{path}: visible area outside of the framebuffer memory"
            ));
        }
        // the two pages: write-combined like the first (the driver maps
        // all of `smem_len`), the frames copied as is (the explicit UI
        // layer reads the renderer's layout), flipped at the blanks
        // (`smem_start` is a `c_ulong`: 32 bits on the DE10-Nano)
        #[allow(clippy::unnecessary_cast)]
        let base = u32::try_from(fix.smem_start as u64 + origin as u64).ok();
        let mut two_pages = page_mode.is_some()
            && config.vsync
            && blitter.passes_alpha()
            && base.is_some()
            && origin + 2 * page_size <= map_len;
        let mut map = match DeviceMap::map(&fd, map_len, 0, true) {
            Ok(map) => map,
            Err(e) if two_pages => {
                log::warn!("{path}: cannot map two UI pages ({e}), one page");
                two_pages = false;
                DeviceMap::map(&fd, origin + page_size, 0, true)
                    .map_err(|e| format!("Error mapping {path}: {e}"))?
            }
            Err(e) => return Err(format!("Error mapping {path}: {e}")),
        };
        log::info!(
            "Framebuffer {path}: {}x{} {} bpp (R{}:{} G{}:{} B{}:{}), window {}x{}, screen {}x{}",
            xres,
            yres,
            var.bits_per_pixel,
            var.red.offset,
            var.red.length,
            var.green.offset,
            var.green.length,
            var.blue.offset,
            var.blue.length,
            geometry.window_width,
            geometry.window_height,
            geometry.screen_width,
            geometry.screen_height
        );

        // MiSTer: the screen owner holds the console in graphics mode; a
        // guard of our own would restore, when the display closes, the
        // mode it saw when it opened (`KD_TEXT` after a failed first
        // acquisition), possibly while the owner has two pages on
        let console = if super::takes_console() {
            ConsoleGuard::new()
        } else {
            None
        };
        // the UI layer on page 0 (where it is), then flipped
        let two_pages = two_pages
            && base.is_some_and(|base| {
                compositor::use_pages(compositor::UiPages {
                    base,
                    page_bytes: page_size as u32,
                    stride: fix.line_length,
                })
            });
        if page_mode.is_some() && !two_pages {
            log::warn!("{path}: one UI page, drawn while it is on screen");
            // Main's mode back before page 0 is drawn (nothing uses page 1)
            fb_pages::decline_pages();
        }
        // Black outside the screen area (offsets, smaller screen).
        blitter.clear(visible(&mut map, origin, page_size));
        if two_pages {
            blitter.clear(visible(&mut map, origin + page_size, page_size));
        }
        let surface = FbSurface {
            blitter,
            fd,
            map,
            origin,
            vsync: config.vsync,
            waits: VsyncWaits::default(),
            synced: false,
            flip: two_pages.then(PageFlip::default),
            pacer: pacing::Pacer::default(),
            clock: std::time::Instant::now(),
            half: two_pages
                .then(|| HalfPages::new(format, fix.line_length as usize, &placement))
                .flatten(),
            banded: None,
            raster: None,
            _console: console,
        };
        log::info!("Created window successfully.");

        Ok(Platform {
            geometry,
            backend: Box::new(SoftwareBackend::new(
                geometry.screen_width,
                geometry.screen_height,
                Box::new(surface),
            )),
            // Batocera (I8): the mice and touch screens move a pointer in
            // the window
            events: Box::new(EvdevEventSource::new(EvdevOptions {
                pointer_area: Some((geometry.window_width, geometry.window_height)),
                ..EvdevOptions::default()
            })),
            refresh_rate: refresh_rate(&ModeTimings {
                pixclock: var.pixclock,
                xres,
                left_margin: var.left_margin,
                right_margin: var.right_margin,
                hsync_len: var.hsync_len,
                yres,
                upper_margin: var.upper_margin,
                lower_margin: var.lower_margin,
                vsync_len: var.vsync_len,
                vmode: var.vmode,
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame where each pixel encodes its coordinates.
    fn frame(w: i32, h: i32) -> Vec<u32> {
        (0..h)
            .flat_map(|y| (0..w).map(move |x| 0xFF00_0000 | (x as u32) << 8 | y as u32))
            .collect()
    }

    fn placement(fb: (i32, i32), window: (i32, i32), offset: (i32, i32), rotate: i32) -> Placement {
        Placement {
            fb_width: fb.0,
            fb_height: fb.1,
            window_width: window.0,
            window_height: window.1,
            screen_offset_x: offset.0,
            screen_offset_y: offset.1,
            screen_rotate: rotate,
            line_pairs: false,
        }
    }

    /// The core of the page flip tests: applies the table after
    /// `applied_after` waits for the blank (`None`: never); `hidden`: Main
    /// does not show the framebuffer.
    #[derive(Default)]
    struct FakeCore {
        applied_after: Option<u32>,
        hidden: bool,
        waits: u32,
        settles: u32,
    }

    impl FlipCore for FakeCore {
        fn state(&mut self) -> CoreState {
            CoreState {
                shown: !self.hidden,
                applied: self.applied_after.is_some_and(|n| self.waits >= n),
                frame: self.waits,
            }
        }

        fn wait_vsync(&mut self) {
            self.waits += 1;
        }

        fn settle(&mut self) {
            self.settles += 1;
        }
    }

    impl FakeCore {
        fn applying() -> Self {
            Self {
                applied_after: Some(0),
                ..Self::default()
            }
        }
    }

    fn sorted(r: &DirtyRects) -> Vec<Rect> {
        let mut v = r.rects().to_vec();
        v.sort_by_key(|r| (r.x, r.y, r.w, r.h));
        v
    }

    #[test]
    fn pages_alternate_and_get_what_they_missed() {
        let screen = Rect::new(0, 0, 100, 100);
        let r = |i: i32| Rect::new(i * 20, i * 20, 5, 5);
        let mut f = PageFlip::default();
        let mut core = FakeCore::applying();
        // page 0 is on screen at first; both pages get the whole frame once
        assert_eq!(
            f.next(&mut core),
            NextPage::Flip {
                page: 1,
                waited: false
            }
        );
        assert_eq!(sorted(&f.plan(1, &[r(0)], screen)), [screen]);
        f.presented(1, &[r(0)]);
        assert_eq!(
            f.next(&mut core),
            NextPage::Flip {
                page: 0,
                waited: false
            }
        );
        assert_eq!(sorted(&f.plan(0, &[r(1)], screen)), [screen]);
        f.presented(0, &[r(1)]);
        // then this frame's rectangles and the previous frame's
        assert_eq!(
            f.next(&mut core),
            NextPage::Flip {
                page: 1,
                waited: false
            }
        );
        assert_eq!(sorted(&f.plan(1, &[r(2)], screen)), [r(1), r(2)]);
        f.presented(1, &[r(2)]);
        assert_eq!(
            f.next(&mut core),
            NextPage::Flip {
                page: 0,
                waited: false
            }
        );
        assert_eq!(
            sorted(&f.plan(0, &[r(3), r(4)], screen)),
            [r(2), r(3), r(4)]
        );
        f.presented(0, &[r(3), r(4)]);
        // overlapping ones are copied once (merged)
        let band = Rect::new(0, 50, 100, 20);
        assert_eq!(sorted(&f.plan(1, &[band], screen)), [band, r(4)]);
        assert_eq!(core.waits, 0);
    }

    #[test]
    fn a_frame_waits_only_while_the_core_still_reads_its_page() {
        let mut f = PageFlip::default();
        // applied at the next blank
        let mut core = FakeCore {
            applied_after: Some(1),
            ..FakeCore::default()
        };
        assert_eq!(
            f.next(&mut core),
            NextPage::Flip {
                page: 1,
                waited: true
            }
        );
        assert_eq!((core.waits, core.settles), (1, 0));
        // the status block written a moment after the blank
        let mut core = FakeCore {
            applied_after: Some(2),
            ..FakeCore::default()
        };
        assert_eq!(
            f.next(&mut core),
            NextPage::Flip {
                page: 1,
                waited: true
            }
        );
        assert_eq!((core.waits, core.settles), (2, FLIP_CHECKS));
    }

    #[test]
    fn a_core_that_applies_no_table_gets_frames_on_page_0() {
        let screen = Rect::new(0, 0, 100, 100);
        let r = |i: i32| Rect::new(i * 20, i * 20, 5, 5);
        let mut f = PageFlip::default();
        let mut core = FakeCore::applying();
        for i in 0..3 {
            let NextPage::Flip { page, .. } = f.next(&mut core) else {
                panic!()
            };
            f.presented(page, &[r(i)]);
        }
        // page 1 shown last; Main hides the framebuffer: no table applies
        assert_eq!(f.front, 1);
        core.applied_after = None;
        assert_eq!(f.next(&mut core), NextPage::Single);
        assert_eq!(core.waits, FLIP_WAITS);
        assert_eq!(core.settles, FLIP_WAITS * FLIP_CHECKS);
        // page 0 last got the frame before: this frame's and the last one's
        assert_eq!(sorted(&f.plan(0, &[r(4)], screen)), [r(2), r(4)]);
        f.presented(0, &[r(4)]);
        // no more waits while stalled; page 0 only gets its frame's changes
        assert_eq!(f.next(&mut core), NextPage::Single);
        assert_eq!(core.waits, FLIP_WAITS);
        assert_eq!(sorted(&f.plan(0, &[r(0)], screen)), [r(0)]);
        f.presented(0, &[r(0)]);
        // the core applies again: page 1 missed two frames, copied whole
        core.applied_after = Some(0);
        assert_eq!(
            f.next(&mut core),
            NextPage::Flip {
                page: 1,
                waited: false
            }
        );
        assert_eq!(sorted(&f.plan(1, &[r(1)], screen)), [screen]);
    }

    /// Main shows its OSD (F12): its menu background may be in its buffers
    /// 1 and 2, over page 1. Frames go to page 0 at once, without waiting
    /// for blanks, also when it happens during a wait.
    #[test]
    fn frames_go_to_page_0_while_main_hides_the_framebuffer() {
        let mut f = PageFlip::default();
        let mut core = FakeCore {
            applied_after: Some(0),
            hidden: true,
            ..FakeCore::default()
        };
        // page 1 is the next one, and the table was applied: still page 0
        assert_eq!(f.next(&mut core), NextPage::Single);
        assert_eq!((core.waits, core.settles), (0, 0));
        f.presented(0, &[]);
        // hidden while waiting for the core to leave page 1
        f.presented(1, &[]);
        struct HidesAtBlank(FakeCore);
        impl FlipCore for HidesAtBlank {
            fn state(&mut self) -> CoreState {
                self.0.state()
            }
            fn wait_vsync(&mut self) {
                self.0.wait_vsync();
                self.0.hidden = true;
            }
            fn settle(&mut self) {
                self.0.settle();
            }
        }
        let mut core = HidesAtBlank(FakeCore::default());
        assert_eq!(f.next(&mut core), NextPage::Single);
        assert_eq!((core.0.waits, core.0.settles), (1, 0));
        // not counted as a stall: shown again, the next frame flips
        let mut core = FakeCore::applying();
        assert_eq!(
            f.next(&mut core),
            NextPage::Flip {
                page: 0,
                waited: false
            }
        );
    }

    /// The pacing's hold (P1080-5): blanks until the counter reaches the
    /// frame, at most the most refreshes paced, none while Main hides the
    /// framebuffer.
    #[test]
    fn the_pacing_waits_for_its_frame() {
        let mut core = FakeCore::default();
        wait_for_frame(&mut core, 3);
        assert_eq!(core.waits, 3);
        wait_for_frame(&mut core, 3);
        assert_eq!(core.waits, 3);
        let mut core = FakeCore::default();
        wait_for_frame(&mut core, 1000);
        assert_eq!(core.waits, pacing::MAX_REFRESHES);
        let mut core = FakeCore {
            hidden: true,
            ..FakeCore::default()
        };
        wait_for_frame(&mut core, 3);
        assert_eq!(core.waits, 0);
    }

    /// A core that reads one page and moves to the page of the last table
    /// at a blank, only when it applies tables: the page a frame is copied
    /// into is never the one it reads, whatever the frames' timing, the
    /// blanks, Main hiding the framebuffer or the core not applying tables.
    #[test]
    fn a_frame_never_goes_to_the_page_the_core_reads() {
        struct ScanningCore {
            reading: usize,
            published: usize,
            shown: bool,
            accepts: bool,
        }
        impl FlipCore for ScanningCore {
            fn state(&mut self) -> CoreState {
                CoreState {
                    shown: self.shown,
                    applied: self.reading == self.published,
                    frame: 0,
                }
            }
            fn wait_vsync(&mut self) {
                if self.shown && self.accepts {
                    self.reading = self.published;
                }
            }
            fn settle(&mut self) {}
        }
        let mut seed = 0x0bad_cafeu32;
        let mut rand = move |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 8) % n
        };
        let mut core = ScanningCore {
            reading: 0,
            published: 0,
            shown: true,
            accepts: true,
        };
        let mut f = PageFlip::default();
        let (mut flips, mut singles) = (0, 0);
        for step in 0..5000 {
            // Main hides the framebuffer now and then, the core stops
            // applying tables now and then (a rejected table)
            core.shown = (step / 97) % 7 != 6;
            core.accepts = (step / 61) % 9 != 8;
            // blanks between two frames: none (a short frame) to several
            for _ in 0..rand(3) {
                core.wait_vsync();
            }
            match f.next(&mut core) {
                NextPage::Flip { page, .. } => {
                    assert_ne!(page, core.reading, "frame {step} into the page read");
                    flips += 1;
                    f.presented(page, &[]);
                    core.published = page;
                }
                NextPage::Single => {
                    singles += 1;
                    f.presented(0, &[]);
                    core.published = 0;
                }
            }
        }
        assert!(
            flips > 3000 && singles > 100,
            "{flips} flips, {singles} singles"
        );
    }

    /// Whatever the frames change, the page the core shows after each
    /// present holds exactly what the single framebuffer held before
    /// (P1080-1 changes no pixel), with screen offsets and rotations.
    #[test]
    fn the_page_on_screen_holds_what_one_page_held() {
        let mut seed = 0x1234_5678u32;
        let mut rand = move |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 8) % n
        };
        for rotate in 0..4 {
            let (sw, sh) = (24, 16);
            let window = if rotate % 2 == 1 { (18, 26) } else { (26, 18) };
            let pl = placement(window, window, (1, 2), rotate);
            let line = window.0 as usize * 4 + 8;
            let mut one = Blitter::new(PixelFormat::XRGB8888, line, pl).unwrap();
            let mut two = Blitter::new(PixelFormat::XRGB8888, line, pl).unwrap();
            let size = one.memory_size();
            let mut single = vec![0u8; size];
            let mut pages = vec![0u8; 2 * size];
            one.clear(&mut single);
            two.clear(&mut pages[..size]);
            two.clear(&mut pages[size..]);
            let mut frame = vec![0xFF00_0000u32; (sw * sh) as usize];
            let screen = Rect::new(0, 0, sw, sh);
            let mut f = PageFlip::default();
            let mut core = FakeCore::applying();
            for step in 0..200 {
                // some rectangles change
                let n = 1 + rand(3);
                let rects: Vec<Rect> = (0..n)
                    .map(|_| {
                        let (x, y) = (rand(sw as u32) as i32, rand(sh as u32) as i32);
                        let (w, h) = (1 + rand(8) as i32, 1 + rand(6) as i32);
                        Rect::new(x, y, w, h).intersect(&screen)
                    })
                    .collect();
                for r in &rects {
                    for y in r.y..r.y + r.h {
                        for x in r.x..r.x + r.w {
                            frame[(y * sw + x) as usize] = 0xFF00_0000 | rand(0x100_0000);
                        }
                    }
                }
                for &r in &rects {
                    one.blit(&frame, sw, sh, r, &mut single);
                }
                // now and then the core stalls for a few frames
                core.applied_after = if (step / 17) % 5 == 4 { None } else { Some(0) };
                let page = match f.next(&mut core) {
                    NextPage::Flip { page, .. } => page,
                    NextPage::Single => 0,
                };
                let copy = f.plan(page, &rects, screen);
                let dst = &mut pages[page * size..(page + 1) * size];
                for &r in copy.rects() {
                    two.blit(&frame, sw, sh, r, dst);
                }
                f.presented(page, &rects);
                assert_eq!(
                    &pages[page * size..(page + 1) * size],
                    &single[..],
                    "rotate {rotate}, frame {step}"
                );
            }
        }
    }

    fn px32(mem: &[u8], line: usize, x: i32, y: i32) -> u32 {
        let i = y as usize * line + x as usize * 4;
        u32::from_ne_bytes(mem[i..i + 4].try_into().unwrap())
    }

    fn convert(format: PixelFormat, p: u32) -> Vec<u8> {
        let mut b =
            Blitter::new(format, format.bytes(), placement((1, 1), (1, 1), (0, 0), 0)).unwrap();
        let mut mem = vec![0u8; format.bytes()];
        b.blit(&[p], 1, 1, Rect::new(0, 0, 1, 1), &mut mem);
        mem
    }

    #[test]
    fn pixel_formats() {
        let p = 0xFF12_3456;
        assert_eq!(
            convert(PixelFormat::XRGB8888, p),
            0xFF12_3456u32.to_ne_bytes()
        );
        assert_eq!(
            convert(PixelFormat::ARGB8888, p),
            0xFF12_3456u32.to_ne_bytes()
        );
        // MiSTer's layout: bytes R G B A.
        assert_eq!(convert(PixelFormat::ABGR8888, p), [0x12, 0x34, 0x56, 0xFF]);
        assert_eq!(
            convert(PixelFormat::RGBA8888, p),
            0x1234_56FFu32.to_ne_bytes()
        );
        // BGRA in memory without alpha channel (X at 24).
        let xbgr = PixelFormat {
            transp: Bitfield::new(0, 0),
            ..PixelFormat::ABGR8888
        };
        assert_eq!(&convert(xbgr, p)[..3], [0x12, 0x34, 0x56]);
        // Red at bit 8, blue at bit 24: bytes X R G B on little-endian.
        let bgrx = PixelFormat::new32(8, 16, 24, Bitfield::new(0, 0));
        assert_eq!(convert(bgrx, p), 0x5634_1200u32.to_ne_bytes());
        // 0x12 >> 3 = 2, 0x34 >> 2 = 13, 0x56 >> 3 = 10
        assert_eq!(
            convert(PixelFormat::RGB565, p),
            (2u16 << 11 | 13 << 5 | 10).to_ne_bytes()
        );
        assert_eq!(
            convert(PixelFormat::RGB565, 0xFFFF_FFFF),
            0xFFFFu16.to_ne_bytes()
        );
        // 0x34 >> 3 = 6
        assert_eq!(
            convert(PixelFormat::ARGB1555, p),
            (0x8000u16 | 2 << 10 | 6 << 5 | 10).to_ne_bytes()
        );
        assert_eq!(convert(PixelFormat::RGB888, p), [0x56, 0x34, 0x12]);
    }

    /// A frame's bands go into the page the core left, without a wait:
    /// none while the core has not applied the last table or Main hides
    /// the framebuffer (the frame then waits after it is drawn).
    #[test]
    fn a_page_is_ready_for_the_bands_only_once_the_core_left_it() {
        let mut f = PageFlip::default();
        let mut core = FakeCore::applying();
        assert_eq!(f.ready(&mut core), Some(1));
        f.presented(1, &[]);
        assert_eq!(f.ready(&mut core), Some(0));
        let mut late = FakeCore {
            applied_after: Some(1),
            ..FakeCore::default()
        };
        assert_eq!(f.ready(&mut late), None);
        assert_eq!(late.waits, 0, "no wait");
        let mut hidden = FakeCore {
            hidden: true,
            ..FakeCore::applying()
        };
        assert_eq!(f.ready(&mut hidden), None);
        assert!(f.hidden);
        // a stalled core applying again: the pages are back
        f.stalled = true;
        assert_eq!(f.ready(&mut core), Some(0));
        assert!(!f.stalled && !f.hidden);
    }

    /// The pixels of a 32-bit framebuffer, row by row.
    fn pixels(dst: &[u8]) -> Vec<u32> {
        dst.as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect()
    }

    /// A frame whose rows have blue `10 * y` and green `x`.
    fn rows_frame(w: u32, h: u32) -> Vec<u32> {
        (0..h)
            .flat_map(|y| (0..w).map(move |x| 0xFF00_0000 | (x << 8) | (10 * y)))
            .collect()
    }

    /// MiSTer's 15 kHz CRT output: a window of twice the framebuffer's
    /// rows, each framebuffer row the average of two.
    #[test]
    fn line_pairs_average_two_window_rows() {
        let p = Placement {
            line_pairs: true,
            ..placement((4, 2), (4, 4), (0, 0), 0)
        };
        let mut b = Blitter::new(PixelFormat::XRGB8888, 16, p).unwrap();
        let f = rows_frame(4, 4);
        let mut dst = vec![0x11u8; 32];
        b.blit(&f, 4, 4, Rect::new(0, 0, 4, 4), &mut dst);
        let px = pixels(&dst);
        // rows 0 and 1 (blue 0 and 10), rows 2 and 3 (20 and 30)
        assert_eq!(px[0], 0xFF00_0005);
        assert_eq!(px[3], 0xFF00_0305);
        assert_eq!(px[4], 0xFF00_0019);
        assert_eq!(px[7], 0xFF00_0319);
        assert!(b.plain_origin(4, 4).is_none());

        // one dirty row: its framebuffer row only, its columns only
        let mut dst = vec![0x11u8; 32];
        b.blit(&f, 4, 4, Rect::new(1, 1, 2, 1), &mut dst);
        let px = pixels(&dst);
        assert_eq!(px[0], 0x1111_1111);
        assert_eq!(&px[1..3], [0xFF00_0105, 0xFF00_0205]);
        assert_eq!(px[3], 0x1111_1111);
        assert!(px[4..].iter().all(|&p| p == 0x1111_1111));
    }

    #[test]
    fn line_pairs_follow_the_rotation_and_the_offsets() {
        // turned half a turn: window row 0 is frame row 3, reversed
        let p = Placement {
            line_pairs: true,
            ..placement((4, 2), (4, 4), (0, 0), 2)
        };
        let mut b = Blitter::new(PixelFormat::XRGB8888, 16, p).unwrap();
        let mut dst = vec![0u8; 32];
        b.blit(&rows_frame(4, 4), 4, 4, Rect::new(0, 0, 4, 4), &mut dst);
        let px = pixels(&dst);
        assert_eq!(px[0], 0xFF00_0319);
        assert_eq!(px[7], 0xFF00_0005);

        // a 4x2 screen one row down: the rows outside it are black
        let p = Placement {
            line_pairs: true,
            ..placement((4, 2), (4, 4), (0, 1), 0)
        };
        let mut b = Blitter::new(PixelFormat::XRGB8888, 16, p).unwrap();
        let mut dst = vec![0u8; 32];
        b.blit(&rows_frame(4, 2), 4, 2, Rect::new(0, 0, 4, 2), &mut dst);
        let px = pixels(&dst);
        // black and row 0, row 1 (blue 10) and black
        assert_eq!(px[0], 0xFF00_0000);
        assert_eq!(px[4], 0xFF00_0005);
    }

    #[test]
    fn the_average_rounds_each_channel_down() {
        assert_eq!(average(0xFF00_0000, 0xFF00_0001), 0xFF00_0000);
        assert_eq!(average(0xFFFF_FFFF, 0xFF00_0000), 0xFF7F_7F7F);
        assert_eq!(average(0xFF10_2030, 0xFF30_2010), 0xFF20_2020);
    }

    /// The frame is copied as is only at 32 bits passed through, without
    /// rotation or screen effect, inside the window.
    #[test]
    fn plain_origin_of_the_frame() {
        let line = 120 * 4;
        let at = |format: PixelFormat, p: Placement, w: i32, h: i32| {
            Blitter::new(format, line, p).unwrap().plain_origin(w, h)
        };
        let p = placement((120, 80), (120, 80), (0, 0), 0);
        assert_eq!(at(PixelFormat::XRGB8888, p, 120, 80), Some((0, 120)));
        assert_eq!(at(PixelFormat::ARGB8888, p, 120, 80), Some((0, 120)));
        let p = placement((120, 80), (110, 80), (7, 3), 0);
        assert_eq!(
            at(PixelFormat::XRGB8888, p, 100, 70),
            Some((3 * line + 7 * 4, 120))
        );
        // past the window, turned, converted
        assert_eq!(at(PixelFormat::XRGB8888, p, 104, 70), None);
        assert_eq!(at(PixelFormat::XRGB8888, p, 100, 78), None);
        let p = placement((120, 80), (120, 80), (0, 0), 2);
        assert_eq!(at(PixelFormat::XRGB8888, p, 120, 80), None);
        let p = placement((120, 80), (120, 80), (0, 0), 0);
        assert_eq!(at(PixelFormat::ABGR8888, p, 120, 80), None);
        assert_eq!(at(PixelFormat::RGB565, p, 120, 80), None);
        // a screen effect is applied by the blit
        let mut b = Blitter::new(PixelFormat::XRGB8888, line, p).unwrap();
        b.set_screen_effects(&[ScreenEffectRegion {
            rect: Rect::new(0, 0, 10, 10),
            effect: crate::core::renderer::effects::ScreenEffect::Grayscale { colorize: 0 },
            screen_height: 80,
        }]);
        assert_eq!(b.plain_origin(120, 80), None);
    }

    #[test]
    fn unsupported_formats_are_rejected() {
        let mut f = PixelFormat::RGB565;
        f.bits_per_pixel = 8;
        assert!(Blitter::new(f, 16, Placement::default()).is_err());
        let f = PixelFormat {
            red: Bitfield::new(20, 10),
            ..PixelFormat::XRGB8888
        };
        assert!(Blitter::new(f, 16, Placement::default()).is_err());
        let p = placement((10, 1), (10, 1), (0, 0), 0);
        assert!(Blitter::new(PixelFormat::XRGB8888, 8, p).is_err());
    }

    #[test]
    fn converter_choice() {
        assert_eq!(PixelFormat::XRGB8888.converter(), Ok(Converter::Copy32));
        assert_eq!(PixelFormat::ARGB8888.converter(), Ok(Converter::Copy32));
        assert_eq!(
            PixelFormat::ABGR8888.converter(),
            Ok(Converter::Swap32 { alpha: 0xFF00_0000 })
        );
    }

    #[test]
    fn dirty_rect_only_touches_its_pixels_and_honors_stride() {
        let (w, h) = (6, 4);
        let line = 8 * 4; // padded lines
        let mut b = Blitter::new(
            PixelFormat::XRGB8888,
            line,
            placement((w, h), (w, h), (0, 0), 0),
        )
        .unwrap();
        let mut mem = vec![0xAAu8; line * h as usize];
        let f = frame(w, h);
        b.blit(&f, w, h, Rect::new(1, 1, 3, 2), &mut mem);
        for y in 0..h {
            for x in 0..8 {
                let inside = (1..4).contains(&x) && (1..3).contains(&y);
                let expect = if inside {
                    f[(y * w + x) as usize]
                } else {
                    0xAAAA_AAAA
                };
                assert_eq!(px32(&mem, line, x, y), expect, "({x},{y})");
            }
        }
    }

    #[test]
    fn dirty_rect_is_clipped_to_the_frame() {
        let mut b = Blitter::new(
            PixelFormat::XRGB8888,
            16,
            placement((4, 2), (4, 2), (0, 0), 0),
        )
        .unwrap();
        let mut mem = vec![0u8; 32];
        b.blit(&frame(4, 2), 4, 2, Rect::new(-5, -5, 100, 100), &mut mem);
        assert_eq!(px32(&mem, 16, 3, 1), 0xFF00_0301);
    }

    /// For every screen pixel, checks it lands where ES's clip-rect mapping
    /// puts a 1x1 box (the mapping of its viewport + projection).
    fn check_rotation(rotate: i32, screen: (i32, i32), window: (i32, i32), offset: (i32, i32)) {
        let fb = window;
        let line = fb.0 as usize * 4;
        let pl = placement(fb, window, offset, rotate);
        let mut b = Blitter::new(PixelFormat::XRGB8888, line, pl).unwrap();
        let mut mem = vec![0u8; line * fb.1 as usize];
        let f = frame(screen.0, screen.1);
        b.blit(
            &f,
            screen.0,
            screen.1,
            Rect::new(0, 0, screen.0, screen.1),
            &mut mem,
        );
        let (ww, wh, ox, oy) = (window.0, window.1, offset.0, offset.1);
        for y in 0..screen.1 {
            for x in 0..screen.0 {
                // Renderer::pushClipRect with a 1x1 box.
                let (wx, wy) = match rotate {
                    0 => (ox + x, oy + y),
                    1 => (ww - oy - y - 1, ox + x),
                    2 => (ww - ox - x - 1, wh - oy - y - 1),
                    _ => (oy + y, wh - ox - x - 1),
                };
                assert_eq!(
                    b.screen_to_window(Rect::new(x, y, 1, 1)),
                    Rect::new(wx, wy, 1, 1)
                );
                if (0..ww).contains(&wx) && (0..wh).contains(&wy) {
                    assert_eq!(
                        px32(&mem, line, wx, wy),
                        f[(y * screen.0 + x) as usize],
                        "rotate {rotate}: ({x},{y}) -> ({wx},{wy})"
                    );
                }
            }
        }
    }

    #[test]
    fn rotations_follow_es_projection() {
        check_rotation(0, (5, 3), (5, 3), (0, 0));
        check_rotation(0, (3, 2), (5, 4), (1, 2));
        check_rotation(1, (5, 3), (3, 5), (0, 0));
        check_rotation(1, (4, 2), (5, 6), (1, 2));
        check_rotation(2, (5, 3), (5, 3), (0, 0));
        check_rotation(2, (3, 2), (5, 4), (1, 1));
        check_rotation(3, (5, 3), (3, 5), (0, 0));
        check_rotation(3, (4, 2), (5, 6), (2, 1));
        // Screen larger than the window: clipped, no panic.
        check_rotation(1, (6, 6), (4, 3), (0, 0));
        check_rotation(0, (6, 6), (4, 3), (3, 2));
    }

    #[test]
    fn rotation_1_puts_screen_top_left_at_window_top_right() {
        let pl = placement((2, 3), (2, 3), (0, 0), 1);
        let mut b = Blitter::new(PixelFormat::XRGB8888, 8, pl).unwrap();
        let mut mem = vec![0u8; 24];
        b.blit(&frame(3, 2), 3, 2, Rect::new(0, 0, 3, 2), &mut mem);
        assert_eq!(px32(&mem, 8, 1, 0), 0xFF00_0000); // screen (0,0)
        assert_eq!(px32(&mem, 8, 0, 0), 0xFF00_0001); // screen (0,1)
        assert_eq!(px32(&mem, 8, 1, 2), 0xFF00_0200); // screen (2,0)
    }

    #[test]
    fn rotated_dirty_rect_is_partial() {
        let pl = placement((3, 5), (3, 5), (0, 0), 3);
        let mut b = Blitter::new(PixelFormat::RGB565, 6, pl).unwrap();
        let mut mem = vec![0x55u8; 30];
        b.blit(&frame(5, 3), 5, 3, Rect::new(1, 0, 1, 1), &mut mem);
        // Screen (1,0) -> window (0, 5 - 1 - 1) = (0, 3); nothing else.
        let changed: Vec<usize> = (0..30).filter(|&i| mem[i] != 0x55).collect();
        assert_eq!(changed, vec![18, 19]);
    }

    #[test]
    fn screen_effects_are_folded_into_the_copy() {
        use crate::core::renderer::effects::ScreenEffect;
        let region = |rect| ScreenEffectRegion {
            rect,
            effect: ScreenEffect::Negative { saturation: 1.0 },
            screen_height: 2,
        };
        // unrotated: only the region changes, the source frame is untouched
        let pl = placement((3, 2), (3, 2), (0, 0), 0);
        let mut b = Blitter::new(PixelFormat::XRGB8888, 12, pl).unwrap();
        b.set_screen_effects(&[region(Rect::new(1, 0, 2, 1))]);
        let f = frame(3, 2);
        let mut mem = vec![0u8; 24];
        b.blit(&f, 3, 2, Rect::new(0, 0, 3, 2), &mut mem);
        assert_eq!(px32(&mem, 12, 0, 0), 0xFF00_0000);
        assert_eq!(px32(&mem, 12, 1, 0), 0xFFFF_FEFF);
        assert_eq!(px32(&mem, 12, 1, 1), 0xFF00_0101);
        assert_eq!(f, frame(3, 2));
        // rotated: the effect follows the screen coordinates
        let pl = placement((2, 3), (2, 3), (0, 0), 1);
        let mut b = Blitter::new(PixelFormat::XRGB8888, 8, pl).unwrap();
        b.set_screen_effects(&[region(Rect::new(0, 0, 1, 1))]);
        let mut mem = vec![0u8; 24];
        b.blit(&frame(3, 2), 3, 2, Rect::new(0, 0, 3, 2), &mut mem);
        assert_eq!(px32(&mem, 8, 1, 0), 0xFFFF_FFFF); // screen (0,0) inverted
        assert_eq!(px32(&mem, 8, 0, 0), 0xFF00_0001); // screen (0,1) kept
        // back to no effect
        b.set_screen_effects(&[]);
        b.blit(&frame(3, 2), 3, 2, Rect::new(0, 0, 3, 2), &mut mem);
        assert_eq!(px32(&mem, 8, 1, 0), 0xFF00_0000);
    }

    #[test]
    fn refresh_rate_from_mode_timings() {
        let mode = |pixclock, h: [u32; 4], v: [u32; 4], vmode| ModeTimings {
            pixclock,
            xres: h[0],
            left_margin: h[1],
            right_margin: h[2],
            hsync_len: h[3],
            yres: v[0],
            upper_margin: v[1],
            lower_margin: v[2],
            vsync_len: v[3],
            vmode,
        };
        // CEA 1080p60 (148.5 MHz)
        let p1080 = mode(6734, [1920, 148, 88, 44], [1080, 36, 4, 5], 0);
        assert_eq!(refresh_rate(&p1080), 60);
        // VGA 640x480 at 59.94 Hz (25.175 MHz)
        assert_eq!(
            refresh_rate(&mode(39722, [640, 48, 16, 96], [480, 33, 10, 2], 0)),
            60
        );
        // PAL 720x576 at 50 Hz (27 MHz)
        assert_eq!(
            refresh_rate(&mode(37037, [720, 68, 12, 64], [576, 39, 5, 5], 0)),
            50
        );
        // interlaced: the field rate; double scan: half
        let i1080 = mode(13468, [1920, 148, 88, 44], [1080, 30, 4, 10], 1);
        assert_eq!(refresh_rate(&i1080), 60);
        let double = ModeTimings { vmode: 2, ..p1080 };
        assert_eq!(refresh_rate(&double), 30);
        // MiSTer_fb sets no pixel clock: unknown
        assert_eq!(
            refresh_rate(&ModeTimings {
                pixclock: 0,
                ..p1080
            }),
            0
        );
        assert_eq!(refresh_rate(&ModeTimings::default()), 0);
    }

    #[test]
    fn clear_fills_black() {
        let pl = placement((2, 2), (2, 2), (0, 0), 0);
        let mut b = Blitter::new(PixelFormat::ABGR8888, 12, pl).unwrap();
        let mut mem = vec![0x77u8; 24];
        b.clear(&mut mem);
        assert_eq!(&mem[..8], &[0, 0, 0, 0xFF, 0, 0, 0, 0xFF]);
        assert_eq!(&mem[8..12], &[0x77; 4]); // line padding untouched
    }

    #[test]
    fn unaligned_destination_is_handled() {
        let pl = placement((2, 1), (2, 1), (0, 0), 0);
        let mut b = Blitter::new(PixelFormat::XRGB8888, 8, pl).unwrap();
        let mut mem = [0u8; 9];
        b.blit(
            &[0xFF01_0203, 0xFF04_0506],
            2,
            1,
            Rect::new(0, 0, 2, 1),
            &mut mem[1..],
        );
        assert_eq!(&mem[1..5], &0xFF01_0203u32.to_ne_bytes());
        assert_eq!(&mem[5..9], &0xFF04_0506u32.to_ne_bytes());
    }

    /// The vc4 DRM framebuffer of the Raspberry Pi answers
    /// `FBIO_WAITFORVSYNC` at once: after a few such waits the presents
    /// are no longer synced, so the pacing timer applies (animations ran at
    /// 271-484 frames per second, a core busy); a wait that blocks (the
    /// DE10-Nano's) keeps them synced.
    #[test]
    fn vsync_waits_that_do_not_block_stop_counting_as_synced() {
        use std::time::Duration;
        let blocking = Duration::from_millis(9);
        let instant = Duration::from_micros(6);
        let mut waits = VsyncWaits::default();
        for _ in 0..1000 {
            assert_eq!(waits.record(Ok(()), blocking), VsyncWait::Synced);
        }
        // a short wait now and then (a frame ending just before the blank)
        for _ in 1..NON_BLOCKING_WAITS_LIMIT {
            assert_eq!(waits.record(Ok(()), instant), VsyncWait::Synced);
        }
        assert_eq!(waits.record(Ok(()), blocking), VsyncWait::Synced);
        // waits that never block
        for _ in 1..NON_BLOCKING_WAITS_LIMIT {
            assert_eq!(waits.record(Ok(()), instant), VsyncWait::Synced);
        }
        for _ in 0..1000 {
            assert_eq!(waits.record(Ok(()), instant), VsyncWait::NotSynced);
        }
        // until one blocks
        assert_eq!(waits.record(Ok(()), blocking), VsyncWait::Synced);
        assert_eq!(waits.record(Ok(()), instant), VsyncWait::Synced);
    }

    /// A signal, or the DRM framebuffer's EBUSY while another process
    /// holds the DRM device, only misses one wait; other errors mean the
    /// device has no such wait.
    #[test]
    fn vsync_wait_errors() {
        use std::io::Error;
        use std::time::Duration;
        let mut waits = VsyncWaits::default();
        for errno in [libc::EINTR, libc::EBUSY, libc::EAGAIN] {
            assert_eq!(
                waits.record(Err(Error::from_raw_os_error(errno)), Duration::ZERO),
                VsyncWait::NotSynced
            );
        }
        for errno in [libc::ENOTTY, libc::EINVAL, libc::ENODEV] {
            assert_eq!(
                waits.record(Err(Error::from_raw_os_error(errno)), Duration::ZERO),
                VsyncWait::Unsupported
            );
        }
    }

    #[test]
    fn geometry_defaults_like_es() {
        let config = VideoConfig {
            driver: super::super::VideoDriver::Fbdev,
            renderer: super::super::RendererKind::Software,
            window_width: 0,
            window_height: 0,
            screen_width: 0,
            screen_height: 600,
            screen_offset_x: 10,
            screen_offset_y: 0,
            screen_rotate: 1,
            windowed: false,
            fullscreen_borderless: false,
            vsync: true,
            monitor_id: 0,
            fb_device: String::new(),
            background_joystick_input: false,
            turn_screen_size: false,
            #[cfg(all(feature = "sdl", not(feature = "mister-system")))]
            overlay: None,
        };
        let g = geometry_for(&config, 1280, 720);
        assert_eq!((g.window_width, g.window_height), (1280, 720));
        assert_eq!((g.screen_width, g.screen_height), (1280, 600));
        assert_eq!((g.screen_offset_x, g.screen_rotate), (10, 1));
        let g = geometry_for(
            &VideoConfig {
                screen_rotate: 7,
                ..config
            },
            640,
            480,
        );
        // kept: the renderer draws nothing, like ES
        assert_eq!(g.screen_rotate, 7);
    }

    /// MiSTer's SCREEN ROTATION: a quarter turn gives a portrait screen
    /// unless a screen size is set; `--screenrotate` keeps ES's quirk.
    #[test]
    fn a_quarter_turn_turns_the_screen_size_when_asked() {
        let config = VideoConfig {
            driver: super::super::VideoDriver::Fbdev,
            renderer: super::super::RendererKind::Software,
            window_width: 0,
            window_height: 0,
            screen_width: 0,
            screen_height: 0,
            screen_offset_x: 0,
            screen_offset_y: 0,
            screen_rotate: 1,
            windowed: false,
            fullscreen_borderless: false,
            vsync: true,
            monitor_id: 0,
            fb_device: String::new(),
            background_joystick_input: false,
            turn_screen_size: true,
            #[cfg(all(feature = "sdl", not(feature = "mister-system")))]
            overlay: None,
        };
        let size = |c: &VideoConfig| {
            let g = geometry_for(c, 960, 540);
            (g.screen_width, g.screen_height)
        };
        assert_eq!(size(&config), (540, 960));
        let three = VideoConfig {
            screen_rotate: 3,
            ..config.clone()
        };
        assert_eq!(size(&three), (540, 960));
        let half = VideoConfig {
            screen_rotate: 2,
            ..config.clone()
        };
        assert_eq!(size(&half), (960, 540));
        let set = VideoConfig {
            screen_width: 800,
            ..config.clone()
        };
        assert_eq!(size(&set), (800, 540));
        let es = VideoConfig {
            turn_screen_size: false,
            ..config
        };
        assert_eq!(size(&es), (960, 540));
    }
}
