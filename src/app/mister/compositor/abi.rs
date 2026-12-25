//! `mister::compositor::abi`: not an ES file. The ABI, version 1.0, of
//! MiSTerStation's menu core, ported from its `model/mst_abi.h`: the
//! descriptor table (the UI, the background and its twin layer 2, whose
//! descriptor lies apart at `L2_ADDR`, and the video) and the status
//! block; and the formulas of its bit-exact reference model
//! (`model/mst_ref.c`) that MiSTerStation needs: the descriptor's packing
//! and the colour matrices; with the `perf-stats` feature, the bilinear
//! sample of the PC's simulated page layer too. The rest of the model
//! (the other per-pixel formulas, the frames of the four layers, the scale
//! steps, the unpacking) and the ABI's values MiSTerStation does not use
//! are built for the tests only ([`model`], `#[cfg(test)]`), which check
//! what the core will show. See `docs/porting/mister-fpga.md` and the
//! core's `docs/compositor-abi.md`.
//!
//! The values are checked against the C model's own outputs, recorded in
//! `tests/fixtures/mister/compositor_model.txt`.

#[cfg(test)]
pub mod model;
#[cfg(test)]
pub use model::*;

/// Physical address of the descriptor table (256 bytes).
pub const DESC_ADDR: u32 = 0x2180_0000;
/// Size of the descriptor table in bytes.
pub const DESC_SIZE: usize = 256;
/// 32-bit words of the descriptor table.
pub const DESC_WORDS: usize = DESC_SIZE / 4;
/// Physical address of the status block the core writes after each read.
pub const STAT_ADDR: u32 = DESC_ADDR + 0x100;
/// Size of the status block in bytes.
#[cfg(test)]
pub const STAT_SIZE: usize = 40;

/// Free DDR the core never touches, for MiSTerStation's buffers: from
/// right after the descriptor's page to `0x21FFFFFF` (the pictures of a
/// moving background; the video ring is in the second region)...
pub const BUF0_ADDR: u32 = DESC_ADDR + 0x1000;
pub const BUF0_SIZE: u32 = 0x0080_0000 - 0x1000;
/// ... and after Main's three framebuffers, to `0x23FFFFFF`.
pub const BUF1_ADDR: u32 = 0x237B_B000;
pub const BUF1_SIZE: u32 = 0x2400_0000 - 0x237B_B000;

/// `"MSTC"`.
pub const MAGIC: u32 = 0x4354_534D;
/// `"MSTS"`.
pub const STAT_MAGIC: u32 = 0x5354_534D;
/// Major 1 (high half), minor 0: the descriptor table's, the compositor's
/// status's and the rasterizer's status's ([`supported`]).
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
// 0x018 - 0x01F: reserved, written 0

pub const FLAG_ENABLE: u32 = 1 << 0;
#[cfg(test)]
pub const FLAG_VIDEO_ABOVE_UI: u32 = 1 << 1;
/// The descriptor of layer 2 at [`L2_ADDR`] is valid (without it the core
/// does not read what lies there).
pub const FLAG_LAYER2: u32 = 1 << 2;
/// Layer 2's descriptor, laid out as an RGB layer, in the table's
/// page after the status block.
pub const L2_ADDR: u32 = DESC_ADDR + 0x200;
/// Its little-endian words.
pub const L2_WORDS: usize = 16;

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
/// The background and layer 2 sampled bilinearly (reserved on the UI
/// layer).
pub const CTRL_BILINEAR: u32 = 1 << 9;

/// `MST_CTRL_FMT(f)`.
pub const fn ctrl_fmt(f: u32) -> u32 {
    (f & 7) << 4
}

/// `MST_CTRL_OPACITY(o)`.
pub const fn ctrl_opacity(o: u32) -> u32 {
    (o & 0xFF) << 16
}

/// Pixel formats of the RGB layers (`enum mst_rgb_fmt`); MiSTerStation
/// writes the first and the premultiplied one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum RgbFormat {
    /// `u32 0xXXRRGGBB`, opaque.
    #[default]
    Xrgb8888 = 0,
    /// `u32 0xAARRGGBB`, straight alpha.
    #[cfg(test)]
    Argb8888 = 1,
    /// `u32 0xAARRGGBB`, premultiplied alpha.
    Pargb8888 = 2,
    /// `u16 RRRRRGGGGGGBBBBB`, opaque.
    Rgb565 = 3,
    /// `u16 ARRRRRGGGGGBBBBB`, 1-bit alpha.
    #[cfg(test)]
    Argb1555 = 4,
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
/// The underrun events since the core started, written after
/// the events (`perf-stats` builds log them).
#[cfg(any(test, feature = "perf-stats"))]
pub const S_EV_COUNT: usize = 0x28;
/// The last [`EV_SLOTS`] underrun events, event `n` at slot
/// `n % EV_SLOTS`, [`EV_BYTES`] each.
#[cfg(any(test, feature = "perf-stats"))]
pub const S_EVENTS: usize = 0x30;
#[cfg(any(test, feature = "perf-stats"))]
pub const EV_SLOTS: u32 = 4;
#[cfg(any(test, feature = "perf-stats"))]
pub const EV_BYTES: usize = 16;
/// Checksum of the last composed frame (not used by MiSTerStation: its
/// definition may change).
#[cfg(test)]
pub const S_CHECKSUM: usize = 0x20;

