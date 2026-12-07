//! `GL_LINEAR` RGBA quads of a half-size motion frame sampled at two
//! texels per pixel: the 2x2 box average of the texels (MiSTerStation, not
//! in ES; one of the software renderer's span loops,
//! [`super::rect_spans`]).
//!
//! A half-size motion frame (P1080-6, [`super::half`]) draws the 1080p
//! list over a 960x540 buffer: an image drawn at its size on whole 1080p
//! pixels is sampled at two texels per pixel, and `GL_LINEAR`'s sample
//! point of each half-size pixel falls on the corner of four texels
//! (`2hx + 1`, `2hy + 1` at 1080p): both 8-bit weights are 128, or 127 to
//! 129 where the float texture coordinate rounds below or above the
//! corner. There each pixel is drawn as the floor average of the two
//! texels of each row, then of the two rows ([`average`]:
//! `lerp_texel(a, b, 128)` is `(a + b) >> 1` per channel), from the two
//! texel rows read in order, two texels per pixel: a contiguous loop the
//! compiler vectorizes, instead of the interleaved loop's gathers and
//! weights or the NEON loop's 16-texel windows (which a footprint of two
//! texels per pixel overflows: every group spilled to the scalar taps;
//! 40 to 100 ns per pixel on the DE10-Nano against 14 for the nearest
//! loop).
//!
//! **Pixels.** Where both weights are 128, `bilinear`'s pixels, bit for
//! bit. Where a weight is within [`NEAR_HALF`] of it (the rounding of the
//! texture coordinate), the exact box average instead of a weight one or
//! two 256ths away from it: at most three steps per channel from the
//! bilinear sample once tinted and blended, in motion frames only (the
//! owner's decision P1080-6 accepts their pixels, not ES's). Columns
//! whose weight is further from 128 (an image on a quarter pixel,
//! scaled) leave the quad to the other loops; rows whose weight is take
//! the exact interpolation between the two row averages (`lerp_texel`).
//! Only half-size frames take this loop
//! ([`super::Target::built_mips`]): still frames draw what they drew.
//!
//! **The 2x1 form** (Q1 of the quality ladder, `ladder`). A frame halved
//! along its columns only (960x1080) samples an image drawn at its size
//! at two texels per pixel across and one down: [`candidate_columns`].
//! The same loop draws it: each pixel row's sample falls on a texel row's
//! center (the weight 0, one row read: the average of the row's two
//! texels) or between two rows (interpolated between the two rows'
//! averages, exactly as `bilinear`). The columns' weights are snapped to
//! 128 as above, the rows' are not. A frame halved along its rows only
//! (1920x540) has no such form: one texel per pixel across does not
//! overflow the `GL_LINEAR` loops' windows, which draw it.
//!
//! Memory: the quad's taps, its runs and a row of texels in
//! [`super::Columns`] (`cols`, `spans`, `texels`): no allocation once they
//! reached a screen row.

use super::box_cache::{Averages, AveragesRow};
use super::{Columns, Quad, Sampler, lerp_texel, simd};

/// The weights (in 256ths) taken as 128: the sample point within two
/// 256ths of a texel corner.
pub(super) const NEAR_HALF: std::ops::RangeInclusive<u32> = 126..=130;

/// `floor((a + b) / 2)` of each byte of two packed texels: `lerp_texel(a,
/// b, 128)` (`(a * 128 + b * 128) >> 8` per channel), without the
/// multiplications. The common bits plus half the differing ones, the
/// shift masked so that no bit crosses into the byte below.
#[inline]
pub(super) fn average(a: u32, b: u32) -> u32 {
    (a & b) + (((a ^ b) >> 1) & 0x7F7F_7F7F)
}

