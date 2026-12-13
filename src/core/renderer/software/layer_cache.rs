//! The layer cache of the software renderer (MiSTerStation, not in ES).
//!
//! While something moves over a still picture (a video playing over a
//! theme's background, a list scrolling, a carousel moving over a static
//! background, a menu opening over a view), every frame repaints the
//! moving area: the layers under the moving element are drawn again, the
//! same pixels each time. When those layers are expensive (scaled or
//! filtered images, several blended layers), the cache keeps what they
//! draw: one frame-sized buffer holding the composition of the first
//! `len` commands of the display list over black, in a few rectangles of
//! the screen. A later frame whose first `len` commands are the same
//! copies those pixels instead of drawing the commands again, then draws
//! the rest of the list over them.
//!
//! **Same pixels.** A dirty area's repaint draws the list's commands in
//! order over black (see [`repaint`](super::repaint)); a pixel's value
//! after the first `len` commands depends only on them. The cache holds
//! exactly that value for each pixel of its rectangles, saved by the
//! repaint itself when it reached command `len` (the pixels no command
//! drew yet cleared first, as they would be). It is valid as long as every
//! frame's first `len` commands are those of the frame that saved it:
//! [`diff_rects`](super::diff_rects) compares each frame's commands with
//! the previous frame's (bit for bit, texture object and version
//! included: what the dirty rectangles already rely on), and a common
//! prefix shorter than `len` (or a forced repaint) drops the cache. By
//! induction, the first `len` commands are those it was saved from.
//!
//! **Only where it pays.** A cache is started on the second frame in a row
//! that repaints a large area (an animation), with the commands the two
//! frames kept from the frame before them, if they draw more than a
//! plain background there. The first frame that copies is timed against
//! the frame that saved: if copying the pixels (a read of memory the CPU
//! no longer has in its caches) costs as much as drawing the layers, the
//! cache is dropped and not tried again for that prefix.
//!
//! **Bounded and free when unused.** One buffer of the frame's size at
//! most (8 MB at 1920x1080, 2 MB at 960x540), allocated by the first frame
//! that saves into it, freed once [`IDLE_FRAMES`] frames neither copied
//! from it nor saved into it (the frames the main loop still renders
//! after an animation stops) *and* [`KEEP`] passed since the last frame
//! that did, or as soon as the layers under the animation change.
//!
//! **Kept between the steps of a list.** A buffer of that size is not
//! free to make: the DE10-Nano build's `calloc` (zig's libc) writes every
//! byte of a fresh block, 2,000 page faults that took 40-65 ms of the main
//! thread on the board (the frames of a game list scrolling that made one
//! had 40-48 ms of main thread time outside the pixel loops, against 0-4 ms
//! for the others, on every theme measured). A list scrolling at ES's slow
//! tiers (a step every 500 then 114 ms) or a menu walked one key at a time
//! stops drawing for more than [`IDLE_FRAMES`] frames between two moves,
//! so each move made the buffer again. Kept for [`KEEP`], the buffer *and
//! what it holds* (the layers are still those of every frame since, by the
//! rule above) serve the next move, which copies the layers instead of
//! drawing them and saving them. The peak of memory is the same (the
//! buffer existed during the animation); it stays resident for [`KEEP`]
//! after it, which the main loop's frames end (it renders at least every
//! `SAFETY_MS` milliseconds, see `frame_elision`). The buffer itself is
//! a mapping of its own ([`Buffer`], `blocks`): not written by `calloc`,
//! given back to a small pool when freed and taken again by the next
//! cache, populated ahead by the helper thread when none is at hand.

use super::blocks::Buffer;
use super::{Base, DisplayList, ListCmd, Rect, area};
use std::time::{Duration, Instant};

/// Rectangles the cache holds at most (a few moving elements); a new one
/// replaces the oldest.
const MAX_RECTS: usize = 8;

/// Pieces a frame's repaint is cut into at most ([`Pieces`]): a few per
/// dirty rectangle.
pub(super) const MAX_PIECES: usize = 32;

