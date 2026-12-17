//! `ioctl(2)` requests.
//!
//! An `ioctl` lets the kernel read or write through its argument, so a
//! wrong argument type corrupts memory. The rule here: the generic helpers
//! of this module are private to `core::sys`; every request the program
//! makes has its own safe function in `core::sys`, taking or returning a
//! value of the kernel structure the request uses (defined in `core::sys`,
//! next to the function). The helpers check what they can:
//!
//! * [`read`], [`write`], [`read_write`] and [`read_bytes`] take a request
//!   number that encodes its direction and size (`_IOR`, `_IOW`, `_IOWR`)
//!   and assert that they match the argument (`Pod`: any bytes are a valid
//!   value, no padding);
//! * [`legacy`] is for the old requests that encode neither: their
//!   callers state the size the kernel copies, which is asserted;
//! * [`value`] passes an integer by value (requests such as `EVIOCGRAB`
//!   or `HCIDEVUP` that take one, whatever their encoding says);
//! * [`none`] passes no argument (a null pointer).
//!
//! A structure holding a pointer the kernel follows (ALSA's
//! `snd_xferi`, `snd_ctl_elem_list`) cannot be checked this way: its
//! request gets a function that builds the structure from a slice.

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

use std::io;
use std::os::fd::{AsFd, AsRawFd};

use bytemuck::Pod;

const IOC_NONE: u32 = 0;
const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

/// `_IOC(dir, ty, nr, size)`: the asm-generic encoding, shared by ARM,
/// AArch64 and x86.
pub const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | ((ty as u32) << 8) | nr as u32
}

/// `_IO(ty, nr)`.
pub const fn io(ty: u8, nr: u8) -> u32 {
    ioc(IOC_NONE, ty, nr, 0)
}

/// `_IOR(ty, nr, size)`.
pub const fn ior(ty: u8, nr: u8, size: usize) -> u32 {
    ioc(IOC_READ, ty, nr, size)
}

/// `_IOW(ty, nr, size)`.
pub const fn iow(ty: u8, nr: u8, size: usize) -> u32 {
    ioc(IOC_WRITE, ty, nr, size)
}

/// `_IOWR(ty, nr, size)`.
pub const fn iowr(ty: u8, nr: u8, size: usize) -> u32 {
    ioc(IOC_READ | IOC_WRITE, ty, nr, size)
}

/// `_IOC_DIR(request)`.
const fn dir(request: u32) -> u32 {
    request >> 30
}

/// `_IOC_SIZE(request)`.
const fn size(request: u32) -> usize {
    ((request >> 16) & 0x3fff) as usize
}