/// The quad's footprint is two texels per pixel each way, to within
/// float rounding (the taps decide, see [`draw`]): left to right, and
/// down or up the texture. ES draws every image upside down (its top row
/// at `v` = 1, its bottom at 0, `ImageComponent::updateVertices`); each
/// pixel row takes its own two texel rows ([`Sampler::taps`]), so either
/// direction gives the same box average. Mirrored images (`u` right to
/// left, a theme's `flipX`) keep the other loops: the runs of [`draw`]
/// read the texel rows left to right.
#[inline]
pub(super) fn candidate(quad: &Quad) -> bool {
    let near = |x: f32| (x - 2.0).abs() < 1.0 / 1024.0;
    quad.linear && near(quad.du_dx * quad.sw) && near((quad.dv_dy * quad.sh).abs())
}

/// The 2x1 form of [`candidate`] (a frame halved along its columns only,
/// see the module documentation): two texels per pixel across, left to
/// right, and one down, either way, to within float rounding.
#[inline]
pub(super) fn candidate_columns(quad: &Quad) -> bool {
    let near = |x: f32, n: f32| (x - n).abs() < 1.0 / 1024.0;
    quad.linear && near(quad.du_dx * quad.sw, 2.0) && near((quad.dv_dy * quad.sh).abs(), 1.0)
}

/// Draws the `GL_LINEAR` RGBA quad of a half-size frame (`pixels`: its
/// texels, `color`: its flat color, blended source-over; `opaque`: the
/// texture's texels are all opaque) when every pixel column's taps have a
/// weight in [`NEAR_HALF`], from the texel rows of each pixel row (see the
/// module documentation): returns false (nothing drawn) otherwise.
/// `kept`: the texture's 2x2 averages kept from a frame to the next
/// ([`super::box_cache`]), read instead of the texels where they cover a
/// pixel row's runs (the same values: [`fill_row`] at the weight 128).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw<const K: bool>(
    frame: &mut [u32],
    row: impl Fn(i32) -> std::ops::Range<usize>,
    sm: &Sampler<'_>,
    pixels: &[u32],
    quad: &Quad,
    color: [u32; 4],
    opaque: bool,
    cols: &mut Columns,
    kept: Option<&Averages>,
) -> bool {
    // (the pixel columns, counted as the runs below store them)
    let columns = quad.px1.abs_diff(quad.px0);
    let Columns {
        cols: taps,
        texels,
        spans: runs,
        ..
    } = cols;
    taps.clear();
    for px in quad.px0..quad.px1 {
        let (a, b, weight) = sm.taps(quad.u_linear(px), sm.w);
        if !NEAR_HALF.contains(&weight) {
            return false;
        }
        taps.extend([a, b]);
    }
    // the runs of columns sampling consecutive texel pairs (`a`, `a + 1`),
    // each two texels after the last, read as slices of the texel rows
    // (`(first column, end, first texel)`); a column clamped to an edge
    // or wrapping (`b != a + 1`) is a run of its own
    let pairs = taps.as_chunks::<2>().0;
    runs.clear();
    let mut k = 0;
    while k < columns {
        let [a, b] = pairs[k as usize];
        let mut end = k + 1;
        if b == a + 1 {
            let next = |i: u32| a + 2 * (i - k);
            while end < columns && pairs[end as usize] == [next(end), next(end) + 1] {
                end += 1;
            }
        }
        runs.push((k, end, a));
        k = end;
    }
    let tw = sm.w.unsigned_abs() as usize;
    let texel_row = |y: u32| &pixels[y as usize * tw..][..tw];
    let tint = (color != [255; 4]).then(|| super::argb(color));
    // opaque texels under an opaque color stay opaque: `over` is the
    // texel itself, written straight into the frame
    let direct = opaque && color[3] == 255;
    if !direct {
        texels.resize(columns as usize, 0);
    }
    if let Some(kept) = kept {
        // (out of line: the loop below stays as it is for the images
        // nothing is kept of)
        let rows = Rows {
            row: &row,
            texel_row: &texel_row,
            runs,
            pairs,
            direct,
            tint,
        };
        kept_rows::<K, _, _>(frame, sm, quad, texels, &rows, kept);
        #[cfg(test)]
        TAKEN.set(TAKEN.get() + 1);
        return true;
    }
    for py in quad.py0..quad.py1 {
        let (y0, y1, wy) = sm.taps(quad.v_linear(py), sm.h);
        let wy = if NEAR_HALF.contains(&wy) { 128 } else { wy };
        let rows = (texel_row(y0), texel_row(y1));
        if direct {
            let out = &mut frame[row(py)];
            fill_row(out, runs, pairs, rows, wy);
            if let Some(factor) = tint {
                simd::tint(out, factor);
            }
        } else {
            fill_row(texels, runs, pairs, rows, wy);
            if let Some(factor) = tint {
                simd::tint(texels, factor);
            }
            simd::over::<K>(&mut frame[row(py)], texels);
        }
    }
    #[cfg(test)]
    TAKEN.set(TAKEN.get() + 1);
    true
}

