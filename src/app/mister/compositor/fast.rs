//! `mister::compositor::fast`: not an ES file. The rasterizer's memory
//! mapped write-combined (the fast uploads, `docs/porting/mister-fpga.md`,
//! "Fast uploads").
//!
//! `/dev/mem` maps the FPGA's half of the DDR (above the kernel's
//! `mem=511M`, no page of Linux's) strongly ordered: every store waits for
//! the memory's answer, 40 to 98 MB/s on the DE10-Nano. The one
//! write-combined mapping a stock MiSTer kernel offers is `MiSTer_fb`'s
//! `mmap` (`fb_io_mmap`: `pgprot_writecombine`), of `smem_start ..
//! +smem_len`, and the driver sets `smem_len = stride * height` from its
//! `mode` parameter with no limit. So, once a process, while the console
//! is held in `KD_GRAPHICS` (`fb_pages::Hold::with_mode`, the rules of the
//! two pages): the mode is written with Main's size and a stride wide
//! enough to reach the end of the rasterizer's memory ([`FastPlan::mode`]),
//! the window is mapped from `/dev/fb0` ([`FastPlan::map`]), and Main's mode
//! is written back at once. The mapping outlives the mode (the driver never
//! takes a mapping back), maps no RAM (FPGA memory outside Linux), and
//! stays for the life of the process ([`current`]); every compositor
//! created after it writes the rasterizer's lists and textures through it.
//!
//! **Ordering.** Write-combined stores may wait in the processor's buffers
//! and in the L2 cache controller's (the PL310's store buffer, which a
//! `dsb` does not drain). Before each doorbell (the rasterizer's control
//! block, the descriptor table) the writer does what the kernel's `wmb()`
//! does before a device reads memory written through a bufferable mapping:
//! `dsb st`, then a cache sync of the PL310 ([`OuterSync`]), written
//! through `/dev/mem`'s mapping of its registers. A `dsb` waits for its
//! own processor's stores only, so the texture loader's thread, which
//! writes chunks ahead on the other processor, does the same after each
//! chunk, before it lets the compositor's state go: every write a frame
//! reads is then in memory before its doorbell.
//!
//! Only where the motion frames can use the rasterizer (the two pages'
//! conditions) and with the console held. Any step that fails (no PL310 at
//! its address, a mode the driver does not take, the console not ready
//! for it, a mapping refused) leaves `/dev/mem`, as before, for the rest
//! of the process.

use std::cell::RefCell;
use std::fs::File;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Arc;

use crate::core::sys::mmap::{DeviceMap, store_barrier};

/// The DE10-Nano's L2 cache controller (an ARM PL310), its registers'
/// page (the device tree's `cache-controller@fffef000`).
const L2C_ADDR: u64 = 0xFFFE_F000;
/// Where the device tree names it, to check before its registers are
/// touched.
const L2C_NODE: &str = "/proc/device-tree/soc/cache-controller@fffef000/compatible";
/// `L2X0_CACHE_SYNC`: written 0, drains the store buffer; bit 0 reads 1
/// while the sync runs.
const CACHE_SYNC: usize = 0x730;
/// `L2X0_CACHE_ID`: the implementer (bits 31:24, `0x41` for ARM), the part
/// (bits 9:6, 3 for the L2C-310) and the RTL release (bits 5:0).
const CACHE_ID: usize = 0x000;
/// The L2C-310's r3p0, whose cache sync may leave the store buffer
/// draining for good (erratum 753970): the kernel writes the unmapped
/// register [`DUMMY_SYNC`] instead, which has the same effect.
const RELEASE_R3P0: u32 = 5;
const DUMMY_SYNC: usize = 0x740;
/// How many reads of the sync's bit before giving up waiting (it ends in
/// a few hundred cycles; the kernel does not wait at all on a PL310).
const SYNC_POLLS: u32 = 1000;

/// The PL310's cache sync, written through `/dev/mem` (strongly ordered):
/// the kernel's `outer_sync()`.
#[derive(Debug)]
pub(super) struct OuterSync {
    regs: DeviceMap,
    /// The register written: [`CACHE_SYNC`], or [`DUMMY_SYNC`] on r3p0.
    sync: usize,
}

impl OuterSync {
    /// Maps the PL310's registers at `addr` ([`L2C_ADDR`]) from `dev_mem`
    /// when the device tree's `node` ([`L2C_NODE`]) names one there.
    fn open(dev_mem: &File, node: &Path, addr: u64) -> Option<Self> {
        let compatible = std::fs::read(node).ok()?;
        if !compatible
            .split(|&b| b == 0)
            .any(|c| c == b"arm,pl310-cache")
        {
            return None;
        }
        Self::map(dev_mem, addr)
            .map_err(|e| log::warn!("MiSTer compositor: cannot map the L2 cache controller: {e}"))
            .ok()
    }

