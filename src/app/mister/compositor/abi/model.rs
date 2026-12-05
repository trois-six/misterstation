//! The parts of the menu core's bit-exact reference model
//! (`model/mst_ref.c`, `model/mst_abi.h`) that only the tests use: the
//! per-pixel formulas (blending, YUV to RGB; the bilinear sample is in
//! [`super`], the PC's simulated page layer uses it), the RGB layers'
//! pixels, nearest and bilinear (ABI 1.5), the frames of the background
//! layer, and (ABI 1.6) the sprites' pixels in their eight formats, the
//! span walker, and the frames of the four layers in their two orders
//! ([`config`], [`compose`]), the scale steps of a whole picture, and the
//! descriptor's and the sprites' unpacking. They check what the core will
//! show from the tables MiSTerStation writes, against the C model's own
//! outputs
//! (`tests/fixtures/mister/compositor_model.txt`); MiSTerStation itself
//! never computes a pixel of the composition on the board.

use super::*;

impl RgbFormat {
    /// The format of a `FMT` field (`None` for the reserved values 5-7).
    pub fn from_bits(bits: u32) -> Option<Self> {
        Some(match bits & 7 {
            0 => Self::Xrgb8888,
            1 => Self::Argb8888,
            2 => Self::Pargb8888,
            3 => Self::Rgb565,
            4 => Self::Argb1555,
            _ => return None,
        })
    }
}

impl SpriteFormat {
    /// The colour is premultiplied by the alpha (`FMT` 2 and 7).
    #[must_use]
    pub fn premultiplied(self) -> bool {
        matches!(self as u32, 2 | 7)
    }

    /// The format of a sprite's `FMT` field (ABI 1.6: all eight values).
    #[must_use]
    pub fn from_bits(bits: u32) -> Self {
        match bits & 7 {
            0 => Self::Xrgb8888,
            1 => Self::Argb8888,
            2 => Self::Pargb8888,
            3 => Self::Rgb565,
            4 => Self::Argb1555,
            5 => Self::Argb4444,
            6 => Self::Pal8,
            _ => Self::PPal8,
        }
    }
}

impl Sprite {
    /// `mst_sprite_unpack`.
    #[must_use]
    pub fn unpack(w: &[u32]) -> Self {
        let l = unpack_rgb(w);
        let c = w[word(L_CTRL)];
        Self {
            enable: l.enable,
            swap_rb: l.swap_rb,
            bilinear: l.bilinear,
            fmt: SpriteFormat::from_bits(c >> 4),
            opacity: l.opacity,
            pal: (c >> 10) & 3,
            base: l.base,
            stride: l.stride,
            src_w: l.src_w,
            src_h: l.src_h,
            dst_x: l.dst_x,
            dst_y: l.dst_y,
            dst_w: l.dst_w,
            dst_h: l.dst_h,
            step_x: l.step_x,
            step_y: l.step_y,
            offs_x: l.offs_x,
            offs_y: l.offs_y,
        }
    }
}

// ---- pixel formulas ---------------------------------------------------

/// `mst_blend`: source over destination, one channel. `a`: source alpha,
/// `op`: layer opacity, `premul`: source colour already multiplied by its
/// alpha.
pub fn blend(src: u8, dst: u8, a: u8, op: u8, premul: bool) -> u8 {
    let (src, dst, a, op) = (u32::from(src), u32::from(dst), u32::from(a), u32::from(op));
    let op9 = op + (op >> 7);
    let ae = (a * op9 + 128) >> 8;
    let a9 = ae + (ae >> 7);
    let ws = if premul { op9 } else { a9 };
    let wd = 256 - a9;
    let t = src * ws + dst * wd + 128;
    if t >= 65536 { 255 } else { (t >> 8) as u8 }
}

/// BT.709, limited range.
pub const CSC_BT709_LIMITED: Csc = Csc {
    c: [9539, 0, 14686, 9539, -1747, -4366, 9539, 17305, 0],
    y_off: 16,
};

/// `mst_yuv_to_rgb`.
pub fn yuv_to_rgb(m: &Csc, y: u8, u: u8, v: u8) -> [u8; 3] {
    let ys = i32::from(y) - i32::from(m.y_off);
    let us = i32::from(u) - 128;
    let vs = i32::from(v) - 128;
    let mut rgb = [0u8; 3];
    for (i, out) in rgb.iter_mut().enumerate() {
        let c = |k: usize| i32::from(m.c[3 * i + k]);
        let s = c(0) * ys + c(1) * us + c(2) * vs + 4096;
        // `>>` on i32 is arithmetic (floor), the model's `asr`
        *out = (s >> 13).clamp(0, 255) as u8;
    }
    rgb
}

