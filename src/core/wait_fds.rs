//! Descriptors the main loop's wait for events also watches (not an ES
//! file).
//!
//! The event sources of Batocera's overlays (the ALSA mixer's control
//! events and `Volume.dat`'s inotify watch for the volume box, netlink
//! sockets for the network and battery indicator) and of the MiSTer game
//! drives (`/proc/self/mounts`, polled for `POLLPRI` with
//! [`watch_priority`], and the block devices' uevents) register their
//! descriptor with [`watch`]. The descriptor then ends the main loop's
//! wait when something relevant arrives, with no timer and, with the
//! native backends, no thread:
//!
//! * a backend that waits with `poll(2)` (evdev: the framebuffer, and the
//!   desktop window on Linux) adds the watched descriptors to its set with
//!   [`add_to_poll_set`] and hands the results to [`take_poll_results`],
//!   which tells it to end its wait (`Event::Other`) when a filter
//!   accepted something;
//! * a backend that cannot wait on a descriptor (SDL, whose
//!   `SDL_WaitEventTimeout` has no way to add one) has registered a
//!   refresh hook (`power_saver::set_refresh_hook`). The descriptors are
//!   then waited on by a helper thread blocked in `poll(2)`, started with
//!   the first watch and ending with the last, which wakes the loop with
//!   `power_saver::push_refresh_event`. It is the only way there: nothing
//!   else can end SDL's wait when a descriptor becomes readable.
//!
//! When a descriptor becomes readable, its filter runs where the poll ran
//! (the UI thread, or the helper thread): it drains the descriptor and
//! tells whether the owner must look ([`Seen`]). A descriptor its filter
//! accepted is left out of the polls until the UI thread has run its
//! owner's callback ([`dispatch`], called by the window at the start of
//! each frame), so a readable
//! descriptor never makes a wait loop spin, and the owner runs at a safe
//! point of the frame.
//!
//! Registrations belong to the UI thread (thread-local, like the window):
//! [`watch`], and dropping its [`Watch`], happen there.
//!
//! Cost: with nothing watched, one empty-list test per poll of the
//! backend; per watched descriptor, one `pollfd` per wait and the filter's
//! reads when it is readable. The helper thread (SDL only) exists only
//! while something is watched.

use std::cell::RefCell;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::power_saver;
use super::sys::{self, EventFd};

/// What a filter saw on its readable descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// Nothing the owner cares about (the descriptor was drained).
    Nothing,
    /// Something the owner must look at: its callback runs at the next
    /// frame.
    Changed,
    /// The descriptor failed for good: it is not polled again, and the
    /// owner's callback is told so (it drops its watch).
    Failed,
}

/// Drains a readable descriptor and tells what it saw. Runs on the thread
/// that polled (the UI thread or the helper thread): it must only read the
/// descriptor.
pub type Filter = fn(BorrowedFd<'_>) -> Seen;

/// The owner's callback, run on the UI thread by [`dispatch`] after its
/// filter returned [`Seen::Changed`] (`false`) or [`Seen::Failed`]
/// (`true`).
pub type OnReady = fn(failed: bool);

/// A watched descriptor.
struct Slot {
    fd: OwnedFd,
    /// What it is polled for: `POLLIN`, or `POLLPRI` ([`watch_priority`]).
    events: libc::c_short,
    filter: Filter,
    on_ready: OnReady,
    /// Accepted by its filter, its callback not run yet: not polled.
    ready: AtomicBool,
    /// Failed for good: never polled again.
    failed: AtomicBool,
}

impl Slot {
    /// Whether a poll includes the descriptor.
    fn pollable(&self) -> bool {
        !self.ready.load(Ordering::Acquire) && !self.failed.load(Ordering::Acquire)
    }

    /// Its entry of a `poll(2)` set.
    fn poll_entry(&self) -> libc::pollfd {
        libc::pollfd {
            events: self.events,
            ..sys::poll_entry(&self.fd)
        }
    }

    /// Handles what `poll(2)` reported; true when the owner's callback is
    /// due.
    fn handle(&self, revents: libc::c_short) -> bool {
        if revents == 0 {
            return false;
        }
        let seen = if revents & (libc::POLLHUP | libc::POLLNVAL) != 0 {
            Seen::Failed
        } else {
            (self.filter)(self.fd.as_fd())
        };
        match seen {
            Seen::Nothing => false,
            Seen::Changed => {
                self.ready.store(true, Ordering::Release);
                true
            }
            Seen::Failed => {
                self.failed.store(true, Ordering::Release);
                self.ready.store(true, Ordering::Release);
                true
            }
        }
    }
}

/// A registration made with [`watch`]: the descriptor is watched until it
/// is dropped (on the UI thread), which closes it.
#[must_use = "the descriptor is no longer watched once this is dropped"]
pub struct Watch {
    slot: Arc<Slot>,
}

impl Watch {
    /// The watched descriptor.
    #[cfg(test)]
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.slot.fd.as_fd()
    }
}

