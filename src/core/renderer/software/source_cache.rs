//! The source cache of the software renderer (MiSTerStation, not in ES).
//!
//! A turned image (a carousel's logo with `logoRotation`, a rotated system
//! logo, rotated text) costs about 90 ARMv7 instructions per pixel, against
//! 12 to 16 for an axis-aligned layer: its texel position changes along
//! both axes at every pixel, so every pixel is gathered, filtered and
//! tinted by scalar code ([`affine`](super::triangle)). When what lies
//! under it moves (Hypermax-Plus-PixN's wallpaper scales forever), the
//! image is drawn again on every frame, the same sources each time. The
//! cache keeps them: for each triangle of such an image, the source of
//! every pixel of its rows (filtered and tinted, before the blend), in
//! screen space; a later frame drawing the same triangle blends them 1:1
//! with [`over`] and [`over_span`] instead of sampling the texture again.
//!
//! **Same pixels.** A triangle's sources depend only on its vertices
//! (positions, texture coordinates, flat color), the part of the screen it
//! is drawn in (its bounding box within the clip: the row spans, the
//! stepping's start on each row), the texels sampled (the texture, by a
//! number no other texture has and its version, the mip level by its size,
//! the filter, wrapping and kind) and the blend: the [`Key`]. A frame with
//! the same key gets each pixel's source as computed, and blends it as the
//! stepped loop does (the edge pixels one by one, the interior in chunks
//! where the loop takes them in chunks): bit for bit what the loop draws,
//! whatever is under it. Only source-over triangles of one flat color on
//! the stepped path are kept (an uncovered pixel's source is 0: source-over
//! leaves the pixel as it is).
//!
//! **Only what repeats.** A triangle is kept when a frame draws it with the
//! same key as the frame before (the hashes of the keys drawn are
//! remembered for one frame, on the stack): the second frame computes the
//! sources into the cache and blends them from there, the third and later
//! ones only blend. Animated images (a key changing every frame) never
//! allocate.
//!
//! **Bounded and free when unused.** At most [`CAP_BYTES`] of sources and
//! [`MAX_SLOTS`] triangles; a triangle not drawn for [`KEEP_FRAMES`]
//! frames gives its slot (and its buffers) to the next one; a new
//! triangle only takes the room of those not drawn this frame or the one
//! before (no thrashing when the images on screen need more than the cap:
//! the extra ones are drawn without it). Everything is freed after
//! [`IDLE_FRAMES`] frames in a row without a use. Nothing is allocated
//! before a triangle repeats.
//!
//! **Bands and the helper thread.** The slots are behind a mutex, held
//! only to find, take or give back a slot: the thread drawing a triangle
//! takes the slot's buffers out, fills or blends them, and gives them back.
//! A band draws a triangle with its own box (the key differs per band), so
//! the two threads never want the same slot; a slot found taken is drawn
//! without the cache.

#![allow(
    clippy::cast_sign_loss,
    reason = "the pixel columns of a kept row are inside the frame: not negative"
)]

use super::{Run, Target, Vertex, over_k, over_span_k};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Bytes of sources and row descriptions kept at most: the ten logos, the
/// system's logo and the text of Hypermax-Plus-PixN's system view take
/// about 0.8 MB in its half-size frames, 1.1 MB at 1280x720.
pub(super) const CAP_BYTES: usize = 2 * 1024 * 1024;

/// Triangles kept at most (two per image per band it crosses).
const MAX_SLOTS: usize = 256;

/// Key hashes remembered per frame.
const SEEN: usize = 256;

/// Triangles whose box holds fewer pixels are not kept: a glyph's
/// triangles, whose set-up is most of their cost anyway.
pub(super) const MIN_PIXELS: i64 = 64;

/// Frames a kept triangle may go undrawn before its slot is given away.
const KEEP_FRAMES: u64 = 4;

/// Frames in a row without a use before the buffers are freed.
const IDLE_FRAMES: u32 = super::layer_cache::IDLE_FRAMES;

/// Words of a [`Key`].
const KEY_WORDS: usize = 25;

/// What the sources of a triangle depend on (see the module
/// documentation), as words compared bit for bit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Key([u32; KEY_WORDS]);

