//! The `GL_LINEAR` pixel loop of RGBA quads on ARMv7 with NEON (the
//! DE10-Nano). Not an ES file: one of the software renderer's span loops
//! ([`super::rect_spans`]), drawing what its byte-wise loop draws, bit for
//! bit, from planar rows and NEON kernels ([`simd::filter_windows`],
//! [`simd::lerp_tint_over`]):
//!
//! - along a texel row, each group of eight pixel columns takes its two
//!   taps from a window of 16 consecutive texels ([`simd::Window`]: a
//!   footprint below two texels per pixel never spans more), looked up in
//!   NEON registers instead of gathered texel by texel; the filtered rows
//!   are kept planar (eight blue bytes, eight green...), as the next pass
//!   reads them;
//! - between the filtered rows, the tint and the blend over the frame are
//!   one pass per pixel row instead of three (interpolate, then copy to
//!   pixels, then blend);
//! - the columns' set-up (each column's taps, a float computation) is
//!   kept for the last [`SETUPS`] quads: the bands of a repaint draw the
//!   same quads again ([`super::Bands`]), as do the next frames when they
//!   stay.
//!
//! Elsewhere (x86, AArch64) the interleaved loop of [`super::rect_spans`]
//! stays, which LLVM vectorizes there; the scalar twins of the kernels
//! run this loop in the tests. Measured on the DE10-Nano: see
//! `docs/porting/backend-native.md` ("`GL_LINEAR` with NEON").

use std::ops::Range;

use super::simd::{self, Window, Windows};
use super::{Quad, Sampler, argb};

/// Quads whose column set-ups are kept (most recent first).
const SETUPS: usize = 8;

/// Pixel columns per [`Window`].
const LANES: usize = 8;

/// The state of the loop, kept by [`super::Columns`]: the set-ups of the
/// last quads drawn and the two filtered texel rows of the quad being
/// drawn. At most [`SETUPS`] screen rows of windows (4 bytes per pixel
/// column) and two screen rows of filtered texels.
#[derive(Default)]
pub(super) struct Linear {
    setups: Vec<Setup>,
    rows: [Vec<[u8; 32]>; 2],
}

/// The columns of a quad: what [`Sampler::taps`] gives its pixel columns,
/// as windows.
#[derive(Default)]
struct Setup {
    /// `None` while the windows are filled (and after a fill that
    /// unwound): a half-filled set-up matches no quad.
    key: Option<Key>,
    windows: Windows,
    /// The windows whose taps don't fit in 16 texels (a tiled texture
    /// wrapping inside the group): their index and their taps, filtered
    /// one by one.
    spill: Vec<(usize, [u32; 16])>,
}

/// How a quad is drawn ([`Linear::draw`]): its flat color and what its
/// pixels allow.
#[derive(Clone, Copy)]
pub(super) struct Style {
    /// The quad's flat color, `[r, g, b, a]`.
    pub(super) color: [u32; 4],
    /// The texels are all opaque.
    pub(super) opaque: bool,
    /// A half-size motion frame ([`super::Target::built_mips`]).
    pub(super) half: bool,
}

/// What a quad's columns depend on: its pixel columns, the terms of
/// [`Quad::u_linear`] (bits), the sampled level's width (`Quad::sw` is the
/// same width as a float) and wrapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key {
    px0: i32,
    px1: i32,
    u0: u32,
    x0: u32,
    du_dx: u32,
    width: i32,
    repeat: bool,
}

impl Key {
    fn new(sm: &Sampler<'_>, quad: &Quad) -> Self {
        Self {
            px0: quad.px0,
            px1: quad.px1,
            u0: quad.u0.to_bits(),
            x0: quad.x0.to_bits(),
            du_dx: quad.du_dx.to_bits(),
            width: sm.w,
            repeat: sm.repeat,
        }
    }
}

impl Setup {
    /// The windows of the quad's pixel columns `px0..px1`, the last group
    /// padded with the last column: 16 texels each, or 32 when a footprint
    /// of two texels per pixel or more (the logos of a carousel, scaled
    /// down by a bit more than half) spills groups of 16 and 32 spills
    /// fewer.
    fn fill(&mut self, sm: &Sampler<'_>, quad: &Quad) {
        self.fill_windows(sm, quad, false);
        let spilled = self.spill.len();
        if spilled > 0 {
            self.fill_windows(sm, quad, true);
            if self.spill.len() >= spilled {
                self.fill_windows(sm, quad, false);
            }
        }
    }