/// The texels of a pixel row into `out` (one per pixel column): the
/// columns' `runs` and `pairs` of taps (see [`draw`]) over the two texel
/// rows `r0` and `r1`, averaged along the rows, then between them with
/// the weight `wy` (128: averaged).
#[inline]
fn fill_row(
    out: &mut [u32],
    runs: &[(u32, u32, u32)],
    pairs: &[[u32; 2]],
    rows: (&[u32], &[u32]),
    wy: u32,
) {
    for &(start, end, first) in runs {
        let (start, end) = (start as usize, end as usize);
        fill_run(&mut out[start..end], pairs[start], first, rows, wy);
    }
}

/// A run of [`fill_row`]: the pixel columns `out`, whose first column's
/// taps are `[a, b]`, from the texel `first` on.
#[allow(
    clippy::inline_always,
    reason = "the body of `fill_row`'s loop, as it was written inline before \
              `kept_row` shared it"
)]
#[inline(always)]
fn fill_run(out: &mut [u32], [a, b]: [u32; 2], first: u32, (r0, r1): (&[u32], &[u32]), wy: u32) {
    if b != a + 1 {
        // clamped to an edge or wrapped: one column
        let (a, b) = (a as usize, b as usize);
        out[0] = lerp_texel(average(r0[a], r0[b]), average(r1[a], r1[b]), wy);
        return;
    }
    // two texels of each row per pixel, in order
    let first = first as usize;
    let len = 2 * out.len();
    let (s0, s1) = (
        r0[first..first + len].as_chunks::<2>().0,
        r1[first..first + len].as_chunks::<2>().0,
    );
    if wy == 128 {
        for ((t, &[a, b]), &[c, d]) in out.iter_mut().zip(s0).zip(s1) {
            *t = average(average(a, b), average(c, d));
        }
    } else if wy == 0 {
        // on a texel row's center (the 2x1 form, a frame halved along its
        // columns only): that row alone (`lerp_texel` at the weight 0)
        for (t, &[a, b]) in out.iter_mut().zip(s0) {
            *t = average(a, b);
        }
    } else {
        for ((t, &[a, b]), &[c, d]) in out.iter_mut().zip(s0).zip(s1) {
            *t = lerp_texel(average(a, b), average(c, d), wy);
        }
    }
}

/// What [`kept_rows`] draws with, from [`draw`]: the frame's pixel row
/// `py` (`row`), the texel row `y` (`texel_row`), the columns' runs and
/// pairs of taps, whether the texels are written straight into the frame,
/// the tint.
struct Rows<'a, R, T> {
    row: &'a R,
    texel_row: &'a T,
    runs: &'a [(u32, u32, u32)],
    pairs: &'a [[u32; 2]],
    direct: bool,
    tint: Option<u32>,
}

