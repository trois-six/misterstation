//! The bottom image of a frame shown by the FPGA under the frame
//! (MiSTerStation, not in ES; prototype P of
//! `docs/research/mister-fpga-background-layer.md`, the owner's decisions
//! of 2026-11-27).
//!
//! A theme whose full-screen background moves (Hypermax-Plus-PixN's
//! wallpaper scales 1.0 to 1.2 and back forever) makes every frame repaint
//! the screen: the wallpaper, then everything over it. A still background
//! under a carousel that slides (carbon-batocera's tinted `bg.png` at 1.10)
//! is repainted by every frame of the motion too, under what moves over
//! it. MiSTerStation's menu core can compose a picture under the UI at
//! scanout, scaled and placed by its table: the image goes there, and the
//! frame is drawn without it.
//!
//! * **The frame, drawn without its bottom image.** The frame's pixels are
//!   affine in the bottom image's value `W` under ES's source-over
//!   blending: `P(W) = B + W * k`, `B` the frame drawn without it (over
//!   transparent black), `k` what every layer over it lets through. The
//!   core draws the UI premultiplied over the layer, `UI + layer * (255 -
//!   a) / 255`: the UI must hold `B` and `a = 255 * (1 - k)`. Drawn over
//!   transparent black (`0x00000000`), each pixel's alpha byte becomes the
//!   "over" of the coverages, `a + d * (255 - a) / 255`, which is `255 *
//!   (1 - k)`: [`super::mix_k`] and [`super::blend_k`] compute it with
//!   `K` (255 over an opaque pixel), and the frame's NEON kernels and flat
//!   tables, which store opaque pixels, take their Rust twins. The pixel
//!   loops take `K` as a const generic, chosen per command from
//!   `Target::keep`: the other frames run the code they always ran. One
//!   pass, no second rasterization.
//! * **Which image** ([`candidate`]), frame by frame from the display
//!   list: its first command (after the commands an opaque one hides): a
//!   single axis-aligned quad, not mirrored, of an opaque RGBA texture not
//!   tiled, of one color (its tint, `GL_MODULATE`, is baked into the
//!   layer's picture; its alpha becomes the layer's opacity), blended
//!   source-over, at least half the screen; every other command of the
//!   frame blended source-over (a blend reading the destination, ES's
//!   menu selector, would read a partial sum), no video key (the video
//!   layer is the prototype's), no screen effect. The same quad drawn
//!   again further on, clipped to a part of the screen beside the first
//!   one's where nothing was drawn before it (Batocera's `static` extras
//!   while the carousel slides: each system's copy clipped to its part of
//!   the screen), goes with it, blanked in the frame
//!   ([`DisplayList::blank`]): one picture, the union of their clips.
//! * **While it moves.** From its second frame in a row moving (scale,
//!   position, opacity) on the same picture, until [`CALM`] frames in a
//!   row without a move.
//! * **Or still, under the frames of a motion** (the half-size frames'
//!   motion, `half`: frames repainting most of the screen, drawn at a
//!   rung of the quality ladder): from the motion's first frame after it
//!   started, until a frame before the motion could end (its own calm
//!   rule, [`super::half::Motion::steady`]), so that the frame ending the
//!   motion, at the full size, draws the image as before. That switch
//!   repaints everything, which the motion counts as a large frame: the
//!   image is not taken again before the next motion. A still image
//!   outside a motion stays in the frame (ES's pixels, today's
//!   bandwidth).
//! * The surface says whether it can show it ([`Surface::show_background`]:
//!   the menu core with two UI pages, no video, its picture uploaded);
//!   the first frames draw it as before while the picture is prepared.
//! * **Never under a menu**: the window allows it for the view alone
//!   ([`crate::core::renderer::allow_background_layer`]).
//! * **Switches repaint everything** (the frame's alpha changes
//!   everywhere): the layer cache is emptied, the half-size frames and
//!   the full-size one start over.
//! * **Captures** (a menu's frozen background, a screenshot) draw the
//!   bottom image back into a full-size frame first.
//!
//! **Free when unused**: one call to the surface per frame (false without
//! the menu core); then a few comparisons on the first command, and one
//! pass over the commands' blend factors when it qualifies.

