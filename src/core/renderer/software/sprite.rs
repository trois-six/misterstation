//! Elements shown by the hardware sprite layer of MiSTerStation's menu
//! core (ABI 1.6, stage C of the FPGA layered composition; MiSTerStation,
//! not in ES): their sources.
//!
//! An element is drawn once, at the largest scale it takes, over
//! transparent black, keeping each pixel's alpha (premultiplied, as the
//! frames over a page); its transparent margins are cut (one transparent
//! pixel kept around it, so that the core's bilinear sampling fades its
//! edges as the drawing did), and its pixels go to one of the core's
//! formats ([`quantize_over`]): 256 premultiplied colours, or ARGB4444. The
//! rows are packed with a stride rounded up to 8 bytes, as the core's row
//! cache and its bursts want them.
//!
//! An element over flat layers of the frame (a carousel's translucent
//! band) is drawn over them into its source instead, and the frame leaves
//! holes in them where the sprites lie ([`band`]).

mod band;
mod quantize;

pub use quantize::{Quantized, quantize_over};

use std::ops::Range;

use super::{SoftwareBackend, Surface, layer_cache};
use crate::app::mister::compositor::SpriteWindow;
use crate::app::mister::compositor::abi::{self, Sprite, SpriteFormat};
use crate::core::renderer::sprites::Candidate;
use crate::core::renderer::{Blend, DisplayList, ListCmd, Rect, SpriteFrame};

/// A sprite's source, as the core reads it ([`super::Surface::upload_sprite_source`]):
/// `height` rows of `width` pixels, each row `stride` bytes (a multiple of
/// 8) from the last.
pub struct SpriteSource {
    /// The source's number (each source made gets a new one).
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    /// [`SpriteFormat::PPal8`] (indices into `palette`) or
    /// [`SpriteFormat::Argb4444`].
    pub format: SpriteFormat,
    /// `height * stride` bytes.
    pub bytes: Vec<u8>,
    /// The palette of a palettized source: 256 premultiplied
    /// `0xAARRGGBB` entries.
    pub palette: Option<Box<[u32; 256]>>,
}

/// The part of a `w` x `h` picture (premultiplied `0xAARRGGBB`) that is
/// not transparent, with a transparent pixel around it where the picture
/// has one: its corner and size, `None` when every pixel is transparent.
#[must_use]
pub fn opaque_bounds(px: &[u32], w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let mut b: Option<(usize, usize, usize, usize)> = None;
    for y in 0..h {
        let row = &px[y * w..(y + 1) * w];
        let Some(x0) = row.iter().position(|&p| p >> 24 != 0) else {
            continue;
        };
        let x1 = row.iter().rposition(|&p| p >> 24 != 0).unwrap_or(x0) + 1;
        b = Some(match b {
            None => (x0, y, x1, y + 1),
            Some((a0, b0, a1, _)) => (a0.min(x0), b0, a1.max(x1), y + 1),
        });
    }
    let (x0, y0, x1, y1) = b?;
    let (x0, y0) = (x0.saturating_sub(1), y0.saturating_sub(1));
    let (x1, y1) = ((x1 + 1).min(w), (y1 + 1).min(h));
    Some((x0, y0, x1 - x0, y1 - y0))
}