    /// The registers' page at `addr` of `dev_mem`, when its `CACHE_ID`
    /// says an ARM L2C-310 (`InvalidData` otherwise).
    fn map(dev_mem: &File, addr: u64) -> io::Result<Self> {
        let regs = DeviceMap::map(dev_mem, 4096, addr, true)?;
        let id = regs.read_u32_volatile(CACHE_ID);
        if id >> 24 != 0x41 || (id >> 6) & 0xF != 3 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("not an L2C-310 (cache ID {id:#010x})"),
            ));
        }
        let sync = if id & 0x3F == RELEASE_R3P0 {
            DUMMY_SYNC
        } else {
            CACHE_SYNC
        };
        Ok(Self { regs, sync })
    }

    /// Every store this thread made before is in the memory the FPGA
    /// reads: `dsb st`, then the PL310's store buffer drained (and the
    /// sync's end waited for, a bounded number of reads).
    pub(super) fn sync(&self) {
        store_barrier();
        self.regs.write_u32_volatile(self.sync, 0);
        if self.sync == CACHE_SYNC {
            for _ in 0..SYNC_POLLS {
                if self.regs.read_u32_volatile(CACHE_SYNC) & 1 == 0 {
                    break;
                }
            }
        }
    }
}

/// The rasterizer's memory, write-combined, and the cache sync its
/// doorbells need.
#[derive(Debug)]
pub(super) struct FastMap {
    /// Physical address and length of the window.
    addr: u32,
    len: usize,
    map: DeviceMap,
    sync: OuterSync,
}

impl FastMap {
    /// The mapping when it starts at `addr` and holds `len` bytes.
    pub(super) fn covering(&self, addr: u32, len: usize) -> Option<&DeviceMap> {
        (self.addr == addr && len <= self.len).then_some(&self.map)
    }

    /// See [`OuterSync::sync`].
    pub(super) fn sync(&self) {
        self.sync.sync();
    }

    /// Tests: a window over any files.
    #[cfg(test)]
    pub(super) fn for_test(addr: u32, map: DeviceMap, l2: &File) -> Self {
        Self {
            addr,
            len: map.len(),
            map,
            sync: OuterSync::map(l2, 0).unwrap(),
        }
    }
}

/// Whether the window was mapped, and how.
enum Fast {
    /// Not tried yet (an acquisition without the console held, or without
    /// the two pages' conditions, does not try).
    Untried,
    /// No PL310 or framebuffer, the wide mode or the mapping refused, or
    /// the console not ready for the mode: not tried again.
    Failed,
    Mapped(Arc<FastMap>),
}

thread_local! {
    // the UI thread's, like the compositor
    static FAST: RefCell<Fast> = const { RefCell::new(Fast::Untried) };
}

/// The window, once mapped: each new compositor takes it.
pub(super) fn current() -> Option<Arc<FastMap>> {
    FAST.with(|f| match &*f.borrow() {
        Fast::Mapped(m) => Some(m.clone()),
        _ => None,
    })
}

/// What [`super::super::framebuffer::FbOwner::acquire`] needs to map the
/// window: the mode to write while it maps, and the mapping itself.
pub struct FastPlan {
    fb: File,
    sync: OuterSync,
    addr: u32,
    len: usize,
    /// `smem_start`.
    start: u64,
}

/// The plan for the window `addr .. +len` when it is not mapped yet and
/// can be: `fb` (`/dev/fb0`) opened, its memory starting at or below
/// `addr` on a page boundary, the PL310 found in `dev_mem`.
pub(super) fn plan(dev_mem: &File, fb: &Path, addr: u32, len: usize) -> Option<FastPlan> {
    if !FAST.with(|f| matches!(*f.borrow(), Fast::Untried)) {
        return None;
    }
    let plan = plan_now(dev_mem, fb, addr, len);
    if plan.is_none() {
        // no PL310, no framebuffer: the same at every acquisition
        FAST.with(|f| *f.borrow_mut() = Fast::Failed);
    }
    plan
}

