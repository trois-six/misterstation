//! Linux ABI constants and small system call helpers of the MiSTer
//! layer. The kernel structures and the ioctl requests themselves live in
//! `core::sys` (`core::sys::input` for evdev and uinput, `core::sys::kd`
//! for the console).

use std::fs::OpenOptions;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub use crate::core::sys::input::{InputEvent, UinputUserDev};
pub use crate::core::sys::kd::{KD_GRAPHICS, KD_TEXT};

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const SYN_REPORT: u16 = 0;
pub const BUS_USB: u16 = 0x03;

/// Linux key codes used here (`input-event-codes.h`).
pub mod key {
    pub const F9: u16 = 67;
    pub const F12: u16 = 88;
}

/// `open(2)` returning an owned descriptor: `flags` holds the access mode
/// (`O_RDONLY`, `O_WRONLY`, `O_RDWR`) and the other `O_*` flags; the file
/// is never created or truncated, and always `O_CLOEXEC`.
pub fn open(path: &Path, flags: libc::c_int) -> io::Result<OwnedFd> {
    let access = flags & libc::O_ACCMODE;
    OpenOptions::new()
        .read(access == libc::O_RDONLY || access == libc::O_RDWR)
        .write(access == libc::O_WRONLY || access == libc::O_RDWR)
        .custom_flags(flags & !libc::O_ACCMODE)
        .open(path)
        .map(OwnedFd::from)
}

/// `write(2)` of the whole buffer in one call (short writes are errors:
/// FIFO and uinput writes must be atomic).
pub fn write_all_once(fd: impl AsFd, buf: &[u8]) -> io::Result<()> {
    let n = rustix::io::write(fd, buf)?;
    if n != buf.len() {
        Err(io::Error::new(io::ErrorKind::WriteZero, "short write"))
    } else {
        Ok(())
    }
}

/// `poll(2)` on one descriptor for `POLLIN`; `None` waits forever.
/// Returns `Ok(true)` when readable, `Ok(false)` on timeout.
pub fn poll_in(fd: impl AsFd, timeout_ms: Option<i32>) -> io::Result<bool> {
    crate::core::sys::poll_in(fd, timeout_ms.unwrap_or(-1))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn open_uses_the_access_mode_and_never_creates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        assert!(open(&path, libc::O_RDONLY).is_err());
        std::fs::write(&path, b"abc").unwrap();
        let fd = open(&path, libc::O_WRONLY | libc::O_NONBLOCK).unwrap();
        write_all_once(&fd, b"x").unwrap();
        drop(fd);
        // no truncation
        assert_eq!(std::fs::read(&path).unwrap(), b"xbc");
        let fd = open(&path, libc::O_RDONLY).unwrap();
        assert!(rustix::io::write(&fd, b"y").is_err());
        assert!(poll_in(&fd, Some(0)).unwrap());
    }
}