/// `mst_nearest_index`: the source index of a 16.16 accumulator, clamped
/// to `0..n`.
pub fn nearest_index(acc: i32, n: u32) -> u32 {
    if acc < 0 {
        return 0;
    }
    let fl = (acc as u32) >> 16;
    if fl >= n { n - 1 } else { fl }
}

/// `mst_scale_centered`: the step and offset mapping `dst_n` output pixels
/// onto `src_n` source pixels with pixel centres aligned (`src = (dst +
/// 0.5) * src_n / dst_n - 0.5`), for bilinear layers.
pub fn scale_centered(src_n: u32, dst_n: u32) -> (u32, i32) {
    let step = ((u64::from(src_n) << 16) / u64::from(dst_n.max(1))) as u32;
    (step, (step >> 1) as i32 - 32768)
}

/// `mst_scale_nearest`: `src = floor((dst + 0.5) * src_n / dst_n)`, the
/// core's default placement of Main's framebuffer.
pub fn scale_nearest(src_n: u32, dst_n: u32) -> (u32, i32) {
    let step = ((u64::from(src_n) << 16) / u64::from(dst_n.max(1))) as u32;
    (step, (step >> 1) as i32)
}

// ---- descriptor -------------------------------------------------------

#[must_use]
pub fn unpack_rgb(w: &[u32]) -> RgbLayer {
    let c = w[word(L_CTRL)];
    RgbLayer {
        enable: c & 1 != 0,
        follow_lfb: (c >> 1) & 1 != 0,
        // a reserved format reads as the first one (the core ignores the
        // layer's pixels then; the model keeps the bits)
        fmt: RgbFormat::from_bits(c >> 4).unwrap_or_default(),
        swap_rb: (c >> 8) & 1 != 0,
        bilinear: (c >> 9) & 1 != 0,
        opacity: (c >> 16) as u8,
        base: w[word(L_BASE)],
        stride: w[word(L_STRIDE)] & 0xFFFF,
        src_w: w[word(L_SRC)] & 0xFFF,
        src_h: (w[word(L_SRC)] >> 16) & 0xFFF,
        dst_x: w[word(L_DST_POS)] & 0xFFF,
        dst_y: (w[word(L_DST_POS)] >> 16) & 0xFFF,
        dst_w: w[word(L_DST_SIZE)] & 0xFFF,
        dst_h: (w[word(L_DST_SIZE)] >> 16) & 0xFFF,
        step_x: w[word(L_STEP_X)],
        step_y: w[word(L_STEP_Y)],
        offs_x: w[word(L_OFFS_X)] as i32,
        offs_y: w[word(L_OFFS_Y)] as i32,
    }
}

impl Descriptor {
    /// `mst_desc_unpack` (the magic and version are not part of the
    /// struct).
    pub fn unpack(w: &[u32; DESC_WORDS]) -> Self {
        let p = &w[word(OFF_VIDEO)..word(OFF_VIDEO) + 16];
        let m = &w[word(OFF_CSC)..word(OFF_CSC) + 8];
        let lo = |x: u32| x as u16 as i16;
        let hi = |x: u32| (x >> 16) as u16 as i16;
        let ctrl = p[word(V_CTRL)];
        Self {
            seq: w[word(OFF_SEQ)],
            flags: w[word(OFF_FLAGS)],
            bg_color: w[word(OFF_BG_COLOR)] & 0x00FF_FFFF,
            lfb_guard: w[word(OFF_LFB_GUARD)],
            spr_list: w[word(OFF_SPR_LIST)],
            spr_count: w[word(OFF_SPR_CTRL)] & 0x7F,
            spr_npal: (w[word(OFF_SPR_CTRL)] >> 8) & 7,
            ui: unpack_rgb(&w[word(OFF_UI)..word(OFF_UI) + 16]),
            bg: unpack_rgb(&w[word(OFF_BG)..word(OFF_BG) + 16]),
            // (ABI 1.7: layer 2 lies at `L2_ADDR`, outside the table)
            layer2: RgbLayer::default(),
            video: VideoLayer {
                enable: ctrl & 1 != 0,
                fmt: (ctrl >> 4) & 7,
                opacity: (ctrl >> 16) as u8,
                base_y: p[word(V_BASE_Y)],
                base_u: p[word(V_BASE_U)],
                base_v: p[word(V_BASE_V)],
                stride_y: p[word(V_STRIDES)] & 0xFFFF,
                stride_c: p[word(V_STRIDES)] >> 16,
                src_w: p[word(V_SRC)] & 0xFFF,
                src_h: (p[word(V_SRC)] >> 16) & 0xFFF,
                dst_x: p[word(V_DST_POS)] & 0xFFF,
                dst_y: (p[word(V_DST_POS)] >> 16) & 0xFFF,
                dst_w: p[word(V_DST_SIZE)] & 0xFFF,
                dst_h: (p[word(V_DST_SIZE)] >> 16) & 0xFFF,
                step_x: p[word(V_STEP_X)],
                step_y: p[word(V_STEP_Y)],
                offs_x: p[word(V_OFFS_X)] as i32,
                offs_y: p[word(V_OFFS_Y)] as i32,
                cstep_x: p[word(V_CSTEP_X)],
                cstep_y: p[word(V_CSTEP_Y)],
                coffs_x: p[word(V_COFFS_X)] as i32,
                coffs_y: p[word(V_COFFS_Y)] as i32,
                csc: Csc {
                    c: [
                        lo(m[word(C_R)]),
                        hi(m[word(C_R)]),
                        lo(m[word(C_RV_GY)]),
                        hi(m[word(C_RV_GY)]),
                        lo(m[word(C_G)]),
                        hi(m[word(C_G)]),
                        lo(m[word(C_B)]),
                        hi(m[word(C_B)]),
                        lo(m[word(C_BV_YOFF)]),
                    ],
                    y_off: (m[word(C_BV_YOFF)] >> 16) as u8,
                },
            },
        }
    }
}