/// The pixel rows of [`draw`] with the texture's averages `kept`: each
/// row at the weight 128 whose pair of texel rows they keep is drawn by
/// [`kept_row`], the others as [`draw`] draws them.
#[inline(never)]
fn kept_rows<'p, const K: bool, R, T>(
    frame: &mut [u32],
    sm: &Sampler<'_>,
    quad: &Quad,
    texels: &mut [u32],
    r: &Rows<'_, R, T>,
    kept: &Averages,
) where
    R: Fn(i32) -> std::ops::Range<usize>,
    T: Fn(u32) -> &'p [u32],
{
    for py in quad.py0..quad.py1 {
        let (y0, y1, wy) = sm.taps(quad.v_linear(py), sm.h);
        let wy = if NEAR_HALF.contains(&wy) { 128 } else { wy };
        let rows = ((r.texel_row)(y0), (r.texel_row)(y1));
        let out = &mut frame[(r.row)(py)];
        if let Some(averages) = (wy == 128 && y1 == y0 + 1).then(|| kept.row(y0)).flatten() {
            kept_row::<K, _, _>(out, texels, r, rows, averages);
            continue;
        }
        if r.direct {
            fill_row(out, r.runs, r.pairs, rows, wy);
            if let Some(factor) = r.tint {
                simd::tint(out, factor);
            }
        } else {
            fill_row(texels, r.runs, r.pairs, rows, wy);
            if let Some(factor) = r.tint {
                simd::tint(texels, factor);
            }
            simd::over::<K>(out, texels);
        }
    }
}

