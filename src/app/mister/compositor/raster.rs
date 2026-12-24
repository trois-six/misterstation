//! `mister::compositor::raster`: not an ES file. MiSTerStation's side of
//! its menu core's rasterizer (ABI 1.8-draft, the rasterizer's phase P1:
//! `docs/research/mister-fpga-rasterizer.md`, the core's
//! `docs/rasterizer.md` and `model/mst_raster.h`).
//!
//! * **Detection** ([`raster_ready`]): asked by a motion frame. The core's
//!   rasterizer status (`0x21800180`) must say ABI 1.8 or later, the
//!   core's clear of its DDR3 must be over, and a frame of nothing (a 2x1
//!   area of the rasterizer's own memory) must come back done within
//!   20 ms: the official menu, the 1.6 core and a stale status left in DDR
//!   by an earlier core never answer. Decided once per compositor (a core
//!   loaded since makes a new one), except after a frame the core did not
//!   answer within [`DRAW_TIMEOUT`]: the frames are then the CPU's and the
//!   rasterizer is probed again [`RETRY_FIRST`] later, then at doubling
//!   intervals up to [`RETRY_MAX`], until it answers (a safety net: a core
//!   that hangs is a bug of the core).
//! * **Textures** ([`raster_texture`]): the levels the frames sample, in
//!   the cores' DDR3 from [`ARENA_ADDR`] (`0x36000000`, after the picture
//!   layers' slots) (free while the menu core runs;
//!   the core clears it at its load, which makes a new compositor), at
//!   most `MaxVRAM` (128 MiB at most), uploaded through the write-combined
//!   window (`super::fast`; `/dev/mem` without it) when a frame first
//!   needs them, at most [`FRAME_UPLOAD`] bytes a frame past
//!   the first texture (the frame is then the CPU's, the next one takes
//!   the rest: each motion frame asks [`raster_ready`] first, which starts
//!   its count); the least recently used go when room is needed. Device
//!   memory: no RAM. A file's texels are found by its decode
//!   ([`RasterKey::source`]: the file's path and its status as it was
//!   read) whatever texture holds them: a texture made again after
//!   `MaxVRAM` let the first go is not written again, a file written again
//!   is another decode.
//! * **Uploads ahead** ([`upload_ahead`], [`write_ahead_jobs`]): the
//!   texture loader's decode of a file, kept whole, of [`AHEAD_MIN_BYTES`]
//!   or more (the pictures of the systems a carousel preloads around the
//!   selected one), is written by the loader's thread once it has nothing
//!   to decode, a chunk at a time, each while the core draws no frame and
//!   no frame waits for the state (the state held: no frame starts
//!   meanwhile), so that the frame that first draws it finds it there; a
//!   frame that needs it before it is all written writes the rest itself.
//!   A 1280x720 picture took 50 to 95 ms of a carousel step's frame on the
//!   DE10-Nano.
//! * **Frames** ([`raster_start`], [`raster_finish`]): the quads packed
//!   into one of two command lists, the control block written with a new
//!   sequence; the frame goes into the UI page the core does not show.
//!   The caller goes on (the next frame's list, its translation and
//!   uploads, while the core draws) and asks for the status when it
//!   presents the next frame: it then shows the page, or leaves it when a
//!   frame of the CPU's comes next. A texture the frame in flight reads
//!   is not let go meanwhile, and no texture is written while the core
//!   draws ([`core_idle`]): the uncached writes beside the core's reads
//!   made the scanout miss lines (1 to 3 lines in frames with a texture
//!   uploaded, on the DE10-Nano).
//! * **Rate cap** ([`pace`]): while the core scans a full-size page out
//!   (a motion's first frame, drawn while the still frame before it is
//!   shown: a 1080p page reads 498 MB/s), the control block caps the
//!   rasterizer's DDR rate, so that the scanout never underruns; the
//!   half-size pages of the next frames leave it uncapped.
//!
//! Free when unused: nothing is mapped, probed or written before the first
//! motion frame on a core that has the rasterizer.

use std::sync::atomic::{AtomicBool, Ordering, fence};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use super::{Compositor, PageSize, State, abi, current, lock};
#[cfg(feature = "perf-stats")]
use crate::core::perf_stats::raster as perf_raster;
use crate::core::renderer::raster::{
    RasterBlend, RasterFrame, RasterKey, RasterQuad, RasterRow, RasterTexels, RasterTexture,
};
use crate::core::sys::mmap::DeviceMap;

/// The rasterizer's control block and status in the descriptor's page.
const RC_OFF: usize = 0x400;
const RS_OFF: usize = 0x180;
/// `"MSTR"`, `"MSRS"`.
const RC_MAGIC: u32 = 0x5254_534D;
const RS_MAGIC: u32 = 0x5352_534D;
/// The control block's words.
const RC_WORDS: usize = 16;
/// Its flags: bits 15:8 the rate cap.
const RC_FLAGS_WORD: usize = 7;
/// The rate cap while a full-size page is scanned out: on each port the
/// rasterizer moves at most 4 / n beats a clock, 4,267 / n MB/s (the core's
/// own pacing is 5: 853 MB/s); measured on the DE10-Nano (P2, the
/// research's section 10).
const FULL_PAGE_PACE: u32 = 12;
/// The rate cap under a half-size page (the motion's next frames): none.
/// On the board caps of 8 and 12 there did not remove the few underrun
/// lines art-book-next's frames still cause and slowed them (the
/// research's section 10); `perf-stats` builds can set one.
const HALF_PAGE_PACE: u32 = 0;
// (a cap below the core's own 853 MB/s, in the flags' 8 bits)
const _: () = assert!(FULL_PAGE_PACE > 5 && FULL_PAGE_PACE <= 0xFF);
const RC_MAGIC_WORD: usize = 15;
/// The status's words: magic, version, seq, state.
const RS_VERSION: usize = 0x04;
const RS_SEQ: usize = 0x08;
const RS_STATE: usize = 0x0C;
const RS_BUSY: usize = 0x14;
/// The first minor version with the rasterizer.
const MINOR_RASTER: u32 = 8;
/// State: the frame refused; bits 31:16 the quads refused.
const ST_REFUSED: u32 = 1;
/// State: the frame stopped by the core's watchdog (no progress for
/// 126 ms, partly written; the menu core from 2026-12-10).
const ST_ABORTED: u32 = 1 << 1;

/// The rasterizer's memory in the cores' DDR3, after the sprites' and the
/// two picture layers' slots (which end at `0x36000000`): to
/// `0x3E010000`.
pub(super) const ARENA_ADDR: u32 = 0x3600_0000;
/// The two command lists (256 quads of 64 bytes each).
const LIST_BYTES: u32 = 256 * 64;
/// The probe's 2x1 target.
const SCRATCH_OFF: u32 = 2 * LIST_BYTES;
/// The turned triangles' row tables of the two lists (P3), from here: 32
/// bytes a row, 8,192 rows each (the software's translation keeps to
/// them).
const TABLE_OFF: u32 = 0x1_0000;
const TABLE_BYTES: u32 = 8192 * ROW_BYTES;
const ROW_BYTES: u32 = 32;
/// The textures, from here.
const TEX_OFF: u32 = TABLE_OFF + 2 * TABLE_BYTES;
/// The rasterizer's minor version (of major 2, the core without the
/// sprite layer) from which it draws turned triangles (its AFFINE op, P3).
const MINOR_AFFINE: u32 = 1;
/// The textures' alignment (the uncached copy's 16 bytes, a cache line).
const ALIGN: u32 = 64;
/// At most this much of the textures, whatever `MaxVRAM` says.
const TEX_MAX: u32 = 128 << 20;
/// The rasterizer's whole memory at its largest: the write-combined window
/// (`super::fast`) maps this much, whatever `MaxVRAM` says.
pub(super) const ARENA_LEN: usize = (TEX_OFF + TEX_MAX) as usize;
const _: () = assert!(ARENA_ADDR as usize + ARENA_LEN <= 0x4000_0000);
/// Bytes uploaded in a frame past its first texture (about 160 ms at the
/// 98 MB/s of `/dev/mem`, 26 ms at the write-combined window's 640: a
/// motion's first frames upload what it shows, the next ones are the
/// core's).
const FRAME_UPLOAD: u32 = 16 << 20;
/// How long a frame may take before the rasterizer is given up.
const DRAW_TIMEOUT: Duration = Duration::from_millis(250);
/// How long the probe's empty frame may take.
const PROBE_TIMEOUT: Duration = Duration::from_millis(20);
/// After a frame the core did not answer, how long before it is probed
/// again ([`raster_ready`]), doubled after each probe it does not answer,
/// up to [`RETRY_MAX`] (a probe costs the motion frame that asks at most
/// [`PROBE_TIMEOUT`]).
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_mins(1);

const _: () =
    assert!(super::sprite::SPRITES_ADDR + super::sprite::ARENA_BYTES + 0x1_0000 <= ARENA_ADDR);

/// A texture in the rasterizer's memory.
struct Resident {
    key: RasterKey,
    /// Bytes from the arena's start, and the length.
    offset: u32,
    bytes: u32,
    /// The frame that last used it.
    used: u64,
    /// Not all written yet ([`upload_ahead`]): not drawn; the texels
    /// written so far (a frame that draws it writes the rest).
    writing: bool,
    written: u32,
    /// Being written ahead (by the texture loader's thread): not let go.
    ahead: bool,
}

/// The rasterizer's part of the compositor's state.
#[derive(Default)]
pub(super) struct RasterState {
    /// The core's rasterizer answered (`None`: not asked yet, or asked
    /// again once [`RasterState::lost`] allows).
    ready: Option<bool>,
    /// The rasterizer stopped answering: when, and how long before it is
    /// probed again (the frames are the CPU's meanwhile).
    lost: Option<(Instant, Duration)>,
    /// The last sequence written.
    seq: u32,
    /// The list the next frame goes to.
    list: usize,
    textures: Vec<Resident>,
    /// Frames drawn (the textures' use clock).
    frame: u64,
    /// Bytes uploaded for the frame being translated.
    uploaded: u32,
    /// The textures' room: `MaxVRAM`, at most [`TEX_MAX`].
    room: u32,
    /// An alpha texture's texels as words (reused).
    words: Vec<u32>,
    /// A refusal or a failure was logged.
    warned: bool,
    /// The frame the core draws ([`raster_start`]) and its sequence, until
    /// [`raster_finish`].
    pending: Option<Pending>,
    /// The core draws turned triangles (its version, read at the probe).
    turned: bool,
    /// A frame's row tables as words (reused).
    table: Vec<[u32; 8]>,
    /// `perf-stats` builds: the scanout's underrun count after the last
    /// frame drawn ([`log_underruns`]).
    #[cfg(feature = "perf-stats")]
    underruns: Option<u32>,
    /// `perf-stats` builds: the core's underrun events counted at the last
    /// read (core 2.2, [`log_events`]), and the underrun lines then.
    #[cfg(feature = "perf-stats")]
    events: Option<u32>,
    #[cfg(feature = "perf-stats")]
    event_lines: u32,
    /// `perf-stats` builds: a frame of the core and the realtime of its
    /// start, as the status reads see it ([`frame_clock`]).
    #[cfg(feature = "perf-stats")]
    clock: Option<(u32, u64)>,
}