/// Source `id` made of a `w` x `h` picture drawn over transparent black
/// (premultiplied `0xAARRGGBB`): its opaque part ([`opaque_bounds`]) in
/// the core's format, `bg` exact (the flat colour it was drawn over, 0
/// for none: [`quantize_over`]); with the corner of that part in the
/// picture. `None` when nothing in it is drawn.
#[must_use]
pub fn make_source(
    id: u64,
    px: &[u32],
    (w, h): (usize, usize),
    bg: u32,
) -> Option<(SpriteSource, (u32, u32))> {
    let (x0, y0, cw, ch) = opaque_bounds(px, w, h)?;
    let mut part = Vec::with_capacity(cw * ch);
    for y in y0..y0 + ch {
        part.extend_from_slice(&px[y * w + x0..y * w + x0 + cw]);
    }
    let q = quantize_over(&part, cw, ch, bg);
    let (format, bpp) = match &q {
        Quantized::Pal8 { .. } => (SpriteFormat::PPal8, 1),
        Quantized::Argb4444(_) => (SpriteFormat::Argb4444, 2),
    };
    let stride = (cw * bpp).next_multiple_of(8);
    let mut bytes = vec![0u8; stride * ch];
    let palette = match q {
        Quantized::Pal8 { indices, palette } => {
            for (row, src) in bytes.chunks_exact_mut(stride).zip(indices.chunks_exact(cw)) {
                row[..cw].copy_from_slice(src);
            }
            Some(palette)
        }
        Quantized::Argb4444(pixels) => {
            for (row, src) in bytes.chunks_exact_mut(stride).zip(pixels.chunks_exact(cw)) {
                row[..2 * cw].copy_from_slice(bytemuck::cast_slice(src));
            }
            None
        }
    };
    let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    Some((
        SpriteSource {
            id,
            width: n(cw),
            height: n(ch),
            stride: n(stride),
            format,
            bytes,
            palette,
        },
        (n(x0), n(y0)),
    ))
}

// ---------------------------------------------------------------------------
// Where a source is shown

/// The columns of a palettized piece and of an ARGB4444 one: rows of at
/// most 1,024 bytes with the next piece's first column (the bilinear
/// neighbour across the seam), 8-byte aligned.
const PIECE_PAL8: u32 = 1016;
const PIECE_4444: u32 = 504;

/// The output rectangle `x0..x1`, `y0..y1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OutRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl OutRect {
    fn overlaps(&self, o: &OutRect) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }
}

/// Where a source lies: the screen position of its top-left corner (of
/// its opaque part), the screen pixels a source pixel takes, the clip
/// rectangle, all in framebuffer pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub clip: Rect,
    pub opacity: u8,
}

/// The core's descriptors (`base` the byte offset in the source) of
/// `source` placed at `p` on the output of `win` (the UI's window: the
/// framebuffer's pixels scaled by its whole scale from its corner),
/// pieces of at most 1 KiB rows side by side, appended to `out`; the
/// output rectangle they cover, `None` when nothing of it shows. The
/// output pixels whose centre lies inside the source are drawn, each
/// sampled bilinearly at its centre (16.16 positions: the layer moves by
/// fractions of a pixel); with `hole` (output pixels, a source drawn over
/// flat layers, see [`band`]) the pixels of `hole` instead, those past the
/// source's edges taking its edge pixels (the layers' colour).
#[must_use]
#[allow(
    clippy::many_single_char_names,
    reason = "the positions' formulas: the output's x, y, the scale s, the window's k"
)]
pub fn place(
    source: (u32, u32, u32, SpriteFormat),
    p: &Placement,
    win: SpriteWindow,
    hole: Option<OutRect>,
    out: &mut Vec<Sprite>,
) -> Option<OutRect> {
    let (w, h, stride, format) = source;
    let k = f64::from(win.scale.max(1));
    let s = p.scale * k;
    if !(1.0 / 64.0..=64.0).contains(&s) || w == 0 || h == 0 {
        return None;
    }
    let (ox, oy) = (f64::from(win.x) + k * p.x, f64::from(win.y) + k * p.y);
    #[allow(clippy::cast_possible_truncation)] // (screen coordinates)
    let first = |o: f64| (o - 0.5).ceil() as i32;
    let edge = |o: i32, n: i32| -> i32 {
        let k = i32::try_from(win.scale.max(1)).unwrap_or(1);
        o + k * n
    };
    let (wx, wy) = (
        i32::try_from(win.x).unwrap_or(0),
        i32::try_from(win.y).unwrap_or(0),
    );
    let (out_w, out_h) = (
        i32::try_from(win.out_w).unwrap_or(0),
        i32::try_from(win.out_h).unwrap_or(0),
    );
    let x0 = first(ox).max(edge(wx, p.clip.x)).max(0);
    let x1 = first(ox + s * f64::from(w))
        .min(edge(wx, p.clip.x + p.clip.w))
        .min(out_w);
    let y0 = first(oy).max(edge(wy, p.clip.y)).max(0);
    let y1 = first(oy + s * f64::from(h))
        .min(edge(wy, p.clip.y + p.clip.h))
        .min(out_h);
    let (x0, y0, x1, y1) = match hole {
        Some(r) => (r.x0.max(0), r.y0.max(0), r.x1.min(out_w), r.y1.min(out_h)),
        None => (x0, y0, x1, y1),
    };
    if x0 >= x1 || y0 >= y1 || x1 - x0 > 4095 || y1 - y0 > 4095 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)] // (16.16 within the source)
    let fx = |v: f64| (v * 65536.0).round() as i32;
    let step = u32::try_from(fx(1.0 / s)).ok()?;
    let offs_y = fx((f64::from(y0) + 0.5 - oy) / s - 0.5);
    let piece = if format == SpriteFormat::Argb4444 {
        PIECE_4444
    } else {
        PIECE_PAL8
    };
    let n = |v: i32| u32::try_from(v).unwrap_or(0);
    let mut col = 0;
    while col < w {
        let last = col + piece >= w;
        let a = if col == 0 {
            x0
        } else {
            x0.max(first(ox + s * f64::from(col)))
        };
        let b = if last {
            x1
        } else {
            x1.min(first(ox + s * f64::from(col + piece)))
        };
        if a < b {
            out.push(Sprite {
                enable: true,
                swap_rb: false,
                bilinear: true,
                fmt: format,
                opacity: p.opacity,
                pal: 0,
                base: col * format.bytes(),
                stride,
                src_w: (piece + 1).min(w - col),
                src_h: h,
                dst_x: n(a),
                dst_y: n(y0),
                dst_w: n(b - a),
                dst_h: n(y1 - y0),
                step_x: step,
                step_y: step,
                offs_x: fx((f64::from(a) + 0.5 - ox) / s - 0.5 - f64::from(col)),
                offs_y,
            });
        }
        col += piece;
    }
    Some(OutRect { x0, y0, x1, y1 })
}

