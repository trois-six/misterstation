//! A half-size motion frame drawn by MiSTer's menu core (MiSTerStation,
//! not in ES; phase P1 of `docs/research/mister-fpga-rasterizer.md`).
//!
//! When the surface has a rasterizer ([`Surface::raster_frames`]), a
//! frame of a motion is drawn at half the size by the core instead of the
//! CPU: its halved display list becomes a list of axis-aligned quads
//! ([`RasterQuad`]), set up exactly as the pixel loops set them up
//! ([`with_quad`]: the clip, the level sampled, nearest or `GL_LINEAR`),
//! with the textures they sample made resident in the core's memory
//! ([`Surface::raster_texture`]). The core draws the frame into the page
//! the surface shows next, and the CPU only translates the list.
//!
//! **What it takes**: axis-aligned quads (solid or textured, RGBA or alpha
//! texels, clamped), of one color, blended source-over or copied; from
//! the core's phase P3 (`turned`), turned textured triangles of one flat
//! color too, as rows of the pixels the software's affine stepping draws
//! with their 32.32 starts (`triangle::raster_rows`): the same pixels, bit
//! for bit. A frame with anything else (lines, other triangles, gradient
//! quads, a repeated texture, other blend factors, a video key, more than
//! [`MAX_QUADS`] quads or [`MAX_ROWS`] rows) or with a texture not
//! resident yet is drawn by the CPU as before ([`Refusal`]): the
//! rasterizer is a path of the same frames, never a different picture of
//! the screen than the motion's rule allows.
//!
//! **Its pixels**: the core's arithmetic is the software renderer's
//! (mul255, the two-step 8-bit lerp, the blend); its texel coordinates
//! are 16.16 steppers (nearest columns as the loops step them, rows and
//! `GL_LINEAR` taps within a 1/256 step of the loops' floats): motion
//! frames only, as the owner's decision of 2026-11-27 allows what the FPGA
//! composes.
//!
//! **The uploads come last**: a texture is written to the core's memory
//! only while the core draws no frame (the frame before may still be
//! drawn while this one is translated), so the translation looks the
//! textures up, gives each missing one a place holder and goes on; the
//! missing ones are uploaded once the rest of the frame is translated, in
//! the order they came, and their quads pointed at them ([`Deferred`]).
//! The main thread's translation then runs beside the core's drawing
//! instead of waiting for it at the frame's first missing texture.
//!
//! **A frame that changes nothing** (a pause of the motion: an animation
//! skipping a frame, a held direction between two steps) is neither
//! translated nor drawn: the core's last frame is shown if it is not yet
//! ([`Surface::raster_shown`], `half`'s `rung_frame`).
//!
//! **Free when unused**: one call to the surface per motion frame without
//! a rasterizer; the quads' vector is kept across frames (no allocation
//! per frame once it grew).

use super::{KEEP_ALPHA, Quad, Sampler, Surface, Texels, is_rect, left_color, lerp_col, with_quad};
use crate::core::math;
#[cfg(feature = "perf-stats")]
use crate::core::perf_stats::{self, Phase};
use crate::core::renderer::raster::{
    RasterAffine, RasterBlend, RasterFrame, RasterKey, RasterQuad, RasterRow, RasterTexels,
    RasterTexture,
};
use crate::core::renderer::{Blend, DisplayList, ListCmd, Primitive, Rect, Vertex};
use crate::core::renderer::{Pixels, TextureRef};
use std::cell::RefCell;

/// The quads of a command list the core takes.
pub(super) const MAX_QUADS: usize = 256;
/// The turned triangles' rows of a frame (their tables' room in the
/// core's memory, see the compositor's `raster`).
pub const MAX_ROWS: usize = 8192;
/// The texels a turned triangle's texture may have along each axis (the
/// core's texel cache's coordinates).
const AFFINE_MAX: i32 = 4095;

/// Why a frame stays the CPU's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    Lines,
    Turned,
    Gradient,
    Blend,
    Repeat,
    Range,
    NotResident,
    TooMany,
    VideoKey,
    Wide,
}

/// A texture level a frame samples that was not resident when its quads
/// were translated: uploaded once the frame is ([`upload_deferred`]),
/// then the quads `quads` (a range of the frame's), translated with a
/// place holder at address 0, are pointed at it.
struct Deferred {
    tex: TextureRef,
    /// The level: `None` the texture's own texels, `Some(i)` its `i`-th
    /// mip level.
    level: Option<usize>,
    key: RasterKey,
    quads: (usize, usize),
}

#[cfg(test)]
thread_local! {
    /// Tests: each missing texture uploaded where the translation meets it.
    static NO_DEFER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// The frame's [`Deferred`] uploads (kept across frames: no allocation
    /// once it grew; emptied after each frame, so that no texture is held).
    static DEFERRED: RefCell<Vec<Deferred>> = const { RefCell::new(Vec::new()) };
}

/// Whether the missing textures are uploaded after the frame's translation
/// (always; `perf-stats` builds: `MISTERSTATION_PERF_OFF=defer` uploads
/// each one where the translation meets it, the board's comparison).
fn defer_uploads() -> bool {
    let defer = true;
    #[cfg(test)]
    let defer = defer && !NO_DEFER.get();
    #[cfg(feature = "perf-stats")]
    let defer = defer && !perf_stats::off("defer");
    defer
}

/// Translates `list` (a frame of `width` x `height` pixels) into `quads`
/// for the rasterizer (`rows`: the turned triangles'), making the textures
/// resident through `surface`; `turned`: the surface's rasterizer takes
/// turned triangles.
#[cfg(test)]
pub(super) fn translate(
    list: &DisplayList,
    width: i32,
    height: i32,
    surface: &mut dyn Surface,
    out: (&mut Vec<RasterQuad>, &mut Vec<RasterRow>),
    turned: bool,
) -> Result<(), Refusal> {
    let whole = Rect::new(0, 0, width, height);
    translate_area(list, (width, height), whole, surface, out, turned)
}

/// [`translate`] of the part `area` of the frame alone: the commands
/// clipped to it, the ones outside it left out (no row computed, no
/// texture made resident), as the pixel loops draw a dirty rectangle.
pub(super) fn translate_area(
    list: &DisplayList,
    (width, height): (i32, i32),
    area: Rect,
    surface: &mut dyn Surface,
    (quads, rows): (&mut Vec<RasterQuad>, &mut Vec<RasterRow>),
    turned: bool,
) -> Result<(), Refusal> {
    let mut deferred = DEFERRED.take();
    deferred.clear();
    let defer = defer_uploads().then_some(&mut deferred);
    let out = translate_list(
        list,
        (width, height),
        area,
        surface,
        (quads, rows),
        turned,
        defer,
    )
    .and_then(|()| upload_deferred(&deferred, surface, quads));
    // (no texture held past the frame)
    deferred.clear();
    DEFERRED.set(deferred);
    out
}