    /// [`fill`](Self::fill) with windows of 16 texels, or 32 if `wide`.
    fn fill_windows(&mut self, sm: &Sampler<'_>, quad: &Quad, wide: bool) {
        let n = (quad.px1 - quad.px0) as usize;
        let tw = sm.w as u32;
        let span = if wide { 32 } else { 16 };
        let spill = &mut self.spill;
        spill.clear();
        self.windows.fill(wide, |windows| {
            for g in 0..n.div_ceil(LANES) {
                let (mut taps, mut w) = ([0u32; 16], [0u8; LANES]);
                for j in 0..LANES {
                    let px = quad.px0 + (g * LANES + j).min(n - 1) as i32;
                    let (a, b, wt) = sm.taps(quad.u_linear(px), sm.w);
                    (taps[2 * j], taps[2 * j + 1], w[j]) = (a, b, wt as u8);
                }
                let lo = taps.iter().fold(u32::MAX, |m, &t| m.min(t));
                let hi = taps.iter().fold(0, |m, &t| m.max(t));
                // a texture narrower than a window is read from a copy of
                // its row padded to the window (see `Linear::draw`)
                let base = if tw >= span { lo.min(tw - span) } else { 0 };
                if hi - base < span {
                    let tap = |k: usize| (taps[k] - base) as u8;
                    let a = std::array::from_fn(|j| tap(2 * j));
                    let b = std::array::from_fn(|j| tap(2 * j + 1));
                    windows.push(Window::new(base, a, b, w));
                } else {
                    // filtered from the texel row's start, then replaced
                    spill.push((g, taps));
                    windows.push(Window::new(0, [0; LANES], [0; LANES], w));
                }
            }
        });
    }
}

/// [`simd::filter_window_scalar`] of taps given as texel columns of `row`.
fn filter_taps(taps: &[u32; 16], w: &[u8; LANES], row: &[u32]) -> [u8; 32] {
    let mut out = [0; 32];
    for j in 0..LANES {
        let a = row[taps[2 * j] as usize].to_le_bytes();
        let b = row[taps[2 * j + 1] as usize].to_le_bytes();
        for c in 0..4 {
            out[c * LANES + j] = super::lerp_channel(a[c], b[c], w[j]);
        }
    }
    out
}

impl Linear {
    /// The set-up of the quad's columns, first in `setups`: found among
    /// the kept ones or filled, in place of the least recent one.
    fn setup(&mut self, sm: &Sampler<'_>, quad: &Quad) {
        debug_assert_eq!(quad.sw, sm.w as f32);
        let key = Some(Key::new(sm, quad));
        if let Some(i) = self.setups.iter().position(|s| s.key == key) {
            self.setups[..=i].rotate_right(1);
            return;
        }
        if self.setups.len() < SETUPS {
            self.setups.push(Setup::default());
        }
        self.setups.rotate_right(1);
        let setup = &mut self.setups[0];
        setup.key = None;
        setup.fill(sm, quad);
        setup.key = key;
    }

