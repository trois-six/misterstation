//! Full-screen motion drawn at half the size (MiSTerStation, not in ES;
//! the owner's decision P1080-6).
//!
//! At 1920x1080 on the DE10-Nano, a frame that repaints the whole screen
//! (a carousel slide, a view transition, a fade) costs 4 to 10 million
//! pixel-layers and an 8 MB copy: 7 to 15 frames per second. While such
//! an animation runs, MiSTerStation's menu core can show a frame of half
//! the size scaled 2x (the UI layer's `step` 0x8000, nearest: how the
//! official menu's 960x540 framebuffer is shown on a 1080p output), at a
//! quarter of the pixels. So while the screen moves:
//!
//! * **The same display list, half the size.** The 1080p list is replayed
//!   over a 960x540 buffer with its vertices and clip rectangles halved:
//!   the half-size pixel (`hx`, `hy`) is sampled at the 1080p point
//!   (`2hx + 1`, `2hy + 1`), the corner its four 1080p pixels share, so
//!   what the core shows at (`2hx..2hx+2`, `2hy..2hy+2`) is where the
//!   1080p frame has it: a solid rectangle on whole pixels covers the
//!   half-size pixels whose 1080p pixel (`2hx + 1`, `2hy + 1`) it covers.
//!   Textures are sampled at their halved footprint (twice the texels per
//!   pixel): an image read at 1.8 texels per pixel or more along both
//!   axes from a half-size copy of its texture with the nearest texel
//!   (the owner's decision of 2026-12-05, [`super::motion_mips`]: made
//!   when needed, freed when the motion ends, bounded, counted against
//!   `MaxVRAM`); any other without building a mip level: the deepest
//!   level already built up to the one wanted, the base level when none
//!   is, with the bilinear filter. These frames are not ES's pixels
//!   (softer text and edges while they move): a deviation the owner
//!   accepted for frames in motion only.
//! * **When.** [`Motion`]: from the second frame in a row whose dirty
//!   area covers at least half the screen ([`ENTER`]). The motion ends
//!   (the next frame is a normal 1080p repaint of the whole screen) when
//!   [`CALM`] frames in a row repaint less than a quarter of it
//!   ([`STAY`]: it stopped), or when none of the last [`SPAN`] frames
//!   reached half of it (an animation of a quarter to a half of the
//!   screen going on after a slide is drawn at 1080p again). **A held
//!   direction** (2026-12-10): while a list waits for its next step (ES's
//!   scroll tiers repeat the step on their own, 500 ms after the press,
//!   then every 200 ms on the carousel), its calm frames count neither
//!   way ([`crate::core::renderer::hold_motion`]): the animation of a
//!   step often ends before the next one, and the motion ended there,
//!   its 1080p repaint and the next step's 1080p first frame being the
//!   costliest frames of a hold (180 to 870 ms each on the DE10-Nano). The
//!   steps' own frames count as before (steps that move little end it),
//!   and once the key is released (or the list stops at its end) the
//!   motion ends after [`CALM`] calm frames as before: only the pauses
//!   inside a hold, at most one step delay long, stay at half the size.
//!   A list
//!   scrolling (rows, a picture), a still screen, the first frame of
//!   anything stay 1080p, bit for bit as before. A full-screen animation
//!   that never stops stays at half the size for as long as it runs (the
//!   owner's decision, 2026-11-20: no time limit).
//! * **The 1080p frame always comes.** While the motion is active, every
//!   frame asks the main loop for the next one (`power_saver::wake_in`,
//!   `frame_elision::request`): a motion ending while the power saver
//!   would let the loop wait for input (its `instant` and `enhanced`
//!   modes) still gets its calm frames, then the 1080p repaint.
//! * **Only where it can be shown.** The surface says whether it can show
//!   a half-size frame ([`Surface::half_frames`]: the menu core's two UI
//!   pages; never the official menu, a window, the Raspberry Pi), and
//!   frames with screen effects (Batocera's `screenshader`, applied in
//!   1080p rows) stay 1080p.
//! * **Captures are 1080p.** A frame read back for reuse (Batocera's
//!   `fadeShader`, the frozen screen behind a menu, a screenshot) while a
//!   half-size frame is on display is drawn again at 1080p first
//!   ([`SoftwareBackend::full_size_for_capture`]).
//! * **The views know.** Each frame drawn tells the renderer whether it was
//!   halved, and along which axes (`renderer::frame_halved`): a video
//!   converts its pictures at the size these frames draw them (the FFmpeg
//!   player's `frame_output_size`).
//!
//! **The quality ladder** (the owner's decision of 2026-11-29, Q1 and Q2
//! of a performance study, not published; see [`super::ladder`]). The
//! frames of a motion are no longer all drawn at 960x540: each one is
//! drawn at the rung the frame times allow: natively, with the moving
//! quads on the nearest texel (Q2, at the full size, by the frame's own
//! path: bands, streamed frames, layer cache), the same at half the
//! resolution along the motion's axis only (Q1: 960x1080 or 1920x540, this
//! module's halved replay along one axis), or at 960x540 as before. The
//! motion's rule (when a motion starts and ends) is unchanged, and so is
//! its end: the frame after it is a whole 1080p repaint, exact (a frame
//! drawn with nearest texels is never kept as a still frame, nor read
//! back by a capture).
//!
//! **Free when unused.** Without a surface that shows half-size frames,
//! one call and a branch per frame (on the menu core the surface's answer
//! also takes the compositor's lock once). The 960x540 buffer (2 MB) and
//! the halved list are allocated by the first half-size frame, reused by
//! the next ones (no allocation per frame), and freed after
//! [`layer_cache::IDLE_FRAMES`] rendered frames without one; the halved
//! list holds the frame's textures only while it is drawn.

use super::blocks::Buffer;
use super::ladder::{Ladder, Rung};
use super::{
    BUILT_MIPS_ONLY, Bands, Base, BoxCache, DirtyRects, DisplayList, FrameBorder, HalfPlace,
    Halved, ListCmd, Rect, RenderJob, SoftwareBackend, Surface, Swap, Vertex, area, band_rows,
    diff_rects, key_alpha_into, layer_cache, motion_mips, parallel_pixels, prepare_frame,
};
use crate::core::math::Vec2;
use crate::core::renderer::Backend as _;
use crate::core::{frame_elision, power_saver};

