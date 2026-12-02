//! The software renderer's large buffers taken from the kernel, populated
//! ahead and kept in a small pool (MiSTerStation, not in ES; S4 of the
//! performance study of 2026-11-29).
//!
//! The layer cache's 8.3 MB at 1920x1080 (the half-size frame's 2 MB, the
//! streamed frames' band buffers) were `Vec`s: the frame that made one
//! took every first-touch page fault of it on the main thread, and the
//! DE10-Nano's C library (zig's musl) wrote the zeroed block once more in
//! `calloc`: 2,025 faults and 40 to 65 ms of the main thread on the board
//! (measured), the first frame of every list hold, menu or motion after a
//! pause. So:
//!
//! * **From the kernel.** A [`Buffer`] is an anonymous mapping of its own
//!   ([`AnonMap`]): zeroed by the kernel, written by no one else.
//! * **Kept.** A buffer dropped gives its mapping to the pool, whose blocks
//!   the next buffer of the same size takes, pages already present: the
//!   layer cache freed after an animation is made again by the next one
//!   without a fault. The pool is bounded ([`MAX_BLOCKS`], [`MAX_BYTES`]),
//!   counted in `MaxVRAM` (and emptied first when the textures need the
//!   room), emptied [`KEEP`] after its last use (checked on the frames the
//!   main loop renders, at least every 250 ms: no timer) and when a game
//!   starts (`window::deinit`).
//! * **Populated ahead.** When a frame repaints most of the screen (a view
//!   or a menu entered, a motion's first frame) and no frame-sized block is
//!   at hand, the helper thread maps one and makes its pages present
//!   ([`AnonMap::populate`], `MADV_POPULATE_WRITE`) between two frames,
//!   and hands it to the main thread's pool for the layer cache's first
//!   save. (The pool is the main thread's: the buffers are made and
//!   dropped there.)
//!
//! The buffers' contents are unspecified when made (zeros, or what the
//! last owner left): their users write before they read (the layer cache
//! holds only what it saved, the half-size buffer is repainted whole after
//! it is made).
//!
//! **Free when unused**: nothing is mapped before the first large buffer;
//! a populated block lives at most [`KEEP`] unused.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use crate::core::sys::mmap::AnonMap;

/// Blocks kept at most.
const MAX_BLOCKS: usize = 4;

/// Bytes kept at most: two 1920x1080 frames.
const MAX_BYTES: usize = 2 * 1920 * 1080 * 4;

/// Time a block is kept unused.
pub(super) const KEEP: Duration = Duration::from_secs(10);

/// Buffers smaller than this are ordinary `Vec`s (a mapping of their own
/// would cost a system call and a whole page for little).
const MIN_BYTES: usize = 256 * 1024;

/// The free blocks, each with the time it was given back.
#[derive(Default)]
struct Pool {
    free: Vec<(AnonMap, Instant)>,
    bytes: usize,
}

thread_local! {
    /// The pool of the thread drawing the frames (the main thread: the
    /// buffers are made and dropped there; the helper thread hands the
    /// blocks it populates back to it, see `SoftwareBackend::warm_blocks`).
    static POOL: RefCell<Pool> = RefCell::default();
}

fn with_pool<R>(f: impl FnOnce(&mut Pool) -> R) -> R {
    POOL.with_borrow_mut(f)
}

/// The size of the mapping holding `pixels` pixels: whole pages.
fn mapping_len(pixels: usize) -> usize {
    (pixels * 4).next_multiple_of(4096)
}

/// A free block of `len` bytes from the pool.
fn take(len: usize) -> Option<AnonMap> {
    with_pool(|p| {
        let i = p.free.iter().position(|(m, _)| m.len() == len)?;
        let (map, _) = p.free.swap_remove(i);
        p.bytes -= len;
        Some(map)
    })
}

/// Makes room in the pool for all its blocks (the frame asking the helper
/// thread for one, `SoftwareBackend::warm_blocks`): the block it hands
/// back takes no allocation in whatever frame it lands, and the pool's
/// room is made once, kept by [`clear`] and [`expire`].
pub(super) fn reserve() {
    with_pool(|p| {
        let room = MAX_BLOCKS.saturating_sub(p.free.len());
        p.free.reserve_exact(room);
    });
}

