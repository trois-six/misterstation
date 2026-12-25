//! The affine texture stepping of [`super::draw`] (MiSTerStation, not in
//! ES): a textured triangle of one flat color (every image, rotated or
//! sheared: Hypermax-Plus-PixN's character, its carousel wheel's logos,
//! rotated text) takes its texel coordinates along each row by adding a
//! constant step, instead of evaluating the three barycentric weights and
//! the sum of the vertices' coordinates at every pixel.
//!
//! * **Coverage as the reference's.** Which pixels a triangle covers is
//!   decided as in the reference ([`super::RowBounds`] spans, the
//!   reference's own `f32` inside test for the pixels near an edge): the
//!   same pixels are drawn, edge ownership included.
//! * **Texel coordinates in fixed point.** The coordinates are an affine
//!   function of the pixel center, `u = k + gx * x + gy * y` (in the
//!   sampled level's texels): each row starts from the exact value (`f64`)
//!   at its first pixel and adds the step (32 fraction bits in an `i64`: a
//!   rounding of at most 2^-33 texel per pixel, a few 2^-24 over a row).
//!   The reference's `f32` weights err by a few parts in 2^24 of the
//!   coordinate, a few thousandths of the 1/256-texel step `GL_LINEAR`
//!   quantizes to: a sample differs from the reference's by one 1/256 step
//!   of its coordinates on a few pixels in a hundred (a channel by at most
//!   three levels: one for each of the two filtering steps and one for the
//!   second one's weight), nowhere else. The reference also truncates a
//!   negative coordinate toward zero where this floors it: the same one
//!   1/256 step, only off the texture.
//! * **A flat color is the color.** The reference interpolates the three
//!   equal vertex colors as `f32` (`c * w0 + c * w1 + c * w2`, truncated):
//!   a channel one level under `c` on part of the pixels, which GL's flat
//!   color is not. Here the color is `c`. A white opaque color then leaves
//!   the texel as it is (no tint), and a white translucent one (the
//!   carousel's unselected logos) only scales its alpha.
//! * **Interior rows read the texture directly.** Where the row's taps all
//!   stay inside the level (almost every row of a sprite), a pixel loads
//!   its four texels (one for `GL_NEAREST`) by index, with no clamping or
//!   wrapping; a pixel whose texels are all transparent (the empty part of
//!   a sprite's box) is skipped before it is filtered, tinted and
//!   blended: the result's alpha is 0 and a source-over blend of it
//!   changes nothing.
//!
//! The triangles this does not take (gradient colors, untextured, a
//! thin triangle without row bounds, a texture coordinate that is the
//! same at the three vertices, a vertex beyond 4096 pixels of the origin,
//! coordinates beyond 2^20 texels) keep the reference's pixels bit for
//! bit.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::inline_always,
    clippy::many_single_char_names,
    reason = "pixel and fixed-point arithmetic: every cast is of a coordinate or a \
              texel index range-checked by the caller, the loops are inlined by hand \
              (see `super`) and the exact comparisons are intended"
)]

use super::{
    Blend, ListCmd, Raster, RowBounds, Sampler, Setup, Target, Texels, argb, bilinear, mul255, put,
    tinted,
};
use crate::core::renderer::software::source_cache::{Kept, Row};
use crate::core::renderer::software::{OVER_CHUNK, Sources, over_span_k};

/// Fraction bits of the stepped texel coordinates.
const FRAC: u32 = 32;

/// Coordinates (in texels of the sampled level) beyond which the
/// reference's pixels are kept: far off the texture the fixed point of an
/// `i64` is no longer a rounding, and the pixels there are clamped or
/// wrapped garbage anyway.
const LIMIT: f64 = 1_048_576.0;

/// Vertex coordinates (pixels) beyond which the reference's pixels are
/// kept: an `f32` of that size resolves 1/2048 pixel, an eighth of
/// the 1/256 texel step on a texture as large as the screen's.
const REACH: f32 = 4096.0;