/// A frame given to the core and not finished yet.
struct Pending {
    seq: u32,
    quads: usize,
    start: Instant,
    #[cfg(feature = "perf-stats")]
    flags: u32,
    #[cfg(feature = "perf-stats")]
    before: u32,
}

impl RasterState {
    /// The texture `key` written: the same texture's level, or the same
    /// file's whole decode ([`RasterKey::source`]) held by another texture
    /// or written ahead.
    fn find(&self, key: &RasterKey) -> Option<usize> {
        self.textures
            .iter()
            .position(|t| !t.writing && same_texels(&t.key, key))
    }

    /// Room for `bytes` among the textures: the first gap, after letting
    /// go of the least recently used ones not used by this frame nor by
    /// the frame before it (which the core may still draw).
    fn room_for(&mut self, bytes: u32) -> Option<u32> {
        loop {
            self.textures.sort_by_key(|t| t.offset);
            let mut at = TEX_OFF;
            for t in &self.textures {
                if t.offset - at >= bytes {
                    return Some(at);
                }
                at = (t.offset + t.bytes).next_multiple_of(ALIGN);
            }
            if (TEX_OFF + self.room).saturating_sub(at) >= bytes {
                return Some(at);
            }
            let oldest = (0..self.textures.len())
                .filter(|&i| !self.textures[i].ahead && self.textures[i].used + 1 < self.frame)
                .min_by_key(|&i| self.textures[i].used)?;
            self.textures.remove(oldest);
        }
    }
}

/// Whether the texture `a` written holds the texels `b` names: the same
/// texture's level, or the same file's whole decode at the same size.
fn same_texels(a: &RasterKey, b: &RasterKey) -> bool {
    a == b || (b.source != 0 && a.source == b.source && (a.width, a.height) == (b.width, b.height))
}

/// The rasterizer's calls of the main thread waiting for the compositor's
/// state ([`lock_main`]: a frame's lookups, uploads, start and finish): no
/// chunk is written ahead meanwhile, so that they wait for one chunk at
/// most. The compositor's other calls (the pictures, pages, sprites, video)
/// wait for the state as for any holder: a chunk (under a millisecond) at
/// a time, between which the writer reads the next one.
static MAIN_WAITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The compositor's state, for the main thread (see [`MAIN_WAITS`]).
fn lock_main(c: &Compositor) -> std::sync::MutexGuard<'_, State> {
    MAIN_WAITS.fetch_add(1, Ordering::AcqRel);
    let st = lock(&c.state);
    MAIN_WAITS.fetch_sub(1, Ordering::AcqRel);
    st
}

/// The rasterizer's mapping: the lists, the probe's target and the
/// textures (device memory, no RAM).
fn mapping(c: &Compositor, room: u32) -> Option<&DeviceMap> {
    c.mem.raster((TEX_OFF + room) as usize)
}

fn status_word(c: &Compositor, off: usize) -> u32 {
    c.mem.desc.read_u32_volatile(RS_OFF + off)
}

/// Whether the core's rasterizer status says ABI 1.8 or later (one
/// `/dev/mem` read each of its magic and version), before the compositor
/// exists: whether the write-combined window is worth mapping.
pub(super) fn has_rasterizer(mem: &super::Mem) -> bool {
    mem.desc.read_u32_volatile(RS_OFF) == RS_MAGIC
        && abi::has_minor(
            mem.desc.read_u32_volatile(RS_OFF + RS_VERSION),
            MINOR_RASTER,
        )
}

/// Writes the control block (`words`, the sequence last, after a barrier),
/// the lists and textures written before it drained first
/// (`Mem::write_barrier`: they may be write-combined).
fn kick(c: &Compositor, words: &[u32; RC_WORDS]) {
    c.mem.write_barrier();
    for (i, &w) in words.iter().enumerate().skip(1) {
        c.mem.desc.write_u32_volatile(RC_OFF + 4 * i, w);
    }
    fence(Ordering::SeqCst);
    c.mem.desc.write_u32_volatile(RC_OFF, words[0]);
    fence(Ordering::SeqCst);
}

/// The compositor's state once the core draws no frame (the frame
/// [`raster_start`] gave it, if any, is drawn: [`raster_finish`] then finds
/// it done), taken again after the wait; `None` when the compositor's
/// rasterizer was given up meanwhile.
fn core_idle<'a>(
    c: &'a Compositor,
    mut st: std::sync::MutexGuard<'a, State>,
) -> Option<std::sync::MutexGuard<'a, State>> {
    while let Some(seq) = st.raster.pending.as_ref().map(|p| p.seq) {
        if status_word(c, RS_SEQ) == seq {
            break;
        }
        drop(st);
        let done = wait(c, seq, DRAW_TIMEOUT).is_some();
        st = lock_main(c);
        if !done {
            return None;
        }
    }
    (st.raster.ready == Some(true)).then_some(st)
}

/// Waits for the status to report `seq`: its state word, or `None` after
/// `timeout`.
fn wait(c: &Compositor, seq: u32, timeout: Duration) -> Option<u32> {
    let start = Instant::now();
    loop {
        if status_word(c, RS_SEQ) == seq {
            return Some(status_word(c, RS_STATE));
        }
        if start.elapsed() > timeout {
            return None;
        }
        std::thread::sleep(Duration::from_micros(100));
    }
}

/// The control block's flags of a frame drawn while the core shows
/// `shown`: the rate cap of a full-size page or of a half-size one (see
/// the module docs).
fn pace(shown: PageSize) -> u32 {
    let (full, half) = paces();
    match shown {
        PageSize::Full => full << 8,
        PageSize::Half(_) => half << 8,
    }
}

/// [`FULL_PAGE_PACE`] and [`HALF_PAGE_PACE`]; in `perf-stats` builds,
/// `MISTERSTATION_PERF_RASTER_PACE=full[,half]` sets others (0: none),
/// for the board's measurements.
fn paces() -> (u32, u32) {
    #[cfg(feature = "perf-stats")]
    {
        static PACES: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
        *PACES.get_or_init(|| {
            let v = std::env::var("MISTERSTATION_PERF_RASTER_PACE").unwrap_or_default();
            let mut n = v
                .split(',')
                .map(|n| n.trim().parse::<u32>().ok().map(|n| n.min(0xFF)));
            (
                n.next().flatten().unwrap_or(FULL_PAGE_PACE),
                n.next().flatten().unwrap_or(HALF_PAGE_PACE),
            )
        })
    }
    #[cfg(not(feature = "perf-stats"))]
    (FULL_PAGE_PACE, HALF_PAGE_PACE)
}

/// The control block of a frame: list `list` of `count` quads, into the
/// area `w` x `h` at `target` (`stride` bytes a row) from `clear`, with
/// `flags`.
#[allow(clippy::too_many_arguments)]
fn control(
    seq: u32,
    list: u32,
    count: u32,
    target: u32,
    stride: u32,
    (left, top, width, height): (u32, u32, u32, u32),
    clear: u32,
    flags: u32,
) -> [u32; RC_WORDS] {
    let mut c = [0u32; RC_WORDS];
    c[0] = seq;
    c[1] = list;
    c[2] = count;
    c[3] = target;
    c[4] = stride & 0xFFFF;
    c[5] = (left & 0xFFFF) | top << 16;
    c[6] = (width & 0xFFFF) | height << 16;
    c[RC_FLAGS_WORD] = flags;
    c[8] = clear;
    c[RC_MAGIC_WORD] = RC_MAGIC;
    c
}

/// A quad's descriptor (16 words); a turned triangle's (AFFINE) with its
/// table at `table` (its first row's).
fn pack(q: &RasterQuad, table: u32) -> [u32; 16] {
    let mut d = [0u32; 16];
    let tex = q.texture.unwrap_or(RasterTexture {
        base: 0,
        stride: 0,
        width: 0,
        height: 0,
    });
    d[0] = 1
        | u32::from(q.texture.is_some()) << 4
        | u32::from(q.linear) << 5
        | u32::from(q.blend == RasterBlend::Copy) << 6
        | u32::from(q.keep) << 8;
    #[allow(clippy::cast_sign_loss)] // (clipped to the frame: not negative)
    {
        d[1] = (q.px0 as u32 & 0xFFFF) | (q.py0 as u32) << 16;
        d[2] = (q.px1 as u32 & 0xFFFF) | (q.py1 as u32) << 16;
    }
    d[3] = tex.base;
    d[4] = tex.stride & 0xFFFF;
    d[5] = (tex.width & 0xFFFF) | tex.height << 16;
    #[allow(clippy::cast_sign_loss)] // (two's complement 16.16)
    {
        d[7] = q.u0 as u32;
        d[8] = q.du as u32;
        d[9] = q.v0 as u32;
        d[10] = q.dv as u32;
    }
    d[11] = q.color;
    if let Some(a) = q.affine {
        // AFFINE: the op, the table, the steps su and sv in the 16.16
        // steppers' words (low, high)
        d[0] = (d[0] & !0xF) | 2;
        d[6] = table + a.rows.0 * ROW_BYTES;
        #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
        {
            d[7] = a.su as u32;
            d[8] = (a.su >> 32) as u32;
            d[9] = a.sv as u32;
            d[10] = (a.sv >> 32) as u32;
        }
    }
    d
}

/// A turned triangle's row (32 bytes): `x0 | x1 << 16`, 0, `u`, `v` (low
/// words first), 0, 0.
#[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)] // (frame pixels; two's complement)
fn table_row(r: &RasterRow) -> [u32; 8] {
    [
        (r.x0 as u32 & 0xFFFF) | (r.x1 as u32) << 16,
        0,
        r.u as u32,
        (r.u >> 32) as u32,
        r.v as u32,
        (r.v >> 32) as u32,
        0,
        0,
    ]
}