// ---------------------------------------------------------------------------
// The frames

/// Sources made in a frame at most (a source's drawing, its colours and
/// its upload: a few milliseconds for a logo).
const MAKE_PER_FRAME: u32 = 1;
/// Sources held at most (the least recently used goes first).
const MAX_HELD: usize = 32;
/// The largest source drawn, in pixels (a quarter of a 1080p screen: 2 MB
/// of RAM while it is made).
const MAX_SOURCE_PIXELS: i64 = 1920 * 1080 / 4;

/// A source the surface holds.
struct Held {
    key: u64,
    id: u64,
    /// The commands it was drawn from, its corner at the origin (what the
    /// frames' candidates are compared with), and the flat layers and
    /// opacity drawn with them ([`band`]).
    content: DisplayList,
    bake: Option<band::Bake>,
    /// Its opaque part's corner in the picture drawn, its size, stride
    /// and format.
    at: (u32, u32),
    size: (u32, u32, u32, SpriteFormat),
    used: u64,
}

/// The sprites' state across frames (see the module documentation).
#[derive(Default)]
pub(super) struct Sprites {
    held: Vec<Held>,
    clock: u64,
    /// Sources made so far (their numbers).
    made: u64,
    /// This frame's: the sprites, the output rectangles taken (and how
    /// many sprites each lays on a line), the frame's commands left out,
    /// the flat layers cut around the sprites (each with a sprite's place),
    /// a candidate's pieces and the layers under it (reused from a frame to
    /// the next).
    shown: Vec<(u64, Sprite)>,
    taken: Vec<(OutRect, usize)>,
    ranges: Vec<Range<usize>>,
    cuts: Vec<(usize, Rect)>,
    pieces: Vec<Sprite>,
    stack: Vec<(usize, u32)>,
    cutter: band::Cutter,
    /// Each candidate's bake this frame and the last one (a baked source
    /// is made once its bake held for two frames).
    bakes: Vec<(u64, Option<band::Bake>)>,
    prev_bakes: Vec<(u64, Option<band::Bake>)>,
    /// The frame on display as recorded, with the commands the sprites
    /// show and the layers whole (a capture draws it), when it showed
    /// sprites; else the list the next frame is cut into.
    whole: DisplayList,
    /// The frame on display shows sprites.
    pub(super) active: bool,
    /// The sources of the screen at rest were all made ([`SoftwareBackend::sprite_ahead`]):
    /// nothing more until the screen changes.
    ahead_done: bool,
    /// The candidates whose source could not be made at rest.
    ahead_failed: Vec<u64>,
    /// Frames shown with sprites in a row (logged when they stop), frames
    /// without a candidate (the sources go after [`layer_cache::IDLE_FRAMES`]).
    run: u32,
    idle: u32,
}

