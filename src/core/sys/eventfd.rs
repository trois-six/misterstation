//! `eventfd(2)` wake-ups.

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};

use rustix::event::{EventfdFlags, eventfd};

/// A non-blocking, close-on-exec `eventfd`: [`signal`](Self::signal)
/// makes it readable until [`take`](Self::take) drains it. Writing is
/// async-signal-safe (one `write(2)`).
#[derive(Debug)]
pub struct EventFd(OwnedFd);

impl EventFd {
    /// A new descriptor with a counter of 0.
    pub fn new() -> io::Result<Self> {
        Ok(Self(eventfd(
            0,
            EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK,
        )?))
    }

    /// Adds `value` to the counter (`write` of 8 bytes); errors (an
    /// overflowing counter) are ignored, as the counter is then non-zero.
    pub fn add(&self, value: u64) {
        let _ = rustix::io::write(&self.0, &value.to_ne_bytes());
    }

    /// Adds 1 to the counter: the descriptor becomes readable.
    pub fn signal(&self) {
        self.add(1);
    }

    /// Reads and resets the counter (`read` of 8 bytes); `None` when it
    /// was 0 (nothing to read) or the read failed.
    pub fn take(&self) -> Option<u64> {
        let mut value = [0u8; 8];
        match rustix::io::read(&self.0, &mut value) {
            Ok(8) => Some(u64::from_ne_bytes(value)),
            _ => None,
        }
    }
}

impl AsFd for EventFd {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl AsRawFd for EventFd {
    fn as_raw_fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }
}

impl From<EventFd> for OwnedFd {
    fn from(fd: EventFd) -> Self {
        fd.0
    }
}

/// Reads and resets the counter of the `eventfd` `fd` (see
/// [`EventFd::take`]), for a descriptor owned elsewhere.
#[cfg(test)]
pub fn take(fd: BorrowedFd<'_>) -> Option<u64> {
    let mut value = [0u8; 8];
    match rustix::io::read(fd, &mut value) {
        Ok(8) => Some(u64::from_ne_bytes(value)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_until_taken() {
        let fd = EventFd::new().unwrap();
        assert_eq!(fd.take(), None);
        fd.signal();
        fd.add(2);
        assert_eq!(fd.take(), Some(3));
        assert_eq!(fd.take(), None);
        fd.add(7);
        assert_eq!(take(fd.as_fd()), Some(7));
    }
}