// ---- the background layer's frames (ABI 1.5) ----------------------------

/// The UI layer lies outside the regions (state bit 8, ABI 1.2).
pub const ST_REJ_UI: u32 = 1 << 8;
/// The background layer, likewise (bit 9).
pub const ST_REJ_BG: u32 = 1 << 9;
/// A video plane, likewise (bit 10).
pub const ST_REJ_VIDEO: u32 = 1 << 10;
/// Layer 2, likewise (bit 15, ABI 1.7).
pub const ST_REJ_LAYER2: u32 = 1 << 15;

/// First address a layer read from the table may use (`MST_LAYER_MIN`).
pub const LAYER_MIN: u32 = BUF0_ADDR;
/// The end of the regions (`MST_LAYER_END`, exclusive): the cores' DDR3
/// included from 1.4.
pub const LAYER_END: u64 = 0x4000_0000;

/// `layer_bounded`: a layer read from the table lies in the regions, from
/// `base` to the end of its last line, and has a source size.
pub fn layer_bounded(base: u32, w: u32, h: u32, stride: u32, bytes: u32) -> bool {
    let end = u64::from(base)
        + u64::from(h.wrapping_sub(1) & 0xFFF) * u64::from(stride)
        + u64::from(bytes);
    w != 0 && h != 0 && base >= LAYER_MIN && end <= LAYER_END
}

/// The low byte of `v` (C's `(uint8_t)v`).
fn low(v: u32) -> u8 {
    v.to_le_bytes()[0]
}

/// `rgb_texel`: pixel `idx` of line `line` of `l`'s source, decoded to
/// R, G, B, A (`rd` reads a byte of DDR). Main's 8 bpp framebuffer, which
/// only a `FOLLOW_LFB` UI reads, is left out.
pub fn rgb_texel(rd: &dyn Fn(u32) -> u8, l: &RgbLayer, line: u32, idx: u32) -> [u8; 4] {
    let b32 = matches!(
        l.fmt,
        RgbFormat::Xrgb8888 | RgbFormat::Argb8888 | RgbFormat::Pargb8888
    );
    let addr = l
        .base
        .wrapping_add(line.wrapping_mul(l.stride))
        .wrapping_add(idx.wrapping_mul(if b32 { 4 } else { 2 }));
    let byte = |k: u32| u32::from(rd(addr.wrapping_add(k)));
    let mut p = byte(0) | byte(1) << 8;
    if b32 {
        p |= byte(2) << 16 | byte(3) << 24;
    }
    let [blue, green, red, alpha] = p.to_le_bytes();
    let mut px = match l.fmt {
        RgbFormat::Xrgb8888 => [red, green, blue, 255],
        RgbFormat::Argb8888 | RgbFormat::Pargb8888 => [red, green, blue, alpha],
        RgbFormat::Rgb565 => [
            low(((p >> 11) & 31) << 3 | ((p >> 13) & 7)),
            low(((p >> 5) & 63) << 2 | ((p >> 9) & 3)),
            low((p & 31) << 3 | ((p >> 2) & 7)),
            255,
        ],
        RgbFormat::Argb1555 => [
            low(((p >> 10) & 31) << 3 | ((p >> 12) & 7)),
            low(((p >> 5) & 31) << 3 | ((p >> 7) & 7)),
            low((p & 31) << 3 | ((p >> 2) & 7)),
            if (p >> 15) & 1 != 0 { 255 } else { 0 },
        ],
    };
    if l.swap_rb {
        px.swap(0, 2);
    }
    px
}

