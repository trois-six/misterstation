//! Memory mappings of files and devices.
//!
//! A mapping of a file is only as stable as the file: if another program
//! truncates it, or the storage it is on goes away (a USB drive pulled, a
//! CIFS share lost), touching a page past the new end raises `SIGBUS`, and
//! bytes rewritten in place change under the `&[u8]` this module hands
//! out. [`FileBytes`] therefore reads small files into memory and maps
//! only large ones, which its callers keep to files that are not rewritten
//! while the program runs (see each caller).

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::path::Path;
use std::ptr::NonNull;

/// A mapping: `len` bytes at `ptr`, unmapped on drop.
#[derive(Debug)]
struct Mapping {
    ptr: NonNull<u8>,
    len: usize,
}

impl Mapping {
    /// `mmap(NULL, len, prot, flags, fd, offset)` (`fd` -1 without one:
    /// an anonymous mapping).
    fn new(
        fd: Option<BorrowedFd<'_>>,
        len: usize,
        offset: u64,
        prot: libc::c_int,
        flags: libc::c_int,
    ) -> io::Result<Self> {
        if len == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let offset = libc::off_t::try_from(offset)
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        // SAFETY: a new mapping chosen by the kernel (NULL hint), so no
        // existing memory is replaced; the result is checked.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                prot,
                flags,
                fd.map_or(-1, |fd| fd.as_raw_fd()),
                offset,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let ptr = NonNull::new(ptr.cast::<u8>()).ok_or_else(|| io::Error::other("mmap: NULL"))?;
        Ok(Self { ptr, len })
    }

    /// The mapped bytes (a readable mapping).
    fn bytes(&self) -> &[u8] {
        // SAFETY: `len` readable bytes are mapped at `ptr` while `self`
        // lives; `&self` gives no `&mut` to them meanwhile (a private
        // read-only file mapping: see the module docs for files changed by
        // other programs).
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    /// The mapped bytes, to write (a writable mapping).
    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: `len` bytes are mapped at `ptr` while `self` lives, and
        // `&mut self` makes this the only reference to them in the program
        // (a device's other users are outside it); the callers map them
        // writable.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: unmaps the mapping `new` created, once; no reference
        // into it outlives `self` (they borrow it).
        unsafe {
            libc::munmap(self.ptr.as_ptr().cast(), self.len);
        }
    }
}

// SAFETY: a mapping is plain memory owned by this value: it can be moved
// to and unmapped on another thread, and the shared accessors only read.
unsafe impl Send for Mapping {}
// SAFETY: as above; `&Mapping` only gives reads.
unsafe impl Sync for Mapping {}

/// A read-only private mapping of a whole file.
#[derive(Debug)]
pub struct Mmap(Mapping);

impl Mmap {
    /// Maps the `len` first bytes of `file` (`len > 0`).
    pub fn map(file: &File, len: usize) -> io::Result<Self> {
        Mapping::new(
            Some(file.as_fd()),
            len,
            0,
            libc::PROT_READ,
            libc::MAP_PRIVATE,
        )
        .map(Self)
    }

    /// The mapped bytes.
    pub fn as_slice(&self) -> &[u8] {
        self.0.bytes()
    }
}

/// A shared mapping of a device's memory (`/dev/fb0`, `/dev/mem`).
#[derive(Debug)]
pub struct DeviceMap {
    map: Mapping,
    writable: bool,
}

impl DeviceMap {
    /// Maps `len` bytes of `fd` from `offset`, read-write when `writable`
    /// (the descriptor must then be open for writing).
    pub fn map(fd: impl AsFd, len: usize, offset: u64, writable: bool) -> io::Result<Self> {
        let prot = if writable {
            libc::PROT_READ | libc::PROT_WRITE
        } else {
            libc::PROT_READ
        };
        Mapping::new(Some(fd.as_fd()), len, offset, prot, libc::MAP_SHARED)
            .map(|map| Self { map, writable })
    }

