//! Textured gradients whose color changes along the rows (MiSTerStation,
//! not in ES): the software renderer's pixel loops for an image drawn with
//! `color` and `colorEnd` and ES's `gradientType` `vertical` (the left
//! corners alike, the right corners alike: ES's "vertical" gradient
//! changes from left to right), over a texture that is not one color
//! (carbon-batocera's top bar: a 1280x720 image under a gradient, filtered
//! with `GL_LINEAR`). [`super::gradient_spans`] hands them here instead of
//! the general loop.
//!
//! What [`super::rect_general`] computes per pixel is the texel (nearest or
//! `GL_LINEAR`), [`super::modulate`]d by the pixel's color, blended over
//! the pixel. The color only depends on the pixel column (the row's left
//! and right colors are the corners', see [`super::lerp_col`]), so it is
//! computed once per column and the rows are those of the flat-colored
//! loops of [`super::rect_spans`] with a tint per column instead of one
//! for the whole row: the same texels, the same modulation
//! ([`super::mul255_channel`] is [`super::mul255`]) and the same blend
//! ([`simd::over`]), bit for bit the general loop (tested in `software.rs`,
//! `gradients_draw_what_the_general_loop_draws`).
//!
//! The `GL_LINEAR` rows use the interleaved byte-wise loop, not the NEON
//! one of [`super::linear`]: its last pass ([`simd::lerp_tint_over`])
//! takes one tint for the whole quad, and a tint per column would be a
//! kernel of its own (assembly, kept only if measured faster on the
//! DE10-Nano). Left for when a screen shows these bars to matter.

use super::checked::CheckedCols;
use super::{Columns, Quad, Sampler, Target, Texels, argb, lerp_col, lerp_tint_bytes, simd};

#[cfg(test)]
thread_local! {
    /// The tests: quads drawn here, nearest and `GL_LINEAR`, on this
    /// thread.
    pub(super) static COUNTS: std::cell::Cell<[u64; 2]> = const { std::cell::Cell::new([0; 2]) };
}

/// Draws `quad` (left corners alike, right corners alike, blended
/// source-over, sampling `sm`'s RGBA texels) into `t`. Returns false
/// (nothing drawn) for an alpha texture (glyphs), left to the general
/// loop.
pub(super) fn columns(
    t: &mut Target<'_>,
    quad: &Quad,
    sm: &Sampler<'_>,
    cols: &mut Columns,
) -> bool {
    let Texels::Rgba(p) = sm.texels else {
        return false;
    };
    let keep = t.keep;
    #[cfg(feature = "perf-stats")]
    super::note_path(if quad.linear {
        crate::core::perf_stats::Timer::ImageLinear
    } else {
        crate::core::perf_stats::Timer::Image
    });
    let (x0, x1) = (quad.px0 as usize, quad.px1 as usize);
    let n = x1 - x0;
    // the color of each pixel column (`rect_general`'s, the row's left and
    // right colors being the corners'), as `modulate` factors in the
    // texels' byte order
    let c = quad.colors;
    let tint_of = |px: i32| {
        let col = lerp_col(
            c[0],
            c[2],
            (px as f32 + 0.5 - quad.x0) / (quad.x1 - quad.x0),
        );
        argb(col).to_ne_bytes()
    };
    let tw = sm.w as usize;
    let texel_row = |y: u32| &p[y as usize * tw..][..tw];
    #[cfg(test)]
    COUNTS.with(|k| {
        let mut v = k.get();
        v[usize::from(quad.linear)] += 1;
        k.set(v);
    });
    if quad.linear {
        let weighted = cols.fill_linear(sm, quad);
        cols.tint.clear();
        cols.tint.extend((quad.px0..quad.px1).map(tint_of));
        let Columns {
            cols: taps,
            weights,
            rows: [h0, h1],
            scratch,
            tint,
            texels,
            ..
        } = cols;
        let weights = weighted.then_some(&weights[..]);
        let taps = CheckedCols::new(taps, tw);
        // as the flat-colored `GL_LINEAR` loop: the texel rows filtered
        // along the row, kept from one pixel row to the next
        let mut held = None;
        for py in quad.py0..quad.py1 {
            let (y0, y1, wy) = sm.taps(quad.v_linear(py), sm.h);
            match held {
                Some(rows) if rows == (y0, y1) => {}
                Some((_, below)) if below == y0 => {
                    std::mem::swap(h0, h1);
                    Columns::filter_row(taps, weights, texel_row(y1), h1, scratch);
                }
                _ => {
                    Columns::filter_row(taps, weights, texel_row(y0), h0, scratch);
                    Columns::filter_row(taps, weights, texel_row(y1), h1, scratch);
                }
            }
            held = Some((y0, y1));
            lerp_tint_bytes(
                scratch.as_flattened_mut(),
                h0.as_flattened(),
                h1.as_flattened(),
                wy as u8,
                Some(tint.as_flattened()),
            );
            texels.clear();
            texels.extend(scratch.iter().map(|t| u32::from_ne_bytes(*t)));
            simd::over(&mut t.row(py)[x0..x1], texels, keep);
        }
        return true;
    }
    cols.fill(sm, quad);
    cols.tint.clear();
    cols.tint.extend((quad.px0..quad.px1).map(tint_of));
    let Columns {
        cols: columns,
        tint,
        texels,
        ..
    } = cols;
    let checked = CheckedCols::new(columns, tw);
    texels.resize(n, 0);
    // the texel row whose tinted texels `texels` holds: the next pixel rows
    // of a magnified texture sample it again
    let mut held = None;
    for py in quad.py0..quad.py1 {
        let ty = sm.wrap(quad.v(py), sm.h) as u32;
        if held != Some(ty) {
            let gathered = checked.gather::<1, _>(texel_row(ty));
            for ((t, [x]), k) in texels.iter_mut().zip(gathered).zip(tint.iter()) {
                *t = tint_texel(x, *k);
            }
            held = Some(ty);
        }
        simd::over(&mut t.row(py)[x0..x1], texels, keep);
    }
    true
}

/// [`super::modulate`] of the packed texel `x` by the color `k` (packed
/// the same way, as bytes): [`super::mul255_channel`] of each byte.
#[inline(always)]
fn tint_texel(x: u32, k: [u8; 4]) -> u32 {
    let b = x.to_ne_bytes();
    u32::from_ne_bytes([
        super::mul255_channel(b[0], k[0]),
        super::mul255_channel(b[1], k[1]),
        super::mul255_channel(b[2], k[2]),
        super::mul255_channel(b[3], k[3]),
    ])
}
