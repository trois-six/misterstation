//! Raw Linux ABI helpers for the ALSA and MrAudio backends. The ioctl
//! encoding is the asm-generic one, shared by ARM and x86.

use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

pub(crate) const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | ((ty as u32) << 8) | nr as u32
}

/// `_IO(ty, nr)`.
pub(crate) const fn io(ty: u8, nr: u8) -> u32 {
    ioc(0, ty, nr, 0)
}

/// `_IOR(ty, nr, T)`.
pub(crate) const fn ior<T>(ty: u8, nr: u8) -> u32 {
    ioc(IOC_READ, ty, nr, size_of::<T>())
}

/// `_IOW(ty, nr, T)`.
pub(crate) const fn iow<T>(ty: u8, nr: u8) -> u32 {
    ioc(IOC_WRITE, ty, nr, size_of::<T>())
}

/// `_IOWR(ty, nr, T)`.
pub(crate) const fn iowr<T>(ty: u8, nr: u8) -> u32 {
    ioc(IOC_READ | IOC_WRITE, ty, nr, size_of::<T>())
}

/// `open(2)` returning an owned descriptor (always `O_CLOEXEC`).
pub(crate) fn open(path: &str, flags: libc::c_int) -> io::Result<OwnedFd> {
    let c = CString::new(path)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
    // SAFETY: valid NUL-terminated path; the result is checked.
    let fd = unsafe { libc::open(c.as_ptr(), flags | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fd is a freshly opened descriptor we own.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// `ioctl(2)` with a pointer argument (or none, with a null pointer).
pub(crate) fn ioctl_ptr<T>(
    fd: &impl AsRawFd,
    request: u32,
    arg: *mut T,
) -> io::Result<libc::c_int> {
    // SAFETY: the caller passes a pointer valid for the request's size, or
    // null for requests without argument.
    let r = unsafe { libc::ioctl(fd.as_raw_fd(), request as _, arg) };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

/// `ioctl(2)` without argument.
pub(crate) fn ioctl_none(fd: &impl AsRawFd, request: u32) -> io::Result<libc::c_int> {
    ioctl_ptr::<u8>(fd, request, std::ptr::null_mut())
}

/// Copies `s` into a fixed, NUL-padded C char array (truncated to fit).
pub(crate) fn copy_name(dst: &mut [u8], s: &str) {
    dst.fill(0);
    let n = s.len().min(dst.len().saturating_sub(1));
    dst[..n].copy_from_slice(&s.as_bytes()[..n]);
}

/// The NUL-terminated string in a C char array.
pub(crate) fn c_str(b: &[u8]) -> &str {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    std::str::from_utf8(&b[..end]).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        let mut b = [0xffu8; 8];
        copy_name(&mut b, "Master Playback");
        assert_eq!(c_str(&b), "Master ");
        copy_name(&mut b, "PCM");
        assert_eq!(&b, b"PCM\0\0\0\0\0");
    }
}
