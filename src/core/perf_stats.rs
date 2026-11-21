//! Per-frame performance counters for the measurement harness
//! (`scripts/profile-screens.sh`, `docs/research/performance-baseline.md`).
//! Not part of ES; compiled only with the `perf-stats` feature, so normal
//! builds carry none of it.
//!
//! * A counting global allocator ([`CountingAlloc`]) wraps the system
//!   allocator: allocations, bytes, frees, live and peak heap.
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
    }

    #[inline]
    fn on_free(size: usize) {
        FREES.fetch_add(1, Ordering::Relaxed);
        LIVE.fetch_sub(size, Ordering::Relaxed);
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

/// Monotonic nanoseconds, for the [`Timer`]s.
pub fn now_ns() -> u64 {
    let (sec, nsec) = clock_gettime(libc::CLOCK_MONOTONIC);
    sec * 1_000_000_000 + nsec
}

/// Adds `ns` nanoseconds to `timer`.
pub fn add_time(timer: Timer, ns: u64) {
    TIMERS[timer as usize].fetch_add(ns, Ordering::Relaxed);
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
    cpu_thread: u64,
    cpu_proc: u64,
    instr: u64,
    allocs: u64,
    bytes: u64,
    frees: u64,
    cmds: u64,
    verts: u64,
    raster: Raster,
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

/// Starts the frame log when `MISTERSTATION_PERF_LOG` is set (call once,
/// from the main thread, before the first frame).
pub fn init() {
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
         glyph_us image_us image_linear_us general_us triangle_us vsync_us blit_us",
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
        for (acc, t) in a.timers.iter_mut().zip(&TIMERS) {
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

/// Writes the buffered frame lines out.
pub fn flush() {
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
}