/// The texel coordinates `(u, v)` of a triangle's pixels as functions of
/// the pixel center: `u = k[0] + gx[0] * x + gy[0] * y`, `v` with `[1]`,
/// in the sampled level's texels.
pub(super) struct Affine {
    k: [f64; 2],
    gx: [f64; 2],
    gy: [f64; 2],
    /// Per pixel along a row, `FRAC` fraction bits.
    step: [i64; 2],
}

impl Affine {
    /// The stepping of the triangle `s` over the sampled level `sm`,
    /// from the exact barycentric weights of `bounds`; `None` when a
    /// coordinate leaves [`LIMIT`] on the triangle's box.
    pub(super) fn new(s: &Setup<'_>, bounds: &RowBounds, sm: &Sampler<'_>) -> Option<Self> {
        // (a vertex far off the screen: the reference's own `f32` weights
        // are then too coarse for the two to agree to a level)
        if [s.a, s.b, s.c]
            .iter()
            .any(|p| p.x.abs() > REACH || p.y.abs() > REACH)
        {
            return None;
        }
        // (a coordinate the same at the three vertices, a row or a column
        // of texels: on a texel's edge the reference's `f32` rounding
        // picks either neighbor, row after row; no theme draws one)
        let [t0, t1, t2] = s.t.map(|v| v.tex);
        if (t0.x == t1.x && t1.x == t2.x) || (t0.y == t1.y && t1.y == t2.y) {
            return None;
        }
        let size = [f64::from(sm.w), f64::from(sm.h)];
        let mut k = [0.0; 2];
        let mut gx = [0.0; 2];
        let mut gy = [0.0; 2];
        for axis in 0..2 {
            for (i, v) in s.t.iter().enumerate() {
                let t = f64::from(if axis == 0 { v.tex.x } else { v.tex.y }) * size[axis];
                k[axis] += t * bounds.k[i];
                gx[axis] += t * bounds.gx[i];
                gy[axis] += t * bounds.gy[i];
            }
        }
        let this = Self {
            k,
            gx,
            gy,
            step: gx.map(|g| (g * (1u64 << FRAC) as f64).round() as i64),
        };
        let (xs, ys) = (
            [f64::from(s.x0) + 0.5, f64::from(s.x1) - 0.5],
            [f64::from(s.y0) + 0.5, f64::from(s.y1) - 0.5],
        );
        let ok = (0..2).all(|axis| {
            this.gx[axis].abs() < LIMIT
                && this.gy[axis].abs() < LIMIT
                && xs.iter().all(|&x| {
                    ys.iter().all(|&y| {
                        let t = this.k[axis] + this.gx[axis] * x + this.gy[axis] * y;
                        t.abs() < LIMIT
                    })
                })
        });
        ok.then_some(this)
    }

    /// The steps per pixel along a row, `FRAC` fraction bits (MiSTer's
    /// rasterizer, [`super::raster_rows`]).
    pub(super) fn step(&self) -> [i64; 2] {
        self.step
    }

    /// The coordinates at the center of pixel `(x, y)`, `FRAC` fraction
    /// bits.
    pub(super) fn start(&self, x: i32, y: i32) -> [i64; 2] {
        let (x, y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        [0, 1].map(|a| {
            let t = self.k[a] + self.gx[a] * x + self.gy[a] * y;
            (t * (1u64 << FRAC) as f64).round() as i64
        })
    }
}

/// What a texel becomes under the triangle's flat color `k`
/// (`0xAARRGGBB`): [`tinted`] without the work a color of 255s skips.
trait Tint: Copy {
    fn apply(self, t: u32) -> u32;
}

/// White and opaque: the texel as it is.
#[derive(Clone, Copy)]
struct Keep;

impl Tint for Keep {
    #[inline(always)]
    fn apply(self, t: u32) -> u32 {
        t
    }
}

/// White with an alpha: [`tinted`] of a color whose channels are 255 only
/// scales the texel's alpha (`mul255(x, 255)` is `x`).
#[derive(Clone, Copy)]
struct Fade(u32);

impl Tint for Fade {
    #[inline(always)]
    fn apply(self, t: u32) -> u32 {
        (t & 0x00FF_FFFF) | mul255(t >> 24, self.0) << 24
    }
}

/// Any color.
#[derive(Clone, Copy)]
struct Full(u32);

impl Tint for Full {
    #[inline(always)]
    fn apply(self, t: u32) -> u32 {
        tinted(t, self.0)
    }
}

impl Raster<'_> {
    /// The rows of a flat-colored textured triangle with `aff`'s
    /// stepping (see the module documentation), `c` = `[r, g, b, a]`.
    pub(super) fn affine<const K: bool>(
        self,
        target: &mut Target<'_>,
        sm: &Sampler<'_>,
        aff: &Affine,
        c: [u32; 4],
    ) {
        let k = argb(c);
        if k == u32::MAX {
            self.affine_tinted::<_, K>(target, sm, aff, Keep);
        } else if c[..3] == [255; 3] {
            self.affine_tinted::<_, K>(target, sm, aff, Fade(c[3]));
        } else {
            self.affine_tinted::<_, K>(target, sm, aff, Full(k));
        }
    }

