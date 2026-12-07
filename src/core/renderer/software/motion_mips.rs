//! Half-size copies of the images a motion's half-size frames minify
//! (MiSTerStation, not in ES; the owner's decision of 2026-12-05,
//! "Quality while the screen moves", which extends the quality ladder's
//! motion-only deviations, see [`super::ladder`] and [`super::half`]).
//!
//! A half-size frame of a motion (960x540, or 960x1080 and 1920x540 at the
//! ladder's Q1) samples every image at twice the texels per pixel of the
//! full-size frame: an image drawn at its size or smaller at 1080p is read
//! at two texels per pixel or more, which the bilinear filter does with
//! four texel reads and a filter per pixel (40 to 100 ns a pixel on the
//! DE10-Nano where its 16-texel windows overflow). A cross-theme sweep
//! (2026-12-05) found 61 % of the carousel's pixel-loop time in images a
//! 960x540 frame reads at 1.8 texels per pixel or more.
//!
//! **The rule.** In a half-size motion frame, an axis-aligned image
//! sampled at [`MIN_FOOTPRINT`] texels per pixel or more along both axes
//! (the image's own texels, as the mip levels count them) samples a
//! 2x2-averaged copy of its texture with the nearest texel: its mip level
//! 1 (`Texture::mip_for`'s chain, built by the same code, the same texels
//! a full-size frame minifying the image by two samples), or, from four
//! texels per pixel along both axes on, the deeper level of the smaller
//! footprint (as a full-size frame picks it from the larger: no axis
//! drawn from fewer than 0.9 texels per pixel). One read per pixel
//! instead of four and a filter. Both axes: in a frame halved along one
//! axis (Q1), an image drawn at its size is read at two texels per pixel
//! along that axis and one along the other, and keeps the 2x1 box filter
//! (a copy would halve the axis Q1 keeps). Where the copy is read at one
//! texel per pixel on its texel edges (an image at its size starting on
//! an odd pixel), the samples move a quarter of a texel ([`on_edges`]).
//! Turned quads and triangles keep their own path (they sample the
//! levels built, as before).
//!
//! **The threshold, 1.8.** From the footprint, not from a theme:
//! between 1.8 and 2 texels per pixel the copy is drawn at 0.9 to 1 texel
//! per pixel, magnified by at most 11 % (a column or row in nine drawn
//! twice), in place of four texel reads and a filter per pixel; below 1.8
//! the copy would lose more than a tenth of the image's resolution. art-book-next's
//! system arts (454x1080 drawn 502 pixels wide at 1080p: 1.81 texels per
//! half-size pixel across, 2 down) qualify.
//!
//! **Made when needed, kept while the motion lasts.** The prepare pass of
//! a half-size frame ([`super::prepare`]) builds the copy of an image it
//! draws by the rule ([`want`]; once: the following frames read it),
//! only in a frame of a long motion ([`builds`]; [`hold`] otherwise): a
//! half-size frame after the first, of a motion that has lasted
//! [`BUILD_AFTER`] (0.6 s), that repaints most of the screen (the motion
//! still in full swing). A copy is paid by the frames that read it: one
//! step of a carousel tapped once (ES's 500 ms slide) is over before its
//! copies would pay for themselves (on the DE10-Nano, art-book-next's
//! seven arts take about 80 ms to copy, in the tap's second half-size
//! frame, and its three or four frames left save about 20 ms), while a
//! key held moves on past 0.5 s (the lists' and the carousel's first
//! repeat) and reads the copies for as long as it is held. A frame that
//! built or dropped a copy is repainted whole ([`take_changed`]): an
//! image is never drawn from its texels in one part of the half-size
//! frame and from its copy in another. The copies are freed when the
//! motion ends ([`free`], from `half`), except the levels a full-size
//! frame sampled meanwhile (those are a full-size frame's mip levels, kept
//! as before until the texels change). A texture updated (an animation, a
//! video) drops its levels with its texels, as before.
//!
//! **Bounded, counted against `MaxVRAM`.** The copies are mip levels: the
//! texture's memory counts them (`Texture::mem_usage`, what `MaxVRAM`
//! limits). At most [`MAX_BYTES`] of them at a time: a new copy that
//! would go past it first frees the copies the current frame does not
//! sample, the least recently sampled first; when those are not enough,
//! the image is drawn from its texels as before.
//!
//! **Still frames stay exact.** Only half-size frames of a motion read the
//! copies (`Target::built_mips`); the frame that ends a motion is a
//! full-size repaint of the whole screen, ES's pixels.
//!
//! **For the FPGA's rasterizer.** A copy is a plain `0xAARRGGBB`
//! (RGBA8888) texture of half the texture's size (`MipLevel`), built once
//! and never written while it lives: its identity is the texture's
//! (`Texture::id`), its version (`Texture::version`) and the level, what
//! a rasterizer uploading the half-size frames' textures can key its
//! uploads on (half the bytes of the full texture to upload and read).
//!
//! **Free when unused.** A branch per quad of a half-size frame; nothing
//! allocated before a half-size frame takes a copy (the list of textures
//! holding copies, a few words each, is dropped with them).