/// Pixels copied from the cache before the copies are timed against the
/// saves.
const TIMED_PIXELS: u64 = 128 * 1024;

/// The work of the cached layers over a dirty rectangle below which it is
/// drawn, in pixels of one plain layer (a scaled or filtered image counts
/// as two, see [`LayerCache::worth`]): copying saves too little to matter
/// (a cursor, a few glyphs over a background). A large rectangle (32K
/// pixels) needs more than 1.25 layers under it; a smaller one more
/// layers, as the logo pulsing over a theme's two filtered full-screen
/// pictures (Alekfull-ARTFLIX's system view: 16,000 pixels under four
/// layers' worth, the commands copied instead of drawn on every frame).
const MIN_WORK: f64 = 1.25 * (32 * 1024) as f64;

/// Frames rendered without using the cache before it may be freed.
pub(super) const IDLE_FRAMES: u32 = 4;

/// Time since the cache was last used before it may be freed: covers the
/// pauses between the steps of a list scrolling at ES's slow tiers (500 and
/// 114 ms), and a key pressed again after a look at the screen.
pub(super) const KEEP: Duration = Duration::from_secs(2);

/// Frames without a repaint between two repaints that still make an
/// animation (a 24 or 30 frames per second video on a 60 Hz display skips
/// one or two).
const ANIMATION_GAP: u32 = 3;

/// The cache's state across frames; see the module documentation.
#[derive(Default)]
pub(super) struct LayerCache {
    /// The pixels, laid out as the frame; empty when unused.
    px: Buffer,
    /// The commands whose composition it holds (0: none).
    len: usize,
    /// The rectangles of `px` that hold it, oldest first.
    valid: [Rect; MAX_RECTS],
    n_valid: usize,
    /// The common prefix of the last frame that repainted something, and
    /// the frames rendered since.
    last_prefix: usize,
    since_repaint: u32,
    /// A prefix length found not worth caching (0: none), until the
    /// commands under it change.
    rejected: usize,
    /// The saves and copies of this cache, timed.
    timing: Timing,
    /// Frames rendered without a copy from the cache.
    idle: u32,
    /// When a frame last copied from the cache or saved into it (`None`:
    /// never, or since the buffer was freed).
    last_use: Option<Instant>,
    /// Tests: try every prefix (no area or cost rule) and never reject.
    #[cfg(test)]
    pub(super) force: bool,
    /// Tests: [`KEEP`] replaced.
    #[cfg(test)]
    pub(super) keep: Option<Duration>,
    /// Tests: the rectangles copied from the cache and saved into it.
    #[cfg(test)]
    pub(super) copies: u64,
    #[cfg(test)]
    pub(super) saves: u64,
}

