//! Signal handling: one handler for every caught signal, which only does
//! async-signal-safe work (atomic stores, `write(2)` to an `eventfd`,
//! `tgkill(2)`), and is installed without `SA_RESTART` so a blocking call
//! of the thread it lands on returns `EINTR`; and SDL's emergency cleanup
//! on fatal signals ([`on_fatal`]).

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
        tgkill(thread, sig);
    }
}

/// `tgkill(2)`: `sig` to thread `thread` of this process
/// (async-signal-safe).
fn tgkill(thread: i32, sig: libc::c_int) {
    // SAFETY: tgkill(2) on a thread of this process, a plain system call
    // (async-signal-safe).
    unsafe {
        libc::syscall(
            libc::SYS_tgkill,
            rustix::process::getpid().as_raw_nonzero().get(),
            thread,
            sig,
        );
    }
}

/// SDL's `fatal_signals` (`SDL_evdev_kbd.c`): the signals whose default
/// action ends the program, but `SIGTERM` and `SIGINT` (`SDL_QuitInit`
/// makes them a quit event).
pub const FATAL_SIGNALS: [libc::c_int; 9] = [
    libc::SIGHUP,
    libc::SIGQUIT,
    libc::SIGILL,
    libc::SIGABRT,
    libc::SIGFPE,
    libc::SIGSEGV,
    libc::SIGPIPE,
    libc::SIGBUS,
    libc::SIGSYS,
];

/// The emergency cleanup of one signal: what runs, and the action it
/// replaced (restored when the signal arrives).
struct Fatal {
    cleanup: OnceLock<fn()>,
    old: OnceLock<libc::sigaction>,
}

static FATALS: [Fatal; MAX + 1] = [const {
    Fatal {
        cleanup: OnceLock::new(),
        old: OnceLock::new(),
    }
}; MAX + 1];

/// SDL's `kbd_cleanup_signal_action`: the previous action back first,
/// then the cleanup, then the signal raised again on this thread (it is
/// delivered, to the previous action, as this handler returns: SDL
/// unblocks it first to deliver it inside `raise`, the same outcome).
extern "C" fn fatal_handler(sig: libc::c_int, _: *mut libc::siginfo_t, _: *mut libc::c_void) {
    let Some(slot) = usize::try_from(sig).ok().and_then(|s| FATALS.get(s)) else {
        return;
    };
    // Restore original signal handler before going any further.
    if let Some(old) = slot.old.get() {
        let _ = set_action(sig, Some(old), None);
    }
    if let Some(cleanup) = slot.cleanup.get() {
        cleanup();
    }
    tgkill(thread_id(), sig);
}

/// SDL's `kbd_register_emerg_cleanup` for one signal (at most 64):
/// `cleanup`, which must be async-signal-safe, runs when `sig` arrives,
/// before the action it found (kept, flags included: SDL's `new_action =
/// *old_action_p`). With `only_if_default` (SDL's rule for `SIGHUP` and
/// `SIGPIPE`), a signal that already has a handler (or is ignored) is
/// left to it. Installed once per signal: true when installed by this
/// call.
///
/// # Errors
///
/// `sig` is not a signal number up to 64, or `sigaction` fails.
pub fn on_fatal(sig: libc::c_int, cleanup: fn(), only_if_default: bool) -> io::Result<bool> {
    let slot = usize::try_from(sig)
        .ok()
        .and_then(|s| FATALS.get(s))
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    if slot.old.get().is_some() {
        return Ok(false);
    }
    let mut old = empty_action();
    set_action(sig, None, Some(&mut old))?;
    if only_if_default && old.sa_sigaction != libc::SIG_DFL {
        return Ok(false);
    }
    // (the cleanup first: the handler reads both lock-free)
    let _ = slot.cleanup.set(cleanup);
    if slot.old.set(old).is_err() {
        return Ok(false);
    }
    let mut new = old;
    new.sa_flags |= libc::SA_SIGINFO;
    new.sa_sigaction = fatal_handler
        as extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut libc::c_void)
        as libc::sighandler_t;
    set_action(sig, Some(&new), None)?;
    Ok(true)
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
    set_action(sig, Some(&sa), None)
}

/// An all-zero `sigaction`: no handler (`SIG_DFL`), no flag, an empty
/// mask (the empty set is all zeros on Linux, glibc and musl alike).
fn empty_action() -> libc::sigaction {
    // SAFETY: all-zero bytes are a valid `sigaction` (plain integers, a
    // handler address of 0 and a zeroed mask).
    unsafe { std::mem::zeroed() }
}