/// `rgb_pixel`: `l`'s pixel at output (`x`, `y`): nearest, or (ABI 1.5,
/// the background) bilinear over the four decoded neighbours, each
/// channel (alpha too) as the video's planes.
pub fn rgb_pixel(rd: &dyn Fn(u32) -> u8, l: &RgbLayer, x: u32, y: u32) -> [u8; 4] {
    // (32-bit, wrapping)
    let acc = |offs: i32, n: u32, n0: u32, step: u32| {
        offs.cast_unsigned()
            .wrapping_add(n.wrapping_sub(n0).wrapping_mul(step))
            .cast_signed()
    };
    let ay = acc(l.offs_y, y, l.dst_y, l.step_y);
    let ax = acc(l.offs_x, x, l.dst_x, l.step_x);
    if l.bilinear {
        let (x0, x1, fx) = bilinear_index(ax, l.src_w);
        let (y0, y1, fy) = bilinear_index(ay, l.src_h);
        let t = [
            rgb_texel(rd, l, y0, x0),
            rgb_texel(rd, l, y0, x1),
            rgb_texel(rd, l, y1, x0),
            rgb_texel(rd, l, y1, x1),
        ];
        return std::array::from_fn(|c| bilinear(t[0][c], t[1][c], t[2][c], t[3][c], fx, fy));
    }
    rgb_texel(
        rd,
        l,
        nearest_index(ay, l.src_h),
        nearest_index(ax, l.src_w),
    )
}

/// The frame the core composes from table `d` (`mst_ref_config` and
/// `mst_ref_compose`) when only its background layer may be enabled (the
/// UI and the video off) and Main shows its framebuffer: `bg_color`, then
/// the background layer over it where it lies in the regions. `w` x `h`
/// RGB bytes, in raster order.
///
/// # Panics
///
/// When the table enables the UI or the video layer.
pub fn compose_background(rd: &dyn Fn(u32) -> u8, d: &Descriptor, w: u32, h: u32) -> Vec<u8> {
    assert!(!d.ui.enable && !d.video.enable, "only the background layer");
    let mut bg = d.bg;
    bg.follow_lfb = false;
    let b32 = matches!(
        bg.fmt,
        RgbFormat::Xrgb8888 | RgbFormat::Argb8888 | RgbFormat::Pargb8888
    );
    let bytes = if b32 { 4 } else { 2 };
    bg.enable = d.flags & FLAG_ENABLE != 0
        && bg.enable
        && layer_bounded(bg.base, bg.src_w, bg.src_h, bg.stride, bg.src_w * bytes);
    let inside = |v: u32, v0: u32, n: u32| v >= v0 && v < v0 + n;
    let [color_b, color_g, color_r, _] = d.bg_color.to_le_bytes();
    let mut rgb = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let mut o = [color_r, color_g, color_b];
            if bg.enable && inside(y, bg.dst_y, bg.dst_h) && inside(x, bg.dst_x, bg.dst_w) {
                let px = rgb_pixel(rd, &bg, x, y);
                let premul = bg.fmt == RgbFormat::Pargb8888;
                for (c, o) in o.iter_mut().enumerate() {
                    *o = blend(px[c], *o, px[3], bg.opacity, premul);
                }
            }
            rgb.extend_from_slice(&o);
        }
    }
    rgb
}

// ---- the four layers' frames (ABI 1.6) ------------------------------------

/// Main's framebuffer registers as the core sees them (`struct mst_lfb`):
/// a framebuffer of 32 or 16 bits (the 8-bit one, shown through its
/// palette, is left out).
#[derive(Debug, Clone, Copy, Default)]
pub struct Lfb {
    pub en: bool,
    /// `LFB_FMT`.
    pub fmt: u32,
    pub base: u32,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub hmin: u32,
    pub hmax: u32,
    pub vmin: u32,
    pub vmax: u32,
}

impl Lfb {
    fn fmt32(&self) -> bool {
        self.fmt & 7 == 6
    }

    fn fmt16(&self) -> bool {
        self.fmt & 7 == 4
    }

    /// `lfb_ok` (without the 8-bit framebuffer).
    fn ok(&self) -> bool {
        assert!(self.fmt & 7 != 3, "the 8 bpp framebuffer is not modelled");
        self.en
            && (self.fmt32() || self.fmt16())
            && self.width & 0xFFF != 0
            && self.height & 0xFFF != 0
    }

