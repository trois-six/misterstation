//! Signal handling: one handler for every caught signal, which only does
//! async-signal-safe work (atomic stores, `write(2)` to an `eventfd`,
//! `tgkill(2)`), and is installed without `SA_RESTART` so a blocking call
//! of the thread it lands on returns `EINTR`.

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

use std::io;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use super::EventFd;

pub use libc::SIGUSR1;

/// The highest signal number caught.
const MAX: usize = 64;

/// What the handler does for one signal.
struct Slot {
    /// The flag set to true and the eventfd signaled, set once by the
    /// first [`catch`] of the signal (a lock-free read in the handler).
    target: OnceLock<(&'static AtomicBool, Option<&'static EventFd>)>,
    /// The kernel id of the thread the signal is passed on to when it
    /// lands on another one (0: none).
    thread: AtomicI32,
}

static SLOTS: [Slot; MAX + 1] = [const {
    Slot {
        target: OnceLock::new(),
        thread: AtomicI32::new(0),
    }
}; MAX + 1];

/// What to do when a signal arrives.
#[derive(Debug, Clone, Copy)]
pub struct Catch {
    /// Set to true (the program polls it at safe points).
    pub flag: &'static AtomicBool,
    /// Signaled after `flag` is set, to end a wait on it.
    pub wake: Option<&'static EventFd>,
    /// When the signal lands on another thread, it is passed on to this
    /// one (a [`thread_id`]), whose blocking read then returns `EINTR`.
    pub thread: Option<i32>,
}

extern "C" fn handler(sig: libc::c_int) {
    let Some(slot) = usize::try_from(sig).ok().and_then(|s| SLOTS.get(s)) else {
        return;
    };
    // the wake-up first, so that whoever sees the flag drains it
    if let Some((flag, wake)) = slot.target.get() {
        if let Some(wake) = wake {
            wake.signal();
        }
        flag.store(true, Ordering::SeqCst);
    }
    let thread = slot.thread.load(Ordering::SeqCst);
    if thread != 0 && thread != thread_id() {
        // SAFETY: tgkill(2) on a thread of this process, a plain system
        // call (async-signal-safe).
        unsafe {
            libc::syscall(
                libc::SYS_tgkill,
                rustix::process::getpid().as_raw_nonzero().get(),
                thread,
                sig,
            );
        }
    }
}

/// Catches `sig` (at most 64): `what` is done when it arrives. The flag
/// and eventfd of a signal are set by its first `catch` (the handler reads
/// them lock-free); catching it again with the same ones only updates the
/// thread and reinstalls the handler, with others it fails
/// (`AlreadyExists`).
pub fn catch(sig: libc::c_int, what: Catch) -> io::Result<()> {
    let slot = usize::try_from(sig)
        .ok()
        .and_then(|s| SLOTS.get(s))
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let target = (what.flag, what.wake);
    let stored = slot.target.get_or_init(|| target);
    let same = std::ptr::eq(stored.0, target.0)
        && match (stored.1, target.1) {
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
    if !same {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    slot.thread
        .store(what.thread.unwrap_or(0), Ordering::SeqCst);
    let mut sa = empty_action();
    sa.sa_sigaction = handler as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // `handler` is async-signal-safe and the action has no SA_RESTART (and
    // no SA_SIGINFO: a one-argument handler)
    set_action(sig, &sa, None)
}

/// An all-zero `sigaction`: no handler (`SIG_DFL`), no flag, an empty
/// mask (the empty set is all zeros on Linux, glibc and musl alike).
fn empty_action() -> libc::sigaction {
    // SAFETY: all-zero bytes are a valid `sigaction` (plain integers, a
    // handler address of 0 and a zeroed mask).
    unsafe { std::mem::zeroed() }
}

/// `sigaction(sig, new, old)`. `new` holds no handler but [`handler`],
/// `SIG_IGN`, `SIG_DFL` or one `sigaction` itself returned.
fn set_action(
    sig: libc::c_int,
    new: &libc::sigaction,
    old: Option<&mut libc::sigaction>,
) -> io::Result<()> {
    let old = old.map_or(std::ptr::null_mut(), std::ptr::from_mut);
    // SAFETY: valid pointers (or null); the handlers installed are
    // async-signal-safe or dispositions (see the callers).
    if unsafe { libc::sigaction(sig, new, old) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// `SIGINT` and `SIGQUIT` ignored while alive, their previous actions
/// restored on drop (what `system()` does in its caller while the command
/// runs).
pub struct IgnoredInterrupts([libc::sigaction; 2]);

impl IgnoredInterrupts {
    pub fn new() -> Self {
        let mut ignore = empty_action();
        ignore.sa_sigaction = libc::SIG_IGN;
        let mut old = [empty_action(), empty_action()];
        for (sig, old) in [libc::SIGINT, libc::SIGQUIT].into_iter().zip(&mut old) {
            // ignoring a signal runs no code
            let _ = set_action(sig, &ignore, Some(old));
        }
        Self(old)
    }
}

impl Default for IgnoredInterrupts {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for IgnoredInterrupts {
    fn drop(&mut self) {
        for (sig, old) in [libc::SIGINT, libc::SIGQUIT].into_iter().zip(&self.0) {
            // restores an action `sigaction` itself returned in `new`
            let _ = set_action(sig, old, None);
        }
    }
}

/// Runs what the handler does for `sig` on this thread, as if it had
/// arrived (tests of the code that catches a signal).
#[cfg(test)]
pub fn simulate(sig: libc::c_int) {
    handler(sig);
}

/// The calling thread's kernel id (`gettid`, async-signal-safe).
pub fn thread_id() -> i32 {
    rustix::thread::gettid().as_raw_nonzero().get()
}

/// Sends `sig` to this process (`kill(getpid(), sig)`).
#[cfg(test)]
pub fn raise_in_process(sig: libc::c_int) -> io::Result<()> {
    let sig = rustix::process::Signal::from_named_raw(sig)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    Ok(rustix::process::kill_process(
        rustix::process::getpid(),
        sig,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    #[test]
    fn a_caught_signal_sets_its_flag_and_wakes() {
        static FLAG: AtomicBool = AtomicBool::new(false);
        static WAKE: OnceLock<EventFd> = OnceLock::new();
        let wake = WAKE.get_or_init(|| EventFd::new().unwrap());
        // SIGWINCH: nothing else in the tests uses it
        catch(
            libc::SIGWINCH,
            Catch {
                flag: &FLAG,
                wake: Some(wake),
                thread: None,
            },
        )
        .unwrap();
        raise_in_process(libc::SIGWINCH).unwrap();
        // delivered to some thread of the process
        let start = std::time::Instant::now();
        while !FLAG.load(Ordering::SeqCst) {
            assert!(start.elapsed().as_secs() < 10, "signal not delivered");
            std::thread::yield_now();
        }
        assert!(wake.take().is_some());
        assert!(
            catch(
                1000,
                Catch {
                    flag: &FLAG,
                    wake: None,
                    thread: None
                }
            )
            .is_err()
        );
        // the same targets again: accepted; others: refused
        let again = Catch {
            flag: &FLAG,
            wake: Some(wake),
            thread: Some(thread_id()),
        };
        catch(libc::SIGWINCH, again).unwrap();
        static OTHER: AtomicBool = AtomicBool::new(false);
        let other = Catch {
            flag: &OTHER,
            ..again
        };
        let err = catch(libc::SIGWINCH, other).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        let no_wake = Catch {
            wake: None,
            ..again
        };
        assert!(catch(libc::SIGWINCH, no_wake).is_err());
    }
}
