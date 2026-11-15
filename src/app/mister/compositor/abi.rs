//! `mister::compositor::abi`: not an ES file. The descriptor ABI (version
//! 1.0) of MiSTerStation's menu core, ported from its `model/mst_abi.h`, and
//! the formulas of its bit-exact reference model (`model/mst_ref.c`) that
//! MiSTerStation needs: the descriptor's packing, the scale steps and
//! offsets, the colour matrices, and the per-pixel formulas (blending,
//! bilinear sampling, YUV to RGB) the tests use to check what the core
//! will show. See `docs/porting/mister-fpga.md` and the core's
//! `docs/compositor-abi.md`.
//!
//! The values are checked against the C model's own outputs, recorded in
//! `tests/fixtures/mister/compositor_model.txt`.

/// Physical address of the descriptor table (256 bytes).
pub const DESC_ADDR: u32 = 0x2180_0000;
/// Size of the descriptor table in bytes.
pub const DESC_SIZE: usize = 256;
/// 32-bit words of the descriptor table.
pub const DESC_WORDS: usize = DESC_SIZE / 4;
/// Physical address of the status block the core writes after each read.
pub const STAT_ADDR: u32 = DESC_ADDR + 0x100;
/// Size of the status block in bytes.
pub const STAT_SIZE: usize = 40;

/// Free DDR the core never touches, for MiSTerStation's buffers: from
/// right after the descriptor's page to `0x21FFFFFF`...
pub const BUF0_ADDR: u32 = DESC_ADDR + 0x1000;
pub const BUF0_SIZE: u32 = 0x0080_0000 - 0x1000;
/// ... and after Main's three framebuffers, to `0x23FFFFFF`.
pub const BUF1_ADDR: u32 = 0x237B_B000;
pub const BUF1_SIZE: u32 = 0x2400_0000 - 0x237B_B000;

/// `"MSTC"`.
pub const MAGIC: u32 = 0x4354_534D;
/// `"MSTS"`.
pub const STAT_MAGIC: u32 = 0x5354_534D;
/// Major 1 (high half), minor 0.
pub const VERSION: u32 = 0x0001_0000;

// header
pub const OFF_MAGIC: usize = 0x000;
pub const OFF_VERSION: usize = 0x004;
/// Sequence lock: odd while being written.
pub const OFF_SEQ: usize = 0x008;
pub const OFF_FLAGS: usize = 0x00C;
/// `0x00RRGGBB`.
pub const OFF_BG_COLOR: usize = 0x010;
/// 0, or Main's framebuffer `width | height << 16`.
pub const OFF_LFB_GUARD: usize = 0x014;

pub const FLAG_ENABLE: u32 = 1 << 0;
pub const FLAG_VIDEO_ABOVE_UI: u32 = 1 << 1;

// RGB layers (UI, background): 64 bytes each
pub const OFF_UI: usize = 0x020;
pub const OFF_BG: usize = 0x060;
pub const L_CTRL: usize = 0x00;
pub const L_BASE: usize = 0x04;
pub const L_STRIDE: usize = 0x08;
pub const L_SRC: usize = 0x0C;
pub const L_DST_POS: usize = 0x10;
pub const L_DST_SIZE: usize = 0x14;
pub const L_STEP_X: usize = 0x18;
pub const L_STEP_Y: usize = 0x1C;
pub const L_OFFS_X: usize = 0x20;
pub const L_OFFS_Y: usize = 0x24;

pub const CTRL_EN: u32 = 1 << 0;
pub const CTRL_FOLLOW_LFB: u32 = 1 << 1;
pub const CTRL_SWAP_RB: u32 = 1 << 8;

/// `MST_CTRL_FMT(f)`.
pub const fn ctrl_fmt(f: u32) -> u32 {
    (f & 7) << 4
}

/// `MST_CTRL_OPACITY(o)`.
pub const fn ctrl_opacity(o: u32) -> u32 {
    (o & 0xFF) << 16
}

