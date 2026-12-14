//! Per-frame performance counters for the measurement harness
//! (`scripts/profile-screens.sh`, `docs/research/performance-baseline.md`).
//! Not part of ES; compiled only with the `perf-stats` feature, so normal
//! builds carry none of it.
//!
//! * A counting global allocator ([`CountingAlloc`]) wraps the system
//!   allocator: allocations, bytes, frees, live and peak heap, and each
//!   thread's own live and peak heap ([`thread_heap_peak`]: the tests
//!   bounding one job's memory while other tests run).
//! * [`frame_end`], called by `renderer::swap_buffers`, appends one line per
//!   frame to the file named by `MISTERSTATION_PERF_LOG` (nothing is logged
//!   when it is unset): wall clock, thread and process CPU time,
//!   user-space instructions (`perf_event_open`, when the kernel allows
//!   it), allocations, draw commands, the pixels the software renderer
//!   cleared, drew and presented, and the texture memory (`MaxVRAM`
//!   accounting, sampled every [`VRAM_SAMPLE_FRAMES`] frames).
//!
//! * With `MISTERSTATION_PERF_TIMERS` set as well, wall-clock timers of the
//!   software renderer's work ([`Timer`]): the frame, the comparison of the
//!   display lists, the clearing, each kind of pixel loop, the wait for the
//!   vertical blank and the copy to the framebuffer (a clock read per draw
//!   command: off by default).
//!
//! The log is kept in a preallocated buffer and written in large chunks
//! (and at exit), so the harness neither allocates per frame nor adds a
//! write per frame; the analyzer ignores the log file's own I/O.

#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::Write;
use std::os::fd::{FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

/// Environment variable naming the frame log.
pub const LOG_ENV: &str = "MISTERSTATION_PERF_LOG";
/// Frames between two samples of the texture memory (walking the texture
/// and font caches is O(textures), too much for every frame).
pub const VRAM_SAMPLE_FRAMES: u64 = 30;
/// Frames that present nothing are summed into one line per this many
/// microseconds.
pub const LINE_US: u64 = 10_000;
/// Flush threshold of the log buffer.
const FLUSH_AT: usize = 900 * 1024;

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static ALLOC_BYTES: AtomicU64 = AtomicU64::new(0);
static FREES: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// The calling thread's live heap (bytes it allocated minus bytes it
    /// freed; negative when it frees what another thread allocated) and
    /// its peak since [`thread_heap_reset`]: a test bounds the memory one
    /// job takes while other tests run.
    static THREAD_LIVE: Cell<isize> = const { Cell::new(0) };
    static THREAD_PEAK: Cell<isize> = const { Cell::new(0) };
    /// The calling thread's allocations (the main thread's [`Phase`]s).
    static THREAD_ALLOCS: Cell<u64> = const { Cell::new(0) };
}

/// The system allocator, counted. Reallocations count as one allocation
/// of the new size (what a `realloc` costs is a new block in the worst
/// case).
pub struct CountingAlloc;

impl CountingAlloc {
    #[inline]
    fn on_alloc(size: usize) {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        ALLOC_BYTES.fetch_add(size as u64, Ordering::Relaxed);
        let live = LIVE.fetch_add(size, Ordering::Relaxed) + size;
        PEAK.fetch_max(live, Ordering::Relaxed);
        // (`try_with`: nothing is counted while the thread is torn down)
        let _ = THREAD_LIVE.try_with(|l| {
            let live = l.get() + size as isize;
            l.set(live);
            let _ = THREAD_PEAK.try_with(|p| p.set(p.get().max(live)));
        });
        let _ = THREAD_ALLOCS.try_with(|n| n.set(n.get() + 1));
    }

    #[inline]
    fn on_free(size: usize) {
        FREES.fetch_add(1, Ordering::Relaxed);
        LIVE.fetch_sub(size, Ordering::Relaxed);
        let _ = THREAD_LIVE.try_with(|l| l.set(l.get() - size as isize));
    }
}

// SAFETY: every call is forwarded to `System` unchanged; only counters are
// updated around it.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            Self::on_alloc(layout.size());
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            Self::on_alloc(layout.size());
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) };
        Self::on_free(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            Self::on_free(layout.size());
            Self::on_alloc(new_size);
        }
        p
    }
}

/// `MISTERSTATION_PERF_OFF=a,b`: the named optimizations left off, for
/// the board's measurements of each one against the others (`refresh`:
/// the main loop's frames that change nothing end on a refresh, whose
/// bound is still to be measured on the board; see
/// `docs/research/main-thread-motion-frame.md`, "Left").
pub fn off(name: &str) -> bool {
    static OFF: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    OFF.get_or_init(|| std::env::var("MISTERSTATION_PERF_OFF").unwrap_or_default())
        .split(',')
        .any(|n| n == name)
}

/// Environment variable turning the renderer's [`Timer`]s on.
pub const TIMERS_ENV: &str = "MISTERSTATION_PERF_TIMERS";

/// What the software renderer's wall-clock time goes to (summed over the
/// threads drawing a frame).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timer {
    /// `render_list`, from the comparison to the end of the present.
    Frame,
    /// The comparison of the display lists.
    Diff,
    /// Clearing the dirty areas.
    Clear,
    /// Untextured rectangles blended over.
    Solid,
    /// Untextured rectangles with other blend factors.
    SolidBlend,
    /// Alpha textures (glyphs).
    Glyph,
    /// RGBA textures sampled nearest (or from a mip level).
    Image,
    /// RGBA textures sampled with `GL_LINEAR`.
    ImageLinear,
    /// The general pixel loop.
    General,
    /// Rotated quads, triangles and lines.
    Triangle,
    /// The wait for the vertical blank.
    Vsync,
    /// The copy to the display.
    Blit,
}