    /// `lfb_window`: the core's default placement, Main's window, nearest.
    fn window(&self, l: &mut RgbLayer) {
        l.dst_x = self.hmin & 0xFFF;
        l.dst_y = self.vmin & 0xFFF;
        l.dst_w = self.hmax.wrapping_sub(self.hmin).wrapping_add(1) & 0xFFF;
        l.dst_h = self.vmax.wrapping_sub(self.vmin).wrapping_add(1) & 0xFFF;
        let step = |src: u32, dst: u32| {
            if dst == 0 {
                0x0FFF_FFFF
            } else {
                u32::try_from(((u64::from(src) << 16) / u64::from(dst)) & 0x0FFF_FFFF).unwrap_or(0)
            }
        };
        l.step_x = step(l.src_w, l.dst_w);
        l.step_y = step(l.src_h, l.dst_h);
        l.offs_x = (l.step_x >> 1).cast_signed();
        l.offs_y = (l.step_y >> 1).cast_signed();
    }

    /// `lfb_follow`.
    fn follow(&self, l: &mut RgbLayer) {
        l.base = self.base;
        l.stride = self.stride & 0x3FFF;
        l.src_w = self.width & 0xFFF;
        l.src_h = self.height & 0xFFF;
        l.swap_rb = (self.fmt >> 4) & 1 == 0;
        if self.fmt16() {
            l.fmt = if (self.fmt >> 3) & 1 != 0 {
                RgbFormat::Argb1555
            } else {
                RgbFormat::Rgb565
            };
        } else if matches!(l.fmt, RgbFormat::Rgb565 | RgbFormat::Argb1555) {
            l.fmt = RgbFormat::Xrgb8888;
        }
    }
}

/// What the core draws in a frame (`struct mst_config`), from the table
/// in DDR and Main's framebuffer registers. Only the table's mode is
/// modelled: without a table in use (`desc_mode` false) the frame is the
/// official menu's, which [`compose`] does not draw.
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub desc_mode: bool,
    pub video_above_ui: bool,
    pub bg_color: u32,
    /// The UI, the background, then layer 2 (ABI 1.7, right over the
    /// background).
    pub layers: [RgbLayer; 3],
    pub video: VideoLayer,
    /// `ST_*` bits.
    pub state: u32,
    /// ABI 1.6: the sprites read from the block, whether each is drawn
    /// (enabled, in the regions, its rows short enough, its palette
    /// loaded), the palettes loaded and where the first one lies.
    pub spr: Vec<Sprite>,
    pub spr_ok: Vec<bool>,
    pub spr_npal: u32,
    pub spr_pal: u32,
}

/// A little-endian word of DDR (`rd` reads a byte).
fn word_at(rd: &dyn Fn(u32) -> u8, a: u32, bytes: u32) -> u32 {
    (0..bytes).fold(0, |p, k| p | u32::from(rd(a.wrapping_add(k))) << (8 * k))
}