/// Pixel formats of the RGB layers (`enum mst_rgb_fmt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum RgbFormat {
    /// `u32 0xXXRRGGBB`, opaque.
    #[default]
    Xrgb8888 = 0,
    /// `u32 0xAARRGGBB`, straight alpha.
    Argb8888 = 1,
    /// `u32 0xAARRGGBB`, premultiplied alpha.
    Pargb8888 = 2,
    /// `u16 RRRRRGGGGGGBBBBB`, opaque.
    Rgb565 = 3,
    /// `u16 ARRRRRGGGGGBBBBB`, 1-bit alpha.
    Argb1555 = 4,
}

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

// video layer: 64 bytes
pub const OFF_VIDEO: usize = 0x0A0;
pub const V_CTRL: usize = 0x00;
pub const V_BASE_Y: usize = 0x04;
pub const V_BASE_U: usize = 0x08;
pub const V_BASE_V: usize = 0x0C;
pub const V_STRIDES: usize = 0x10;
pub const V_SRC: usize = 0x14;
pub const V_DST_POS: usize = 0x18;
pub const V_DST_SIZE: usize = 0x1C;
pub const V_STEP_X: usize = 0x20;
pub const V_STEP_Y: usize = 0x24;
pub const V_OFFS_X: usize = 0x28;
pub const V_OFFS_Y: usize = 0x2C;
pub const V_CSTEP_X: usize = 0x30;
pub const V_CSTEP_Y: usize = 0x34;
pub const V_COFFS_X: usize = 0x38;
pub const V_COFFS_Y: usize = 0x3C;

// colour matrix: signed Q13 coefficients, y offset
pub const OFF_CSC: usize = 0x0E0;
pub const C_R: usize = 0x00;
pub const C_RV_GY: usize = 0x04;
pub const C_G: usize = 0x08;
pub const C_B: usize = 0x0C;
pub const C_BV_YOFF: usize = 0x10;

// status block, written by the core after each read
pub const S_MAGIC: usize = 0x00;
pub const S_VERSION: usize = 0x04;
/// Frames since the core started.
pub const S_FRAME: usize = 0x08;
/// Sequence of the descriptor in use.
pub const S_SEQ: usize = 0x0C;
pub const S_STATE: usize = 0x10;
/// Lines shown before their data arrived.
pub const S_UNDERRUNS: usize = 0x14;
/// Output `width | height << 16`.
pub const S_OUT_SIZE: usize = 0x18;
/// Main's framebuffer `width | height << 16`.
pub const S_LFB_SIZE: usize = 0x1C;
/// Checksum of the last composed frame (not used by MiSTerStation: its
/// definition may change).
pub const S_CHECKSUM: usize = 0x20;

pub const ST_DESC_ACTIVE: u32 = 1 << 0;
pub const ST_FB_SHOWN: u32 = 1 << 1;
pub const ST_LFB_EN: u32 = 1 << 2;
pub const ST_TORN: u32 = 1 << 3;
pub const ST_GUARD: u32 = 1 << 4;
pub const ST_BAD_MAGIC: u32 = 1 << 5;
pub const ST_DISABLED: u32 = 1 << 6;
pub const ST_NOISE: u32 = 1 << 7;

// limits
/// The HDMI mode's active size.
pub const MAX_OUT_W: u32 = 2048;
pub const MAX_OUT_H: u32 = 2048;
/// RGB layer source width.
pub const MAX_RGB_W: u32 = 2040;
/// Video luma width (chroma: half).
pub const MAX_VIDEO_W: u32 = 2032;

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

/// A colour matrix: coefficients in signed Q13 (8192 = 1.0), in the order
/// `ry ru rv gy gu gv by bu bv`, and the luma offset (`struct mst_csc`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Csc {
    pub c: [i16; 9],
    pub y_off: u8,
}