/// Gives `map` to the pool (unmapped if it does not fit).
pub(super) fn give(map: AnonMap) {
    let len = map.len();
    if len > MAX_BYTES {
        return;
    }
    // (a buffer dropped while the thread ends, after its pool: unmapped)
    let _ = POOL.try_with(|p| {
        let mut p = p.borrow_mut();
        // the oldest go first to make room
        while p.free.len() >= MAX_BLOCKS || p.bytes + len > MAX_BYTES {
            let (old, _) = p.free.remove(0);
            p.bytes -= old.len();
        }
        p.bytes += len;
        p.free.push((map, Instant::now()));
    });
}

/// Bytes held by the pool's free blocks (counted in `MaxVRAM`).
#[must_use]
pub fn pooled_bytes() -> usize {
    with_pool(|p| p.bytes)
}

/// Unmaps the pool's free blocks (a game starting, the textures needing the
/// room); returns the bytes freed.
pub fn clear() -> usize {
    with_pool(|p| {
        p.free.clear();
        std::mem::take(&mut p.bytes)
    })
}

/// Unmaps the blocks unused for [`KEEP`] (called on each rendered frame).
pub(super) fn expire() {
    with_pool(|p| {
        if p.free.iter().any(|(_, at)| at.elapsed() >= KEEP) {
            p.free.retain(|(_, at)| at.elapsed() < KEEP);
            p.bytes = p.free.iter().map(|(m, _)| m.len()).sum();
        }
    });
}

/// Whether a block for `pixels` pixels is at hand (no need to populate
/// one).
pub(super) fn holds(pixels: usize) -> bool {
    let len = mapping_len(pixels);
    with_pool(|p| p.free.iter().any(|(m, _)| m.len() == len))
}

/// A block for `pixels` pixels with its pages present (the helper thread,
/// between frames), for [`give`].
pub(super) fn populate(pixels: usize) -> Option<AnonMap> {
    let map = AnonMap::new(mapping_len(pixels)).ok()?;
    if let Err(e) = map.populate() {
        log::debug!("Software renderer: blocks not populated ahead ({e})");
    }
    Some(map)
}

/// A buffer of pixels: a mapping of its own (from the pool when one of its
/// size is there) for the large ones, a `Vec` for the others. Empty by
/// default; its mapping goes back to the pool when dropped.
#[derive(Default)]
pub(super) struct Buffer(Memory);

/// Where a [`Buffer`]'s pixels are.
#[derive(Default)]
enum Memory {
    #[default]
    Empty,
    Mapped(AnonMap, usize),
    Heap(Vec<u32>),
}

impl Buffer {
    /// A buffer of `pixels` pixels, its contents unspecified (see the
    /// module documentation).
    pub(super) fn new(pixels: usize) -> Self {
        if pixels == 0 {
            return Self(Memory::Empty);
        }
        if pixels * 4 >= MIN_BYTES {
            let len = mapping_len(pixels);
            if let Some(map) = take(len).or_else(|| AnonMap::new(len).ok()) {
                return Self(Memory::Mapped(map, pixels));
            }
        }
        Self(Memory::Heap(vec![0; pixels]))
    }

    /// Whether the buffer's memory is a mapping (the tests).
    #[cfg(test)]
    pub(super) fn mapped(&self) -> bool {
        matches!(self.0, Memory::Mapped(..))
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        if let Memory::Mapped(map, _) = std::mem::take(&mut self.0) {
            give(map);
        }
    }
}

impl std::ops::Deref for Buffer {
    type Target = [u32];

    fn deref(&self) -> &[u32] {
        match &self.0 {
            Memory::Empty => &[],
            Memory::Mapped(map, n) => &bytemuck::cast_slice(map.as_slice())[..*n],
            Memory::Heap(v) => v,
        }
    }
}