/// Whether the core's rasterizer draws turned triangles (its AFFINE op,
/// phase P3: a core of major version 2 from minor [`MINOR_AFFINE`]), once
/// [`raster_ready`] said it draws the frames.
#[must_use]
pub fn raster_turned() -> bool {
    current().is_some_and(|c| {
        let st = lock_main(&c);
        st.raster.ready == Some(true) && st.raster.turned
    })
}

/// Whether the core's rasterizer can draw the motion frames now (see the
/// module docs): false at once without the core.
#[must_use]
pub fn raster_ready() -> bool {
    #[cfg(feature = "perf-stats")]
    if raster_switched_off() {
        return false;
    }
    let Some(c) = current() else {
        return false;
    };
    if !c.active.load(Ordering::Acquire) {
        return false;
    }
    let mut st = lock_main(&c);
    if st.pages.is_none() {
        return false;
    }
    if let Some(r) = st.raster.ready {
        if r {
            // a new frame to translate: its uploads, its textures' use
            st.raster.frame += 1;
            st.raster.uploaded = 0;
        }
        return r;
    }
    if st.raster.lost.is_some_and(|(at, wait)| at.elapsed() < wait) {
        return false;
    }
    let ok = probe(&c, &mut st);
    if ok {
        st.raster.frame += 1;
        st.raster.uploaded = 0;
    }
    drop(st);
    if ok {
        lock(&AHEAD).comp = Some(Arc::downgrade(&c));
        AHEAD_ON.store(true, Ordering::Release);
        // the pictures decoded before this first motion
        crate::core::resources::texture_resource::with_manager(
            crate::core::resources::texture_data_manager::TextureDataManager::upload_held_ahead,
        );
    }
    ok
}

/// `perf-stats` builds: `MISTERSTATION_PERF_RASTER=off` keeps the motion
/// frames on the CPU (the same binary measured with and without the
/// rasterizer on the board).
#[cfg(feature = "perf-stats")]
fn raster_switched_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var("MISTERSTATION_PERF_RASTER").as_deref() == Ok("off"))
}

fn probe(c: &Compositor, st: &mut State) -> bool {
    if c.mem.status().state & abi::ST_DDR3_CLEARED == 0 {
        // (asked again at the next motion frame)
        return false;
    }
    let version = status_word(c, RS_VERSION);
    if status_word(c, 0) != RS_MAGIC || !abi::has_minor(version, MINOR_RASTER) {
        log::info!("MiSTer compositor: no rasterizer in this core");
        st.raster.ready = Some(false);
        return false;
    }
    let max = u32::try_from(crate::core::settings::get_int("MaxVRAM").max(16))
        .unwrap_or(128)
        .saturating_mul(1 << 20);
    st.raster.room = max.min(TEX_MAX);
    if mapping(c, st.raster.room).is_none() {
        st.raster.ready = Some(false);
        return false;
    }
    let seq = status_word(c, RS_SEQ).wrapping_add(1);
    kick(
        c,
        &control(
            seq,
            ARENA_ADDR,
            0,
            ARENA_ADDR + SCRATCH_OFF,
            8,
            (0, 0, 2, 1),
            0,
            0,
        ),
    );
    let ok = wait(c, seq, PROBE_TIMEOUT).is_some_and(|s| s & ST_REFUSED == 0);
    st.raster.seq = seq;
    st.raster.ready = Some(ok);
    st.raster.turned = version >> 16 == abi::MAJOR_NO_SPRITES && version & 0xFFFF >= MINOR_AFFINE;
    if let Some((_, wait)) = st.raster.lost {
        // asked again after a frame it did not answer
        if ok {
            log::info!("MiSTer compositor: the rasterizer answers again, frames back to it");
            st.raster.lost = None;
        } else {
            st.raster.ready = None;
            st.raster.lost = Some((Instant::now(), (wait * 2).min(RETRY_MAX)));
        }
        return ok;
    }
    if !ok {
        log::info!("MiSTer compositor: the rasterizer did not answer its probe");
    }
    if ok {
        log::info!(
            "MiSTer compositor: rasterizer available (version {version:#x}), {} MiB of textures at {ARENA_ADDR:#x}",
            st.raster.room >> 20
        );
    }
    ok
}

/// The texture `key` if it is resident in the rasterizer's memory.
#[must_use]
pub fn raster_lookup(key: RasterKey) -> Option<RasterTexture> {
    let c = current()?;
    let mut st = lock_main(&c);
    if st.raster.ready != Some(true) {
        return None;
    }
    let rs = &mut st.raster;
    let i = rs.find(&key)?;
    rs.textures[i].used = rs.frame;
    Some(RasterTexture {
        base: ARENA_ADDR + rs.textures[i].offset,
        stride: key.width * 4,
        width: key.width,
        height: key.height,
    })
}

/// The texture `key` (`texels`) resident in the rasterizer's memory (see
/// the module docs); `None` when it is not and cannot be uploaded for
/// this frame.
#[must_use]
pub fn raster_texture(key: RasterKey, texels: RasterTexels<'_>) -> Option<RasterTexture> {
    let c = current()?;
    let mut st = lock_main(&c);
    if st.raster.ready != Some(true) {
        return None;
    }
    let rs = &mut st.raster;
    let stride = key.width.checked_mul(4)?;
    let found = |rs: &RasterState, i: usize| RasterTexture {
        base: ARENA_ADDR + rs.textures[i].offset,
        stride,
        width: key.width,
        height: key.height,
    };
    if let Some(i) = rs.find(&key) {
        rs.textures[i].used = rs.frame;
        return Some(found(rs, i));
    }
    // (written while the core draws no frame)
    #[cfg(feature = "perf-stats")]
    let waited = Instant::now();
    st = core_idle(&c, st)?;
    #[cfg(feature = "perf-stats")]
    perf_raster::add(
        &perf_raster::UPLOAD_WAIT_US,
        waited.elapsed().as_micros() as u64,
    );
    #[cfg(feature = "perf-stats")]
    let _written = UploadTimer::start();
    let rs = &mut st.raster;
    if let Some(i) = rs.find(&key) {
        rs.textures[i].used = rs.frame;
        return Some(found(rs, i));
    }
    let n = usize::try_from(key.width.checked_mul(key.height)?).ok()?;
    let bytes = stride.checked_mul(key.height)?;
    let len = match texels {
        RasterTexels::Rgba(p) => p.len(),
        RasterTexels::Alpha(p) => p.len(),
    };
    // the same decode being written ahead: the rest written here
    if let RasterTexels::Rgba(p) = texels
        && len >= n
        && let Some(i) = rs
            .textures
            .iter()
            .position(|t| t.writing && same_texels(&t.key, &key))
    {
        let map = mapping(&c, rs.room)?;
        let t = &mut rs.textures[i];
        let at = (t.written as usize).min(n);
        if at < n {
            #[cfg(feature = "perf-stats")]
            let _write = crate::core::perf_stats::DdrWrite::start("texture", ((n - at) * 4) as u64);
            map.copy_from(t.offset as usize + at * 4, bytemuck::cast_slice(&p[at..n]));
        }
        t.writing = false;
        t.ahead = false;
        t.used = rs.frame;
        #[allow(clippy::cast_possible_truncation)] // (at most `bytes`)
        let rest = ((n - at) * 4) as u32;
        rs.uploaded += rest;
        #[cfg(feature = "perf-stats")]
        perf_raster::add(&perf_raster::UPLOAD_BYTES, u64::from(rest));
        return Some(found(rs, i));
    }
    if len < n || bytes > rs.room || (rs.uploaded > 0 && rs.uploaded + bytes > FRAME_UPLOAD) {
        return None;
    }
    let offset = rs.room_for(bytes)?;
    let map = mapping(&c, rs.room)?;
    #[cfg(feature = "perf-stats")]
    let _write = crate::core::perf_stats::DdrWrite::start("texture", u64::from(bytes));
    match texels {
        RasterTexels::Rgba(p) => map.copy_from(offset as usize, bytemuck::cast_slice(&p[..n])),
        RasterTexels::Alpha(p) => {
            // white texels of the atlas's alpha, as the software samples them
            rs.words.clear();
            rs.words
                .extend(p[..n].iter().map(|&a| u32::from(a) << 24 | 0x00FF_FFFF));
            map.copy_from(offset as usize, bytemuck::cast_slice(&rs.words));
        }
    }
    rs.uploaded += bytes;
    #[cfg(feature = "perf-stats")]
    perf_raster::add(&perf_raster::UPLOAD_BYTES, u64::from(bytes));
    let used = rs.frame;
    rs.textures.push(Resident {
        key,
        offset,
        bytes,
        used,
        writing: false,
        written: 0,
        ahead: false,
    });
    let i = rs.textures.len() - 1;
    Some(found(rs, i))
}

/// `perf-stats` builds: the time of the uploads' writes (from the wait
/// for the core to the texture's return), added when dropped.
#[cfg(feature = "perf-stats")]
struct UploadTimer(Instant);

#[cfg(feature = "perf-stats")]
impl UploadTimer {
    fn start() -> Self {
        Self(Instant::now())
    }
}

#[cfg(feature = "perf-stats")]
impl Drop for UploadTimer {
    fn drop(&mut self) {
        perf_raster::add(
            &perf_raster::UPLOAD_WRITE_US,
            self.0.elapsed().as_micros() as u64,
        );
    }
}