    /// Draws the quad's rows (`row(py)`: the frame's pixels `px0..px1` of
    /// row `py`) with `GL_LINEAR` from the RGBA texels `p` of the sampled
    /// level, tinted by the flat color `c`, blended over the frame: what
    /// the interleaved loop of [`super::rect_spans`] draws, step by step
    /// (the texel rows filtered along the row, kept from one pixel row to
    /// the next while they serve, then interpolated between them,
    /// modulated and blended).
    pub(super) fn draw(
        &mut self,
        frame: &mut [u32],
        row: impl Fn(i32) -> Range<usize>,
        sm: &Sampler<'_>,
        p: &[u32],
        quad: &Quad,
        style: Style,
    ) {
        self.setup(sm, quad);
        let Self {
            setups,
            rows: [h0, h1],
        } = self;
        let setup = &setups[0];
        let groups = setup.windows.get().len();
        // overwritten before they are read: no clearing
        h0.resize(groups, [0; 32]);
        h1.resize(groups, [0; 32]);
        // Opaque texels: three planes are filtered. Under a translucent
        // color the rows still go through the blend of four planes, whose
        // alpha plane is the texels' (255, `lerp_channel` of two 255s):
        // set once for the quad.
        let Style {
            color: c,
            opaque,
            half,
        } = style;
        let store = opaque && c[3] == 255;
        // a half-size frame's image two texel rows per pixel row: the
        // weights near 128 are taken as 128, as `box_filter` does (the
        // rows are then averaged, one `vhadd` per eight bytes)
        let snap = half && super::box_filter::two_rows(quad);
        if opaque && !store {
            for g in h0.iter_mut().chain(h1.iter_mut()) {
                g[24..].fill(255);
            }
        }
        // the flat color as `modulate` factors in the texels' byte order
        // (`mul255(x, 255)` is x: a white color changes nothing)
        let tint = (c != [255; 4]).then(|| argb(c).to_le_bytes());
        let tw = sm.w as usize;
        let span = if setup.windows.wide() { 32 } else { 16 };
        let mut padded = [0u32; 32];
        let mut filter = |y: u32, out: &mut [[u8; 32]]| {
            let texels = &p[y as usize * tw..][..tw];
            let texels = if tw >= span {
                texels
            } else {
                padded[..tw].copy_from_slice(texels);
                &padded[..span]
            };
            if opaque {
                simd::filter_windows_opaque(&setup.windows, texels, out);
            } else {
                simd::filter_windows(&setup.windows, texels, out);
            }
            for (g, taps) in &setup.spill {
                out[*g] = filter_taps(taps, &setup.windows.get()[*g].w, texels);
            }
        };
        // the texel rows filtered in `h0` and `h1`, kept as in the
        // interleaved loop
        let mut held = None;
        // (no taps that spill, texels enough for a window: the rows
        // averaged window by window)
        let average = snap && setup.spill.is_empty() && !setup.windows.wide() && tw >= 16;
        for py in quad.py0..quad.py1 {
            let (y0, y1, wy) = sm.taps(quad.v_linear(py), sm.h);
            let wy = if snap && super::box_filter::NEAR_HALF.contains(&wy) {
                128
            } else {
                wy
            };
            if average && wy == 128 {
                // the texels of the two rows averaged, then the columns'
                // taps picked and interpolated in the average: the rows
                // are one pass, not two (the filtered rows held are not)
                let texel_row = |y: u32| &p[y as usize * tw..][..tw];
                let rows = [texel_row(y0), texel_row(y1)];
                simd::filter_windows_averaged(&setup.windows, rows, h0, opaque);
                held = None;
                if store {
                    simd::lerp_tint_store(&mut frame[row(py)], h0, h0, 128, tint);
                } else {
                    simd::lerp_tint_over(&mut frame[row(py)], h0, h0, 128, tint);
                }
                continue;
            }
            match held {
                Some(rows) if rows == (y0, y1) => {}
                Some((_, below)) if below == y0 => {
                    std::mem::swap(h0, h1);
                    filter(y1, h1);
                }
                // an image drawn upside down (ES's: `v` from 1 to 0) steps
                // up the texel rows: the lower row is the one held
                Some((above, _)) if above == y1 => {
                    std::mem::swap(h0, h1);
                    filter(y0, h0);
                }
                _ => {
                    filter(y0, h0);
                    filter(y1, h1);
                }
            }
            held = Some((y0, y1));
            if store {
                simd::lerp_tint_store(&mut frame[row(py)], h0, h1, wy as u8, tint);
            } else {
                simd::lerp_tint_over(&mut frame[row(py)], h0, h1, wy as u8, tint);
            }
        }
    }
}

/// Whether [`super::rect_spans`] draws `GL_LINEAR` RGBA quads with this
/// loop: with NEON; the tests run it anywhere ([`force`]).
pub(super) fn enabled() -> bool {
    #[cfg(test)]
    if let Some(on) = FORCE.with(std::cell::Cell::get) {
        return on;
    }
    cfg!(neon_asm)
}