/// [`translate_area`]'s list, the missing textures put in `deferred` when
/// it is given.
fn translate_list(
    list: &DisplayList,
    (width, height): (i32, i32),
    area: Rect,
    surface: &mut dyn Surface,
    (quads, rows): (&mut Vec<RasterQuad>, &mut Vec<RasterRow>),
    turned: bool,
    mut deferred: Option<&mut Vec<Deferred>>,
) -> Result<(), Refusal> {
    quads.clear();
    rows.clear();
    if list.video_key().is_some() {
        return Err(Refusal::VideoKey);
    }
    if width > 1024 || width % 2 != 0 {
        return Err(Refusal::Wide);
    }
    let screen = Rect::new(0, 0, width, height).intersect(&area);
    let keep = KEEP_ALPHA.get();
    for (cmd, v) in list.iter() {
        match cmd.kind {
            Primitive::Lines => return Err(Refusal::Lines),
            Primitive::TriangleStrip => {
                let mut i = 0;
                while i + 2 < v.len() {
                    // (a missing texture's quads: the ones this step adds)
                    let (q0, d0) = (quads.len(), deferred.as_ref().map_or(0, |d| d.len()));
                    if i + 3 < v.len() && is_rect(&v[i..i + 4]) {
                        quad(
                            cmd,
                            &v[i..i + 4],
                            (screen, keep),
                            (surface, deferred.as_deref_mut()),
                            quads,
                        )?;
                        i += 2;
                    } else if degenerate(&v[i], &v[i + 1], &v[i + 2]) {
                        // (a strip's link between two quads, glyphs': no
                        // pixel, as the loops' triangle draws none)
                        i += 1;
                    } else if turned {
                        triangle(
                            cmd,
                            [&v[i], &v[i + 1], &v[i + 2]],
                            (screen, keep),
                            (surface, deferred.as_deref_mut()),
                            quads,
                            rows,
                        )?;
                        i += 1;
                    } else {
                        turned_once(cmd, v);
                        return Err(Refusal::Turned);
                    }
                    if let Some([one]) = deferred.as_deref_mut().and_then(|d| d.get_mut(d0..)) {
                        one.quads = (q0, quads.len());
                    }
                }
            }
        }
        if quads.len() > MAX_QUADS {
            return Err(Refusal::TooMany);
        }
    }
    Ok(())
}

/// The textures of a frame's missing levels uploaded, in the order they
/// came, and their quads pointed at them (see [`Deferred`]).
fn upload_deferred(
    deferred: &[Deferred],
    surface: &mut dyn Surface,
    quads: &mut [RasterQuad],
) -> Result<(), Refusal> {
    for d in deferred {
        let pixels = d.tex.pixels.borrow();
        let mips = d.tex.mips.borrow();
        let texels = match (d.level, &*pixels) {
            (Some(i), _) => RasterTexels::Rgba(&mips.get(i).ok_or(Refusal::NotResident)?.pixels),
            (None, Pixels::Rgba(p)) => RasterTexels::Rgba(p),
            (None, Pixels::Alpha(p)) => RasterTexels::Alpha(p),
        };
        #[cfg(feature = "perf-stats")]
        let timer = perf_stats::phase_start();
        let texture = surface.raster_texture(d.key, texels);
        #[cfg(feature = "perf-stats")]
        perf_stats::phase_end(timer, Phase::Upload);
        let base = texture.ok_or(Refusal::NotResident)?.base;
        for q in quads.get_mut(d.quads.0..d.quads.1).unwrap_or_default() {
            if let Some(t) = &mut q.texture {
                t.base = t.base.wrapping_add(base);
            }
        }
    }
    Ok(())
}

/// A turned triangle `t` of `cmd` inside `screen` (P3): the rows the
/// software's affine stepping draws ([`super::triangle::raster_rows`]),
/// as one AFFINE quad; nothing for a triangle that draws nothing.
fn triangle(
    cmd: &ListCmd,
    t: [&Vertex; 3],
    (screen, keep): (Rect, bool),
    (surface, mut deferred): (&mut dyn Surface, Option<&mut Vec<Deferred>>),
    quads: &mut Vec<RasterQuad>,
    rows: &mut Vec<RasterRow>,
) -> Result<(), Refusal> {
    let blend = match (cmd.src, cmd.dst) {
        (Blend::SrcAlpha, Blend::OneMinusSrcAlpha) => RasterBlend::Over,
        (Blend::One, Blend::Zero) => RasterBlend::Copy,
        _ => return Err(Refusal::Blend),
    };
    let clip = cmd.clip.intersect(&screen);
    let first = rows.len();
    #[cfg(feature = "perf-stats")]
    let (timer, uploads) = (
        perf_stats::phase_start(),
        perf_stats::phase_ns(Phase::Upload),
    );
    let found = super::triangle::raster_rows(clip, cmd, t, rows, &mut |s| {
        if s.w > AFFINE_MAX || s.h > AFFINE_MAX {
            return Err(Refusal::Wide);
        }
        resident(cmd, s, surface, deferred.as_deref_mut())
    });
    #[cfg(feature = "perf-stats")]
    perf_stats::phase_end_without(timer, Phase::Rows, (Phase::Upload, uploads));
    match found {
        Err(Refusal::Turned) => {
            turned_once(cmd, &[*t[0], *t[1], *t[2]]);
            Err(Refusal::Turned)
        }
        Err(why) => Err(why),
        Ok(super::triangle::RasterTriangle::Nothing) => Ok(()),
        Ok(super::triangle::RasterTriangle::Affine {
            x0,
            x1,
            y0,
            y1,
            step,
            linear,
            texture,
        }) => {
            if rows.len() > MAX_ROWS {
                return Err(Refusal::TooMany);
            }
            #[allow(clippy::cast_possible_truncation)] // (at most MAX_ROWS)
            let range = (first as u32, rows.len() as u32);
            quads.push(RasterQuad {
                px0: x0,
                py0: y0,
                px1: x1,
                py1: y1,
                texture: Some(texture),
                linear,
                u0: 0,
                du: 0,
                v0: 0,
                dv: 0,
                color: t[0].col,
                blend,
                keep,
                affine: Some(RasterAffine {
                    rows: range,
                    su: step[0],
                    sv: step[1],
                }),
            });
            Ok(())
        }
    }
}

/// A triangle of no area (two corners at one place, or in a line).
fn degenerate(a: &Vertex, b: &Vertex, c: &Vertex) -> bool {
    let cross =
        (b.pos.x - a.pos.x) * (c.pos.y - a.pos.y) - (b.pos.y - a.pos.y) * (c.pos.x - a.pos.x);
    cross == 0.0
}

/// Logs the first command refused as turned (debug), for the themes'
/// diagnosis.
fn turned_once(cmd: &ListCmd, v: &[Vertex]) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        let pos: Vec<_> = v
            .iter()
            .map(|v| (v.pos.x, v.pos.y, v.tex.x, v.tex.y))
            .collect();
        log::debug!(
            "Software renderer: a command the rasterizer does not take ({} vertices, textured {}): {pos:?}",
            v.len(),
            cmd.texture.is_some()
        );
    }
}

/// The frame of `quads` (`rows`: the turned triangles').
pub(super) fn frame<'a>(
    quads: &'a [RasterQuad],
    rows: &'a [RasterRow],
    width: i32,
    height: i32,
) -> RasterFrame<'a> {
    RasterFrame {
        rows,
        width,
        height,
        area: Rect::new(0, 0, width, height),
        clear: if KEEP_ALPHA.get() { 0 } else { 0xFF00_0000 },
        quads,
    }
}

/// The 16.16 value of an `i64` stepper, if it fits.
fn fixed(v: i64) -> Result<i32, Refusal> {
    i32::try_from(v).map_err(|_| Refusal::Range)
}