/// A frame whose dirty area covers at least `1 / ENTER` of the screen
/// moves "most of the screen"; two such frames in a row start the
/// half-size frames.
const ENTER: u64 = 2;
/// While half-size frames are shown, a frame repainting at least
/// `1 / STAY` of the screen is not calm (the hysteresis: a slide that
/// ends, a fade near its end, do not switch back and forth).
const STAY: u64 = 4;
/// Frames in a row below [`ENTER`] that end the half-size frames however
/// much they repaint: an animation of a quarter to a half of the screen
/// (a storyboard, a list's held key) that goes on after a slide is drawn
/// at 1080p again, as it would be without the slide.
const SPAN: u32 = 8;

/// Large frames in a row that start the half-size frames.
const RUN: u32 = 2;
/// Frames in a row repainting less than [`STAY`] (or nothing) that end
/// them: the next one is a 1080p repaint. Three, as the layer cache's
/// animation gap: an animation of 24 or 30 frames per second on a 60 Hz
/// display skips one or two frames without stopping.
const CALM: u32 = 3;

/// What a frame does, from [`Motion::plan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// Drawn at the full size, as before.
    Full,
    /// A frame of the motion: drawn at the rung of the quality ladder
    /// ([`Ladder`]), at half the size (both ways or along one axis) and
    /// shown scaled 2x, or at the full size.
    Half,
    /// The motion stopped: the whole screen is drawn at the full size.
    Leave,
}

/// How the frame of [`SoftwareBackend::motion_frame`] is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MotionFrame {
    /// At the full size, as a still frame (no motion, the motion ended,
    /// or a motion frame at [`Rung::Native`]).
    Full,
    /// At the full size, the quads that move with the nearest texel (Q2):
    /// [`Quality::moving`] says which.
    Nearest,
    /// At half the size (both ways or along one axis), drawn and shown:
    /// nothing left to draw.
    Half,
}

/// The quality ladder's side of a motion (see [`Ladder`]).
#[derive(Default)]
pub(super) struct Quality {
    /// The rung of each frame.
    pub(super) ladder: Ladder,
    /// The rung the frame being drawn is drawn at, if it is a frame of the
    /// motion: its time, once presented, goes to the ladder.
    drawing: Option<Rung>,
    /// The motion's axis for its frames halved along one (Q1): taken from
    /// the first of its frames whose quads move, the columns until then.
    axis: Option<Halved>,
    /// Which commands of the frame move (Q2, [`moving_quads`]): one flag
    /// per command, filled for the frames at [`Rung::Nearest`] and
    /// [`Rung::Axis`] (reused from frame to frame).
    pub(super) moving: Vec<bool>,
    /// The full-size frame holds quads drawn with the nearest texel (a Q2
    /// frame): it is not a still frame. The frame that ends the motion,
    /// and a capture, repaint it whole.
    pub(super) degraded: bool,
    /// The motion's frames at each rung (logged when it stops).
    rungs: [u32; 5],
}

/// The half-size frames' state across frames (see the module
/// documentation).
#[derive(Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts of the motion's last frames, not a state machine"
)]
pub(super) struct Motion {
    /// The surface shows a half-size frame (the 1080p frame is stale).
    active: bool,
    /// Frames in a row repainting most of the screen (while not active).
    large: u32,
    /// Frames in a row below the threshold of the current state.
    calm: u32,
    /// Frames in a row below [`ENTER`] while active ([`SPAN`]).
    small: u32,
    /// `buf` holds the previous frame's half-size rendering, as shown.
    valid: bool,
    /// What the half-size rendering in `buf` is halved along.
    form: Halved,
    /// What the last half-size frame drawn (by the CPU or the surface's
    /// rasterizer) was halved along (`renderer::frame_halved`).
    pub(super) drawn: Halved,
    /// The frame around the screen that `buf` was drawn without (the
    /// surface shows it at the full size, see [`halve`]); `buf` is the
    /// half-size screen inside it, or the whole screen without one.
    border: Option<FrameBorder>,
    /// The window of a screen margin `buf` is shown scaled into: `buf` is
    /// then the half-size layout screen ([`HalfSource`]).
    window: Option<Rect>,
    /// A capture is drawing the shown list at the full size
    /// ([`SoftwareBackend::full_size_for_capture`]): the frame is drawn
    /// as is, the state left alone.
    pub(super) capturing: bool,
    /// Rendered frames since the last half-size one (the buffers are
    /// freed after [`layer_cache::IDLE_FRAMES`]).
    idle: u32,
    /// The half-size frame (`width / 2` x `height / 2`, or halved along
    /// one axis: its first `len` pixels), empty when unused. Grown, never
    /// shrunk while it is used: a motion that steps between 960x540 and
    /// 960x1080 keeps one buffer.
    buf: Buffer,
    /// The pixels of `buf` the frame in it uses.
    len: usize,
    /// The quality of the motion's frames (Q1, Q2).
    pub(super) quality: Quality,
    /// The frame's list with its coordinates halved, emptied after each
    /// frame (it holds references to the frame's textures).
    halved: DisplayList,
    /// The 2x2 averages of the still images, kept while the motion lasts
    /// (empty when unused).
    boxes: BoxCache,
    /// The motion's half-size frames so far (saturating), and when it
    /// started: the frames of a long motion build the half-size copies of
    /// the images they minify (`motion_mips::builds`).
    halves: u32,
    since: Option<std::time::Instant>,
    /// The quads of a frame the surface's rasterizer draws (see `raster`),
    /// kept from frame to frame; and the frames of the motion it drew,
    /// and refused.
    raster: Vec<crate::core::renderer::raster::RasterQuad>,
    /// Their turned triangles' rows.
    raster_rows: Vec<crate::core::renderer::raster::RasterRow>,
    raster_frames: (u32, u32),
    /// The motion's last frame was drawn by the surface's rasterizer: a
    /// frame that changes nothing after it draws nothing.
    raster_drawn: bool,
    /// The first reason the rasterizer refused a frame of the motion.
    raster_refusal: Option<super::raster::Refusal>,
    /// Tests: half-size frames presented.
    #[cfg(test)]
    shown: u32,
}

