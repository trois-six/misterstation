//! The sprite layer of `mister::compositor` (stage C of
//! `docs/research/mister-fpga-layered-composition.md`, the menu core's ABI
//! 1.6): elements that move, grow or fade (the carousel's logos) drawn
//! once into a **source** in the cores' DDR3, and shown each frame by the
//! core's sprite layer, between the video and the UI, at the position,
//! scale and opacity the frame gives them, while the software renderer
//! draws the frame without them.
//!
//! * **Only from ABI 1.6, once the core's clear of its DDR3 ended**
//!   ([`sprite_window`]: status `0x104` at `0x00010006` or later, state
//!   bit 11), with the two UI pages, a framebuffer keeping the renderer's
//!   alpha, no rotation, no video playing (the camera pages' conditions,
//!   [`super::background_possible`]). Before, the table's words `0x018`
//!   and `0x01C` stay zero: the table of ABI 1.5, which a 1.6 core shows
//!   as before.
//! * **The memory** (the cores' DDR3, free while the menu core runs and
//!   cleared at its load): from `0x28000000`, right after the camera
//!   pages' four slots of ABI 1.5, [`BLOCKS`] sprite blocks of 8 KiB (64
//!   descriptors, four palettes), then an arena of [`ARENA_BYTES`] for the
//!   sources, mapped at the first source (device memory, no RAM). A
//!   source's rows start on 8-byte boundaries, their stride a multiple of
//!   8 (the core then merges consecutive rows into its bursts, and a row
//!   fits its row cache with the full 1,024 bytes).
//! * **The blocks** are used in turn, as the video's buffers: a frame's
//!   sprites go to a block that no table the core may still read points
//!   to (not the last one written, and the core applied the table after
//!   the last one that did), and the frame's table points to it under the
//!   sequence lock. A frame showing the same sprites as the last table
//!   keeps its block (nothing written).
//! * **The sources** stay in the arena until the renderer lets them go,
//!   and their memory is taken back once no table the core may read shows
//!   them; when the arena is full, the source used least recently that no
//!   such table shows goes first ([`sprite_source_held`] then says so).
//!
//! Nothing is mapped, allocated or read before the renderer asks for the
//! layer; without the core, one thread-local read.

use std::sync::atomic::Ordering;

use super::abi::{self, Descriptor, RgbFormat, Sprite, SpriteFormat};
use super::{Compositor, State, current, lock, video};
use crate::core::renderer::software::sprite::SpriteSource;
use crate::core::sys::mmap::DeviceMap;

/// Where the sprites' memory starts: right after the camera pages' four
/// 16 MiB slots of ABI 1.5 (`0x24000000` to `0x27FFFFFF`).
pub(super) const SPRITES_ADDR: u32 = 0x2800_0000;
/// The sprite blocks used in turn.
const BLOCKS: usize = 4;
/// A block: the descriptors, then the four palettes.
#[allow(clippy::cast_possible_truncation)] // (4)
const BLOCK_BYTES: u32 = abi::SPR_PAL_OFF + abi::SPR_PAL_MAX as u32 * abi::SPR_PAL_SIZE;
/// Where the sources' arena starts in the sprites' memory.
const ARENA_OFF: u32 = 0x1_0000;
/// The sources' arena: 16 MiB of the cores' DDR3 (a carousel logo of
/// 480x270 is 130 KB palettized).
pub(super) const ARENA_BYTES: u32 = 0x0100_0000;
/// The sources' alignment (the uncached copy's 16 bytes, a cache line).
const ALIGN: u32 = 64;

#[allow(clippy::cast_possible_truncation)] // (small constants)
const _: () = assert!(
    super::page::DDR3_PAGES + super::page::SLOTS as u32 * super::page::DDR3_SLOT_XRGB
        <= SPRITES_ADDR
);
#[allow(clippy::cast_possible_truncation)] // (small constants)
const _: () = assert!(BLOCKS as u32 * BLOCK_BYTES <= ARENA_OFF);

