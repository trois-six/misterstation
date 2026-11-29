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
//!   pixel), without building a mip level: the deepest level already
//!   built up to the one wanted, the base level when none is, with the
//!   bilinear filter (at an image's 1080p size, the 2x2 average of the
//!   texels under each half-size pixel). Motion frames so add no memory
//!   to the textures (`MaxVRAM`), and none outlives the motion. These
//!   frames are not ES's pixels (softer text and edges while they move):
//!   a deviation the owner accepted for frames in motion only.
//! * **When.** [`Motion`]: from the second frame in a row whose dirty
//!   area covers at least half the screen ([`ENTER`]). The motion ends
//!   (the next frame is a normal 1080p repaint of the whole screen) when
//!   [`CALM`] frames in a row repaint less than a quarter of it
//!   ([`STAY`]: it stopped), or when none of the last [`SPAN`] frames
//!   reached half of it (an animation of a quarter to a half of the
//!   screen going on after a slide is drawn at 1080p again). A list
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
//!
//! **Free when unused.** Without a surface that shows half-size frames,
//! one call and a branch per frame (on the menu core the surface's answer
//! also takes the compositor's lock once). The 960x540 buffer (2 MB) and
//! the halved list are allocated by the first half-size frame, reused by
//! the next ones (no allocation per frame), and freed after
//! [`layer_cache::IDLE_FRAMES`] rendered frames without one; the halved
//! list holds the frame's textures only while it is drawn.

use super::blocks::Buffer;
use super::{
    BUILT_MIPS_ONLY, Bands, Base, BoxCache, DirtyRects, DisplayList, FrameBorder, ListCmd, Rect,
    RenderJob, SoftwareBackend, Surface, Swap, Vertex, area, band_rows, key_alpha_into,
    layer_cache, parallel_pixels, prepare_frame,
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
    /// Drawn at half the size and shown scaled 2x.
    Half,
    /// The motion stopped: the whole screen is drawn at the full size.
    Leave,
}

/// The half-size frames' state across frames (see the module
/// documentation).
#[derive(Default)]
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
    /// The frame around the screen that `buf` was drawn without (the
    /// surface shows it at the full size, see [`halve`]); `buf` is the
    /// half-size screen inside it, or the whole screen without one.
    border: Option<FrameBorder>,
    /// A capture is drawing the shown list at the full size
    /// ([`SoftwareBackend::full_size_for_capture`]): the frame is drawn
    /// as is, the state left alone.
    pub(super) capturing: bool,
    /// Rendered frames since the last half-size one (the buffers are
    /// freed after [`layer_cache::IDLE_FRAMES`]).
    idle: u32,
    /// The half-size frame (`width / 2` x `height / 2`), empty when unused.
    buf: Buffer,
    /// The frame's list with its coordinates halved, emptied after each
    /// frame (it holds references to the frame's textures).
    halved: DisplayList,
    /// The 2x2 averages of the still images, kept while the motion lasts
    /// (empty when unused).
    boxes: BoxCache,
    /// Half-size frames shown since the motion started (logged when it
    /// stops).
    run: u32,
    /// Tests: half-size frames presented.
    #[cfg(test)]
    shown: u32,
}

