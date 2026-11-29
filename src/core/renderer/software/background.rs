//! The bottom image of a frame shown by the FPGA under the frame
//! (MiSTerStation, not in ES; prototype P of
//! `docs/research/mister-fpga-background-layer.md`, the owner's decisions
//! of 2026-11-27).
//!
//! A theme whose full-screen background moves (Hypermax-Plus-PixN's
//! wallpaper scales 1.0 to 1.2 and back forever) makes every frame repaint
//! the screen: the wallpaper, then everything over it. MiSTerStation's menu
//! core can compose a picture under the UI at scanout, scaled and placed
//! by its table: the wallpaper goes there, and the frame is drawn without
//! it.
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
//!   tiled, white (an alpha becomes the layer's opacity), blended
//!   source-over, at least half the screen; every other command of the
//!   frame blended source-over (a blend reading the destination, ES's
//!   menu selector, would read a partial sum), no video key (the video
//!   layer is the prototype's), no screen effect.
//! * **Only while it moves.** From its second frame in a row moving
//!   (scale, position, opacity) on the same texels, until [`CALM`] frames
//!   in a row without a move: a still image stays in the frame (ES's
//!   pixels, today's bandwidth). The surface says whether it can show it
//!   ([`Surface::show_background`]: the menu core with two UI pages, no
//!   video, its picture uploaded); the first frames draw it as before
//!   while the picture is prepared.
//! * **Never under a menu**: the window allows it for the view alone
//!   ([`crate::core::renderer::allow_background_layer`]).
//! * **Switches repaint everything** (the frame's alpha changes
//!   everywhere): the layer cache is emptied, the half-size frames and
//!   the full-size one start over.
//! * **Captures** (a menu's frozen background, a screenshot) draw the
//!   bottom image back into a full-size frame first.
//!
//! **Free when unused**: one call to the surface per frame (false without
//! the menu core); then a few comparisons on the first command.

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

/// Where a bottom image is drawn, compared bit for bit from one frame to
/// the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pose {
    texture: u64,
    version: u32,
    rect: [u32; 4],
    tex: [u32; 4],
    alpha: u8,
}

/// The bottom image of a frame that the layer can show ([`candidate`]).
struct Candidate<'a> {
    quad: BackgroundQuad<'a>,
    pose: Pose,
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
        self.bottom = None;
    }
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
    let col = v[0].col;
    if texture.kind() != TextureType::Rgba
        || !texture.is_opaque()
        || v.iter().any(|x| x.col != col)
        || col >> 8 != 0x00FF_FFFF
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
    // a background: at least half the screen
    let shown = cmd.bounds.intersect(&Rect::new(0, 0, width, height));
    if i64::from(shown.w) * i64::from(shown.h) * 2 < i64::from(width) * i64::from(height) {
        return None;
    }
    if !list.cmds().iter().all(|c| over(c.src, c.dst)) {
        return None;
    }
    // inside a frame around the screen (a light gun's border): the layer
    // stays inside it (the display shows the border's color around a
    // half-size frame)
    let clip = list.frame_border().map_or(cmd.clip, |b| {
        cmd.clip.intersect(&Rect::new(
            b.left,
            b.top,
            width - b.left - b.right,
            height - b.top - b.bottom,
        ))
    });
    let alpha = (col & 0xFF) as u8;
    let rect = [x0, y0, x1, y1];
    let tex = [u0, v0, u1, v1];
    Some(Candidate {
        quad: BackgroundQuad {
            texture,
            flipped,
            rect,
            tex,
            clip,
            alpha,
        },
        pose: Pose {
            texture: texture.id(),
            version: texture.version(),
            rect: rect.map(f32::to_bits),
            tex: tex.map(f32::to_bits),
            alpha,
        },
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
    /// module documentation), else 0.
    pub(super) fn background(&mut self, list: &DisplayList, allowed: bool) -> usize {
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
        let same = self
            .bg
            .last
            .is_some_and(|l| (l.texture, l.version) == (pose.texture, pose.version));
        let bg = &mut self.bg;
        if !same {
            // another image (or its texels changed): drawn in the frame
            // until it moves again
            bg.moving = 0;
            bg.still = 0;
            bg.active = false;
        } else if bg.last != Some(pose) {
            bg.moving += 1;
            bg.still = 0;
        } else {
            bg.still += 1;
            if !bg.active {
                bg.moving = 0;
            }
        }
        bg.last = Some(pose);
        let want = if bg.active {
            bg.still < CALM
        } else {
            bg.moving >= RUN
        };
        let on = want && self.surface.show_background(&c.quad);
        if on != self.bg.active {
            log::debug!(
                "Software renderer: the bottom image {} the FPGA's layer",
                if on { "moves to" } else { "leaves" }
            );
        }
        self.bg.active = on;
        self.bg.bottom = on.then(|| {
            let cmd = &list.cmds()[0];
            let v = list.verts(cmd);
            Bottom {
                texture: c.quad.texture.clone(),
                tex_version: cmd.tex_version,
                verts: [v[0], v[1], v[2], v[3]],
                clip: cmd.clip,
                bounds: cmd.bounds,
                smooth: cmd.smooth,
            }
        });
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
    /// half-size frames' rule counts the whole screen as moving.
    pub(super) fn background_moves(&self) -> bool {
        self.bg.active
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