/// A source in the arena.
struct Source {
    id: u64,
    /// Bytes from the arena's start, and the length.
    offset: u32,
    bytes: u32,
    format: SpriteFormat,
    /// Its palette (premultiplied `0xAARRGGBB`), for a palettized one.
    palette: Option<Box<[u32; 256]>>,
    /// The last table that showed it (its sequence).
    shown_seq: Option<u32>,
    /// When it was last shown or written.
    used: u64,
    /// The renderer let it go: its memory comes back once no table the
    /// core may read shows it.
    dropped: bool,
}

/// What a frame shows: its block, its sprites and palettes.
#[derive(Clone, Copy)]
struct Shown {
    block: usize,
    count: u32,
    npal: u32,
}

/// The sprite part of the compositor's state.
#[derive(Default)]
pub(super) struct SpriteState {
    /// The core can show sprites: decided from the status block (its
    /// version, then its clear), `None` before the first question.
    ready: Option<bool>,
    sources: Vec<Source>,
    /// The use counter of the sources.
    clock: u64,
    /// For each block, the last table that pointed to it.
    block_seq: [Option<u32>; BLOCKS],
    /// This frame's (cleared at the end of each frame), and the last
    /// table's with the words written in its block.
    pub(super) frame: Option<ShownFrame>,
    last: Option<Box<LastBlock>>,
    /// The core left a block or a sprite out once (logged).
    warned: bool,
    /// The frames with sprites since the last one without.
    run: Option<Run>,
}

/// A run of frames with sprites: how many, and the core's underrun
/// counter at its start and now.
#[derive(Clone, Copy)]
struct Run {
    frames: u32,
    underruns: u32,
    last: u32,
}

/// This frame's sprites ([`show_sprites`]).
#[derive(Clone, Copy)]
pub(super) struct ShownFrame {
    shown: Shown,
}

/// The words of the block the last frame with sprites wrote, to keep it
/// when the next frame shows the same.
struct LastBlock {
    shown: Shown,
    words: [[u32; abi::SPR_WORDS]; abi::SPR_MAX],
    palettes: [u64; abi::SPR_PAL_MAX],
}

impl SpriteState {
    fn find(&self, id: u64) -> Option<usize> {
        self.sources.iter().position(|s| s.id == id && !s.dropped)
    }

    /// The descriptors of `sprites` (see [`show_sprites`]) into `words`,
    /// the palettized sources they use into `palettes`; the number of
    /// palettes, `None` when one cannot be shown (a source no longer held
    /// or of another format, a row the core would not take, too many
    /// palettes).
    fn pack(
        &self,
        sprites: &[(u64, Sprite)],
        words: &mut [[u32; abi::SPR_WORDS]; abi::SPR_MAX],
        palettes: &mut [u64; abi::SPR_PAL_MAX],
    ) -> Option<usize> {
        let mut npal = 0;
        for (i, (id, s)) in sprites.iter().enumerate() {
            let src = &self.sources[self.find(*id)?];
            let mut s = *s;
            if s.base >= src.bytes || s.fmt != src.format {
                return None;
            }
            s.base += SPRITES_ADDR + ARENA_OFF + src.offset;
            // (a row the core's row cache would not take: it would leave
            // the sprite out, state bit 14)
            if !s.row_fits() {
                return None;
            }
            if src.format.palettized() {
                let p = match palettes[..npal].iter().position(|&p| p == *id) {
                    Some(p) => p,
                    None if npal < abi::SPR_PAL_MAX => {
                        palettes[npal] = *id;
                        npal += 1;
                        npal - 1
                    }
                    None => return None,
                };
                s.pal = u32::try_from(p).unwrap_or(0);
            }
            words[i] = s.pack();
        }
        Some(npal)
    }
}

