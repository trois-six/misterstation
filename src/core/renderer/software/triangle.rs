//! Rotated quads, triangles: the software renderer's triangle rasterizer
//! (`Renderer_GL21.cpp`'s triangle strips that are not axis-aligned
//! rectangles: images with a `rotation`, carousel logos with
//! `logoRotation`, rotated text).
//!
//! [`general`] is the reference: for every pixel of the triangle's
//! bounding box it computes the barycentric weights in `f32`, tests the
//! top-left fill rule, interpolates the vertex colors and texture
//! coordinates, samples, modulates and blends. [`draw`] gives the same
//! pixels, bit for bit, faster, except for the textured triangles of one
//! flat color (every image: [`affine`] steps their texel coordinates and
//! gives the same pixels to within the rounding it documents, which the
//! tests allow for with `draws_exactly`):
//!
//! * **Row spans.** Each row only visits the pixels near the triangle,
//!   not its whole bounding box (half of which a quad's triangle does not
//!   cover): [`RowBounds`] bounds the error of the `f32` weights against
//!   the exact ones over the box, and widens the exact span by it, so
//!   that no pixel the reference draws is left out; the reference's own
//!   inside test then decides each pixel visited, except those the exact
//!   weights prove inside.
//! * **Per triangle, not per pixel.** A row's weights share its constants
//!   ([`RowWeights`]); a flat gray (every image) interpolates each
//!   distinct channel value once (white: one interpolation instead of
//!   four); texture coordinates of 0 and 1 (ES's images) are sums of
//!   weights ([`Setup::tex_units`]); a white result leaves the texel as it
//!   is (`mul255(t, 255)` is `t`); texels stay packed; source-over blends
//!   with [`over`]. Each case is its own loop ([`Raster::textured`]),
//!   every step inlined.
//! * **Nothing to draw.** A triangle whose vertices are all transparent,
//!   blended source-over, changes no pixel ([`blend`] returns on alpha
//!   0): it is skipped.

use super::raster::Refusal;
use super::source_cache::{self, Back, Key, SourceCache, Take};
use super::{
    Blend, ListCmd, Rect, Sampler, Target, Texels, TextureType, Vertex, argb, bilinear, blend_k,
    math, modulate, mul255, over_k, rgba, span, with_sampler,
};
#[cfg(feature = "perf-stats")]
use super::{Timer, note_path};
use crate::core::math::Vec2;
use crate::core::renderer::raster::{RasterRow, RasterTexture};

mod affine;
use affine::Affine;