/// BT.601, limited range (what libswscale uses by default for every
/// limited-range YUV picture).
pub const CSC_BT601_LIMITED: Csc = Csc {
    c: [9539, 0, 13075, 9539, -3209, -6660, 9539, 16525, 0],
    y_off: 16,
};
/// BT.709, limited range.
pub const CSC_BT709_LIMITED: Csc = Csc {
    c: [9539, 0, 14686, 9539, -1747, -4366, 9539, 17305, 0],
    y_off: 16,
};
/// BT.601, full range (JPEG).
pub const CSC_BT601_FULL: Csc = Csc {
    c: [8192, 0, 11485, 8192, -2819, -5850, 8192, 14516, 0],
    y_off: 0,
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

/// An RGB layer (`struct mst_rgb_layer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RgbLayer {
    pub enable: bool,
    /// UI only: base, stride, size and pixel layout from Main's
    /// framebuffer registers.
    pub follow_lfb: bool,
    pub swap_rb: bool,
    pub fmt: RgbFormat,
    pub opacity: u8,
    pub base: u32,
    pub stride: u32,
    pub src_w: u32,
    pub src_h: u32,
    pub dst_x: u32,
    pub dst_y: u32,
    pub dst_w: u32,
    pub dst_h: u32,
    pub step_x: u32,
    pub step_y: u32,
    pub offs_x: i32,
    pub offs_y: i32,
}

/// The video layer (`struct mst_video_layer`): planar YUV 4:2:0 (I420).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VideoLayer {
    pub enable: bool,
    /// 0 = I420; any other value disables the layer.
    pub fmt: u32,
    pub opacity: u8,
    pub base_y: u32,
    pub base_u: u32,
    pub base_v: u32,
    pub stride_y: u32,
    pub stride_c: u32,
    pub src_w: u32,
    pub src_h: u32,
    pub dst_x: u32,
    pub dst_y: u32,
    pub dst_w: u32,
    pub dst_h: u32,
    pub step_x: u32,
    pub step_y: u32,
    pub cstep_x: u32,
    pub cstep_y: u32,
    pub offs_x: i32,
    pub offs_y: i32,
    pub coffs_x: i32,
    pub coffs_y: i32,
    pub csc: Csc,
}

/// The descriptor table (`struct mst_desc`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Descriptor {
    pub seq: u32,
    pub flags: u32,
    pub bg_color: u32,
    pub lfb_guard: u32,
    pub ui: RgbLayer,
    pub bg: RgbLayer,
    pub video: VideoLayer,
}

fn word(off: usize) -> usize {
    off / 4
}

fn pack_rgb(l: &RgbLayer, w: &mut [u32]) {
    w[word(L_CTRL)] = if l.enable { CTRL_EN } else { 0 }
        | if l.follow_lfb { CTRL_FOLLOW_LFB } else { 0 }
        | ctrl_fmt(l.fmt as u32)
        | if l.swap_rb { CTRL_SWAP_RB } else { 0 }
        | ctrl_opacity(u32::from(l.opacity));
    w[word(L_BASE)] = l.base;
    w[word(L_STRIDE)] = l.stride & 0xFFFF;
    w[word(L_SRC)] = (l.src_w & 0xFFFF) | l.src_h << 16;
    w[word(L_DST_POS)] = (l.dst_x & 0xFFFF) | l.dst_y << 16;
    w[word(L_DST_SIZE)] = (l.dst_w & 0xFFFF) | l.dst_h << 16;
    w[word(L_STEP_X)] = l.step_x;
    w[word(L_STEP_Y)] = l.step_y;
    w[word(L_OFFS_X)] = l.offs_x as u32;
    w[word(L_OFFS_Y)] = l.offs_y as u32;
}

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

/// Two signed 16-bit halves of a word.
fn halves(lo: i16, hi: i16) -> u32 {
    u32::from(lo as u16) | u32::from(hi as u16) << 16
}

