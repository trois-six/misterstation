//! Stacked flat layers drawn row by row (MiSTerStation, not in ES).
//!
//! Themes stack full-screen layers of one color: knulli's system view
//! draws an opaque fill, a vertical gradient over half the screen, a
//! translucent color over the whole screen and a fully transparent one,
//! each a read-modify-write pass over up to the whole frame. Each of those
//! commands is *flat over a row*: an untextured quad, or one sampling a
//! single texel ([`uniform_texel`]: `white.png` color masks), with one
//! color per row (a flat color, or a gradient whose top corners are alike
//! and bottom corners alike). What it does to a pixel of a row is then a
//! function of that pixel alone, the same along the row, and separable
//! per channel: [`blend`] of a constant source reads only the same channel
//! of the destination (its alpha reads as 1).
//!
//! A run of consecutive such commands ([`run`]) is drawn a row at a time,
//! every layer over the row before the next row ([`draw`]): the row stays
//! in the L1 cache between layers instead of each layer streaming the
//! whole area through the L2 cache. Over each span of the row covered by
//! the same layers:
//!
//! * **an opaque bottom**: when a layer's result does not depend on the
//!   pixel under it (an opaque color blended source-over), the span is a
//!   fill of that color with the layers above blended over it once (the
//!   same [`blend`] calls, on one pixel): written, not read;
//! * **a stack of translucent layers**: each layer's kernel over the span
//!   in turn (the source-over blends of [`simd::over_const`], what the
//!   layer's own pixel loop does), or, where that costs more than a
//!   lookup per channel (eight source-over layers, or other blend
//!   factors), a table per channel of the stacked blends of the 256
//!   channel values ([`Lut`]: the same [`blend`] calls in the same order),
//!   applied in one pass.
//!
//! Every pixel gets the value the layers drawn one after the other give
//! it, bit for bit (`flat_runs_draw_what_the_layers_draw` in
//! `software.rs`).

use super::{
    Blend, DisplayList, ListCmd, Primitive, Rect, Target, Texels, TextureType, Vertex, argb, blend,
    fill_pixels, is_rect, lerp_col, modulate, simd, uniform_texel, with_quad,
};

/// Layers drawn together at most; a longer run is drawn as several.
pub(super) const MAX_LAYERS: usize = 8;

/// Runs drawing fewer pixels (their layers' areas summed) are drawn layer
/// by layer: the rows' set-up would cost more than the cache saves.
const MIN_PIXELS: u64 = 8 * 1024;

#[cfg(test)]
thread_local! {
    /// The tests: runs drawn, spans filled, spans drawn with a table of
    /// two layers or more, spans drawn a layer at a time, runs of two
    /// layers or more given up as too small, on this thread.
    pub(super) static COUNTS: std::cell::Cell<[u64; 5]> = const { std::cell::Cell::new([0; 5]) };
    /// Tests: another [`MIN_PIXELS`] on this thread.
    pub(super) static TEST_MIN_PIXELS: std::cell::Cell<Option<u64>> =
        const { std::cell::Cell::new(None) };
}

/// [`MIN_PIXELS`] (or the tests' own).
fn min_pixels() -> u64 {
    #[cfg(test)]
    if let Some(n) = TEST_MIN_PIXELS.get() {
        return n;
    }
    MIN_PIXELS
}

/// Counts one more of `COUNTS`'s `i`-th (the tests).
#[inline(always)]
fn count(i: usize) {
    #[cfg(test)]
    COUNTS.with(|c| {
        let mut v = c.get();
        v[i] += 1;
        c.set(v);
    });
    let _ = i;
}

/// Tables kept from row to row (flat layers need one per span).
const LUTS: usize = 4;

/// Per-pixel costs (ARM instructions, measured under qemu-arm with
/// `bench_flat_and_appended`) deciding between drawing a span's layers in
/// turn and a table of their stack: a source-over blend with NEON (2.2),
/// a table lookup per channel (15): a table pays from seven source-over
/// layers, or two with other blend factors (each a table of its own).
const OVER_COST: u32 = 2;
const LUT_COST: u32 = 15;
/// The cost of a [`blend`] of a channel value while building a table.
const BUILD_COST: u32 = 12;

