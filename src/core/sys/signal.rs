//! Signal handling: one handler for every caught signal, which only does
//! async-signal-safe work (atomic stores, `write(2)` to an `eventfd`,
//! `tgkill(2)`), and is installed without `SA_RESTART` so a blocking call
//! of the thread it lands on returns `EINTR`.

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, Ordering};

use super::EventFd;

pub use libc::{SIGINT, SIGTERM, SIGUSR1};

/// The highest signal number caught.
const MAX: usize = 64;

/// What the handler does for one signal.
struct Slot {
    /// Set to true.
    flag: AtomicPtr<AtomicBool>,
    /// Signaled after the flag is set (null: none).
    wake: AtomicPtr<EventFd>,
    /// The kernel id of the thread the signal is passed on to when it
    /// lands on another one (0: none).
    thread: AtomicI32,
}

#[allow(clippy::declare_interior_mutable_const)]
const EMPTY: Slot = Slot {
    flag: AtomicPtr::new(std::ptr::null_mut()),
    wake: AtomicPtr::new(std::ptr::null_mut()),
    thread: AtomicI32::new(0),
};

static SLOTS: [Slot; MAX + 1] = [EMPTY; MAX + 1];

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
    let flag = slot.flag.load(Ordering::SeqCst);
    let wake = slot.wake.load(Ordering::SeqCst);
    // the wake-up first, so that whoever sees the flag drains it
    // SAFETY: only `&'static EventFd` values are stored (see `catch`).
    if let Some(wake) = unsafe { wake.as_ref() } {
        wake.signal();
    }
    // SAFETY: only `&'static AtomicBool` values are stored.
    if let Some(flag) = unsafe { flag.as_ref() } {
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

/// Catches `sig` (at most 64): `what` is done when it arrives. Replaces
/// what was done before for it.
pub fn catch(sig: libc::c_int, what: Catch) -> io::Result<()> {
    let slot = usize::try_from(sig)
        .ok()
        .and_then(|s| SLOTS.get(s))
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    slot.flag
        .store(std::ptr::from_ref(what.flag).cast_mut(), Ordering::SeqCst);
    slot.wake.store(
        what.wake
            .map_or(std::ptr::null_mut(), |w| std::ptr::from_ref(w).cast_mut()),
        Ordering::SeqCst,
    );
    slot.thread
        .store(what.thread.unwrap_or(0), Ordering::SeqCst);
    // SAFETY: an all-zero sigaction is a valid value (no handler, no flag,
    // an empty mask), its fields are set below.
    let mut sa: libc::sigaction = unsafe { std::mem::zeroed() };
    sa.sa_sigaction = handler as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: a valid, exclusively borrowed signal set.
    unsafe { libc::sigemptyset(&raw mut sa.sa_mask) };
    // SAFETY: `handler` is async-signal-safe and the action has no
    // SA_RESTART (and no SA_SIGINFO: a one-argument handler).
    if unsafe { libc::sigaction(sig, &raw const sa, std::ptr::null_mut()) } != 0 {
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
        // SAFETY: an all-zero sigaction is a valid value (no handler, no
        // flag, an empty mask); `ignore` is set to SIG_IGN below.
        let mut ignore: libc::sigaction = unsafe { std::mem::zeroed() };
        ignore.sa_sigaction = libc::SIG_IGN;
        // SAFETY: as above; overwritten by `sigaction` with the previous
        // actions.
        let mut old: [libc::sigaction; 2] = unsafe { std::mem::zeroed() };
        for (sig, old) in [libc::SIGINT, libc::SIGQUIT].into_iter().zip(&mut old) {
            // SAFETY: valid pointers; ignoring a signal runs no code.
            unsafe { libc::sigaction(sig, &raw const ignore, old) };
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
            // SAFETY: restores an action `sigaction` itself returned in
            // `new` (a handler installed then, or a disposition).
            unsafe { libc::sigaction(sig, old, std::ptr::null_mut()) };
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
    }
}