// the `state` word's bits (MiSTerStation reads only `ST_FB_SHOWN`, for its
// two UI pages; the core's diagnostics tools read the others)
#[cfg(test)]
pub const ST_DESC_ACTIVE: u32 = 1 << 0;
/// Main shows the framebuffer.
pub const ST_FB_SHOWN: u32 = 1 << 1;
#[cfg(test)]
pub const ST_LFB_EN: u32 = 1 << 2;
#[cfg(test)]
pub const ST_TORN: u32 = 1 << 3;
#[cfg(test)]
pub const ST_GUARD: u32 = 1 << 4;
#[cfg(test)]
pub const ST_BAD_MAGIC: u32 = 1 << 5;
#[cfg(test)]
pub const ST_DISABLED: u32 = 1 << 6;
#[cfg(test)]
pub const ST_NOISE: u32 = 1 << 7;
/// The core cleared the cores' DDR3 (`0x24000000` to `0x3FFFFFFF`) since
/// its load: layers and textures may lie there.
pub const ST_DDR3_CLEARED: u32 = 1 << 11;

/// An underrun event, a run of consecutive late lines of one
/// frame (the status block's `underruns` counts its lines). The layers
/// are bit masks: bit 0 the UI, 1 the background, 2 layer 2, 3 the video.
#[cfg(any(test, feature = "perf-stats"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // (the core's flags as they are)
pub struct UnderrunEvent {
    /// Its first line.
    pub line: u32,
    /// Its length in lines (saturated at 4095).
    pub lines: u32,
    /// The layers late on one of its lines.
    pub late: u32,
    /// The layers one of its lines shows.
    pub shown: u32,
    /// The frame (`frame` of the status) of its first line.
    pub frame: u32,
    /// The core's port's longest wait for read data since the last line
    /// on time, in 133.33 MHz clocks (saturated).
    pub wait1: u32,
    /// The second port's, likewise.
    pub wait2: u32,
    /// The line being fetched at its first line.
    pub fetch: u32,
    /// The fetch state machine's state then.
    pub state: u32,
    /// The UI layer was magnified (a half-size page).
    pub half: bool,
    /// The rasterizer drew since the last line on time.
    pub raster: bool,
}

#[cfg(any(test, feature = "perf-stats"))]
impl UnderrunEvent {
    /// The event of the core's four words.
    #[must_use]
    pub fn from_words(w: [u32; 4]) -> Self {
        Self {
            line: w[0] & 0xFFF,
            lines: w[0] >> 12 & 0xFFF,
            late: w[0] >> 24 & 0xF,
            shown: w[0] >> 28,
            frame: w[1],
            wait1: w[2] & 0xFFFF,
            wait2: w[2] >> 16,
            fetch: w[3] & 0xFFF,
            state: w[3] >> 12 & 0x1F,
            half: w[3] & 1 << 17 != 0,
            raster: w[3] & 1 << 18 != 0,
        }
    }
}

/// Whether a core whose status says `version` speaks this ABI: major 1,
/// whatever its minor (a later one only adds what a table of
/// [`VERSION`] leaves at 0). Any other core is unknown.
#[must_use]
pub fn supported(version: u32) -> bool {
    version >> 16 == VERSION >> 16
}

// limits
/// The HDMI mode's active size.
#[cfg(test)]
pub const MAX_OUT_W: u32 = 2048;
#[cfg(test)]
pub const MAX_OUT_H: u32 = 2048;
/// RGB layer source width.
#[cfg(test)]
pub const MAX_RGB_W: u32 = 2040;
/// Video luma width (chroma: half).
pub const MAX_VIDEO_W: u32 = 2032;

// ---- colour matrices --------------------------------------------------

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
/// BT.601, full range (JPEG).
pub const CSC_BT601_FULL: Csc = Csc {
    c: [8192, 0, 11485, 8192, -2819, -5850, 8192, 14516, 0],
    y_off: 0,
};

/// A `saturation` of 1 in [`Csc::saturated`]'s 8-bit fixed point.
pub const SATURATION_ONE: i32 = 256;