/// A command flat over each row of the area it is drawn in.
#[derive(Debug, Clone, Copy)]
pub(super) struct FlatLayer {
    /// The pixels it draws: `[x0, x1)` x `[y0, y1)`.
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
    /// Its colors (`[r, g, b, a]`): the top corners' and the bottom ones'.
    top: [u32; 4],
    bottom: [u32; 4],
    /// The top and bottom colors differ (a vertical gradient), with its
    /// top and bottom edges.
    gradient: bool,
    edge0: f32,
    edge1: f32,
    /// The texel every pixel samples (`[r, g, b, a]`), if textured.
    texel: Option<[u32; 4]>,
    src: Blend,
    dst: Blend,
}

impl FlatLayer {
    const NONE: Self = Self {
        x0: 0,
        x1: 0,
        y0: 0,
        y1: 0,
        top: [0; 4],
        bottom: [0; 4],
        gradient: false,
        edge0: 0.0,
        edge1: 0.0,
        texel: None,
        src: Blend::One,
        dst: Blend::Zero,
    };

    /// The source [`super::rect_general`] blends over each pixel of row
    /// `py`: the row's color (its left color, [`super::left_color`]: the
    /// right one is the same), modulated by the texel.
    #[inline]
    fn source(&self, py: i32) -> [u32; 4] {
        let c = if self.gradient {
            let ty = (py as f32 + 0.5 - self.edge0) / (self.edge1 - self.edge0);
            lerp_col(self.top, self.bottom, ty)
        } else {
            self.top
        };
        match self.texel {
            Some(t) => modulate(t, c),
            None => c,
        }
    }
}

/// A layer over a row: its source and blend factors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layer {
    s: [u32; 4],
    src: Blend,
    dst: Blend,
}

impl Layer {
    const NONE: Self = Self {
        s: [0; 4],
        src: Blend::One,
        dst: Blend::Zero,
    };

    fn over(&self) -> bool {
        (self.src, self.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
    }

    /// [`blend`] returns without writing (a transparent source-over
    /// source): the layer changes nothing.
    fn identity(&self) -> bool {
        self.over() && self.s[3] == 0
    }

    /// What [`blend`] writes does not depend on the destination: the
    /// destination's factor is 0 for every color channel (`mul255(d, 0)`
    /// is 0) and the source's factor does not read it.
    fn constant(&self) -> bool {
        if matches!(self.src, Blend::DstColor | Blend::OneMinusDstColor) {
            return false;
        }
        let s = self.s;
        (0..3).all(|c| match self.dst {
            Blend::Zero | Blend::OneMinusDstAlpha => true,
            Blend::SrcColor => s[c] == 0,
            Blend::OneMinusSrcColor => s[c] == 255,
            Blend::SrcAlpha => s[3] == 0,
            Blend::OneMinusSrcAlpha => s[3] == 255,
            Blend::One | Blend::DstColor | Blend::OneMinusDstColor | Blend::DstAlpha => false,
        })
    }

    fn apply(&self, d: &mut u32) {
        blend(d, self.s, self.src, self.dst);
    }
}

/// A table per channel of a stack of layers: what [`blend`]ing each of
/// them in turn makes of each channel value.
struct Lut {
    /// The stack (`len` 0: unused).
    key: [Layer; MAX_LAYERS],
    len: usize,
    table: [[u8; 256]; 3],
}

impl Lut {
    const NONE: Self = Self {
        key: [Layer::NONE; MAX_LAYERS],
        len: 0,
        table: [[0; 256]; 3],
    };

    fn holds(&self, stack: &[Layer]) -> bool {
        self.len == stack.len() && self.key[..self.len] == *stack
    }