impl Motion {
    /// The plan of a frame repainting `dirty` pixels of a `screen`-pixel
    /// screen; `eligible`: the surface can show a half-size frame now. A
    /// motion has no time limit: a full-screen animation that never stops
    /// is drawn at half the size for as long as it runs (the owner's
    /// decision).
    fn plan(&mut self, dirty: u64, screen: u64, eligible: bool) -> Plan {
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
            self.halved = DisplayList::new();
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

/// A clip rectangle at half the size ([`half_range`] each way).
fn half_clip(r: Rect) -> Rect {
    let (x0, x1) = half_range(r.x, r.x + r.w);
    let (y0, y1) = half_range(r.y, r.y + r.h);
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// A conservative area at half the size: every half-size pixel a
/// primitive inside `r` may draw (`r` rounded outwards).
fn half_bounds(r: Rect) -> Rect {
    if r.is_empty() {
        return Rect::default();
    }
    let (x0, y0) = (r.x >> 1, r.y >> 1);
    let (x1, y1) = ((r.x + r.w + 1) >> 1, (r.y + r.h + 1) >> 1);
    Rect::new(x0, y0, x1 - x0, y1 - y0)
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
#[allow(clippy::cast_precision_loss)] // (screen coordinates: far below 2^24)
fn halve(src: &DisplayList, dst: &mut DisplayList, inside: Option<Rect>) {
    dst.cmds.clear();
    dst.verts.clear();
    dst.video_key = None;
    let (ox, oy) = inside.map_or((0, 0), |r| (r.x, r.y));
    let (fx, fy) = (ox as f32, oy as f32);
    dst.verts.extend(src.verts.iter().map(|v| Vertex {
        pos: Vec2::new((v.pos.x - fx) * 0.5, (v.pos.y - fy) * 0.5),
        ..*v
    }));
    dst.cmds.extend(src.cmds.iter().map(|c| {
        let clip = half_clip(relative(c.clip, inside));
        ListCmd {
            kind: c.kind,
            verts: c.verts,
            texture: c.texture.clone(),
            tex_version: c.tex_version,
            src: c.src,
            dst: c.dst,
            clip,
            bounds: half_bounds(relative(c.bounds, inside)).intersect(&clip),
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

/// A surface that shows nothing: a capture's 1080p repaint.
struct NoSurface;

impl Surface for NoSurface {
    fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
}

impl SoftwareBackend {
    /// The motion rule's part of a frame (`dirty`: what it repaints,
    /// `force`: the display can't be trusted). A half-size frame is drawn
    /// and shown here (`dirty` emptied: nothing left to draw at the full
    /// size): returns true, and the caller marks the full-size frame
    /// stale (`frame_is_prev`), so that the full-size frame that ends
    /// the motion repaints the whole screen. False: the frame is drawn
    /// at the full size (the motion stopped, the surface did not take the
    /// half-size frame, or no motion).
    pub(super) fn motion_frame(
        &mut self,
        list: &DisplayList,
        dirty: &mut DirtyRects,
        force: bool,
    ) -> bool {
        if self.motion.capturing {
            // (the state stays that of the frames shown)
            return false;
        }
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
            return false;
        }
        let screen = area(&Rect::new(0, 0, self.width, self.height));
        // (a bottom image moving in the FPGA's layer moves the screen)
        let pixels: u64 = if self.background_moves() {
            screen
        } else {
            dirty.rects().iter().map(area).sum()
        };
        let plan = self.motion.plan(pixels, screen, eligible);
        if plan == Plan::Half && self.half_frame(list, dirty, force) {
            *dirty = DirtyRects::default();
            // the motion goes on: the next frames must come, whatever the
            // power saver's mode, until its 1080p frame
            power_saver::wake_in(0);
            frame_elision::request();
            return true;
        }
        if plan == Plan::Full {
            self.motion.full_frame();
            return false;
        }
        // the motion stopped, or the surface could not show the frame:
        // drawn at the full size, the whole screen after a half-size frame
        // (`frame_is_prev`; a declined frame is tried again after two more
        // large frames, not on every frame)
        if self.motion.run > 0 {
            log::debug!(
                "Software renderer: {} frames of motion at half the size, then the whole screen",
                std::mem::take(&mut self.motion.run)
            );
        }
        self.motion.active = false;
        self.motion.large = 0;
        self.motion.full_frame();
        false
    }

    /// The frame around the screen that a half-size frame of `list` leaves
    /// to the surface (when the list has one the surface can show), and
    /// the screen inside it, which the half-size frame is of.
    fn half_inside(&self, list: &DisplayList) -> (Option<FrameBorder>, Option<Rect>) {
        let border = list.frame_border().filter(|edge| {
            self.surface.half_border() && border_fits(edge, self.width, self.height)
        });
        let inside = border.map(|edge| {
            Rect::new(
                edge.left,
                edge.top,
                self.width - edge.left - edge.right,
                self.height - edge.top - edge.bottom,
            )
        });
        (border, inside)
    }

    /// Draws `list` at half the size over the half-size buffer (the parts
    /// `dirty` covers when the buffer holds the previous frame, else all
    /// of it) and shows it. False when the surface did not show it.
    fn half_frame(&mut self, list: &DisplayList, dirty: &DirtyRects, force: bool) -> bool {
        let (border, inside) = self.half_inside(list);
        let (w, h) = inside.map_or((self.width, self.height), |r| (r.w, r.h));
        let (w, h) = (w / 2, h / 2);
        let screen = Rect::new(0, 0, w, h);
        let m = &mut self.motion;
        m.idle = 0;
        if m.buf.len() != (w * h) as usize {
            m.buf = Buffer::new((w * h) as usize);
            m.valid = false;
        }
        if m.border != border {
            // another frame (or none): the buffer holds another picture
            m.border = border;
            m.valid = false;
        }
        let mut rects = DirtyRects::default();
        if m.valid && !force {
            for &changed in dirty.rects() {
                rects.add(half_bounds(relative(changed, inside)).intersect(&screen));
            }
        } else {
            rects.add(screen);
        }
        if rects.is_empty() {
            // nothing changed: the half-size frame on display stays
            self.last_swap = Swap::Unchanged;
            return true;
        }
        halve(list, &mut m.halved, inside);
        self.frames += 1;
        // no mip level built by a half-size frame (its targets, made on
        // this thread, read the flag; see `Target::built_mips`)
        BUILT_MIPS_ONLY.set(true);
        for &r in rects.rects() {
            prepare_frame(&m.halved, r, self.frames);
        }
        // the still images' averages kept for the bands (computed here,
        // on this thread, when a texture repeats)
        m.boxes.frame(&m.halved, rects.rects(), screen);
        let bounds = rects.bounds();
        let pixels: u64 = rects.rects().iter().map(area).sum();
        let (rows, parallel) = (band_rows(w), parallel_pixels());
        #[cfg(test)]
        let (rows, parallel) = self.test_bands.unwrap_or((rows, parallel));
        let bases = [Base::Draw; DirtyRects::MAX];
        // (the job borrows the buffer until it is drawn)
        {
            let job = RenderJob::new(
                &m.halved,
                rects.rects(),
                &bases[..rects.rects().len()],
                Bands::new(
                    &mut m.buf,
                    &mut [],
                    w,
                    bounds,
                    rows,
                    (&self.sources, Some(&m.boxes)),
                ),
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
        if let Some(key) = m.halved.video_key() {
            key_alpha_into(
                &mut m.buf,
                w,
                &m.halved,
                key,
                rects.rects(),
                &mut self.key_scratch,
                &mut self.cols,
                &mut self.key_verts,
            );
        }
        BUILT_MIPS_ONLY.set(false);
        // (the frame's textures are not held past it)
        m.halved.clear();
        let shown = self
            .surface
            .present_half(&m.buf, w, h, rects.rects(), border);
        m.valid = shown;
        if shown {
            m.run += 1;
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

    /// Before the frame on display is read back (`shown`: its list): a
    /// half-size frame on display is drawn again at the full size into
    /// the frame, not shown (the display keeps the half-size frame until
    /// the motion stops).
    pub(super) fn full_size_for_capture(&mut self, shown: &DisplayList) {
        // (the full-size frame holds the list shown)
        if self.frame_is_prev {
            return;
        }
        let surface = std::mem::replace(&mut self.surface, Box::new(NoSurface));
        let swap = self.last_swap;
        self.motion.capturing = true;
        self.render_list(shown, &DisplayList::new(), true);
        self.motion.capturing = false;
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
        &self.motion.buf
    }

    /// Tests: the still images' kept averages.
    #[cfg(test)]
    pub(super) fn box_cache(&mut self) -> &mut BoxCache {
        &mut self.motion.boxes
    }
}

#[cfg(test)]
mod tests;