/// Whether table `seq` (and those after it) no longer read what the
/// table `shown` showed: the core applied a later one.
fn passed(applied: u32, shown: Option<u32>) -> bool {
    shown.is_none_or(|s| abi::seq_reached(applied, s.wrapping_add(2)))
}

/// Whether the core can show sprites: ABI 1.6, its clear of the cores'
/// DDR3 over (read from the status block until it is; the version does
/// not change while a core runs).
fn ready(c: &Compositor, st: &mut State) -> bool {
    if let Some(r) = st.sprites.ready {
        return r;
    }
    let s = c.mem.status();
    if s.version & 0xFFFF < abi::MINOR_SPRITES {
        st.sprites.ready = Some(false);
        return false;
    }
    if s.state & abi::ST_DDR3_CLEARED == 0 {
        return false;
    }
    log::info!(
        "MiSTer compositor: sprite layer available ({BLOCKS} blocks, {} MiB of sources at {SPRITES_ADDR:#x})",
        ARENA_BYTES >> 20
    );
    st.sprites.ready = Some(true);
    true
}

/// Where the sprites lie on the output: the UI's window, its corner and
/// its whole scale (the sprites' positions are the framebuffer's scaled
/// by it), and the output's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpriteWindow {
    pub x: u32,
    pub y: u32,
    pub scale: u32,
    pub out_w: u32,
    pub out_h: u32,
}

/// The sprite layer's window when the core can show sprites under this
/// frame (see the module docs), else `None` (without the core: one
/// thread-local read).
#[must_use]
pub fn sprite_window() -> Option<SpriteWindow> {
    if !super::background_possible() {
        return None;
    }
    let c = current()?;
    let mut st = lock(&c.state);
    if !ready(&c, &mut st) {
        return None;
    }
    let win = video::Window::new(st.fb.0, st.fb.1, st.out.0, st.out.1);
    Some(SpriteWindow {
        x: win.x,
        y: win.y,
        scale: win.scale,
        out_w: st.out.0,
        out_h: st.out.1,
    })
}

/// The sprites' mapping: the blocks and the arena (17 MiB of device
/// memory, mapped at the first use).
fn mapping(c: &Compositor) -> Option<&DeviceMap> {
    c.mem.sprites((ARENA_OFF + ARENA_BYTES) as usize)
}

/// Room for `bytes` in the arena: the sources' memory taken back where no
/// table the core may read shows them (the dropped ones first, then the
/// ones used least recently), then the first gap.
fn room(st: &mut State, applied: u32, bytes: u32) -> Option<u32> {
    let sp = &mut st.sprites;
    sp.sources
        .retain(|s| !(s.dropped && passed(applied, s.shown_seq)));
    loop {
        sp.sources.sort_by_key(|s| s.offset);
        let mut at = 0u32;
        for s in &sp.sources {
            if s.offset - at >= bytes {
                return Some(at);
            }
            at = (s.offset + s.bytes).next_multiple_of(ALIGN);
        }
        if ARENA_BYTES.saturating_sub(at) >= bytes {
            return Some(at);
        }
        // the oldest one no table the core may read shows
        let oldest = (0..sp.sources.len())
            .filter(|&i| passed(applied, sp.sources[i].shown_seq))
            .min_by_key(|&i| sp.sources[i].used)?;
        sp.sources.remove(oldest);
    }
}