/// Whether commands `a` of `la` draw what commands `b` of `lb` draw.
fn same_range(la: &DisplayList, a: Range<usize>, lb: &DisplayList, b: Range<usize>) -> bool {
    a.len() == b.len()
        && la.cmds()[a]
            .iter()
            .zip(&lb.cmds()[b])
            .all(|(x, y)| la.same_cmd(x, lb, y))
}

/// Whether `cmd` draws nothing: no texture, every vertex transparent.
fn invisible(list: &DisplayList, cmd: &ListCmd) -> bool {
    cmd.texture.is_none()
        && (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
        && list.verts(cmd).iter().all(|v| v.col.to_le_bytes()[0] == 0)
}

/// Whether a command of `list` before `start` that stays in the frame
/// (not in `ranges`, the candidates already taken out) draws something
/// over `r`.
fn under(
    list: &DisplayList,
    ranges: &[Range<usize>],
    start: usize,
    r: OutRect,
    win: SpriteWindow,
) -> bool {
    let mut next = 0;
    (0..start).any(|k| {
        while ranges.get(next).is_some_and(|q| q.end <= k) {
            next += 1;
        }
        if ranges.get(next).is_some_and(|q| q.contains(&k)) {
            return false;
        }
        let cmd = &list.cmds()[k];
        !invisible(list, cmd) && on_output(cmd.bounds.intersect(&cmd.clip), win).overlaps(&r)
    })
}

/// The most sprites `taken` lay on a line of `r` (the count only grows
/// where a sprite starts: `r`'s first row, and the first rows of the
/// others inside it).
fn on_a_line(taken: &[(OutRect, usize)], r: OutRect) -> usize {
    let starts = std::iter::once(r.y0).chain(
        taken
            .iter()
            .map(|(t, _)| t.y0)
            .filter(|&y| y > r.y0 && y < r.y1),
    );
    starts
        .map(|y| {
            taken
                .iter()
                .filter(|(t, _)| t.y0 <= y && y < t.y1)
                .map(|&(_, n)| n)
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0)
}

/// What lies under a candidate ([`Sprites::under_of`]).
#[derive(Clone, Copy)]
enum Under {
    /// Nothing: its source drawn alone, the sprite at its opacity.
    Nothing,
    /// Flat layers covering its place (`hole`, framebuffer pixels): drawn
    /// into its source with its opacity ([`band`]).
    Layers(band::Bake, Rect),
    /// Something else somewhere in its place: its source drawn alone, shown
    /// if nothing lies under the sprite's own pixels.
    Other,
}

/// A candidate's frame commands in the list drawn (`dropped` of them left
/// its head), `None` when they are not in it.
fn frame_range(c: &Candidate, dropped: usize, len: usize) -> Option<(usize, usize)> {
    let start = c.start.checked_sub(dropped)?;
    let end = c.end.checked_sub(dropped)?;
    (start < end && end <= len).then_some((start, end))
}

/// The source a candidate needs this frame: drawn alone or over flat
/// layers, and whether its bake must have held since the last frame.
struct Need<'a> {
    bake: Option<band::Bake>,
    /// Its commands in the frame drawn (their colours: a baked source's).
    frame: (&'a DisplayList, Range<usize>),
    /// The bake held since the last frame, or it does not matter (a
    /// screen at rest).
    held: bool,
}

impl Sprites {
    /// What lies under candidate `c` (its commands `start..end` of
    /// `list`, the commands from `from` considered): see [`Under`]. Its
    /// place takes `screen` (the framebuffer's size; `near`: moved into its
    /// clip rectangle when out of it, see [`band::hole_of`]).
    fn under_of(
        &mut self,
        list: &DisplayList,
        c: &Candidate,
        (from, start, end): (usize, usize, usize),
        screen: (i32, i32),
        near: bool,
    ) -> Under {
        let hole = band::hole_of(&c.spec, c.clip, screen, near);
        if hole.is_empty() {
            return Under::Other;
        }
        if !band::stack_under(list, &self.ranges, (from, start), hole, &mut self.stack) {
            return Under::Other;
        }
        let own = list.cmds()[start..end]
            .iter()
            .all(|cmd| band::inside(band::drawn(cmd), hole));
        match band::bake_of(&self.stack, c.spec.opacity) {
            None => Under::Nothing,
            Some(bake) if own => Under::Layers(bake, hole),
            Some(_) => Under::Other,
        }
    }

    /// The held source of candidate `c` drawn as `bake` says, if any.
    fn held_for(
        &self,
        c: &Candidate,
        sources: &DisplayList,
        bake: Option<band::Bake>,
    ) -> Option<usize> {
        self.held.iter().position(|h| {
            h.key == c.spec.key
                && h.bake == bake
                && same_range(
                    &h.content,
                    0..h.content.cmds().len(),
                    sources,
                    c.source.clone(),
                )
        })
    }

    /// The source of candidate `c` this frame: the one held for its key
    /// when it was drawn from the same commands over the same layers (one
    /// of its key drawn from other commands is let go), else a new one once its commands
    /// (and its bake, `need.held`) held since the previous frame (`made`:
    /// the sources made this frame, at most [`MAKE_PER_FRAME`]); its index
    /// in `held`.
    fn source_of(
        &mut self,
        surface: &mut dyn Surface,
        c: &Candidate,
        f: &SpriteFrame<'_>,
        need: &Need<'_>,
        made: &mut u32,
    ) -> Option<usize> {
        let key = c.spec.key;
        if let Some(i) = self.held_for(c, f.sources, need.bake) {
            return Some(i);
        }
        // (one of its key over other layers or at another opacity stays: the
        // same entry may be drawn twice, a small carousel's)
        let other = |h: &Held| {
            h.key == key
                && !same_range(
                    &h.content,
                    0..h.content.cmds().len(),
                    f.sources,
                    c.source.clone(),
                )
        };
        if let Some(old) = self.held.iter().position(other) {
            let old = self.held.remove(old);
            surface.drop_sprite_source(old.id);
        }
        let stable = f
            .prev_source(key)
            .is_some_and(|r| same_range(f.prev_sources, r, f.sources, c.source.clone()))
            && (need.held || need.bake.is_none() || self.prev_bakes.contains(&(key, need.bake)));
        if !stable || *made >= MAKE_PER_FRAME {
            return None;
        }
        *made += 1;
        let h = make_held(surface, &mut self.made, c, f.sources, need)?;
        if self.held.len() >= MAX_HELD
            && let Some(oldest) = (0..self.held.len()).min_by_key(|&i| self.held[i].used)
        {
            let old = self.held.remove(oldest);
            surface.drop_sprite_source(old.id);
        }
        self.held.push(h);
        Some(self.held.len() - 1)
    }
}

/// `r` (framebuffer pixels) on the output of `win`.
fn on_output(r: Rect, win: SpriteWindow) -> OutRect {
    let k = i32::try_from(win.scale.max(1)).unwrap_or(1);
    let (wx, wy) = (
        i32::try_from(win.x).unwrap_or(0),
        i32::try_from(win.y).unwrap_or(0),
    );
    OutRect {
        x0: wx + k * r.x,
        y0: wy + k * r.y,
        x1: wx + k * (r.x + r.w),
        y1: wy + k * (r.y + r.h),
    }
}

/// Where a candidate shows this frame ([`SoftwareBackend::place_candidate`]):
/// its source, its output rectangle (its pieces in `Sprites::pieces`),
/// its place in the frame when drawn over flat layers.
struct Placed {
    held: usize,
    rect: OutRect,
    hole: Option<Rect>,
}

impl SoftwareBackend {
    /// [`crate::core::renderer::Backend::sprite_frame`]: the candidates
    /// the surface's sprite layer shows leave `list` (see the module
    /// documentation and `renderer::sprites`). Only over a page (the frame
    /// then keeps each pixel's alpha, and what lies under the candidates
    /// is in the page's layer), each candidate whose source is held, with
    /// nothing of the frame left under it but flat layers covering its
    /// place (drawn into its source, cut around it in the frame: [`band`]),
    /// no other sprite over it, at most 8 sprites a line, 4 palettes and 64
    /// sprites a frame; the others stay in the frame, which is then drawn
    /// exactly as before.
    pub(super) fn sprite_frame(
        &mut self,
        list: &mut DisplayList,
        frame: Option<&SpriteFrame<'_>>,
        allowed: bool,
    ) {
        let win = if allowed {
            self.surface.sprite_window()
        } else {
            None
        };
        crate::core::renderer::set_sprites_wanted(win.is_some());
        let (Some(win), Some(f)) = (win, frame) else {
            self.sprites.prev_bakes.clear();
            self.sprites_off(frame.is_some());
            return;
        };
        self.sprites.idle = 0;
        if !self.pages.active || !self.effects.is_empty() || list.video_key().is_some() {
            self.sprites.prev_bakes.clear();
            self.sprites_off(true);
            return;
        }
        let surface = &mut self.surface;
        self.sprites.held.retain(|h| {
            let kept = surface.sprite_source_held(h.id);
            if !kept {
                log::info!("Software renderer: sprite source {} no longer held", h.id);
            }
            kept
        });
        let s = &mut self.sprites;
        s.shown.clear();
        s.taken.clear();
        s.ranges.clear();
        s.cuts.clear();
        s.bakes.clear();
        let mut made = 0;
        let mut palettes = [0u64; 4];
        let mut npal = 0;
        for c in f.cands {
            let Some((start, end)) = frame_range(c, f.dropped, list.cmds().len()) else {
                continue;
            };
            let Some(p) = self.place_candidate(list, c, (start, end), f, win, &mut made) else {
                continue;
            };
            let s = &mut self.sprites;
            let h = &s.held[p.held];
            // no sprite over it
            if s.taken.iter().any(|(t, _)| t.overlaps(&p.rect)) {
                continue;
            }
            let line = on_a_line(&s.taken, p.rect);
            let pal = h.size.3.palettized();
            let new_pal = pal && !palettes[..npal].contains(&h.id);
            if line + s.pieces.len() > abi::SPR_LINE_MAX
                || (new_pal && npal == palettes.len())
                || s.shown.len() + s.pieces.len() > abi::SPR_MAX
            {
                continue;
            }
            if new_pal {
                palettes[npal] = h.id;
                npal += 1;
            }
            let id = h.id;
            s.shown.extend(s.pieces.iter().map(|&piece| (id, piece)));
            s.taken.push((p.rect, s.pieces.len()));
            s.ranges.push(start..end);
            if let Some(hole) = p.hole {
                s.cuts.extend(s.stack.iter().map(|&(k, _)| (k, hole)));
            }
        }
        let s = &mut self.sprites;
        std::mem::swap(&mut s.bakes, &mut s.prev_bakes);
        if s.shown.is_empty() {
            self.sprites_off(true);
            return;
        }
        // (by increasing `dst_x`: the sprites do not overlap, the core's
        // walker starts each where it lies)
        s.shown.sort_unstable_by_key(|(_, p)| p.dst_x);
        if !self.surface.show_sprites(&self.sprites.shown) {
            self.sprites_off(true);
            return;
        }
        let s = &mut self.sprites;
        s.cuts.sort_by_key(|&(k, _)| k);
        band::cut_frame(list, &s.ranges, &s.cuts, &mut s.cutter, &mut s.whole);
        // (the list recorded kept for a capture, its allocation reused by
        // the next frame's cut)
        std::mem::swap(list, &mut s.whole);
        if !s.active {
            log::info!(
                "Software renderer: {} elements shown as sprites under the frame",
                s.ranges.len()
            );
        }
        s.active = true;
        s.run += 1;
    }

    /// Candidate `c` (its commands `start..end` of `list`) placed this
    /// frame: what lies under it, its source (made if it must and can be),
    /// its pieces (`Sprites::pieces`) and output rectangle. `None` when it
    /// stays in the frame.
    fn place_candidate(
        &mut self,
        list: &DisplayList,
        c: &Candidate,
        (start, end): (usize, usize),
        f: &SpriteFrame<'_>,
        win: SpriteWindow,
        made: &mut u32,
    ) -> Option<Placed> {
        let screen = (self.width, self.height);
        let s = &mut self.sprites;
        let below = s.under_of(list, c, (0, start, end), screen, false);
        let bake = match below {
            Under::Layers(bake, _) => Some(bake),
            Under::Nothing | Under::Other => None,
        };
        s.bakes.push((c.spec.key, bake));
        let need = Need {
            bake,
            frame: (list, start..end),
            held: false,
        };
        let held = s.source_of(&mut *self.surface, c, f, &need, made)?;
        s.clock += 1;
        s.held[held].used = s.clock;
        let source = &s.held[held];
        let hole = match below {
            Under::Layers(_, hole) => Some(hole),
            Under::Nothing | Under::Other => None,
        };
        let placement = Placement {
            x: f64::from(c.spec.x) + f64::from(c.spec.scale) * f64::from(source.at.0),
            y: f64::from(c.spec.y) + f64::from(c.spec.scale) * f64::from(source.at.1),
            scale: f64::from(c.spec.scale),
            clip: c.clip,
            // (a source drawn over layers holds the opacity)
            opacity: if hole.is_some() { 255 } else { c.spec.opacity },
        };
        s.pieces.clear();
        let rect = place(
            source.size,
            &placement,
            win,
            hole.map(|r| on_output(r, win)),
            &mut s.pieces,
        )?;
        // nothing of the frame under it (what stays in the frame is drawn
        // over the sprites)
        if matches!(below, Under::Other) && under(list, &s.ranges, start, rect, win) {
            return None;
        }
        Some(Placed { held, rect, hole })
    }

    /// No sprite under this frame (`cands`: the frame had candidates).
    fn sprites_off(&mut self, cands: bool) {
        let s = &mut self.sprites;
        if s.active {
            log::info!(
                "Software renderer: {} frames with sprites, then the whole frame",
                std::mem::take(&mut s.run)
            );
            s.active = false;
            // (the frame recorded: its textures go)
            s.whole.clear();
        }
        if cands {
            s.idle = 0;
        } else if !s.held.is_empty() {
            s.idle += 1;
            if s.idle >= layer_cache::IDLE_FRAMES {
                // (their textures go; the surface lets their memory go)
                for h in std::mem::take(&mut s.held) {
                    self.surface.drop_sprite_source(h.id);
                }
                s.whole = DisplayList::new();
            }
        }
    }

    /// The frame on display with the commands the sprites showed and the
    /// layers they cut whole (a capture draws it): `None` when it showed
    /// none.
    pub(super) fn sprites_for_capture(&self) -> Option<DisplayList> {
        let s = &self.sprites;
        s.active.then(|| s.whole.copy())
    }

    /// [`crate::core::renderer::Backend::sprite_ahead`]: while the screen
    /// rests (a frame that `presented` nothing) and the view draws the page
    /// of its next move ahead, the sources of its candidates (the
    /// carousel's logos on the screen and those next to it) are made, one a
    /// frame once that page is drawn, as the motion's frames would make them
    /// ([`band`]'s layers taken from the commands after the page's group),
    /// so that the motion shows them from its first frame. Bounded: once
    /// each candidate has its source, nothing more until the screen
    /// changes; an input moves the screen and stops it.
    pub(super) fn sprite_ahead(
        &mut self,
        list: &DisplayList,
        frame: Option<&SpriteFrame<'_>>,
        presented: bool,
    ) {
        if presented {
            self.sprites.ahead_done = false;
            self.sprites.ahead_failed.clear();
            return;
        }
        let (Some(f), Some(from)) = (frame, self.pages.ahead_end) else {
            return;
        };
        if self.sprites.ahead_done || self.pages.drawing_ahead() {
            return;
        }
        let screen = (self.width, self.height);
        let mut waiting = false;
        for c in f.cands {
            let Some((start, end)) = frame_range(c, f.dropped, list.cmds().len()) else {
                continue;
            };
            let s = &mut self.sprites;
            if s.ahead_failed.contains(&c.spec.key) {
                continue;
            }
            s.ranges.clear();
            let bake = match s.under_of(list, c, (from.min(start), start, end), screen, true) {
                Under::Layers(bake, _) => Some(bake),
                Under::Nothing | Under::Other => None,
            };
            if s.held_for(c, f.sources, bake).is_some() {
                continue;
            }
            // (its commands not recorded twice yet: the next frame)
            if !f
                .prev_source(c.spec.key)
                .is_some_and(|r| same_range(f.prev_sources, r, f.sources, c.source.clone()))
            {
                waiting = true;
                continue;
            }
            let need = Need {
                bake,
                frame: (list, start..end),
                held: true,
            };
            let mut made = 0;
            if s.source_of(&mut *self.surface, c, f, &need, &mut made)
                .is_none()
            {
                // (too large, nothing drawn, or the surface refused it:
                // not again while the screen rests)
                s.ahead_failed.push(c.spec.key);
            }
            // (the next one in the next frame)
            super::page::want_frame();
            return;
        }
        if waiting {
            super::page::want_frame();
        }
        self.sprites.ahead_done = !waiting;
    }
}

/// Makes the source of candidate `c` (its commands in `sources`) and
/// gives it to `surface`: drawn over transparent black at its size (over
/// the flat layers of `need.bake`, at its opacity, see [`band`]), cut to
/// its opaque part, in the core's format. `None` when it is too large,
/// draws nothing, or the surface does not take it.
fn make_held(
    surface: &mut dyn Surface,
    made: &mut u64,
    c: &Candidate,
    sources: &DisplayList,
    need: &Need<'_>,
) -> Option<Held> {
    let (w, h) = (c.spec.width, c.spec.height);
    if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > MAX_SOURCE_PIXELS {
        return None;
    }
    let mut content = DisplayList::new();
    for (cmd, verts) in sources.iter().skip(c.source.start).take(c.source.len()) {
        content.push_cmd(cmd, verts);
    }
    let start = std::time::Instant::now();
    let (px, bg) = match &need.bake {
        Some(bake) => band::draw_baked(bake, &content, (need.frame.0, need.frame.1.clone()), w, h)?,
        None => (super::rasterize_keep(&content, w, h), 0),
    };
    let (wu, hu) = (w.unsigned_abs() as usize, h.unsigned_abs() as usize);
    *made += 1;
    let (source, at) = make_source(*made, &px, (wu, hu), bg)?;
    let size = (source.width, source.height, source.stride, source.format);
    let bytes = source.bytes.len();
    if !surface.upload_sprite_source(&source) {
        return None;
    }
    log::info!(
        "Software renderer: sprite source {} ({}x{} {:?}, {bytes} bytes{}) made in {} us",
        source.id,
        size.0,
        size.1,
        size.3,
        if need.bake.is_some() {
            ", over the layers under it"
        } else {
            ""
        },
        start.elapsed().as_micros()
    );
    Some(Held {
        key: c.spec.key,
        id: source.id,
        content,
        bake: need.bake,
        at,
        size,
        used: 0,
    })
}

#[cfg(test)]
mod tests;