/// The rasterizer starts drawing `frame` into UI page `page` (the one the
/// core does not show): whether it draws it under the rate cap of a
/// full-size page (the core then shows one: a motion's first frame);
/// `None` when it cannot (the CPU then draws the frame). The frame
/// before, if any, must be finished ([`raster_finish`]) first.
#[must_use]
pub fn raster_start(frame: &RasterFrame<'_>, page: usize) -> Option<bool> {
    let c = current()?;
    let mut st = lock_main(&c);
    let pages = st.pages?;
    if st.raster.ready != Some(true)
        || st.raster.pending.is_some()
        || frame.quads.len() > 256
        || frame.rows.len() > TABLE_BYTES as usize / ROW_BYTES as usize
        || (!frame.rows.is_empty() && !st.raster.turned)
    {
        return None;
    }
    // the area drawn: inside the frame, its left edge and width even (the
    // core's rules)
    let part = frame.area;
    let inside = part.x >= 0
        && part.y >= 0
        && part.x + part.w <= frame.width
        && part.y + part.h <= frame.height;
    if !inside || part.x % 2 != 0 || part.w % 2 != 0 || part.w < 2 || part.h < 1 {
        return None;
    }
    let (Ok(left), Ok(top), Ok(width), Ok(height), Ok(page)) = (
        u32::try_from(part.x),
        u32::try_from(part.y),
        u32::try_from(part.w),
        u32::try_from(part.h),
        u32::try_from(page),
    ) else {
        return None;
    };
    // (what the core scans out while it draws: the page the last table
    // shows, this frame's is shown after it)
    let flags = pace(st.ui_size);
    let rs = &mut st.raster;
    let map = mapping(&c, rs.room)?;
    let list = u32::try_from(rs.list).unwrap_or(0) * LIST_BYTES;
    let table = TABLE_OFF + u32::try_from(rs.list).unwrap_or(0) * TABLE_BYTES;
    rs.list ^= 1;
    // the turned triangles' rows, then the list
    if !frame.rows.is_empty() {
        rs.table.clear();
        rs.table.extend(frame.rows.iter().map(table_row));
        map.copy_from(table as usize, bytemuck::cast_slice(&rs.table));
    }
    let mut words = [[0u32; 16]; 256];
    for (d, q) in words.iter_mut().zip(frame.quads) {
        *d = pack(q, ARENA_ADDR + table);
    }
    let n = frame.quads.len();
    map.copy_from(list as usize, bytemuck::cast_slice(&words[..n]));
    let seq = rs.seq.wrapping_add(1);
    rs.seq = seq;
    let target = pages.base + page * pages.page_bytes;
    #[allow(clippy::cast_possible_truncation)] // (at most 256)
    let count = n as u32;
    rs.pending = Some(Pending {
        seq,
        quads: n,
        start: Instant::now(),
        #[cfg(feature = "perf-stats")]
        flags,
        #[cfg(feature = "perf-stats")]
        before: c.mem.status().underruns,
    });
    kick(
        &c,
        &control(
            seq,
            ARENA_ADDR + list,
            count,
            target,
            pages.stride,
            (left, top, width, height),
            frame.clear,
            flags,
        ),
    );
    Some(flags != 0)
}

/// Waits for the frame [`raster_start`] gave the core: `Some(true)` once
/// it is drawn, `Some(false)` when the core refused it or did not answer
/// (the frames are then the CPU's until the core answers a probe again,
/// [`raster_ready`]), `None` when no frame was pending.
/// The compositor's state is not held while the core draws.
#[must_use]
pub fn raster_finish() -> Option<bool> {
    let c = current()?;
    let seq = lock_main(&c).raster.pending.as_ref()?.seq;
    let state = wait(&c, seq, DRAW_TIMEOUT);
    let mut st = lock_main(&c);
    let rs = &mut st.raster;
    let pending = rs.pending.take()?;
    let Some(state) = state else {
        // (probed again later: a core that recovers takes the frames back)
        log::warn!(
            "MiSTer compositor: the rasterizer did not answer, frames back to the CPU until it answers a probe"
        );
        rs.ready = None;
        rs.lost = Some((Instant::now(), RETRY_FIRST));
        return Some(false);
    };
    #[cfg(feature = "perf-stats")]
    {
        log_underruns(&c, rs, pending.before, pending.flags);
        // (the core's clocks at 133.33 MHz)
        perf_raster::add(&perf_raster::FRAMES, 1);
        perf_raster::add(
            &perf_raster::BUSY_US,
            u64::from(status_word(&c, RS_BUSY)) * 3 / 400,
        );
    }
    if state & ST_ABORTED != 0 {
        log::warn!("MiSTer compositor: the rasterizer stopped a frame that made no progress");
        return Some(false);
    }
    if state != 0 {
        if !rs.warned {
            log::warn!("MiSTer compositor: the rasterizer refused a frame (state {state:#x})");
            rs.warned = true;
        }
        return Some(false);
    }
    log::trace!(
        "MiSTer compositor: rasterized {} quads in {:?} ({} core clocks)",
        pending.quads,
        pending.start.elapsed(),
        status_word(&c, RS_BUSY)
    );
    Some(true)
}

// ---------------------------------------------------------------------------
// Uploads ahead

/// A decoded image the rasterizer may draw soon, made resident ahead
/// ([`upload_ahead`]): the texture loader's decode, held as the renderer's
/// texels until a frame makes its texture.
pub trait AheadTexels: Send + Sync {
    /// The decode of a file the texels are, kept whole
    /// ([`crate::core::renderer::decode_name`]: the file as it was read),
    /// their size and the generation of the pixels held; `None` once they
    /// are no longer held as such.
    fn whole(&self) -> Option<(u64, u32, u32, u64)>;
    /// Copies the texels from texel `at` into `out`: false when the pixels
    /// of `generation` are no longer held (made into a texture, released).
    fn read(&self, generation: u64, at: usize, out: &mut [u32]) -> bool;
}

/// Bytes from which a decode is made resident ahead: below, its upload in
/// the frame that first draws it takes under about 15 ms.
pub const AHEAD_MIN_BYTES: usize = 1 << 20;
/// Decodes waiting at most (the oldest given up first).
pub const AHEAD_JOBS: usize = 8;
/// Texels written at a time, while the core draws no frame (32 KiB, under
/// a millisecond at `/dev/mem`'s rate: what a frame given to the core may
/// wait for).
const AHEAD_CHUNK: usize = 8192;
/// How often the thread looks whether the core finished its frame.
const AHEAD_POLL: Duration = Duration::from_millis(1);
/// How often it looks whether the main thread got the state it waits for.
const AHEAD_YIELD: Duration = Duration::from_micros(100);
/// How long a chunk waits for the core to be idle before its decode is
/// given up.
#[cfg(not(test))]
const AHEAD_GIVE_UP: Duration = Duration::from_secs(3);
#[cfg(test)]
const AHEAD_GIVE_UP: Duration = Duration::from_millis(20);

/// The decodes handed over and the compositor whose rasterizer answered.
struct Ahead {
    comp: Option<Weak<Compositor>>,
    jobs: std::collections::VecDeque<Weak<dyn AheadTexels>>,
}

static AHEAD: std::sync::Mutex<Ahead> = std::sync::Mutex::new(Ahead {
    comp: None,
    jobs: std::collections::VecDeque::new(),
});

thread_local! {
    /// The chunk read from a decode before it is written (the texture
    /// loader's thread, from its first decode written ahead).
    static AHEAD_BUF: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}
/// A compositor's rasterizer answered: the texture loader hands its large
/// decodes over (one atomic load per decode otherwise).
static AHEAD_ON: AtomicBool = AtomicBool::new(false);

/// Whether the texture loader's large decodes are made resident ahead now
/// (a compositor's rasterizer answered).
#[must_use]
pub fn uploads_ahead() -> bool {
    AHEAD_ON.load(Ordering::Acquire)
}

/// The texture loader's decode `texels` (a file's whole decode of
/// [`AHEAD_MIN_BYTES`] or more) is to be made resident ahead
/// ([`write_ahead_jobs`], once the loader has nothing to decode): the
/// frame that first draws it finds it there, or writes only what is left
/// of it (see the module docs). At most [`AHEAD_JOBS`] wait, held weakly,
/// the oldest given up first; one handed over again is not queued twice.
/// Whether it was queued; nothing without a rasterizer.
#[must_use]
pub fn upload_ahead(texels: Weak<dyn AheadTexels>) -> bool {
    if !uploads_ahead() {
        return false;
    }
    let mut ahead = lock(&AHEAD);
    if ahead.jobs.iter().any(|j| Weak::ptr_eq(j, &texels)) {
        return false;
    }
    if ahead.jobs.len() >= AHEAD_JOBS {
        ahead.jobs.pop_front();
    }
    ahead.jobs.push_back(texels);
    true
}

/// Whether decodes handed over wait to be written ([`write_ahead_jobs`]):
/// one atomic load without a rasterizer.
#[must_use]
pub fn ahead_pending() -> bool {
    uploads_ahead() && !lock(&AHEAD).jobs.is_empty()
}

/// The texture loader's thread, with nothing to decode: writes the decodes
/// handed over ([`upload_ahead`]) into the core's memory, one after the
/// other, while the core draws no frame, until `stop` (a decode to make,
/// the loader's end) says otherwise: the one being written is then taken
/// up again where it stopped, next time. No thread of its own: the
/// writes take the CPU time the loader's decodes would, never a third
/// core's worth beside the frames and the decodes.
pub fn write_ahead_jobs(stop: &dyn Fn() -> bool) {
    if !uploads_ahead() {
        return;
    }
    let comp = {
        let mut ahead = lock(&AHEAD);
        if ahead.jobs.is_empty() {
            return;
        }
        let Some(comp) = ahead.comp.as_ref().and_then(Weak::upgrade) else {
            // (the compositor went: nothing until a rasterizer answers again)
            AHEAD_ON.store(false, Ordering::Release);
            ahead.jobs.clear();
            return;
        };
        comp
    };
    AHEAD_BUF.with_borrow_mut(|buf| {
        if buf.is_empty() {
            buf.resize(AHEAD_CHUNK, 0);
        }
        loop {
            let Some(job) = lock(&AHEAD).jobs.pop_front() else {
                return;
            };
            match write_ahead(&comp, &job, buf, stop) {
                AheadEnd::Done => {}
                AheadEnd::Stopped => {
                    // (taken up again next time, from where it stopped)
                    lock(&AHEAD).jobs.push_front(job);
                    return;
                }
                AheadEnd::Off => {
                    lock(&AHEAD).jobs.clear();
                    AHEAD_ON.store(false, Ordering::Release);
                    return;
                }
            }
        }
    });
}

/// What writing a decode ahead came to ([`write_ahead`]).
#[derive(Debug, PartialEq, Eq)]
enum AheadEnd {
    /// Written, there already, given up or no longer held.
    Done,
    /// `stop` said so: to be taken up again.
    Stopped,
    /// The rasterizer is gone.
    Off,
}

/// What a chunk written ahead came to ([`write_chunk`]).
enum Chunk {
    /// Written; all of the decode with it.
    Written { last: bool },
    /// The core draws a frame: not written.
    Busy,
    /// The place is no longer this thread's (a frame wrote the rest, or let
    /// it go).
    Gone,
    /// The rasterizer is gone.
    Off,
}

