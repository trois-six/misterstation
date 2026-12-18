//! Safe wrappers over the Linux system interfaces the program uses (not an
//! ES file).
//!
//! Most system calls go through `rustix` (pure Rust, direct system calls,
//! safe API). What `rustix` cannot express safely lives here, each behind
//! a safe function with its invariant checked or documented:
//!
//! * [`poll`] over `pollfd` arrays built from raw descriptors (the backends'
//!   wait loops);
//! * [`ioctl`]: one safe function per request the program makes, with
//!   the kernel structure it uses ([`input`], [`kd`], [`rtc`], [`alsa`]...),
//!   over a few private helpers that check the size and direction a
//!   request number encodes against the argument type;
//! * [`mmap`]: file and device mappings;
//! * [`signal`]: the one signal handler of the program, which only stores
//!   flags and writes wake-ups;
//! * [`ifaddrs`]: the `getifaddrs` list;
//! * [`shell`]: C's `system()`, which ES launches games with.
//!
//! See the "Unsafe policy" section of `docs/ARCHITECTURE.md`.

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

use std::io;
use std::os::fd::{AsFd, AsRawFd};

pub mod alsa;
pub mod block;
pub mod cdrom;
pub mod eventfd;
pub mod fb;
pub mod ifaddrs;
pub mod inotify;
pub mod input;
pub mod ioctl;
pub mod kd;
pub mod mmap;
pub mod process;
pub mod rtc;
pub mod rtnetlink;
pub mod signal;
pub mod time;

pub use eventfd::EventFd;

/// `poll(2)` on `fds` for at most `timeout_ms` milliseconds (negative:
/// forever). Returns the number of entries with events; `revents` is set
/// in each entry. An interrupted wait is an `Interrupted` error.
///
/// The entries hold raw descriptors: a closed or reused number only makes
/// `poll` report `POLLNVAL` or another descriptor's readiness, nothing is
/// read or written through it here.
pub fn poll(fds: &mut [libc::pollfd], timeout_ms: i32) -> io::Result<usize> {
    // SAFETY: `fds` is a valid, exclusively borrowed array of `fds.len()`
    // entries; poll only writes their `revents`.
    let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(n as usize)
    }
}

/// The `pollfd` entry waiting for `fd` to be readable.
pub fn poll_entry(fd: impl AsFd) -> libc::pollfd {
    libc::pollfd {
        fd: fd.as_fd().as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    }
}

/// `poll(2)` on one descriptor for `POLLIN`, at most `timeout_ms`
/// milliseconds (negative: forever). `Ok(true)` when it has events
/// (readable, hung up or failed), `Ok(false)` on timeout.
pub fn poll_in(fd: impl AsFd, timeout_ms: i32) -> io::Result<bool> {
    let mut p = [poll_entry(fd)];
    poll(&mut p, timeout_ms).map(|n| n > 0)
}

/// C's `strerror(errnum)`: the C library's message for an `errno` value
/// (std formats it with the thread-safe `strerror_r`).
pub fn strerror(errnum: i32) -> String {
    let message = io::Error::from_raw_os_error(errnum).to_string();
    match message.rfind(" (os error ") {
        Some(at) => message[..at].to_owned(),
        None => message,
    }
}

/// The netlink protocols opened by [`netlink_socket`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Netlink {
    /// `NETLINK_ROUTE`: links, addresses, routes.
    Route,
    /// `NETLINK_KOBJECT_UEVENT`: the kernel's device events.
    KobjectUevent,
}

/// A close-on-exec raw netlink socket of `protocol` bound to the multicast
/// `groups` (no privilege needed), non-blocking when asked.
pub fn netlink_socket(
    protocol: Netlink,
    groups: u32,
    nonblocking: bool,
) -> io::Result<std::os::fd::OwnedFd> {
    use rustix::net::{AddressFamily, SocketFlags, SocketType, netlink};
    let mut flags = SocketFlags::CLOEXEC;
    if nonblocking {
        flags |= SocketFlags::NONBLOCK;
    }
    let protocol = match protocol {
        // NETLINK_ROUTE is 0, the default protocol
        Netlink::Route => None,
        Netlink::KobjectUevent => Some(netlink::KOBJECT_UEVENT),
    };
    let fd = rustix::net::socket_with(AddressFamily::NETLINK, SocketType::RAW, flags, protocol)?;
    rustix::net::bind(&fd, &netlink::SocketAddrNetlink::new(0, groups))?;
    Ok(fd)
}

/// The number of processors the program may run on (`sched_getaffinity`:
/// what musl's `sysconf(_SC_NPROCESSORS_ONLN)` counts; glibc counts the
/// online processors, the same set unless an affinity mask restricts it),
/// 0 when unknown.
pub fn online_cpus() -> usize {
    rustix::thread::sched_getaffinity(None).map_or(0, |set| set.count() as usize)
}

/// The minor page faults of the process so far (`getrusage`, for the
/// tests; the board probe in `examples/` reads `/proc/self/stat`).
#[cfg(test)]
pub fn minor_page_faults() -> i64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: getrusage fills the struct it is given.
    unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
    // SAFETY: zeroed, then filled: an initialized plain-data struct.
    let usage = unsafe { usage.assume_init() };
    // `c_long`: 32 bits on armv7
    #[allow(clippy::useless_conversion)]
    i64::from(usage.ru_minflt)
}

/// C's `system(command)`: runs `command` with `/bin/sh -c`, `SIGCHLD`
/// blocked and `SIGINT` / `SIGQUIT` ignored in the caller while it waits,
/// and returns the wait status (-1 when the shell could not be run).
/// `std::process::Command` does not block or ignore those signals, which
/// ES's launches rely on.
pub fn shell(command: &std::ffi::CStr) -> i32 {
    // SAFETY: `command` is a valid NUL-terminated string.
    unsafe { libc::system(command.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_reports_a_readable_eventfd() {
        let fd = EventFd::new().unwrap();
        assert!(!poll_in(&fd, 0).unwrap());
        fd.signal();
        assert!(poll_in(&fd, 0).unwrap());
        let mut fds = [poll_entry(&fd), poll_entry(&fd)];
        assert_eq!(poll(&mut fds, 0).unwrap(), 2);
        assert!(fds.iter().all(|p| p.revents & libc::POLLIN != 0));
        // a closed descriptor is reported, not used
        let mut bad = [libc::pollfd {
            fd: i32::MAX,
            events: libc::POLLIN,
            revents: 0,
        }];
        assert_eq!(poll(&mut bad, 0).unwrap(), 1);
        assert_eq!(bad[0].revents, libc::POLLNVAL);
    }

    #[test]
    fn strerror_is_the_c_library_message() {
        // SAFETY: strerror returns a valid NUL-terminated string.
        let message = unsafe { libc::strerror(libc::ENOENT) };
        // SAFETY: as above.
        let c = unsafe { std::ffi::CStr::from_ptr(message) };
        assert_eq!(strerror(libc::ENOENT), c.to_str().unwrap());
        assert_eq!(strerror(libc::EACCES), "Permission denied");
    }

    #[test]
    fn online_cpus_counts_the_processors() {
        assert!(online_cpus() >= 1);
    }

    #[test]
    fn shell_returns_the_wait_status() {
        assert_eq!(shell(c"exit 3"), 3 << 8);
    }
}
