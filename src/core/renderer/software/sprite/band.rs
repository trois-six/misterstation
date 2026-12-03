//! What lies under a sprite (MiSTerStation, not in ES; ABI 1.6): the flat
//! layers of the frame under a carousel's logos (its band, ES's default
//! `FFFFFFD8`), drawn into the logos' sources, and the holes the frame
//! leaves in them.
//!
//! The core's sprite layer lies under the UI: a logo it showed over the
//! carousel's band would show *under* the band if the band stayed in the
//! frame. So when every command of the frame under a candidate's place is
//! a flat layer (an untextured axis-aligned quad of one colour blended
//! source-over) covering all of that place ([`stack_under`]), the
//! candidate's source is those layers, then the element at its opacity,
//! drawn over transparent black ([`draw_baked`]); the sprite is shown at
//! opacity 255 over the whole place, its whole framebuffer pixels
//! ([`hole_of`]), and the frame draws each of those layers around the
//! sprites' places only ([`cut_frame`]: one command for each piece of its
//! clip rectangle the places leave), transparent there. Premultiplied
//! "over" is associative: the core's page, the sprite, then the UI give
//! the layers over the page and the element over them, as ES draws them,
//! up to the core's filtering and rounding. Around the element the source
//! is the layers' colour, its palette's entry 0, exact (`quantize_over`),
//! and the core samples its edge pixels past its rows: the band shows the
//! same pixels in the place and around it.
//!
//! The element's opacity is drawn into such a source ([`Bake`]): a logo
//! whose opacity changes from a frame to the next (the two nearest the
//! carousel's centre while it scrolls) has no source that holds and stays
//! in the frame; the others (at `0x80`, at their smallest) are shown.

use std::ops::Range;

use crate::core::math::Vec2;
use crate::core::renderer::sprites::SpriteSpec;
use crate::core::renderer::{Blend, DisplayList, DrawCmd, ListCmd, Primitive, Rect, Vertex};

/// Flat layers under a candidate at most (the band, a fade over it...).
pub(super) const MAX_STACK: usize = 4;

/// What a source is drawn over and with: the flat layers under its element
/// in the frame (their `0xRRGGBBAA` colours, the first drawn first), and
/// the element's opacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Bake {
    colours: [u32; MAX_STACK],
    n: u8,
    opacity: u8,
}

impl Bake {
    /// The layers' colours.
    fn colours(&self) -> &[u32] {
        &self.colours[..usize::from(self.n)]
    }
}

/// The framebuffer pixels a candidate's sprite takes when what lies under
/// it is drawn into its source: its source's rectangle rounded out to
/// whole pixels, in its clip rectangle and the `width` x `height` screen.
/// `near`: an element outside its clip rectangle (a carousel's logo out
/// of the screen at rest, which a scroll brings in) is moved into it first,
/// along each axis (what a drawing ahead takes as its place: the layers it
/// will lie on).
#[allow(
    clippy::cast_possible_truncation,
    reason = "screen coordinates, saturating"
)]
pub(super) fn hole_of(
    spec: &SpriteSpec,
    clip: Rect,
    (width, height): (i32, i32),
    near: bool,
) -> Rect {
    let (x, y, s) = (f64::from(spec.x), f64::from(spec.y), f64::from(spec.scale));
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let x1 = (x + s * f64::from(spec.width)).ceil() as i32;
    let y1 = (y + s * f64::from(spec.height)).ceil() as i32;
    let mut r = Rect::new(x0, y0, x1 - x0, y1 - y0);
    let area = clip.intersect(&Rect::new(0, 0, width, height));
    if near && r.intersect(&area).is_empty() && !area.is_empty() {
        r.x = r.x.clamp(area.x, (area.x + area.w - r.w).max(area.x));
        r.y = r.y.clamp(area.y, (area.y + area.h - r.h).max(area.y));
    }
    r.intersect(&area)
}

/// The pixels an untextured axis-aligned quad of one colour blended
/// source-over (a flat layer: a carousel's band) draws (those whose
/// centres lie in it, in its clip rectangle, as the pixel loops take
/// them), with its colour; `None` for any other command.
fn flat_layer(list: &DisplayList, cmd: &ListCmd) -> Option<(Rect, u32)> {
    let v = list.verts(cmd);
    let flat = cmd.kind == Primitive::TriangleStrip
        && v.len() == 4
        && cmd.texture.is_none()
        && (cmd.src, cmd.dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha)
        && super::super::is_rect(v)
        && v.iter().all(|p| p.col == v[0].col);
    if !flat {
        return None;
    }
    let c = cmd.clip;
    let (x0, x1) = super::super::span(v[0].pos.x, v[2].pos.x, c.x, c.x + c.w);
    let (y0, y1) = super::super::span(v[0].pos.y, v[1].pos.y, c.y, c.y + c.h);
    Some((
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0)),
        v[0].col,
    ))
}