impl std::ops::DerefMut for Buffer {
    fn deref_mut(&mut self) -> &mut [u32] {
        match &mut self.0 {
            Memory::Empty => &mut [],
            Memory::Mapped(map, n) => &mut bytemuck::cast_slice_mut(map.as_mut_slice())[..*n],
            Memory::Heap(v) => v,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::math::Vec2;
    use crate::core::renderer::software::{SoftwareBackend, Surface};
    use crate::core::renderer::{Backend, Blend, DisplayList, DrawCmd, Primitive, Rect, Vertex};

    /// A large buffer is a mapping of its own, zeroed; dropped, its
    /// mapping is the next one's of the same size, with what it held; the
    /// small ones are `Vec`s.
    #[test]
    fn large_buffers_come_back_from_the_pool() {
        clear();
        let n = MIN_BYTES / 4 + 1000;
        let mut a = Buffer::new(n);
        assert!(a.mapped());
        assert_eq!(a.len(), n);
        assert!(a.iter().all(|&p| p == 0));
        a[n - 1] = 0x1234_5678;
        let at = a.as_ptr();
        drop(a);
        assert_eq!(pooled_bytes(), mapping_len(n));
        assert!(holds(n));
        let b = Buffer::new(n);
        assert_eq!(b.as_ptr(), at);
        assert_eq!(b[n - 1], 0x1234_5678);
        assert_eq!(pooled_bytes(), 0);
        // another size: a block of its own
        let c = Buffer::new(n + 4096);
        assert_ne!(c.as_ptr(), at);
        let small = Buffer::new(100);
        assert!(!small.mapped() && small.len() == 100);
        assert!(Buffer::new(0).is_empty());
        drop((b, c));
        assert_eq!(pooled_bytes(), mapping_len(n) + mapping_len(n + 4096));
        assert_eq!(clear(), mapping_len(n) + mapping_len(n + 4096));
        assert_eq!(pooled_bytes(), 0);
    }

    /// The pool keeps at most [`MAX_BLOCKS`] blocks and [`MAX_BYTES`]
    /// bytes, the oldest given up first.
    #[test]
    fn the_pool_is_bounded() {
        clear();
        let n = MIN_BYTES / 4;
        let blocks: Vec<Buffer> = (0..MAX_BLOCKS + 2)
            .map(|i| Buffer::new(n + i * 1024))
            .collect();
        drop(blocks);
        assert_eq!(with_pool(|p| p.free.len()), MAX_BLOCKS);
        assert!(!holds(n) && holds(n + (MAX_BLOCKS + 1) * 1024));
        clear();
        let big = Buffer::new(MAX_BYTES / 4 * 3 / 4);
        let big2 = Buffer::new(MAX_BYTES / 4 * 3 / 4 + 1024);
        drop(big);
        drop(big2);
        assert!(pooled_bytes() <= MAX_BYTES);
        assert_eq!(with_pool(|p| p.free.len()), 1);
        clear();
    }

    /// A populated block holds zeros and needs no fault to be written; the
    /// blocks unused for [`KEEP`] are unmapped.
    #[test]
    fn populated_blocks_join_the_pool_and_expire() {
        clear();
        let n = 300 * 1024;
        let map = populate(n).expect("an anonymous mapping");
        assert!(map.as_slice().iter().all(|&b| b == 0));
        give(map);
        assert!(holds(n));
        expire();
        assert!(holds(n));
        with_pool(|p| p.free[0].1 -= KEEP);
        expire();
        assert!(!holds(n));
        assert_eq!(pooled_bytes(), 0);
    }

    struct NoSurface;

    impl Surface for NoSurface {
        fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "test sizes: whole pixels, small"
    )]
    fn solid(w: f32, h: f32, col: u32) -> DrawCmd {
        let v = |x: f32, y: f32| Vertex::new(Vec2::new(x, y), Vec2::new(0.0, 0.0), col);
        DrawCmd {
            kind: Primitive::TriangleStrip,
            verts: vec![v(0.0, 0.0), v(0.0, h), v(w, 0.0), v(w, h)],
            tex_version: 0,
            texture: None,
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip: Rect::new(0, 0, w as i32, h as i32),
            bounds: Rect::new(0, 0, w as i32, h as i32),
            smooth: false,
        }
    }

    /// A frame repainting most of the screen makes the helper populate a
    /// frame-sized block for the pool, once.
    #[test]
    fn a_large_repaint_populates_a_block_ahead() {
        let _lock = crate::core::test_lock::lock();
        clear();
        let (w, h) = (640, 400);
        let mut backend = SoftwareBackend::new(w, h, Box::new(NoSurface));
        let list = DisplayList::from_cmds(&[solid(640.0, 400.0, 0x2040_60FF)]);
        backend.render_list(&list, &DisplayList::new(), false);
        let warming = |b: &SoftwareBackend| b.helper.as_ref().is_some_and(|h| h.warming);
        assert!(warming(&backend), "a block asked for");
        let pixels = usize::try_from(w * h).expect("a test screen's pixels");
        for _ in 0..2000 {
            if holds(pixels) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
            backend.render_list(&list, &list, false);
        }
        assert!(holds(pixels), "the block is in the pool");
        assert!(!warming(&backend));
        // not asked for again while the pool holds it
        backend.render_list(&list, &DisplayList::new(), true);
        assert!(!warming(&backend));
        clear();
    }
}