use super::{
    Backend as _, BackgroundQuad, Blend, DisplayList, DrawCmd, Primitive, Rect, SoftwareBackend,
    Surface, TextureType, Vertex, is_rect, layer_cache::LayerCache,
};
use crate::core::renderer::TextureRef;

/// Frames in a row moving the bottom image before the layer shows it: a
/// one-frame change (a new view's first frame) does not.
const RUN: u32 = 2;
/// Frames in a row without a move that end it (one frame of the next
/// motion in between does not), as the half-size frames' calm.
const CALM: u32 = 3;
/// The most commands drawing the bottom image again elsewhere that the
/// layer takes with it ([`candidate`]): two systems' parts while
/// Batocera's carousel slides need one.
const MAX_TWINS: usize = 3;

/// Where a bottom image is drawn, compared bit for bit from one frame to
/// the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pose {
    texture: u64,
    version: u32,
    rect: [u32; 4],
    tex: [u32; 4],
    /// The vertex color, `0xRRGGBBAA`.
    col: u32,
}

impl Pose {
    /// The picture the layer shows: the texels at a version, tinted.
    fn picture(&self) -> (u64, u32, u32) {
        (self.texture, self.version, self.col >> 8)
    }
}

/// The bottom image of a frame that the layer can show ([`candidate`]).
struct Candidate<'a> {
    quad: BackgroundQuad<'a>,
    pose: Pose,
    /// Where it is drawn: the first command's clip and its twins', one
    /// rectangle, and its bounds there.
    clip: Rect,
    bounds: Rect,
    /// The later commands drawing it again elsewhere: the first `n`.
    twins: [usize; MAX_TWINS],
    n: usize,
}

/// The bottom command taken out of the frame on display, drawn back by a
/// capture.
struct Bottom {
    texture: TextureRef,
    tex_version: u32,
    verts: [Vertex; 4],
    clip: Rect,
    bounds: Rect,
    smooth: bool,
}

/// The layer's state across frames (see the module documentation).
#[derive(Default)]
pub(super) struct Background {
    /// The last frame's bottom image.
    last: Option<Pose>,
    /// Frames in a row it moved, and did not (while shown).
    moving: u32,
    still: u32,
    /// The next frame is drawn without its bottom image.
    pub(super) active: bool,
    /// The layer shows it because it moves (else: still, under the frames
    /// of a motion).
    pub(super) moves: bool,
    /// The still image left the layer before the motion's end: not taken
    /// again before the next motion.
    spent: bool,
    /// The frame buffers hold a frame drawn without it.
    drawn: bool,
    /// The bottom image of the frame on display, while shown.
    bottom: Option<Bottom>,
    /// A capture draws the frame with its bottom image.
    capturing: bool,
}

impl Background {
    fn reset(&mut self) {
        self.last = None;
        self.moving = 0;
        self.still = 0;
        self.active = false;
        self.moves = false;
        self.bottom = None;
    }
}

/// `a` and `b` side by side, sharing a whole edge: their union.
fn beside(a: Rect, b: Rect) -> Option<Rect> {
    let rows = a.y == b.y && a.h == b.h && (a.x + a.w == b.x || b.x + b.w == a.x);
    let columns = a.x == b.x && a.w == b.w && (a.y + a.h == b.y || b.y + b.h == a.y);
    (rows || columns).then(|| a.union(&b))
}