impl Key {
    /// The key of the triangle `verts` drawn over the box `area` (`[x0,
    /// x1, y0, y1]`, clipped) from the texture `texture` (its
    /// [`id`](crate::core::renderer::Texture::id) and version), sampling
    /// its level of `level` texels (`[w, h]`) with `flags` (the filter, the
    /// wrapping, the kind of texels).
    pub(super) fn new(
        verts: [&Vertex; 3],
        area: [i32; 4],
        texture: (u64, u32),
        level: [i32; 2],
        flags: u32,
    ) -> Self {
        let mut w = [0u32; KEY_WORDS];
        for (k, v) in verts.iter().enumerate() {
            w[k * 5..k * 5 + 5].copy_from_slice(&[
                v.pos.x.to_bits(),
                v.pos.y.to_bits(),
                v.tex.x.to_bits(),
                v.tex.y.to_bits(),
                v.col,
            ]);
        }
        for (k, a) in area.iter().enumerate() {
            w[15 + k] = a.cast_unsigned();
        }
        let (id, version) = texture;
        let id = id.to_le_bytes();
        w[19] = u32::from_le_bytes([id[0], id[1], id[2], id[3]]);
        w[20] = u32::from_le_bytes([id[4], id[5], id[6], id[7]]);
        w[21] = version;
        w[22] = level[0].cast_unsigned();
        w[23] = level[1].cast_unsigned();
        w[24] = flags;
        Self(w)
    }

    /// The bytes the sources of the key's triangle take at most: a source
    /// per pixel of its box and a [`Row`] per row (what a slot's buffers
    /// grow by at most when they are filled).
    fn most_bytes(&self) -> usize {
        let [x0, x1, y0, y1] = [15, 16, 17, 18].map(|i| self.0[i].cast_signed());
        let (w, h) = (
            usize::try_from(x1 - x0).unwrap_or(0),
            usize::try_from(y1 - y0).unwrap_or(0),
        );
        w * h * 4 + h * size_of::<Row>()
    }

    fn hash(&self) -> u64 {
        self.0.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &w| {
            (h ^ u64::from(w)).wrapping_mul(0x0100_0000_01B3)
        })
    }
}

/// A row of a kept triangle: its pixels `[x0, x1)`, of which `[i0, i1)` is
/// the interior (every pixel inside, blended in chunks when `chunked`) and
/// the rest its edges (blended one by one, a pixel outside having a source
/// of 0), as the stepped loop draws them; the sources start at `px[at]`.
#[derive(Clone, Copy, Default)]
pub(super) struct Row {
    pub(super) x0: i32,
    pub(super) i0: i32,
    pub(super) i1: i32,
    pub(super) x1: i32,
    pub(super) at: u32,
    pub(super) chunked: bool,
}

/// The buffers of a slot, out of the cache while a thread fills or blends
/// them.
pub(super) struct Kept {
    slot: usize,
    /// The frame row of `rows[0]`.
    pub(super) y0: i32,
    pub(super) rows: Vec<Row>,
    /// The sources, `0xAARRGGBB`.
    pub(super) px: Vec<u32>,
}

impl Kept {
    /// Blends the sources onto `t` as the stepped loop does (see
    /// [`Row`]).
    #[inline(never)]
    pub(super) fn blend<const K: bool>(&self, t: &mut Target<'_>) {
        for (y, r) in (self.y0..).zip(&self.rows) {
            if r.x0 >= r.x1 {
                continue;
            }
            let (x0, i0, i1, x1) = (r.x0 as usize, r.i0 as usize, r.i1 as usize, r.x1 as usize);
            let src = &self.px[r.at as usize..r.at as usize + (x1 - x0)];
            let (src_left, rest) = src.split_at(i0 - x0);
            let (src_mid, src_right) = rest.split_at(i1 - i0);
            let row = &mut t.row(y)[x0..x1];
            let (left, rest) = row.split_at_mut(i0 - x0);
            let (mid, right) = rest.split_at_mut(i1 - i0);
            for (d, &s) in left.iter_mut().zip(src_left) {
                over_k::<K>(d, s);
            }
            for (d, &s) in right.iter_mut().zip(src_right) {
                over_k::<K>(d, s);
            }
            if r.chunked {
                over_span_k::<K>(mid, Run(src_mid));
            } else {
                for (d, &s) in mid.iter_mut().zip(src_mid) {
                    over_k::<K>(d, s);
                }
            }
        }
    }
}