impl Timer {
    const COUNT: usize = 12;
}

/// The main thread's steps of a frame ([`phase_start`] / [`phase_end`]):
/// wall-clock time and the thread's own allocations, logged after the
/// [`Timer`]s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// `Window::update`: the views' animations and updates.
    Update,
    /// `Window::render`: the components' draw calls into the display list.
    Render,
    /// `Renderer::swapBuffers`, to the frame log's line.
    Swap,
    /// A motion frame's list halved for the rasterizer.
    Halve,
    /// The halved list translated into the rasterizer's quads (its rows
    /// and uploads included).
    Translate,
    /// The turned triangles' rows.
    Rows,
    /// The textures made resident in the rasterizer's memory (lookups,
    /// waits for the core and copies).
    Upload,
    /// The rasterizer's frame handed over: the previous one waited for,
    /// the list packed and kicked.
    Present,
}

impl Phase {
    const COUNT: usize = 8;
}

static PHASES: [AtomicU64; Phase::COUNT] = [const { AtomicU64::new(0) }; Phase::COUNT];
static PHASE_ALLOCS: [AtomicU64; Phase::COUNT] = [const { AtomicU64::new(0) }; Phase::COUNT];

/// Starts a [`Phase`] when the timers are on: (nanoseconds, the thread's
/// allocations).
#[inline]
#[must_use]
pub fn phase_start() -> Option<(u64, u64)> {
    timing().then(|| (now_ns(), THREAD_ALLOCS.with(Cell::get)))
}

/// The nanoseconds `phase` counted since the last frame log line (a
/// [`phase_end_without`]'s start).
#[must_use]
pub fn phase_ns(phase: Phase) -> u64 {
    PHASES[phase as usize].load(Ordering::Relaxed)
}

/// Ends a [`Phase`] started by [`phase_start`] without the time `inner`
/// counted in it (meanwhile, since its [`phase_ns`] was `inner_before`).
#[inline]
pub fn phase_end_without(
    start: Option<(u64, u64)>,
    phase: Phase,
    (inner, inner_before): (Phase, u64),
) {
    if let Some((ns, allocs)) = start {
        let spent = now_ns().saturating_sub(ns);
        let nested = phase_ns(inner).saturating_sub(inner_before);
        PHASES[phase as usize].fetch_add(spent.saturating_sub(nested), Ordering::Relaxed);
        PHASE_ALLOCS[phase as usize].fetch_add(
            THREAD_ALLOCS.with(Cell::get).saturating_sub(allocs),
            Ordering::Relaxed,
        );
    }
}

/// Ends a [`Phase`] started by [`phase_start`].
#[inline]
pub fn phase_end(start: Option<(u64, u64)>, phase: Phase) {
    if let Some((ns, allocs)) = start {
        PHASES[phase as usize].fetch_add(now_ns().saturating_sub(ns), Ordering::Relaxed);
        PHASE_ALLOCS[phase as usize].fetch_add(
            THREAD_ALLOCS.with(Cell::get).saturating_sub(allocs),
            Ordering::Relaxed,
        );
    }
}

static TIMING: AtomicBool = AtomicBool::new(false);
/// `MISTERSTATION_PERF_DUMP=n`: the draw commands of every `n`-th frame
/// are logged with their timers (0: none).
static DUMP_EVERY: AtomicU64 = AtomicU64::new(0);
static DUMPING: AtomicBool = AtomicBool::new(false);
static FRAME: AtomicU64 = AtomicU64::new(0);

/// Whether the draw commands of this frame are logged (see
/// [`DUMP_EVERY`]).
#[inline]
pub fn dumping() -> bool {
    DUMPING.load(Ordering::Relaxed)
}
static TIMERS: [AtomicU64; Timer::COUNT] = [const { AtomicU64::new(0) }; Timer::COUNT];

/// Whether the renderer's [`Timer`]s are on.
#[inline]
pub fn timing() -> bool {
    TIMING.load(Ordering::Relaxed)
}

/// The realtime clock in nanoseconds (the frame log's `t_us` times 1000):
/// the marks the board scripts and the core's underrun events are
/// compared with.
pub fn realtime_ns() -> u64 {
    let (sec, nsec) = clock_gettime(libc::CLOCK_REALTIME);
    sec * 1_000_000_000 + nsec
}

/// A span of the CPU's writes into the FPGA's DDR (textures, pages,
/// pictures, video frames, the frames copied to the framebuffer): what
/// the scanout's underrun events are compared with ([`ddr_spans`]).
#[derive(Debug, Clone, Copy)]
pub struct DdrSpan {
    pub kind: &'static str,
    /// [`realtime_ns`] at its start and its end (`u64::MAX` while it runs).
    pub start_ns: u64,
    pub end_ns: u64,
    pub bytes: u64,
}

/// The spans kept: the last ones noted (a page's upload thread runs while
/// the main thread notes a few hundred textures at most).
const DDR_SPANS: usize = 256;