impl std::fmt::Debug for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watch")
            .field("fd", &self.slot.fd.as_raw_fd())
            .finish()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // (thread-local destructors may already have run at thread exit)
        let _ = SLOTS.try_with(|s| {
            let mut slots = s.borrow_mut();
            slots.retain(|x| !Arc::ptr_eq(x, &self.slot));
            sync_helper(&slots);
        });
    }
}

thread_local! {
    /// The UI thread's watched descriptors, in registration order.
    static SLOTS: RefCell<Vec<Arc<Slot>>> = const { RefCell::new(Vec::new()) };
    /// The helper thread waiting on them, when the backend cannot.
    static HELPER: RefCell<Option<Arc<Helper>>> = const { RefCell::new(None) };
}

/// Watches `fd` (see the module docs) until the returned [`Watch`] is
/// dropped. `filter` runs when it is readable; `on_ready` on the UI thread
/// at the next frame after the filter accepted something.
pub fn watch(fd: OwnedFd, filter: Filter, on_ready: OnReady) -> Watch {
    watch_events(fd, libc::POLLIN, filter, on_ready)
}

/// [`watch`] for `POLLPRI` instead of `POLLIN`: the descriptors that are
/// always readable and flag a change with `POLLPRI` (`/proc/self/mounts`:
/// a mount added or removed).
pub fn watch_priority(fd: OwnedFd, filter: Filter, on_ready: OnReady) -> Watch {
    watch_events(fd, libc::POLLPRI, filter, on_ready)
}

fn watch_events(fd: OwnedFd, events: libc::c_short, filter: Filter, on_ready: OnReady) -> Watch {
    let slot = Arc::new(Slot {
        events,
        fd,
        filter,
        on_ready,
        ready: AtomicBool::new(false),
        failed: AtomicBool::new(false),
    });
    SLOTS.with_borrow_mut(|slots| {
        slots.push(slot.clone());
        sync_helper(slots);
    });
    Watch { slot }
}

/// Runs the callbacks of the descriptors their filters accepted, in
/// registration order (UI thread, at the start of a frame). One
/// thread-local test when nothing is ready.
pub fn dispatch() {
    loop {
        // the borrow ends before the callback, which may drop its watch
        let next = SLOTS.with_borrow(|slots| {
            slots.iter().find_map(|s| {
                s.ready.swap(false, Ordering::AcqRel).then(|| {
                    let failed = s.failed.load(Ordering::Acquire);
                    (s.on_ready, failed)
                })
            })
        });
        let Some((on_ready, failed)) = next else {
            return;
        };
        if !failed {
            // the helper polls the descriptor again
            HELPER.with_borrow(|h| {
                if let Some(h) = h {
                    h.wake();
                }
            });
        }
        on_ready(failed);
    }
}

/// For a backend waiting with `poll(2)`: appends the watched descriptors
/// to `pollfds` (none while the helper thread waits on them, or while
/// their callbacks are due) and returns how many it appended.
pub fn add_to_poll_set(pollfds: &mut Vec<libc::pollfd>) -> usize {
    SLOTS.with_borrow(|slots| {
        if slots.is_empty() || HELPER.with_borrow(Option::is_some) {
            return 0;
        }
        let before = pollfds.len();
        pollfds.extend(
            slots
                .iter()
                .filter(|s| s.pollable())
                .map(|s| s.poll_entry()),
        );
        pollfds.len() - before
    })
}