    fn affine_tinted<T: Tint, const K: bool>(
        self,
        target: &mut Target<'_>,
        sm: &Sampler<'_>,
        aff: &Affine,
        tint: T,
    ) {
        if self.s.linear {
            self.affine_rows::<T, true, K>(target, sm, aff, tint);
        } else {
            self.affine_rows::<T, false, K>(target, sm, aff, tint);
        }
    }

    #[inline(always)]
    fn affine_rows<T: Tint, const LINEAR: bool, const K: bool>(
        self,
        target: &mut Target<'_>,
        sm: &Sampler<'_>,
        aff: &Affine,
        tint: T,
    ) {
        let (s, cmd, bounds) = (self.s, self.cmd, self.bounds);
        let inv = 1.0 / s.area;
        let owned = s.owned();
        let src_over = (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
        let [sx, sy] = aff.step;
        for py in s.y0..s.y1 {
            let y = py as f32 + 0.5;
            let (x0, x1, i0, i1) = match bounds {
                Some(b) => {
                    let (x0, x1) = b.row(f64::from(y), s.x0, s.x1);
                    let (i0, i1) = b.inside(f64::from(y), x0, x1);
                    (x0, x1, i0, i1)
                }
                None => (s.x0, s.x1, s.x0, s.x0),
            };
            if x0 >= x1 {
                continue;
            }
            let row = target.row(py);
            let [u0, v0] = aff.start(x0, py);
            let at = |px: i32| {
                let n = i64::from(px - x0);
                [u0 + n * sx, v0 + n * sy]
            };
            // the pixels near an edge: the reference's inside test
            for px in (x0..i0).chain(i1..x1) {
                if s.weights(px as f32 + 0.5, y, inv, owned).is_some() {
                    let [u, v] = at(px);
                    let t = sample::<LINEAR>(sm, u, v);
                    put::<K>(&mut row[px as usize], tint.apply(t), src_over, cmd);
                }
            }
            if i0 < i1 {
                let [u, v] = at(i0);
                let span = &mut row[i0 as usize..i1 as usize];
                interior::<T, LINEAR, K>(sm, tint, span, [u, v], [sx, sy], src_over, cmd);
            }
        }
    }
}

impl Raster<'_> {
    /// The sources of a flat-colored textured triangle blended source-over
    /// (`c` = `[r, g, b, a]`), as [`affine`](Self::affine) computes them,
    /// into `kept` (see `source_cache`): for each row of the triangle's box,
    /// its span and the source of each pixel of it (0 where the reference's
    /// inside test leaves an edge pixel out). Out of line: the frame that
    /// fills a slot only, not the loop drawing every frame.
    #[inline(never)]
    pub(super) fn affine_sources(
        self,
        kept: &mut Kept,
        sm: &Sampler<'_>,
        aff: &Affine,
        c: [u32; 4],
    ) {
        let k = argb(c);
        if k == u32::MAX {
            self.sources_tinted(kept, sm, aff, Keep);
        } else if c[..3] == [255; 3] {
            self.sources_tinted(kept, sm, aff, Fade(c[3]));
        } else {
            self.sources_tinted(kept, sm, aff, Full(k));
        }
    }