impl Motion {
    /// The plan of a frame repainting `dirty` pixels of a `screen`-pixel
    /// screen; `eligible`: the surface can show a half-size frame now;
    /// `held`: a held direction waits for its list's next step
    /// ([`crate::core::renderer::hold_motion`]). A motion has no time
    /// limit: a full-screen animation that never stops is drawn at half
    /// the size for as long as it runs (the owner's decision).
    fn plan(&mut self, dirty: u64, screen: u64, eligible: bool, held: bool) -> Plan {
        let large = dirty * ENTER >= screen;
        if !eligible {
            self.large = 0;
            self.calm = 0;
            return if std::mem::take(&mut self.active) {
                Plan::Leave
            } else {
                Plan::Full
            };
        }
        if self.active {
            if large {
                self.small = 0;
                self.calm = 0;
            } else if held && dirty * STAY < screen {
                // a calm frame between two steps of a held direction: the
                // pause is part of the motion (counted neither calm nor
                // small; the steps' own frames still are, and a release
                // ends it as before)
            } else {
                self.small += 1;
                if dirty * STAY >= screen {
                    self.calm = 0;
                } else {
                    self.calm += 1;
                }
            }
            // (an empty frame draws and shows nothing)
            if self.calm < CALM && self.small < SPAN {
                return Plan::Half;
            }
            self.active = false;
            self.large = 0;
            self.calm = 0;
            return Plan::Leave;
        }
        if large {
            self.large += 1;
            self.calm = 0;
        } else {
            // a frame that changes nothing is a gap in an animation, up to
            // `CALM` of them; anything else drawn small ends the run
            self.calm += 1;
            if dirty > 0 || self.calm >= CALM {
                self.large = 0;
            }
        }
        if self.large >= RUN {
            self.active = true;
            self.calm = 0;
            self.small = 0;
            return Plan::Half;
        }
        Plan::Full
    }

    /// For a still bottom image shown by the FPGA's layer under the frames
    /// of a motion (`background`): whether a motion is on (its frames
    /// drawn at a rung of the ladder), and whether the next frame cannot
    /// end it (it would take one more calm frame than [`CALM`] allows, one
    /// more small one than [`SPAN`]): the image leaves the layer a frame
    /// before that, so that the frame ending the motion draws it.
    pub(super) fn steady(&self) -> (bool, bool) {
        let on = self.active && !self.capturing;
        (on, on && self.calm + 1 < CALM && self.small + 1 < SPAN)
    }

    /// A frame drawn at the full size: the half-size buffers are freed
    /// once unused for a while.
    fn full_frame(&mut self) {
        self.valid = false;
        if self.buf.is_empty() {
            return;
        }
        self.idle += 1;
        if self.idle >= layer_cache::IDLE_FRAMES {
            self.buf = Buffer::default();
            self.len = 0;
            self.halved = DisplayList::new();
            self.quality.moving = Vec::new();
            self.raster = Vec::new();
            self.boxes.free();
            self.idle = 0;
        }
    }
}

/// The 1080p half-open range `[a, b)` of pixel edges at half the size:
/// the half-size pixels whose sample point `2h + 1` lies in it.
fn half_range(a: i32, b: i32) -> (i32, i32) {
    (a >> 1, b >> 1)
}