/// The spans noted (how many, and the last [`DDR_SPANS`] of them).
static SPANS: std::sync::Mutex<(usize, [DdrSpan; DDR_SPANS])> = std::sync::Mutex::new((
    0,
    [DdrSpan {
        kind: "",
        start_ns: 0,
        end_ns: 0,
        bytes: 0,
    }; DDR_SPANS],
));

fn spans() -> std::sync::MutexGuard<'static, (usize, [DdrSpan; DDR_SPANS])> {
    SPANS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A write of `bytes` into the FPGA's DDR, noted from its start until it
/// is dropped ([`DdrSpan`]).
pub struct DdrWrite(usize);

impl DdrWrite {
    #[must_use]
    pub fn start(kind: &'static str, bytes: u64) -> Self {
        let start_ns = realtime_ns();
        let mut s = spans();
        let n = s.0;
        s.1[n % DDR_SPANS] = DdrSpan {
            kind,
            start_ns,
            end_ns: u64::MAX,
            bytes,
        };
        s.0 += 1;
        Self(n)
    }
}

impl Drop for DdrWrite {
    fn drop(&mut self) {
        let end_ns = realtime_ns();
        let mut s = spans();
        if s.0 - self.0 <= DDR_SPANS {
            s.1[self.0 % DDR_SPANS].end_ns = end_ns;
        }
    }
}

/// Each span kept that overlaps `from_ns..=to_ns` ([`realtime_ns`]), oldest
/// first.
pub fn ddr_spans(from_ns: u64, to_ns: u64, mut f: impl FnMut(&DdrSpan)) {
    let s = spans();
    for k in s.0.saturating_sub(DDR_SPANS)..s.0 {
        let span = &s.1[k % DDR_SPANS];
        if span.start_ns <= to_ns && span.end_ns >= from_ns {
            f(span);
        }
    }
}

/// Monotonic nanoseconds, for the [`Timer`]s.
pub fn now_ns() -> u64 {
    let (sec, nsec) = clock_gettime(libc::CLOCK_MONOTONIC);
    sec * 1_000_000_000 + nsec
}

/// Adds `ns` nanoseconds to `timer`.
pub fn add_time(timer: Timer, ns: u64) {
    TIMERS[timer as usize].fetch_add(ns, Ordering::Relaxed);
}

/// Adds the time `spent` gives (read only then) to `timer` when the
/// timers are on.
#[inline]
pub fn add_spent(timer: Timer, spent: impl FnOnce() -> std::time::Duration) {
    if timing() {
        add_time(timer, spent().as_nanos() as u64);
    }
}

/// Heap counters: (allocations, bytes allocated, frees, live bytes, peak
/// live bytes).
pub fn heap() -> (u64, u64, u64, usize, usize) {
    (
        ALLOCS.load(Ordering::Relaxed),
        ALLOC_BYTES.load(Ordering::Relaxed),
        FREES.load(Ordering::Relaxed),
        LIVE.load(Ordering::Relaxed),
        PEAK.load(Ordering::Relaxed),
    )
}

/// Starts measuring the calling thread's peak heap ([`thread_heap_peak`]).
pub fn thread_heap_reset() {
    THREAD_LIVE.with(|l| l.set(0));
    THREAD_PEAK.with(|p| p.set(0));
}

/// The most heap the calling thread held at once since
/// [`thread_heap_reset`], and what it holds now (bytes; a block freed by
/// another thread still counts).
pub fn thread_heap_peak() -> (isize, isize) {
    (THREAD_PEAK.with(Cell::get), THREAD_LIVE.with(Cell::get))
}

/// What the software renderer did this frame.
#[derive(Default, Clone, Copy)]
struct Raster {
    cleared: u64,
    drawn: u64,
    presented: u64,
}

/// Sums over the frames of one log line.
#[derive(Default)]
struct Acc {
    frames: u64,
    timers: [u64; Timer::COUNT],
    phases: [u64; Phase::COUNT],
    phase_allocs: [u64; Phase::COUNT],
    cpu_thread: u64,
    cpu_proc: u64,
    instr: u64,
    allocs: u64,
    bytes: u64,
    frees: u64,
    cmds: u64,
    verts: u64,
    raster: Raster,
    /// Frames drawn over the page of their camera group, and the
    /// microseconds spent making pages (the software renderer's `page`).
    paged: u64,
    page_us: u64,
}

struct Log {
    file: File,
    buf: Vec<u8>,
    frame: u64,
    last_line_us: u64,
    acc: Acc,
    last_cpu_thread: u64,
    last_cpu_proc: u64,
    last_instr: u64,
    last_allocs: u64,
    last_bytes: u64,
    last_frees: u64,
    /// The instruction counter, `None` when the kernel refused it.
    perf_fd: Option<OwnedFd>,
    vram: [usize; 4],
}

impl Drop for Log {
    // glibc runs the thread-local destructors before the `atexit`
    // handlers: the log is written out here at exit
    fn drop(&mut self) {
        let _ = self.file.write_all(&self.buf);
        self.buf.clear();
    }
}

thread_local! {
    static LOG: RefCell<Option<Log>> = const { RefCell::new(None) };
    static RASTER: Cell<Raster> = const { Cell::new(Raster { cleared: 0, drawn: 0, presented: 0 }) };
}