    /// The mapping's length.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len
    }

    /// Always false: an empty mapping cannot be made.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        false
    }

    /// The mapped memory, to write (a framebuffer). Panics on a read-only
    /// mapping.
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        assert!(self.writable, "DeviceMap: read-only mapping");
        self.map.bytes_mut()
    }

    /// One byte at `offset`, read as the device holds it now (a volatile
    /// read: device memory another processor writes). Panics past the end.
    pub fn read_volatile(&self, offset: usize) -> u8 {
        assert!(offset < self.map.len, "DeviceMap: read past the end");
        let byte = self.map.ptr.as_ptr().wrapping_add(offset);
        // SAFETY: `offset` is inside the readable mapping.
        unsafe { byte.read_volatile() }
    }

    /// The aligned 32-bit word at `offset`, read as the device holds it now
    /// (a volatile load: memory another bus master writes, MiSTer's FPGA
    /// through `/dev/mem`). Panics past the end or off a word boundary.
    pub fn read_u32_volatile(&self, offset: usize) -> u32 {
        assert!(
            offset.is_multiple_of(4) && offset + 4 <= self.map.len,
            "DeviceMap: unaligned or out-of-range word read"
        );
        // the mapping is page-aligned and `offset` a multiple of 4
        #[allow(clippy::cast_ptr_alignment)]
        let word = self.map.ptr.as_ptr().wrapping_add(offset).cast::<u32>();
        // SAFETY: four readable bytes at a word-aligned address inside the
        // mapping (page-aligned base, `offset % 4 == 0`).
        unsafe { word.read_volatile() }
    }

    /// Stores the aligned 32-bit word `value` at `offset` (one volatile
    /// store: the device sees exactly this write). Panics on a read-only
    /// mapping, past the end or off a word boundary.
    ///
    /// Takes `&self`: the device's memory is not memory this program owns
    /// (no reference into it is ever handed out with `&self`), and its
    /// users write disjoint parts of it from several threads.
    pub fn write_u32_volatile(&self, offset: usize, value: u32) {
        assert!(self.writable, "DeviceMap: read-only mapping");
        assert!(
            offset.is_multiple_of(4) && offset + 4 <= self.map.len,
            "DeviceMap: unaligned or out-of-range word write"
        );
        // the mapping is page-aligned and `offset` a multiple of 4
        #[allow(clippy::cast_ptr_alignment)]
        let word = self.map.ptr.as_ptr().wrapping_add(offset).cast::<u32>();
        // SAFETY: four writable bytes at a word-aligned address inside the
        // mapping; no Rust reference points into the device memory.
        unsafe { word.write_volatile(value) }
    }

    /// Copies `src` to `offset` with stores aligned to the destination
    /// ([`copy_to_device`]: NEON on the DE10-Nano; `offset` a multiple of
    /// 16, as uncached device memory faults on unaligned stores). Panics
    /// on a read-only mapping, past the end or, before a store, off a
    /// 16-byte boundary. `&self` for the same reason as
    /// [`Self::write_u32_volatile`].
    ///
    /// [`copy_to_device`]: crate::core::renderer::software::copy_to_device
    pub fn copy_from(&self, offset: usize, src: &[u8]) {
        assert!(self.writable, "DeviceMap: read-only mapping");
        assert!(
            offset
                .checked_add(src.len())
                .is_some_and(|end| end <= self.map.len),
            "DeviceMap: copy past the end"
        );
        assert!(offset.is_multiple_of(16), "DeviceMap: unaligned copy");
        let dst = self.map.ptr.as_ptr().wrapping_add(offset);
        // SAFETY: `src.len()` writable bytes from `offset` lie inside the
        // mapping (checked above), 16-byte aligned (page-aligned base,
        // `offset % 16 == 0`); `src` is ordinary memory of this program,
        // which cannot overlap a device mapping.
        unsafe { crate::core::renderer::software::copy_to_device(dst, src) }
    }
}

/// Waits until every store this thread made before it has left the
/// processor (`dsb st` on ARMv7, the first half of the kernel's `wmb()`;
/// a full fence elsewhere): before a device is told to read memory written
/// through a write-combined mapping, whose stores the processor may still
/// buffer. A compiler barrier as well.
pub fn store_barrier() {
    #[cfg(target_arch = "arm")]
    // SAFETY: `dsb st` waits for the earlier stores to complete; it reads
    // and writes no memory and no register. Std's fences emit `dmb ish`
    // (ordering within the processors' domain only) and `core::arch`'s
    // `__dsb` is unstable: no safe form waits for a device's view.
    unsafe {
        std::arch::asm!("dsb st", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "arm"))]
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
}