/// For a backend waiting with `poll(2)`: `results` are the entries
/// [`add_to_poll_set`] appended, after the poll. Runs the filters of the
/// readable descriptors; true when one accepted something (the backend
/// ends its wait, the frame runs the owner's callback).
pub fn take_poll_results(results: &[libc::pollfd]) -> bool {
    if results.is_empty() {
        return false;
    }
    SLOTS.with_borrow(|slots| {
        let mut due = false;
        for p in results.iter().filter(|p| p.revents != 0) {
            if let Some(slot) = slots
                .iter()
                .find(|s| s.fd.as_raw_fd() == p.fd && s.pollable())
            {
                due |= slot.handle(p.revents);
            }
        }
        due
    })
}

/// Gives the helper thread the current descriptors: started with the
/// first one when the backend cannot poll them, ended with the last.
fn sync_helper(slots: &[Arc<Slot>]) {
    let _ = HELPER.try_with(|h| {
        let mut h = h.borrow_mut();
        if slots.is_empty() {
            if let Some(helper) = h.take() {
                // the thread sees no descriptor and ends
                helper.set(Vec::new());
            }
            return;
        }
        if h.is_none() {
            if !power_saver::has_refresh_hook() {
                // the backend polls them
                return;
            }
            // started with the descriptors: a thread started empty and
            // given them afterwards could see the empty list first and end
            *h = Helper::start(slots.to_vec());
        } else if let Some(helper) = &*h {
            helper.set(slots.to_vec());
        }
    });
}

/// The helper thread's shared state.
struct Helper {
    /// The descriptors to wait on; empty ends the thread.
    slots: Mutex<Vec<Arc<Slot>>>,
    /// An `eventfd` ending the thread's poll when the list or a ready flag
    /// changed.
    control: EventFd,
}

impl Helper {
    /// Starts the thread waiting on `slots` (`None`, logged, when it
    /// cannot be).
    fn start(slots: Vec<Arc<Slot>>) -> Option<Arc<Self>> {
        let control = match EventFd::new() {
            Ok(fd) => fd,
            Err(e) => {
                log::error!("wait_fds: eventfd failed: {e}");
                return None;
            }
        };
        let helper = Arc::new(Self {
            slots: Mutex::new(slots),
            control,
        });
        let shared = helper.clone();
        match std::thread::Builder::new()
            .name("wait-fds".to_owned())
            .spawn(move || shared.run())
        {
            Ok(_) => Some(helper),
            Err(e) => {
                log::error!("wait_fds: cannot start the helper thread: {e}");
                None
            }
        }
    }

    fn set(&self, slots: Vec<Arc<Slot>>) {
        *self.slots.lock().unwrap_or_else(PoisonError::into_inner) = slots;
        self.wake();
    }

    /// Ends the thread's current poll.
    fn wake(&self) {
        self.control.signal();
    }

    /// The thread: waits on the control descriptor and the pollable
    /// descriptors, runs the filters, wakes the main loop.
    fn run(&self) {
        let mut slots: Vec<Arc<Slot>> = Vec::new();
        let mut pollfds: Vec<libc::pollfd> = Vec::new();
        loop {
            slots.clear();
            {
                let shared = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
                if shared.is_empty() {
                    return;
                }
                slots.extend(shared.iter().filter(|s| s.pollable()).cloned());
            }
            pollfds.clear();
            pollfds.push(sys::poll_entry(&self.control));
            pollfds.extend(slots.iter().map(|s| s.poll_entry()));
            if let Err(e) = sys::poll(&mut pollfds, -1) {
                if e.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                log::error!("wait_fds: poll failed: {e}");
                return;
            }
            if pollfds[0].revents != 0 {
                let _ = self.control.take();
            }
            let mut due = false;
            for (slot, p) in slots.iter().zip(&pollfds[1..]) {
                due |= slot.handle(p.revents);
            }
            if due {
                power_saver::push_refresh_event();
            }
        }
    }
}