impl LayerCache {
    /// Bytes held (the tests).
    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.px.len() * 4
    }

    /// Where the buffer is (the tests: the same block, not made again).
    #[cfg(test)]
    pub(super) fn ptr(&self) -> *const u32 {
        self.px.as_ptr()
    }

    /// Whether the cache holds its buffer.
    pub(super) fn holds_buffer(&self) -> bool {
        !self.px.is_empty()
    }

    /// Drops the cached pixels' meaning (the buffer is kept until idle).
    fn invalidate(&mut self) {
        self.len = 0;
        self.n_valid = 0;
        self.timing = Timing::default();
    }

    /// Frees the buffer.
    fn free(&mut self) {
        if !self.px.is_empty() {
            log::debug!(
                "Layer cache: freed ({} layers; {} pixels saved, {} copied)",
                self.len,
                self.timing.saved,
                self.timing.copied
            );
        }
        self.invalidate();
        self.px = Buffer::default();
        self.last_use = None;
    }

    /// Whether [`KEEP`] passed since the cache was last used.
    fn kept_long_enough(&self) -> bool {
        #[cfg(test)]
        let keep = self.keep.unwrap_or(KEEP);
        #[cfg(not(test))]
        let keep = KEEP;
        self.last_use.is_none_or(|t| t.elapsed() >= keep)
    }

    /// A frame rendered without a copy from the cache.
    fn idle_frame(&mut self) {
        self.idle = self.idle.saturating_add(1);
        if self.idle >= IDLE_FRAMES && !self.px.is_empty() && self.kept_long_enough() {
            self.free();
        }
    }

    /// Splits `r` into the parts the cache holds (`Copy`) and the rest
    /// (`Capture`), added to `out`; false (and `out` as it was) when that
    /// takes too many pieces. Overlapping `Copy` pieces are fine: each
    /// repaints its pixels from the cache.
    fn split(&self, r: &Rect, out: &mut Pieces) -> bool {
        let start = out.len;
        // inside: the part of `r` in each cached rectangle
        for v in &self.valid[..self.n_valid] {
            let inside = r.intersect(v);
            if !inside.is_empty() && !out.push(inside, Base::Copy(self.len)) {
                out.len = start;
                return false;
            }
        }
        // outside: `r` minus each cached rectangle in turn
        let mut rest = [Rect::default(); MAX_PIECES];
        let mut n = 1;
        rest[0] = *r;
        for v in &self.valid[..self.n_valid] {
            let mut next = [Rect::default(); MAX_PIECES];
            let mut m = 0;
            for p in &rest[..n] {
                for piece in subtract(p, v) {
                    if piece.is_empty() {
                        continue;
                    }
                    if m == next.len() {
                        out.len = start;
                        return false;
                    }
                    next[m] = piece;
                    m += 1;
                }
            }
            rest = next;
            n = m;
        }
        for p in &rest[..n] {
            if !out.push(*p, Base::Capture(self.len)) {
                out.len = start;
                return false;
            }
        }
        true
    }

    /// Adds `r` to the cached rectangles, merged with one whose union with
    /// it is a rectangle (the same element moved along an axis).
    fn add(&mut self, r: Rect) {
        let mut r = r;
        let mut i = 0;
        while i < self.n_valid {
            let v = self.valid[i];
            let u = v.union(&r);
            if area(&u) + area(&v.intersect(&r)) == area(&v) + area(&r) {
                // exactly their union: replace both
                r = u;
                self.valid.copy_within(i + 1..self.n_valid, i);
                self.n_valid -= 1;
                i = 0;
            } else {
                i += 1;
            }
        }
        if self.n_valid == MAX_RECTS {
            self.valid.copy_within(1.., 0);
            self.n_valid -= 1;
        }
        self.valid[self.n_valid] = r;
        self.n_valid += 1;
    }

    /// Plans a frame's repaint: the dirty rectangles `rects` become the
    /// `out` pieces, each with what it does with the cache, and returns
    /// the cache's pixels (empty when no piece uses them). `prefix` is the
    /// frame's common prefix with the previous one (`None`: a forced
    /// repaint, the previous frame says nothing); `pixels` the frame's
    /// size in pixels.
    pub(super) fn plan(
        &mut self,
        list: &DisplayList,
        prefix: Option<usize>,
        rects: &[Rect],
        out: &mut Pieces,
        pixels: usize,
    ) -> &mut [u32] {
        out.len = 0;
        let draw_all = |out: &mut Pieces| {
            out.len = 0;
            for r in rects {
                out.push(*r, Base::Draw);
            }
        };
        let Some(prefix) = prefix else {
            self.invalidate();
            self.rejected = 0;
            self.last_prefix = 0;
            self.idle_frame();
            draw_all(out);
            return &mut [];
        };
        if prefix < self.len {
            // a cached layer changed
            self.invalidate();
        }
        if prefix < self.rejected {
            self.rejected = 0;
        }
        if rects.is_empty() {
            self.since_repaint = self.since_repaint.saturating_add(1);
            self.idle_frame();
            return &mut [];
        }
        let candidate = if self.len > 0 {
            self.len
        } else if self.since_repaint <= ANIMATION_GAP {
            // the commands the last two repainting frames kept
            prefix.min(self.last_prefix)
        } else {
            0
        };
        self.last_prefix = prefix;
        self.since_repaint = 0;
        if candidate == 0 || candidate == self.rejected {
            self.idle_frame();
            draw_all(out);
            return &mut [];
        }
        if self.len == 0 {
            // a new cache: nothing held yet
            self.len = candidate;
            self.n_valid = 0;
            self.timing = Timing::default();
        }
        for (i, r) in rects.iter().enumerate() {
            // room is left for the next rectangles, drawn if need be
            let reserve = rects.len() - i - 1;
            let start = out.len;
            let planned = self.worth(list, self.len, r)
                && self.split(r, out)
                && out.len + reserve <= MAX_PIECES;
            if !planned {
                out.len = start;
                out.push(*r, Base::Draw);
            }
        }
        let pieces = &out.bases[..out.len];
        // a frame saving into the cache uses it too: an animation whose
        // repaints come a few frames apart (a box shown every third frame)
        // saves on one and copies on the next, and counting the saves as
        // idle freed the buffer between the two, allocated again by the
        // next save
        if pieces
            .iter()
            .any(|b| matches!(b, Base::Copy(_) | Base::Capture(_)))
        {
            self.idle = 0;
            self.last_use = Some(Instant::now());
        } else {
            self.idle_frame();
        }
        if pieces.iter().all(|b| *b == Base::Draw) {
            if self.n_valid == 0 {
                // (nothing saved: no cache)
                self.len = 0;
            }
            return &mut [];
        }
        if self.px.len() != pixels {
            log::debug!("Layer cache: the first {} layers", self.len);
            self.px = Buffer::new(pixels);
        }
        &mut self.px
    }

    /// Whether caching the first `n` commands of `list` over `r` may pay:
    /// they draw more than one plain layer there (a solid color, an image
    /// drawn at its size, a tiled pattern), which a copy would not beat,
    /// and enough of them over the area ([`MIN_WORK`]): a large area under
    /// a few layers, or a small one under many or filtered ones.
    fn worth(&self, list: &DisplayList, n: usize, r: &Rect) -> bool {
        #[cfg(test)]
        if self.force {
            return true;
        }
        let pixels = area(r);
        if pixels == 0 {
            return false;
        }
        // (perf-stats builds: `MISTERSTATION_PERF_OFF=small-layers` keeps
        // the rule before, 32K pixels at least: the board's comparison)
        #[cfg(feature = "perf-stats")]
        if pixels < 32 * 1024 && crate::core::perf_stats::off("small-layers") {
            return false;
        }
        // the layers' work over `r`, in pixels of one plain layer; a scaled
        // or filtered image counts as two
        let mut work = 0.0;
        for (cmd, verts) in list.iter().take(n) {
            let drawn = cmd.bounds.intersect(&cmd.clip).intersect(r);
            if drawn.is_empty() {
                continue;
            }
            let weight = if scaled(cmd, verts) { 2.0 } else { 1.0 };
            work += weight * area(&drawn) as f64;
        }
        // (more than 1.25 layers over the area)
        work > 1.25 * pixels as f64 && work >= MIN_WORK
    }

    /// Records what a frame planned with [`plan`](Self::plan) did: the
    /// pieces saved join the cache; once enough pixels were copied, the
    /// copies are timed against the saves (`capture_ns`, `copy_ns`: the
    /// time the bands spent drawing the cached layers where they saved
    /// them, and copying them), and the cache is dropped for this prefix
    /// if copying is not faster.
    pub(super) fn done(&mut self, out: &Pieces, capture_ns: u64, copy_ns: u64) {
        for (r, base) in out.rects[..out.len].iter().zip(&out.bases[..out.len]) {
            match base {
                Base::Draw | Base::Over(_) => {}
                Base::Capture(_) => {
                    self.timing.saved += area(r);
                    self.add(*r);
                }
                Base::Copy(_) => self.timing.copied += area(r),
            }
            #[cfg(test)]
            match base {
                Base::Draw | Base::Over(_) => {}
                Base::Capture(_) => self.saves += 1,
                Base::Copy(_) => self.copies += 1,
            }
        }
        let t = &mut self.timing;
        t.capture_ns += capture_ns;
        t.copy_ns += copy_ns;
        if t.decided || t.copied < TIMED_PIXELS || t.saved == 0 {
            return;
        }
        t.decided = true;
        let draw = t.capture_ns as f64 / t.saved as f64;
        let copy = t.copy_ns as f64 / t.copied as f64;
        #[cfg(test)]
        if self.force {
            return;
        }
        if copy >= draw {
            log::debug!(
                "Layer cache: copying ({copy:.2} ns/pixel) is not faster than drawing the {} \
                 layers ({draw:.2} ns/pixel)",
                self.len
            );
            self.rejected = self.len;
            self.free();
        }
    }
}