    fn build(&mut self, stack: &[Layer]) {
        self.key[..stack.len()].copy_from_slice(stack);
        self.len = stack.len();
        for v in 0..256u32 {
            let mut d = 0xFF00_0000 | v << 16 | v << 8 | v;
            for l in stack {
                l.apply(&mut d);
            }
            self.table[0][v as usize] = (d >> 16) as u8;
            self.table[1][v as usize] = (d >> 8) as u8;
            self.table[2][v as usize] = d as u8;
        }
    }

    #[inline]
    fn apply(&self, span: &mut [u32]) {
        let [r, g, b] = &self.table;
        for d in span {
            let p = *d;
            *d = 0xFF00_0000
                | u32::from(r[((p >> 16) & 0xFF) as usize]) << 16
                | u32::from(g[((p >> 8) & 0xFF) as usize]) << 8
                | u32::from(b[(p & 0xFF) as usize]);
        }
    }
}

/// A thread's state for the runs: the layers of the run being drawn and
/// the tables of the last stacks (on the thread's [`super::Columns`], no
/// allocation).
pub(super) struct Scratch {
    layers: [FlatLayer; MAX_LAYERS],
    len: usize,
    luts: [Lut; LUTS],
    /// The table the next new stack replaces.
    next: usize,
}

impl Default for Scratch {
    fn default() -> Self {
        Self {
            layers: [FlatLayer::NONE; MAX_LAYERS],
            len: 0,
            luts: [const { Lut::NONE }; LUTS],
            next: 0,
        }
    }
}

/// Whether `cmd` may be flat over the rows (see the module documentation),
/// before setting up its quad: a single axis-aligned quad, its top
/// corners alike and its bottom ones, untextured or sampling a clamped
/// RGBA texture.
pub(super) fn candidate(cmd: &ListCmd, v: &[Vertex]) -> bool {
    cmd.kind == Primitive::TriangleStrip
        && v.len() == 4
        && is_rect(v)
        && v[0].col == v[2].col
        && v[1].col == v[3].col
        && cmd
            .texture
            .as_ref()
            .is_none_or(|t| t.kind() == TextureType::Rgba && !t.repeat())
}

/// The layer `cmd` (a [`candidate`]) draws inside `clip`: `Some(None)`
/// when it draws no pixel there, `None` when it is not flat over the rows
/// (it samples different texels).
fn classify(
    cmd: &ListCmd,
    v: &[Vertex],
    clip: Rect,
    built_mips: bool,
) -> Option<Option<FlatLayer>> {
    let mut out = Some(None);
    with_quad(clip, cmd, v, false, built_mips, |quad, sampler| {
        let texel = match sampler.map(|sm| (sm, &sm.texels)) {
            None => None,
            Some((sm, Texels::Rgba(p))) => match uniform_texel(sm, p, quad) {
                Some(t) => Some([(t >> 16) & 0xFF, (t >> 8) & 0xFF, t & 0xFF, t >> 24]),
                None => {
                    out = None;
                    return;
                }
            },
            Some((_, Texels::Alpha(_))) => {
                out = None;
                return;
            }
        };
        out = Some(Some(FlatLayer {
            x0: quad.px0,
            x1: quad.px1,
            y0: quad.py0,
            y1: quad.py1,
            top: quad.colors[0],
            bottom: quad.colors[1],
            gradient: !quad.flat,
            edge0: quad.y0,
            edge1: quad.y1,
            texel,
            src: cmd.src,
            dst: cmd.dst,
        }));
    });
    out
}

/// Whether `cmd`, drawn over `area`, draws there ([`super::repaint`]'s
/// test).
fn drawn(cmd: &ListCmd, area: Rect) -> bool {
    let clip = cmd.clip.intersect(&area);
    !clip.is_empty() && !cmd.bounds.intersect(&clip).is_empty()
}

/// The run of flat layers that command `i` of `list` (drawn over `area`)
/// starts, before command `end`: `Ok` with the number of commands it
/// spans, the layers being in `scratch` for [`draw`], when it has at least
/// two layers and enough pixels (the commands drawing nothing there are
/// part of it). Otherwise `Err` with the next command a run may start at:
/// none starts before it, their layers being those of this one or fewer
/// (`repaint` probes again from there, not at each command).
pub(super) fn run(
    list: &DisplayList,
    i: usize,
    end: usize,
    area: Rect,
    built_mips: bool,
    scratch: &mut Scratch,
) -> Result<usize, usize> {
    let cmds = &list.cmds()[..end];
    let min = min_pixels();
    // cheap tests first: the candidates from `i`, and the most pixels they
    // may draw (their bounds), before setting up any quad
    let (mut k, mut layers, mut bound) = (i, 0, 0);
    let mut capped = false;
    while k < end {
        let cmd = &cmds[k];
        let r = cmd.bounds.intersect(&cmd.clip.intersect(&area));
        if !r.is_empty() {
            if !candidate(cmd, list.verts(cmd)) {
                break;
            }
            if layers == MAX_LAYERS {
                capped = true;
                break;
            }
            layers += 1;
            bound += super::area(&r);
        }
        k += 1;
    }
    // a run cut by the number of layers: the next one may reach further
    let skip = |stop: usize| if capped { i + 1 } else { stop.max(i + 1) };
    if layers < 2 || bound < min {
        count_small(layers);
        return Err(skip(k));
    }
    scratch.len = 0;
    let mut pixels = 0;
    for (m, cmd) in cmds.iter().enumerate().take(k).skip(i) {
        if !drawn(cmd, area) {
            continue;
        }
        match classify(cmd, list.verts(cmd), cmd.clip.intersect(&area), built_mips) {
            // not flat: no run reaches past it, none starts there
            None if scratch.len >= 2 && pixels >= min => return Ok(m - i),
            None => {
                count_small(scratch.len);
                return Err((m + 1).max(i + 1));
            }
            Some(None) => {}
            Some(Some(layer)) => {
                pixels += ((layer.x1 - layer.x0) as u64) * ((layer.y1 - layer.y0) as u64);
                scratch.layers[scratch.len] = layer;
                scratch.len += 1;
            }
        }
    }
    if scratch.len >= 2 && pixels >= min {
        Ok(k - i)
    } else {
        count_small(scratch.len);
        Err(skip(k))
    }
}

/// Counts a run of `layers` given up as too small (the tests).
fn count_small(layers: usize) {
    if layers >= 2 {
        count(4);
    }
}

/// Draws the layers [`run`] found, a row at a time (see the module
/// documentation).
pub(super) fn draw<const K: bool>(t: &mut Target<'_>, scratch: &mut Scratch) {
    #[cfg(feature = "perf-stats")]
    super::note_path(crate::core::perf_stats::Timer::Solid);
    count(0);
    let Scratch {
        layers,
        len,
        luts,
        next,
    } = scratch;
    let layers = &layers[..*len];
    let top = layers.iter().map(|l| l.y0).min().unwrap_or(0);
    let bottom = layers.iter().map(|l| l.y1).max().unwrap_or(0);
    let constant_rows = !layers.iter().any(|l| l.gradient);
    // the row's layers, and the edges of their spans
    let mut row = [(Layer::NONE, 0, 0); MAX_LAYERS];
    let mut edges = [0i32; 2 * MAX_LAYERS];
    let mut stack = [Layer::NONE; MAX_LAYERS];
    for py in top..bottom {
        let mut n = 0;
        let mut m = 0;
        for l in layers.iter().filter(|l| (l.y0..l.y1).contains(&py)) {
            let layer = Layer {
                s: l.source(py),
                src: l.src,
                dst: l.dst,
            };
            if layer.identity() {
                continue;
            }
            row[n] = (layer, l.x0, l.x1);
            n += 1;
            edges[m] = l.x0;
            edges[m + 1] = l.x1;
            m += 2;
        }
        if n == 0 {
            continue;
        }
        let edges = &mut edges[..m];
        edges.sort_unstable();
        let pixels = t.row(py);
        for pair in edges.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a == b {
                continue;
            }
            let mut k = 0;
            for &(layer, x0, x1) in &row[..n] {
                if x0 <= a && b <= x1 {
                    stack[k] = layer;
                    k += 1;
                }
            }
            if k > 0 {
                span::<K>(
                    &mut pixels[a as usize..b as usize],
                    &stack[..k],
                    constant_rows,
                    luts,
                    next,
                );
            }
        }
    }
}