    fn sources_tinted<T: Tint>(self, kept: &mut Kept, sm: &Sampler<'_>, aff: &Affine, tint: T) {
        if self.s.linear {
            self.source_rows::<T, true>(kept, sm, aff, tint);
        } else {
            self.source_rows::<T, false>(kept, sm, aff, tint);
        }
    }

    /// [`affine_rows`](Self::affine_rows) writing each pixel's source
    /// instead of blending it.
    fn source_rows<T: Tint, const LINEAR: bool>(
        self,
        kept: &mut Kept,
        sm: &Sampler<'_>,
        aff: &Affine,
        tint: T,
    ) {
        let (s, bounds) = (self.s, self.bounds);
        let inv = 1.0 / s.area;
        let owned = s.owned();
        let [sx, sy] = aff.step;
        // the rows' spans first: the sources' buffer is sized once
        kept.y0 = s.y0;
        kept.rows.clear();
        kept.rows.reserve_exact((s.y1 - s.y0) as usize);
        let mut total = 0;
        for py in s.y0..s.y1 {
            let y = py as f32 + 0.5;
            let (x0, x1, i0, i1) = match bounds {
                Some(b) => {
                    let (x0, x1) = b.row(f64::from(y), s.x0, s.x1);
                    let (i0, i1) = b.inside(f64::from(y), x0, x1);
                    (x0, x1, i0, i1)
                }
                None => (s.x0, s.x1, s.x0, s.x0),
            };
            let x1 = x1.max(x0);
            kept.rows.push(Row {
                x0,
                i0,
                i1,
                x1,
                at: total,
                chunked: false,
            });
            total += (x1 - x0) as u32;
        }
        kept.px.clear();
        kept.px.reserve_exact(total as usize);
        kept.px.resize(total as usize, 0);
        for (py, r) in (s.y0..).zip(&mut kept.rows) {
            if r.x0 >= r.x1 {
                continue;
            }
            let (x0, i0, i1, x1) = (r.x0, r.i0, r.i1, r.x1);
            let out = &mut kept.px[r.at as usize..r.at as usize + (x1 - x0) as usize];
            let y = py as f32 + 0.5;
            let [u0, v0] = aff.start(x0, py);
            let at = |px: i32| {
                let n = i64::from(px - x0);
                [u0 + n * sx, v0 + n * sy]
            };
            // the pixels near an edge: the reference's inside test
            for px in (x0..i0).chain(i1..x1) {
                out[(px - x0) as usize] = if s.weights(px as f32 + 0.5, y, inv, owned).is_some() {
                    let [u, v] = at(px);
                    tint.apply(sample::<LINEAR>(sm, u, v))
                } else {
                    0
                };
            }
            if i0 < i1 {
                let span = &mut out[(i0 - x0) as usize..(i1 - x0) as usize];
                r.chunked = interior_sources::<T, LINEAR>(sm, tint, span, at(i0), [sx, sy]);
            }
        }
    }
}

/// The texel at fixed-point coordinates `(u, v)` (`FRAC` fraction bits), as
/// `0xAARRGGBB`: `GL_LINEAR` (half a texel off, 24.8) or the texel
/// containing them.
#[inline(always)]
fn sample<const LINEAR: bool>(sm: &Sampler<'_>, u: i64, v: i64) -> u32 {
    if LINEAR {
        sm.fetch_linear_argb(fixed_linear(u), fixed_linear(v))
    } else {
        sm.fetch_argb(u >> 16, v >> 16)
    }
}

/// A coordinate as 24.8 fixed point with half a texel subtracted
/// (`Sampler::taps`' input).
#[inline(always)]
fn fixed_linear(t: i64) -> i32 {
    (t >> (FRAC - 8)) as i32 - 128
}