/// One axis-aligned quad `q` of `cmd` inside `screen`.
fn quad(
    cmd: &ListCmd,
    q: &[Vertex],
    (screen, keep): (Rect, bool),
    (surface, deferred): (&mut dyn Surface, Option<&mut Vec<Deferred>>),
    quads: &mut Vec<RasterQuad>,
) -> Result<(), Refusal> {
    let blend = match (cmd.src, cmd.dst) {
        (Blend::SrcAlpha, Blend::OneMinusSrcAlpha) => RasterBlend::Over,
        (Blend::One, Blend::Zero) => RasterBlend::Copy,
        _ => return Err(Refusal::Blend),
    };
    let clip = cmd.clip.intersect(&screen);
    let mut out = Ok(());
    // (no level is built by a motion frame: `built_mips`)
    with_quad(clip, cmd, q, false, true, |quad, sampler| {
        out = (|| {
            if !quad.flat && sampler.is_none() {
                let g = gradient(quad, false, surface)?;
                quads.push(RasterQuad {
                    px0: quad.px0,
                    py0: quad.py0,
                    px1: quad.px1,
                    py1: quad.py1,
                    color: 0xFFFF_FFFF,
                    blend,
                    keep,
                    affine: None,
                    ..g
                });
                return Ok(());
            }
            let linear = sampler.is_some() && quad.linear;
            let (mut u0, du, mut v0, dv) = if sampler.is_none() {
                (0, 0, 0, 0)
            } else if linear {
                (
                    quad.u_linear(quad.px0)
                        .checked_mul(256)
                        .ok_or(Refusal::Range)?,
                    fixed(math::to_i64(quad.du_dx * quad.sw * 65536.0))?,
                    quad.v_linear(quad.py0)
                        .checked_mul(256)
                        .ok_or(Refusal::Range)?,
                    fixed(math::to_i64(quad.dv_dy * quad.sh * 65536.0))?,
                )
            } else {
                (
                    fixed(quad.u_start)?,
                    fixed(quad.u_step)?,
                    fixed(quad.v(quad.py0))?,
                    fixed(math::to_i64(quad.dv_dy * quad.fy))?,
                )
            };
            let mut vshift = 0;
            let texture = match sampler {
                None => None,
                Some(s) if s.repeat => {
                    let cols = Span::new(u0, du, quad.px1 - quad.px0, s.w, linear, ROW_MAX)?;
                    let rows = Span::new(v0, dv, quad.py1 - quad.py0, s.h, linear, ROWS_MAX)?;
                    u0 -= cols.shift;
                    v0 -= rows.shift;
                    vshift = rows.shift;
                    Some(repeated(cmd, s, cols.len, rows.len, surface)?)
                }
                Some(s) => {
                    if i64::from(s.h) > ROWS_MAX {
                        return Err(Refusal::Wide);
                    }
                    let mut t = resident(cmd, s, surface, deferred)?;
                    if i64::from(t.width) > ROW_MAX {
                        u0 = window(&mut t, u0, du, quad.px1 - quad.px0, linear)?;
                    }
                    Some(t)
                }
            };
            let one = RasterQuad {
                px0: quad.px0,
                py0: quad.py0,
                px1: quad.px1,
                py1: quad.py1,
                texture,
                linear,
                u0,
                du,
                v0,
                dv,
                color: q[0].col,
                blend,
                keep,
                affine: None,
            };
            if !quad.flat {
                return vertical_bands(quad, one, vshift, quads);
            }
            quads.push(one);
            Ok(())
        })();
    });
    out
}

/// A textured gradient (`one`'s texture and steppers, its texture's rows
/// shifted by `vshift`), vertical only, drawn as the loops draw it
/// (`gradient_spans`): a flat band per run of rows of one color, each from
/// its own first row.
fn vertical_bands(
    quad: &Quad,
    one: RasterQuad,
    vshift: i32,
    quads: &mut Vec<RasterQuad>,
) -> Result<(), Refusal> {
    let c = quad.colors;
    if !(c[0] == c[2] && c[1] == c[3]) {
        return Err(Refusal::Gradient);
    }
    let mut py = quad.py0;
    while py < quad.py1 {
        let color = left_color(quad, py);
        let mut end = py + 1;
        while end < quad.py1 && left_color(quad, end) == color {
            end += 1;
        }
        let row_v = if one.linear {
            quad.v_linear(py).checked_mul(256).ok_or(Refusal::Range)?
        } else {
            fixed(quad.v(py))?
        };
        quads.push(RasterQuad {
            py0: py,
            py1: end,
            v0: row_v - vshift,
            color: color[0] << 24 | color[1] << 16 | color[2] << 8 | color[3],
            ..one
        });
        if quads.len() > MAX_QUADS {
            return Err(Refusal::TooMany);
        }
        py = end;
    }
    Ok(())
}

/// The level `s` of the command's texture, resident in the core's memory;
/// with `deferred`, when it is not resident yet, a place holder at address
/// 0 and the level put in `deferred` (uploaded after the frame's
/// translation).
fn resident(
    cmd: &ListCmd,
    s: &Sampler<'_>,
    surface: &mut dyn Surface,
    deferred: Option<&mut Vec<Deferred>>,
) -> Result<RasterTexture, Refusal> {
    let tex = cmd.texture.as_ref().ok_or(Refusal::NotResident)?;
    let (Ok(width), Ok(height)) = (u32::try_from(s.w), u32::try_from(s.h)) else {
        return Err(Refusal::Range);
    };
    let level = level_of(tex, s);
    // (a file's decode: the texture's own texels, RGBA; 0 once they
    // changed)
    let source = if matches!(level, Ok(None)) && matches!(s.texels, Texels::Rgba(_)) {
        tex.decode()
    } else {
        0
    };
    let key = RasterKey {
        id: tex.id(),
        version: tex.version(),
        width,
        height,
        source,
    };
    if let Some(deferred) = deferred {
        if let Some(t) = surface.raster_lookup(key) {
            return Ok(t);
        }
        deferred.push(Deferred {
            tex: TextureRef::clone(tex),
            level: level?,
            key,
            quads: (0, 0),
        });
        return Ok(RasterTexture {
            base: 0,
            stride: width * 4,
            width,
            height,
        });
    }
    let texels = match s.texels {
        Texels::Rgba(p) => RasterTexels::Rgba(p),
        Texels::Alpha(p) => RasterTexels::Alpha(p),
    };
    #[cfg(feature = "perf-stats")]
    let timer = perf_stats::phase_start();
    let texture = surface
        .raster_texture(key, texels)
        .ok_or(Refusal::NotResident);
    #[cfg(feature = "perf-stats")]
    perf_stats::phase_end(timer, Phase::Upload);
    texture
}

/// The level of `tex` the sampler `s` reads: `None` its own texels,
/// `Some(i)` its `i`-th mip level.
fn level_of(tex: &TextureRef, s: &Sampler<'_>) -> Result<Option<usize>, Refusal> {
    let Texels::Rgba(p) = s.texels else {
        return Ok(None);
    };
    if matches!(&*tex.pixels.borrow(), Pixels::Rgba(b) if b.as_ptr() == p.as_ptr()) {
        return Ok(None);
    }
    tex.mips
        .borrow()
        .iter()
        .position(|m| m.pixels.as_ptr() == p.as_ptr())
        .map(Some)
        .ok_or(Refusal::NotResident)
}

