//! The parts of the menu core's bit-exact reference model
//! (`model/mst_ref.c`, `model/mst_abi.h`) that only the tests use: the
//! per-pixel formulas (blending, bilinear sampling, YUV to RGB), the scale
//! steps of a whole picture, and the descriptor's unpacking. They check
//! what the core will show from the tables MiSTerStation writes, against
//! the C model's own outputs (`tests/fixtures/mister/compositor_model.txt`);
//! MiSTerStation itself never computes a pixel of the composition.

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

/// `mst_bilinear`: `a` / `b` the left and right samples of the top line,
/// `c` / `d` of the bottom line, `fx` / `fy` 8-bit fractions.
pub fn bilinear(a: u8, b: u8, c: u8, d: u8, fx: u8, fy: u8) -> u8 {
    let (a, b, c, d) = (i32::from(a), i32::from(b), i32::from(c), i32::from(d));
    let (fx, fy) = (i32::from(fx), i32::from(fy));
    let ht = a * 256 + (b - a) * fx;
    let hb = c * 256 + (d - c) * fx;
    let v = ht * 256 + (hb - ht) * fy + 32768;
    (v >> 16) as u8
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

/// `mst_bilinear_index`: the two source indices and the 8-bit fraction of
/// a 16.16 accumulator.
pub fn bilinear_index(acc: i32, n: u32) -> (u32, u32, u8) {
    let fl = (acc as u32) >> 16;
    let f = ((acc as u32) >> 8) as u8;
    if acc < 0 {
        (0, 0, f)
    } else if fl >= n - 1 {
        (n - 1, n - 1, f)
    } else {
        (fl, fl + 1, f)
    }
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