/// The pieces a frame repaints ([`LayerCache::plan`]), each with what it
/// does with the cache, then the parts drawn over the frame
/// ([`super::appended`], [`Base::Over`]). On the stack.
pub(super) struct Pieces {
    pub(super) rects: [Rect; PIECES],
    pub(super) bases: [Base; PIECES],
    pub(super) len: usize,
}

/// [`MAX_PIECES`] planned, and the parts drawn over the frame.
const PIECES: usize = MAX_PIECES + super::appended::MAX_OVER;

impl Default for Pieces {
    fn default() -> Self {
        Self {
            rects: [Rect::default(); PIECES],
            bases: [Base::Draw; PIECES],
            len: 0,
        }
    }
}

impl Pieces {
    /// Adds a piece; false when [`MAX_PIECES`] are planned.
    fn push(&mut self, r: Rect, base: Base) -> bool {
        if self.len >= MAX_PIECES {
            return false;
        }
        self.rects[self.len] = r;
        self.bases[self.len] = base;
        self.len += 1;
        true
    }

    /// Adds a part drawn over the frame, after the planned pieces (room
    /// is kept for [`super::appended::MAX_OVER`] of them).
    pub(super) fn push_over(&mut self, r: Rect, prefix: usize) {
        self.rects[self.len] = r;
        self.bases[self.len] = Base::Over(prefix);
        self.len += 1;
    }