/// Writes `src` into the arena (on the calling thread: a source is small,
/// a logo's 130 KB take about 1.3 ms through `/dev/mem`); false when the
/// layer is not there, the source is too large for the arena, or no room
/// can be made now.
#[must_use]
pub fn upload_sprite_source(src: &SpriteSource) -> bool {
    let Some(c) = current() else {
        return false;
    };
    if !c.active.load(Ordering::Acquire) {
        return false;
    }
    let mut st = lock(&c.state);
    if !ready(&c, &mut st) {
        return false;
    }
    let Ok(bytes) = u32::try_from(src.bytes.len()) else {
        return false;
    };
    if bytes == 0 || bytes > ARENA_BYTES || src.format.palettized() != src.palette.is_some() {
        return false;
    }
    let Some(map) = mapping(&c) else {
        return false;
    };
    if let Some(i) = st.sprites.find(src.id) {
        // (a source is written once; another one with its number replaces
        // it)
        st.sprites.sources[i].dropped = true;
    }
    let applied = c.mem.status().applied_seq;
    let Some(offset) = room(&mut st, applied, bytes) else {
        return false;
    };
    map.copy_from((ARENA_OFF + offset) as usize, &src.bytes);
    st.sprites.clock += 1;
    let used = st.sprites.clock;
    st.sprites.sources.push(Source {
        id: src.id,
        offset,
        bytes,
        format: src.format,
        palette: src.palette.clone(),
        shown_seq: None,
        used,
        dropped: false,
    });
    true
}

/// Whether source `id` is in the arena: false once another source took its
/// room, or with another compositor (a core loaded since).
#[must_use]
pub fn sprite_source_held(id: u64) -> bool {
    current().is_some_and(|c| {
        c.active.load(Ordering::Acquire) && lock(&c.state).sprites.find(id).is_some()
    })
}

/// Lets source `id` go: its memory comes back once no table the core may
/// read shows it.
pub fn drop_sprite_source(id: u64) {
    if let Some(c) = current() {
        let mut st = lock(&c.state);
        if let Some(i) = st.sprites.find(id) {
            st.sprites.sources[i].dropped = true;
        }
    }
}

/// The sprite layer shows `sprites` under this frame: each the source of
/// its number and its descriptor (output pixels; `base` the byte offset of
/// its first pixel in the source, `pal` ignored), listed by increasing
/// `dst_x`, at most [`abi::SPR_MAX`] of them and four palettized sources.
/// False when they cannot be shown (no free block yet, a source no longer
/// held, too many): the frame then draws them.
#[must_use]
pub fn show_sprites(sprites: &[(u64, Sprite)]) -> bool {
    let Some(c) = current() else {
        return false;
    };
    if !c.active.load(Ordering::Acquire) || sprites.is_empty() || sprites.len() > abi::SPR_MAX {
        return false;
    }
    let mut st = lock(&c.state);
    if st.sprites.ready != Some(true) {
        return false;
    }
    let status = c.mem.status();
    diagnose(&mut st.sprites, &status);
    let mut words = [[0u32; abi::SPR_WORDS]; abi::SPR_MAX];
    let mut palettes = [0u64; abi::SPR_PAL_MAX];
    let Some(npal) = st.sprites.pack(sprites, &mut words, &mut palettes) else {
        return false;
    };
    let count = u32::try_from(sprites.len()).unwrap_or(0);
    let npal32 = u32::try_from(npal).unwrap_or(0);
    // the same sprites as the last table: its block
    if let Some(last) = &st.sprites.last
        && last.shown.count == count
        && last.shown.npal == npal32
        && last.words[..sprites.len()] == words[..sprites.len()]
        && last.palettes[..npal] == palettes[..npal]
        && st
            .published
            .is_some_and(|d| d.spr_list == block_addr(last.shown.block))
    {
        st.sprites.frame = Some(ShownFrame { shown: last.shown });
        return true;
    }
    let applied = status.applied_seq;
    let published = st.published.map(|d| d.spr_list);
    let Some(block) = (0..BLOCKS)
        .find(|&b| published != Some(block_addr(b)) && passed(applied, st.sprites.block_seq[b]))
    else {
        return false;
    };
    let Some(map) = mapping(&c) else {
        return false;
    };
    // the block: the descriptors, then the palettes (16-byte aligned
    // copies through the uncached mapping)
    let at = block * BLOCK_BYTES as usize;
    let desc: &[u8] = bytemuck::cast_slice(&words[..sprites.len()]);
    map.copy_from(at, desc);
    for (p, id) in palettes[..npal].iter().enumerate() {
        if let Some(pal) = st
            .sprites
            .find(*id)
            .and_then(|k| st.sprites.sources[k].palette.as_deref())
        {
            let pal_at = at + abi::SPR_PAL_OFF as usize + p * abi::SPR_PAL_SIZE as usize;
            map.copy_from(pal_at, bytemuck::cast_slice(pal.as_slice()));
        }
    }
    st.sprites.clock += 1;
    let clock = st.sprites.clock;
    for (id, _) in sprites {
        if let Some(k) = st.sprites.find(*id) {
            st.sprites.sources[k].used = clock;
        }
    }
    let shown = Shown {
        block,
        count,
        npal: npal32,
    };
    let last = LastBlock {
        shown,
        words,
        palettes,
    };
    // (the box made once, then written in place: no allocation a frame)
    match &mut st.sprites.last {
        Some(b) => **b = last,
        None => st.sprites.last = Some(Box::new(last)),
    }
    st.sprites.frame = Some(ShownFrame { shown });
    true
}