/// `mst_ref_config` (no previous frame: a torn table shows the official
/// menu's frame): the configuration the core derives from the table at
/// `DESC_ADDR` (`rd` reads a byte of DDR) and Main's framebuffer.
#[allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    reason = "mst_ref_config ported whole; indices of a 256-byte table and a 4 KiB block"
)]
pub fn config(rd: &dyn Fn(u32) -> u8, lfb: &Lfb, fb_shown: bool) -> Config {
    let raw: [u32; DESC_WORDS] = std::array::from_fn(|i| word_at(rd, DESC_ADDR + 4 * i as u32, 4));
    let d = Descriptor::unpack(&raw);
    let base_state = if fb_shown { ST_FB_SHOWN } else { 0 } | if lfb.en { ST_LFB_EN } else { 0 };
    let guard_bad = d.lfb_guard != 0
        && ((d.lfb_guard & 0xFFF) != (lfb.width & 0xFFF)
            || ((d.lfb_guard >> 16) & 0xFFF) != (lfb.height & 0xFFF));
    let mut cfg = Config {
        state: if raw[word(OFF_MAGIC)] != MAGIC || raw[word(OFF_VERSION)] >> 16 != 1 {
            base_state | ST_BAD_MAGIC
        } else if d.seq & 1 != 0 {
            base_state | ST_TORN
        } else if d.flags & FLAG_ENABLE == 0 {
            base_state | ST_DISABLED
        } else if !fb_shown || !lfb.en {
            base_state
        } else if guard_bad {
            base_state | ST_GUARD
        } else {
            base_state | ST_DESC_ACTIVE
        },
        ..Config::default()
    };
    if cfg.state & ST_DESC_ACTIVE == 0 {
        if !lfb.en {
            cfg.state |= ST_NOISE;
        }
        return cfg;
    }
    cfg.desc_mode = true;
    cfg.video_above_ui = d.flags & FLAG_VIDEO_ABOVE_UI != 0;
    cfg.bg_color = d.bg_color;
    // 1.7: layer 2, read in the same vertical blank with its flag
    let layer2 = if d.flags & FLAG_LAYER2 == 0 {
        RgbLayer::default()
    } else {
        let w: [u32; L2_WORDS] = std::array::from_fn(|k| word_at(rd, L2_ADDR + 4 * k as u32, 4));
        RgbLayer {
            follow_lfb: false,
            ..unpack_rgb(&w)
        }
    };
    cfg.layers = [d.ui, d.bg, layer2];
    // (the UI is nearest: bit 9 is reserved there)
    cfg.layers[0].bilinear = false;
    cfg.layers[1].follow_lfb = false;
    cfg.video = d.video;
    cfg.video.enable = d.video.enable && d.video.fmt == 0;
    if cfg.layers[0].follow_lfb {
        let ui = &mut cfg.layers[0];
        lfb.follow(ui);
        if !lfb.ok() {
            ui.enable = false;
        }
        if ui.dst_w == 0 || ui.dst_h == 0 {
            lfb.window(ui);
        }
    }
    for (i, l) in cfg.layers.iter_mut().enumerate() {
        let b32 = matches!(
            l.fmt,
            RgbFormat::Xrgb8888 | RgbFormat::Argb8888 | RgbFormat::Pargb8888
        );
        let bytes = l.src_w * if b32 { 4 } else { 2 };
        if l.enable && !l.follow_lfb && !layer_bounded(l.base, l.src_w, l.src_h, l.stride, bytes) {
            l.enable = false;
            cfg.state |= match i {
                0 => ST_REJ_UI,
                1 => ST_REJ_BG,
                _ => ST_REJ_LAYER2,
            };
        }
    }
    if cfg.video.enable {
        let v = &cfg.video;
        let (cw, ch) = ((v.src_w + 1) >> 1, (v.src_h + 1) >> 1);
        if !layer_bounded(v.base_y, v.src_w, v.src_h, v.stride_y, v.src_w)
            || !layer_bounded(v.base_u, cw, ch, v.stride_c, cw)
            || !layer_bounded(v.base_v, cw, ch, v.stride_c, cw)
        {
            cfg.video.enable = false;
            cfg.state |= ST_REJ_VIDEO;
        }
    }
    // 1.6: the sprite block, read in the same vertical blank
    if d.spr_count != 0 {
        let n = (d.spr_count as usize).min(SPR_MAX);
        let npal = d.spr_npal.min(SPR_PAL_MAX as u32);
        let list = d.spr_list & !7;
        let end = u64::from(list) + u64::from(SPR_PAL_OFF) + u64::from(npal * SPR_PAL_SIZE);
        if list < LAYER_MIN || end > LAYER_END {
            cfg.state |= ST_REJ_SPRLIST;
        } else {
            cfg.spr_npal = npal;
            cfg.spr_pal = list + SPR_PAL_OFF;
            for i in 0..n {
                let at = list + (i * SPR_SIZE) as u32;
                let w: [u32; SPR_WORDS] =
                    std::array::from_fn(|k| word_at(rd, at + 4 * k as u32, 4));
                let sp = Sprite::unpack(&w);
                let ok = sp.enable
                    && layer_bounded(
                        sp.base,
                        sp.src_w,
                        sp.src_h,
                        sp.stride,
                        sp.src_w * sp.fmt.bytes(),
                    )
                    && sp.row_fits()
                    && (!sp.fmt.palettized() || sp.pal < npal);
                if sp.enable && !ok {
                    cfg.state |= ST_REJ_SPRITE;
                }
                cfg.spr.push(sp);
                cfg.spr_ok.push(ok);
            }
        }
    }
    cfg
}

fn inside(v: u32, v0: u32, n: u32) -> bool {
    v >= v0 && v < v0 + n
}

/// A 16.16 position `offs + k * step` (32-bit, wrapping).
fn acc(offs: i32, k: u32, step: u32) -> i32 {
    offs.cast_unsigned()
        .wrapping_add(k.wrapping_mul(step))
        .cast_signed()
}

/// `plane_sample`: a video plane's bilinear sample at (`ax`, `ay`).
fn plane_sample(
    rd: &dyn Fn(u32) -> u8,
    base: u32,
    stride: u32,
    size: (u32, u32),
    at: (i32, i32),
) -> u8 {
    let (x0, x1, fx) = bilinear_index(at.0, size.0);
    let (y0, y1, fy) = bilinear_index(at.1, size.1);
    let px = |x: u32, y: u32| rd(base.wrapping_add(y.wrapping_mul(stride)).wrapping_add(x));
    bilinear(px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1), fx, fy)
}