/// What [`SourceCache::take`] found (`H`: what a hit holds).
pub(super) enum Take<H = Kept> {
    /// The sources are kept: blend them, then give them back.
    Hit(H),
    /// Drawn the frame before: compute the sources into these buffers,
    /// blend them, then give them back.
    Fill(Kept),
    /// Draw the triangle without the cache.
    Draw,
}

/// How a slot gives its buffers back ([`SourceCache::give_back`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Back {
    /// They hold the key's sources.
    Kept,
    /// The triangle does not take the stepped loop: drawn without the cache
    /// from now on (the slot remembers it, without sources).
    Plain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Holds nothing (its buffers, if any, are reused).
    Free,
    /// Holds the sources of `key`.
    Kept,
    /// `key` takes another loop: nothing to keep.
    Plain,
    /// A thread holds its buffers.
    Busy,
}

struct Slot {
    state: State,
    key: Key,
    hash: u64,
    /// The last frame that drew it.
    last: u64,
    y0: i32,
    rows: Vec<Row>,
    px: Vec<u32>,
    /// Bytes of `rows` and `px` (counted in [`Store::bytes`], also while a
    /// thread holds them).
    bytes: usize,
}

impl Slot {
    fn new() -> Self {
        Self {
            state: State::Free,
            key: Key([0; KEY_WORDS]),
            hash: 0,
            last: 0,
            y0: 0,
            rows: Vec::new(),
            px: Vec::new(),
            bytes: 0,
        }
    }

    /// Whether the slot was drawn in frame `frame` or the one before.
    fn recent(&self, frame: u64) -> bool {
        self.state == State::Busy || self.last + 1 >= frame
    }
}

/// Hashes of the keys a frame drew and did not find kept (on the stack:
/// nothing allocated before a triangle repeats).
struct Seen {
    hashes: [u64; SEEN],
    len: usize,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            hashes: [0; SEEN],
            len: 0,
        }
    }
}

impl Seen {
    fn contains(&self, h: u64) -> bool {
        self.hashes[..self.len].contains(&h)
    }

    fn insert(&mut self, h: u64) {
        if self.len < SEEN {
            self.hashes[self.len] = h;
            self.len += 1;
        }
    }
}

#[derive(Default)]
struct Store {
    slots: Vec<Slot>,
    /// Bytes of the slots' buffers.
    bytes: usize,
    /// Frames rendered ([`SourceCache::frame`]).
    frame: u64,
    /// The keys this frame drew without finding them, and the frame
    /// before's.
    seen: Seen,
    seen_before: Seen,
    /// This frame found or filled a slot.
    used: bool,
    /// Frames in a row without a use.
    idle: u32,
    /// Tests: draws that found their sources, filled them; the cache off.
    #[cfg(test)]
    hits: u64,
    #[cfg(test)]
    fills: u64,
    #[cfg(test)]
    off: bool,
}

impl Store {
    fn take(&mut self, key: &Key) -> Take {
        #[cfg(test)]
        if self.off {
            return Take::Draw;
        }
        let hash = key.hash();
        let frame = self.frame;
        let found = self
            .slots
            .iter()
            .position(|s| s.state != State::Free && s.hash == hash && s.key == *key);
        if let Some(i) = found {
            let s = &mut self.slots[i];
            if s.state != State::Busy {
                s.last = frame;
            }
            if s.state != State::Kept {
                // (taken by another draw of the same triangle, or one that
                // takes another loop)
                return Take::Draw;
            }
            s.state = State::Busy;
            self.used = true;
            #[cfg(test)]
            {
                self.hits += 1;
            }
            return Take::Hit(Kept {
                slot: i,
                y0: s.y0,
                rows: std::mem::take(&mut s.rows),
                px: std::mem::take(&mut s.px),
            });
        }
        if !self.seen_before.contains(hash) {
            self.seen.insert(hash);
            return Take::Draw;
        }
        // drawn the frame before: kept from now on, if there is room
        let need = key.most_bytes();
        let Some(i) = self.room(need) else {
            self.seen.insert(hash);
            return Take::Draw;
        };
        let s = &mut self.slots[i];
        // counted at most from now on (the two threads' fills included),
        // what it holds once given back
        s.bytes += need;
        self.bytes += need;
        s.state = State::Busy;
        s.key = *key;
        s.hash = hash;
        s.last = frame;
        self.used = true;
        #[cfg(test)]
        {
            self.fills += 1;
        }
        Take::Fill(Kept {
            slot: i,
            y0: 0,
            rows: std::mem::take(&mut s.rows),
            px: std::mem::take(&mut s.px),
        })
    }