/// The bottom image of `list` that the layer can show (see the module
/// documentation), on a `width` x `height` screen.
fn candidate(list: &DisplayList, width: i32, height: i32) -> Option<Candidate<'_>> {
    let cmd = list.cmds().first()?;
    let v = list.verts(cmd);
    let over = |src, dst| (src, dst) == (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
    if cmd.kind != Primitive::TriangleStrip
        || v.len() != 4
        || !is_rect(v)
        || list.video_key().is_some()
        || !over(cmd.src, cmd.dst)
    {
        return None;
    }
    let texture = cmd.texture.as_ref()?;
    // one color: its tint is baked into the picture, its alpha is the
    // layer's opacity
    let col = v[0].col;
    if texture.kind() != TextureType::Rgba || !texture.is_opaque() || v.iter().any(|x| x.col != col)
    {
        return None;
    }
    // not mirrored, not tiled; an image's texels are stored bottom row
    // first (ES flips them at load: its top vertex samples `v` = 1), the
    // picture the layer shows top row first
    let (x0, y0, x1, y1) = (v[0].pos.x, v[0].pos.y, v[2].pos.x, v[1].pos.y);
    let (u0, u1) = (v[0].tex.x, v[2].tex.x);
    let flipped = v[0].tex.y > v[1].tex.y;
    let (v0, v1) = if flipped {
        (1.0 - v[0].tex.y, 1.0 - v[1].tex.y)
    } else {
        (v[0].tex.y, v[1].tex.y)
    };
    let inside = |a: f32, b: f32| a >= 0.0 && b <= 1.0;
    if !(x1 > x0 && y1 > y0 && u1 > u0 && v1 > v0 && inside(u0, u1) && inside(v0, v1)) {
        return None;
    }
    // every command source-over; the same quad drawn again further on,
    // clipped to a part of the screen beside what it covers so far, where
    // no command between them draws, goes to the layer with it: the
    // picture shows there what the frame showed (the same texels at the
    // same places, under the same commands)
    let (mut clip, mut bounds) = (cmd.clip, cmd.bounds);
    let (mut twins, mut n) = ([0; MAX_TWINS], 0);
    // (where the commands between them draw, in one box)
    let mut drawn = Rect::default();
    for (i, c) in list.cmds().iter().enumerate().skip(1) {
        if !over(c.src, c.dst) {
            return None;
        }
        let twin = n < MAX_TWINS
            && !c.clip.is_empty()
            && c.kind == cmd.kind
            && c.smooth == cmd.smooth
            && c.tex_version == cmd.tex_version
            && c.texture
                .as_ref()
                .is_some_and(|t| std::rc::Rc::ptr_eq(t, texture))
            && list.verts(c) == v
            && drawn.intersect(&c.clip).is_empty();
        match twin.then(|| beside(clip, c.clip)).flatten() {
            Some(both) => {
                clip = both;
                bounds = bounds.union(&c.bounds);
                twins[n] = i;
                n += 1;
            }
            None => drawn = drawn.union(&c.bounds),
        }
    }
    // a background: at least half the screen
    let shown = bounds.intersect(&Rect::new(0, 0, width, height));
    if i64::from(shown.w) * i64::from(shown.h) * 2 < i64::from(width) * i64::from(height) {
        return None;
    }
    // inside a frame around the screen (a light gun's border): the layer
    // stays inside it (the display shows the border's color around a
    // half-size frame)
    let layer_clip = list.frame_border().map_or(clip, |b| {
        clip.intersect(&Rect::new(
            b.left,
            b.top,
            width - b.left - b.right,
            height - b.top - b.bottom,
        ))
    });
    let rect = [x0, y0, x1, y1];
    let tex = [u0, v0, u1, v1];
    Some(Candidate {
        quad: BackgroundQuad {
            texture,
            flipped,
            rect,
            tex,
            clip: layer_clip,
            alpha: (col & 0xFF) as u8,
            tint: col >> 8,
        },
        pose: Pose {
            texture: texture.id(),
            version: texture.version(),
            rect: rect.map(f32::to_bits),
            tex: tex.map(f32::to_bits),
            col,
        },
        clip,
        bounds,
        twins,
        n,
    })
}

/// A surface that shows nothing: a capture's repaint.
struct NoSurface;

impl Surface for NoSurface {
    fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
}