/// `video_pixel`: the video layer's RGB pixel at output (`x`, `y`).
#[allow(clippy::many_single_char_names, reason = "the model's names")]
fn video_pixel(rd: &dyn Fn(u32) -> u8, v: &VideoLayer, x: u32, y: u32) -> [u8; 3] {
    let (n, m) = (x.wrapping_sub(v.dst_x), y.wrapping_sub(v.dst_y));
    let chroma = ((v.src_w + 1) >> 1, (v.src_h + 1) >> 1);
    let luma_at = (acc(v.offs_x, n, v.step_x), acc(v.offs_y, m, v.step_y));
    let chroma_at = (acc(v.coffs_x, n, v.cstep_x), acc(v.coffs_y, m, v.cstep_y));
    let luma = plane_sample(rd, v.base_y, v.stride_y, (v.src_w, v.src_h), luma_at);
    let u = plane_sample(rd, v.base_u, v.stride_c, chroma, chroma_at);
    let vv = plane_sample(rd, v.base_v, v.stride_c, chroma, chroma_at);
    yuv_to_rgb(&v.csc, luma, u, vv)
}

/// `sprite_texel` (ABI 1.6): pixel `idx` of line `line` of `sp`'s source,
/// decoded to R, G, B, A: the RGB layers' formats, ARGB4444, or an index
/// into one of the block's palettes; `SWAP_RB` exchanges red and blue in
/// all of them.
pub fn sprite_texel(
    rd: &dyn Fn(u32) -> u8,
    cfg: &Config,
    sp: &Sprite,
    line: u32,
    idx: u32,
) -> [u8; 4] {
    let bpp = sp.fmt.bytes();
    let addr = sp
        .base
        .wrapping_add(line.wrapping_mul(sp.stride))
        .wrapping_add(idx.wrapping_mul(bpp));
    let mut p = word_at(rd, addr, bpp);
    if sp.fmt.palettized() {
        let e = cfg
            .spr_pal
            .wrapping_add(sp.pal * SPR_PAL_SIZE)
            .wrapping_add(4 * p);
        p = word_at(rd, e, 4);
    }
    let [blue, green, red, alpha] = p.to_le_bytes();
    let mut px = match sp.fmt as u32 {
        0 => [red, green, blue, 255],
        1 | 2 | 6 | 7 => [red, green, blue, alpha],
        3 => [
            low(((p >> 11) & 31) << 3 | ((p >> 13) & 7)),
            low(((p >> 5) & 63) << 2 | ((p >> 9) & 3)),
            low((p & 31) << 3 | ((p >> 2) & 7)),
            255,
        ],
        4 => [
            low(((p >> 10) & 31) << 3 | ((p >> 12) & 7)),
            low(((p >> 5) & 31) << 3 | ((p >> 7) & 7)),
            low((p & 31) << 3 | ((p >> 2) & 7)),
            if (p >> 15) & 1 != 0 { 255 } else { 0 },
        ],
        // ARGB4444
        _ => [
            low(((p >> 8) & 15) * 17),
            low(((p >> 4) & 15) * 17),
            low((p & 15) * 17),
            low(((p >> 12) & 15) * 17),
        ],
    };
    if sp.swap_rb {
        px.swap(0, 2);
    }
    px
}

/// `sprite_pixel`: `sp`'s pixel `n` on output line `y`, at the
/// background's positions, nearest or bilinear.
pub fn sprite_pixel(rd: &dyn Fn(u32) -> u8, cfg: &Config, sp: &Sprite, n: u32, y: u32) -> [u8; 4] {
    let ay = acc(sp.offs_y, y.wrapping_sub(sp.dst_y), sp.step_y);
    let ax = acc(sp.offs_x, n, sp.step_x);
    if sp.bilinear {
        let (x0, x1, fx) = bilinear_index(ax, sp.src_w);
        let (y0, y1, fy) = bilinear_index(ay, sp.src_h);
        let t = [
            sprite_texel(rd, cfg, sp, y0, x0),
            sprite_texel(rd, cfg, sp, y0, x1),
            sprite_texel(rd, cfg, sp, y1, x0),
            sprite_texel(rd, cfg, sp, y1, x1),
        ];
        return std::array::from_fn(|c| bilinear(t[0][c], t[1][c], t[2][c], t[3][c], fx, fy));
    }
    sprite_texel(
        rd,
        cfg,
        sp,
        nearest_index(ay, sp.src_h),
        nearest_index(ax, sp.src_w),
    )
}