/// Reads `clock` as (seconds, nanoseconds) through the C library, as std
/// does: rustix's own vDSO parser faults under valgrind (it parses the
/// `AT_SYSINFO_EHDR` image valgrind hands it), which broke the harness's
/// callgrind runs; libc's vDSO path works there.
fn clock_gettime(clock: libc::clockid_t) -> (u64, u64) {
    // (`Default`: 32-bit musl's timespec has a private padding field)
    let mut ts = libc::timespec::default();
    // SAFETY: `ts` is a valid, writable timespec; the clock ids are the
    // constants every Linux kernel supports.
    unsafe { libc::clock_gettime(clock, &raw mut ts) };
    (ts.tv_sec as u64, ts.tv_nsec as u64)
}

fn clock_us(clock: libc::clockid_t) -> u64 {
    let (sec, nsec) = clock_gettime(clock);
    sec * 1_000_000 + nsec / 1000
}

/// The calling thread's CPU time in microseconds (a step's own work,
/// without the time the thread waited for a core).
#[must_use]
pub fn thread_cpu_us() -> u64 {
    clock_us(libc::CLOCK_THREAD_CPUTIME_ID)
}

/// What MiSTer's menu core and the main thread spend on the rasterizer's
/// frames, summed between two `perf-video` lines (which log and reset
/// them, `core::video::decoder::stats`): the frames the core drew and
/// their time (its busy clocks), the main thread's waits for the core
/// before an upload, and the uploads' writes and bytes.
pub mod raster {
    use std::sync::atomic::{AtomicU64, Ordering};

    pub static FRAMES: AtomicU64 = AtomicU64::new(0);
    pub static BUSY_US: AtomicU64 = AtomicU64::new(0);
    pub static UPLOAD_WAIT_US: AtomicU64 = AtomicU64::new(0);
    pub static UPLOAD_WRITE_US: AtomicU64 = AtomicU64::new(0);
    pub static UPLOAD_BYTES: AtomicU64 = AtomicU64::new(0);
    /// The half-size frames translated for the rasterizer: the pixels of
    /// their areas and of their changes, those whose changes were unknown
    /// (drawn whole) and those drawn in part.
    pub static AREA_PX: AtomicU64 = AtomicU64::new(0);
    pub static CHANGED_PX: AtomicU64 = AtomicU64::new(0);
    pub static UNKNOWN: AtomicU64 = AtomicU64::new(0);
    pub static PARTIAL: AtomicU64 = AtomicU64::new(0);

    pub fn add(c: &AtomicU64, v: u64) {
        c.fetch_add(v, Ordering::Relaxed);
    }

    pub fn take(c: &AtomicU64) -> u64 {
        c.swap(0, Ordering::Relaxed)
    }
}

/// Opens a user-space instruction counter on the calling thread, `None`
/// when the kernel refuses (no PMU, `perf_event_paranoid`, valgrind).
fn open_instruction_counter() -> Option<OwnedFd> {
    // struct perf_event_attr, PERF_ATTR_SIZE_VER0 (64 bytes): type,
    // size, config, sample_period, sample_type, read_format, flags.
    let mut attr = [0u64; 8];
    attr[0] = 64 << 32; // type PERF_TYPE_HARDWARE (0), size 64 (little endian)
    attr[1] = 1; // PERF_COUNT_HW_INSTRUCTIONS
    attr[5] = (1 << 5) | (1 << 6); // exclude_kernel, exclude_hv
    if cfg!(target_endian = "big") {
        attr[0] = 64;
    }
    // SAFETY: neither std nor rustix wraps perf_event_open, and turning
    // its result into an `OwnedFd` needs `from_raw_fd`. The attribute
    // block is valid; a non-negative result is a new file descriptor that
    // nothing else owns.
    unsafe {
        let fd = libc::syscall(
            libc::SYS_perf_event_open,
            attr.as_ptr(),
            0 as libc::pid_t,
            -1 as libc::c_int,
            -1 as libc::c_int,
            0 as libc::c_ulong,
        );
        (fd >= 0).then(|| OwnedFd::from_raw_fd(fd as RawFd))
    }
}

/// The counter's value, 0 without a counter or when the read fails.
fn read_counter(fd: Option<&OwnedFd>) -> u64 {
    let Some(fd) = fd else {
        return 0;
    };
    let mut v = [0u8; 8];
    match rustix::io::read(fd, &mut v) {
        Ok(8) => u64::from_ne_bytes(v),
        _ => 0,
    }
}

extern "C" fn flush_at_exit() {
    flush();
}

