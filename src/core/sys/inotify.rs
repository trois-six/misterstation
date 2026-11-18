//! `inotify(7)` watches: one descriptor creation, watch and event reader
//! shared by every watcher of the program.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use rustix::fs::inotify;

/// `sizeof(struct inotify_event)`: `wd`, `mask`, `cookie`, `len`, then
/// `len` bytes of NUL-padded name.
const HEADER: usize = 16;

/// A new non-blocking, close-on-exec inotify descriptor.
pub fn init() -> io::Result<OwnedFd> {
    Ok(inotify::init(
        inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK,
    )?)
}

/// Watches `path` for the events of `mask` (`IN_*` bits); returns the
/// watch descriptor.
pub fn add_watch(fd: impl AsFd, path: &Path, mask: u32) -> io::Result<i32> {
    Ok(inotify::add_watch(
        fd,
        path,
        inotify::WatchFlags::from_bits_retain(mask),
    )?)
}

/// One event read from an inotify descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event<'a> {
    /// The watch descriptor.
    pub wd: i32,
    /// The `IN_*` bits.
    pub mask: u32,
    /// The name of the file in the watched folder, without its NUL
    /// padding (empty for an event of the folder itself).
    pub name: &'a [u8],
}

/// Reads every event pending on the non-blocking inotify descriptor `fd`
/// and calls `f` with each, until none is left (`Ok`). An interrupted read
/// is retried; another error is returned (the events read before it were
/// passed to `f`).
pub fn drain(fd: impl AsFd, mut f: impl FnMut(Event<'_>)) -> io::Result<()> {
    let mut buf = [0u8; 4096];
    loop {
        let n = match rustix::io::read(fd.as_fd(), &mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(rustix::io::Errno::INTR) => continue,
            Err(rustix::io::Errno::AGAIN) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        parse(&buf[..n], &mut f);
    }
}

/// Calls `f` with each whole event of `bytes`.
pub fn parse(mut bytes: &[u8], f: &mut impl FnMut(Event<'_>)) {
    let u32_at = |b: &[u8], at: usize| u32::from_ne_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    while bytes.len() >= HEADER {
        let end = (HEADER + u32_at(bytes, 12) as usize).min(bytes.len());
        let name = &bytes[HEADER..end];
        let name = &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())];
        f(Event {
            wd: u32_at(bytes, 0) as i32,
            mask: u32_at(bytes, 4),
            name,
        });
        bytes = &bytes[end..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(wd: i32, mask: u32, name: &[u8], padded: usize) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&wd.to_ne_bytes());
        v.extend_from_slice(&mask.to_ne_bytes());
        v.extend_from_slice(&0u32.to_ne_bytes());
        v.extend_from_slice(&(padded as u32).to_ne_bytes());
        v.extend_from_slice(name);
        v.resize(v.len() + padded - name.len(), 0);
        v
    }

    #[test]
    fn parses_whole_events_and_strips_the_padding() {
        let mut bytes = event(1, 0x100, b"Volume.dat", 16);
        bytes.extend(event(2, 0x8000, b"", 0));
        // a truncated last event is cut at the buffer's end
        bytes.extend(event(3, 0x8, b"abc", 16)[..20].iter());
        let mut seen = Vec::new();
        parse(&bytes, &mut |e: Event<'_>| {
            seen.push((e.wd, e.mask, e.name.to_vec()));
        });
        assert_eq!(
            seen,
            [
                (1, 0x100, b"Volume.dat".to_vec()),
                (2, 0x8000, Vec::new()),
                (3, 0x8, b"abc".to_vec()),
            ]
        );
    }

    #[test]
    fn reads_the_events_of_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let fd = init().unwrap();
        let wd = add_watch(&fd, dir.path(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO).unwrap();
        let mut names = Vec::new();
        drain(&fd, |e| names.push((e.wd, e.name.to_vec()))).unwrap();
        assert!(names.is_empty());
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        // the close is reported when the last copy of the descriptor
        // closes: a child another test forked meanwhile holds one until
        // its exec
        let written = crate::test_support::wait_until(crate::test_support::WAIT, || {
            drain(&fd, |e| names.push((e.wd, e.name.to_vec()))).unwrap();
            !names.is_empty()
        });
        assert!(written, "no event");
        assert_eq!(names, [(wd, b"a.txt".to_vec())]);
    }
}