/// `sprite_line` (ABI 1.6): for each pixel of output line `y` (`w`
/// pixels), the sprite drawn there and its pixel `n`, if any. The line's
/// spans are the first `SPR_LINE_MAX` drawn sprites, in list order, whose
/// rows hold `y`; a walker goes along the line and, at each pixel `x`,
/// starts the next span when that span's `dst_x <= x` (one span a pixel),
/// which then draws its pixel `n` at `x + n` until its `dst_x + dst_w`; a
/// span that starts cuts the one before it.
#[must_use]
pub fn sprite_line(cfg: &Config, y: u32, w: u32) -> Vec<Option<(usize, u32)>> {
    let spans: Vec<usize> = (0..cfg.spr.len())
        .filter(|&i| cfg.spr_ok[i] && inside(y, cfg.spr[i].dst_y, cfg.spr[i].dst_h))
        .take(SPR_LINE_MAX)
        .collect();
    let (mut p, mut cur, mut x0, mut x1) = (0, None, 0, 0);
    (0..w)
        .map(|x| {
            if p < spans.len() && cfg.spr[spans[p]].dst_x <= x {
                let i = spans[p];
                p += 1;
                cur = Some(i);
                x0 = x;
                x1 = cfg.spr[i].dst_x + cfg.spr[i].dst_w;
            }
            cur.filter(|_| x < x1).map(|i| (i, x - x0))
        })
        .collect()
}

/// `mst_ref_compose` in the table's mode: the `w` x `h` frame (RGB bytes,
/// raster order) of `cfg`, bottom to top `bg_color`, the background, the
/// video, the sprites, the UI (with `VIDEO_ABOVE_UI`: the background, the
/// sprites, the UI, the video).
///
/// # Panics
///
/// Without a table in use (`cfg.desc_mode` false: the official menu's
/// frame).
#[must_use]
#[allow(
    clippy::many_single_char_names,
    reason = "the model's names: the output's w, h, x, y, the layers' v"
)]
pub fn compose(rd: &dyn Fn(u32) -> u8, cfg: &Config, w: u32, h: u32) -> Vec<u8> {
    assert!(cfg.desc_mode, "only the table's mode is modelled");
    let [ui, bg, l2] = &cfg.layers;
    let v = &cfg.video;
    let over = |o: &mut [u8; 3], s: [u8; 4], a: u8, op: u8, premul: bool| {
        for (c, o) in o.iter_mut().enumerate() {
            *o = blend(s[c], *o, a, op, premul);
        }
    };
    let [color_b, color_g, color_r, _] = cfg.bg_color.to_le_bytes();
    let mut rgb = Vec::new();
    for y in 0..h {
        let ui_y = ui.enable && inside(y, ui.dst_y, ui.dst_h);
        let bg_y = bg.enable && inside(y, bg.dst_y, bg.dst_h);
        let l2_y = l2.enable && inside(y, l2.dst_y, l2.dst_h);
        let v_y = v.enable && inside(y, v.dst_y, v.dst_h);
        let line = sprite_line(cfg, y, w.min(MAX_OUT_W));
        for x in 0..w {
            let mut o = [color_r, color_g, color_b];
            if bg_y && inside(x, bg.dst_x, bg.dst_w) {
                let px = rgb_pixel(rd, bg, x, y);
                over(
                    &mut o,
                    px,
                    px[3],
                    bg.opacity,
                    bg.fmt == RgbFormat::Pargb8888,
                );
            }
            // 1.7: layer 2, right over the background
            if l2_y && inside(x, l2.dst_x, l2.dst_w) {
                let px = rgb_pixel(rd, l2, x, y);
                over(
                    &mut o,
                    px,
                    px[3],
                    l2.opacity,
                    l2.fmt == RgbFormat::Pargb8888,
                );
            }
            let vid = (v_y && inside(x, v.dst_x, v.dst_w)).then(|| {
                let [r, g, b] = video_pixel(rd, v, x, y);
                [r, g, b, 255]
            });
            let uip = (ui_y && inside(x, ui.dst_x, ui.dst_w)).then(|| rgb_pixel(rd, ui, x, y));
            let spr = line
                .get(x as usize)
                .copied()
                .flatten()
                .map(|(i, n)| (&cfg.spr[i], sprite_pixel(rd, cfg, &cfg.spr[i], n, y)));
            let video = |o: &mut [u8; 3]| {
                if let Some(p) = vid {
                    over(o, p, 255, v.opacity, false);
                }
            };
            let sprite = |o: &mut [u8; 3]| {
                if let Some((s, p)) = spr {
                    over(o, p, p[3], s.opacity, s.fmt.premultiplied());
                }
            };
            let user = |o: &mut [u8; 3]| {
                if let Some(p) = uip {
                    over(o, p, p[3], ui.opacity, ui.fmt == RgbFormat::Pargb8888);
                }
            };
            // the sprites lie right under the UI
            if cfg.video_above_ui {
                sprite(&mut o);
                user(&mut o);
                video(&mut o);
            } else {
                video(&mut o);
                sprite(&mut o);
                user(&mut o);
            }
            rgb.extend_from_slice(&o);
        }
    }
    rgb
}