/// The pixels `cmd` may draw: its bounds (a pixel of margin around its
/// vertices, see `renderer::draw_triangle_strips`) without that margin
/// where they do not end at its clip rectangle's edge.
pub(super) fn drawn(cmd: &ListCmd) -> Rect {
    let (b, c) = (cmd.bounds.intersect(&cmd.clip), cmd.clip);
    if b.is_empty() {
        return b;
    }
    let x0 = if b.x > c.x { b.x + 1 } else { b.x };
    let y0 = if b.y > c.y { b.y + 1 } else { b.y };
    let x1 = if b.x + b.w < c.x + c.w {
        b.x + b.w - 1
    } else {
        b.x + b.w
    };
    let y1 = if b.y + b.h < c.y + c.h {
        b.y + b.h - 1
    } else {
        b.y + b.h
    };
    Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}

/// Whether `a` lies in `b` (an empty `a` does).
pub(super) fn inside(a: Rect, b: Rect) -> bool {
    a.is_empty() || a.intersect(&b) == a
}

/// The flat layers under `hole` (framebuffer pixels) in `list`: the
/// commands from `from` to `start` that draw something there, outside the
/// sorted `ranges` (the candidates already taken out), into `out` (their
/// indices and colours). False when one is not a flat layer covering all
/// of `hole`, or there are more than [`MAX_STACK`].
pub(super) fn stack_under(
    list: &DisplayList,
    ranges: &[Range<usize>],
    (from, start): (usize, usize),
    hole: Rect,
    out: &mut Vec<(usize, u32)>,
) -> bool {
    out.clear();
    let mut next = 0;
    for k in from..start {
        while ranges.get(next).is_some_and(|q| q.end <= k) {
            next += 1;
        }
        if ranges.get(next).is_some_and(|q| q.contains(&k)) {
            continue;
        }
        let cmd = &list.cmds()[k];
        // (its bounds: what it may draw, its margin too)
        if super::invisible(list, cmd)
            || cmd.bounds.intersect(&cmd.clip).intersect(&hole).is_empty()
        {
            continue;
        }
        match flat_layer(list, cmd) {
            Some((covered, col)) if inside(hole, covered) && out.len() < MAX_STACK => {
                out.push((k, col));
            }
            _ => return false,
        }
    }
    true
}

/// The bake of a candidate at `opacity` over the flat layers `stack`
/// ([`stack_under`]): `None` without any (nothing under it: its source is
/// drawn alone, the sprite takes the opacity).
pub(super) fn bake_of(stack: &[(usize, u32)], opacity: u8) -> Option<Bake> {
    if stack.is_empty() || stack.len() > MAX_STACK {
        return None;
    }
    let mut colours = [0; MAX_STACK];
    for (c, &(_, col)) in colours.iter_mut().zip(stack) {
        *c = col;
    }
    Some(Bake {
        colours,
        n: u8::try_from(stack.len()).unwrap_or(0),
        opacity,
    })
}

/// An untextured `w` x `h` quad of `col` (`0xRRGGBBAA`) at the origin,
/// blended source-over: a flat layer under a source.
#[allow(clippy::cast_precision_loss, reason = "a source's size")]
fn layer(w: i32, h: i32, col: u32) -> DrawCmd {
    let (fw, fh) = (w as f32, h as f32);
    let v = |x: f32, y: f32| Vertex::new(Vec2::new(x, y), Vec2::new(0.0, 0.0), col);
    let all = Rect::new(0, 0, w, h);
    DrawCmd {
        kind: Primitive::TriangleStrip,
        verts: vec![v(0.0, 0.0), v(0.0, fh), v(fw, 0.0), v(fw, fh)],
        texture: None,
        tex_version: 0,
        src: Blend::SrcAlpha,
        dst: Blend::OneMinusSrcAlpha,
        clip: all,
        bounds: all,
        smooth: false,
    }
}