/// Writes the decode `job` into a place of its own among the textures (or
/// goes on with the one it stopped in), a chunk of `buf` at a time, each
/// while the core draws no frame and no frame waits for the state (the
/// state held: no frame starts meanwhile). Done when the decode is no
/// longer held (a frame made its texture), when the core drew for
/// [`AHEAD_GIVE_UP`] without a pause, or when a frame wrote the rest;
/// stopped when `stop` says so. What was written stays for a frame to
/// finish (`raster_texture`) or for this to go on with, let go as any
/// texture otherwise.
fn write_ahead(
    c: &Compositor,
    job: &Weak<dyn AheadTexels>,
    buf: &mut [u32],
    stop: &dyn Fn() -> bool,
) -> AheadEnd {
    // (the decode is held only while a chunk is read: one released
    // meanwhile goes at once)
    let Some((source, width, height, generation)) = job.upgrade().and_then(|t| t.whole()) else {
        return AheadEnd::Done;
    };
    let key = RasterKey {
        id: 0,
        version: 0,
        width,
        height,
        source,
    };
    let Some(n) = width
        .checked_mul(height)
        .and_then(|n| usize::try_from(n).ok())
    else {
        return AheadEnd::Done;
    };
    let (offset, mut at) = match place_ahead(c, key) {
        Ok(Some(place)) => place,
        Ok(None) => return AheadEnd::Done,
        Err(()) => return AheadEnd::Off,
    };
    // (whole 16-byte groups: the uncached copy's aligned stores)
    let chunk_len = (buf.len() & !3).max(4).min(buf.len());
    let start = Instant::now();
    let mut waited = Duration::ZERO;
    let mut out = AheadEnd::Done;
    'chunks: while at < n {
        let len = (n - at).min(chunk_len);
        if !job
            .upgrade()
            .is_some_and(|t| t.read(generation, at, &mut buf[..len]))
        {
            break;
        }
        let mut idle_for = Duration::ZERO;
        loop {
            if stop() {
                out = AheadEnd::Stopped;
                break 'chunks;
            }
            // (a frame waiting for the state goes first)
            if MAIN_WAITS.load(Ordering::Acquire) > 0 {
                std::thread::sleep(AHEAD_YIELD);
                continue;
            }
            match write_chunk(c, (key, offset), (at, n), &buf[..len]) {
                Chunk::Written { last } => {
                    at += len;
                    if last {
                        log::debug!(
                            "MiSTer compositor: a {width}x{height} picture made resident ahead in {} ms ({} ms waiting for the core)",
                            start.elapsed().as_millis(),
                            waited.as_millis()
                        );
                        return AheadEnd::Done;
                    }
                    break;
                }
                Chunk::Busy if idle_for < AHEAD_GIVE_UP => {
                    std::thread::sleep(AHEAD_POLL);
                    idle_for += AHEAD_POLL;
                    waited += AHEAD_POLL;
                }
                Chunk::Busy => break 'chunks,
                Chunk::Gone => return AheadEnd::Done,
                Chunk::Off => return AheadEnd::Off,
            }
        }
    }
    // not all written (stopped, the decode made into a texture or let go,
    // or the core never paused): what was written stays for a frame that
    // draws it to write the rest, or for this to go on with, or to be let
    // go as any texture
    let mut st = lock(&c.state);
    let rs = &mut st.raster;
    let frame = rs.frame;
    if let Some(t) = rs.textures.iter_mut().find(|t| ahead_of(t, key, offset)) {
        t.ahead = false;
        t.used = frame;
    }
    out
}

/// Whether `t` is the place being written ahead with `key` at `offset`.
fn ahead_of(t: &Resident, key: RasterKey, offset: u32) -> bool {
    t.ahead && t.offset == offset && t.key == key
}

/// A place for the decode `key` among the textures, written ahead until
/// all written, and the texels written there already (a place left part
/// written is gone on with): `Ok(None)` when it is there already, or has
/// no room; `Err` when the rasterizer is gone.
fn place_ahead(c: &Compositor, key: RasterKey) -> Result<Option<(u32, usize)>, ()> {
    let mut st = lock(&c.state);
    if st.raster.ready != Some(true) || !c.active.load(Ordering::Acquire) {
        return Err(());
    }
    let rs = &mut st.raster;
    let Some(bytes) = key
        .width
        .checked_mul(key.height)
        .and_then(|n| n.checked_mul(4))
    else {
        return Ok(None);
    };
    if let Some(t) = rs.textures.iter_mut().find(|t| same_texels(&t.key, &key)) {
        if !t.writing || t.ahead {
            return Ok(None);
        }
        // (left part written: gone on with)
        t.ahead = true;
        return Ok(Some((t.offset, t.written as usize)));
    }
    if bytes > rs.room {
        return Ok(None);
    }
    let Some(offset) = rs.room_for(bytes) else {
        return Ok(None);
    };
    let used = rs.frame;
    rs.textures.push(Resident {
        key,
        offset,
        bytes,
        used,
        writing: true,
        written: 0,
        ahead: true,
    });
    Ok(Some((offset, 0)))
}

/// Writes `chunk`, texels `at` of the `n` of the decode `key` written
/// ahead at `offset`, when the core draws no frame (the state held while
/// it is written: no frame starts meanwhile).
fn write_chunk(
    c: &Compositor,
    (key, offset): (RasterKey, u32),
    (at, n): (usize, usize),
    chunk: &[u32],
) -> Chunk {
    let mut st = lock(&c.state);
    if st.raster.ready != Some(true) || !c.active.load(Ordering::Acquire) {
        return Chunk::Off;
    }
    let Some(i) = st
        .raster
        .textures
        .iter()
        .position(|t| ahead_of(t, key, offset))
    else {
        return Chunk::Gone;
    };
    let idle = st
        .raster
        .pending
        .as_ref()
        .is_none_or(|p| status_word(c, RS_SEQ) == p.seq);
    if !idle {
        return Chunk::Busy;
    }
    let Some(map) = mapping(c, st.raster.room) else {
        return Chunk::Off;
    };
    #[cfg(feature = "perf-stats")]
    let _write = crate::core::perf_stats::DdrWrite::start("ahead", (chunk.len() * 4) as u64);
    map.copy_from(offset as usize + at * 4, bytemuck::cast_slice(chunk));
    // drained on this thread's processor (a `dsb` waits for its own
    // stores only): the main thread's barrier before the doorbell does not
    // cover them
    c.mem.write_barrier();
    let frame = st.raster.frame;
    let t = &mut st.raster.textures[i];
    let end = at + chunk.len();
    #[allow(clippy::cast_possible_truncation)] // (at most `n`, a `u32`)
    let written = end as u32;
    t.written = written;
    if end == n {
        // (all written: drawn from now on)
        t.writing = false;
        t.ahead = false;
        t.used = frame;
    }
    Chunk::Written { last: end == n }
}

/// `perf-stats` builds: the scanout's underrun lines counted while the core
/// drew this frame (and before it since the last count), with the frame's
/// cap and uploads (the board's diagnosis of the rate cap).
#[cfg(feature = "perf-stats")]
fn log_underruns(c: &Compositor, rs: &mut RasterState, before: u32, flags: u32) {
    let after = c.mem.status().underruns;
    let between = rs.underruns.map_or(0, |u| before.wrapping_sub(u));
    let during = after.wrapping_sub(before);
    if between != 0 || during != 0 {
        log::info!(
            "MiSTer compositor: scanout underruns at {} us: {between} lines before a rasterized \
             frame, {during} while it was drawn (cap {}, {} bytes uploaded for it)",
            realtime_us(),
            flags >> 8 & 0xFF,
            rs.uploaded
        );
    }
    rs.underruns = Some(after);
}

/// `perf-stats` builds, at a frame's page status: the core's underrun
/// events since the last read ([`log_events`]); once the rasterizer
/// answered, the scanout's underrun lines counted since the last count,
/// with the page the UI layer shows.
#[cfg(feature = "perf-stats")]
pub(super) fn note_underruns(st: &mut State, mem: &super::Mem, s: &abi::Status) {
    frame_clock(
        &mut st.raster,
        s.frame,
        crate::core::perf_stats::realtime_ns(),
    );
    // (the first read sets where the events start)
    if s.underruns != st.raster.event_lines || st.raster.events.is_none() {
        log_events(&mut st.raster, mem, s);
    }
    let underruns = s.underruns;
    if st.raster.ready != Some(true) {
        return;
    }
    let more = st.raster.underruns.map_or(0, |u| underruns.wrapping_sub(u));
    if more != 0 {
        log::info!(
            "MiSTer compositor: scanout underruns at {} us: {more} lines by a frame's start \
             ({} page shown)",
            realtime_us(),
            if st.ui_size == PageSize::Full {
                "full-size"
            } else {
                "half-size"
            }
        );
    }
    st.raster.underruns = Some(underruns);
}

/// `perf-stats` builds: the realtime clock in microseconds (the frame
/// log's and the board scripts' marks').
#[cfg(feature = "perf-stats")]
fn realtime_us() -> u64 {
    crate::core::perf_stats::realtime_ns() / 1000
}

/// `perf-stats` builds: an HDMI frame at 1080p60 and one of its 1,125
/// lines, in nanoseconds, and the lines from the vertical sync (where the
/// core counts a frame) to the first active one (sync and back porch,
/// CEA-861): the underrun events' times (an estimate in other modes).
#[cfg(feature = "perf-stats")]
const FRAME_NS: u64 = 16_666_667;
#[cfg(feature = "perf-stats")]
const LINE_NS: u64 = FRAME_NS / 1125;
#[cfg(feature = "perf-stats")]
const SYNC_LINES: u64 = 41;

/// `perf-stats` builds: the core showed `frame` at `now_ns` (realtime), so
/// it started then at the latest: the estimate of the frames' starts
/// follows the earliest reads (the page flip's, right after the frame
/// counter moved), and creeps 1 us later a read, for the clocks' drift.
#[cfg(feature = "perf-stats")]
fn frame_clock(rs: &mut RasterState, frame: u32, now_ns: u64) {
    let at = rs.clock.map_or(now_ns, |(f, t)| {
        let at = t.saturating_add(u64::from(frame.wrapping_sub(f)).saturating_mul(FRAME_NS));
        if at > now_ns {
            now_ns
        } else {
            at + (now_ns - at).min(1_000)
        }
    });
    rs.clock = Some((frame, at));
}

/// `perf-stats` builds: the layers of an underrun event's mask.
#[cfg(feature = "perf-stats")]
fn layers(mask: u32) -> String {
    let names = ["UI", "background", "layer2", "video"];
    let s: Vec<&str> = (0..4)
        .filter(|i| mask & 1 << i != 0)
        .map(|i| names[i])
        .collect();
    if s.is_empty() {
        "none".into()
    } else {
        s.join("+")
    }
}