    pub(super) fn rects(&self) -> &[Rect] {
        &self.rects[..self.len]
    }

    pub(super) fn bases(&self) -> &[Base] {
        &self.bases[..self.len]
    }
}

/// The saves and copies of the current cache, timed.
#[derive(Debug, Default, Clone, Copy)]
struct Timing {
    saved: u64,
    copied: u64,
    capture_ns: u64,
    copy_ns: u64,
    /// The comparison was made.
    decided: bool,
}

/// Whether the quads of `cmd` sample their texture scaled (one texel per
/// pixel neither way) or filtered (`smooth`): more work per pixel than a
/// copy of the texels.
fn scaled(cmd: &ListCmd, verts: &[super::Vertex]) -> bool {
    let Some(tex) = &cmd.texture else {
        return false;
    };
    if cmd.smooth {
        return true;
    }
    let [a, b, c, ..] = verts else {
        return false;
    };
    let du = (c.tex.x - a.tex.x) * tex.full_width() as f32;
    let dx = c.pos.x - a.pos.x;
    let dv = (b.tex.y - a.tex.y) * tex.full_height() as f32;
    let dy = b.pos.y - a.pos.y;
    du.abs() != dx.abs() || dv.abs() != dy.abs()
}

/// The parts of `p` outside `v`: up to four rectangles (empty ones
/// included).
pub(super) fn subtract(p: &Rect, v: &Rect) -> [Rect; 4] {
    let o = p.intersect(v);
    if o.is_empty() {
        return [*p, Rect::default(), Rect::default(), Rect::default()];
    }
    let (right, bottom) = (o.x + o.w, o.y + o.h);
    [
        Rect::new(p.x, p.y, p.w, o.y - p.y),
        Rect::new(p.x, bottom, p.w, p.y + p.h - bottom),
        Rect::new(p.x, o.y, o.x - p.x, o.h),
        Rect::new(right, o.y, p.x + p.w - right, o.h),
    ]
}