/// The pixels of one row's interior span: each one's source blended over
/// it, the coordinates starting at `uv` and stepping by `step`.
#[inline(always)]
fn interior<T: Tint, const LINEAR: bool, const K: bool>(
    sm: &Sampler<'_>,
    tint: T,
    span: &mut [u32],
    [u, v]: [i64; 2],
    [su, sv]: [i64; 2],
    src_over: bool,
    cmd: &ListCmd,
) {
    let n = span.len() as i64 - 1;
    if let Texels::Rgba(p) = &sm.texels {
        // the texel rows and columns the span's ends (so all of it: the
        // coordinates are monotonic along a row) read
        let range = |a: i64, b: i64, size: i32| {
            let (lo, hi) = if LINEAR {
                let (a, b) = (fixed_linear(a) >> 8, fixed_linear(b) >> 8);
                (a.min(b), a.max(b) + 1)
            } else {
                let (a, b) = ((a >> FRAC) as i32, (b >> FRAC) as i32);
                (a.min(b), a.max(b))
            };
            lo >= 0 && hi < size
        };
        if range(u, u + n * su, sm.w) && range(v, v + n * sv, sm.h) {
            let w = sm.w as usize;
            if src_over {
                // chunks of pixels: the sources gathered and filtered
                // (one lane of work each, which the compiler vectorizes)
                // before each chunk's blend, as [`over_span`] blends any
                // run of sources; the transparent pixels change nothing
                // there as they changed nothing before
                let src = Stepped {
                    texels: p,
                    w,
                    tint,
                    at: [u, v],
                    step: [su, sv],
                };
                if LINEAR {
                    over_span_k::<K>(span, Linear(src));
                } else {
                    over_span_k::<K>(span, Nearest(src));
                }
                return;
            }
            let (mut u, mut v) = (u, v);
            for d in span {
                if LINEAR {
                    let (iu, iv) = (fixed_linear(u), fixed_linear(v));
                    let i = (iv >> 8) as usize * w + (iu >> 8) as usize;
                    let (top, bottom) = (&p[i..i + 2], &p[i + w..i + w + 2]);
                    let (a, b, c, e) = (top[0], top[1], bottom[0], bottom[1]);
                    let t = bilinear([a, b], [c, e], (iu & 0xFF) as u32, (iv & 0xFF) as u32);
                    put::<K>(d, tint.apply(t), src_over, cmd);
                } else {
                    let t = p[(v >> FRAC) as usize * w + (u >> FRAC) as usize];
                    put::<K>(d, tint.apply(t), src_over, cmd);
                }
                u += su;
                v += sv;
            }
            return;
        }
    }
    let (mut u, mut v) = (u, v);
    for d in span {
        put::<K>(d, tint.apply(sample::<LINEAR>(sm, u, v)), src_over, cmd);
        u += su;
        v += sv;
    }
}

/// Whether the taps of a span of `len` pixels from the coordinates `uv`,
/// stepping by `step`, all read texels inside the level: the texel rows
/// and columns the span's ends read (so all of it: the coordinates are
/// monotonic along a row).
#[inline(always)]
fn reads_inside<const LINEAR: bool>(
    sm: &Sampler<'_>,
    [u, v]: [i64; 2],
    [su, sv]: [i64; 2],
    len: usize,
) -> bool {
    let n = len as i64 - 1;
    let range = |a: i64, b: i64, size: i32| {
        let (lo, hi) = if LINEAR {
            let (a, b) = (fixed_linear(a) >> 8, fixed_linear(b) >> 8);
            (a.min(b), a.max(b) + 1)
        } else {
            let (a, b) = ((a >> FRAC) as i32, (b >> FRAC) as i32);
            (a.min(b), a.max(b))
        };
        lo >= 0 && hi < size
    };
    range(u, u + n * su, sm.w) && range(v, v + n * sv, sm.h)
}

/// The sources [`interior`] blends source-over, written into `out`;
/// returns whether it blends them in chunks ([`over_span`]) rather than
/// one by one.
#[inline(always)]
fn interior_sources<T: Tint, const LINEAR: bool>(
    sm: &Sampler<'_>,
    tint: T,
    out: &mut [u32],
    [u, v]: [i64; 2],
    [su, sv]: [i64; 2],
) -> bool {
    if let Texels::Rgba(p) = &sm.texels
        && reads_inside::<LINEAR>(sm, [u, v], [su, sv], out.len())
    {
        let src = Stepped {
            texels: p,
            w: sm.w as usize,
            tint,
            at: [u, v],
            step: [su, sv],
        };
        if LINEAR {
            write_sources(out, Linear(src));
        } else {
            write_sources(out, Nearest(src));
        }
        return true;
    }
    let (mut u, mut v) = (u, v);
    for o in out {
        *o = tint.apply(sample::<LINEAR>(sm, u, v));
        u += su;
        v += sv;
    }
    false
}