/// Draws the stack of layers over the pixels of a span (see the module
/// documentation). `constant_rows`: the stack stays the same on the next
/// rows (no gradient), so a table built for it is used again. `K`: the
/// frame keeps each pixel's alpha (see `background`): the layers in turn
/// (a table stores opaque pixels).
fn span<const K: bool>(
    pixels: &mut [u32],
    stack: &[Layer],
    constant_rows: bool,
    luts: &mut [Lut; LUTS],
    next: &mut usize,
) {
    // an opaque bottom: the layers above it over its color, once
    if let Some(j) = stack.iter().rposition(Layer::constant) {
        let mut d = 0xFF00_0000;
        for l in &stack[j..] {
            l.apply(&mut d);
        }
        count(1);
        fill_pixels(pixels, d);
        return;
    }
    // the layers in turn, or their stack's table: the cheaper, the table
    // built once for the rows that follow (or for this span alone when
    // the colors change from row to row)
    let in_turn: u32 = stack
        .iter()
        .map(|l| if l.over() { OVER_COST } else { LUT_COST })
        .sum();
    if stack.len() > 1 && in_turn > LUT_COST && !K {
        let cached = luts.iter().any(|t| t.holds(stack));
        let saved = u64::from(in_turn - LUT_COST) * pixels.len() as u64;
        let build = u64::from(BUILD_COST) * 256 * stack.len() as u64;
        if cached || constant_rows || saved > build {
            count(2);
            lut(stack, luts, next).apply(pixels);
            return;
        }
    }
    if stack.len() > 1 {
        count(3);
    }
    for l in stack {
        if l.over() {
            simd::over_const::<K>(pixels, argb(l.s), l.s[3]);
        } else {
            lut(std::slice::from_ref(l), luts, next).apply(pixels);
        }
    }
}