/// What the core says of the sprites, read with each frame that shows
/// some: a block or a sprite it left out (state bits 13 and 14, logged
/// once a compositor: they mean a bug here), and the lines whose spans
/// came late (the underrun counter, logged at the end of each run of
/// frames with sprites).
fn diagnose(sp: &mut SpriteState, status: &abi::Status) {
    let left_out = status.state & (abi::ST_REJ_SPRLIST | abi::ST_REJ_SPRITE);
    if left_out != 0 && !sp.warned {
        sp.warned = true;
        log::warn!(
            "MiSTer compositor: the core left out {} (state {:#x})",
            if left_out & abi::ST_REJ_SPRLIST != 0 {
                "the sprite block"
            } else {
                "a sprite"
            },
            status.state
        );
    }
    let run = sp.run.get_or_insert(Run {
        frames: 0,
        underruns: status.underruns,
        last: status.underruns,
    });
    run.frames += 1;
    run.last = status.underruns;
}

/// The physical address of block `b`.
fn block_addr(b: usize) -> u32 {
    SPRITES_ADDR + u32::try_from(b).unwrap_or(0) * BLOCK_BYTES
}

/// The table's sprite block when this frame shows sprites (the UI then
/// premultiplied: the frame was drawn without them, keeping its alpha).
pub(super) fn table(st: &State, want: &mut Descriptor) {
    let Some(f) = st.sprites.frame else {
        return;
    };
    want.spr_list = block_addr(f.shown.block);
    want.spr_count = f.shown.count;
    want.spr_npal = f.shown.npal;
    want.ui.fmt = RgbFormat::Pargb8888;
}

/// After a table was written with sequence `seq`: its block and the
/// sources it shows remember it.
pub(super) fn published(st: &mut State, seq: u32) {
    let Some(d) = st.published else {
        return;
    };
    if d.spr_count == 0 {
        if let Some(run) = st.sprites.run.take() {
            log::info!(
                "MiSTer compositor: sprites shown in {} frames, {} underrun lines meanwhile",
                run.frames,
                run.last.wrapping_sub(run.underruns)
            );
        }
        return;
    }
    if let Some(b) = (0..BLOCKS).find(|&b| block_addr(b) == d.spr_list) {
        st.sprites.block_seq[b] = Some(seq);
    }
    let SpriteState { last, sources, .. } = &mut st.sprites;
    if let Some(last) = last {
        let words = &last.words[..last.shown.count as usize];
        for s in sources {
            let start = SPRITES_ADDR + ARENA_OFF + s.offset;
            let inside =
                |w: &[u32; abi::SPR_WORDS]| (start..start + s.bytes).contains(&w[abi::L_BASE / 4]);
            if words.iter().any(inside) {
                s.shown_seq = Some(seq);
            }
        }
    }
}

#[cfg(test)]
mod tests;