/// Memory of this process taken from the kernel directly (an anonymous
/// private mapping): its pages read as zeros and are given (zeroed) by the
/// kernel at their first touch, or all at once ahead of it
/// ([`populate`](Self::populate)); unmapped on drop. For the large
/// buffers of the software renderer (see `renderer::software::blocks`),
/// which the C library's `calloc` would write once more after the kernel
/// zeroed them (zig's musl on the DE10-Nano).
#[derive(Debug)]
pub struct AnonMap(Mapping);

impl AnonMap {
    /// `len` bytes (`len > 0`), rounded up to whole pages by the kernel.
    ///
    /// # Errors
    ///
    /// `mmap` fails (`len` is 0, or no memory is left).
    pub fn new(len: usize) -> io::Result<Self> {
        Mapping::new(
            None,
            len,
            0,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
        )
        .map(Self)
    }

    /// The mapping's length.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len
    }

    /// Always false: an empty mapping cannot be made.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }

    /// The memory, to read.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        self.0.bytes()
    }

    /// The memory, to read and write.
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        self.0.bytes_mut()
    }

    /// Makes every page present and writable now
    /// (`madvise(MADV_POPULATE_WRITE)`, Linux 5.14): the faults the first
    /// writes would take, taken here at once (on a thread that is not
    /// drawing). The pages keep what they hold. Fails on older kernels
    /// (`EINVAL`), the pages then come at their first touch.
    ///
    /// # Errors
    ///
    /// `madvise` fails: an older kernel, or no memory is left.
    pub fn populate(&self) -> io::Result<()> {
        // SAFETY: `madvise` on exactly this mapping; `MADV_POPULATE_WRITE`
        // only faults its pages in (as writes would, without changing
        // their contents: no Rust reference sees a difference) or fails.
        // Neither std nor rustix has a safe form (rustix's `madvise` is an
        // `unsafe fn` too).
        let r = unsafe {
            libc::madvise(
                self.0.ptr.as_ptr().cast(),
                self.0.len,
                libc::MADV_POPULATE_WRITE,
            )
        };
        if r == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

/// A file's bytes: read into memory when the file is at most `map_above`
/// bytes, mapped otherwise (see the module docs).
#[derive(Debug)]
pub enum FileBytes {
    Read(Box<[u8]>),
    Mapped(Mmap),
}

impl FileBytes {
    /// The bytes of the file at `path`; `None` when it cannot be opened,
    /// read or mapped, or is empty.
    pub fn open(path: &Path, map_above: usize) -> Option<Self> {
        let file = File::open(path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if len == 0 {
            return None;
        }
        if len > map_above
            && let Ok(map) = Mmap::map(&file, len)
        {
            return Some(Self::Mapped(map));
        }
        let mut bytes = Vec::with_capacity(len);
        io::Read::read_to_end(&mut &file, &mut bytes).ok()?;
        (!bytes.is_empty()).then(|| Self::Read(bytes.into_boxed_slice()))
    }

    pub fn as_slice(&self) -> &[u8] {
        match self {
            Self::Read(bytes) => bytes,
            Self::Mapped(map) => map.as_slice(),
        }
    }
}

impl AsRef<[u8]> for FileBytes {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Anonymous memory reads as zeros, holds what is written, and is
    /// populated without a change (Linux 5.14 or later; older kernels and
    /// qemu-user refuse `MADV_POPULATE_WRITE` with `EINVAL`, which the
    /// callers take as "pages come at first touch").
    #[test]
    fn anonymous_mappings() {
        let mut m = AnonMap::new(10_000).unwrap();
        assert_eq!(m.len(), 10_000);
        assert!(m.as_slice().iter().all(|&b| b == 0));
        m.as_mut_slice()[9_999] = 7;
        if let Err(e) = m.populate() {
            assert_eq!(e.raw_os_error(), Some(libc::EINVAL), "{e}");
        }
        assert_eq!(m.as_slice()[9_999], 7);
        assert!(AnonMap::new(0).is_err());
    }

    #[test]
    fn small_files_are_read_large_ones_mapped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.bin");
        let data: Vec<u8> = (0..10_000u32).map(|i| i as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let read = FileBytes::open(&path, 10_000).unwrap();
        assert!(matches!(read, FileBytes::Read(_)));
        assert_eq!(read.as_slice(), data);
        let mapped = FileBytes::open(&path, 9_999).unwrap();
        assert!(matches!(mapped, FileBytes::Mapped(_)));
        assert_eq!(mapped.as_slice(), data);
        // moved to and dropped on another thread
        std::thread::spawn(move || assert_eq!(mapped.as_slice().len(), 10_000))
            .join()
            .unwrap();
        std::fs::write(&path, b"").unwrap();
        assert!(FileBytes::open(&path, 0).is_none());
        assert!(FileBytes::open(&dir.path().join("missing"), 0).is_none());
    }

    #[test]
    fn device_maps_read_and_write_shared_memory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dev");
        std::fs::write(&path, [0u8; 8192]).unwrap();
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let mut map = DeviceMap::map(&file, 8192, 0, true).unwrap();
        map.as_mut_slice()[4100] = 0x34;
        let page = DeviceMap::map(&file, 4096, 4096, false).unwrap();
        assert_eq!(page.len(), 4096);
        assert_eq!(page.read_volatile(4), 0x34);
        drop(map);
        assert_eq!(std::fs::read(&path).unwrap()[4100], 0x34);
    }

    #[test]
    fn device_words_and_copies() {
        let file = tempfile::tempfile().unwrap();
        file.set_len(8192).unwrap();
        let map = DeviceMap::map(&file, 8192, 0, true).unwrap();
        map.write_u32_volatile(8, 0x1234_5678);
        assert_eq!(map.read_u32_volatile(8), 0x1234_5678);
        assert_eq!(map.read_volatile(8), 0x78);
        map.copy_from(4096, &[1, 2, 3, 4, 5]);
        assert_eq!(
            map.read_u32_volatile(4096),
            u32::from_ne_bytes([1, 2, 3, 4])
        );
        assert_eq!(map.read_volatile(4100), 5);
    }

    /// The copy of a 640x480 YUV 4:2:0 picture into device memory as the
    /// FPGA compositor's `Slot::write_plane` makes it (one
    /// [`DeviceMap::copy_from`] per plane, the strides matching), its
    /// source `BENCH_SRC_OFF` bytes (8 by default) past a 16-byte boundary.
    /// `BENCH_N` pictures (10 by default): under qemu-arm with `BENCH_N=0`
    /// and `BENCH_N=1` for the ARM instructions of one picture
    /// (`docs/research/performance-baseline.md`). The board's bus cost of
    /// the stores (uncached `/dev/mem`) is not seen here.
    #[test]
    #[ignore]
    fn bench_copy_from() {
        let env = |name: &str, default: usize| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(default)
        };
        let (n, src_off) = (env("BENCH_N", 10), env("BENCH_SRC_OFF", 8));
        let (luma, chroma): (usize, usize) = (640 * 480, 320 * 240);
        let bytes = luma + 2 * chroma;
        let file = tempfile::tempfile().unwrap();
        let len = bytes.next_multiple_of(4096);
        file.set_len(len as u64).unwrap();
        let map = DeviceMap::map(&file, len, 0, true).unwrap();
        let buf: Vec<u8> = (0..bytes + 32).map(|i| i as u8).collect();
        let skip = (16 - buf.as_ptr() as usize % 16) % 16 + src_off % 16;
        let src = &buf[skip..skip + bytes];
        let planes = [(0, luma), (luma, chroma), (luma + chroma, chroma)];
        for _ in 0..n {
            for &(off, size) in &planes {
                map.copy_from(off, std::hint::black_box(&src[off..off + size]));
            }
        }
        assert!(n == 0 || map.read_volatile(bytes - 1) == src[bytes - 1]);
    }

    #[test]
    #[should_panic(expected = "out-of-range")]
    fn device_words_stay_inside() {
        let file = tempfile::tempfile().unwrap();
        file.set_len(4096).unwrap();
        let map = DeviceMap::map(&file, 4096, 0, true).unwrap();
        map.read_u32_volatile(4094);
    }

    #[test]
    #[should_panic(expected = "unaligned copy")]
    fn device_copies_stay_aligned() {
        let file = tempfile::tempfile().unwrap();
        file.set_len(4096).unwrap();
        let map = DeviceMap::map(&file, 4096, 0, true).unwrap();
        map.copy_from(8, &[1; 64]);
    }

    #[test]
    #[should_panic(expected = "read-only")]
    fn a_read_only_map_cannot_be_written() {
        let file = tempfile::tempfile().unwrap();
        file.set_len(4096).unwrap();
        let mut map = DeviceMap::map(&file, 4096, 0, false).unwrap();
        map.as_mut_slice()[0] = 1;
    }
}