#[cfg(test)]
thread_local! {
    /// Benchmarks only (`BENCH_NO_AFFINE`): every triangle keeps the
    /// reference's per-pixel weights, for a count to compare with.
    pub(super) static NO_AFFINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The barycentric weights of a pixel center.
type Weights = (f32, f32, f32);

/// A triangle set up for its pixel loops: what [`general`] and [`draw`]
/// share, so that both sample the same mip level with the same filter.
struct Setup<'a> {
    t: [&'a Vertex; 3],
    /// `t`'s positions.
    a: Vec2,
    b: Vec2,
    c: Vec2,
    /// Twice the signed area.
    area: f32,
    /// The pixels of the bounding box, clipped: `[x0, x1)` x `[y0, y1)`.
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
    cols: [[u32; 4]; 3],
    /// Texels per pixel (picks the mip level).
    footprint: f32,
    /// Batocera's `GL_LINEAR` textures (see `rect`).
    linear: bool,
}

impl<'a> Setup<'a> {
    fn new(clip: Rect, cmd: &ListCmd, t: [&'a Vertex; 3]) -> Option<Self> {
        let (a, b, c) = (t[0].pos, t[1].pos, t[2].pos);
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-6 {
            return None;
        }
        #[cfg(feature = "perf-stats")]
        note_path(Timer::Triangle);
        let (x0, x1) = span(
            a.x.min(b.x).min(c.x),
            a.x.max(b.x).max(c.x),
            clip.x,
            clip.x + clip.w,
        );
        let (y0, y1) = span(
            a.y.min(b.y).min(c.y),
            a.y.max(b.y).max(c.y),
            clip.y,
            clip.y + clip.h,
        );
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let cols = [rgba(t[0].col), rgba(t[1].col), rgba(t[2].col)];
        let (tw, th) = cmd.texture.as_ref().map_or((1.0, 1.0), |t| {
            (t.full_width() as f32, t.full_height() as f32)
        });
        // Texel footprint (in texels of the image's own size, see `rect`): texture-space length of a screen pixel along an edge.
        let edge = |p: Vec2, q: Vec2| (q - p).x.abs().max((q - p).y.abs()).max(1.0);
        let du = ((t[1].tex.x - t[0].tex.x) * tw).abs() / edge(a, b);
        let dv = ((t[2].tex.y - t[0].tex.y) * th).abs() / edge(a, c);
        // Batocera's `GL_LINEAR` textures (see `rect`)
        let linear = cmd.smooth
            && cmd
                .texture
                .as_ref()
                .is_some_and(|t| t.kind() == TextureType::Alpha || du.max(dv) < 2.0);
        Some(Self {
            t,
            a,
            b,
            c,
            area,
            x0,
            x1,
            y0,
            y1,
            cols,
            footprint: du.max(dv),
            linear,
        })
    }

    /// The pixels of the bounding box (clipped).
    fn pixels(&self) -> i64 {
        i64::from(self.x1 - self.x0) * i64::from(self.y1 - self.y0)
    }

    /// The fill rule's edge ownership: top-left, so adjacent triangles
    /// don't overlap.
    fn owned(&self) -> [bool; 3] {
        let (a, b, c, area) = (self.a, self.b, self.c, self.area);
        let owns = |p: Vec2, q: Vec2| {
            let e = q - p;
            if area > 0.0 {
                e.y < 0.0 || (e.y == 0.0 && e.x > 0.0)
            } else {
                e.y > 0.0 || (e.y == 0.0 && e.x < 0.0)
            }
        };
        [owns(b, c), owns(c, a), owns(a, b)]
    }

    /// The barycentric weights of the pixel center `(x, y)` when it is
    /// inside (`inv` = `1 / area`, `owned` = [`owned`](Self::owned)).
    #[inline(always)]
    fn weights(&self, x: f32, y: f32, inv: f32, owned: [bool; 3]) -> Option<(f32, f32, f32)> {
        let inside = |w: f32, own: bool| if own { w >= 0.0 } else { w > 0.0 };
        let (w0, w1, w2) = self.raw_weights(x, y, inv);
        (inside(w0, owned[0]) && inside(w1, owned[1]) && inside(w2, owned[2]))
            .then_some((w0, w1, w2))
    }

    /// [`weights`](Self::weights) without the inside test.
    #[inline(always)]
    fn raw_weights(&self, x: f32, y: f32, inv: f32) -> Weights {
        let (a, b, c) = (self.a, self.b, self.c);
        let w0 = ((c.x - b.x) * (y - b.y) - (c.y - b.y) * (x - b.x)) * inv;
        let w1 = ((a.x - c.x) * (y - c.y) - (a.y - c.y) * (x - c.x)) * inv;
        (w0, w1, 1.0 - w0 - w1)
    }

    /// The texture coordinates as [`tex`](Self::tex) gives them where
    /// every vertex coordinate is 0 or 1 (ES's images: the whole texture,
    /// `units` = [`units`](Self::units)): the sum, in the same order, of
    /// the weights whose coordinate is 1. A product by 0 is a zero, and
    /// adding a zero leaves a sum as it is (a zero's sign aside: the sum
    /// is only scaled and converted to an integer, where both zeros give
    /// 0); a product by 1 is the weight.
    #[inline(always)]
    fn tex_units(&self, (w0, w1, w2): Weights, units: [u8; 2]) -> (f32, f32) {
        let sum = |mask: u8| match mask {
            0 => 0.0,
            1 => w0,
            2 => w1,
            3 => w0 + w1,
            4 => w2,
            5 => w0 + w2,
            6 => w1 + w2,
            _ => w0 + w1 + w2,
        };
        (sum(units[0]), sum(units[1]))
    }

    /// For [`tex_units`](Self::tex_units): the vertices whose `u` (then
    /// `v`) is 1, as bits, when every coordinate is 0 or 1.
    fn units(&self) -> Option<[u8; 2]> {
        let mask = |coord: fn(&Vertex) -> f32| {
            self.t.iter().enumerate().try_fold(0u8, |m, (i, v)| {
                let c = coord(v);
                if c == 0.0 {
                    Some(m)
                } else if c == 1.0 {
                    Some(m | 1 << i)
                } else {
                    None
                }
            })
        };
        Some([mask(|v| v.tex.x)?, mask(|v| v.tex.y)?])
    }

    /// Whether every texture coordinate [`texel_nearest`] scales stays
    /// within `2^30` (half the `i32` range) at every pixel: inside, the
    /// weights are at least 0 and sum to 1 (within a few `f32` roundings),
    /// so the coordinates stay within the vertices' largest. `math::to_i64`
    /// is then the `i32` conversion ([`texel_nearest_small`]).
    ///
    /// [`texel_nearest`]: Self::texel_nearest
    /// [`texel_nearest_small`]: Self::texel_nearest_small
    fn small_texels(&self, (sw, sh): (f32, f32)) -> bool {
        self.t.iter().all(|v| {
            let (u, v) = (v.tex.x * sw * 65536.0, v.tex.y * sh * 65536.0);
            u.abs() < 1_073_741_824.0 && v.abs() < 1_073_741_824.0
        })
    }

    /// The texture coordinates at weights `w`, scaled by the sampled
    /// level's size `(sw, sh)`.
    #[inline(always)]
    fn tex(&self, (w0, w1, w2): (f32, f32, f32)) -> (f32, f32) {
        let t = self.t;
        (
            t[0].tex.x * w0 + t[1].tex.x * w1 + t[2].tex.x * w2,
            t[0].tex.y * w0 + t[1].tex.y * w1 + t[2].tex.y * w2,
        )
    }

    /// The `GL_LINEAR` texel at texture coordinates `(u, v)` of a level
    /// of size `(sw, sh)`, as `0xAARRGGBB`: [`Sampler::fetch_linear`] at
    /// the coordinates the reference computes.
    #[inline(always)]
    fn texel_linear(&self, sm: &Sampler<'_>, (u, v): (f32, f32), (sw, sh): (f32, f32)) -> u32 {
        sm.fetch_linear_argb((u * sw * 256.0) as i32 - 128, (v * sh * 256.0) as i32 - 128)
    }

    /// The nearest texel, as [`texel_linear`](Self::texel_linear):
    /// [`Sampler::fetch`] at the reference's coordinates.
    #[inline(always)]
    fn texel_nearest(&self, sm: &Sampler<'_>, (u, v): (f32, f32), (sw, sh): (f32, f32)) -> u32 {
        sm.fetch_argb(
            math::to_i64(u * sw * 65536.0),
            math::to_i64(v * sh * 65536.0),
        )
    }

    /// [`texel_nearest`](Self::texel_nearest) where
    /// [`small_texels`](Self::small_texels) holds: `math::to_i64` of a
    /// value below `2^31` is its `i32` conversion.
    #[inline(always)]
    fn texel_nearest_small(
        &self,
        sm: &Sampler<'_>,
        (u, v): (f32, f32),
        (sw, sh): (f32, f32),
    ) -> u32 {
        sm.fetch_argb(
            i64::from((u * sw * 65536.0) as i32),
            i64::from((v * sh * 65536.0) as i32),
        )
    }
}

/// The center of pixel row or column `p`: a screen coordinate, far below
/// 2^24, so exact in an `f32`.
#[inline]
#[allow(
    clippy::cast_precision_loss,
    reason = "screen coordinates, far below 2^24"
)]
fn center(p: i32) -> f32 {
    p as f32 + 0.5
}