fn plan_now(dev_mem: &File, fb: &Path, addr: u32, len: usize) -> Option<FastPlan> {
    let sync = OuterSync::open(dev_mem, Path::new(L2C_NODE), L2C_ADDR)?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC)
        .open(fb)
        .ok()?;
    let fix = crate::core::sys::fb::get_fix_screeninfo(&file).ok()?;
    // (`smem_start` is a `c_ulong`: 32 bits on the DE10-Nano)
    #[allow(clippy::unnecessary_cast)]
    let start = fix.smem_start as u64;
    window_offset(start, u64::from(addr), len)?;
    Some(FastPlan {
        fb: file,
        sync,
        addr,
        len,
        start,
    })
}

/// The offset of `addr` in the framebuffer's memory from `start`: on a
/// page boundary, at or after it.
fn window_offset(start: u64, addr: u64, len: usize) -> Option<u64> {
    let off = addr.checked_sub(start)?;
    (off.is_multiple_of(4096) && len > 0).then_some(off)
}

/// The stride that makes `rows` rows of the driver's memory reach `end`
/// bytes from `smem_start`: a multiple of 64 bytes, at least `stride`.
pub(super) fn reaching_stride(end: u64, rows: u32, stride: u32) -> Option<u32> {
    if rows == 0 {
        return None;
    }
    let s = end.div_ceil(u64::from(rows)).next_multiple_of(64);
    u32::try_from(s.max(u64::from(stride))).ok()
}

impl FastPlan {
    /// The stride for Main's `rows` and `stride` that makes the driver's
    /// memory reach the window's end.
    #[must_use]
    pub fn stride(&self, rows: u32, stride: u32) -> Option<u32> {
        let end = u64::from(self.addr) + self.len as u64 - self.start;
        reaching_stride(end, rows, stride)
    }

    /// The wide mode could not be written (refused, not applied, the
    /// console not ready): the window is not tried again in this process
    /// (each try costs two mode writes).
    pub fn give_up(self) {
        log::info!("MiSTer compositor: the rasterizer's memory stays on /dev/mem");
        FAST.with(|f| *f.borrow_mut() = Fast::Failed);
    }

    /// Maps the window from `/dev/fb0` (while the driver's mode reaches
    /// it) and keeps it for the process. False when the kernel refuses:
    /// not tried again.
    #[must_use]
    pub fn map(self) -> bool {
        let fast = self.map_now();
        let ok = fast.is_some();
        FAST.with(|f| {
            *f.borrow_mut() = match fast {
                Some(m) => Fast::Mapped(Arc::new(m)),
                None => Fast::Failed,
            }
        });
        ok
    }

    fn map_now(self) -> Option<FastMap> {
        let off = window_offset(self.start, u64::from(self.addr), self.len)?;
        match DeviceMap::map(&self.fb, self.len, off, true) {
            Ok(map) => {
                log::info!(
                    "MiSTer compositor: the rasterizer's memory mapped write-combined ({} MiB at {:#x})",
                    self.len >> 20,
                    self.addr
                );
                Some(FastMap {
                    addr: self.addr,
                    len: self.len,
                    map,
                    sync: self.sync,
                })
            }
            Err(e) => {
                log::warn!(
                    "MiSTer compositor: no write-combined mapping of the rasterizer's memory ({e}), /dev/mem"
                );
                None
            }
        }
    }
}

/// Tests: whether the window may still be tried (never tried, or tried
/// while the console could not be held).
#[cfg(test)]
pub(super) fn untried() -> bool {
    FAST.with(|f| matches!(*f.borrow(), Fast::Untried))
}