/// A clip rectangle at half the size along the axes of `halved`
/// ([`half_range`] along each one halved, as it is along the other).
fn half_clip(r: Rect, halved: Halved) -> Rect {
    let along = |a: i32, b: i32, halved: bool| if halved { half_range(a, b) } else { (a, b) };
    let (x0, x1) = along(r.x, r.x + r.w, halved.x());
    let (y0, y1) = along(r.y, r.y + r.h, halved.y());
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// A conservative area at half the size along the axes of `halved`:
/// every half-size pixel a primitive inside `r` may draw (`r` rounded
/// outwards along them, as it is along the other).
fn half_bounds(r: Rect, halved: Halved) -> Rect {
    if r.is_empty() {
        return Rect::default();
    }
    let along = |a: i32, b: i32, halved: bool| {
        if halved {
            (a >> 1, (b + 1) >> 1)
        } else {
            (a, b)
        }
    };
    let (x0, x1) = along(r.x, r.x + r.w, halved.x());
    let (y0, y1) = along(r.y, r.y + r.h, halved.y());
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// Which commands of `cur` move from `prev` (Q2, the [`Ladder`]'s
/// [`Rung::Nearest`] and [`Rung::Axis`]), into `out` (one flag per
/// command of `cur`, its allocation reused): past the commands both lists
/// begin and end with (unchanged: they do not move), each command is
/// paired with the command at the same place of `prev`'s rest, or one
/// place before or after it (an element that entered or left the screen
/// before it), that draws the same texture with as many vertices; it
/// moves when a vertex is elsewhere. Untextured commands and commands
/// with no such pair do not move (they keep their filters: a flat color
/// has none). Returns the moving commands' displacements summed along
/// each axis (their first vertex's), which give the motion's axis.
fn moving_quads(prev: &DisplayList, cur: &DisplayList, out: &mut Vec<bool>) -> (f32, f32) {
    let (p, c) = (prev.cmds(), cur.cmds());
    out.clear();
    out.resize(c.len(), false);
    let same = |a: &ListCmd, b: &ListCmd| prev.same_cmd(a, cur, b);
    let prefix = p.iter().zip(c).take_while(|(a, b)| same(a, b)).count();
    let suffix = p[prefix..]
        .iter()
        .rev()
        .zip(c[prefix..].iter().rev())
        .take_while(|(a, b)| same(a, b))
        .count();
    let (p_end, c_end) = (p.len() - suffix, c.len() - suffix);
    let (mut dx, mut dy) = (0.0f32, 0.0f32);
    for (i, b) in c.iter().enumerate().take(c_end).skip(prefix) {
        let Some(tex) = &b.texture else {
            continue;
        };
        let pair = [Some(i), i.checked_sub(1), Some(i + 1)]
            .into_iter()
            .flatten()
            .filter(|j| (prefix..p_end).contains(j))
            .map(|j| &p[j])
            .find(|a| {
                a.verts.len() == b.verts.len()
                    && a.texture
                        .as_ref()
                        .is_some_and(|t| std::rc::Rc::ptr_eq(t, tex))
            });
        let Some(a) = pair else {
            continue;
        };
        let (va, vb) = (prev.verts(a), cur.verts(b));
        if va.iter().zip(vb).any(|(x, y)| x.pos != y.pos) {
            out[i] = true;
            if let (Some(x), Some(y)) = (va.first(), vb.first()) {
                dx += (y.pos.x - x.pos.x).abs();
                dy += (y.pos.y - x.pos.y).abs();
            }
        }
    }
    (dx, dy)
}

/// `r` as the half-size frame of the screen inside `inside` sees it: the
/// part of it inside, its origin at the inside's corner (`r` itself
/// without an inside).
fn relative(r: Rect, inside: Option<Rect>) -> Rect {
    match inside {
        None => r,
        Some(area) => {
            let part = r.intersect(&area);
            Rect::new(part.x - area.x, part.y - area.y, part.w, part.h)
        }
    }
}

/// The parts of the half-size buffer (`screen`, the frame's `whole`
/// screen with the axes `halved` names halved) a frame of `src` repaints: from a layout, what the layouts
/// change (the frame's changes, as the frame without a margin has them);
/// else the parts `dirty`, the frame's changes on the screen, covers;
/// all of it when the buffer does not hold the previous frame (`keep`
/// false).
fn half_rects(
    src: &HalfSource<'_>,
    dirty: &DirtyRects,
    keep: bool,
    halved: Halved,
    whole: Rect,
    screen: Rect,
) -> DirtyRects {
    let HalfSource {
        list,
        prev,
        inside,
        window,
        ..
    } = *src;
    let mut rects = DirtyRects::default();
    match prev {
        Some(prev) if keep && window.is_some() => {
            let mut changed = DirtyRects::default();
            diff_rects(prev, list, whole, &mut changed);
            let key = list.video_key_area();
            if key != prev.video_key_area() {
                for (area, _) in [key, prev.video_key_area()].into_iter().flatten() {
                    changed.add(area.intersect(&whole));
                }
            }
            for &c in changed.rects() {
                rects.add(half_bounds(c, halved).intersect(&screen));
            }
        }
        Some(_) if keep => {
            for &changed in dirty.rects() {
                rects.add(half_bounds(relative(changed, inside), halved).intersect(&screen));
            }
        }
        _ => rects.add(screen),
    }
    rects
}

/// The core's area for the part `r` of the half-size frame `screen` its
/// rasterizer draws: `r` widened to even columns (the core's rule: an even
/// left edge and width), inside the frame; two pixels of the first row
/// when `r` is empty (nothing changed there: the same pixels drawn again).
fn raster_area(r: Rect, screen: Rect) -> Rect {
    let r = r.intersect(&screen);
    if r.is_empty() {
        return Rect::new(0, 0, 2.min(screen.w), 1.min(screen.h));
    }
    let x0 = r.x & !1;
    let x1 = (r.x + r.w + 1) & !1;
    Rect::new(x0, r.y, x1 - x0, r.h).intersect(&screen)
}

/// `dst` becomes `src` at half the size: the vertices halved (exact in
/// `f32`), the clip rectangles as [`half_clip`], the bounds as
/// [`half_bounds`] within them, the same textures and video key. Reuses
/// `dst`'s allocations: emptied as is (`DisplayList::clear` would shrink
/// an empty list's large vectors, to grow them again here on every
/// frame).
///
/// `inside`: the part of the screen drawn (the screen inside the frame
/// around it, [`FrameBorder`]), whose top-left corner becomes the origin:
/// the half-size pixel (`hx`, `hy`) samples the 1080p point
/// (`x0 + 2hx + 1`, `y0 + 2hy + 1`), the corner of the four pixels the
/// display shows it on; what lies outside it (the frame's own commands
/// among it) is clipped away. `None`: the whole screen.
///
/// `halved`: the axes halved; the other one is kept as it is (Q1: a
/// pixel samples the center of its 1080p pixel along it).
#[allow(clippy::cast_precision_loss)] // (screen coordinates: far below 2^24)
fn halve(src: &DisplayList, dst: &mut DisplayList, inside: Option<Rect>, halved: Halved) {
    dst.cmds.clear();
    dst.verts.clear();
    dst.video_key = None;
    let (ox, oy) = inside.map_or((0, 0), |r| (r.x, r.y));
    let (fx, fy) = (ox as f32, oy as f32);
    let scale = |halved: bool| if halved { 0.5 } else { 1.0 };
    let (sx, sy) = (scale(halved.x()), scale(halved.y()));
    dst.verts.extend(src.verts.iter().map(|v| Vertex {
        pos: Vec2::new((v.pos.x - fx) * sx, (v.pos.y - fy) * sy),
        ..*v
    }));
    dst.cmds.extend(src.cmds.iter().map(|c| {
        let clip = half_clip(relative(c.clip, inside), halved);
        ListCmd {
            kind: c.kind,
            verts: c.verts,
            texture: c.texture.clone(),
            tex_version: c.tex_version,
            src: c.src,
            dst: c.dst,
            clip,
            bounds: half_bounds(relative(c.bounds, inside), halved).intersect(&clip),
            smooth: c.smooth,
        }
    }));
    dst.video_key = src.video_key;
}

/// Whether a half-size frame can leave `border` out: its sides are not
/// negative and what is left inside is not empty and has an even size
/// (every half-size pixel is shown on 2 x 2).
fn border_fits(edge: &FrameBorder, width: i32, height: i32) -> bool {
    let (w, h) = (
        width - edge.left - edge.right,
        height - edge.top - edge.bottom,
    );
    edge.left >= 0
        && edge.top >= 0
        && edge.right >= 0
        && edge.bottom >= 0
        && w >= 2
        && h >= 2
        && w % 2 == 0
        && h % 2 == 0
}

/// The screen inside `edge`, on a `width` x `height` screen.
fn border_inside(edge: &FrameBorder, width: i32, height: i32) -> Rect {
    Rect::new(
        edge.left,
        edge.top,
        width - edge.left - edge.right,
        height - edge.top - edge.bottom,
    )
}

/// What a half-size frame is drawn from, and where the surface shows it
/// ([`SoftwareBackend::half_source`]).
#[derive(Clone, Copy)]
struct HalfSource<'a> {
    /// The frame's list: the screen's, or, inside a screen margin, its
    /// layout ([`crate::core::renderer::margin::Layout`]).
    list: &'a DisplayList,
    /// The previous frame's list in the same space; `None` when it has
    /// none (the frame is repainted whole).
    prev: Option<&'a DisplayList>,
    /// The part of the screen halved (the inside of the border), its
    /// corner the origin ([`halve`]); `None`: the whole screen (the whole
    /// layout screen with a `window`).
    inside: Option<Rect>,
    /// The frame around the screen the surface shows at the full size.
    border: Option<FrameBorder>,
    /// With a layout: the screen margin's inside, which the surface scales
    /// the frame into.
    window: Option<Rect>,
}

/// A surface that shows nothing: a capture's 1080p repaint.
struct NoSurface;

impl Surface for NoSurface {
    fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
}

impl SoftwareBackend {
    /// The motion rule's part of a frame (`prev`: the list of the frame
    /// before, `dirty`: what it repaints, `force`: the display can't be
    /// trusted). A frame of a motion is drawn at the rung of the quality
    /// ladder ([`Ladder`]): at half the size (both ways, or along the
    /// motion's axis), drawn and shown here ([`MotionFrame::Half`], `dirty`
    /// emptied: nothing left to draw at the full size; the caller marks the
    /// full-size frame stale, `frame_is_prev`, so that the full-size frame
    /// that ends the motion repaints the whole screen), or at the full size
    /// by the caller, with the moving quads on the nearest texel
    /// ([`MotionFrame::Nearest`]) or as a still frame. [`MotionFrame::Full`]
    /// also when the motion stopped, the surface did not take the
    /// half-size frame, or there is no motion; after frames drawn with the
    /// nearest texel, the frame that ends the motion is then a whole
    /// repaint (`frame_is_prev` cleared here).
    pub(super) fn motion_frame(
        &mut self,
        list: &DisplayList,
        prev: &DisplayList,
        dirty: &mut DirtyRects,
        force: bool,
    ) -> MotionFrame {
        if self.motion.capturing {
            // (the state stays that of the frames shown)
            return MotionFrame::Full;
        }
        // (taken on every frame, a list held while no motion runs too)
        let held = crate::core::renderer::take_motion_held();
        // inside a screen margin, a half-size frame is drawn from the layout
        // screen when the surface shows the border around it (the renderer
        // records it while asked: one test without a border)
        crate::core::renderer::set_layout_wanted(
            list.frame_border().is_some() && self.surface.half_border(),
        );
        // (a frame over the page of its camera group is drawn at the full
        // size: it draws only what moves over the page)
        let eligible = self.width % 2 == 0
            && self.height % 2 == 0
            && self.effects.is_empty()
            && !self.over_page()
            && self.surface.half_frames();
        if !eligible && !self.motion.active {
            // (the common case: one branch)
            self.motion.large = 0;
            self.motion.full_frame();
            return MotionFrame::Full;
        }
        // (inside a screen margin, the UI moves in the margin's inside: the
        // frame's changes measured against it, as the frame without a
        // margin measures its own against the screen)
        let screen = area(
            &list
                .layout()
                .map_or(Rect::new(0, 0, self.width, self.height), |l| {
                    l.viewport.rect
                }),
        );
        // (a bottom image moving in the FPGA's layer moves the screen)
        let pixels: u64 = if self.background_moves() {
            screen
        } else {
            dirty.rects().iter().map(area).sum()
        };
        let started = !self.motion.active;
        let plan = self.motion.plan(pixels, screen, eligible, held);
        if plan == Plan::Half
            && let Some(frame) = self.rung_frame(list, prev, dirty, force, started)
        {
            return frame;
        }
        if plan == Plan::Full {
            self.motion.full_frame();
            return MotionFrame::Full;
        }
        // the motion stopped, or the surface could not show the frame:
        // drawn at the full size, the whole screen after a half-size frame
        // (`frame_is_prev`; a declined frame is tried again after two more
        // large frames, not on every frame) or one with nearest texels
        let [native, nearest, axis, half, half_nearest] =
            std::mem::take(&mut self.motion.quality.rungs);
        let frames = native + nearest + axis + half + half_nearest;
        let (rastered, refused) = std::mem::take(&mut self.motion.raster_frames);
        let why = self.motion.raster_refusal.take();
        if rastered + refused > 0 {
            log::debug!(
                "Software renderer: {rastered} frames of motion drawn by the rasterizer, {refused} \
                 refused (the first: {why:?})"
            );
        }
        if frames > 0 {
            log::debug!(
                "Software renderer: {frames} frames of motion ({native} native, {nearest} with \
                 nearest texels, {axis} halved along an axis, {half} at half the size, \
                 {half_nearest} at half the size with nearest texels), then the whole screen"
            );
        }
        self.motion.active = false;
        self.motion.large = 0;
        self.motion.full_frame();
        // the half-size copies of the motion's images go with it
        let freed = motion_mips::free();
        if freed > 0 {
            log::debug!(
                "Software renderer: {} KB of half-size image copies freed after the motion",
                freed.div_ceil(1024)
            );
        }
        if std::mem::take(&mut self.motion.quality.degraded) {
            // (a streamed frame with nearest texels on display is not a
            // still frame either, even when nothing changes now)
            self.frame_is_prev = false;
            self.stream.stale = false;
        }
        MotionFrame::Full
    }

    /// A frame of the motion (`started`: its first), drawn at the ladder's
    /// rung: [`MotionFrame::Half`] when drawn and shown here (`dirty`
    /// emptied), [`MotionFrame::Nearest`] or [`MotionFrame::Full`] for the
    /// caller to draw at the full size; `None` when the surface did not
    /// take the half-size frame.
    fn rung_frame(
        &mut self,
        list: &DisplayList,
        prev: &DisplayList,
        dirty: &mut DirtyRects,
        force: bool,
        started: bool,
    ) -> Option<MotionFrame> {
        let q = &mut self.motion.quality;
        if started {
            q.ladder.start();
            q.axis = None;
            self.motion.halves = 0;
            self.motion.since = Some(motion_mips::now());
        }
        // with a rasterizer, the frames of the motion are its own, at half
        // the size both ways; the ladder only for the frames it refuses
        if self.surface.raster_frames() {
            // a frame that changes nothing (a pause of the motion: an
            // animation skipping a frame, a held direction between two
            // steps) draws nothing: the core's last frame is shown, as the
            // CPU's half-size frames show nothing new
            if !started
                && !force
                && dirty.is_empty()
                && self.motion.raster_drawn
                && !self.background_moves()
            {
                self.surface.raster_shown();
                power_saver::wake_in(0);
                frame_elision::request();
                return Some(MotionFrame::Half);
            }
            let src = self.half_source(list, prev);
            // (what changed since the rasterizer's last frame: `dirty`,
            // unless that frame is not the one shown; a bottom image moving
            // in the FPGA's layer changes no pixel of the frames drawn
            // without it, whose alpha lets it through, and a switch to or
            // from the layer forces a whole frame)
            let changed = (!started && !force && self.motion.raster_drawn).then_some(&*dirty);
            self.motion.raster_drawn = self.raster_frame(&src, changed);
            if self.motion.raster_drawn {
                *dirty = DirtyRects::default();
                self.motion.drawn = Halved::Both;
                self.motion.quality.degraded = false;
                self.motion.raster_frames.0 += 1;
                power_saver::wake_in(0);
                frame_elision::request();
                return Some(MotionFrame::Half);
            }
            self.motion.raster_frames.1 += 1;
        }
        // (the frame on display is the CPU's)
        self.motion.raster_drawn = false;
        let q = &mut self.motion.quality;
        let rung = q.ladder.rung();
        let frame = match rung {
            Rung::Native => {
                self.motion.full_frame();
                MotionFrame::Full
            }
            Rung::Nearest => {
                self.motion.full_frame();
                let nearest = self.find_moving(list, prev);
                // (the frame no longer holds only exact pixels)
                self.motion.quality.degraded |= nearest;
                if nearest {
                    MotionFrame::Nearest
                } else {
                    MotionFrame::Full
                }
            }
            Rung::Axis => {
                // (the moving quads of the list halved: the layout's
                // inside a screen margin, one command for each)
                let src = self.half_source(list, prev);
                let none = DisplayList::new();
                let nearest = self.find_moving(src.list, src.prev.unwrap_or(&none));
                let axis = self.motion.quality.axis.unwrap_or(Halved::Columns);
                self.motion.drawn = axis;
                self.half_frame(&src, dirty, force, axis, nearest)
                    .then_some(MotionFrame::Half)?
            }
            Rung::Half | Rung::HalfNearest => {
                let src = self.half_source(list, prev);
                let nearest = rung == Rung::HalfNearest && {
                    let none = DisplayList::new();
                    self.find_moving(src.list, src.prev.unwrap_or(&none))
                };
                self.motion.drawn = Halved::Both;
                self.half_frame(&src, dirty, force, Halved::Both, nearest)
                    .then_some(MotionFrame::Half)?
            }
        };
        let q = &mut self.motion.quality;
        if frame == MotionFrame::Half {
            *dirty = DirtyRects::default();
            // (the caller marks the frame stale: repainted whole before it
            // is used again)
            q.degraded = false;
        }
        q.drawing = Some(rung);
        q.rungs[rung as usize] += 1;
        // the motion goes on: the next frames must come, whatever the power
        // saver's mode, until its 1080p frame
        power_saver::wake_in(0);
        frame_elision::request();
        Some(frame)
    }

    /// Which commands of `list` move from `prev` ([`moving_quads`], into
    /// [`Quality::moving`]), the motion's axis taken from the first frame
    /// whose quads move: whether any does.
    fn find_moving(&mut self, list: &DisplayList, prev: &DisplayList) -> bool {
        let m = &mut self.motion.quality;
        let (dx, dy) = moving_quads(prev, list, &mut m.moving);
        if m.axis.is_none() && dx + dy > 0.0 {
            // a horizontal motion halves the columns, a vertical one the
            // rows
            m.axis = Some(if dx >= dy {
                Halved::Columns
            } else {
                Halved::Rows
            });
        }
        m.moving.contains(&true)
    }

    /// After a frame of the motion was presented: its time, as the surface
    /// measured it, to the ladder.
    pub(super) fn motion_measured(&mut self) {
        let Some(rung) = self.motion.quality.drawing.take() else {
            return;
        };
        if self.last_swap == Swap::Unchanged {
            return;
        }
        if let Some((busy, period)) = self.surface.frame_time() {
            self.motion.quality.ladder.frame(rung, busy, period);
        }
    }

    /// What a half-size frame of `list` (`prev` the frame before) is drawn
    /// from: the frame around the screen it leaves to the surface (when
    /// the list has one the surface can show) and, inside a screen margin
    /// whose inside is the border's, the frame's layout (the whole layout
    /// screen, halved, shown scaled into the margin's inside: exactly the
    /// list of the frame without a margin, see
    /// [`crate::core::renderer::margin::Layout`]); else the screen inside
    /// the border (or the whole screen), from the frame's list.
    fn half_source<'a>(&self, list: &'a DisplayList, prev: &'a DisplayList) -> HalfSource<'a> {
        let (w, h) = (self.width, self.height);
        let border = list.frame_border().filter(|_| self.surface.half_border());
        if let (Some(edge), Some(layout)) = (border, list.layout()) {
            let inside = border_inside(&edge, w, h);
            let sides = [edge.left, edge.top, edge.right, edge.bottom];
            if layout.viewport.rect == inside && !inside.is_empty() && sides.iter().all(|&s| s >= 0)
            {
                return HalfSource {
                    list: &layout.list,
                    prev: prev
                        .layout()
                        .filter(|p| p.viewport == layout.viewport)
                        .map(|p| &p.list),
                    inside: None,
                    border: Some(edge),
                    window: Some(inside),
                };
            }
        }
        let border = border.filter(|edge| border_fits(edge, w, h));
        HalfSource {
            list,
            prev: Some(prev),
            inside: border.map(|edge| border_inside(&edge, w, h)),
            border,
            window: None,
        }
    }

    /// Draws the list of `src` at half the size along the axes `halved`
    /// names over the half-size buffer (the parts `dirty`, the frame's
    /// changes on the screen, covers when the buffer holds the previous
    /// frame, else all of it; from a layout, the parts the layouts change)
    /// and shows it. `nearest`: the quads [`Quality::moving`] flags take
    /// the nearest texel (Q2). False when the surface did not show it.
    fn half_frame(
        &mut self,
        src: &HalfSource<'_>,
        dirty: &DirtyRects,
        force: bool,
        halved: Halved,
        nearest: bool,
    ) -> bool {
        let HalfSource {
            list,
            inside,
            border,
            window,
            ..
        } = *src;
        let whole = Rect::new(0, 0, self.width, self.height);
        let (w, h) = inside.map_or((self.width, self.height), |r| (r.w, r.h));
        let half = |v: i32, halved: bool| if halved { v / 2 } else { v };
        let (w, h) = (half(w, halved.x()), half(h, halved.y()));
        let screen = Rect::new(0, 0, w, h);
        let n = (w * h) as usize;
        let m = &mut self.motion;
        m.idle = 0;
        if m.buf.len() < n {
            m.buf = Buffer::new(n);
            m.valid = false;
        }
        if m.len != n || m.form != halved {
            // another shape: the buffer holds another picture
            m.len = n;
            m.form = halved;
            m.valid = false;
        }
        if m.border != border || m.window != window {
            // another frame (or none), another space: the buffer holds
            // another picture
            m.border = border;
            m.window = window;
            m.valid = false;
        }
        let mut rects = half_rects(src, dirty, m.valid && !force, halved, whole, screen);
        if rects.is_empty() {
            // nothing changed: the half-size frame on display stays
            self.last_swap = Swap::Unchanged;
            return true;
        }
        halve(list, &mut m.halved, inside, halved);
        self.frames += 1;
        // no mip level built by a half-size frame but the motion's
        // half-size copies, by the frames of a long motion that repaint
        // most of the screen (its targets, made on this thread, read the
        // flag; see `Target::built_mips` and `motion_mips`)
        BUILT_MIPS_ONLY.set(true);
        let age = m.since.map_or(std::time::Duration::ZERO, motion_mips::age);
        motion_mips::hold(!motion_mips::builds(m.halves, m.small == 0, age));
        m.halves = m.halves.saturating_add(1);
        motion_mips::take_changed();
        for &r in rects.rects() {
            prepare_frame(&m.halved, r, self.frames);
        }
        motion_mips::hold(false);
        // a copy built or dropped: what the frame would not repaint was
        // drawn from the image's other source, so all of it is repainted
        if motion_mips::take_changed() && rects.rects() != [screen] {
            rects = DirtyRects::default();
            rects.add(screen);
            prepare_frame(&m.halved, screen, self.frames);
        }
        // the still images' averages kept for the bands (computed here,
        // on this thread, when a texture repeats): 2x2 averages, for the
        // frames halved both ways only
        let both = halved == Halved::Both;
        if both {
            m.boxes.frame(&m.halved, rects.rects(), screen);
        }
        let bounds = rects.bounds();
        let pixels: u64 = rects.rects().iter().map(area).sum();
        let (rows, parallel) = (band_rows(w), parallel_pixels());
        #[cfg(test)]
        let (rows, parallel) = self.test_bands.unwrap_or((rows, parallel));
        let bases = [Base::Draw; DirtyRects::MAX];
        // (the job borrows the buffer until it is drawn)
        {
            let moving: &[bool] = if nearest { &m.quality.moving } else { &[] };
            let job = RenderJob::new(
                &m.halved,
                rects.rects(),
                &bases[..rects.rects().len()],
                Bands::new(
                    &mut m.buf[..n],
                    &mut [],
                    w,
                    bounds,
                    rows,
                    (&self.sources, both.then_some(&m.boxes)),
                )
                .motion(moving, halved == Halved::Columns),
            );
            if pixels >= parallel && self.helper.is_none() && !self.no_helper {
                self.helper = super::Helper::spawn();
                self.no_helper = self.helper.is_none();
            }
            match &mut self.helper {
                Some(helper) if pixels >= parallel => helper.run(&job, &mut self.cols),
                _ => job.run(&mut self.cols),
            }
            #[cfg(feature = "perf-stats")]
            {
                let area = (bounds.w as u64) * (bounds.h as u64);
                let drawn = job.drawn.load(std::sync::atomic::Ordering::Relaxed);
                let cleared = job.cleared.load(std::sync::atomic::Ordering::Relaxed);
                crate::core::perf_stats::software_frame(cleared, drawn, area);
            }
        }
        let place = HalfPlace {
            border,
            halved,
            window,
        };
        self.show_half((w, h), rects.rects(), place)
    }

    /// The end of a half-size frame of `w` x `h` pixels (shown as `place`
    /// says) that repainted `rects`: the video key's alpha, the halved list
    /// let go, the frame shown. False when the surface did not show it.
    fn show_half(&mut self, (w, h): (i32, i32), rects: &[Rect], place: HalfPlace) -> bool {
        let m = &mut self.motion;
        let n = m.len;
        if let Some(key) = m.halved.video_key() {
            key_alpha_into(
                &mut m.buf[..n],
                w,
                &m.halved,
                key,
                rects,
                &mut self.key_scratch,
                &mut self.cols,
                &mut self.key_verts,
            );
        }
        BUILT_MIPS_ONLY.set(false);
        // (the frame's textures are not held past it)
        m.halved.clear();
        let shown = self.surface.present_half(&m.buf[..n], w, h, rects, place);
        m.valid = shown;
        if shown {
            #[cfg(test)]
            {
                m.shown += 1;
            }
            self.last_swap = if self.surface.synced() {
                Swap::Synced
            } else {
                Swap::Presented
            };
        }
        shown
    }

    /// The frame of `src` at half the size both ways, drawn by the
    /// surface's rasterizer from its quads and shown (`raster`); false when
    /// a command or a texture keeps it from the rasterizer, or the surface
    /// did not show it (the CPU then draws it).
    ///
    /// `changed`: the frame's changes on the screen since the rasterizer's
    /// last frame, the one shown (`None`: unknown). The surface says what
    /// part of the frame its page misses ([`Surface::raster_area`]: these
    /// changes and the previous frame's, when the page holds the frame
    /// before it): only that part is translated and drawn, the commands
    /// clipped to it as a dirty rectangle's pixel loops clip them. A
    /// video playing in a view that moves elsewhere too (Hypermax-Plus-PixN's
    /// turned one and its animated pictures: 60 to 70 % of the half-size
    /// frame) no longer has the core draw the whole screen, nor the CPU
    /// compute the rows of every turned picture, for each of its pictures.
    fn raster_frame(&mut self, src: &HalfSource<'_>, changed: Option<&DirtyRects>) -> bool {
        let HalfSource {
            list,
            inside,
            border,
            window,
            ..
        } = *src;
        let (w, h) = inside.map_or((self.width, self.height), |r| (r.w, r.h));
        let (w, h) = (w / 2, h / 2);
        let place = HalfPlace {
            border,
            halved: Halved::Both,
            window,
        };
        let screen = Rect::new(0, 0, w, h);
        // (perf-stats builds: `MISTERSTATION_PERF_OFF=raster-area` draws
        // every frame whole, the board's comparison)
        #[cfg(feature = "perf-stats")]
        let changed = changed.filter(|_| !crate::core::perf_stats::off("raster-area"));
        let changed = changed.map(|dirty| {
            let whole = Rect::new(0, 0, self.width, self.height);
            half_rects(src, dirty, true, Halved::Both, whole, screen).bounds()
        });
        let area = self
            .surface
            .raster_area(changed, (w, h), place)
            .map_or(screen, |a| raster_area(a, screen));
        #[cfg(feature = "perf-stats")]
        {
            use crate::core::perf_stats::raster as pr;
            pr::add(&pr::AREA_PX, u64::from((area.w * area.h).unsigned_abs()));
            pr::add(
                &pr::CHANGED_PX,
                changed.map_or(0, |c| u64::from((c.w * c.h).unsigned_abs())),
            );
            pr::add(&pr::UNKNOWN, u64::from(changed.is_none()));
            pr::add(&pr::PARTIAL, u64::from(area != screen));
        }
        let m = &mut self.motion;
        m.idle = 0;
        #[cfg(feature = "perf-stats")]
        let timer = crate::core::perf_stats::phase_start();
        halve(list, &mut m.halved, inside, Halved::Both);
        #[cfg(feature = "perf-stats")]
        crate::core::perf_stats::phase_end(timer, crate::core::perf_stats::Phase::Halve);
        #[cfg(feature = "perf-stats")]
        let timer = crate::core::perf_stats::phase_start();
        let turned = self.surface.raster_turned();
        let translated = super::raster::translate_area(
            &m.halved,
            (w, h),
            area,
            &mut *self.surface,
            (&mut m.raster, &mut m.raster_rows),
            turned,
        );
        #[cfg(feature = "perf-stats")]
        crate::core::perf_stats::phase_end(timer, crate::core::perf_stats::Phase::Translate);
        // (the frame's textures are not held past it)
        m.halved.clear();
        if let Err(why) = translated {
            log::trace!("Software renderer: a motion frame left to the CPU ({why:?})");
            m.raster_refusal.get_or_insert(why);
            return false;
        }
        let mut frame = super::raster::frame(&m.raster, &m.raster_rows, w, h);
        frame.area = area;
        #[cfg(feature = "perf-stats")]
        let timer = crate::core::perf_stats::phase_start();
        let shown = self.surface.present_half_raster(&frame, place);
        #[cfg(feature = "perf-stats")]
        crate::core::perf_stats::phase_end(timer, crate::core::perf_stats::Phase::Present);
        if !shown {
            return false;
        }
        self.frames += 1;
        // (the frame log's line of a presented frame: no pixel drawn by
        // the CPU)
        #[cfg(feature = "perf-stats")]
        crate::core::perf_stats::software_frame(
            0,
            0,
            u64::from(w.unsigned_abs() * h.unsigned_abs()),
        );
        // the half-size buffer no longer holds the frame shown
        let m = &mut self.motion;
        m.valid = false;
        m.border = border;
        m.window = window;
        self.last_swap = if self.surface.synced() {
            Swap::Synced
        } else {
            Swap::Presented
        };
        true
    }

    /// Before the frame on display is read back (`shown`: its list): a
    /// half-size frame on display, or a full-size one with nearest texels
    /// (Q2), is drawn again at the full size into the frame, not shown
    /// (the display keeps the frame of the motion until the motion stops).
    pub(super) fn full_size_for_capture(&mut self, shown: &DisplayList) {
        // (the full-size frame holds the list shown, exactly)
        if self.frame_is_prev && !self.motion.quality.degraded {
            return;
        }
        let surface = std::mem::replace(&mut self.surface, Box::new(NoSurface));
        let swap = self.last_swap;
        self.motion.capturing = true;
        self.render_list(shown, &DisplayList::new(), true);
        self.motion.capturing = false;
        self.motion.quality.degraded = false;
        self.last_swap = swap;
        self.surface = surface;
    }

    /// Tests: half-size frames shown so far, and whether one is on
    /// display.
    #[cfg(test)]
    pub(super) fn half_frames_shown(&self) -> (u32, bool) {
        (self.motion.shown, self.motion.active)
    }

    /// Tests: the half-size buffer.
    #[cfg(test)]
    pub(super) fn half_frame_pixels(&self) -> &[u32] {
        &self.motion.buf[..self.motion.len]
    }

    /// Tests: the still images' kept averages.
    #[cfg(test)]
    pub(super) fn box_cache(&mut self) -> &mut BoxCache {
        &mut self.motion.boxes
    }
}

#[cfg(test)]
mod tests;
