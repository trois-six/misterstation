//! Drawing only the commands appended over the frame (MiSTerStation, not
//! in ES).
//!
//! A menu, a popup, a message box or the on-screen keyboard opening over a
//! view appends its commands to the view's: ES's display list goes from
//! `[view][help]` to `[view][menu][help]`. The dirty rectangles cover the
//! menu, and each was cleared and the whole list replayed over it: the
//! view's layers under the menu (a tiled background, a fade, a band, a
//! full-screen image...) drawn again, the same pixels as in the frame
//! already, before the menu over them.
//!
//! **Same pixels.** The frame holds the previous list drawn. Where none of
//! the previous list's commands past the prefix it shares with the new
//! one drew (their bounds within their clip: what the dirty rectangles
//! already rely on), the frame holds what the prefix alone draws, which is
//! what the new list's first commands draw: drawing the new list's other
//! commands over those pixels, without clearing them, gives the new
//! list's pixels there. So each dirty rectangle is split ([`split`]) into
//! the parts no old command past the prefix touches, drawn that way
//! ([`Base::Over`]), and the rest, replayed as before (and planned with
//! the layer cache). The condition is checked per part: where the old
//! help bar was, or a closing menu, the rectangle is replayed.
//!
//! The frame's alpha byte (MiSTer's video key, see [`super::VideoKey`]) is
//! not part of the colors drawn: it is rewritten over the key's area of
//! each dirty rectangle after the repaint, and 255 elsewhere as long as
//! the key keeps its area, which [`super::SoftwareBackend`] checks before
//! splitting.
//!
//! It also relies on the frame holding the previous list drawn at full
//! size, which [`super::SoftwareBackend`] tracks (`frame_is_prev`): when
//! another frame was shown, the next one is repainted whole.
//!
//! Free when unused: nothing is done unless the new list has commands past
//! the prefix and the repaint is at least [`MIN_PIXELS`]; then the old
//! commands past the prefix are walked once (stopping as soon as they
//! cover every dirty rectangle), into rectangles on the stack.

use super::layer_cache::subtract;
use super::{DirtyRects, DisplayList, Rect, area};

/// Parts drawn over the frame at most.
pub(super) const MAX_OVER: usize = 16;

/// Parts replayed at most (handed to the layer cache's plan).
const MAX_REST: usize = 2 * DirtyRects::MAX;

/// Parts smaller than this are replayed with the rest of their
/// rectangle: each part costs a walk of the display list per band.
/// Repaints smaller than this are not split at all.
const MIN_PIXELS: u64 = 4096;

#[cfg(test)]
thread_local! {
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

/// Whether a repaint of `pixels` may be worth [`split`]ting (the old
/// commands past the prefix walked): not when it is smaller than a part
/// would be.
pub(super) fn worth(pixels: u64) -> bool {
    pixels >= min_pixels()
}

/// A frame's dirty rectangles split by [`split`]. On the stack.
pub(super) struct Split {
    over: [Rect; MAX_OVER],
    n_over: usize,
    rest: [Rect; MAX_REST],
    n_rest: usize,
}

impl Default for Split {
    fn default() -> Self {
        Self {
            over: [Rect::default(); MAX_OVER],
            n_over: 0,
            rest: [Rect::default(); MAX_REST],
            n_rest: 0,
        }
    }
}

impl Split {
    /// The parts where the frame holds the shared prefix's pixels.
    pub(super) fn over(&self) -> &[Rect] {
        &self.over[..self.n_over]
    }

    /// The parts replayed.
    pub(super) fn rest(&self) -> &[Rect] {
        &self.rest[..self.n_rest]
    }

    fn push_rest(&mut self, r: Rect) {
        // (`split_one` leaves room for one part per dirty rectangle)
        self.rest[self.n_rest] = r;
        self.n_rest += 1;
    }
}

/// Splits the disjoint rectangles `rects` into the parts where none of the
/// commands of `prev` (the frame's list) from `prefix` on drew and the
/// rest (see the module documentation), into `out`. The parts are
/// disjoint and cover `rects` exactly.
pub(super) fn split(prev: &DisplayList, prefix: usize, rects: &[Rect], out: &mut Split) {
    debug_assert!(rects.len() <= DirtyRects::MAX);
    out.n_over = 0;
    out.n_rest = 0;
    let bounds = rects.iter().fold(Rect::default(), |acc, r| acc.union(r));
    // where the old commands past the prefix drew: a few rectangles (each
    // one's bounds, merged), until they cover every dirty rectangle
    let mut tail = DirtyRects::default();
    let mut covered = [false; DirtyRects::MAX];
    let mut left = rects.len();
    for cmd in prev.cmds().get(prefix..).unwrap_or_default() {
        if left == 0 {
            break;
        }
        let drawn = cmd.bounds.intersect(&cmd.clip).intersect(&bounds);
        if drawn.is_empty() {
            continue;
        }
        tail.add(drawn);
        for (r, done) in rects.iter().zip(&mut covered) {
            if !*done && tail.rects().iter().any(|t| t.intersect(r) == *r) {
                *done = true;
                left -= 1;
            }
        }
    }
    for (i, (r, &done)) in rects.iter().zip(&covered).enumerate() {
        // room is left for the next rectangles, replayed whole if need be
        let reserve = rects.len() - i - 1;
        if done {
            out.push_rest(*r);
            continue;
        }
        // the old help bar's icons and labels (8 rectangles side by side)
        // cut a full-screen rectangle into more parts than `MAX_OVER`:
        // then around their bounding box in `r` (more pixels replayed,
        // none drawn over where an old command drew)
        if split_one(r, tail.rects(), reserve, out) {
            continue;
        }
        let around = tail
            .rects()
            .iter()
            .fold(Rect::default(), |acc, t| acc.union(&t.intersect(r)));
        if !split_one(r, &[around], reserve, out) {
            out.push_rest(*r);
        }
    }
}

/// Splits `r` by the tail's rectangles `tail` into `out`, leaving room for
/// `reserve` more parts replayed: false (and `out` as it was) when the
/// parts drawn over the frame would be too small or too many.
fn split_one(r: &Rect, tail: &[Rect], reserve: usize, out: &mut Split) -> bool {
    let inside = tail.iter().filter(|t| !r.intersect(t).is_empty()).count();
    if out.n_rest + inside + reserve > MAX_REST {
        return false;
    }
    // over the frame: `r` minus each tail rectangle in turn
    let mut parts = [Rect::default(); MAX_OVER];
    let mut n = 1;
    parts[0] = *r;
    for t in tail {
        let mut next = [Rect::default(); MAX_OVER];
        let mut m = 0;
        for p in &parts[..n] {
            for piece in subtract(p, t) {
                if piece.is_empty() {
                    continue;
                }
                if m == next.len() {
                    return false;
                }
                next[m] = piece;
                m += 1;
            }
        }
        parts = next;
        n = m;
    }
    let parts = &parts[..n];
    let pixels: u64 = parts.iter().map(area).sum();
    if pixels < min_pixels() || out.n_over + n > MAX_OVER {
        return false;
    }
    out.over[out.n_over..out.n_over + n].copy_from_slice(parts);
    out.n_over += n;
    // replayed: `r` within each tail rectangle (disjoint)
    for t in tail {
        let inside = r.intersect(t);
        if !inside.is_empty() {
            out.push_rest(inside);
        }
    }
    true
}