/// An untextured gradient along one axis (`gradientType`): its colors, a
/// pixel row's or column's as the pixel loops compute them
/// (`left_color`, `gradient_spans`: `lerp_col` at the pixel's center),
/// as a texture of one column or one row sampled at a texel a pixel and
/// tinted white (`mul255(c, 255)` is `c`): the loops' own pixels.
#[allow(
    clippy::cast_precision_loss,
    reason = "screen pixels, far below 2^24, as the loops"
)]
fn gradient(quad: &Quad, textured: bool, surface: &mut dyn Surface) -> Result<RasterQuad, Refusal> {
    let c = quad.colors;
    let vertical = c[0] == c[2] && c[1] == c[3];
    let horizontal = c[0] == c[1] && c[2] == c[3];
    if textured || !(vertical || horizontal) {
        return Err(Refusal::Gradient);
    }
    let pack = |c: [u32; 4]| c[3] << 24 | c[0] << 16 | c[1] << 8 | c[2];
    let texels: Vec<u32> = if vertical {
        (quad.py0..quad.py1)
            .map(|py| {
                let t = (py as f32 + 0.5 - quad.y0) / (quad.y1 - quad.y0);
                pack(lerp_col(c[0], c[1], t))
            })
            .collect()
    } else {
        (quad.px0..quad.px1)
            .map(|px| {
                let t = (px as f32 + 0.5 - quad.x0) / (quad.x1 - quad.x0);
                pack(lerp_col(c[0], c[2], t))
            })
            .collect()
    };
    let n = u32::try_from(texels.len()).map_err(|_| Refusal::Range)?;
    let (width, height) = if vertical { (1, n) } else { (n, 1) };
    if i64::from(n) > if vertical { ROWS_MAX } else { ROW_MAX } {
        return Err(Refusal::Gradient);
    }
    // (named by its texels: FNV-1a, the top bit apart from the textures')
    let id = texels.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &t| {
        (h ^ u64::from(t)).wrapping_mul(0x0100_0000_01B3)
    }) | 1 << 63;
    let key = RasterKey {
        id,
        version: 0,
        width,
        height,
        source: 0,
    };
    let texture = match surface.raster_lookup(key) {
        Some(t) => t,
        None => surface
            .raster_texture(key, RasterTexels::Rgba(&texels))
            .ok_or(Refusal::NotResident)?,
    };
    Ok(RasterQuad {
        px0: 0,
        py0: 0,
        px1: 0,
        py1: 0,
        texture: Some(texture),
        linear: false,
        u0: 0x8000,
        du: if vertical { 0 } else { 0x1_0000 },
        v0: 0x8000,
        dv: if vertical { 0x1_0000 } else { 0 },
        color: 0xFFFF_FFFF,
        blend: RasterBlend::Over,
        keep: false,
        affine: None,
    })
}

/// A texture wider than a row of the core's row cache (a font atlas of
/// 2,048 texels): the columns the quad steps over, as a texture of their
/// own (its base and width; the stepper `u0` from its first column),
/// returned. The core clamps to them, which is clamping to the whole
/// texture: they hold every tap, the clamped ones included.
fn window(t: &mut RasterTexture, u0: i32, du: i32, n: i32, linear: bool) -> Result<i32, Refusal> {
    let last = i64::from(u0) + i64::from(n - 1) * i64::from(du);
    let lo = i64::from(u0).min(last) >> 16;
    let hi = (i64::from(u0).max(last) >> 16) + i64::from(linear);
    let max = i64::from(t.width) - 1;
    let (l, r) = (lo.clamp(0, max), hi.clamp(0, max));
    if r - l + 1 > ROW_MAX {
        return Err(Refusal::Wide);
    }
    t.base += u32::try_from(l * 4).map_err(|_| Refusal::Range)?;
    t.width = u32::try_from(r - l + 1).map_err(|_| Refusal::Range)?;
    i32::try_from(i64::from(u0) - (l << 16)).map_err(|_| Refusal::Range)
}

/// The texels a repeated texture's quad steps over along one axis: the
/// whole periods taken off its first coordinate (`shift`, 16.16) so that
/// it starts in the first period, and the texels from there to its last
/// one (and the next, for `GL_LINEAR`'s second tap).
struct Span {
    shift: i32,
    len: u32,
}

/// The most texels a row of the core's row cache takes.
const ROW_MAX: i64 = 2047;
/// The most rows of a texture.
const ROWS_MAX: i64 = 4095;

impl Span {
    fn new(t0: i32, dt: i32, n: i32, period: i32, linear: bool, max: i64) -> Result<Self, Refusal> {
        let p = i64::from(period) << 16;
        let last = i64::from(t0) + i64::from(n - 1) * i64::from(dt);
        let lo = i64::from(t0).min(last);
        let hi = i64::from(t0).max(last);
        let shift = lo.div_euclid(p) * p;
        let len = ((hi - shift) >> 16) + 1 + i64::from(linear);
        if len > max {
            return Err(Refusal::Repeat);
        }
        Ok(Self {
            shift: i32::try_from(shift).map_err(|_| Refusal::Range)?,
            len: u32::try_from(len).map_err(|_| Refusal::Range)?,
        })
    }
}