    /// A slot for a new triangle of at most `need` bytes of sources, within
    /// [`CAP_BYTES`] and [`MAX_SLOTS`]: a free one, a new one, or one not
    /// drawn this frame or the one before.
    fn room(&mut self, need: usize) -> Option<usize> {
        let frame = self.frame;
        if self.bytes.saturating_add(need) > CAP_BYTES {
            // the buffers of the slots no longer drawn go first
            for s in &mut self.slots {
                if s.state == State::Free || !s.recent(frame) {
                    self.bytes -= s.bytes;
                    *s = Slot::new();
                }
            }
            if self.bytes.saturating_add(need) > CAP_BYTES {
                return None;
            }
        }
        if let Some(i) = self.slots.iter().position(|s| s.state == State::Free) {
            return Some(i);
        }
        if self.slots.len() < MAX_SLOTS {
            self.slots.push(Slot::new());
            return Some(self.slots.len() - 1);
        }
        self.slots.iter().position(|s| !s.recent(frame))
    }

    fn give_back(&mut self, kept: Kept, back: Back) {
        let s = &mut self.slots[kept.slot];
        let bytes = kept.px.capacity() * 4 + kept.rows.capacity() * size_of::<Row>();
        self.bytes = self.bytes - s.bytes + bytes;
        s.bytes = bytes;
        s.y0 = kept.y0;
        s.rows = kept.rows;
        s.px = kept.px;
        s.state = match back {
            Back::Kept => State::Kept,
            Back::Plain => State::Plain,
        };
    }

    fn next_frame(&mut self) {
        self.frame += 1;
        std::mem::swap(&mut self.seen, &mut self.seen_before);
        self.seen.len = 0;
        if self.used {
            self.idle = 0;
        } else {
            self.idle = self.idle.saturating_add(1);
        }
        self.used = false;
        if self.slots.is_empty() {
            return;
        }
        if self.idle >= IDLE_FRAMES {
            log::debug!(
                "Source cache: freed ({} triangles, {} bytes)",
                self.slots.iter().filter(|s| s.state == State::Kept).count(),
                self.bytes
            );
            self.slots = Vec::new();
            self.bytes = 0;
            return;
        }
        let frame = self.frame;
        for s in &mut self.slots {
            match s.state {
                // (a draw that panicked: what it held is lost)
                State::Busy => {
                    self.bytes -= s.bytes;
                    *s = Slot::new();
                }
                State::Kept | State::Plain if s.last + KEEP_FRAMES < frame => {
                    s.state = State::Free;
                }
                State::Free | State::Kept | State::Plain => {}
            }
        }
    }
}

/// The kept sources of the triangles drawn again from frame to frame; see
/// the module documentation.
#[derive(Default)]
pub(super) struct SourceCache {
    store: Mutex<Store>,
}

impl SourceCache {
    fn lock(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A frame is rendered (before its drawing starts): the keys it draws
    /// are compared with the frame before's, slots age and the buffers are
    /// freed when unused.
    pub(super) fn frame(&mut self) {
        self.store
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .next_frame();
    }

    /// The slot of `key`, taken out of the cache until
    /// [`give_back`](Self::give_back).
    pub(super) fn take(&self, key: &Key) -> Take {
        self.lock().take(key)
    }

    /// Gives back what [`take`](Self::take) took.
    pub(super) fn give_back(&self, kept: Kept, back: Back) {
        self.lock().give_back(kept, back);
    }

    /// Tests: bytes held, draws that found their sources and draws that
    /// filled them.
    #[cfg(test)]
    pub(super) fn stats(&self) -> (usize, u64, u64) {
        let st = self.lock();
        (st.bytes, st.hits, st.fills)
    }

    /// Tests: every triangle drawn without the cache.
    #[cfg(test)]
    pub(super) fn switch_off(&mut self) {
        self.store
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .off = true;
    }
}

#[cfg(test)]
mod tests;