/// `perf-stats` builds, the underrun lines having moved (core 2.2): the
/// core's underrun events since the last read, one line each, with their
/// time estimated from the frame clock ([`frame_clock`]) and the CPU's
/// writes into the DDR around them ([`crate::core::perf_stats::ddr_spans`]).
/// One read of the event count, the events' words only when it moved.
#[cfg(feature = "perf-stats")]
fn log_events(rs: &mut RasterState, mem: &super::Mem, s: &abi::Status) {
    use std::fmt::Write as _;
    if s.version >> 16 != abi::MAJOR_NO_SPRITES || s.version & 0xFFFF < abi::MINOR_EVENTS {
        rs.event_lines = s.underruns;
        return;
    }
    let base = (abi::STAT_ADDR - abi::DESC_ADDR) as usize;
    let count = mem.desc.read_u32_volatile(base + abi::S_EV_COUNT);
    let Some(seen) = rs.events.replace(count) else {
        rs.event_lines = s.underruns;
        return;
    };
    if count == seen {
        // (the core writes the count after the lines: read again)
        return;
    }
    rs.event_lines = s.underruns;
    let new = count.wrapping_sub(seen);
    if new > abi::EV_SLOTS {
        log::info!(
            "MiSTer compositor: {} underrun events not read",
            new - abi::EV_SLOTS
        );
    }
    for k in count.wrapping_sub(new.min(abi::EV_SLOTS))..count {
        let at = base + abi::S_EVENTS + (k % abi::EV_SLOTS) as usize * abi::EV_BYTES;
        let w = [0, 4, 8, 12].map(|o| mem.desc.read_u32_volatile(at + o));
        let e = abi::UnderrunEvent::from_words(w);
        let start = rs.clock.map_or(0, |(f, t)| {
            t.saturating_sub(u64::from(f.wrapping_sub(e.frame)).saturating_mul(FRAME_NS))
                + (SYNC_LINES + u64::from(e.line)) * LINE_NS
        });
        let end = start + u64::from(e.lines) * LINE_NS;
        let mut writes = String::new();
        crate::core::perf_stats::ddr_spans(start.saturating_sub(1_000_000), end, |d| {
            let ms = |t: u64| (t as f64 - start as f64) / 1e6;
            let _ = write!(writes, "{} {} B {:+.1}..", d.kind, d.bytes, ms(d.start_ns));
            let _ = if d.end_ns == u64::MAX {
                write!(writes, "running, ")
            } else {
                write!(writes, "{:+.1} ms, ", ms(d.end_ns))
            };
        });
        log::info!(
            "MiSTer compositor: underrun event {k} at {} us: frame {} line {}, {} lines, late {} of {}, \
             waits {}/{} clocks, fetching {} (state {}){}{}; CPU writes: {}",
            start / 1000,
            e.frame,
            e.line,
            e.lines,
            layers(e.late),
            layers(e.shown),
            e.wait1,
            e.wait2,
            e.fetch,
            e.state,
            if e.half { ", half page" } else { "" },
            if e.raster { ", rasterizer" } else { "" },
            if writes.is_empty() {
                "none"
            } else {
                writes.trim_end_matches(", ")
            }
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_layout_is_the_cores() {
        // model/mst_raster.c's mst_rquad_pack of the same quad
        let q = RasterQuad {
            px0: 3,
            py0: 4,
            px1: 5,
            py1: 6,
            texture: Some(RasterTexture {
                base: 0x3601_0000,
                stride: 400,
                width: 100,
                height: 10,
            }),
            linear: true,
            u0: -0x8000,
            du: 0x1_0000,
            v0: 0x4000,
            dv: 0x2_0000,
            color: 0x1122_3344,
            blend: RasterBlend::Over,
            keep: true,
            affine: None,
        };
        let d = pack(&q, 0);
        assert_eq!(d[0], 1 | 1 << 4 | 1 << 5 | 1 << 8);
        assert_eq!(d[1], 3 | 4 << 16);
        assert_eq!(d[2], 5 | 6 << 16);
        assert_eq!(d[3], 0x3601_0000);
        assert_eq!(d[4], 400);
        assert_eq!(d[5], 0x000A_0064);
        assert_eq!(d[7], 0xFFFF_8000);
        assert_eq!(d[11], 0x1122_3344);
        let copy = RasterQuad {
            blend: RasterBlend::Copy,
            texture: None,
            linear: false,
            keep: false,
            ..q
        };
        assert_eq!(pack(&copy, 0)[0], 1 | 1 << 6);
        // a turned triangle (AFFINE): op 2, its table's first row, the
        // 32.32 steps in the steppers' words
        let turned = RasterQuad {
            affine: Some(crate::core::renderer::raster::RasterAffine {
                rows: (3, 9),
                su: -0x1_8000_0000,
                sv: 0x2_0000_0001,
            }),
            ..q
        };
        let d = pack(&turned, 0x3601_0000);
        assert_eq!(d[0], 2 | 1 << 4 | 1 << 5 | 1 << 8);
        assert_eq!(d[6], 0x3601_0000 + 3 * 32);
        assert_eq!((d[7], d[8]), (0x8000_0000, 0xFFFF_FFFE));
        assert_eq!((d[9], d[10]), (1, 2));
        // its rows: x0 | x1 << 16, 0, u, v
        let row = table_row(&RasterRow {
            x0: 5,
            x1: 9,
            u: -1,
            v: 0x1_0000_0002,
        });
        assert_eq!(row, [5 | 9 << 16, 0, 0xFFFF_FFFF, 0xFFFF_FFFF, 2, 1, 0, 0]);
    }

    #[test]
    fn control_block_layout_is_the_cores() {
        let c = control(
            7,
            0x3600_0000,
            3,
            0x2200_0000,
            7680,
            (0, 0, 960, 540),
            0xFF00_0000,
            0x1000,
        );
        assert_eq!(c[0], 7);
        assert_eq!(c[2], 3);
        assert_eq!(c[4], 7680);
        assert_eq!(c[5], 0);
        assert_eq!(c[6], 0x021C_03C0);
        // a part of the page: `x | y << 16`, `w | h << 16`
        let c = control(
            7,
            0x3600_0000,
            3,
            0x2200_0000,
            7680,
            (100, 50, 300, 200),
            0xFF00_0000,
            0x1000,
        );
        assert_eq!(c[5], 0x0032_0064);
        assert_eq!(c[6], 0x00C8_012C);
        // flags at 0x1C: the rate cap in bits 15:8 (MST_RC_PACE)
        assert_eq!(c[7], 0x1000);
        assert_eq!(c[8], 0xFF00_0000);
        assert_eq!(c[15], 0x5254_534D);
    }

    #[test]
    fn a_rasterizer_that_stops_answering_is_probed_again() {
        use super::super::tests::{dev_mem, put, status, with_pages};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicU32};
        let _lock = crate::core::test_lock::lock();
        let off = |o: usize| u32::try_from(o).unwrap();
        let (tmp, mut file) = dev_mem();
        file.set_len(u64::from(ARENA_ADDR + TEX_OFF + TEX_MAX))
            .unwrap();
        let pages = with_pages(tmp.path(), &mut file);
        assert!(super::super::use_pages(pages));
        // the core's DDR3 clear done, its rasterizer's status block
        let mut s = status(100, 0);
        s[abi::S_STATE / 4] |= abi::ST_DDR3_CLEARED;
        put(&mut file, abi::STAT_ADDR, &s);
        put(
            &mut file,
            abi::DESC_ADDR + off(RS_OFF),
            &[RS_MAGIC, abi::MAJOR_NO_SPRITES << 16 | 2, 5, 0],
        );
        // a core answering each new sequence while `answer` is set
        let answer = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(AtomicU32::new(0));
        let core = {
            let (answer, stop, state) = (answer.clone(), stop.clone(), state.clone());
            let mut file = file.try_clone().unwrap();
            std::thread::spawn(move || {
                use super::super::tests::get;
                while !stop.load(Ordering::Relaxed) {
                    let seq = get(&mut file, abi::DESC_ADDR + off(RC_OFF), 1)[0];
                    if answer.load(Ordering::Relaxed) && seq != 0 {
                        // (the state before the sequence, as the core's
                        // status is read)
                        let rs = abi::DESC_ADDR + off(RS_OFF);
                        put(
                            &mut file,
                            rs + off(RS_STATE),
                            &[state.load(Ordering::Relaxed)],
                        );
                        put(&mut file, rs + off(RS_SEQ), &[seq]);
                    }
                    std::thread::sleep(Duration::from_micros(200));
                }
            })
        };
        assert!(raster_ready(), "probed: the rasterizer answers");
        let frame = RasterFrame {
            rows: &[],
            width: 960,
            height: 540,
            area: crate::core::renderer::Rect::new(0, 0, 960, 540),
            clear: 0xFF00_0000,
            quads: &[],
        };
        // a frame it does not answer: the CPU's frames, no probe meanwhile
        answer.store(false, Ordering::Relaxed);
        assert!(raster_start(&frame, 1).is_some());
        assert_eq!(raster_finish(), Some(false));
        assert!(!raster_ready());
        let c = current().unwrap();
        let since = |d: Duration| Instant::now().checked_sub(d).unwrap();
        // asked again once the wait is over: still silent, the wait doubles
        lock(&c.state).raster.lost = Some((since(RETRY_FIRST), RETRY_FIRST));
        assert!(!raster_ready());
        assert_eq!(
            lock(&c.state).raster.lost.map(|(_, w)| w),
            Some(RETRY_FIRST * 2)
        );
        assert!(!raster_ready(), "not asked again before the doubled wait");
        // it answers again: the frames are its own
        answer.store(true, Ordering::Relaxed);
        lock(&c.state).raster.lost = Some((since(RETRY_FIRST * 2), RETRY_FIRST * 2));
        assert!(raster_ready());
        assert!(lock(&c.state).raster.lost.is_none());
        assert!(raster_start(&frame, 1).is_some());
        assert_eq!(raster_finish(), Some(true));
        // a frame its watchdog stopped: not drawn, the rasterizer kept
        state.store(ST_ABORTED, Ordering::Relaxed);
        assert!(raster_ready());
        assert!(raster_start(&frame, 1).is_some());
        assert_eq!(raster_finish(), Some(false));
        state.store(0, Ordering::Relaxed);
        assert!(raster_ready());
        assert!(raster_start(&frame, 1).is_some());
        assert_eq!(raster_finish(), Some(true));
        stop.store(true, Ordering::Relaxed);
        core.join().unwrap();
        super::super::release();
        // the probes that answered turned the uploads ahead on: off again
        // for the next test (process-wide)
        AHEAD_ON.store(false, Ordering::Release);
        let mut ahead = lock(&AHEAD);
        ahead.jobs.clear();
        ahead.comp = None;
    }

    #[test]
    fn the_rate_cap_follows_the_page_shown() {
        assert_eq!(pace(PageSize::Full), paces().0 << 8);
        assert_eq!(
            pace(PageSize::Half(crate::core::renderer::HalfPlace::default())),
            paces().1 << 8
        );
    }

    #[test]
    fn room_takes_the_least_recently_used_back() {
        let key = |id| RasterKey {
            id,
            version: 0,
            width: 1,
            height: 1,
            source: 0,
        };
        let mut rs = RasterState {
            room: 3 * ALIGN,
            frame: 5,
            ..RasterState::default()
        };
        for (i, used) in [(0u64, 1u64), (1, 4), (2, 5)] {
            let off = rs.room_for(ALIGN).unwrap();
            rs.textures.push(Resident {
                key: key(i),
                offset: off,
                bytes: ALIGN,
                used,
                writing: false,
                written: 0,
                ahead: false,
            });
        }
        // full: the oldest (used at frame 1) goes, not the one this frame uses
        let off = rs.room_for(ALIGN).unwrap();
        assert_eq!(off, TEX_OFF);
        assert!(rs.find(&key(0)).is_none() && rs.find(&key(2)).is_some());
        // nothing but this frame's: no room
        for t in &mut rs.textures {
            t.used = 5;
        }
        rs.textures.push(Resident {
            key: key(9),
            offset: off,
            bytes: ALIGN,
            used: 5,
            writing: false,
            written: 0,
            ahead: false,
        });
        assert!(rs.room_for(ALIGN).is_none());
    }

    /// A decode of the texture loader standing in for `TextureDataShared`.
    struct Decode {
        texels: Vec<u32>,
        held: AtomicBool,
    }

    impl AheadTexels for Decode {
        fn whole(&self) -> Option<(u64, u32, u32, u64)> {
            self.held.load(Ordering::Acquire).then_some((42, 4, 3, 7))
        }

        fn read(&self, generation: u64, at: usize, out: &mut [u32]) -> bool {
            if generation != 7 || !self.held.load(Ordering::Acquire) {
                return false;
            }
            out.copy_from_slice(&self.texels[at..at + out.len()]);
            true
        }
    }

    /// A decode made into a texture after its first chunk was read.
    struct Taken {
        decode: Arc<Decode>,
        reads: std::sync::atomic::AtomicUsize,
    }

    impl AheadTexels for Taken {
        fn whole(&self) -> Option<(u64, u32, u32, u64)> {
            self.decode.whole()
        }

        fn read(&self, generation: u64, at: usize, out: &mut [u32]) -> bool {
            self.reads.fetch_add(1, Ordering::Relaxed) == 0 && self.decode.read(generation, at, out)
        }
    }

    /// A compositor over a sparse file standing in for `/dev/mem`, its
    /// rasterizer answered (`room` bytes of textures).
    fn with_rasterizer(room: u32) -> (tempfile::NamedTempFile, std::fs::File, Compositor) {
        let (f, file) = super::super::tests::dev_mem();
        file.set_len(u64::from(ARENA_ADDR + TEX_OFF + room))
            .unwrap();
        let mem = super::super::Mem::open(f.path()).unwrap();
        let c = Compositor::new(mem, (1920, 1080), abi::Status::default());
        c.active.store(true, Ordering::Release);
        {
            let mut st = lock(&c.state);
            st.raster.ready = Some(true);
            st.raster.room = room;
            st.raster.frame = 3;
        }
        (f, file, c)
    }

    fn decode() -> Arc<Decode> {
        Arc::new(Decode {
            texels: (0..12).map(|i| 0xFF00_0000 | (i * 0x1_0101)).collect(),
            held: AtomicBool::new(true),
        })
    }

    fn file_key(id: u64) -> RasterKey {
        RasterKey {
            id,
            version: 0,
            width: 4,
            height: 3,
            source: 42,
        }
    }

    fn job(d: &Arc<Decode>) -> Weak<dyn AheadTexels> {
        let weak: Weak<Decode> = Arc::downgrade(d);
        weak
    }

    #[test]
    fn a_decode_written_ahead_is_a_texture_of_its_file() {
        // (`MAIN_WAITS` and `AHEAD` are the process's)
        let _lock = crate::core::test_lock::lock();
        let (_f, mut file, c) = with_rasterizer(16 * ALIGN);
        let d = decode();
        // a chunk of 4 texels at a time (16 bytes): three writes
        assert_eq!(
            write_ahead(&c, &job(&d), &mut [0; 5], &|| false),
            AheadEnd::Done
        );
        let st = lock(&c.state);
        let t = &st.raster.textures[0];
        assert!(!t.writing);
        let words = super::super::tests::get(&mut file, ARENA_ADDR + t.offset, 12);
        assert_eq!(words, d.texels);
        // found for any texture of that file at that size, not for another
        // texture's texels
        assert_eq!(st.raster.find(&file_key(9)), Some(0));
        let other = RasterKey {
            source: 0,
            ..file_key(9)
        };
        assert_eq!(st.raster.find(&other), None);
        let level = RasterKey {
            width: 2,
            ..file_key(9)
        };
        assert_eq!(st.raster.find(&level), None);
        drop(st);
        // written once
        assert_eq!(
            write_ahead(&c, &job(&d), &mut [0; 5], &|| false),
            AheadEnd::Done
        );
        assert_eq!(lock(&c.state).raster.textures.len(), 1);
        // a decode made into a texture midway: what was written stays for
        // the frame to finish
        lock(&c.state).raster.textures.clear();
        let taken = Arc::new(Taken {
            decode: decode(),
            reads: std::sync::atomic::AtomicUsize::new(0),
        });
        let weak: Weak<Taken> = Arc::downgrade(&taken);
        assert_eq!(
            write_ahead(&c, &(weak as Weak<dyn AheadTexels>), &mut [0; 5], &|| false),
            AheadEnd::Done
        );
        {
            let st = lock(&c.state);
            let t = &st.raster.textures[0];
            assert!(t.writing && !t.ahead && t.written == 4);
            assert_eq!(st.raster.find(&file_key(9)), None);
        }
        // a decode no longer held: nothing
        let gone = decode();
        gone.held.store(false, Ordering::Release);
        lock(&c.state).raster.textures.clear();
        assert_eq!(
            write_ahead(&c, &job(&gone), &mut [0; 5], &|| false),
            AheadEnd::Done
        );
        assert!(lock(&c.state).raster.textures.is_empty());
    }

    /// With the write-combined window (`super::super::fast`), the uploads
    /// go through it, not through `/dev/mem`, and every doorbell drains the
    /// stores first (the PL310's cache sync written).
    #[test]
    fn the_write_combined_window_takes_the_uploads() {
        use std::os::unix::fs::FileExt;
        // (`MAIN_WAITS` and `AHEAD` are the process's)
        let _lock = crate::core::test_lock::lock();
        let len = (TEX_OFF + 16 * ALIGN) as usize;
        let wc = tempfile::tempfile().unwrap();
        wc.set_len(len as u64).unwrap();
        let l2 = super::super::fast::tests::l2c(0x4100_30C9);
        l2.write_all_at(&[0xFF; 4], 0x730).unwrap();
        let map = DeviceMap::map(&wc, len, 0, true).unwrap();
        super::super::fast::set_for_test(Some(super::super::fast::FastMap::for_test(
            ARENA_ADDR, map, &l2,
        )));
        let (_f, mut file, c) = with_rasterizer(16 * ALIGN);
        super::super::fast::set_for_test(None);
        let d = decode();
        assert_eq!(
            write_ahead(&c, &job(&d), &mut [0; 5], &|| false),
            AheadEnd::Done
        );
        let offset = lock(&c.state).raster.textures[0].offset;
        let mut bytes = [0u8; 48];
        wc.read_exact_at(&mut bytes, u64::from(offset)).unwrap();
        let words: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_ne_bytes(*w))
            .collect();
        assert_eq!(words, d.texels);
        // not through `/dev/mem`
        assert!(
            super::super::tests::get(&mut file, ARENA_ADDR + offset, 12)
                .iter()
                .all(|&w| w == 0)
        );
        // the loader drained its own stores (its processor's `dsb`)
        let synced = || {
            let mut sync = [0u8; 4];
            l2.read_exact_at(&mut sync, 0x730).unwrap();
            l2.write_all_at(&[0xFF; 4], 0x730).unwrap();
            sync == [0; 4]
        };
        assert!(synced());
        // each doorbell drains the window first: the control block, the
        // descriptor table
        kick(&c, &[0; RC_WORDS]);
        assert!(synced());
        c.mem.clear_table();
        assert!(synced());
    }

    #[test]
    fn nothing_is_written_ahead_while_the_core_draws() {
        // (`MAIN_WAITS` and `AHEAD` are the process's)
        let _lock = crate::core::test_lock::lock();
        let (_f, mut file, c) = with_rasterizer(16 * ALIGN);
        // a frame given to the core, its status not there yet
        lock(&c.state).raster.pending = Some(Pending {
            seq: 5,
            quads: 1,
            start: Instant::now(),
            #[cfg(feature = "perf-stats")]
            flags: 0,
            #[cfg(feature = "perf-stats")]
            before: 0,
        });
        let d = decode();
        // given up after AHEAD_GIVE_UP: nothing written, its place left
        // to a frame or to be let go
        assert_eq!(
            write_ahead(&c, &job(&d), &mut [0; 5], &|| false),
            AheadEnd::Done
        );
        {
            let st = lock(&c.state);
            let t = &st.raster.textures[0];
            assert!(t.writing && !t.ahead && t.written == 0);
        }
        assert_eq!(
            super::super::tests::get(&mut file, ARENA_ADDR + TEX_OFF, 12),
            vec![0; 12]
        );
        // the frame drawn: written
        lock(&c.state).raster.textures.clear();
        let at = abi::DESC_ADDR + u32::try_from(RS_OFF + RS_SEQ).unwrap();
        super::super::tests::put(&mut file, at, &[5]);
        assert_eq!(
            write_ahead(&c, &job(&d), &mut [0; 5], &|| false),
            AheadEnd::Done
        );
        assert!(!lock(&c.state).raster.textures[0].writing);
        // the rasterizer given up: nothing more
        lock(&c.state).raster.textures.clear();
        lock(&c.state).raster.ready = Some(false);
        assert_eq!(
            write_ahead(&c, &job(&d), &mut [0; 5], &|| false),
            AheadEnd::Off
        );
        assert!(lock(&c.state).raster.textures.is_empty());
    }

    #[test]
    fn a_decode_made_into_a_texture_meanwhile_is_finished_by_the_frame() {
        let _lock = crate::core::test_lock::lock();
        let (_f, mut file, c) = with_rasterizer(16 * ALIGN);
        let d = decode();
        // half written ahead when a frame made its texture
        {
            let mut st = lock(&c.state);
            let offset = st.raster.room_for(48).unwrap();
            st.raster.textures.push(Resident {
                key: file_key(0),
                offset,
                bytes: 48,
                used: 3,
                writing: true,
                written: 4,
                ahead: true,
            });
        }
        super::super::install(c);
        let t = raster_texture(file_key(9), RasterTexels::Rgba(&d.texels)).unwrap();
        let c = current().unwrap();
        // the rest written in place, the texture no longer written ahead
        assert_eq!(
            super::super::tests::get(&mut file, t.base, 12)[4..],
            d.texels[4..]
        );
        assert_eq!(lock(&c.state).raster.textures.len(), 1);
        assert!(!lock(&c.state).raster.textures[0].writing);
        // the thread writing it ahead stops
        assert_eq!(
            write_ahead(&c, &job(&d), &mut [0; 5], &|| false),
            AheadEnd::Done
        );
        assert_eq!(lock(&c.state).raster.textures.len(), 1);
        drop(c);
        super::super::release();
    }

    /// The main thread waiting for the state, until dropped (a failed test
    /// too: the counter is the process's, the next tests would wait for it).
    struct MainWaits;

    impl MainWaits {
        fn new() -> Self {
            MAIN_WAITS.fetch_add(1, Ordering::AcqRel);
            Self
        }
    }

    impl Drop for MainWaits {
        fn drop(&mut self) {
            MAIN_WAITS.fetch_sub(1, Ordering::AcqRel);
        }
    }

    #[test]
    fn nothing_is_written_ahead_while_the_main_thread_waits_for_the_state() {
        let _lock = crate::core::test_lock::lock();
        let (_f, mut file, c) = with_rasterizer(16 * ALIGN);
        let c = Arc::new(c);
        let d = decode();
        let waits = MainWaits::new();
        let thread = {
            let (c, job) = (Arc::clone(&c), job(&d));
            std::thread::spawn(move || write_ahead(&c, &job, &mut [0; 4], &|| false))
        };
        // (its place taken, however long the thread takes to start)
        let start = Instant::now();
        while lock(&c.state).raster.textures.is_empty() {
            assert!(start.elapsed() < crate::test_support::WAIT, "no place");
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(30));
        // (nothing written)
        assert_eq!(lock(&c.state).raster.textures[0].written, 0);
        drop(waits);
        assert_eq!(thread.join().unwrap(), AheadEnd::Done);
        let t = &lock(&c.state).raster.textures[0];
        assert!(!t.writing);
        assert_eq!(
            super::super::tests::get(&mut file, ARENA_ADDR + t.offset, 12),
            d.texels
        );
    }

    #[test]
    fn a_decode_stopped_is_gone_on_with_where_it_stopped() {
        // (`MAIN_WAITS` and `AHEAD` are the process's)
        let _lock = crate::core::test_lock::lock();
        let (_f, mut file, c) = with_rasterizer(16 * ALIGN);
        let d = decode();
        // a decode to make after the first chunk
        let asked = std::cell::Cell::new(0);
        let stop = || {
            asked.set(asked.get() + 1);
            asked.get() > 1
        };
        assert_eq!(
            write_ahead(&c, &job(&d), &mut [0; 4], &stop),
            AheadEnd::Stopped
        );
        {
            let st = lock(&c.state);
            let t = &st.raster.textures[0];
            assert!(t.writing && !t.ahead && t.written == 4);
            assert_eq!(st.raster.find(&file_key(9)), None);
        }
        // taken up again from there
        assert_eq!(
            write_ahead(&c, &job(&d), &mut [0; 4], &|| false),
            AheadEnd::Done
        );
        let st = lock(&c.state);
        assert_eq!(st.raster.textures.len(), 1);
        let t = &st.raster.textures[0];
        assert!(!t.writing);
        assert_eq!(
            super::super::tests::get(&mut file, ARENA_ADDR + t.offset, 12),
            d.texels
        );
    }

    /// A decode of another file.
    struct Other(Arc<Decode>);

    impl AheadTexels for Other {
        fn whole(&self) -> Option<(u64, u32, u32, u64)> {
            self.0.whole().map(|(_, w, h, g)| (43, w, h, g))
        }

        fn read(&self, generation: u64, at: usize, out: &mut [u32]) -> bool {
            self.0.read(generation, at, out)
        }
    }

    #[test]
    fn the_loader_writes_the_decodes_handed_over_when_it_has_nothing_to_decode() {
        let _lock = crate::core::test_lock::lock();
        let (_f, mut file, c) = with_rasterizer(16 * ALIGN);
        let c = Arc::new(c);
        let (first, second) = (decode(), decode());
        // (another file)
        let second = Arc::new(Decode {
            texels: second.texels.iter().map(|t| t ^ 0xFF).collect(),
            held: AtomicBool::new(true),
        });
        let other = Arc::new(Other(Arc::clone(&second)));
        // nothing before a rasterizer answered
        assert!(!upload_ahead(job(&first)));
        assert!(lock(&AHEAD).jobs.is_empty());
        lock(&AHEAD).comp = Some(Arc::downgrade(&c));
        AHEAD_ON.store(true, Ordering::Release);
        assert!(upload_ahead(job(&first)));
        let weak: Weak<Other> = Arc::downgrade(&other);
        assert!(upload_ahead(weak));
        // a decode to make: none written, both kept
        write_ahead_jobs(&|| true);
        assert_eq!(lock(&AHEAD).jobs.len(), 2);
        write_ahead_jobs(&|| false);
        assert!(lock(&AHEAD).jobs.is_empty());
        let st = lock(&c.state);
        assert_eq!(st.raster.textures.len(), 2);
        for (t, d) in st.raster.textures.iter().zip([&first, &second]) {
            assert!(!t.writing);
            assert_eq!(
                super::super::tests::get(&mut file, ARENA_ADDR + t.offset, 12),
                d.texels
            );
        }
        drop(st);
        // the compositor gone: nothing more
        drop(c);
        assert!(upload_ahead(job(&first)));
        write_ahead_jobs(&|| false);
        assert!(!uploads_ahead());
        assert!(lock(&AHEAD).jobs.is_empty());
        lock(&AHEAD).comp = None;
    }

    #[test]
    fn places_written_ahead_are_not_let_go() {
        let mut rs = RasterState {
            room: 2 * ALIGN,
            frame: 9,
            ..RasterState::default()
        };
        for ahead in [true, false] {
            let offset = rs.room_for(ALIGN).unwrap();
            rs.textures.push(Resident {
                key: file_key(u64::from(ahead)),
                offset,
                bytes: ALIGN,
                used: 1,
                writing: true,
                written: 0,
                ahead,
            });
        }
        // the old one left half written goes, the one being written stays
        assert!(rs.room_for(ALIGN).is_some());
        assert_eq!(rs.textures.len(), 1);
        assert!(rs.textures[0].ahead);
        assert!(rs.room_for(2 * ALIGN).is_none());
    }

    /// A 512x512 PNG (1 MiB of texels: written ahead) of `shade` at `path`.
    fn big_png(path: &std::path::Path, shade: u8) {
        image::RgbaImage::from_pixel(512, 512, image::Rgba([shade, 1, 2, 255]))
            .save(path)
            .unwrap();
    }

    /// The first texel of the place all written for the decode `name`.
    fn written_ahead(c: &Compositor, file: &mut std::fs::File, name: u64) -> Option<u32> {
        let offset = lock(&c.state)
            .raster
            .textures
            .iter()
            .find(|t| t.key.source == name && !t.writing)?
            .offset;
        Some(super::super::tests::get(file, ARENA_ADDR + offset, 1)[0])
    }

    #[test]
    fn the_texture_loader_writes_its_decodes_and_the_ones_held_ahead() {
        use crate::core::resources::texture_data_manager::TextureDataManager;
        let _lock = crate::core::test_lock::lock();
        let (_f, mut file, c) = with_rasterizer(8 << 20);
        let c = Arc::new(c);
        let dir = tempfile::tempdir().unwrap();
        let (held, loaded) = (dir.path().join("held.png"), dir.path().join("loaded.png"));
        big_png(&held, 10);
        big_png(&loaded, 20);
        let m = TextureDataManager::new();
        // decoded before the rasterizer answered: held as texels
        let held_data = m.add(1, false);
        held_data.init_from_path(held.to_str().unwrap());
        assert!(held_data.load());
        // the rasterizer answers (`raster_ready`): the held decode handed
        // over, the loader woken
        lock(&AHEAD).comp = Some(Arc::downgrade(&c));
        AHEAD_ON.store(true, Ordering::Release);
        m.upload_held_ahead();
        // a decode of the loader's own thread
        let loaded_data = m.add(2, false);
        loaded_data.init_from_path(loaded.to_str().unwrap());
        m.load(&loaded_data, false);
        let wanted = [(&held_data, 0xFF0A_0102), (&loaded_data, 0xFF14_0102)];
        let start = Instant::now();
        while !wanted.iter().all(|&(data, texel)| {
            AheadTexels::whole(&**data.shared())
                .is_some_and(|(name, ..)| written_ahead(&c, &mut file, name) == Some(texel))
        }) {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "not written ahead"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        // handed over again: written once
        m.upload_held_ahead();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(lock(&c.state).raster.textures.len(), 2);
        drop(m);
        AHEAD_ON.store(false, Ordering::Release);
        let mut ahead = lock(&AHEAD);
        ahead.jobs.clear();
        ahead.comp = None;
    }

    #[test]
    fn a_decode_handed_over_twice_waits_once() {
        let _lock = crate::core::test_lock::lock();
        let (_f, _file, c) = with_rasterizer(16 * ALIGN);
        let c = Arc::new(c);
        let d = decode();
        lock(&AHEAD).comp = Some(Arc::downgrade(&c));
        AHEAD_ON.store(true, Ordering::Release);
        assert!(upload_ahead(job(&d)));
        assert!(!upload_ahead(job(&d)));
        assert_eq!(lock(&AHEAD).jobs.len(), 1);
        AHEAD_ON.store(false, Ordering::Release);
        let mut ahead = lock(&AHEAD);
        ahead.jobs.clear();
        ahead.comp = None;
    }
}