impl Descriptor {
    /// `mst_desc_pack`: the table's 64 little-endian words (magic and
    /// version included, reserved fields zero).
    pub fn pack(&self) -> [u32; DESC_WORDS] {
        let mut w = [0u32; DESC_WORDS];
        w[word(OFF_MAGIC)] = MAGIC;
        w[word(OFF_VERSION)] = VERSION;
        w[word(OFF_SEQ)] = self.seq;
        w[word(OFF_FLAGS)] = self.flags;
        w[word(OFF_BG_COLOR)] = self.bg_color & 0x00FF_FFFF;
        w[word(OFF_LFB_GUARD)] = self.lfb_guard;
        pack_rgb(&self.ui, &mut w[word(OFF_UI)..word(OFF_UI) + 16]);
        pack_rgb(&self.bg, &mut w[word(OFF_BG)..word(OFF_BG) + 16]);

        let v = &self.video;
        let p = &mut w[word(OFF_VIDEO)..word(OFF_VIDEO) + 16];
        p[word(V_CTRL)] = if v.enable { CTRL_EN } else { 0 }
            | ctrl_fmt(v.fmt)
            | ctrl_opacity(u32::from(v.opacity));
        p[word(V_BASE_Y)] = v.base_y;
        p[word(V_BASE_U)] = v.base_u;
        p[word(V_BASE_V)] = v.base_v;
        p[word(V_STRIDES)] = (v.stride_y & 0xFFFF) | v.stride_c << 16;
        p[word(V_SRC)] = (v.src_w & 0xFFFF) | v.src_h << 16;
        p[word(V_DST_POS)] = (v.dst_x & 0xFFFF) | v.dst_y << 16;
        p[word(V_DST_SIZE)] = (v.dst_w & 0xFFFF) | v.dst_h << 16;
        p[word(V_STEP_X)] = v.step_x;
        p[word(V_STEP_Y)] = v.step_y;
        p[word(V_OFFS_X)] = v.offs_x as u32;
        p[word(V_OFFS_Y)] = v.offs_y as u32;
        p[word(V_CSTEP_X)] = v.cstep_x;
        p[word(V_CSTEP_Y)] = v.cstep_y;
        p[word(V_COFFS_X)] = v.coffs_x as u32;
        p[word(V_COFFS_Y)] = v.coffs_y as u32;

        let c = &v.csc.c;
        let m = &mut w[word(OFF_CSC)..word(OFF_CSC) + 8];
        m[word(C_R)] = halves(c[0], c[1]);
        m[word(C_RV_GY)] = halves(c[2], c[3]);
        m[word(C_G)] = halves(c[4], c[5]);
        m[word(C_B)] = halves(c[6], c[7]);
        m[word(C_BV_YOFF)] = u32::from(c[8] as u16) | u32::from(v.csc.y_off) << 16;
        w
    }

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

/// The status block the core writes once per frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Status {
    pub magic: u32,
    pub version: u32,
    pub frame: u32,
    pub applied_seq: u32,
    pub state: u32,
    pub underruns: u32,
    pub out_w: u32,
    pub out_h: u32,
    pub lfb_w: u32,
    pub lfb_h: u32,
}

impl Status {
    /// The block's first nine words (the checksum is left out).
    pub fn from_words(w: &[u32; 9]) -> Self {
        Self {
            magic: w[S_MAGIC / 4],
            version: w[S_VERSION / 4],
            frame: w[S_FRAME / 4],
            applied_seq: w[S_SEQ / 4],
            state: w[S_STATE / 4],
            underruns: w[S_UNDERRUNS / 4],
            out_w: w[S_OUT_SIZE / 4] & 0xFFFF,
            out_h: w[S_OUT_SIZE / 4] >> 16,
            lfb_w: w[S_LFB_SIZE / 4] & 0xFFFF,
            lfb_h: w[S_LFB_SIZE / 4] >> 16,
        }
    }

    /// The magic and a major version 1: a status block of this ABI (which
    /// may be a stale one, left in DDR by a core that is no longer
    /// loaded).
    pub fn is_valid(&self) -> bool {
        self.magic == STAT_MAGIC && self.version >> 16 == VERSION >> 16
    }
}

/// Whether `seq` is at or after `since` in the sequence's wrapping order
/// (a descriptor published at `since` or later is in use).
pub fn seq_reached(seq: u32, since: u32) -> bool {
    seq.wrapping_sub(since) as i32 >= 0
}

#[cfg(test)]
mod tests;