/// Starts the frame log when `MISTERSTATION_PERF_LOG` is set, and the
/// display list census when `MISTERSTATION_PERF_CENSUS` is (call once,
/// from the main thread, before the first frame).
pub fn init() {
    census_init();
    let Some(path) = std::env::var_os(LOG_ENV) else {
        return;
    };
    let Ok(mut file) = File::create(&path) else {
        log::error!("perf-stats: cannot create {}", path.to_string_lossy());
        return;
    };
    let perf_fd = open_instruction_counter();
    TIMING.store(std::env::var_os(TIMERS_ENV).is_some(), Ordering::Relaxed);
    let every = std::env::var("MISTERSTATION_PERF_DUMP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    DUMP_EVERY.store(every, Ordering::Relaxed);
    if every > 0 {
        TIMING.store(true, Ordering::Relaxed);
    }
    let start = clock_us(libc::CLOCK_REALTIME);
    let _ = writeln!(
        file,
        "# misterstation perf-stats\n# start_us {start}\n# instructions {}\n\
         # one line per presented frame, idle frames summed over {LINE_US} us\n\
         # columns t_us thread_cpu_us proc_cpu_us instr allocs alloc_bytes frees live_bytes \
         peak_bytes cmds verts cleared_px drawn_px presented_px tex_vram_bytes font_vram_bytes \
         tex_total_bytes texel_bytes frames frame_us diff_us clear_us solid_us solid_blend_us \
         glyph_us image_us image_linear_us general_us triangle_us vsync_us blit_us \
         over_page page_build_us update_us render_us swap_us halve_us translate_us rows_us \
         upload_us present_us update_allocs render_allocs swap_allocs halve_allocs \
         translate_allocs rows_allocs upload_allocs present_allocs",
        if perf_fd.is_some() { "yes" } else { "no" }
    );
    let (allocs, bytes, frees, _, _) = heap();
    LOG.with(|l| {
        *l.borrow_mut() = Some(Log {
            file,
            buf: Vec::with_capacity(FLUSH_AT + 64 * 1024),
            frame: 0,
            last_line_us: 0,
            acc: Acc::default(),
            last_cpu_thread: clock_us(libc::CLOCK_THREAD_CPUTIME_ID),
            last_cpu_proc: clock_us(libc::CLOCK_PROCESS_CPUTIME_ID),
            last_instr: read_counter(perf_fd.as_ref()),
            last_allocs: allocs,
            last_bytes: bytes,
            last_frees: frees,
            perf_fd,
            vram: [0; 4],
        });
    });
    // SAFETY: registering a plain extern "C" function.
    unsafe { libc::atexit(flush_at_exit) };
}

/// Software renderer: `cleared` pixels were cleared to black, `drawn`
/// pixels covered by draw commands (bounds clipped to the dirty area, an
/// upper bound of the pixels written) and `presented` pixels copied to the
/// display this frame.
pub fn software_frame(cleared: u64, drawn: u64, presented: u64) {
    RASTER.with(|r| {
        let mut v = r.get();
        v.cleared += cleared;
        v.drawn += drawn;
        v.presented += presented;
        r.set(v);
    });
}

/// End of a frame (`Renderer::swapBuffers`): `cmds` draw commands with
/// `verts` vertices were handed to the backend.
///
/// A frame that presented pixels gets a line of its own; frames that
/// presented nothing are summed into one line every [`LINE_US`] (an idle
/// loop can run tens of thousands of frames per second). Counters are sums
/// over the line's `frames`.
pub fn frame_end(cmds: usize, verts: usize) {
    let n = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
    let every = DUMP_EVERY.load(Ordering::Relaxed);
    if dumping() {
        log::info!("perf-dump end of frame {}", n - 1);
    }
    DUMPING.store(every > 0 && n.is_multiple_of(every), Ordering::Relaxed);
    let raster = RASTER.with(|r| r.replace(Raster::default()));
    let (page, page_us) = PAGE.with(|p| p.replace((None, 0)));
    LOG.with(|l| {
        let mut l = l.borrow_mut();
        let Some(log) = l.as_mut() else { return };
        let t = clock_us(libc::CLOCK_REALTIME);
        let cpu_t = clock_us(libc::CLOCK_THREAD_CPUTIME_ID);
        let cpu_p = clock_us(libc::CLOCK_PROCESS_CPUTIME_ID);
        let instr = read_counter(log.perf_fd.as_ref());
        let (allocs, bytes, frees, live, peak) = heap();
        let a = &mut log.acc;
        a.frames += 1;
        a.cpu_thread += cpu_t - log.last_cpu_thread;
        a.cpu_proc += cpu_p - log.last_cpu_proc;
        a.instr += instr.wrapping_sub(log.last_instr);
        a.allocs += allocs - log.last_allocs;
        a.bytes += bytes - log.last_bytes;
        a.frees += frees - log.last_frees;
        a.cmds += cmds as u64;
        a.verts += verts as u64;
        a.raster.cleared += raster.cleared;
        a.raster.drawn += raster.drawn;
        a.raster.presented += raster.presented;
        a.paged += u64::from(page.is_some());
        a.page_us += page_us;
        for (acc, t) in a.timers.iter_mut().zip(&TIMERS) {
            *acc += t.swap(0, Ordering::Relaxed);
        }
        for (acc, t) in a.phases.iter_mut().zip(&PHASES) {
            *acc += t.swap(0, Ordering::Relaxed);
        }
        for (acc, t) in a.phase_allocs.iter_mut().zip(&PHASE_ALLOCS) {
            *acc += t.swap(0, Ordering::Relaxed);
        }
        log.frame += 1;
        if raster.presented > 0 || log.frame == 1 || t - log.last_line_us >= LINE_US {
            let a = std::mem::take(&mut log.acc);
            let _ = writeln!(
                log.buf,
                "{t}\t{}\t{}\t{}\t{}\t{}\t{}\t{live}\t{peak}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                a.cpu_thread,
                a.cpu_proc,
                a.instr,
                a.allocs,
                a.bytes,
                a.frees,
                a.cmds,
                a.verts,
                a.raster.cleared,
                a.raster.drawn,
                a.raster.presented,
                log.vram[0],
                log.vram[1],
                log.vram[2],
                log.vram[3],
                a.frames,
            );
            // the timers, in microseconds
            log.buf.pop();
            for t in a.timers {
                let _ = write!(log.buf, "\t{}", t / 1000);
            }
            let _ = write!(log.buf, "\t{}\t{}", a.paged, a.page_us);
            for t in a.phases {
                let _ = write!(log.buf, "\t{}", t / 1000);
            }
            for n in a.phase_allocs {
                let _ = write!(log.buf, "\t{n}");
            }
            log.buf.push(b'\n');
            log.last_line_us = t;
        }
        if log.frame % VRAM_SAMPLE_FRAMES == 1 {
            use crate::core::resources::{font::Font, texture_resource};
            log.vram = [
                texture_resource::get_total_mem_usage(),
                Font::get_total_mem_usage(),
                texture_resource::TextureResource::get_total_texture_size(),
                crate::core::renderer::Texture::total_mem_usage(),
            ];
        }
        // the first frame is written at once: the harness waits for it
        if log.frame == 1 || log.buf.len() >= FLUSH_AT {
            let _ = log.file.write_all(&log.buf);
            log.buf.clear();
        }
        // what this function itself allocated and spent belongs to no frame
        let (allocs, bytes, frees, _, _) = heap();
        log.last_allocs = allocs;
        log.last_bytes = bytes;
        log.last_frees = frees;
        log.last_cpu_thread = clock_us(libc::CLOCK_THREAD_CPUTIME_ID);
        log.last_cpu_proc = clock_us(libc::CLOCK_PROCESS_CPUTIME_ID);
        log.last_instr = read_counter(log.perf_fd.as_ref());
    });
}

/// Environment variable naming the display list census
/// ([`census`]).
pub const CENSUS_ENV: &str = "MISTERSTATION_PERF_CENSUS";

static CENSUS: AtomicBool = AtomicBool::new(false);

thread_local! {
    static CENSUS_OUT: RefCell<Option<std::io::BufWriter<File>>> = const { RefCell::new(None) };
    /// This frame's page of its camera group (the software renderer's
    /// `page`): the camera's offset in the page when one was shown, and
    /// the microseconds spent making one; the census's and the frame
    /// log's lines (emptied by [`frame_end`]).
    static PAGE: Cell<(Option<(i32, i32)>, u64)> = const { Cell::new((None, 0)) };
    /// The pixels of the page made in this frame (the census's line).
    static PAGE_MADE: Cell<u64> = const { Cell::new(0) };
}

/// The software renderer showed the page of the frame's camera group, the
/// screen's corner at (`x`, `y`) of it, in 16.16 fixed point (whole pixels
/// for an RGB565 page; the census's and the frame log's lines).
pub fn page_shown(x: i32, y: i32) {
    PAGE.with(|p| p.set((Some((x, y)), p.get().1)));
}

/// The software renderer made a page of `pixels` pixels in this frame, in
/// `us` microseconds (the census's and the frame log's lines).
pub fn page_made(pixels: u64, us: u64) {
    PAGE.with(|p| p.set((p.get().0, p.get().1 + us)));
    PAGE_MADE.with(|p| p.set(p.get() + pixels));
}

fn census_init() {
    let Some(path) = std::env::var_os(CENSUS_ENV) else {
        return;
    };
    let Ok(file) = File::create(&path) else {
        log::error!("perf-stats: cannot create {}", path.to_string_lossy());
        return;
    };
    let mut out = std::io::BufWriter::with_capacity(1 << 20, file);
    let _ = writeln!(
        out,
        "# misterstation display list census v2\n\
         # F frame t_us cmds video_key_cmd border(l,t,r,b or -) page(x,y or -) page_made_px\n\
         # per command: i prim tex_id tex_version tex_w tex_h kind(R/A/-) linear repeat smooth \
         src dst clip(x,y,w,h) bounds(x,y,w,h) verts x0 y0 x1 y1 shape_hash nshape_hash \
         tex_hash rgb_hash alpha_min alpha_max angle_deg u0 v0 u1 v1 opaque"
    );
    // written out when its buffer fills, by `flush` and, at exit, by the
    // thread-local's destructor (`BufWriter`'s drop), as the frame log
    CENSUS_OUT.with(|c| *c.borrow_mut() = Some(out));
    CENSUS.store(true, Ordering::Relaxed);
}

/// FNV-1a over 32-bit words.
#[derive(Clone, Copy)]
struct Fnv(u64);

impl Fnv {
    const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, w: u32) {
        for b in w.to_le_bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// What the census records of a command's vertices.
struct VertexSummary {
    /// Bounds of the positions (screen space).
    pos: [f32; 4],
    /// Bounds of the texture coordinates.
    tex: [f32; 4],
    /// Positions relative to the bounds' corner, in sixteenths of a pixel
    /// (a translation keeps it).
    shape: u64,
    /// Positions relative to the bounds, in 4096ths of their size (a scale
    /// keeps it too).
    nshape: u64,
    /// Texture coordinates.
    texh: u64,
    /// Colors without their alpha.
    rgb: u64,
    alpha: (u32, u32),
    /// Angle of the first quad's top edge (or the first line), degrees.
    angle: f32,
}

impl VertexSummary {
    fn of(kind: crate::core::renderer::Primitive, verts: &[crate::core::renderer::Vertex]) -> Self {
        let bounds = |f: &dyn Fn(&crate::core::renderer::Vertex) -> (f32, f32)| {
            verts
                .iter()
                .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, v| {
                    let (x, y) = f(v);
                    [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]
                })
        };
        let pos = bounds(&|v| (v.pos.x, v.pos.y));
        let tex = bounds(&|v| (v.tex.x, v.tex.y));
        let (w, h) = ((pos[2] - pos[0]).max(1e-6), (pos[3] - pos[1]).max(1e-6));
        let (mut shape, mut nshape, mut texh, mut rgb) =
            (Fnv::new(), Fnv::new(), Fnv::new(), Fnv::new());
        let mut alpha = (255, 0);
        for v in verts {
            let (dx, dy) = (v.pos.x - pos[0], v.pos.y - pos[1]);
            shape.add((dx * 16.0).round() as i32 as u32);
            shape.add((dy * 16.0).round() as i32 as u32);
            nshape.add((dx / w * 4096.0).round() as i32 as u32);
            nshape.add((dy / h * 4096.0).round() as i32 as u32);
            texh.add(v.tex.x.to_bits());
            texh.add(v.tex.y.to_bits());
            rgb.add(v.col >> 8);
            alpha = (alpha.0.min(v.col & 0xFF), alpha.1.max(v.col & 0xFF));
        }
        let edge = match kind {
            crate::core::renderer::Primitive::TriangleStrip if verts.len() >= 3 => {
                Some((verts[0].pos, verts[2].pos))
            }
            _ if verts.len() >= 2 => Some((verts[0].pos, verts[1].pos)),
            _ => None,
        };
        Self {
            pos,
            tex,
            shape: shape.0,
            nshape: nshape.0,
            texh: texh.0,
            rgb: rgb.0,
            alpha,
            angle: edge.map_or(0.0, |(a, b)| (b.y - a.y).atan2(b.x - a.x).to_degrees()),
        }
    }
}

/// One census line: `i`-th command `cmd` with its vertices `verts` (see
/// [`census_init`]'s header for the columns).
fn census_cmd(
    out: &mut impl Write,
    i: usize,
    cmd: &crate::core::renderer::ListCmd,
    verts: &[crate::core::renderer::Vertex],
) {
    use crate::core::renderer::{Primitive, TextureType};
    let s = VertexSummary::of(cmd.kind, verts);
    let prim = if cmd.kind == Primitive::Lines {
        'L'
    } else {
        'S'
    };
    let _ = write!(out, "{i}\t{prim}\t");
    match cmd.texture.as_ref() {
        Some(t) => {
            let kind = if t.kind() == TextureType::Alpha {
                'A'
            } else {
                'R'
            };
            let _ = write!(
                out,
                "{}\t{}\t{}\t{}\t{kind}\t{}\t{}\t",
                t.id(),
                cmd.tex_version,
                t.width(),
                t.height(),
                u8::from(t.linear()),
                u8::from(t.repeat()),
            );
        }
        None => {
            let _ = write!(out, "0\t0\t0\t0\t-\t0\t0\t");
        }
    }
    let (c, b) = (cmd.clip, cmd.bounds);
    let [x0, y0, x1, y1] = s.pos;
    let [u0, v0, u1, v1] = s.tex;
    let _ = writeln!(
        out,
        "{}\t{:?}\t{:?}\t{},{},{},{}\t{},{},{},{}\t{}\t{x0:.3}\t{y0:.3}\t{x1:.3}\t{y1:.3}\t\
         {:016x}\t{:016x}\t{:016x}\t{:016x}\t{}\t{}\t{:.2}\t{u0:.4}\t{v0:.4}\t{u1:.4}\t{v1:.4}\t{}",
        u8::from(cmd.smooth),
        cmd.src,
        cmd.dst,
        c.x,
        c.y,
        c.w,
        c.h,
        b.x,
        b.y,
        b.w,
        b.h,
        verts.len(),
        s.shape,
        s.nshape,
        s.texh,
        s.rgb,
        s.alpha.0,
        s.alpha.1,
        s.angle,
        u8::from(cmd.texture.as_ref().is_some_and(|t| t.is_opaque())),
    );
}

/// `MISTERSTATION_PERF_CENSUS=path`: the whole display list of every
/// presented frame (`presented`), one line per command, for the layered
/// composition census (`tools/layer-census`, see
/// `docs/research/mister-fpga-layered-composition.md`). Per command, what
/// tells its change from a frame to the next: the texture object and
/// version, the bounds of its vertices and texture coordinates, hashes of
/// the vertex positions relative to those bounds (a translation keeps
/// them), relative to the bounds' size (a scale keeps them too), of the
/// texture coordinates and of the colors without their alpha, the
/// alpha's range and the angle of the first quad's top edge. Nothing is
/// done when the variable is unset (one relaxed load per frame).
pub fn census(list: &crate::core::renderer::DisplayList, presented: bool) {
    let page = PAGE.with(|p| p.get().0);
    let made = PAGE_MADE.with(|p| p.replace(0));
    if !CENSUS.load(Ordering::Relaxed) || !presented {
        return;
    }
    let n = FRAME.load(Ordering::Relaxed);
    let t = clock_us(libc::CLOCK_REALTIME);
    CENSUS_OUT.with(|c| {
        let mut c = c.borrow_mut();
        let Some(out) = c.as_mut() else { return };
        let key = list
            .video_key()
            .map_or(-1, |k| i64::try_from(k.cmd).unwrap_or(-1));
        let _ = write!(out, "F\t{n}\t{t}\t{}\t{key}\t", list.len());
        let _ = match list.frame_border() {
            Some(b) => write!(out, "{},{},{},{}\t", b.left, b.top, b.right, b.bottom),
            None => write!(out, "-\t"),
        };
        let _ = match page {
            // (pixels, with their fraction on an XRGB8888 page)
            Some((x, y)) => writeln!(
                out,
                "{},{}\t{made}",
                f64::from(x) / 65536.0,
                f64::from(y) / 65536.0
            ),
            None => writeln!(out, "-\t{made}"),
        };
        for (i, (cmd, verts)) in list.iter().enumerate() {
            census_cmd(out, i, cmd, verts);
        }
    });
}

/// Writes the buffered frame lines out.
pub fn flush() {
    let _ = CENSUS_OUT.try_with(|c| {
        if let Ok(mut c) = c.try_borrow_mut()
            && let Some(out) = c.as_mut()
        {
            let _ = out.flush();
        }
    });
    let _ = LOG.try_with(|l| {
        if let Ok(mut l) = l.try_borrow_mut()
            && let Some(log) = l.as_mut()
        {
            let _ = log.file.write_all(&log.buf);
            log.buf.clear();
            let _ = log.file.flush();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raster_counters_accumulate_and_reset() {
        software_frame(10, 20, 10);
        software_frame(1, 2, 1);
        let r = RASTER.with(|r| r.replace(Raster::default()));
        assert_eq!((r.cleared, r.drawn, r.presented), (11, 22, 11));
        frame_end(0, 0); // no log open: only resets
        assert_eq!(RASTER.with(Cell::get).drawn, 0);
    }

    #[test]
    fn read_counter_reads_eight_bytes_or_answers_zero() {
        use std::io::Write as _;

        assert_eq!(read_counter(None), 0);

        // a full 8-byte value, as the kernel hands a counter
        let (rd, wr) = rustix::pipe::pipe().unwrap();
        File::from(wr)
            .write_all(&0x0102_0304_0506_0708u64.to_ne_bytes())
            .unwrap();
        assert_eq!(read_counter(Some(&rd)), 0x0102_0304_0506_0708);

        // a short read (end of file after 3 bytes) is not a value
        let (rd, wr) = rustix::pipe::pipe().unwrap();
        File::from(wr).write_all(&[1, 2, 3]).unwrap();
        assert_eq!(read_counter(Some(&rd)), 0);
    }

    #[test]
    fn instruction_counter_is_owned_and_readable_when_available() {
        // the kernel may refuse (no PMU, perf_event_paranoid, container):
        // then there is nothing to read
        let Some(fd) = open_instruction_counter() else {
            return;
        };
        let first = read_counter(Some(&fd));
        let second = read_counter(Some(&fd));
        assert!(second >= first);
        // dropping the `OwnedFd` closes the counter
    }

    #[test]
    fn census_lines_describe_a_command_and_keep_their_hashes_under_a_translation() {
        use crate::core::math::Vec2;
        use crate::core::renderer::{Blend, DisplayList, DrawCmd, Primitive, Rect, Vertex};
        // an untextured quad as ES's strip: top-left, bottom-left,
        // top-right, bottom-right; alpha 0x80 and 0x40
        let quad = |x: f32| {
            let v = |px, py, a: u32| {
                Vertex::new(Vec2::new(px, py), Vec2::new(0.0, 0.0), 0x1020_3000 | a)
            };
            vec![
                v(x, 10.0, 0x80),
                v(x, 30.0, 0x80),
                v(x + 40.0, 10.0, 0x40),
                v(x + 40.0, 30.0, 0x80),
            ]
        };
        let line = |x: f32| {
            let cmd = DrawCmd {
                kind: Primitive::TriangleStrip,
                verts: quad(x),
                texture: None,
                tex_version: 0,
                src: Blend::SrcAlpha,
                dst: Blend::OneMinusSrcAlpha,
                clip: Rect::new(0, 0, 640, 480),
                bounds: Rect::new(4, 9, 42, 22),
                smooth: false,
            };
            let list = DisplayList::from_cmds(&[cmd]);
            let (c, v) = list.iter().next().unwrap();
            let mut out = Vec::new();
            census_cmd(&mut out, 3, c, v);
            String::from_utf8(out).unwrap()
        };
        let a = line(5.0);
        let f: Vec<&str> = a.trim_end().split('\t').collect();
        // the columns the census tool reads (tools/layer-census)
        assert_eq!(f.len(), 31, "{a}");
        assert_eq!(
            &f[..12],
            [
                "3",
                "S",
                "0",
                "0",
                "0",
                "0",
                "-",
                "0",
                "0",
                "0",
                "SrcAlpha",
                "OneMinusSrcAlpha"
            ]
        );
        assert_eq!((f[12], f[13], f[14]), ("0,0,640,480", "4,9,42,22", "4"));
        assert_eq!(&f[15..19], ["5.000", "10.000", "45.000", "30.000"]);
        assert_eq!((f[23], f[24], f[25]), ("64", "128", "0.00"));
        assert_eq!(f[30], "0");
        // moved: the same shapes, colors and texture coordinates
        let b = line(105.5);
        let g: Vec<&str> = b.trim_end().split('\t').collect();
        assert_eq!(g[15], "105.500");
        assert_eq!(&f[19..23], &g[19..23]);
    }
}