/// The raw call. The request parameter is `c_ulong` on glibc and `c_int`
/// on musl.
///
/// # Safety
/// `arg` must be what `request` expects of the file `fd` refers to: a
/// pointer to memory valid for the bytes the kernel reads or writes, or
/// an integer when it takes one by value.
unsafe fn call(fd: impl AsFd, request: u32, arg: usize) -> io::Result<libc::c_int> {
    // SAFETY: the caller's contract.
    let r = unsafe { libc::ioctl(fd.as_fd().as_raw_fd(), request as _, arg) };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

/// The memory an `ioctl` argument points to.
enum Mem<'a> {
    /// Read by the kernel only.
    In(&'a [u8]),
    /// Read and/or written by the kernel.
    InOut(&'a mut [u8]),
}

/// `ioctl(fd, request, arg)` passing the address of `arg`'s bytes, where
/// the kernel reads (and for [`Mem::InOut`] writes) at most their length.
/// Its callers check that: the size the request encodes (asserted here
/// too), or for the old requests that encode none, the size their caller
/// states ([`legacy`]).
fn mem(fd: impl AsFd, request: u32, arg: Mem<'_>) -> io::Result<libc::c_int> {
    let (addr, len) = match arg {
        Mem::In(b) => (b.as_ptr() as usize, b.len()),
        Mem::InOut(b) => (b.as_mut_ptr() as usize, b.len()),
    };
    assert!(
        dir(request) == IOC_NONE || size(request) <= len,
        "ioctl {request:#x} uses more than {len} bytes"
    );
    // SAFETY: `addr` is valid for reads of `len` bytes, all initialized,
    // and for `Mem::InOut` for writes of them as plain bytes; the kernel
    // uses at most `len` of them (above, or the stated size of a legacy
    // request) and writes only through a `Mem::InOut` (the callers pass
    // `Mem::In` for `_IOW` requests alone).
    unsafe { call(fd, request, addr) }
}

/// `ioctl(fd, request, arg)` for an `_IOR` request: the kernel writes a
/// `T`. Panics when the request does not encode a read of `T`'s size.
pub(super) fn read<T: Pod>(fd: impl AsFd, request: u32, arg: &mut T) -> io::Result<libc::c_int> {
    assert!(
        dir(request) == IOC_READ && size(request) == size_of::<T>(),
        "ioctl {request:#x} does not read a {}-byte value",
        size_of::<T>()
    );
    // any bytes are a valid `T`
    mem(fd, request, Mem::InOut(bytemuck::bytes_of_mut(arg)))
}

/// `ioctl(fd, request, arg)` for an `_IOW` request: the kernel reads a
/// `T`. Panics when the request does not encode a write of `T`'s size.
pub(super) fn write<T: Pod>(fd: impl AsFd, request: u32, arg: &T) -> io::Result<libc::c_int> {
    assert!(
        dir(request) == IOC_WRITE && size(request) == size_of::<T>(),
        "ioctl {request:#x} does not write a {}-byte value",
        size_of::<T>()
    );
    // all initialized (`Pod` has no padding); the kernel does not write
    mem(fd, request, Mem::In(bytemuck::bytes_of(arg)))
}

/// `ioctl(fd, request, arg)` for an `_IOWR` request: the kernel reads and
/// writes a `T`. Panics when the request does not encode that.
pub(super) fn read_write<T: Pod>(
    fd: impl AsFd,
    request: u32,
    arg: &mut T,
) -> io::Result<libc::c_int> {
    assert!(
        dir(request) == IOC_READ | IOC_WRITE && size(request) == size_of::<T>(),
        "ioctl {request:#x} does not read and write a {}-byte value",
        size_of::<T>()
    );
    mem(fd, request, Mem::InOut(bytemuck::bytes_of_mut(arg)))
}

/// `ioctl(fd, request, buf)` for an `_IOR` request whose size is the
/// buffer's (`EVIOCGNAME(len)`, `EVIOCGBIT(ev, len)`...). Panics when the
/// request reads more than `buf` holds.
pub(super) fn read_bytes(fd: impl AsFd, request: u32, buf: &mut [u8]) -> io::Result<libc::c_int> {
    assert!(
        dir(request) == IOC_READ && size(request) <= buf.len(),
        "ioctl {request:#x} reads more than {} bytes",
        buf.len()
    );
    mem(fd, request, Mem::InOut(buf))
}

/// `ioctl(fd, request, arg)` for an old request that encodes neither
/// direction nor size, which reads and/or writes the first `kernel_size`
/// bytes of `arg`. Panics when `T` is smaller.
pub(super) fn legacy<T: Pod>(
    fd: impl AsFd,
    request: u32,
    kernel_size: usize,
    arg: &mut T,
) -> io::Result<libc::c_int> {
    assert!(
        kernel_size <= size_of::<T>(),
        "ioctl {request:#x}: argument too small"
    );
    // the kernel uses the first `kernel_size` bytes; any bytes are a
    // valid `T`
    mem(fd, request, Mem::InOut(bytemuck::bytes_of_mut(arg)))
}

/// `ioctl(fd, request, value)` for a request that takes an integer by
/// value (whatever its encoding says: `EVIOCGRAB`, `HCIDEVUP` and the
/// `UI_SET_*BIT` requests are encoded as `_IOW` but take their argument by
/// value).
///
/// Only for the requests listed in [`ValueRequest`].
pub fn value(fd: impl AsFd, request: ValueRequest, value: libc::c_int) -> io::Result<libc::c_int> {
    // SAFETY: each `ValueRequest` takes an integer by value.
    unsafe { call(fd, request as u32, value as usize) }
}

/// The requests that take an integer argument by value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum ValueRequest {
    /// `EVIOCGRAB`: grab (1) or release (0) an input device.
    EvioCGrab = iow(b'E', 0x90, size_of::<libc::c_int>()),
    /// `UI_SET_EVBIT`: an event type a uinput device sends.
    UiSetEvBit = iow(b'U', 100, size_of::<libc::c_int>()),
    /// `UI_SET_KEYBIT`: a key a uinput device sends.
    UiSetKeyBit = iow(b'U', 101, size_of::<libc::c_int>()),
    /// `KDSETMODE`: `KD_TEXT` or `KD_GRAPHICS` on a console.
    KdSetMode = 0x4B3A,
    /// `KDSKBMODE`: the console keyboard's mode (`K_UNICODE`, `K_OFF`...).
    KdSkbMode = 0x4B45,
    /// `KDSETLED`: the keyboard's LEDs.
    KdSetLed = 0x4B32,
    /// `VT_ACTIVATE`: the virtual terminal to bring to the front.
    VtActivate = 0x5606,
    /// `HCIDEVUP`: a Bluetooth controller's index.
    HciDevUp = iow(b'H', 201, size_of::<libc::c_int>()),
    /// `HCIDEVDOWN`: a Bluetooth controller's index.
    HciDevDown = iow(b'H', 202, size_of::<libc::c_int>()),
    /// `LOOP_SET_FD`: a descriptor the loop device reads (see
    /// [`loop_set_fd`]).
    LoopSetFd = 0x4C00,
    /// `CDROM_DRIVE_STATUS`: the slot of a CD-ROM changer (`CDSL_CURRENT`).
    CdromDriveStatus = 0x5326,
    /// `CDROM_SELECT_SPEED`: a CD-ROM drive's read speed (0: its fastest).
    CdromSelectSpeed = 0x5322,
}

/// `LOOP_SET_FD`: makes the loop device `dev` read `file`.
pub fn loop_set_fd(dev: impl AsFd, file: impl AsFd) -> io::Result<()> {
    // `file` is borrowed, so it stays open during the call
    value(dev, ValueRequest::LoopSetFd, file.as_fd().as_raw_fd()).map(|_| ())
}

/// `ioctl(fd, request, NULL)` for a request without argument
/// (`UI_DEV_CREATE`, `LOOP_CLR_FD`, `BLKFLSBUF`, ALSA's `PREPARE`...). A
/// null pointer is never a valid user address, so whatever the request
/// expects, the kernel reads or writes nothing through it.
pub fn none(fd: impl AsFd, request: u32) -> io::Result<libc::c_int> {
    // SAFETY: no memory is passed.
    unsafe { call(fd, request, 0) }
}

/// `FIONREAD`: the bytes waiting to be read.
pub fn fionread(fd: impl AsFd) -> io::Result<usize> {
    Ok(rustix::io::ioctl_fionread(fd)? as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings_match_linux_headers() {
        assert_eq!(ValueRequest::EvioCGrab as u32, 0x4004_4590);
        assert_eq!(ValueRequest::UiSetEvBit as u32, 0x4004_5564);
        assert_eq!(ValueRequest::UiSetKeyBit as u32, 0x4004_5565);
        assert_eq!(ValueRequest::HciDevUp as u32, 0x4004_48C9);
        assert_eq!(ValueRequest::HciDevDown as u32, 0x4004_48CA);
        // linux/vt.h
        assert_eq!(ValueRequest::VtActivate as u32, 0x5606);
        // linux/cdrom.h
        assert_eq!(ValueRequest::CdromDriveStatus as u32, 0x5326);
        assert_eq!(ValueRequest::CdromSelectSpeed as u32, 0x5322);
        assert_eq!(io(b'U', 1), 0x5501);
        assert_eq!(dir(ior(b'E', 2, 8)), IOC_READ);
        assert_eq!(size(iowr(b'U', 0x12, 1224)), 1224);
    }

    #[test]
    #[should_panic(expected = "does not read")]
    fn a_read_of_the_wrong_size_panics() {
        let (rx, _tx) = rustix::pipe::pipe().unwrap();
        let mut v = 0u32;
        let _ = read(&rx, ior(b'E', 2, 8), &mut v);
    }

    #[test]
    fn fionread_counts_the_waiting_bytes() {
        let (rx, tx) = rustix::pipe::pipe().unwrap();
        assert_eq!(fionread(&rx).unwrap(), 0);
        rustix::io::write(&tx, b"abc").unwrap();
        assert_eq!(fionread(&rx).unwrap(), 3);
        // a request this pipe does not know fails cleanly
        assert!(none(&rx, io(b'U', 1)).is_err());
    }
}
