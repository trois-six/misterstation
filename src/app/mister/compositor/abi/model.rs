//! The parts of the menu core's bit-exact reference model
//! (`model/mst_ref.c`, `model/mst_abi.h`) that only the tests use: the
//! per-pixel formulas (blending, YUV to RGB; the bilinear sample is in
//! [`super`], the PC's simulated page layer uses it), the RGB layers'
//! pixels, nearest and bilinear (ABI 1.5), and the frames of the
//! background layer, the scale steps of a whole picture, and the
//! descriptor's unpacking. They check what the core will show from the
//! tables MiSTerStation writes, against the C model's own outputs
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

fn unpack_rgb(w: &[u32]) -> RgbLayer {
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
            ui: unpack_rgb(&w[word(OFF_UI)..word(OFF_UI) + 16]),
            bg: unpack_rgb(&w[word(OFF_BG)..word(OFF_BG) + 16]),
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