/// One channel of the vertex colors interpolated at weights `w`, as the
/// reference does it.
#[inline(always)]
fn channel(v: [f32; 3], (w0, w1, w2): (f32, f32, f32)) -> u32 {
    (v[0] * w0 + v[1] * w1 + v[2] * w2).clamp(0.0, 255.0) as u32
}

/// [`channel`] with an integer clamp: `x.clamp(0.0, 255.0) as u32` is
/// `(x as u32).min(255)` for every `x` (the conversion saturates negative
/// values and NaN to 0, and the part above 255 truncates to 255 or more).
#[inline(always)]
fn channel_fast(v: [f32; 3], (w0, w1, w2): (f32, f32, f32)) -> u32 {
    ((v[0] * w0 + v[1] * w1 + v[2] * w2) as u32).min(255)
}

/// The reference triangle loop: every pixel of the bounding box, every
/// step per pixel (see the module documentation). Also the [`prepare`]
/// pass (`target.prepare`: the mip level is built, nothing drawn).
///
/// [`prepare`]: super::prepare
pub(super) fn general<const K: bool>(
    target: &mut Target<'_>,
    clip: Rect,
    cmd: &ListCmd,
    t: [&Vertex; 3],
) {
    let Some(s) = Setup::new(clip, cmd, t) else {
        return;
    };
    with_sampler(
        cmd,
        s.footprint,
        target.prepare,
        (target.built_mips, 0),
        |sampler| {
            let (sw, sh) = sampler.map_or((1.0, 1.0), |s| (s.w as f32, s.h as f32));
            let inv = 1.0 / s.area;
            let owned = s.owned();
            let cols = s.cols;
            for py in s.y0..s.y1 {
                let y = center(py);
                let row = target.row(py);
                for px in s.x0..s.x1 {
                    let x = center(px);
                    let Some(w) = s.weights(x, y, inv, owned) else {
                        continue;
                    };
                    let mut col = [0u32; 4];
                    for (ch, out) in col.iter_mut().enumerate() {
                        *out = channel(
                            [cols[0][ch] as f32, cols[1][ch] as f32, cols[2][ch] as f32],
                            w,
                        );
                    }
                    let src = match sampler {
                        Some(sm) => {
                            let (u, v) = s.tex(w);
                            let texel = if s.linear {
                                sm.fetch_linear(
                                    (u * sw * 256.0) as i32 - 128,
                                    (v * sh * 256.0) as i32 - 128,
                                )
                            } else {
                                sm.fetch(
                                    math::to_i64(u * sw * 65536.0),
                                    math::to_i64(v * sh * 65536.0),
                                )
                            };
                            modulate(texel, col)
                        }
                        None => col,
                    };
                    blend_k::<K>(&mut row[px as usize], src, cmd.src, cmd.dst);
                }
            }
        },
    );
}