/// `sigaction(sig, new, old)` (`new`: `None` only reads the action).
/// `new` holds no handler but [`handler`], [`fatal_handler`] (with
/// `SA_SIGINFO`), `SIG_IGN`, `SIG_DFL` or one `sigaction` itself returned.
fn set_action(
    sig: libc::c_int,
    new: Option<&libc::sigaction>,
    old: Option<&mut libc::sigaction>,
) -> io::Result<()> {
    let new = new.map_or(std::ptr::null(), std::ptr::from_ref);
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
        Self(set_interrupts(libc::SIG_IGN))
    }
}

impl Default for IgnoredInterrupts {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for IgnoredInterrupts {
    fn drop(&mut self) {
        restore_interrupts(&self.0);
    }
}

/// `SIGINT` and `SIGQUIT` back to their default actions while alive, their
/// previous actions restored on drop: a program started meanwhile gets
/// them so, whatever this process inherited (a background job of a
/// non-interactive shell, as `misterstation.sh` starts MiSTerStation,
/// starts with both ignored, and an ignored signal stays ignored across
/// `exec`: a script's shell could not even trap Ctrl-C).
pub struct DefaultInterrupts([libc::sigaction; 2]);

impl DefaultInterrupts {
    #[must_use]
    pub fn new() -> Self {
        Self(set_interrupts(libc::SIG_DFL))
    }
}

impl Default for DefaultInterrupts {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DefaultInterrupts {
    fn drop(&mut self) {
        restore_interrupts(&self.0);
    }
}

/// Sets `SIGINT` and `SIGQUIT` to `disposition` (`SIG_IGN` or `SIG_DFL`);
/// their previous actions.
fn set_interrupts(disposition: libc::sighandler_t) -> [libc::sigaction; 2] {
    let mut action = empty_action();
    action.sa_sigaction = disposition;
    let mut old = [empty_action(), empty_action()];
    for (sig, old) in [libc::SIGINT, libc::SIGQUIT].into_iter().zip(&mut old) {
        // a disposition runs no code
        let _ = set_action(sig, Some(&action), Some(old));
    }
    old
}

/// Restores the actions [`set_interrupts`] returned.
fn restore_interrupts(old: &[libc::sigaction; 2]) {
    for (sig, old) in [libc::SIGINT, libc::SIGQUIT].into_iter().zip(old) {
        // restores an action `sigaction` itself returned in `new`
        let _ = set_action(sig, Some(old), None);
    }
}

/// Whether `sig` is ignored (`nohup` starts a program so for `SIGHUP`).
#[must_use]
pub fn is_ignored(sig: libc::c_int) -> bool {
    let mut action = empty_action();
    set_action(sig, None, Some(&mut action)).is_ok() && action.sa_sigaction == libc::SIG_IGN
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
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || FLAG
                .load(Ordering::SeqCst)),
            "signal not delivered"
        );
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

    /// SDL's emergency cleanup: the cleanup runs, then the action it found
    /// gets the signal (here a caught one, so the test process lives on).
    #[test]
    fn a_fatal_signal_runs_the_cleanup_then_the_previous_action() {
        static FLAG: AtomicBool = AtomicBool::new(false);
        static CLEANED: AtomicI32 = AtomicI32::new(0);
        fn cleanup() {
            // before the previous action ran
            let order = if FLAG.load(Ordering::SeqCst) { 2 } else { 1 };
            CLEANED.store(order, Ordering::SeqCst);
        }
        // SIGURG: nothing else in the tests uses it
        let sig = libc::SIGURG;
        let catch_it = Catch {
            flag: &FLAG,
            wake: None,
            thread: None,
        };
        catch(sig, catch_it).unwrap();
        // a handler already there: left to it when only the default may go
        assert!(!on_fatal(sig, cleanup, true).unwrap());
        assert!(on_fatal(sig, cleanup, false).unwrap());
        // once
        assert!(!on_fatal(sig, cleanup, false).unwrap());
        let mut now = empty_action();
        set_action(sig, None, Some(&mut now)).unwrap();
        assert_ne!(now.sa_flags & libc::SA_SIGINFO, 0);
        // raised on this thread: the cleanup, then the caught handler
        tgkill(thread_id(), sig);
        let start = std::time::Instant::now();
        while !FLAG.load(Ordering::SeqCst) {
            assert!(start.elapsed().as_secs() < 10, "signal not delivered");
            std::thread::yield_now();
        }
        assert_eq!(CLEANED.load(Ordering::SeqCst), 1);
        // the previous action is back
        set_action(sig, None, Some(&mut now)).unwrap();
        assert_eq!(now.sa_flags & libc::SA_SIGINFO, 0);
        assert!(on_fatal(1000, cleanup, false).is_err());
    }
}
