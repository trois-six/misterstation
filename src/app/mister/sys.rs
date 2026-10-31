//! Raw Linux ABI used by the MiSTer layer: ioctl numbers, `input_event`,
//! `uinput_user_dev`, and small `libc` wrappers. The ioctl encoding is the
//! asm-generic one, shared by ARM and x86.

use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | ((ty as u32) << 8) | nr as u32
}

/// `UI_DEV_CREATE`.
pub const UI_DEV_CREATE: u32 = ioc(0, b'U', 1, 0);
/// `UI_DEV_DESTROY`.
pub const UI_DEV_DESTROY: u32 = ioc(0, b'U', 2, 0);
/// `UI_SET_EVBIT`.
pub const UI_SET_EVBIT: u32 = ioc(IOC_WRITE, b'U', 100, size_of::<libc::c_int>());
/// `UI_SET_KEYBIT`.
pub const UI_SET_KEYBIT: u32 = ioc(IOC_WRITE, b'U', 101, size_of::<libc::c_int>());
/// `UI_GET_SYSNAME(len)`.
pub const fn ui_get_sysname(len: usize) -> u32 {
    ioc(IOC_READ, b'U', 44, len)
}
/// `EVIOCGRAB`.
pub const EVIOCGRAB: u32 = ioc(IOC_WRITE, b'E', 0x90, size_of::<libc::c_int>());
/// `KDSETMODE` / `KDGETMODE`.
pub const KDSETMODE: u32 = 0x4B3A;
pub const KDGETMODE: u32 = 0x4B3B;
pub const KD_TEXT: libc::c_int = 0;
pub const KD_GRAPHICS: libc::c_int = 1;

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const SYN_REPORT: u16 = 0;
pub const BUS_USB: u16 = 0x03;

/// Linux key codes used here (`input-event-codes.h`).
pub mod key {
    pub const F9: u16 = 67;
    pub const F12: u16 = 88;
}

/// `struct input_event` as the kernel lays it out for this process.
///
/// The kernel uses `__kernel_ulong_t` seconds/microseconds (32 bits on
/// ARMv7, 64 on x86_64) whatever the libc's `time_t` is; musl's 64-bit
/// `time_t` on 32-bit ARM makes `libc::input_event` the wrong size there,
/// so the layout is spelled out.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct InputEvent {
    pub sec: libc::c_ulong,
    pub usec: libc::c_ulong,
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// `struct uinput_user_dev` (legacy setup, as Main uses it).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UinputUserDev {
    pub name: [u8; 80],
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
    pub ff_effects_max: u32,
    pub absmax: [i32; 64],
    pub absmin: [i32; 64],
    pub absfuzz: [i32; 64],
    pub absflat: [i32; 64],
}

/// Byte view of a plain `repr(C)` value, for `write(2)`.
pub fn as_bytes<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: T is a Copy repr(C) POD; reading its bytes is defined.
    unsafe { std::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) }
}

pub fn cstring(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))
}

/// `open(2)` returning an owned descriptor.
pub fn open(path: &Path, flags: libc::c_int) -> io::Result<OwnedFd> {
    let c = cstring(path)?;
    // SAFETY: valid NUL-terminated path; the result is checked.
    let fd = unsafe { libc::open(c.as_ptr(), flags | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fd is a freshly opened descriptor we own.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// `ioctl(2)` with an integer argument.
pub fn ioctl_int(fd: &impl AsRawFd, request: u32, arg: libc::c_int) -> io::Result<libc::c_int> {
    // SAFETY: the requests used with this helper take an int by value.
    let r = unsafe { libc::ioctl(fd.as_raw_fd(), request as _, arg) };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

/// `ioctl(2)` with a pointer argument.
pub fn ioctl_ptr<T>(fd: &impl AsRawFd, request: u32, arg: *mut T) -> io::Result<libc::c_int> {
    // SAFETY: the caller passes a pointer valid for the request's size.
    let r = unsafe { libc::ioctl(fd.as_raw_fd(), request as _, arg) };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

/// `write(2)` of the whole buffer in one call (short writes are errors:
/// FIFO and uinput writes must be atomic).
pub fn write_all_once(fd: &impl AsRawFd, buf: &[u8]) -> io::Result<()> {
    // SAFETY: buf is valid for buf.len() bytes.
    let n = unsafe { libc::write(fd.as_raw_fd(), buf.as_ptr().cast(), buf.len()) };
    if n < 0 {
        Err(io::Error::last_os_error())
    } else if n as usize != buf.len() {
        Err(io::Error::new(io::ErrorKind::WriteZero, "short write"))
    } else {
        Ok(())
    }
}

/// `poll(2)` on one descriptor for `POLLIN`; `None` waits forever.
/// Returns `Ok(true)` when readable, `Ok(false)` on timeout.
pub fn poll_in(fd: &impl AsRawFd, timeout_ms: Option<i32>) -> io::Result<bool> {
    let mut p = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid pollfd.
    let r = unsafe { libc::poll(&mut p, 1, timeout_ms.unwrap_or(-1)) };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(r > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_numbers_match_linux_headers() {
        // Values from <linux/uinput.h>, <linux/input.h>, <linux/kd.h>.
        assert_eq!(UI_DEV_CREATE, 0x5501);
        assert_eq!(UI_DEV_DESTROY, 0x5502);
        assert_eq!(UI_SET_EVBIT, 0x4004_5564);
        assert_eq!(UI_SET_KEYBIT, 0x4004_5565);
        assert_eq!(ui_get_sysname(64), 0x8040_552C);
        assert_eq!(EVIOCGRAB, 0x4004_4590);
    }

    #[test]
    fn kernel_struct_sizes() {
        assert_eq!(size_of::<UinputUserDev>(), 1116);
        let expected = if size_of::<libc::c_ulong>() == 8 {
            24
        } else {
            16
        };
        assert_eq!(size_of::<InputEvent>(), expected);
    }
}