/// [`general`]'s pixels, faster (see the module documentation).
pub(super) fn draw<const K: bool>(
    target: &mut Target<'_>,
    clip: Rect,
    cmd: &ListCmd,
    t: [&Vertex; 3],
) {
    if target.prepare {
        general::<K>(target, clip, cmd, t);
        return;
    }
    let Some(s) = Setup::new(clip, cmd, t) else {
        return;
    };
    if (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
        && s.cols.iter().all(|c| c[3] == 0)
    {
        // every source alpha is 0 (`mul255(t, 0)` is 0): `blend` leaves
        // the pixels as they are
        return;
    }
    let c = s.cols[0];
    // a source-over image of one flat color, large enough: its sources may
    // be kept from a frame to the next (see `source_cache`)
    let cache = target.sources.filter(|_| {
        (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
            && s.cols[1] == c
            && s.cols[2] == c
            && s.pixels() >= source_cache::MIN_PIXELS
    });
    #[cfg(test)]
    let cache = cache.filter(|_| !NO_AFFINE.get());
    with_sampler(cmd, s.footprint, false, (target.built_mips, 0), |sampler| {
        let mut fill = None;
        if let (Some(cache), Some(sm)) = (cache, sampler) {
            match kept_sources::<K>(target, cache, &s, cmd, sm) {
                Take::Hit(()) => return,
                Take::Fill(kept) => fill = Some((cache, kept)),
                Take::Draw => {}
            }
        }
        let bounds = RowBounds::new(&s);
        let r = Raster {
            s: &s,
            bounds: bounds.as_ref(),
            cmd,
        };
        if let (Some(sm), Some(aff)) = (sampler, affine_of(&s, bounds.as_ref(), sampler)) {
            match fill {
                // the sources computed into the cache, then blended from
                // there as the next frames will
                Some((cache, mut kept)) => {
                    r.affine_sources(&mut kept, sm, &aff, c);
                    kept.blend::<K>(target);
                    cache.give_back(kept, Back::Kept);
                }
                None => r.affine::<K>(target, sm, &aff, c),
            }
            return;
        }
        if let Some((cache, kept)) = fill {
            cache.give_back(kept, Back::Plain);
        }
        if s.cols[1] == c && s.cols[2] == c && c[1] == c[0] && c[2] == c[0] {
            r.textured::<_, K>(target, sampler, Gray::new(c));
        } else {
            r.textured::<_, K>(
                target,
                sampler,
                AnyColor(s.cols.map(|c| c.map(|v| v as f32))),
            );
        }
    });
}

/// The triangle `s` of `cmd`, sampled from `sm`, blended from the sources
/// kept in `cache` when they are there (`Hit`), or the buffers to compute
/// them into (`Fill`). Out of line: the loops of the triangles that are
/// not kept stay as they were.
#[inline(never)]
fn kept_sources<const K: bool>(
    target: &mut Target<'_>,
    cache: &SourceCache,
    s: &Setup<'_>,
    cmd: &ListCmd,
    sm: &Sampler<'_>,
) -> Take<()> {
    let Some(key) = source_key(s, cmd, sm) else {
        return Take::Draw;
    };
    match cache.take(&key) {
        Take::Hit(kept) => {
            kept.blend::<K>(target);
            cache.give_back(kept, Back::Kept);
            Take::Hit(())
        }
        Take::Fill(kept) => Take::Fill(kept),
        Take::Draw => Take::Draw,
    }
}

/// What the sources of the triangle `s` of `cmd`, sampled from `sm`, depend
/// on (see `source_cache`): `None` without a texture.
fn source_key(s: &Setup<'_>, cmd: &ListCmd, sm: &Sampler<'_>) -> Option<Key> {
    let tex = cmd.texture.as_ref()?;
    let flags = u32::from(s.linear)
        | u32::from(sm.repeat) << 1
        | u32::from(matches!(sm.texels, Texels::Alpha(_))) << 2;
    Some(Key::new(
        s.t,
        [s.x0, s.x1, s.y0, s.y1],
        (tex.id(), tex.version()),
        [sm.w, sm.h],
        flags,
    ))
}

/// What [`raster_rows`] found of a triangle.
pub(super) enum RasterTriangle {
    /// It draws nothing ([`draw`] returns at once).
    Nothing,
    /// [`draw`] draws it with the affine stepping: its box `[x0, x1) x
    /// [y0, y1)`, its rows (appended), steps, filter and flat color
    /// (`[r, g, b, a]`), and the level it samples, resident.
    Affine {
        x0: i32,
        x1: i32,
        y0: i32,
        y1: i32,
        step: [i64; 2],
        linear: bool,
        texture: RasterTexture,
    },
}

/// MiSTer's rasterizer (its AFFINE op, phase P3; MiSTerStation, not in
/// ES): the rows [`draw`] draws of the triangle `t` with the affine
/// stepping, appended to `rows`, one per row of its box: the pixels its
/// inside tests take (`[x0, x1)`, the row's `RowBounds` span and the
/// reference's `f32` test of the pixels near an edge, as `affine_rows`
/// decides them) and the 32.32 coordinates at the first (`Affine::start`
/// at the span's start, stepped to it, as `at` gives them). `resident`
/// makes the level it samples resident. `Err(Turned)` when [`draw`]
/// takes another path (no flat color, no texture, no row bounds, a
/// repeated texture, the coordinates' limits) or a row's pixels are not
/// one span; the other refusals are `resident`'s.
pub(super) fn raster_rows(
    clip: Rect,
    cmd: &ListCmd,
    t: [&Vertex; 3],
    rows: &mut Vec<RasterRow>,
    resident: &mut dyn FnMut(&Sampler<'_>) -> Result<RasterTexture, Refusal>,
) -> Result<RasterTriangle, Refusal> {
    let Some(s) = Setup::new(clip, cmd, t) else {
        return Ok(RasterTriangle::Nothing);
    };
    if (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
        && s.cols.iter().all(|c| c[3] == 0)
    {
        return Ok(RasterTriangle::Nothing);
    }
    let mut out = Err(Refusal::Turned);
    // (as `draw` samples it in a frame: the levels built)
    with_sampler(cmd, s.footprint, false, (true, 0), |sampler| {
        let Some(sm) = sampler.filter(|sm| !sm.repeat) else {
            return;
        };
        let bounds = RowBounds::new(&s);
        let (Some(aff), Some(rb)) = (affine_of(&s, bounds.as_ref(), sampler), bounds.as_ref())
        else {
            return;
        };
        let texture = match resident(sm) {
            Ok(t) => t,
            Err(why) => {
                out = Err(why);
                return;
            }
        };
        let start = rows.len();
        let inv = 1.0 / s.area;
        let owned = s.owned();
        let [sx, sy] = aff.step();
        let slow = slow_rows();
        for py in s.y0..s.y1 {
            let y = center(py);
            let (x0, x1) = rb.row(f64::from(y), s.x0, s.x1);
            let test = |px: i32| s.weights(center(px), y, inv, owned).is_some();
            let span = if slow {
                // (the reference: every pixel of the box tested)
                let first = (s.x0..s.x1).find(|&px| test(px));
                first.map(|first| {
                    let last = (first..s.x1).rev().find(|&px| test(px)).unwrap_or(first);
                    ((first..=last).all(test)).then_some((first, last))
                })
            } else {
                let (i0, i1) = rb.inside_tight(f64::from(y), x0, x1);
                if i0 < i1 {
                    // `[i0, i1)` is taken; each pixel near an end tested
                    // once: from the first taken on, every one up to `i0`
                    // (and from `i1` to the last) must be
                    Some(ends(x0, (i0, i1), x1, test))
                } else {
                    let first = (x0..x1).find(|&px| test(px));
                    first.map(|first| {
                        let last = (first..x1).rev().find(|&px| test(px)).unwrap_or(first);
                        ((first..=last).all(test)).then_some((first, last))
                    })
                }
            };
            let Some(span) = span else {
                rows.push(RasterRow::default());
                continue;
            };
            // (one span: every pixel between the first and the last taken)
            let Some((first, last)) = span else {
                rows.truncate(start);
                return;
            };
            let [u0, v0] = aff.start(x0, py);
            let skip = i64::from(first - x0);
            rows.push(RasterRow {
                x0: first,
                x1: last + 1,
                u: u0.wrapping_add(skip.wrapping_mul(sx)),
                v: v0.wrapping_add(skip.wrapping_mul(sy)),
            });
        }
        out = Ok(RasterTriangle::Affine {
            x0: s.x0,
            x1: s.x1,
            y0: s.y0,
            y1: s.y1,
            step: [sx, sy],
            linear: s.linear,
            texture,
        });
    });
    out
}

/// The span of a row whose pixels `[i0, i1)` are inside for sure, between
/// `x0` and `x1`: its first and last pixels (`test` the reference's inside
/// test of the others), `None` when its pixels are not one span. Each pixel
/// of `[x0, i0)` and `[i1, x1)` is tested once.
#[inline]
fn ends(x0: i32, (i0, i1): (i32, i32), x1: i32, test: impl Fn(i32) -> bool) -> Option<(i32, i32)> {
    let mut first = i0;
    let mut px = x0;
    while px < i0 {
        if test(px) {
            first = px;
            // every pixel up to the sure ones taken
            if !(px + 1..i0).all(&test) {
                return None;
            }
            break;
        }
        px += 1;
    }
    let mut last = i1 - 1;
    let mut px = x1 - 1;
    while px >= i1 {
        if test(px) {
            last = px;
            if !(i1..px).all(&test) {
                return None;
            }
            break;
        }
        px -= 1;
    }
    Some((first, last))
}

#[cfg(test)]
thread_local! {
    /// Tests: [`RowBounds::inside_tight`] by divisions with a pixel of padding
    /// (the reference of its crossings).
    pub(super) static PADDED_INSIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    /// Tests: [`raster_rows`] tests every pixel of each row's span.
    pub(super) static SLOW_ROWS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`raster_rows`] tests every pixel of each row's span (the timing's
/// reference, and the board's with `MISTERSTATION_PERF_OFF=rows`).
fn slow_rows() -> bool {
    let slow = false;
    #[cfg(test)]
    let slow = slow || SLOW_ROWS.get();
    #[cfg(feature = "perf-stats")]
    let slow = slow || crate::core::perf_stats::off("rows");
    slow
}

/// The affine stepping of a textured triangle of one flat color (see
/// [`affine`]), when it takes that path.
fn affine_of(
    s: &Setup<'_>,
    bounds: Option<&RowBounds>,
    sampler: Option<&Sampler<'_>>,
) -> Option<Affine> {
    #[cfg(test)]
    if NO_AFFINE.get() {
        return None;
    }
    let c = s.cols[0];
    let flat = s.cols[1] == c && s.cols[2] == c;
    let sm = sampler?;
    if !flat {
        return None;
    }
    Affine::new(s, bounds?, sm)
}

/// Whether [`draw`] gives [`general`]'s pixels bit for bit for the
/// triangle `t`: false when it takes the affine stepping, whose samples
/// differ by the rounding the module documents.
#[cfg(test)]
pub(super) fn draws_exactly(clip: Rect, cmd: &ListCmd, t: [&Vertex; 3], built_mips: bool) -> bool {
    let Some(s) = Setup::new(clip, cmd, t) else {
        return true;
    };
    let bounds = RowBounds::new(&s);
    let mut exact = true;
    with_sampler(cmd, s.footprint, false, (built_mips, 0), |sampler| {
        exact = affine_of(&s, bounds.as_ref(), sampler).is_none();
    });
    exact
}

/// The interpolated color of a pixel from its weights, as `0xAARRGGBB`:
/// the source of an untextured triangle, the factors [`modulate`]
/// multiplies a texel by.
trait Color: Copy {
    fn at(self, w: Weights) -> u32;
}

/// A flat gray (white: every image), with any alpha: each distinct value
/// interpolated once ([`channel`] of the same value for every channel
/// gives the same result), 0 staying 0 (`0 * w` sums to a zero).
#[derive(Clone, Copy)]
struct Gray {
    c: [u32; 4],
    v: [f32; 3],
    a: [f32; 3],
}

impl Gray {
    fn new(c: [u32; 4]) -> Self {
        Self {
            c,
            v: [c[0] as f32; 3],
            a: [c[3] as f32; 3],
        }
    }
}

impl Color for Gray {
    #[inline(always)]
    fn at(self, w: Weights) -> u32 {
        let c = self.c;
        let f = if c[0] == 0 {
            0
        } else {
            channel_fast(self.v, w)
        };
        let fa = if c[3] == c[0] {
            f
        } else if c[3] == 0 {
            0
        } else {
            channel_fast(self.a, w)
        };
        (fa << 24) | (f * 0x0001_0101)
    }
}

/// Any vertex colors, `[vertex][channel]`: each channel interpolated.
#[derive(Clone, Copy)]
struct AnyColor([[f32; 4]; 3]);

impl Color for AnyColor {
    #[inline(always)]
    fn at(self, w: Weights) -> u32 {
        let c = self.0;
        let mut col = [0u32; 4];
        for (ch, out) in col.iter_mut().enumerate() {
            *out = channel_fast([c[0][ch], c[1][ch], c[2][ch]], w);
        }
        argb(col)
    }
}

/// The source pixel at weights `w`, `0xAARRGGBB`.
trait Source {
    fn at(&self, w: Weights) -> u32;
}

/// An untextured triangle: its color.
struct Solid<C>(C);

impl<C: Color> Source for Solid<C> {
    #[inline(always)]
    fn at(&self, w: Weights) -> u32 {
        self.0.at(w)
    }
}

/// A textured triangle: the texel at the interpolated coordinates
/// ([`Setup::tex`], or with `UNITS` [`Setup::tex_units`]; `LINEAR`:
/// `GL_LINEAR`; `SMALL`: [`Setup::texel_nearest_small`]), [`tinted`] by
/// the color.
struct Textured<'a, C, const UNITS: bool, const LINEAR: bool, const SMALL: bool> {
    s: &'a Setup<'a>,
    sm: &'a Sampler<'a>,
    size: (f32, f32),
    units: [u8; 2],
    color: C,
}

impl<C: Color, const UNITS: bool, const LINEAR: bool, const SMALL: bool> Source
    for Textured<'_, C, UNITS, LINEAR, SMALL>
{
    #[inline(always)]
    fn at(&self, w: Weights) -> u32 {
        let uv = if UNITS {
            self.s.tex_units(w, self.units)
        } else {
            self.s.tex(w)
        };
        let texel = if LINEAR {
            self.s.texel_linear(self.sm, uv, self.size)
        } else if SMALL {
            self.s.texel_nearest_small(self.sm, uv, self.size)
        } else {
            self.s.texel_nearest(self.sm, uv, self.size)
        };
        tinted(texel, self.color.at(w))
    }
}

/// What [`draw`]'s loops share.
#[derive(Clone, Copy)]
struct Raster<'a> {
    s: &'a Setup<'a>,
    bounds: Option<&'a RowBounds>,
    cmd: &'a ListCmd,
}

impl Raster<'_> {
    /// The rows with the texture's [`Source`] (monomorphized per kind).
    fn textured<C: Color, const K: bool>(
        self,
        target: &mut Target<'_>,
        sampler: Option<&Sampler<'_>>,
        color: C,
    ) {
        let Some(sm) = sampler else {
            self.rows::<K>(target, &Solid(color));
            return;
        };
        let s = self.s;
        let size = (sm.w as f32, sm.h as f32);
        let found = s.units();
        let units = found.unwrap_or_default();
        macro_rules! with {
            ($units:literal, $linear:literal, $small:literal) => {
                self.rows::<K>(
                    target,
                    &Textured::<C, $units, $linear, $small> {
                        s,
                        sm,
                        size,
                        units,
                        color,
                    },
                )
            };
        }
        match (found.is_some(), s.linear, s.small_texels(size)) {
            (true, true, _) => with!(true, true, false),
            (false, true, _) => with!(false, true, false),
            (true, false, true) => with!(true, false, true),
            (false, false, true) => with!(false, false, true),
            (_, false, false) => with!(false, false, false),
        }
    }

    /// The rows of the triangle: each pixel of a row's span
    /// ([`RowBounds`]) that the reference's inside test keeps, its source
    /// at its weights blended as the reference does ([`put`]). The pixels
    /// [`RowBounds::inside`] proves inside skip the test.
    #[inline(always)]
    fn rows<const K: bool>(self, target: &mut Target<'_>, src: &impl Source) {
        let (s, cmd) = (self.s, self.cmd);
        let inv = 1.0 / s.area;
        let owned = s.owned();
        let src_over = (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
        for py in s.y0..s.y1 {
            let y = center(py);
            let (x0, x1, i0, i1) = match self.bounds {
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
            for px in (x0..i0).chain(i1..x1) {
                if let Some(w) = s.weights(center(px), y, inv, owned) {
                    put::<K>(&mut row[px as usize], src.at(w), src_over, cmd);
                }
            }
            let weights = RowWeights::new(s, y, inv);
            for (px, d) in (i0..i1).zip(&mut row[i0 as usize..i1 as usize]) {
                put::<K>(d, src.at(weights.at(center(px))), src_over, cmd);
            }
        }
    }
}

/// [`Setup::raw_weights`] along a row: what does not change along it
/// computed once, the same operations in the same order.
struct RowWeights {
    k0: f32,
    s0: f32,
    bx: f32,
    k1: f32,
    s1: f32,
    cx: f32,
    inv: f32,
}

impl RowWeights {
    #[inline(always)]
    fn new(s: &Setup<'_>, y: f32, inv: f32) -> Self {
        let (a, b, c) = (s.a, s.b, s.c);
        Self {
            k0: (c.x - b.x) * (y - b.y),
            s0: c.y - b.y,
            bx: b.x,
            k1: (a.x - c.x) * (y - c.y),
            s1: a.y - c.y,
            cx: c.x,
            inv,
        }
    }

    #[inline(always)]
    fn at(&self, x: f32) -> Weights {
        let w0 = (self.k0 - self.s0 * (x - self.bx)) * self.inv;
        let w1 = (self.k1 - self.s1 * (x - self.cx)) * self.inv;
        (w0, w1, 1.0 - w0 - w1)
    }
}

/// The source `p` (`0xAARRGGBB`) blended onto `d` as the reference does:
/// [`over_k`] for source-over (it is [`blend_k`] with those factors),
/// keeping the alpha with `K`.
#[inline(always)]
fn put<const K: bool>(d: &mut u32, p: u32, src_over: bool, cmd: &ListCmd) {
    if src_over {
        over_k::<K>(d, p);
    } else {
        blend_k::<K>(d, rgba_of_argb(p), cmd.src, cmd.dst);
    }
}

/// [`modulate`] of the texel `t` by the color `k`, both `0xAARRGGBB`
/// (`mul255(t, 255)` is `t`: a white color leaves it as it is).
#[inline(always)]
fn tinted(t: u32, k: u32) -> u32 {
    if k == u32::MAX {
        return t;
    }
    let [tb, tg, tr, ta] = t.to_le_bytes();
    let [kb, kg, kr, ka] = k.to_le_bytes();
    let m = |x: u8, y: u8| mul255(u32::from(x), u32::from(y));
    m(ta, ka) << 24 | m(tr, kr) << 16 | m(tg, kg) << 8 | m(tb, kb)
}

/// `0xAARRGGBB` to `[r, g, b, a]`.
#[inline(always)]
fn rgba_of_argb(p: u32) -> [u32; 4] {
    [(p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF, p >> 24]
}

/// The pixels of each row a triangle may cover: the exact barycentric
/// weights `λ` (as linear functions of the pixel center, in `f64`) above
/// `-margin`, where `margin` bounds how far the reference's `f32` weights
/// fall from them over the bounding box. A pixel outside has an `f32`
/// weight below 0, which the reference's inside test rejects: the rows'
/// spans hold every pixel the reference draws (plus a pixel of padding
/// on each side), and the inside test decides each of them.
///
/// The bound: with `u = 2^-24` (`f32` rounding), each edge function
/// `(c.x - b.x) * (y - b.y) - (c.y - b.y) * (x - b.x)` and the area are
/// computed within `4u` of the sum of their products' magnitudes `P`
/// (two subtractions per product, the product, the difference), so a
/// weight within `(e + |λ| * eA) / (|A| - eA) + 3u (|λ| + 1)` of `λ`, and
/// `1 - w0 - w1` within the two weights' errors plus its two roundings;
/// the margin is four times that, plus the `f64` rounding of the
/// coefficients. A triangle so thin that the area's own error reaches a
/// quarter of it gets no bounds (its rows visit the whole box, as the
/// reference).
///
/// Not a port (performance): for MiSTer's rasterizer's rows, the pixels
/// inside for sure ([`inside_tight`]) are where `λ_i - margin = 0` crosses
/// the row, a linear function of the row
/// ([`Crossing`]: a multiply-add instead of a division per edge and row,
/// its floor and ceiling in integers), without a pixel of padding: a pixel
/// whose center has every `λ_i >= margin` passes the reference's test
/// (the margin is four times the `f32` weights' error), and the
/// crossings' own `f64` error is a millionth of a pixel at most. Fewer
/// pixels are tested at each end of a row; the pixels and the rows are the
/// same (the rows' and the turned images' tests compare them with every
/// pixel of the box tested).
///
/// [`inside_tight`]: RowBounds::inside_tight
struct RowBounds {
    /// `λ_i(x, y) = k[i] + gx[i] * x + gy[i] * y`.
    k: [f64; 3],
    gx: [f64; 3],
    gy: [f64; 3],
    margin: f64,
    /// Each edge's sure crossing, when it is well conditioned.
    at: [Option<Crossing>; 3],
}

/// Where `λ_i - margin` is 0 on the row at `y`: `x = at + step * y`.
#[derive(Clone, Copy)]
struct Crossing {
    at: f64,
    step: f64,
}

/// The crossings' coefficients past which the multiply-add could move a
/// crossing by more than a millionth of a pixel (`f64`'s 2^-52 of 2^30):
/// the division instead.
const CROSSING_MAX: f64 = 1_073_741_824.0;

/// `v.floor()` of a `v` clamped to `[lo, hi]` (pixel columns, within
/// `i32`), without the C library's `floor`.
#[inline]
fn floor_within(v: f64, lo: f64, hi: f64) -> f64 {
    let v = v.clamp(lo, hi);
    #[allow(clippy::cast_possible_truncation, reason = "clamped to pixel columns")]
    let t = v as i32;
    f64::from(t - i32::from(f64::from(t) > v))
}

/// `v.ceil()` of a `v` clamped to `[lo, hi]`, as [`floor_within`].
#[inline]
fn ceil_within(v: f64, lo: f64, hi: f64) -> f64 {
    let v = v.clamp(lo, hi);
    #[allow(clippy::cast_possible_truncation, reason = "clamped to pixel columns")]
    let t = v as i32;
    f64::from(t + i32::from(f64::from(t) < v))
}

impl RowBounds {
    fn new(s: &Setup<'_>) -> Option<Self> {
        let p = [s.a, s.b, s.c].map(|v| [f64::from(v.x), f64::from(v.y)]);
        if p.iter().flatten().any(|v| !v.is_finite()) {
            return None;
        }
        let [a, b, c] = p;
        let u = f64::from(f32::EPSILON) / 2.0;
        let q = [
            ((b[0] - a[0]) * (c[1] - a[1])).abs(),
            ((b[1] - a[1]) * (c[0] - a[0])).abs(),
        ];
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        let e_area = 5.0 * u * (q[0] + q[1]);
        if !area.is_finite() || area == 0.0 || e_area > 0.25 * area.abs() {
            return None;
        }
        // λ0 over edge b-c, λ1 over c-a, λ2 = 1 - λ0 - λ1
        let edge = |p: [f64; 2], q: [f64; 2]| {
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            (-dx * p[1] + dy * p[0], -dy, dx)
        };
        let (k0, gx0, gy0) = edge(b, c);
        let (k1, gx1, gy1) = edge(c, a);
        let k = [k0 / area, k1 / area, 1.0 - (k0 + k1) / area];
        let gx = [gx0 / area, gx1 / area, -(gx0 + gx1) / area];
        let gy = [gy0 / area, gy1 / area, -(gy0 + gy1) / area];
        // the box's pixel centers
        let xs = [f64::from(s.x0) + 0.5, f64::from(s.x1) - 0.5];
        let ys = [f64::from(s.y0) + 0.5, f64::from(s.y1) - 0.5];
        let far = |v: f64, r: [f64; 2]| (r[0] - v).abs().max((r[1] - v).abs());
        // the products' magnitudes of each edge function over the box
        let products = |p: [f64; 2], q: [f64; 2]| {
            (q[0] - p[0]).abs() * far(p[1], ys) + (q[1] - p[1]).abs() * far(p[0], xs)
        };
        let e = 5.0 * u * products(b, c).max(products(c, a));
        let mut lambda = 0.0f64;
        let mut size = 0.0f64;
        for i in 0..3 {
            for x in xs {
                for y in ys {
                    lambda = lambda.max((k[i] + gx[i] * x + gy[i] * y).abs());
                }
            }
            size = size.max(k[i].abs() + gx[i].abs() * xs[1].abs().max(xs[0].abs()));
            size = size.max(k[i].abs() + gy[i].abs() * ys[1].abs().max(ys[0].abs()));
        }
        let w01 = (e + lambda * e_area) / (area.abs() - e_area) + 3.0 * u * (lambda + 1.0);
        let w2 = 2.0 * w01 + 3.0 * u * (1.0 + 2.0 * (lambda + w01));
        let margin = 4.0 * w2 + 1e-12 * (size + 1.0);
        let at = [0, 1, 2].map(|i| {
            let g = gx[i];
            let c = Crossing {
                at: -(k[i] - margin) / g,
                step: -gy[i] / g,
            };
            (g != 0.0 && c.at.abs() < CROSSING_MAX && c.step.abs() < CROSSING_MAX).then_some(c)
        });
        #[cfg(test)]
        let at = if PADDED_INSIDE.get() { [None; 3] } else { at };
        margin.is_finite().then_some(Self {
            k,
            gx,
            gy,
            margin,
            at,
        })
    }

    /// The pixels `[x0, x1)` of row `y` (a pixel center) that may be
    /// inside, within `[lo, hi)`.
    #[inline]
    fn row(&self, y: f64, lo: i32, hi: i32) -> (i32, i32) {
        let (mut x0, mut x1) = (f64::from(lo), f64::from(hi));
        for i in 0..3 {
            // λ + margin = a + g * x >= 0, x = px + 0.5
            let a = self.k[i] + self.gy[i] * y + self.margin;
            let g = self.gx[i];
            if g > 0.0 {
                x0 = x0.max((-a / g - 0.5).floor() - 1.0);
            } else if g < 0.0 {
                x1 = x1.min((-a / g - 0.5).floor() + 2.0);
            } else if a < 0.0 {
                return (lo, lo);
            }
        }
        let x0 = x0.max(f64::from(lo)) as i32;
        let x1 = x1.min(f64::from(hi)) as i32;
        (x0, x1.max(x0))
    }

    /// The pixels `[x0, x1)` of row `y` within `[lo, hi)` that are inside
    /// for sure: every exact weight at least `margin`, so every `f32`
    /// weight above 0 (the inside test passes, owned edge or not), with a
    /// pixel of padding; empty (`(lo, lo)`) when none is.
    #[inline]
    fn inside(&self, y: f64, lo: i32, hi: i32) -> (i32, i32) {
        let (mut x0, mut x1) = (f64::from(lo), f64::from(hi));
        for i in 0..3 {
            // λ - margin = a + g * x >= 0, x = px + 0.5
            let a = self.k[i] + self.gy[i] * y - self.margin;
            let g = self.gx[i];
            if g > 0.0 {
                x0 = x0.max((-a / g - 0.5).ceil() + 1.0);
            } else if g < 0.0 {
                x1 = x1.min((-a / g - 0.5).floor());
            } else if a < 0.0 {
                return (lo, lo);
            }
        }
        // (NaN bounds: none inside)
        if x0.partial_cmp(&x1) != Some(std::cmp::Ordering::Less) {
            return (lo, lo);
        }
        let x0 = x0.max(f64::from(lo)) as i32;
        let x1 = x1.min(f64::from(hi)) as i32;
        if x0 < x1 { (x0, x1) } else { (lo, lo) }
    }

    /// [`inside`](Self::inside) without its pixel of padding, from the
    /// crossings ([`Crossing`]) where they are well conditioned: MiSTer's
    /// rasterizer's rows ([`raster_rows`]), which test the fewer pixels.
    /// (The CPU's `draw` keeps the padded bounds: with these its turned
    /// images' bench took 20 % more instructions.)
    #[inline]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "pixel columns, within `lo` and `hi`"
    )]
    fn inside_tight(&self, y: f64, lo: i32, hi: i32) -> (i32, i32) {
        let (mut x0, mut x1) = (f64::from(lo), f64::from(hi));
        // (crossings beyond the columns give the same pixels)
        let (a_lo, a_hi) = (x0 - 4.0, x1 + 4.0);
        for i in 0..3 {
            let g = self.gx[i];
            if let Some(c) = self.at[i] {
                // px + 0.5 on the inner side of the crossing
                let x = c.at + c.step * y - 0.5;
                if g > 0.0 {
                    x0 = x0.max(ceil_within(x, a_lo, a_hi));
                } else {
                    x1 = x1.min(floor_within(x, a_lo, a_hi) + 1.0);
                }
                continue;
            }
            // λ - margin = a + g * x >= 0, x = px + 0.5
            let a = self.k[i] + self.gy[i] * y - self.margin;
            if g > 0.0 {
                x0 = x0.max((-a / g - 0.5).ceil() + 1.0);
            } else if g < 0.0 {
                x1 = x1.min((-a / g - 0.5).floor());
            } else if a < 0.0 {
                return (lo, lo);
            }
        }
        // (NaN bounds: none inside)
        if x0.partial_cmp(&x1) != Some(std::cmp::Ordering::Less) {
            return (lo, lo);
        }
        let x0 = x0.max(f64::from(lo)) as i32;
        let x1 = x1.min(f64::from(hi)) as i32;
        if x0 < x1 { (x0, x1) } else { (lo, lo) }
    }
}

impl Sampler<'_> {
    /// [`fetch`](Self::fetch) as `0xAARRGGBB`.
    #[inline(always)]
    fn fetch_argb(&self, u: i64, v: i64) -> u32 {
        let (mut x, mut y) = ((u >> 16) as i32, (v >> 16) as i32);
        if self.repeat {
            x = x.rem_euclid(self.w);
            y = y.rem_euclid(self.h);
        } else {
            x = x.clamp(0, self.w - 1);
            y = y.clamp(0, self.h - 1);
        }
        let i = (y * self.w + x) as usize;
        match self.texels {
            Texels::Rgba(p) => p[i],
            Texels::Alpha(p) => u32::from(p[i]) << 24 | 0x00FF_FFFF,
        }
    }

    /// [`fetch_linear`](Self::fetch_linear) as `0xAARRGGBB`.
    #[inline(always)]
    fn fetch_linear_argb(&self, u: i32, v: i32) -> u32 {
        argb(self.fetch_linear(u, v))
    }
}

#[cfg(test)]
mod tests;