/// A source drawn over the flat layers of `bake`, `w` x `h`: the layers,
/// then the element's source commands `content` with the colours of its
/// commands in the frame (`frame`'s `range`: the same element at its
/// opacity, as ES draws it), over transparent black keeping each pixel's
/// alpha; with the layers' colour alone (premultiplied `0xAARRGGBB`).
/// `None` when the frame's commands are not the source's (another count
/// of commands or vertices).
pub(super) fn draw_baked(
    bake: &Bake,
    content: &DisplayList,
    (frame, range): (&DisplayList, Range<usize>),
    w: i32,
    h: i32,
) -> Option<(Vec<u32>, u32)> {
    let theirs = frame.cmds().get(range)?;
    if theirs.len() != content.cmds().len() {
        return None;
    }
    let mut list = DisplayList::new();
    for &col in bake.colours() {
        list.push(&layer(w, h, col));
    }
    let bg = super::super::rasterize_keep(&list, 1, 1).first().copied()?;
    let mut verts = Vec::new();
    for ((cmd, v), theirs) in content.iter().zip(theirs) {
        let tv = frame.verts(theirs);
        if tv.len() != v.len() {
            return None;
        }
        verts.clear();
        verts.extend(v.iter().zip(tv).map(|(a, b)| Vertex { col: b.col, ..*a }));
        list.push_cmd(cmd, &verts);
    }
    Some((super::super::rasterize_keep(&list, w, h), bg))
}

/// The pieces of `r` outside `holes` (disjoint rectangles), into `out`:
/// rows of pieces between the holes' top and bottom edges, each row's
/// pieces between the holes that cross it. `ys`: a scratch list.
pub(super) fn pieces(r: Rect, holes: &[Rect], ys: &mut Vec<i32>, out: &mut Vec<Rect>) {
    out.clear();
    ys.clear();
    ys.extend([r.y, r.y + r.h]);
    for h in holes {
        let h = h.intersect(&r);
        if !h.is_empty() {
            ys.extend([h.y, h.y + h.h]);
        }
    }
    ys.sort_unstable();
    ys.dedup();
    for pair in ys.windows(2) {
        let (ya, yb) = (pair[0], pair[1]);
        let mut x = r.x;
        loop {
            // the next hole crossing this row, left to right
            let next = holes
                .iter()
                .map(|h| h.intersect(&r))
                .filter(|h| !h.is_empty() && h.y <= ya && h.y + h.h >= yb && h.x + h.w > x)
                .min_by_key(|h| h.x);
            let Some(h) = next else {
                break;
            };
            if h.x > x {
                out.push(Rect::new(x, ya, h.x - x, yb - ya));
            }
            x = h.x + h.w;
        }
        if x < r.x + r.w {
            out.push(Rect::new(x, ya, r.x + r.w - x, yb - ya));
        }
    }
}

/// The scratch lists of [`cut_frame`] (kept from a frame to the next).
#[derive(Default)]
pub(super) struct Cutter {
    ys: Vec<i32>,
    holes: Vec<Rect>,
    pieces: Vec<Rect>,
}

/// `list` without the commands of `ranges` (sorted, disjoint: the
/// candidates the sprite layer shows) into `out`, each command of `cuts`
/// (sorted by command: a flat layer under sprites, and a sprite's place)
/// drawn as one command for each piece of its clip rectangle outside those
/// places ([`pieces`]): the same pixels where it stays, none in the
/// places.
pub(super) fn cut_frame(
    list: &DisplayList,
    ranges: &[Range<usize>],
    cuts: &[(usize, Rect)],
    scratch: &mut Cutter,
    out: &mut DisplayList,
) {
    out.clear();
    let (mut r, mut c) = (0, 0);
    for (i, (cmd, verts)) in list.iter().enumerate() {
        while ranges.get(r).is_some_and(|q| q.end <= i) {
            r += 1;
        }
        if ranges.get(r).is_some_and(|q| q.contains(&i)) {
            continue;
        }
        while cuts.get(c).is_some_and(|&(k, _)| k < i) {
            c += 1;
        }
        if cuts.get(c).is_none_or(|&(k, _)| k != i) {
            out.push_cmd(cmd, verts);
            continue;
        }
        scratch.holes.clear();
        while let Some(&(_, hole)) = cuts.get(c).filter(|&&(k, _)| k == i) {
            scratch.holes.push(hole);
            c += 1;
        }
        pieces(
            cmd.clip,
            &scratch.holes,
            &mut scratch.ys,
            &mut scratch.pieces,
        );
        for p in &scratch.pieces {
            let bounds = cmd.bounds.intersect(p);
            if bounds.is_empty() {
                continue;
            }
            let mut piece = cmd.clone();
            piece.clip = cmd.clip.intersect(p);
            piece.bounds = bounds;
            out.push_cmd(&piece, verts);
        }
    }
    out.frame_border = list.frame_border;
}

#[cfg(test)]
mod tests;