#[cfg(test)]
thread_local! {
    static FORCE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Tests: draws `GL_LINEAR` RGBA quads with this loop (`Some(true)`), the
/// interleaved one (`Some(false)`) or the target's (`None`) on this
/// thread.
#[cfg(test)]
pub(super) fn force(on: Option<bool>) {
    FORCE.with(|f| f.set(on));
}

#[cfg(test)]
mod tests {
    use super::super::{Columns, Target, draw, draw_quads, prepare};
    use super::*;
    use crate::core::math::Vec2;
    use crate::core::renderer::{
        Blend, DisplayList, DrawCmd, Primitive, Rect, Texture, TextureRef, TextureType, Vertex,
    };

    /// xorshift
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 32) as u32
        }

        fn below(&mut self, n: u32) -> u32 {
            self.next() % n
        }

        /// In `[lo, hi)`.
        fn coord(&mut self, lo: f32, hi: f32) -> f32 {
            lo + (hi - lo) * (self.next() as f32 / u32::MAX as f32)
        }
    }

    /// An RGBA texture of random texels (`alpha`: their alpha, or random).
    /// (Random alphas are biased to 0 and 255, which the interleaved
    /// loop skipped and copied.)
    fn texture(rng: &mut Rng, (w, h): (u32, u32), repeat: bool, alpha: Option<u8>) -> TextureRef {
        let data: Vec<u8> = (0..w * h)
            .flat_map(|_| {
                let c = rng.next().to_le_bytes();
                let random = match c[3] % 4 {
                    0 => 0,
                    1 => 255,
                    _ => c[3],
                };
                [c[0], c[1], c[2], alpha.unwrap_or(random)]
            })
            .collect();
        Texture::new(TextureType::Rgba, true, repeat, w, h, Some(&data))
    }

    /// A quad of `tex` over `pos` (left, top, right, bottom), its texture
    /// coordinates `uv`, in `col` (`0xRRGGBBAA`), Batocera's rendering
    /// (`smooth`) or ES's.
    fn quad(tex: &TextureRef, pos: [f32; 4], uv: [f32; 4], col: u32, smooth: bool) -> DrawCmd {
        let [x0, y0, x1, y1] = pos;
        let [u0, v0, u1, v1] = uv;
        let screen = Rect::new(0, 0, 1 << 14, 1 << 14);
        DrawCmd {
            kind: Primitive::TriangleStrip,
            verts: vec![
                Vertex::new(Vec2::new(x0, y0), Vec2::new(u0, v0), col),
                Vertex::new(Vec2::new(x0, y1), Vec2::new(u0, v1), col),
                Vertex::new(Vec2::new(x1, y0), Vec2::new(u1, v0), col),
                Vertex::new(Vec2::new(x1, y1), Vec2::new(u1, v1), col),
            ],
            tex_version: tex.version(),
            texture: Some(tex.clone()),
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip: screen,
            bounds: screen,
            smooth,
        }
    }

    /// More quads than the kept set-ups (`SETUPS`), magnified and
    /// minified, clamped and tiled, narrower than a window or not, drawn
    /// band by band in turn with this loop, each band in two pieces cut at
    /// a random column, twice (the second frame finds set-ups kept): each
    /// piece what the general loop draws.
    #[test]
    fn bands_and_kept_setups_draw_what_the_general_loop_draws() {
        let (w, h) = (211, 97);
        let mut rng = Rng(0x11_7EA8_5E70_0001);
        let mut fast = Columns::default();
        force(Some(true));
        for round in 0..30 {
            let cmds: Vec<DrawCmd> = (0..SETUPS + 4)
                .map(|_| {
                    let size = (1 + rng.below(70), 1 + rng.below(40));
                    let repeat = rng.below(2) == 0;
                    let tex = texture(&mut rng, size, repeat, None);
                    let scale = if rng.below(2) == 0 {
                        rng.coord(0.55, 1.0)
                    } else {
                        rng.coord(1.0, 6.0)
                    };
                    let (x0, y0) = (rng.coord(-30.0, w as f32), rng.coord(-30.0, h as f32));
                    let (pw, ph) = (size.0 as f32 * scale, size.1 as f32 * scale);
                    let u = rng.coord(-1.5, 1.5);
                    // right way up or upside down (ES draws images so)
                    let v = if rng.below(2) == 0 {
                        (0.0, 1.0)
                    } else {
                        (1.0, 0.0)
                    };
                    let col = [0xFFFF_FFFF, rng.next()][rng.below(2) as usize];
                    quad(
                        &tex,
                        [x0, y0, x0 + pw, y0 + ph],
                        [u, v.0, u + 1.0, v.1],
                        col,
                        true,
                    )
                })
                .collect();
            let list = DisplayList::from_cmds(&cmds);
            let base: Vec<u32> = (0..w * h).map(|_| rng.next() | 0xFF00_0000).collect();
            let mut want = base.clone();
            for (cmd, verts) in list.iter() {
                let clip = Rect::new(0, 0, w, h);
                prepare(cmd, verts, clip);
                draw_quads(&mut Target::new(&mut want, w), clip, cmd, verts, None);
            }
            let band = 1 + rng.below(30) as i32;
            for frame in 0..2 {
                let mut got = base.clone();
                for y in (0..h).step_by(band as usize) {
                    // two pieces side by side, cut anywhere: the same quads
                    // over other columns (their set-ups are not the kept
                    // ones)
                    let x = rng.below(w as u32 + 1) as i32;
                    let rows = band.min(h - y);
                    for clip in [Rect::new(0, y, x, rows), Rect::new(x, y, w - x, rows)] {
                        for (cmd, verts) in list.iter() {
                            draw(&mut Target::new(&mut got, w), clip, cmd, verts, &mut fast);
                        }
                    }
                }
                assert!(got == want, "round {round} frame {frame} band {band}");
            }
        }
        force(None);
    }

    /// Draws `cmds` in turn through one `Columns` with this loop, each over
    /// the same frame, each compared with the general loop.
    fn draw_each_like_the_general_loop(cmds: &[DrawCmd], (w, h): (i32, i32), what: &str) {
        let mut rng = Rng(0x11_7EA8_5E70_0002);
        let mut fast = Columns::default();
        force(Some(true));
        let base: Vec<u32> = (0..w * h).map(|_| rng.next() | 0xFF00_0000).collect();
        let list = DisplayList::from_cmds(cmds);
        let clip = Rect::new(0, 0, w, h);
        for (i, (cmd, verts)) in list.iter().enumerate() {
            let (mut got, mut want) = (base.clone(), base.clone());
            prepare(cmd, verts, clip);
            draw_quads(&mut Target::new(&mut want, w), clip, cmd, verts, None);
            draw(&mut Target::new(&mut got, w), clip, cmd, verts, &mut fast);
            assert!(got == want, "{what}: quad {i}");
        }
        force(None);
    }

    /// Pairs of quads that differ by one input of the kept set-ups' key
    /// only (the texture's wrapping, its width, `du_dx`, `u0`, a sub-pixel
    /// `x0` over the same pixel columns), drawn one after the other: the
    /// second never takes the first one's set-up.
    #[test]
    fn each_input_of_the_setups_key_counts() {
        let mut rng = Rng(0x11_7EA8_5E70_0003);
        let (clamped, tiled) = (
            texture(&mut rng, (20, 6), false, None),
            texture(&mut rng, (20, 6), true, None),
        );
        let wider = texture(&mut rng, (21, 6), false, None);
        let pos = [3.0, 2.0, 43.0, 14.0];
        let q = |tex: &TextureRef, pos: [f32; 4], u0: f32, u1: f32| {
            quad(tex, pos, [u0, 0.0, u1, 1.0], 0xFFFF_FFFF, true)
        };
        let pairs = [
            (
                "repeat",
                [q(&clamped, pos, -0.5, 1.5), q(&tiled, pos, -0.5, 1.5)],
            ),
            (
                "width",
                [q(&clamped, pos, 0.0, 1.0), q(&wider, pos, 0.0, 1.0)],
            ),
            (
                "du_dx",
                [q(&clamped, pos, 0.25, 1.25), q(&clamped, pos, 0.25, 1.0)],
            ),
            (
                "u0",
                [q(&clamped, pos, 0.25, 1.25), q(&clamped, pos, 0.5, 1.5)],
            ),
            (
                "x0",
                [
                    q(&clamped, [10.25, 2.0, 40.25, 14.0], 0.0, 1.0),
                    q(&clamped, [10.5, 2.0, 40.5, 14.0], 0.0, 1.0),
                ],
            ),
        ];
        for (what, pair) in &pairs {
            draw_each_like_the_general_loop(pair, (64, 24), what);
        }
    }

    /// Tiled textures 16 to 20 texels wide: groups of columns wrapping
    /// inside the wider ones take their taps one by one (spill); and
    /// footprints just below 2, where float rounding can reach 16 taps.
    #[test]
    fn groups_whose_taps_do_not_fit_a_window_draw_what_the_general_loop_draws() {
        let mut rng = Rng(0x11_7EA8_5E70_0004);
        for tw in 16..=20 {
            let tex = texture(&mut rng, (tw, 5), true, None);
            let (x0, y0) = (rng.coord(0.0, 1.0), rng.coord(0.0, 1.0));
            let pw = tw as f32 * 1.1 * 4.0;
            let cmd = quad(
                &tex,
                [x0, y0, x0 + pw, y0 + 9.0],
                [0.3, 0.0, 4.3, 1.0],
                0xFFFF_FFFF,
                true,
            );
            draw_each_like_the_general_loop(&[cmd], (100, 12), "tiled");
            // the same, checking the spill was taken
            let mut fast = Columns::default();
            force(Some(true));
            let list = DisplayList::from_cmds(&[quad(
                &tex,
                [x0, y0, x0 + pw, y0 + 9.0],
                [0.3, 0.0, 4.3, 1.0],
                0xFFFF_FFFF,
                true,
            )]);
            let (cmd, verts) = list.iter().next().unwrap();
            let clip = Rect::new(0, 0, 100, 12);
            let mut frame = vec![0xFF00_0000; 1200];
            draw(
                &mut Target::new(&mut frame, 100),
                clip,
                cmd,
                verts,
                &mut fast,
            );
            force(None);
            // (16 texels: a wrapping group still fits the window from 0;
            // wider, the groups wrapping inside the texture took 32)
            let setup = &fast.linear.setups[0];
            assert!(setup.spill.is_empty(), "{tw} texels");
            assert_eq!(setup.windows.wide(), tw > 16, "{tw} texels");
        }
        // 33 to 36 texels, a wrapping group spans more than 32: spilled
        for tw in 33..=36 {
            let tex = texture(&mut rng, (tw, 5), true, None);
            let pw = tw as f32 * 1.1 * 4.0;
            let cmd = quad(
                &tex,
                [0.3, 0.2, 0.3 + pw, 9.2],
                [0.3, 0.0, 4.3, 1.0],
                0xFFFF_FFFF,
                true,
            );
            draw_each_like_the_general_loop(std::slice::from_ref(&cmd), (200, 12), "tiled, wide");
            let mut fast = Columns::default();
            force(Some(true));
            let list = DisplayList::from_cmds(&[cmd]);
            let (cmd, verts) = list.iter().next().unwrap();
            let clip = Rect::new(0, 0, 200, 12);
            let mut frame = vec![0xFF00_0000; 2400];
            draw(
                &mut Target::new(&mut frame, 200),
                clip,
                cmd,
                verts,
                &mut fast,
            );
            force(None);
            assert!(!fast.linear.setups[0].spill.is_empty(), "{tw} texels");
        }
        // minified by 1.99 (ES), clamped and tiled
        let cmds: Vec<DrawCmd> = [false, true]
            .into_iter()
            .map(|repeat| {
                let tex = texture(&mut rng, (199, 7), repeat, None);
                quad(
                    &tex,
                    [0.4, 0.3, 100.4, 4.3],
                    [0.0, 0.0, 1.0, 1.0],
                    rng.next(),
                    false,
                )
            })
            .collect();
        draw_each_like_the_general_loop(&cmds, (101, 6), "minified");
    }

    /// Opaque textures (three planes filtered, the pixels stored under an
    /// opaque color, blended under a translucent one), magnified and
    /// minified (footprints of two texel rows per pixel row included: the
    /// rows averaged), clamped and tiled, white, tinted and translucent:
    /// what the general loop draws.
    #[test]
    fn opaque_textures_draw_what_the_general_loop_draws() {
        let mut rng = Rng(0x11_7EA8_5E70_0005);
        let (w, h) = (211, 97);
        let cmds: Vec<DrawCmd> = (0..60)
            .map(|i| {
                let size = (1 + rng.below(90), 1 + rng.below(60));
                let repeat = rng.below(2) == 0;
                let tex = texture(&mut rng, size, repeat, Some(255));
                assert!(tex.is_opaque());
                let scale = match i % 3 {
                    0 => rng.coord(0.55, 1.0),
                    1 => rng.coord(1.0, 6.0),
                    // about two texels per pixel
                    _ => 0.52,
                };
                let (x0, y0) = (rng.coord(-30.0, w as f32), rng.coord(-30.0, h as f32));
                let (pw, ph) = (size.0 as f32 * scale, size.1 as f32 * scale);
                let col = match rng.below(3) {
                    0 => 0xFFFF_FFFF,
                    1 => rng.next() | 0xFF,
                    _ => rng.next(),
                };
                quad(
                    &tex,
                    [x0, y0, x0 + pw, y0 + ph],
                    if i % 2 == 0 {
                        [0.0, 0.0, 1.0, 1.0]
                    } else {
                        [0.0, 1.0, 1.0, 0.0]
                    },
                    col,
                    true,
                )
            })
            .collect();
        draw_each_like_the_general_loop(&cmds, (w, h), "opaque textures");
    }

    /// Half-size frames' minified images (two to four texels per pixel,
    /// which `GL_LINEAR` samples from the base level there): windows of 32
    /// texels where 16 do not hold the taps of eight columns, clamped and
    /// tiled, narrower and wider than a window, opaque or not, white,
    /// tinted and translucent, upside down or not: what the general loop
    /// draws.
    #[test]
    fn wide_windows_draw_what_the_general_loop_draws() {
        use super::super::BUILT_MIPS_ONLY;
        let mut rng = Rng(0x11_7EA8_5E70_0006);
        let (w, h) = (211, 97);
        let cmds: Vec<DrawCmd> = (0..60)
            .map(|i| {
                let size = (1 + rng.below(250), 1 + rng.below(60));
                let repeat = rng.below(2) == 0;
                let alpha = (i % 3 == 0).then_some(255);
                let tex = texture(&mut rng, size, repeat, alpha);
                // 2.04 to 3.7 texels per pixel
                let scale = rng.coord(0.27, 0.49);
                let (x0, y0) = (rng.coord(-30.0, w as f32), rng.coord(-30.0, h as f32));
                let (pw, ph) = (size.0 as f32 * scale, size.1 as f32 * scale);
                let col = [0xFFFF_FFFF, rng.next() | 0xFF, rng.next()][rng.below(3) as usize];
                let v = if i % 2 == 0 { (0.0, 1.0) } else { (1.0, 0.0) };
                quad(
                    &tex,
                    [x0, y0, x0 + pw, y0 + ph],
                    [0.0, v.0, 1.0, v.1],
                    col,
                    i % 5 == 0,
                )
            })
            .collect();
        BUILT_MIPS_ONLY.set(true);
        draw_each_like_the_general_loop(&cmds, (w, h), "wide windows");
        BUILT_MIPS_ONLY.set(false);
    }

    /// A set-up whose fill panics (caught by an unwind: the helper thread
    /// runs its bands so) is not taken again by the quad that had its slot
    /// before: the windows are those of a fresh set-up.
    #[test]
    #[cfg(debug_assertions)]
    fn a_setup_that_unwinds_matches_no_quad() {
        use super::super::Texels;
        let quad = |u0: f32| Quad {
            px0: 0,
            px1: 40,
            py0: 0,
            py1: 1,
            x0: 0.0,
            x1: 40.0,
            y0: 0.0,
            y1: 1.0,
            colors: [[255; 4]; 4],
            flat: true,
            u_start: 0,
            u_step: 0,
            v0: 0.0,
            dv_dy: 0.0,
            fy: 0.0,
            linear: true,
            u0,
            du_dx: 1.0 / 40.0,
            sw: 64.0,
            sh: 1.0,
        };
        let texels = vec![0u32; 64];
        let sm = Sampler {
            texels: Texels::Rgba(&texels),
            w: 64,
            h: 1,
            repeat: false,
        };
        let mut linear = Linear::default();
        let quads: Vec<Quad> = (0..SETUPS).map(|i| quad(i as f32 / 64.0)).collect();
        for q in &quads {
            linear.setup(&sm, q);
        }
        // the oldest slot (`quads[0]`'s) is refilled for a quad whose
        // texel coordinate overflows `u_linear` (a panic with overflow
        // checks)
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            linear.setup(&sm, &quad(-1e9));
        }));
        assert!(unwound.is_err());
        linear.setup(&sm, &quads[0]);
        let mut fresh = Linear::default();
        fresh.setup(&sm, &quads[0]);
        assert_eq!(
            linear.setups[0].windows.get(),
            fresh.setups[0].windows.get()
        );
    }

    /// Times `GL_LINEAR` RGBA quads of 960x540 pixels drawn in bands of
    /// 25 rows of a 1920-pixel frame (one band's rows in the cache, as
    /// `super::Bands` draws them), on one thread, by the interleaved loop
    /// and by this one, in ns per pixel (`cargo test --release
    /// bench_linear -- --ignored --nocapture`, on the board for NEON):
    /// Batocera's magnifications (1.0 at a sub-pixel offset, 1.1, 1.5, 6)
    /// and ES's minifications (1.2, 1.67), opaque and white, or
    /// translucent and tinted.
    #[test]
    #[ignore]
    fn bench_linear() {
        let (stride, band, (pw, ph)) = (1920, 25, (960.0f32, 540.0f32));
        let mut rng = Rng(0xBE7C_4000_0000_0001);
        let mut cols = Columns::default();
        let mut frame: Vec<u32> = (0..stride * band)
            .map(|_| rng.next() | 0xFF00_0000)
            .collect();
        let cases: [(&str, f32, bool); 6] = [
            ("mag 1.00", 1.0, true),
            ("mag 1.10", 1.1, true),
            ("mag 1.50", 1.5, true),
            ("mag 6.00", 6.0, true),
            ("min 1.20", 1.0 / 1.2, false),
            ("min 1.67", 1.0 / 1.67, false),
        ];
        for (name, scale, smooth) in cases {
            for translucent in [false, true] {
                let size = ((pw / scale).round() as u32, (ph / scale).round() as u32);
                let alpha = (!translucent).then_some(255);
                let tex = texture(&mut rng, size, false, alpha);
                let col = if translucent {
                    0xE0A0_80C0
                } else {
                    0xFFFF_FFFF
                };
                let (x0, y0) = (0.37, 0.21);
                let cmd = quad(
                    &tex,
                    [x0, y0, x0 + pw, y0 + ph],
                    [0.0, 0.0, 1.0, 1.0],
                    col,
                    smooth,
                );
                let list = DisplayList::from_cmds(&[cmd]);
                let (cmd, verts) = list.iter().next().unwrap();
                prepare(cmd, verts, Rect::new(0, 0, stride, ph as i32 + 1));
                let mut ns = [0.0; 2];
                for (planar, ns) in [false, true].into_iter().zip(&mut ns) {
                    force(Some(planar));
                    let reps = 8;
                    let mut best = f64::MAX;
                    for _ in 0..3 {
                        let start = std::time::Instant::now();
                        for _ in 0..reps {
                            for top in (0..ph as i32 + 1).step_by(band as usize) {
                                let mut target = Target {
                                    px: &mut frame,
                                    stride,
                                    width: stride,
                                    top,
                                    prepare: false,
                                    built_mips: false,
                                };
                                let clip = Rect::new(0, top, stride, band);
                                draw(&mut target, clip, cmd, verts, &mut cols);
                            }
                        }
                        best = best.min(start.elapsed().as_secs_f64());
                    }
                    *ns = best * 1e9 / (f64::from(reps) * f64::from(pw as u32 * ph as u32));
                }
                force(None);
                let kind = if translucent {
                    "translucent, tinted"
                } else {
                    "opaque, white"
                };
                println!(
                    "{name} {kind:20} interleaved {:6.1} ns/px, planar{} {:6.1} ns/px ({:.2}x)",
                    ns[0],
                    if cfg!(neon_asm) {
                        " (NEON)"
                    } else {
                        " (scalar)"
                    },
                    ns[1],
                    ns[0] / ns[1]
                );
            }
        }
        std::hint::black_box(&frame);
    }
}