/// Whether the helper thread waits on the descriptors (tests).
#[cfg(test)]
fn helper() -> Option<std::sync::Weak<Helper>> {
    HELPER.with_borrow(|h| h.as_ref().map(Arc::downgrade))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{settings, test_lock};
    use crate::test_support::{WAIT, wait_until};
    use std::sync::atomic::AtomicUsize;

    /// The test's handle on a fake event source: a second descriptor of
    /// the `eventfd`, and its number in the watch.
    struct Fake {
        writer: OwnedFd,
        raw: std::os::fd::RawFd,
    }

    /// A fake event source: an `eventfd` whose value tells the filter what
    /// it saw (1: changed, 2: nothing, 3: failed).
    fn fake() -> (OwnedFd, Fake) {
        let fd = OwnedFd::from(EventFd::new().unwrap());
        let fake = Fake {
            writer: fd.try_clone().unwrap(),
            raw: fd.as_raw_fd(),
        };
        (fd, fake)
    }

    fn post(fd: &Fake, value: u64) {
        assert_eq!(rustix::io::write(&fd.writer, &value.to_ne_bytes()), Ok(8));
    }

    fn filter(fd: BorrowedFd<'_>) -> Seen {
        match sys::eventfd::take(fd) {
            Some(1) => Seen::Changed,
            Some(3) => Seen::Failed,
            _ => Seen::Nothing,
        }
    }

    thread_local! {
        static CALLS: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    }

    fn on_ready(failed: bool) {
        CALLS.with_borrow_mut(|c| c.push(failed));
    }

    fn calls() -> Vec<bool> {
        CALLS.with_borrow_mut(std::mem::take)
    }

    /// One wait of a polling backend, `timeout_ms` at most.
    fn backend_wait(timeout_ms: i32) -> (usize, bool) {
        let mut pollfds = Vec::new();
        let added = add_to_poll_set(&mut pollfds);
        let _ = sys::poll(&mut pollfds, timeout_ms);
        (added, take_poll_results(&pollfds))
    }

    #[test]
    fn a_polling_backend_waits_on_the_watched_descriptors() {
        let _lock = test_lock::lock();
        power_saver::set_refresh_hook(None);
        let mut pollfds = Vec::new();
        assert_eq!(add_to_poll_set(&mut pollfds), 0, "nothing watched");
        dispatch();

        let (owned, fd) = fake();
        let watch = watch(owned, filter, on_ready);
        assert_eq!(watch.fd().as_raw_fd(), fd.raw);
        assert_eq!(backend_wait(0), (1, false));

        // something the owner does not care about: the wait goes on
        post(&fd, 2);
        assert_eq!(backend_wait(0), (1, false));
        dispatch();
        assert!(calls().is_empty());

        // accepted: the wait ends, the descriptor is left out until the
        // frame ran the callback
        post(&fd, 1);
        assert_eq!(backend_wait(1000), (1, true));
        post(&fd, 2);
        assert_eq!(backend_wait(0), (0, false));
        dispatch();
        assert_eq!(calls(), [false]);
        dispatch();
        assert!(calls().is_empty());
        // polled again (the pending 2 is drained, nothing for the owner)
        assert_eq!(backend_wait(0), (1, false));

        // failed: told once, never polled again
        post(&fd, 3);
        assert_eq!(backend_wait(1000), (1, true));
        dispatch();
        assert_eq!(calls(), [true]);
        post(&fd, 1);
        assert_eq!(backend_wait(0), (0, false));
        dispatch();
        assert!(calls().is_empty());

        // dropped: not watched any more
        drop(watch);
        let (owned, fd) = fake();
        let second = super::watch(owned, filter, on_ready);
        post(&fd, 1);
        let mut pollfds = Vec::new();
        assert_eq!(add_to_poll_set(&mut pollfds), 1);
        assert_eq!(pollfds[0].fd, fd.raw);
        drop(second);
        assert_eq!(add_to_poll_set(&mut Vec::new()), 0);
    }

    #[test]
    fn a_helper_thread_starts_with_its_descriptors() {
        // the thread owns the list from the start: it cannot see an empty
        // one and end before it is given the descriptors
        let (owned, fake) = fake();
        let slot = Arc::new(Slot {
            fd: owned,
            events: libc::POLLIN,
            filter,
            on_ready,
            ready: AtomicBool::new(false),
            failed: AtomicBool::new(false),
        });
        let helper = Helper::start(vec![slot]).expect("helper started");
        // the thread polls the descriptor: its filter drains what is
        // posted (nothing for the owner, no refresh pushed). Waited for
        // instead of a sleep, which a loaded machine could outlast before
        // the thread ran at all.
        post(&fake, 2);
        assert!(
            wait_until(WAIT, || !sys::poll_in(&fake.writer, 0).unwrap()),
            "the helper did not poll its descriptor"
        );
        // the thread still holds its reference
        assert_eq!(Arc::strong_count(&helper), 2);
        helper.set(Vec::new());
        let weak = Arc::downgrade(&helper);
        drop(helper);
        assert!(
            wait_until(WAIT, || weak.upgrade().is_none()),
            "helper still running"
        );
    }

    static WAKES: AtomicUsize = AtomicUsize::new(0);

    /// Dispatches until the helper's filter has seen the descriptor and its
    /// callback ran.
    fn dispatch_when_due() -> Vec<bool> {
        let mut c = Vec::new();
        assert!(
            wait_until(WAIT, || {
                dispatch();
                c = calls();
                !c.is_empty()
            }),
            "no wake-up"
        );
        c
    }

    /// Takes the pending refresh events and returns the hook's count
    /// before, for [`take_refresh`]. Counted first: an event pushed after
    /// the count (pending when the helper pushes, its push then coalesced)
    /// calls the hook after the count too.
    fn no_refresh_pending() -> usize {
        let wakes = WAKES.load(Ordering::SeqCst);
        while power_saver::take_refresh_event() {}
        wakes
    }

    /// Waits for the refresh the helper pushes after its filter ran (or one
    /// another test pushed meanwhile: either ends the main loop's wait),
    /// then for the hook a push calls. `push_refresh_event` marks the event
    /// pending before it calls the hook: the event can be taken while the
    /// pushing thread has not called the hook yet.
    fn take_refresh(wakes_before: usize) {
        assert!(
            wait_until(WAIT, power_saver::take_refresh_event),
            "no refresh"
        );
        assert!(
            wait_until(WAIT, || WAKES.load(Ordering::SeqCst) > wakes_before),
            "the backend's hook was not called"
        );
    }

    #[test]
    fn a_helper_thread_waits_when_the_backend_cannot() {
        let _lock = test_lock::lock();
        settings::set_string("PowerSaverMode", "default");
        power_saver::init();
        WAKES.store(0, Ordering::SeqCst);
        power_saver::set_refresh_hook(Some(|| {
            WAKES.fetch_add(1, Ordering::SeqCst);
        }));

        let (owned, fd) = fake();
        let watch = watch(owned, filter, on_ready);
        let weak = helper().expect("helper started");
        // the backend leaves them to the helper
        assert_eq!(add_to_poll_set(&mut Vec::new()), 0);

        let wakes = no_refresh_pending();
        post(&fd, 1);
        assert_eq!(dispatch_when_due(), [false]);
        // the main loop's wait was ended
        take_refresh(wakes);

        // polled again after the callback
        let wakes = no_refresh_pending();
        post(&fd, 1);
        assert_eq!(dispatch_when_due(), [false]);
        take_refresh(wakes);

        // the last watch dropped: the thread ends
        drop(watch);
        assert!(helper().is_none());
        assert!(
            wait_until(WAIT, || weak.upgrade().is_none()),
            "helper still running"
        );
        power_saver::set_refresh_hook(None);
        while power_saver::take_refresh_event() {}
    }
}