impl SoftwareBackend {
    /// [`crate::core::renderer::Backend::background_head`]: 1 when the
    /// layer shows the first command of `list` in this frame (see the
    /// module documentation; its twins blanked in `list`), else 0.
    pub(super) fn background(&mut self, list: &mut DisplayList, allowed: bool) -> usize {
        let capable = allowed && self.effects.is_empty() && self.surface.background_layer();
        let Some(c) = capable
            .then(|| candidate(list, self.width, self.height))
            .flatten()
        else {
            if self.bg.last.is_some() || self.bg.active {
                self.bg.reset();
            }
            return 0;
        };
        let pose = c.pose;
        let same = self.bg.last.is_some_and(|l| l.picture() == pose.picture());
        let (motion, steady) = self.motion.steady();
        let bg = &mut self.bg;
        if !same {
            // another picture (its texels or its tint changed): drawn in the
            // frame until it moves again, or the next frame of a motion
            bg.moving = 0;
            bg.still = 0;
            bg.active = false;
            bg.moves = false;
        } else if bg.last != Some(pose) {
            bg.moving += 1;
            bg.still = 0;
        } else {
            bg.still += 1;
            if !bg.moves {
                bg.moving = 0;
            }
        }
        bg.last = Some(pose);
        let moves = if bg.moves {
            bg.still < CALM
        } else {
            bg.moving >= RUN
        };
        // still, under the frames of a motion that goes on (they repaint
        // most of the screen, the image with them); once per motion: it
        // leaves the layer a frame before the motion can end, and that
        // switch's repaint counts as a large frame of the motion
        if !motion {
            bg.spent = false;
        } else if bg.active && !bg.moves && !steady {
            bg.spent = true;
        }
        let still = steady && !bg.spent;
        let on = (moves || still) && self.surface.show_background(&c.quad);
        if on != self.bg.active {
            log::debug!(
                "Software renderer: the bottom image {} the FPGA's layer{}",
                if on { "moves to" } else { "leaves" },
                if on && !moves {
                    " (still, under the frames of a motion)"
                } else {
                    ""
                }
            );
        }
        self.bg.active = on;
        self.bg.moves = on && moves;
        self.bg.bottom = on.then(|| {
            let cmd = &list.cmds()[0];
            let v = list.verts(cmd);
            Bottom {
                texture: c.quad.texture.clone(),
                tex_version: cmd.tex_version,
                verts: [v[0], v[1], v[2], v[3]],
                clip: c.clip,
                bounds: c.bounds,
                smooth: cmd.smooth,
            }
        });
        let (twins, n) = (c.twins, c.n);
        if on {
            for &i in &twins[..n] {
                list.blank(i);
            }
        }
        usize::from(on)
    }

    /// At the start of a frame: whether it is drawn without its bottom
    /// image, or over the page of its camera group (`page`)
    /// ([`super::KEEP_ALPHA`] set for it), and true when that changed
    /// since the last frame drawn (the caller repaints everything, the
    /// layer cache is emptied).
    pub(super) fn background_frame(&mut self) -> bool {
        let keep = (self.bg.active || self.over_page()) && !self.bg.capturing;
        super::KEEP_ALPHA.set(keep);
        if keep == self.bg.drawn {
            return false;
        }
        self.bg.drawn = keep;
        // (what it kept was drawn over the other clear)
        self.layers = LayerCache::default();
        true
    }

    /// Whether the bottom image moves in the layer this frame: the
    /// half-size frames' rule counts the whole screen as moving (not a
    /// still one: the frames' own changes keep or end the motion).
    pub(super) fn background_moves(&self) -> bool {
        self.bg.active && self.bg.moves
    }

    /// Before the frame on display is read back (`shown`: its list):
    /// when it was drawn without its bottom image, the whole frame with it
    /// is drawn into the full-size frame (not shown), and the next frame
    /// repaints everything. False otherwise.
    pub(super) fn background_for_capture(&mut self, shown: &DisplayList) -> bool {
        // (the frame on display was drawn without it: `active` until the
        // next frame's choice)
        if !self.bg.active {
            return false;
        }
        let Some(b) = &self.bg.bottom else {
            return false;
        };
        let mut full = DisplayList::new();
        full.push(&DrawCmd {
            kind: Primitive::TriangleStrip,
            verts: b.verts.to_vec(),
            texture: Some(b.texture.clone()),
            tex_version: b.tex_version,
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip: b.clip,
            bounds: b.bounds,
            smooth: b.smooth,
        });
        for cmd in shown.to_draw_cmds() {
            full.push(&cmd);
        }
        full.frame_border = shown.frame_border;
        self.draw_for_capture(&full);
        true
    }

    /// A capture's frame: `full` (the frame on display with what a layer
    /// showed under it) drawn whole into the full-size frame, opaque, not
    /// shown; the next frame repaints everything.
    pub(super) fn draw_for_capture(&mut self, full: &DisplayList) {
        let surface = std::mem::replace(&mut self.surface, Box::new(NoSurface));
        let swap = self.last_swap;
        self.motion.capturing = true;
        self.bg.capturing = true;
        self.render_list(full, &DisplayList::new(), true);
        self.bg.capturing = false;
        self.motion.capturing = false;
        self.last_swap = swap;
        self.surface = surface;
        // the frame no longer holds the list shown
        self.frame_is_prev = false;
    }
}

#[cfg(test)]
mod tests;