/// The sources of `src`, in order, into `out` ([`over_span`]'s order: a
/// chunk at a time, then one by one).
#[inline(always)]
fn write_sources(out: &mut [u32], mut src: impl Sources) {
    let (chunks, rest) = out.as_chunks_mut::<OVER_CHUNK>();
    for c in chunks {
        *c = src.chunk();
    }
    for o in rest {
        *o = src.one();
    }
}

/// The texel coordinates of a run of pixels stepping along a row, over
/// the rows of a level whose reads [`interior`] checked.
struct Stepped<'a, T: Tint> {
    texels: &'a [u32],
    w: usize,
    tint: T,
    at: [i64; 2],
    step: [i64; 2],
}

/// [`Stepped`] filtered with `GL_LINEAR`.
struct Linear<'a, T: Tint>(Stepped<'a, T>);

/// [`Stepped`] with the texel containing the coordinates.
struct Nearest<'a, T: Tint>(Stepped<'a, T>);

impl<T: Tint> Linear<'_, T> {
    /// The four texels and the two weights of the next pixel.
    #[inline(always)]
    fn taps(&mut self) -> ([u32; 4], [u32; 2]) {
        let s = &mut self.0;
        let (iu, iv) = (fixed_linear(s.at[0]), fixed_linear(s.at[1]));
        let i = (iv >> 8) as usize * s.w + (iu >> 8) as usize;
        let (top, bottom) = (&s.texels[i..i + 2], &s.texels[i + s.w..i + s.w + 2]);
        s.at = [s.at[0] + s.step[0], s.at[1] + s.step[1]];
        (
            [top[0], top[1], bottom[0], bottom[1]],
            [(iu & 0xFF) as u32, (iv & 0xFF) as u32],
        )
    }
}

impl<T: Tint> Sources for Linear<'_, T> {
    #[inline(always)]
    fn chunk(&mut self) -> [u32; OVER_CHUNK] {
        // the loads first, then the arithmetic of the whole chunk
        let mut t = [[0u32; 4]; OVER_CHUNK];
        let mut w = [[0u32; 2]; OVER_CHUNK];
        for (t, w) in t.iter_mut().zip(&mut w) {
            (*t, *w) = self.taps();
        }
        let tint = self.0.tint;
        let mut out = [0u32; OVER_CHUNK];
        for ((o, t), w) in out.iter_mut().zip(&t).zip(&w) {
            *o = tint.apply(bilinear([t[0], t[1]], [t[2], t[3]], w[0], w[1]));
        }
        out
    }

    #[inline(always)]
    fn one(&mut self) -> u32 {
        let (t, w) = self.taps();
        self.0
            .tint
            .apply(bilinear([t[0], t[1]], [t[2], t[3]], w[0], w[1]))
    }
}

impl<T: Tint> Nearest<'_, T> {
    #[inline(always)]
    fn texel(&mut self) -> u32 {
        let s = &mut self.0;
        let t = s.texels[(s.at[1] >> FRAC) as usize * s.w + (s.at[0] >> FRAC) as usize];
        s.at = [s.at[0] + s.step[0], s.at[1] + s.step[1]];
        t
    }
}

impl<T: Tint> Sources for Nearest<'_, T> {
    #[inline(always)]
    fn chunk(&mut self) -> [u32; OVER_CHUNK] {
        let mut t = [0u32; OVER_CHUNK];
        for t in &mut t {
            *t = self.texel();
        }
        let tint = self.0.tint;
        t.map(|t| tint.apply(t))
    }

    #[inline(always)]
    fn one(&mut self) -> u32 {
        let t = self.texel();
        self.0.tint.apply(t)
    }
}