/// A repeated texture (level `s`) laid out `w` x `h` texels from its
/// first period, resident in the core's memory: the core clamps, so the
/// periods a quad steps over are written out (made once, then kept as
/// any texture is).
fn repeated(
    cmd: &ListCmd,
    s: &Sampler<'_>,
    w: u32,
    h: u32,
    surface: &mut dyn Surface,
) -> Result<RasterTexture, Refusal> {
    if i64::from(w) > ROW_MAX || i64::from(h) > ROWS_MAX {
        return Err(Refusal::Repeat);
    }
    let tex = cmd.texture.as_ref().ok_or(Refusal::NotResident)?;
    let key = RasterKey {
        id: tex.id(),
        version: tex.version(),
        width: w,
        height: h,
        // (the periods laid out: not the file's texels)
        source: 0,
    };
    if (w, h) != (s.w.unsigned_abs(), s.h.unsigned_abs())
        && let Some(t) = surface.raster_lookup(key)
    {
        return Ok(t);
    }
    let (pw, ph) = (s.w.unsigned_abs() as usize, s.h.unsigned_abs() as usize);
    let mut texels = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h as usize {
        let row = (y % ph) * pw;
        texels.extend((0..w as usize).map(|x| match s.texels {
            Texels::Rgba(p) => p[row + x % pw],
            Texels::Alpha(p) => u32::from(p[row + x % pw]) << 24 | 0x00FF_FFFF,
        }));
    }
    surface
        .raster_texture(key, RasterTexels::Rgba(&texels))
        .ok_or(Refusal::NotResident)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::core::math::Vec2;
    use crate::core::renderer::{DrawCmd, HalfPlace, Texture, TextureRef, TextureType};

    /// A surface with a rasterizer: textures resident at made-up bases,
    /// the frames it is asked to draw kept.
    #[derive(Default)]
    struct Raster {
        refuse_textures: bool,
        uploads: Vec<RasterKey>,
        frames: Rc<RefCell<Vec<Vec<RasterQuad>>>>,
        /// `raster_shown` calls.
        shown: Rc<RefCell<u32>>,
        /// The pages hold the frame before but for what changed: each
        /// frame draws its changes alone (`raster_area`).
        partial: bool,
        /// The `changed` of each `raster_area` call, and the area of each
        /// frame drawn.
        changes: Rc<RefCell<Vec<Option<Rect>>>>,
        areas: Rc<RefCell<Vec<Rect>>>,
    }

    impl Surface for Raster {
        fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
        fn half_frames(&self) -> bool {
            true
        }
        fn raster_frames(&mut self) -> bool {
            true
        }
        fn raster_lookup(&mut self, _: RasterKey) -> Option<RasterTexture> {
            None
        }
        fn raster_texture(&mut self, key: RasterKey, _: RasterTexels<'_>) -> Option<RasterTexture> {
            if self.refuse_textures {
                return None;
            }
            self.uploads.push(key);
            Some(RasterTexture {
                base: 0x3601_0000,
                stride: key.width * 4,
                width: key.width,
                height: key.height,
            })
        }
        fn raster_area(
            &mut self,
            changed: Option<Rect>,
            _: (i32, i32),
            _: HalfPlace,
        ) -> Option<Rect> {
            self.changes.borrow_mut().push(changed);
            changed.filter(|_| self.partial)
        }
        fn present_half_raster(&mut self, frame: &RasterFrame<'_>, _: HalfPlace) -> bool {
            self.frames.borrow_mut().push(frame.quads.to_vec());
            self.areas.borrow_mut().push(frame.area);
            true
        }
        fn raster_shown(&mut self) {
            *self.shown.borrow_mut() += 1;
        }
    }

    /// The pixels the core draws from `quads` and `rows` into `px` (`w`
    /// pixels a row), as its model does for what these tests use: solid
    /// and nearest texels (the textures' `texels`, by base), opaque
    /// colors, copied.
    #[allow(
        clippy::many_single_char_names,
        clippy::cast_sign_loss,
        reason = "the core's model's names, on test sizes"
    )]
    fn replay(
        quads: &[RasterQuad],
        rows: &[RasterRow],
        texels: &dyn Fn(u32) -> (Vec<u32>, u32),
        px: &mut [u32],
        w: i32,
    ) {
        for q in quads {
            let (tex, tw) = q.texture.map_or((Vec::new(), 1), |t| texels(t.base));
            let fetch = |u: i64, v: i64| {
                let (c, r) = (usize::try_from(u).unwrap(), usize::try_from(v).unwrap());
                tex[r * tw as usize + c]
            };
            if let Some(a) = q.affine {
                for (k, r) in rows[a.rows.0 as usize..a.rows.1 as usize]
                    .iter()
                    .enumerate()
                {
                    let y = q.py0 + i32::try_from(k).unwrap();
                    let (mut u, mut v) = (r.u, r.v);
                    for x in r.x0..r.x1 {
                        px[(y * w + x) as usize] = fetch(u >> 32, v >> 32);
                        u = u.wrapping_add(a.su);
                        v = v.wrapping_add(a.sv);
                    }
                }
                continue;
            }
            for y in q.py0..q.py1 {
                for x in q.px0..q.px1 {
                    let u = i64::from(q.u0) + i64::from(q.du) * i64::from(x - q.px0);
                    let v = i64::from(q.v0) + i64::from(q.dv) * i64::from(y - q.py0);
                    px[(y * w + x) as usize] = if q.texture.is_some() {
                        fetch(u >> 16, v >> 16)
                    } else {
                        0xFF00_0000 | q.color >> 8
                    };
                }
            }
        }
    }

    /// A part of the frame (`translate_area`): the commands clipped to it,
    /// those outside it left out (their textures not made resident, no
    /// row computed), and inside it the pixels of the whole frame.
    #[test]
    #[allow(
        clippy::cast_sign_loss,
        clippy::many_single_char_names,
        reason = "test sizes"
    )]
    fn a_part_of_the_frame_is_its_commands_clipped_to_it() {
        let _lock = crate::core::test_lock::lock();
        // textures of distinct texels, each at its own base
        let make = |w: u32, h: u32, seed: u32| {
            let data: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    let t = (i.wrapping_mul(2_654_435_761) ^ seed).to_le_bytes();
                    [t[0], t[1], t[2], 0xFF]
                })
                .collect();
            Texture::new(TextureType::Rgba, false, false, w, h, Some(&data))
        };
        let (a, b, c) = (make(16, 8, 1), make(12, 12, 2), make(20, 10, 3));
        let mut turned = cmd(14.0, 12.0, 20.0, 10.0, 0xFFFF_FFFF, Some(&c));
        let (sin, cos) = (-4f32).to_radians().sin_cos();
        for v in &mut turned.verts {
            let d = v.pos - Vec2::new(24.0, 17.0);
            v.pos = Vec2::new(24.0 + d.x * cos - d.y * sin, 17.0 + d.x * sin + d.y * cos);
        }
        let list = DisplayList::from_cmds(&[
            cmd(0.0, 0.0, 64.0, 48.0, 0x2040_60FF, None),
            cmd(4.0, 2.0, 16.0, 8.0, 0xFFFF_FFFF, Some(&a)),
            // outside the part
            cmd(48.0, 34.0, 12.0, 12.0, 0xFFFF_FFFF, Some(&b)),
            turned,
        ]);
        let bases = [(&a, 0x3601_0000), (&b, 0x3602_0000), (&c, 0x3603_0000)];
        let texels = |base: u32| {
            let t = bases.iter().find(|(_, at)| *at == base).unwrap().0;
            match &*t.pixels.borrow() {
                crate::core::renderer::Pixels::Rgba(p) => (p.clone(), t.width),
                crate::core::renderer::Pixels::Alpha(_) => unreachable!(),
            }
        };
        let mut s = Raster::default();
        let (mut quads, mut rows) = (Vec::new(), Vec::new());
        let mut frame = |area: Rect, s: &mut Raster| {
            assert_eq!(
                translate_area(&list, (64, 48), area, s, (&mut quads, &mut rows), true),
                Ok(())
            );
            // (the mock's bases, by the textures' sizes)
            for q in &mut quads {
                if let Some(t) = &mut q.texture {
                    t.base = match t.width {
                        16 => 0x3601_0000,
                        12 => 0x3602_0000,
                        _ => 0x3603_0000,
                    };
                }
            }
            let mut px = vec![0u32; 64 * 48];
            replay(&quads, &rows, &texels, &mut px, 64);
            (quads.clone(), px)
        };
        let (_, whole) = frame(Rect::new(0, 0, 64, 48), &mut s);
        // (each of the turned image's triangles asks for its texture)
        assert_eq!(s.uploads.len(), 4);
        s.uploads.clear();
        let area = Rect::new(8, 4, 30, 20);
        let (part, px) = frame(area, &mut s);
        // inside the part, nothing outside it
        assert!(
            part.iter()
                .all(|q| q.px0 >= 8 && q.px1 <= 38 && q.py0 >= 4 && q.py1 <= 24)
        );
        // the background, the first image and the turned one's two
        // triangles; the image outside it neither drawn nor made resident
        assert_eq!(part.len(), 4);
        assert_eq!(s.uploads.len(), 3);
        assert!(s.uploads.iter().all(|k| k.width != 12));
        for y in 4..24 {
            for x in 8..38 {
                let k = (y * 64 + x) as usize;
                assert_eq!(px[k], whole[k], "pixel {x}, {y}");
            }
        }
    }

    fn texture(w: u32, h: u32, repeat: bool) -> TextureRef {
        let data = vec![0x80u8; (w * h * 4) as usize];
        Texture::new(TextureType::Rgba, false, repeat, w, h, Some(&data))
    }

    fn cmd(left: f32, top: f32, w: f32, h: f32, col: u32, tex: Option<&TextureRef>) -> DrawCmd {
        let vert = |px: f32, py: f32, tu: f32, tv: f32| {
            Vertex::new(Vec2::new(px, py), Vec2::new(tu, tv), col)
        };
        DrawCmd {
            kind: Primitive::TriangleStrip,
            verts: vec![
                vert(left, top, 0.0, 0.0),
                vert(left, top + h, 0.0, 1.0),
                vert(left + w, top, 1.0, 0.0),
                vert(left + w, top + h, 1.0, 1.0),
            ],
            texture: tex.cloned(),
            tex_version: tex.map_or(0, |t| t.version()),
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip: Rect::new(0, 0, 64, 48),
            bounds: Rect::new(0, 0, 64, 48),
            smooth: false,
        }
    }

    fn one(c: DrawCmd, s: &mut Raster) -> Result<(), Refusal> {
        let (mut quads, mut rows) = (Vec::new(), Vec::new());
        translate(
            &DisplayList::from_cmds(&[c]),
            64,
            48,
            s,
            (&mut quads, &mut rows),
            false,
        )
    }

    #[test]
    fn quads_are_set_up_as_the_pixel_loops_set_them_up() {
        let _lock = crate::core::test_lock::lock();
        let tex = texture(16, 8, false);
        let list = DisplayList::from_cmds(&[
            cmd(0.0, 0.0, 64.0, 48.0, 0x2040_60FF, None),
            cmd(4.0, 2.0, 16.0, 8.0, 0xFFFF_FF80, Some(&tex)),
            // past the frame's right edge: clipped
            cmd(60.0, 40.0, 10.0, 10.0, 0x1122_33FF, None),
        ]);
        let mut s = Raster::default();
        let (mut quads, mut rows) = (Vec::new(), Vec::new());
        assert_eq!(
            translate(&list, 64, 48, &mut s, (&mut quads, &mut rows), false),
            Ok(())
        );
        assert_eq!(quads.len(), 3);
        assert_eq!(
            (quads[0].px0, quads[0].py0, quads[0].px1, quads[0].py1),
            (0, 0, 64, 48)
        );
        assert!(quads[0].texture.is_none() && quads[0].blend == RasterBlend::Over);
        assert_eq!(quads[0].color, 0x2040_60FF);
        // a texture at its size on whole pixels: nearest, a texel a pixel,
        // from the first pixel's center
        let q = quads[1];
        assert_eq!((q.px0, q.py0, q.px1, q.py1), (4, 2, 20, 10));
        assert!(!q.linear);
        assert_eq!(
            (q.u0, q.du, q.v0, q.dv),
            (0x8000, 0x1_0000, 0x8000, 0x1_0000)
        );
        assert_eq!(
            q.texture.map(|t| (t.width, t.height, t.stride)),
            Some((16, 8, 64))
        );
        assert_eq!((quads[2].px1, quads[2].py1), (64, 48));
        assert_eq!(s.uploads.len(), 1);
    }

    /// P3: with a core that draws turned triangles, a turned image is two
    /// AFFINE quads (one a triangle of its strip), each a row a pixel row
    /// of its box, in the frame's rows; without, the frame is the CPU's.
    #[test]
    fn a_turned_image_is_two_affine_triangles() {
        let _lock = crate::core::test_lock::lock();
        let tex = texture(16, 8, false);
        let mut turned = cmd(10.0, 10.0, 16.0, 8.0, 0xFFFF_FFFF, Some(&tex));
        let (sin, cos) = 30f32.to_radians().sin_cos();
        for v in &mut turned.verts {
            let d = v.pos - Vec2::new(18.0, 14.0);
            v.pos = Vec2::new(18.0 + d.x * cos - d.y * sin, 14.0 + d.x * sin + d.y * cos);
        }
        let list = DisplayList::from_cmds(&[turned]);
        let mut s = Raster::default();
        let (mut quads, mut rows) = (Vec::new(), Vec::new());
        assert_eq!(
            translate(&list, 64, 48, &mut s, (&mut quads, &mut rows), false),
            Err(Refusal::Turned)
        );
        assert_eq!(
            translate(&list, 64, 48, &mut s, (&mut quads, &mut rows), true),
            Ok(())
        );
        assert_eq!(quads.len(), 2);
        let mut covered = 0;
        for q in &quads {
            let a = q.affine.unwrap();
            assert_eq!(a.rows.1 - a.rows.0, (q.py1 - q.py0).unsigned_abs());
            assert!(q.texture.is_some());
            for r in &rows[a.rows.0 as usize..a.rows.1 as usize] {
                assert!(r.x0 >= q.px0 && r.x1 <= q.px1);
                covered += (r.x1 - r.x0).max(0);
            }
        }
        // the two triangles cover the image's 16 x 8 pixels, once
        assert!((120..=136).contains(&covered), "{covered}");
    }

    #[test]
    fn what_the_core_cannot_draw_stays_the_cpus() {
        let _lock = crate::core::test_lock::lock();
        let mut s = Raster::default();
        // a gradient along both axes
        let mut both = cmd(0.0, 0.0, 10.0, 10.0, 0xFFFF_FFFF, None);
        both.verts[1].col = 0x0000_00FF;
        both.verts[2].col = 0x00FF_00FF;
        assert_eq!(one(both, &mut s), Err(Refusal::Gradient));
        // a vertical one: a column of its rows' colors
        let mut vertical = cmd(0.0, 0.0, 10.0, 10.0, 0xFFFF_FFFF, None);
        vertical.verts[1].col = 0x0000_00FF;
        vertical.verts[3].col = 0x0000_00FF;
        assert_eq!(one(vertical, &mut s), Ok(()));
        assert_eq!(
            (
                s.uploads.last().unwrap().width,
                s.uploads.last().unwrap().height
            ),
            (1, 10)
        );
        let mut dst_color = cmd(0.0, 0.0, 10.0, 10.0, 0xFFFF_FFFF, None);
        dst_color.src = Blend::DstColor;
        assert_eq!(one(dst_color, &mut s), Err(Refusal::Blend));
        // a repeated texture over more texels than a row of the core
        let tile = texture(4, 4, true);
        let mut wide = cmd(0.0, 0.0, 10.0, 10.0, 0xFFFF_FFFF, Some(&tile));
        wide.verts[2].tex.x = 1000.0;
        wide.verts[3].tex.x = 1000.0;
        assert_eq!(one(wide, &mut s), Err(Refusal::Repeat));
        let mut lines = cmd(0.0, 0.0, 10.0, 10.0, 0xFFFF_FFFF, None);
        lines.kind = Primitive::Lines;
        assert_eq!(one(lines, &mut s), Err(Refusal::Lines));
        let tex = texture(16, 8, false);
        s.refuse_textures = true;
        assert_eq!(
            one(cmd(0.0, 0.0, 16.0, 8.0, 0xFFFF_FFFF, Some(&tex)), &mut s),
            Err(Refusal::NotResident)
        );
        let many: Vec<_> = (0..=MAX_QUADS)
            .map(|i| {
                cmd(
                    f32::from(u8::try_from(i % 60).unwrap()),
                    0.0,
                    2.0,
                    2.0,
                    0xFFFF_FFFF,
                    None,
                )
            })
            .collect();
        let (mut quads, mut rows) = (Vec::new(), Vec::new());
        assert_eq!(
            translate(
                &DisplayList::from_cmds(&many),
                64,
                48,
                &mut s,
                (&mut quads, &mut rows),
                false
            ),
            Err(Refusal::TooMany)
        );
    }

    #[test]
    fn a_repeated_texture_is_laid_out_over_the_periods_its_quad_steps_over() {
        let _lock = crate::core::test_lock::lock();
        let tile = texture(4, 4, true);
        let mut c = cmd(2.0, 0.0, 10.0, 8.0, 0xFFFF_FFFF, Some(&tile));
        // three periods across from the middle of the first, two down
        for i in [0, 1] {
            c.verts[i].tex.x = 0.5;
        }
        for i in [2, 3] {
            c.verts[i].tex.x = 3.0;
        }
        c.verts[1].tex.y = 2.0;
        c.verts[3].tex.y = 2.0;
        let mut s = Raster::default();
        let (mut quads, mut rows) = (Vec::new(), Vec::new());
        assert_eq!(
            translate(
                &DisplayList::from_cmds(&[c]),
                64,
                48,
                &mut s,
                (&mut quads, &mut rows),
                false
            ),
            Ok(())
        );
        let q = quads[0];
        let t = q.texture.unwrap();
        // the first period's coordinate, and every texel it steps to
        assert!(q.u0 >= 0 && q.u0 < 4 << 16 && q.v0 >= 0 && q.v0 < 4 << 16);
        let last_u = (q.u0 + 9 * q.du) >> 16;
        let last_v = (q.v0 + 7 * q.dv) >> 16;
        assert!(last_u < t.width.cast_signed() && last_v < t.height.cast_signed());
        assert_eq!(s.uploads[0].width, t.width);
    }

    #[test]
    fn a_strip_of_quads_linked_by_degenerate_triangles_is_taken() {
        let _lock = crate::core::test_lock::lock();
        let a = cmd(2.0, 2.0, 8.0, 9.0, 0xFFFF_FFFF, None);
        let b = cmd(20.0, 2.0, 8.0, 9.0, 0xFFFF_FFFF, None);
        let mut strip = a.clone();
        // as ES links its glyphs' quads: each quad's first and last
        // corners twice
        let (va, vb) = (&a.verts, &b.verts);
        strip.verts = vec![
            va[0], va[0], va[1], va[2], va[3], va[3], vb[0], vb[0], vb[1], vb[2], vb[3], vb[3],
        ];
        let mut s = Raster::default();
        let (mut quads, mut rows) = (Vec::new(), Vec::new());
        assert_eq!(
            translate(
                &DisplayList::from_cmds(&[strip]),
                64,
                48,
                &mut s,
                (&mut quads, &mut rows),
                false
            ),
            Ok(())
        );
        assert_eq!(quads.len(), 2);
        assert_eq!((quads[1].px0, quads[1].px1), (20, 28));
    }

    /// A surface that keeps what it was given: textures resident at bases
    /// one after the other, found again by their keys.
    #[derive(Default)]
    struct Keeping {
        resident: Vec<(RasterKey, RasterTexture)>,
        uploads: Vec<RasterKey>,
    }

    impl Surface for Keeping {
        fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
        fn half_frames(&self) -> bool {
            true
        }
        fn raster_frames(&mut self) -> bool {
            true
        }
        fn raster_lookup(&mut self, key: RasterKey) -> Option<RasterTexture> {
            self.resident.iter().find(|(k, _)| *k == key).map(|r| r.1)
        }
        fn raster_texture(
            &mut self,
            key: RasterKey,
            texels: RasterTexels<'_>,
        ) -> Option<RasterTexture> {
            if let Some(t) = self.raster_lookup(key) {
                return Some(t);
            }
            let n = (key.width * key.height) as usize;
            let len = match texels {
                RasterTexels::Rgba(p) => p.len(),
                RasterTexels::Alpha(p) => p.len(),
            };
            assert!(len >= n, "{key:?}: {len} texels");
            let base = self
                .resident
                .last()
                .map_or(0x3600_0000, |(_, t)| t.base + t.stride * t.height);
            let t = RasterTexture {
                base,
                stride: key.width * 4,
                width: key.width,
                height: key.height,
            };
            self.uploads.push(key);
            self.resident.push((key, t));
            Some(t)
        }
    }

    #[test]
    fn the_uploads_after_the_translation_give_the_same_frame() {
        let _lock = crate::core::test_lock::lock();
        let (plain, minified, turned_tex, atlas) = (
            texture(16, 8, false),
            Texture::new(
                TextureType::Rgba,
                true,
                false,
                64,
                64,
                Some(&[0x80u8; 64 * 64 * 4]),
            ),
            texture(32, 16, false),
            texture(2048, 4, false),
        );
        // its half-size level built, as a frame of the CPU's builds it
        drop(minified.mip_for(4.0));
        let mut turned = cmd(10.0, 10.0, 32.0, 16.0, 0xFFFF_FFFF, Some(&turned_tex));
        let (sin, cos) = 30f32.to_radians().sin_cos();
        for v in &mut turned.verts {
            let d = v.pos - Vec2::new(26.0, 18.0);
            v.pos = Vec2::new(26.0 + d.x * cos - d.y * sin, 18.0 + d.x * sin + d.y * cos);
        }
        let mut glyph = cmd(4.0, 30.0, 8.0, 4.0, 0xFFFF_FFFF, Some(&atlas));
        for i in [0, 1] {
            glyph.verts[i].tex.x = 1000.0 / 2048.0;
        }
        for i in [2, 3] {
            glyph.verts[i].tex.x = 1008.0 / 2048.0;
        }
        let list = DisplayList::from_cmds(&[
            cmd(0.0, 0.0, 16.0, 8.0, 0xFFFF_FFFF, Some(&plain)),
            turned,
            cmd(40.0, 20.0, 16.0, 16.0, 0xFFFF_FF80, Some(&minified)),
            glyph,
            // the first texture again, resident by then
            cmd(20.0, 40.0, 16.0, 8.0, 0xFFFF_FFFF, Some(&plain)),
        ]);
        let run = |defer: bool| {
            NO_DEFER.set(!defer);
            let mut s = Keeping::default();
            let (mut quads, mut rows) = (Vec::new(), Vec::new());
            let out = translate(&list, 64, 48, &mut s, (&mut quads, &mut rows), true);
            NO_DEFER.set(false);
            assert_eq!(out, Ok(()));
            (quads, rows, s.uploads)
        };
        let (deferred, met) = (run(true), run(false));
        assert_eq!(deferred, met);
        let (quads, _, uploads) = deferred;
        // every texture uploaded once, the minified one at its level
        assert_eq!(uploads.len(), 4);
        assert!(
            uploads
                .iter()
                .any(|k| k.id == minified.id() && k.width < 64 && k.width == k.height)
        );
        assert!(
            quads
                .iter()
                .all(|q| q.texture.is_some_and(|t| t.base >= 0x3600_0000))
        );
        // nothing held past the frame (the list's two commands and this)
        assert_eq!(Rc::strong_count(&plain), 3);
    }

    #[test]
    fn a_file_s_own_texels_are_named_by_the_file_its_levels_are_not() {
        let _lock = crate::core::test_lock::lock();
        let file = texture(16, 8, false);
        file.set_decode(42);
        let minified = Texture::new(
            TextureType::Rgba,
            true,
            false,
            64,
            64,
            Some(&[0x80u8; 64 * 64 * 4]),
        );
        minified.set_decode(43);
        drop(minified.mip_for(4.0));
        let mut s = Keeping::default();
        let (mut quads, mut rows) = (Vec::new(), Vec::new());
        let list = DisplayList::from_cmds(&[
            cmd(0.0, 0.0, 16.0, 8.0, 0xFFFF_FFFF, Some(&file)),
            cmd(40.0, 20.0, 16.0, 16.0, 0xFFFF_FF80, Some(&minified)),
        ]);
        assert_eq!(
            translate(&list, 64, 48, &mut s, (&mut quads, &mut rows), false),
            Ok(())
        );
        let source = |id| s.uploads.iter().find(|k| k.id == id).map(|k| k.source);
        assert_eq!(source(file.id()), Some(42));
        // (a level: other texels than the file's)
        assert_eq!(source(minified.id()), Some(0));
    }

    #[test]
    fn a_quad_of_a_wide_atlas_samples_its_columns() {
        let _lock = crate::core::test_lock::lock();
        let atlas = texture(2048, 4, false);
        // a glyph of 8 columns from column 1,000, at its size
        let mut c = cmd(4.0, 4.0, 8.0, 4.0, 0xFFFF_FFFF, Some(&atlas));
        for i in [0, 1] {
            c.verts[i].tex.x = 1000.0 / 2048.0;
        }
        for i in [2, 3] {
            c.verts[i].tex.x = 1008.0 / 2048.0;
        }
        let mut s = Raster::default();
        let (mut quads, mut rows) = (Vec::new(), Vec::new());
        assert_eq!(
            translate(
                &DisplayList::from_cmds(&[c]),
                64,
                48,
                &mut s,
                (&mut quads, &mut rows),
                false
            ),
            Ok(())
        );
        let q = quads[0];
        let t = q.texture.unwrap();
        assert_eq!(t.base, 0x3601_0000 + 1000 * 4);
        assert_eq!(t.width, 8);
        assert_eq!(q.u0, 0x8000);
    }

    #[test]
    fn a_motion_is_drawn_by_the_rasterizer() {
        let _lock = crate::core::test_lock::lock();
        let s = Raster::default();
        let frames = Rc::clone(&s.frames);
        let mut b = super::super::SoftwareBackend::new(64, 48, Box::new(s));
        let mut prev = DisplayList::new();
        for x in 0..6u8 {
            let list = DisplayList::from_cmds(&[
                cmd(0.0, 0.0, 64.0, 48.0, 0x2040_60FF, None),
                cmd(f32::from(x) * 8.0, 0.0, 64.0, 48.0, 0xC080_40FF, None),
            ]);
            crate::core::renderer::Backend::render_list(&mut b, &list, &prev, false);
            prev = list;
        }
        // the motion's frames by the rasterizer, at half the size
        let frames = frames.borrow();
        assert!(!frames.is_empty());
        assert!(
            frames
                .iter()
                .all(|f| !f.is_empty() && f.iter().all(|q| q.px1 <= 32 && q.py1 <= 24))
        );
    }

    /// A frame of the motion that changes nothing (a held direction between
    /// two steps) has the core draw nothing: its last frame is shown.
    #[test]
    fn a_pause_of_the_motion_draws_nothing() {
        let _lock = crate::core::test_lock::lock();
        let s = Raster::default();
        let frames = Rc::clone(&s.frames);
        let shown = Rc::clone(&s.shown);
        let mut b = super::super::SoftwareBackend::new(64, 48, Box::new(s));
        let mut prev = DisplayList::new();
        let slide = |x: f32| {
            DisplayList::from_cmds(&[
                cmd(0.0, 0.0, 64.0, 48.0, 0x2040_60FF, None),
                cmd(x, 0.0, 64.0, 48.0, 0xC080_40FF, None),
            ])
        };
        for x in 0..4u8 {
            let list = slide(f32::from(x) * 8.0);
            crate::core::renderer::Backend::render_list(&mut b, &list, &prev, false);
            prev = list;
        }
        let drawn = frames.borrow().len();
        assert_eq!(drawn, 3);
        for _ in 0..10 {
            crate::core::renderer::hold_motion();
            let list = slide(24.0);
            crate::core::renderer::Backend::render_list(&mut b, &list, &prev, false);
            prev = list;
            assert_eq!(
                crate::core::renderer::Backend::last_swap(&b),
                crate::core::renderer::Swap::Unchanged
            );
        }
        // nothing drawn, the last frame shown (if it is not yet)
        assert_eq!(frames.borrow().len(), drawn);
        assert_eq!(*shown.borrow(), 10);
        assert!(b.half_frames_shown().1);
        // the next step is drawn
        let list = slide(32.0);
        crate::core::renderer::Backend::render_list(&mut b, &list, &prev, false);
        assert_eq!(frames.borrow().len(), drawn + 1);
    }

    /// Once the motion's frames are the rasterizer's, a frame that changes
    /// a part of the screen has it draw the part its page misses (as the
    /// surface says, `raster_area`): the frame's changes since the last
    /// one, at half the size, widened to even columns. The first frame of
    /// the motion, and any frame after one the core did not draw, are
    /// whole.
    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss,
        reason = "test sizes"
    )]
    fn a_frame_that_changes_a_part_draws_that_part() {
        let _lock = crate::core::test_lock::lock();
        let s = Raster {
            partial: true,
            ..Raster::default()
        };
        let (frames, changes, areas) = (
            Rc::clone(&s.frames),
            Rc::clone(&s.changes),
            Rc::clone(&s.areas),
        );
        let mut b = super::super::SoftwareBackend::new(64, 48, Box::new(s));
        let mut prev = DisplayList::new();
        // a motion of the whole screen, then a box moving alone (a quarter
        // of the screen: the motion goes on)
        let scene = |x: f32, box_x: f32| {
            DisplayList::from_cmds(&[
                cmd(0.0, 0.0, 64.0, 48.0, 0x2040_60FF, None),
                cmd(x, 0.0, 64.0, 48.0, 0xC080_40FF, None),
                DrawCmd {
                    bounds: Rect::new(box_x.floor() as i32, 16, 33, 24),
                    ..cmd(box_x, 16.0, 32.0, 24.0, 0x10E0_20FF, None)
                },
            ])
        };
        for x in 0..3u8 {
            let list = scene(f32::from(x) * 8.0, 10.0);
            crate::core::renderer::Backend::render_list(&mut b, &list, &prev, false);
            prev = list;
        }
        let whole = frames.borrow().len();
        assert!(whole > 0);
        assert!(areas.borrow().iter().all(|a| *a == Rect::new(0, 0, 32, 24)));
        // (the first frame of the motion knows of no frame before)
        assert_eq!(changes.borrow()[0], None);
        for step in 1..4u8 {
            let list = scene(16.0, 10.0 + f32::from(step) * 3.0);
            crate::core::renderer::Backend::render_list(&mut b, &list, &prev, false);
            prev = list;
        }
        let areas = areas.borrow();
        assert_eq!(frames.borrow().len(), whole + 3);
        for (k, area) in areas[whole..].iter().enumerate() {
            // the box's bounds from 10 + 3k to 10 + 3(k + 1) + 33, rows 16
            // to 40: half of them, widened to even columns
            let k = k as i32;
            let x0 = ((10 + 3 * k) >> 1) & !1;
            let x1 = (((10 + 3 * (k + 1) + 33 + 1) >> 1) + 1) & !1;
            assert_eq!(*area, Rect::new(x0, 8, x1 - x0, 12), "frame {k}");
            assert!(frames.borrow()[whole + k as usize].iter().all(|q| {
                q.px0 >= area.x && q.px1 <= area.x + area.w && q.py0 >= 8 && q.py1 <= 20
            }));
        }
    }
}