/// A pixel row of [`draw`] at the weight 128 whose texel rows' averages
/// are kept (`averages`): each run they cover is read from them, the
/// others filtered from the texel `rows` as [`fill_row`] does, then
/// tinted and blended (written straight into `out` when `direct`) as the
/// other rows are. A row of one run, all kept and not written straight,
/// is blended from the averages themselves (tinted in `texels`), except
/// where they are transparent.
#[inline]
fn kept_row<const K: bool, R, T>(
    out: &mut [u32],
    texels: &mut [u32],
    r: &Rows<'_, R, T>,
    rows: (&[u32], &[u32]),
    averages: AveragesRow<'_>,
) {
    let Rows {
        runs,
        pairs,
        direct,
        tint,
        ..
    } = *r;
    let kept = |&(start, end, first): &(u32, u32, u32)| {
        let [a, b] = pairs[start as usize];
        (b == a + 1)
            .then(|| averages.get(first, (end - start) as usize))
            .flatten()
    };
    if let ([run], false) = (runs, direct)
        && let Some(src) = kept(run)
    {
        // blended where they are not transparent ([`AveragesRow::drawn`]:
        // a transparent source leaves the pixel as it is, tinted or not)
        for r in averages.drawn(run.2, src.len()) {
            let dst = &mut out[r.clone()];
            match tint {
                None => simd::over::<K>(dst, &src[r]),
                Some(factor) => {
                    let t = &mut texels[r.clone()];
                    t.copy_from_slice(&src[r]);
                    simd::tint(t, factor);
                    simd::over::<K>(dst, t);
                }
            }
        }
        return;
    }
    let dst = if direct { &mut *out } else { &mut *texels };
    for run in runs {
        let (start, end) = (run.0 as usize, run.1 as usize);
        let dst = &mut dst[start..end];
        match kept(run) {
            Some(src) => dst.copy_from_slice(src),
            None => fill_run(dst, pairs[start], run.2, rows, 128),
        }
    }
    if let Some(factor) = tint {
        simd::tint(dst, factor);
    }
    if !direct {
        simd::over::<K>(out, texels);
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: quads drawn by [`draw`] on this thread.
    static TAKEN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// Tests: the general pixel loop ([`super::rect_general`]) samples
    /// with the weights in [`NEAR_HALF`] taken as 128 on this thread (it
    /// then draws what [`draw`] does).
    static SNAP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: the quads [`draw`] drew on this thread.
#[cfg(test)]
pub(super) fn taken() -> u32 {
    TAKEN.get()
}

/// Tests: whether [`SNAP`] is set (read once per quad: the hook stays out
/// of [`Sampler::taps`], which every linear span loop runs per pixel).
#[cfg(test)]
pub(super) fn snapping() -> bool {
    SNAP.get()
}

/// Tests: the 24.8 fixed-point texel coordinate `t` of a `GL_LINEAR`
/// sample, its weight (`t & 0xFF`, see [`Sampler::taps`]) set to 128 when
/// it is in [`NEAR_HALF`] (the texel it falls in unchanged).
#[cfg(test)]
pub(super) fn snapped(t: i32) -> i32 {
    if NEAR_HALF.contains(&(t.cast_unsigned() & 0xFF)) {
        (t & !0xFF) | 128
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BUILT_MIPS_ONLY, Columns, Target, draw as draw_cmd, draw_quads, prepare};
    use super::{SNAP, TAKEN, average};
    use crate::core::math::Vec2;
    use crate::core::renderer::software::lerp_texel;
    use crate::core::renderer::{
        Blend, DisplayList, DrawCmd, Primitive, Rect, Texture, TextureRef, TextureType, Vertex,
    };

    /// `average` is `lerp_texel` at the weight 128, for every pair of
    /// channel values (each byte of the packed texels at once).
    #[test]
    fn average_is_lerp_texel_at_half_weight() {
        for a in 0..=255u32 {
            for b in 0..=255u32 {
                let pa = a | (b << 8) | ((255 - a) << 16) | ((a ^ b) << 24);
                let pb = b | (a << 8) | ((255 - b) << 16) | ((a & b) << 24);
                assert_eq!(average(pa, pb), lerp_texel(pa, pb, 128), "{a} {b}");
            }
        }
    }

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
    }

    /// A small integer (below 2^16) as a float, exactly.
    fn float(v: u32) -> f32 {
        f32::from(u16::try_from(v).expect("a small integer"))
    }

    /// An RGBA texture of random texels, alphas biased to 0 and 255, or
    /// all opaque (one in three: drawn straight into the frame).
    fn texture(rng: &mut Rng, (w, h): (u32, u32), repeat: bool) -> TextureRef {
        let opaque = rng.below(3) == 0;
        let data: Vec<u8> = (0..w * h)
            .flat_map(|_| {
                let c = rng.next().to_le_bytes();
                let alpha = [0, 255, c[3], 255][usize::from(c[3] % 4)];
                let alpha = if opaque { 255 } else { alpha };
                [c[0], c[1], c[2], alpha]
            })
            .collect();
        Texture::new(TextureType::Rgba, true, repeat, w, h, Some(&data))
    }

    /// A quad of `tex` over `pos` (left, top, right, bottom), its texture
    /// coordinates `uv`, in `col` (`0xRRGGBBAA`), clipped to `clip`.
    fn quad(tex: &TextureRef, pos: [f32; 4], uv: [f32; 4], col: u32, clip: Rect) -> DrawCmd {
        let [x0, y0, x1, y1] = pos;
        let [u0, v0, u1, v1] = uv;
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
            clip,
            bounds: clip,
            smooth: false,
        }
    }

    /// Random images drawn as a half-size frame draws them (no mip level
    /// built, [`BUILT_MIPS_ONLY`]): at two texels per pixel, on whole and
    /// half pixels (the 1080p frame's whole pixels), upright and upside
    /// down (ES's images), clamped and tiled,
    /// shifted by whole texels, tinted or not, clipped anywhere, and some
    /// on quarter pixels (the weights are not 128 one way or both): each
    /// what the general loop draws with the weights near 128 taken as 128
    /// ([`SNAP`]) where the box loop draws it (else as they are), over a
    /// frame of random pixels; the quads whose weights are all 128 without snapping
    /// are the general loop's pixels as they are, the others at most three
    /// steps per channel from them.
    #[test]
    fn box_filtered_quads_draw_what_the_general_loop_draws() {
        let (w, h) = (157, 91);
        let mut rng = Rng(0xB0C5_F117_E400_0001);
        let mut cols = Columns::default();
        BUILT_MIPS_ONLY.set(true);
        // (the box filter's quads, not the motion's half-size copies)
        super::super::motion_mips::set_off(true);
        let base: Vec<u32> = (0..w * h).map(|_| rng.next() | 0xFF00_0000).collect();
        let before = TAKEN.get();
        let rounds = 3000;
        let mut quarter = 0;
        let mut exact = 0;
        let mut worst = 0;
        for round in 0..rounds {
            let size = (1 + rng.below(90), 1 + rng.below(60));
            let repeat = rng.below(3) == 0;
            let tex = texture(&mut rng, size, repeat);
            // on a whole or half pixel, sometimes a quarter one (and
            // whether it is)
            let off = |rng: &mut Rng, n: i32| {
                let q = if rng.below(8) == 0 { 4 } else { 2 };
                let k = rng.below((n + 40).cast_unsigned() * q);
                (float(k) / float(q) - 20.0, q == 4 && k % 2 == 1)
            };
            let ((x0, on_quarter), (y0, _)) = (off(&mut rng, w), off(&mut rng, h));
            quarter += u32::from(on_quarter);
            let (pw, ph) = (float(size.0) / 2.0, float(size.1) / 2.0);
            // shifted by whole texels (a tiled texture's offset)
            let (du, dv) = if repeat {
                (
                    float(rng.below(2 * size.0)) / float(size.0),
                    float(rng.below(2 * size.1)) / float(size.1),
                )
            } else {
                (0.0, 0.0)
            };
            let col = [0xFFFF_FFFF, rng.next(), rng.next() | 0xFF][rng.below(3) as usize];
            let clip = if rng.below(3) == 0 {
                let (cx, cy) = (
                    rng.below(w.cast_unsigned()).cast_signed(),
                    rng.below(h.cast_unsigned()).cast_signed(),
                );
                Rect::new(
                    cx,
                    cy,
                    1 + rng.below((w - cx).cast_unsigned()).cast_signed(),
                    1 + rng.below((h - cy).cast_unsigned()).cast_signed(),
                )
            } else {
                Rect::new(0, 0, w, h)
            };
            // upside down half of the time, as ES draws its images
            let (v0, v1) = if rng.below(2) == 0 {
                (dv + 1.0, dv)
            } else {
                (dv, dv + 1.0)
            };
            let cmd = quad(
                &tex,
                [x0, y0, x0 + pw, y0 + ph],
                [du, v0, du + 1.0, v1],
                col,
                clip,
            );
            let list = DisplayList::from_cmds(&[cmd]);
            let (cmd, verts) = list.iter().next().unwrap();
            let (mut got, mut want, mut bilinear) = (base.clone(), base.clone(), base.clone());
            prepare(cmd, verts, clip);
            draw_quads(&mut Target::new(&mut bilinear, w), clip, cmd, verts, None);
            SNAP.set(true);
            draw_quads(&mut Target::new(&mut want, w), clip, cmd, verts, None);
            SNAP.set(false);
            exact += u32::from(want == bilinear);
            let taken = TAKEN.get();
            draw_cmd(&mut Target::new(&mut got, w), clip, cmd, verts, &mut cols);
            // (a quad the box loop leaves draws the bilinear filter's pixels)
            let want = if TAKEN.get() > taken {
                want
            } else {
                bilinear.clone()
            };
            assert!(
                got == want,
                "round {round}: {size:?} at {x0},{y0} {du},{dv}"
            );
            // a few steps per channel from the bilinear sample
            for (&g, &b) in got.iter().zip(&bilinear) {
                for (g, b) in g.to_le_bytes().into_iter().zip(b.to_le_bytes()) {
                    worst = worst.max(g.abs_diff(b));
                }
            }
        }
        assert!(
            (1..=3).contains(&worst),
            "the largest difference from the bilinear filter: {worst}"
        );
        BUILT_MIPS_ONLY.set(false);
        assert!(
            exact > rounds / 4,
            "{exact} quads drawn as the bilinear filter does"
        );
        let taken = TAKEN.get() - before;
        assert!(quarter > 100, "{quarter} quads on quarter pixels");
        // (a footprint that rounds below two texels per pixel is drawn by
        // the nearest loop: about half of them)
        assert!(taken > rounds * 2 / 5, "box loop taken {taken} times");
    }
}