/// Tests: the window of this thread forgotten, or set.
#[cfg(test)]
pub(super) fn set_for_test(m: Option<FastMap>) {
    FAST.with(|f| {
        *f.borrow_mut() = match m {
            Some(m) => Fast::Mapped(Arc::new(m)),
            None => Fast::Untried,
        }
    });
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn strides_reach_the_window() {
        // the arena's end from Main's 1080p framebuffer
        let end = 0x3E09_0000u64 - 0x2200_1000;
        let s = reaching_stride(end, 1080, 7680).unwrap();
        assert_eq!(s % 64, 0);
        assert!(u64::from(s) * 1080 >= end);
        assert!(u64::from(s - 64) * 1080 < end);
        // never narrower than Main's
        assert_eq!(reaching_stride(100, 1080, 7680), Some(7680));
        assert_eq!(reaching_stride(end, 0, 7680), None);
        assert_eq!(reaching_stride(u64::MAX / 2, 1, 7680), None);
    }

    #[test]
    fn windows_start_on_a_page_after_the_framebuffer() {
        assert_eq!(
            window_offset(0x2200_1000, 0x3600_0000, 1),
            Some(0x13FF_F000)
        );
        assert_eq!(window_offset(0x2200_1000, 0x2200_0000, 1), None);
        assert_eq!(window_offset(0x2200_1800, 0x3600_0000, 1), None);
        assert_eq!(window_offset(0x2200_1000, 0x3600_0000, 0), None);
    }

    /// The sync writes the register and waits for its bit (a file stands
    /// in for the registers: the bit reads 0).
    #[test]
    fn outer_sync_writes_the_sync_register() {
        // the DE10-Nano's: an L2C-310 r3p3
        let regs = l2c(0x4100_30C9);
        let s = OuterSync::map(&regs, 0).unwrap();
        assert_eq!(s.sync, CACHE_SYNC);
        s.regs.write_u32_volatile(CACHE_SYNC, 0xFFFF_FFFE);
        s.sync();
        assert_eq!(s.regs.read_u32_volatile(CACHE_SYNC), 0);
        // r3p0 (erratum 753970): the unmapped register instead
        let regs = l2c(0x4100_30C5);
        let s = OuterSync::map(&regs, 0).unwrap();
        s.regs.write_u32_volatile(CACHE_SYNC, 7);
        s.regs.write_u32_volatile(DUMMY_SYNC, 7);
        s.sync();
        assert_eq!(s.regs.read_u32_volatile(CACHE_SYNC), 7);
        assert_eq!(s.regs.read_u32_volatile(DUMMY_SYNC), 0);
        // not an L2C-310: refused
        assert!(OuterSync::map(&l2c(0x4100_0080), 0).is_err()); // an L2C-220
        assert!(OuterSync::map(&l2c(0), 0).is_err());
    }

    /// A file standing in for the PL310's registers, `id` in `CACHE_ID`.
    pub(in super::super) fn l2c(id: u32) -> File {
        use std::os::unix::fs::FileExt;
        let regs = tempfile::tempfile().unwrap();
        regs.set_len(4096).unwrap();
        regs.write_all_at(&id.to_ne_bytes(), 0).unwrap();
        regs
    }

    /// A plan whose wide mode could not be written: never tried again.
    #[test]
    fn a_refused_mode_is_not_tried_again() {
        set_for_test(None);
        assert!(untried());
        let fb = tempfile::tempfile().unwrap();
        let plan = FastPlan {
            fb,
            sync: OuterSync::map(&l2c(0x4100_30C9), 0).unwrap(),
            addr: 0x3600_0000,
            len: 4096,
            start: 0x2200_1000,
        };
        plan.give_up();
        assert!(!untried());
        assert!(current().is_none());
        // no file is opened again: the plan is refused at once
        let dev_mem = tempfile::tempfile().unwrap();
        assert!(plan_for_test(&dev_mem).is_none());
        // a plan that cannot be made (here: no PL310 in the device tree, no
        // framebuffer) is not made again either
        set_for_test(None);
        assert!(plan_for_test(&dev_mem).is_none());
        assert!(!untried());
        set_for_test(None);
    }

    fn plan_for_test(dev_mem: &File) -> Option<FastPlan> {
        plan(dev_mem, Path::new("/nonexistent/fb0"), 0x3600_0000, 4096)
    }

    /// Only a node naming a PL310 lets the registers be mapped.
    #[test]
    fn the_device_tree_names_the_controller() {
        let dir = tempfile::tempdir().unwrap();
        let node = dir.path().join("compatible");
        let regs = tempfile::tempfile().unwrap();
        regs.set_len(8192).unwrap();
        std::os::unix::fs::FileExt::write_all_at(&regs, &0x4100_30C9u32.to_ne_bytes(), 4096)
            .unwrap();
        assert!(OuterSync::open(&regs, &node, 4096).is_none());
        std::fs::write(&node, b"arm,cortex-a9-pl310\0").unwrap();
        assert!(OuterSync::open(&regs, &node, 4096).is_none());
        std::fs::write(&node, b"arm,pl310-cache\0").unwrap();
        assert!(OuterSync::open(&regs, &node, 4096).is_some());
    }

    #[test]
    fn mapped_windows_cover_their_length_only() {
        let file = tempfile::tempfile().unwrap();
        file.set_len(8192).unwrap();
        let l2 = l2c(0x4100_30C9);
        let m = FastMap::for_test(
            0x3600_0000,
            DeviceMap::map(&file, 8192, 0, true).unwrap(),
            &l2,
        );
        assert!(m.covering(0x3600_0000, 8192).is_some());
        assert!(m.covering(0x3600_0000, 8193).is_none());
        assert!(m.covering(0x3600_1000, 10).is_none());
        set_for_test(Some(m));
        assert!(current().is_some());
        set_for_test(None);
        assert!(current().is_none());
    }
}