use super::super::{Texture, TextureRef};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// Texels per pixel along both axes from which a half-size motion frame
/// samples a copy (see the module documentation).
pub(super) const MIN_FOOTPRINT: f32 = 1.8;

/// Bytes of copies held at most: four 960x540 copies (of 1920x1080
/// images), 8.3 MB.
pub(super) const MAX_BYTES: usize = 4 * 960 * 540 * 4;

/// How long a motion lasts before its half-size frames build copies
/// ([`builds`]): past one step of ES's animations (the carousel's 500 ms
/// slide, a list's first repeat at 500 ms), with the frames that end it
/// (on the DE10-Nano a tapped carousel's last frame repainting most of the
/// screen came at most 0.41 s after the motion's start, art-book-next and
/// NeoGeo, 24 taps).
pub(super) const BUILD_AFTER: Duration = Duration::from_millis(600);

thread_local! {
    /// The textures that hold copies built for the motion, with the last
    /// frame (the prepare pass's number) that sampled them.
    static KEPT: RefCell<Vec<(Weak<Texture>, u64)>> = const { RefCell::new(Vec::new()) };
    /// [`hold`].
    static HOLD: Cell<bool> = const { Cell::new(false) };
    /// [`take_changed`].
    static CHANGED: Cell<bool> = const { Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    /// Tests of the paths the copies replace (the box filter, the kept
    /// box averages, the bilinear filter at two texels per pixel): no
    /// copy is taken on this thread.
    static OFF: Cell<bool> = const { Cell::new(false) };
}

/// Tests: no copy is taken on this thread while `off`.
#[cfg(test)]
pub(super) fn set_off(off: bool) {
    OFF.set(off);
}

/// The level of `tex` a half-size motion frame samples for a quad drawn
/// at `footprints` texels per pixel across and down (the image's texels,
/// signed; the smaller picks the level), with the nearest texel, and
/// along which axes the copy is read on its texel edges ([`on_edges`]):
/// `None` when the quad does not take a copy (see the module
/// documentation) or, outside the prepare pass (`build`), when the copy
/// was not built (the bound). Level 0: the texels held are the copy
/// (`OptimizeVRAM` reduced them). `axes`: along each axis, the texel
/// coordinate of the quad's first pixel center and the texels per pixel,
/// in the texels held.
#[inline]
pub(super) fn level(
    tex: &Texture,
    footprints: [f32; 2],
    axes: [(f32, f32); 2],
    build: bool,
) -> Option<(usize, [bool; 2])> {
    let footprint = footprints[0].abs().min(footprints[1].abs());
    let minified = footprint >= MIN_FOOTPRINT;
    #[cfg(test)]
    let minified = minified && !OFF.get();
    if !minified {
        return None;
    }
    let level = tex.motion_mip_wanted(footprint)?;
    if level > 0 && !build && tex.mips_built() < level {
        return None;
    }
    let edges = axes.map(|(first, step)| level > 0 && on_edges(first, step, level));
    Some((level, edges))
}

/// Whether the copy at `level` is read at one texel per pixel with every
/// sample on the edge between two of its texels, along an axis whose
/// first pixel center is at `first` texels (of the texture held) and
/// whose pixels step by `step` texels: an image at its size on whole
/// 1080p pixels starting on an odd pixel (counted from the half-size
/// frame's origin), whose half-size pixels cover the pairs of texels
/// `2k - 1`, `2k`, which no texel of the copy averages. The nearest texel
/// there would depend on the float rounding of each row's or column's
/// coordinate (a row read twice, the next skipped): the quad is read a
/// quarter of the copy's texel further on along that axis (the texel
/// after the edge, everywhere), the image drawn one 1080p pixel off, as
/// the nearest texel of any sampling is up to half a texel off.
fn on_edges(first: f32, step: f32, level: usize) -> bool {
    // (level <= 12)
    let scale = f32::from(1u16 << level.min(12));
    let at = first / scale;
    ((step.abs() / scale) - 1.0).abs() < 1.0 / 1024.0 && (at - at.round()).abs() < 1.0 / 64.0
}

/// The prepare pass of the half-size frame `frame` draws `tex` by its
/// copy at `level` (more than 0): built unless it is, within
/// [`MAX_BYTES`], except while [`hold`] holds (a frame [`builds`] denies).
/// A copy built or dropped is noted for [`take_changed`].
pub(super) fn want(tex: &TextureRef, level: usize, frame: u64) {
    KEPT.with_borrow_mut(|kept| {
        let this = |t: &Weak<Texture>| std::ptr::eq(t.as_ptr(), Rc::as_ptr(tex));
        if tex.mips_built() >= level {
            if let Some(entry) = kept.iter_mut().find(|(t, _)| this(t)) {
                entry.1 = frame;
            }
            return;
        }
        if HOLD.get() {
            return;
        }
        let need = tex.mip_bytes_to(level);
        kept.retain(|(t, _)| t.strong_count() > 0);
        let mut held: usize = kept
            .iter()
            .filter_map(|(t, _)| t.upgrade())
            .map(|t| t.motion_mip_bytes())
            .sum();
        while held + need > MAX_BYTES {
            // the least recently sampled copy this frame does not sample
            let oldest = (0..kept.len())
                .filter(|&i| kept[i].1 < frame && !this(&kept[i].0))
                .min_by_key(|&i| kept[i].1);
            let Some(i) = oldest else {
                return;
            };
            let (t, _) = kept.swap_remove(i);
            if let Some(t) = t.upgrade() {
                held -= t.drop_motion_mips();
                CHANGED.set(true);
            }
        }
        tex.build_motion_mips(level);
        CHANGED.set(true);
        match kept.iter_mut().find(|(t, _)| this(t)) {
            Some(entry) => entry.1 = frame,
            None => kept.push((Rc::downgrade(tex), frame)),
        }
    });
}

/// Whether a half-size frame of a motion builds the copies it wants:
/// `halves` half-size frames of the motion came before it, `large`: it
/// repaints most of the screen (the motion's frames go on in full swing,
/// not the end of an ease-out or a fade), `age`: how long the motion has
/// lasted ([`age`]). Not the motion's first half-size frame (a motion of
/// a single large change builds none, as the alpha runs are built by the
/// second frame drawing a texture), nor a frame of a motion shorter than
/// [`BUILD_AFTER`] (a tapped carousel's step: its frames draw from the
/// texels, as before, see the module documentation).
pub(super) fn builds(halves: u32, large: bool, age: Duration) -> bool {
    halves > 0 && large && age >= BUILD_AFTER
}

/// While `on`, [`want`] builds no copy (the copies built are still read):
/// the frame draws the images without one from their texels, as before
/// ([`builds`]).
pub(super) fn hold(on: bool) {
    HOLD.set(on);
}

#[cfg(test)]
thread_local! {
    /// [`set_clock`].
    static CLOCK: Cell<Option<Duration>> = const { Cell::new(None) };
    /// The instant the test clock counts from.
    static EPOCH: Instant = Instant::now();
}

/// Tests: the motion clock reads `now` (from an instant of the thread's
/// own) instead of the system's; `None`: every motion is a long one
/// ([`age`]: the frames of a test are drawn within milliseconds, and its
/// copies built from the motion's second half-size frame on).
#[cfg(test)]
pub(super) fn set_clock(now: Option<Duration>) {
    CLOCK.set(now);
}

/// The motion clock: when a motion starts.
pub(super) fn now() -> Instant {
    #[cfg(test)]
    if let Some(now) = CLOCK.get() {
        return EPOCH.with(|e| *e + now);
    }
    Instant::now()
}

/// How long the motion that started at `since` ([`now`]) has lasted.
pub(super) fn age(since: Instant) -> Duration {
    #[cfg(test)]
    if CLOCK.get().is_none() {
        return Duration::MAX;
    }
    now().saturating_duration_since(since)
}

/// Whether a copy was built or dropped since the last call: an image a
/// frame did not repaint may then have been drawn from the other source,
/// so the frame is repainted whole (`half`), each image drawn from one
/// source wherever it is.
pub(super) fn take_changed() -> bool {
    CHANGED.replace(false)
}

/// The motion ended: every copy built for it is dropped, except the
/// levels a full-size frame sampled since. Returns the bytes freed.
pub(super) fn free() -> usize {
    let kept = KEPT.with_borrow_mut(std::mem::take);
    kept.iter()
        .filter_map(|(t, _)| t.upgrade())
        .map(|t| t.drop_motion_mips())
        .sum()
}

/// Bytes of copies held (tests).
#[cfg(test)]
pub(super) fn held() -> usize {
    KEPT.with_borrow(|kept| {
        kept.iter()
            .filter_map(|(t, _)| t.upgrade())
            .map(|t| t.motion_mip_bytes())
            .sum()
    })
}
