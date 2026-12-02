//! Sprite candidates (MiSTerStation, not in ES): stage C of the FPGA
//! layered composition, the menu core's sprite layer of ABI 1.6.
//!
//! Elements that only move, grow or fade from a frame to the next (the
//! carousel's logos while it scrolls) can be shown by the core's sprite
//! layer from a picture drawn once, the **source**, while the software
//! renderer draws the frame without them. The views mark such an element
//! ([`super::begin_sprite`], [`super::end_sprite`]): its commands in the
//! frame, as ES draws them (the frame's list does not change), and the
//! same element drawn at its largest scale and full opacity, its corner at
//! the origin, recorded apart (its source's commands, compared from frame
//! to frame as a page's are: a source is made once they hold, and kept
//! while they do). The view says where the source's corner lies on the
//! screen and at what scale and opacity ([`SpriteSpec`]).
//!
//! The backend decides frame by frame which candidates the layer shows
//! (the software renderer's `sprite`): the others stay in the frame.
//!
//! **Free when unused**: the views ask [`super::sprites_wanted`] (a
//! thread-local the backend sets, false without a sprite layer) before
//! marking anything; nothing is recorded twice otherwise.

use std::ops::Range;

use super::{DisplayList, Rect};

/// Where a candidate lies in a frame ([`super::begin_sprite`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteSpec {
    /// What the element shows: a source of another key is another source
    /// (its commands are compared too).
    pub key: u64,
    /// The screen position of the source's top-left corner, in pixels
    /// (fractions of a pixel kept: the layer places it there).
    pub x: f32,
    pub y: f32,
    /// Screen pixels a pixel of the source takes (the element's scale
    /// over the one its source is drawn at).
    pub scale: f32,
    /// The element's opacity in this frame (its source drawn opaque).
    pub opacity: u8,
    /// The source's size, in pixels.
    pub width: i32,
    pub height: i32,
}

/// A candidate of the frame being recorded.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub spec: SpriteSpec,
    /// Its commands in the frame's list (as recorded).
    pub start: usize,
    pub end: usize,
    /// Its source's commands in the frame's source list.
    pub source: Range<usize>,
    /// The clip rectangle in force where it is drawn (screen pixels).
    pub clip: Rect,
}

/// The renderer's side of the candidates (in its state).
#[derive(Default)]
pub(super) struct Recorder {
    /// This frame's candidates (kept from a frame to the next: no
    /// allocation once warm).
    pub(super) cands: Vec<Candidate>,
    /// This frame's sources (`lists[cur]`) and the previous frame's.
    pub(super) lists: [DisplayList; 2],
    pub(super) cur: usize,
    /// The previous frame's candidates' keys and source commands (in
    /// `lists[cur ^ 1]`).
    pub(super) prev: Vec<(u64, Range<usize>)>,
    /// The candidate being recorded: its spec, its first frame command,
    /// its source and clip.
    open: Option<(SpriteSpec, usize, Range<usize>, Rect)>,
}

/// What the backend gets of a frame's candidates
/// ([`super::Backend::sprite_frame`]).
pub struct SpriteFrame<'a> {
    pub cands: &'a [Candidate],
    /// The sources' commands (`Candidate::source` ranges).
    pub sources: &'a DisplayList,
    /// The previous frame's sources, and its candidates' keys and ranges
    /// there.
    pub prev_sources: &'a DisplayList,
    pub prev: &'a [(u64, Range<usize>)],
    /// The commands the frame's list lost at its head (hidden, shown by
    /// a hardware layer): a candidate's `start` and `end` less this.
    pub dropped: usize,
}

impl SpriteFrame<'_> {
    /// The previous frame's source commands of `key`, if it had that
    /// candidate.
    #[must_use]
    pub fn prev_source(&self, key: u64) -> Option<Range<usize>> {
        self.prev
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, r)| r.clone())
    }
}

/// A frame's candidates and sources, moved out of the renderer's state
/// while the backend draws the frame (no allocation moves).
pub(super) struct Taken {
    cands: Vec<Candidate>,
    lists: [DisplayList; 2],
    prev: Vec<(u64, Range<usize>)>,
    cur: usize,
}

impl Taken {
    /// What the backend gets of them, `dropped` commands having left the
    /// frame's head.
    pub(super) fn frame(&self, dropped: usize) -> SpriteFrame<'_> {
        SpriteFrame {
            cands: &self.cands,
            sources: &self.lists[self.cur],
            prev_sources: &self.lists[self.cur ^ 1],
            prev: &self.prev,
            dropped,
        }
    }
}

impl Recorder {
    /// The frame's candidates and sources, when it has candidates.
    pub(super) fn take(&mut self) -> Option<Taken> {
        (!self.cands.is_empty()).then(|| Taken {
            cands: std::mem::take(&mut self.cands),
            lists: std::mem::take(&mut self.lists),
            prev: std::mem::take(&mut self.prev),
            cur: self.cur,
        })
    }

    /// Gives back what [`take`](Self::take) took (their allocations kept).
    pub(super) fn put_back(&mut self, t: Taken) {
        self.cands = t.cands;
        self.lists = t.lists;
        self.prev = t.prev;
    }

    /// Whether a candidate is open.
    pub(super) fn open(&self) -> bool {
        self.open.is_some()
    }

    /// Opens a candidate: its source's commands are `source` of this
    /// frame's source list, its first frame command `start`.
    pub(super) fn begin(
        &mut self,
        spec: SpriteSpec,
        start: usize,
        source: Range<usize>,
        clip: Rect,
    ) {
        self.open = Some((spec, start, source, clip));
    }

    /// Closes it: `end`, the frame's next command.
    pub(super) fn end(&mut self, end: usize) {
        if let Some((spec, start, source, clip)) = self.open.take()
            && end > start
        {
            self.cands.push(Candidate {
                spec,
                start,
                end,
                source,
                clip,
            });
        }
    }

    /// After a frame: its sources become the previous ones.
    pub(super) fn next_frame(&mut self) {
        self.open = None;
        self.prev.clear();
        self.prev
            .extend(self.cands.iter().map(|c| (c.spec.key, c.source.clone())));
        self.cands.clear();
        self.cur ^= 1;
        self.lists[self.cur].clear();
    }
}