impl Csc {
    /// The matrix followed by Batocera's `saturation` mix of the color it
    /// gives (`mix(gray, rgb, s)`, `gray = dot(rgb, (0.34, 0.55, 0.11))`,
    /// the software path's `renderer::effects`), `s256` the saturation in
    /// the 8-bit fixed point that path applies: one linear map, so one
    /// matrix. The core clamps the result once, where the software path
    /// clamps the converted color, then the mixed one: the two agree to
    /// rounding inside the RGB cube, and differ only for the colors a
    /// video's YUV gives outside it (`s256` up to 256 keeps the mix inside
    /// the cube). `None` when a coefficient leaves the matrix's range
    /// (an over-saturation of about 1.8 and more).
    #[must_use]
    pub fn saturated(&self, s256: i32) -> Option<Csc> {
        // the gray's weights in 16-bit fixed point, the mix in 24-bit
        const GRAY: [i64; 3] = [22_282, 36_045, 7_209];
        if s256 == SATURATION_ONE {
            return Some(*self);
        }
        let s = i64::from(s256);
        let one = i64::from(SATURATION_ONE);
        let mut matrix = [0i16; 9];
        for (row, out_row) in matrix.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            for (col, out) in out_row.iter_mut().enumerate() {
                let sum: i64 = (0..3)
                    .map(|j| {
                        let own = if j == row { s << 16 } else { 0 };
                        ((one - s) * GRAY[j] + own) * i64::from(self.c[3 * j + col])
                    })
                    .sum();
                // rounded to the nearest
                *out = i16::try_from((sum + (1 << 23)) >> 24).ok()?;
            }
        }
        Some(Csc {
            c: matrix,
            y_off: self.y_off,
        })
    }
}

// ---- bilinear sampling -------------------------------------------------

/// `mst_bilinear`: `a` / `b` the left and right samples of the top line,
/// `c` / `d` of the bottom line, `fx` / `fy` 8-bit fractions.
#[cfg(any(test, feature = "perf-stats"))]
#[must_use]
pub fn bilinear(a: u8, b: u8, c: u8, d: u8, fx: u8, fy: u8) -> u8 {
    let (a, b, c, d) = (i32::from(a), i32::from(b), i32::from(c), i32::from(d));
    let (fx, fy) = (i32::from(fx), i32::from(fy));
    let ht = a * 256 + (b - a) * fx;
    let hb = c * 256 + (d - c) * fx;
    let v = ht * 256 + (hb - ht) * fy + 32768;
    // (0 to 255: a weighted mean of four bytes)
    u8::try_from(v >> 16).unwrap_or(u8::MAX)
}

/// `mst_bilinear_index`: the two source indices and the 8-bit fraction of
/// a 16.16 accumulator, in a source of `n` pixels (`n` at least 1).
#[cfg(any(test, feature = "perf-stats"))]
#[must_use]
pub fn bilinear_index(acc: i32, n: u32) -> (u32, u32, u8) {
    let fl = acc.cast_unsigned() >> 16;
    let [_, f, ..] = acc.to_le_bytes();
    if acc < 0 {
        (0, 0, f)
    } else if fl >= n - 1 {
        (n - 1, n - 1, f)
    } else {
        (fl, fl + 1, f)
    }
}

// ---- descriptor -------------------------------------------------------

/// An RGB layer (`struct mst_rgb_layer`).
#[allow(
    clippy::struct_excessive_bools,
    reason = "the ctrl word's flags, as the model's struct holds them"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RgbLayer {
    pub enable: bool,
    /// UI only: base, stride, size and pixel layout from Main's
    /// framebuffer registers.
    pub follow_lfb: bool,
    pub swap_rb: bool,
    /// Background and layer 2 only: sampled bilinearly,
    /// else nearest.
    pub bilinear: bool,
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
    /// Layer 2, at [`L2_ADDR`], shown with [`FLAG_LAYER2`].
    pub layer2: RgbLayer,
}

fn word(off: usize) -> usize {
    off / 4
}

fn pack_rgb(l: &RgbLayer, w: &mut [u32]) {
    w[word(L_CTRL)] = if l.enable { CTRL_EN } else { 0 }
        | if l.follow_lfb { CTRL_FOLLOW_LFB } else { 0 }
        | ctrl_fmt(l.fmt as u32)
        | if l.swap_rb { CTRL_SWAP_RB } else { 0 }
        | if l.bilinear { CTRL_BILINEAR } else { 0 }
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

/// Two signed 16-bit halves of a word.
fn halves(lo: i16, hi: i16) -> u32 {
    u32::from(lo as u16) | u32::from(hi as u16) << 16
}

impl Descriptor {
    /// `mst_desc_pack`: the table's 64 little-endian words (magic and
    /// version included, reserved fields zero).
    #[must_use]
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

    /// `mst_layer2_pack`: layer 2's 16 words at [`L2_ADDR`].
    #[must_use]
    pub fn pack_layer2(&self) -> [u32; L2_WORDS] {
        let mut w = [0u32; L2_WORDS];
        pack_rgb(&self.layer2, &mut w);
        w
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

    /// The magic and a version of this ABI ([`supported`]): a status block
    /// MiSTerStation's core wrote (which may be a stale one, left in DDR by
    /// a core that is no longer loaded).
    pub fn is_valid(&self) -> bool {
        self.magic == STAT_MAGIC && supported(self.version)
    }
}

/// Whether `seq` is at or after `since` in the sequence's wrapping order
/// (a descriptor published at `since` or later is in use).
pub fn seq_reached(seq: u32, since: u32) -> bool {
    seq.wrapping_sub(since) as i32 >= 0
}

#[cfg(test)]
mod tests;