/// The layer `cmd` draws over `area` when it is flat over each of its rows
/// and covers all of it (a streamed band's last layer, applied while the
/// band is copied, see `stream`).
pub(super) fn whole_rows(
    cmd: &ListCmd,
    v: &[Vertex],
    area: Rect,
    built_mips: bool,
) -> Option<FlatLayer> {
    if !candidate(cmd, v) {
        return None;
    }
    let l = classify(cmd, v, cmd.clip.intersect(&area), built_mips)??;
    let covers =
        l.x0 <= area.x && l.x1 >= area.x + area.w && l.y0 <= area.y && l.y1 >= area.y + area.h;
    covers.then_some(l)
}

/// Draws `layer` over `row`, the pixels from column 0 of frame row `py`
/// that it covers: what [`draw`] does with that layer alone (a frame that
/// does not keep its alpha).
pub(super) fn apply_row(layer: &FlatLayer, row: &mut [u32], py: i32, scratch: &mut Scratch) {
    let l = Layer {
        s: layer.source(py),
        src: layer.src,
        dst: layer.dst,
    };
    if l.identity() {
        return;
    }
    let Scratch { luts, next, .. } = scratch;
    span::<false>(row, &[l], !layer.gradient, luts, next);
}

/// The table of `stack`: one of `luts`, built over the oldest one if no
/// table holds it.
fn lut<'a>(stack: &[Layer], luts: &'a mut [Lut; LUTS], next: &mut usize) -> &'a Lut {
    let i = match luts.iter().position(|t| t.holds(stack)) {
        Some(i) => i,
        None => {
            let i = *next;
            *next = (i + 1) % LUTS;
            luts[i].build(stack);
            i
        }
    };
    &luts[i]
}
