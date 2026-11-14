//! The lock serializing the unit tests that touch process-wide state.
//!
//! Most ES singletons are thread-local in the port, so the parallel tests
//! (one thread each) are isolated. A few are process-wide because worker
//! threads read them too, or because ES keeps them in statics: the
//! settings, the home and exe paths, the `PowerSaver` statics, the quit
//! request, the log level and file, the audio device, the installation kind, the volume control,
//! the MAME names, the queue of events pushed from other threads and the
//! game drives merged for the session.
//!
//! In test builds every mutation of that state calls [`assert_held`] and
//! the reads of the settings, paths, `PowerSaver` and quit mode call
//! [`assert_read`]: both panic unless the current thread holds the lock,
//! so a test touching that state without it fails deterministically
//! instead of racing with the other tests. Worker threads spawned by a
//! test read freely (the test holds the lock for them) and only write
//! while some thread holds it.
//!
//! The lock is re-entrant (helpers and fixtures can take it freely) and
//! held until the thread ends (see [`lock`]); the state saved when it was
//! taken is then restored, so no test leaks values into the next ones.
//!
//! Outside tests both checks are empty inline functions.

#[cfg(test)]
pub(crate) use imp::{TestLock, held, lock};

/// Panics, in test builds, unless the current thread holds the test lock
/// (see the module documentation); `what` names the mutated state. Worker
/// threads (not a test's own thread) only need the lock to be held by some
/// thread: they run for the test that spawned them.
#[cfg(not(test))]
#[inline(always)]
pub(crate) fn assert_held(_what: &str) {}

/// Like [`assert_held`] for a read: worker threads are not checked.
#[cfg(not(test))]
#[inline(always)]
pub(crate) fn assert_read(_what: &str) {}

/// Whether the current thread is a test's own thread that does not hold
/// the test lock: always false outside tests. State that belongs to the
/// test holding the lock and that other tests' frames would consume (the
/// refresh event, see `power_saver::take_refresh_event`) is left alone
/// there.
#[cfg(not(test))]
#[inline(always)]
pub(crate) const fn unowned_test_thread() -> bool {
    false
}

#[cfg(test)]
pub(crate) use imp::{assert_held, assert_read, unowned_test_thread};

#[cfg(test)]
mod imp {
    use std::cell::RefCell;
    use std::marker::PhantomData;
    use std::sync::{Condvar, Mutex, PoisonError};
    use std::thread::{self, ThreadId};

    use crate::app::mister::game_drives;
    use crate::core::utils::file_system_util;
    use crate::core::{audio, input_manager, installation, log, platform, power_saver, settings};

    static OWNER: Mutex<Option<ThreadId>> = Mutex::new(None);
    static RELEASED: Condvar = Condvar::new();

    thread_local! {
        /// Set while this thread owns the lock; dropped (restoring the state
        /// and releasing the lock) when the thread ends.
        static OWNED: RefCell<Option<Owned>> = const { RefCell::new(None) };
    }

    /// The guarded process-wide state, restored when the lock is released.
    struct Snapshot {
        settings: settings::TestState,
        paths: file_system_util::TestState,
        power_saver: power_saver::TestState,
        platform: platform::TestState,
        log: log::TestState,
        audio: audio::TestState,
        installation: installation::TestState,
        game_drives: Vec<String>,
    }

    impl Snapshot {
        fn take() -> Self {
            Self {
                settings: settings::test_state(),
                paths: file_system_util::test_state(),
                power_saver: power_saver::test_state(),
                platform: platform::test_state(),
                log: log::test_state(),
                audio: audio::test_state(),
                installation: installation::test_state(),
                game_drives: game_drives::test_state(),
            }
        }

        fn restore(self) {
            settings::restore_test_state(self.settings);
            file_system_util::restore_test_state(self.paths);
            power_saver::restore_test_state(self.power_saver);
            platform::restore_test_state(self.platform);
            log::restore_test_state(self.log);
            audio::restore_test_state(self.audio);
            installation::restore_test_state(self.installation);
            game_drives::restore_test_state(self.game_drives);
            crate::core::system_conf::reset_conf();
            input_manager::clear_thread_events();
        }
    }

    /// The ownership of the lock by a thread, until the thread ends.
    struct Owned {
        saved: Option<Snapshot>,
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            // the libVLC players this test dropped are stopped on the
            // cleanup worker, which then resumes the power saver: let it
            // finish while this test still owns the state (after the
            // release, the change would panic with no owner, or land in
            // the next test's state)
            #[cfg(feature = "vlc")]
            if !crate::core::components::video_vlc_component::VideoVlcComponent::wait_for_cleanup(
                std::time::Duration::from_secs(10),
            ) {
                eprintln!("test_lock: the libVLC cleanup worker is still busy");
            }
            if let Some(saved) = self.saved.take() {
                saved.restore();
            }
            *OWNER.lock().unwrap_or_else(PoisonError::into_inner) = None;
            RELEASED.notify_one();
        }
    }

    /// The token [`lock`] returns; not `Send` (the lock belongs to a
    /// thread). Dropping it does not release the lock (see [`lock`]).
    #[must_use = "bind the lock to a variable for the duration of the test"]
    pub(crate) struct TestLock {
        _not_send: PhantomData<*const ()>,
    }

    /// Takes the test lock, waiting for the thread holding it if another
    /// one does, and saves the guarded state. Re-entrant.
    ///
    /// The lock stays held until the thread ends: the thread-local
    /// singletons (window, view controller...) are dropped at thread exit,
    /// after the test function returned, and their destructors still touch
    /// the guarded state (title file of the current home...). The state
    /// saved by the first call is restored then, after them (thread-local
    /// destructors run in reverse order of first use, and the lock is
    /// usually the first thing a test takes).
    pub(crate) fn lock() -> TestLock {
        if !held() {
            let me = thread::current().id();
            let mut owner = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
            while owner.is_some() {
                owner = RELEASED.wait(owner).unwrap_or_else(PoisonError::into_inner);
            }
            *owner = Some(me);
            drop(owner);
            let saved = Some(Snapshot::take());
            OWNED.with_borrow_mut(|o| *o = Some(Owned { saved }));
        }
        TestLock {
            _not_send: PhantomData,
        }
    }

    /// Whether the current thread holds the test lock.
    pub(crate) fn held() -> bool {
        OWNED
            .try_with(|o| o.try_borrow().is_ok_and(|o| o.is_some()))
            .unwrap_or(false)
    }

    /// A thread run by the test harness (named after its test, or `main`
    /// with a single test thread), as opposed to a worker a test spawned.
    fn is_test_thread() -> bool {
        thread::current()
            .name()
            .is_some_and(|n| n == "main" || n.contains("::"))
    }

    /// See the outer [`unowned_test_thread`](super::unowned_test_thread).
    pub(crate) fn unowned_test_thread() -> bool {
        !held() && is_test_thread()
    }

    /// See the outer [`assert_held`](super::assert_held).
    pub(crate) fn assert_held(what: &str) {
        if held() || thread::panicking() {
            return;
        }
        if !is_test_thread()
            && OWNER
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_some()
        {
            return;
        }
        fail(what, "changes");
    }

    /// See the outer [`assert_read`](super::assert_read).
    pub(crate) fn assert_read(what: &str) {
        if held() || thread::panicking() || !is_test_thread() {
            return;
        }
        fail(what, "reads");
    }

    fn fail(what: &str, verb: &str) -> ! {
        panic!(
            "{what} {verb} process-wide state shared by the parallel tests: \
             take `crate::core::test_lock::lock()` (or `test_home_lock()` / \
             `settings_lock()`) at the start of the test, see \
             docs/development.md"
        );
    }

    mod tests {
        use super::*;

        #[test]
        fn reentrant_until_the_thread_ends_then_restored() {
            // a "test" thread leaking a value
            thread::Builder::new()
                .name("test_lock::leaky".into())
                .spawn(|| {
                    let outer = lock();
                    settings::set_string("ThemeSet", "outer");
                    {
                        let _inner = lock();
                        settings::set_string("ThemeSet", "leaked");
                    }
                    drop(outer);
                    // still held until the thread ends
                    assert!(held());
                    assert_eq!(settings::get_string("ThemeSet"), "leaked");
                })
                .unwrap()
                .join()
                .unwrap();
            assert!(!held());
            let _lock = lock();
            assert_ne!(settings::get_string("ThemeSet"), "leaked");
        }

        #[test]
        fn unguarded_writes_panic() {
            let r = std::panic::catch_unwind(|| settings::set_bool("Debug", true));
            let msg = r.unwrap_err();
            let msg = msg.downcast_ref::<String>().unwrap();
            assert!(msg.starts_with("settings::set_bool changes process-wide state"));
        }

        #[test]
        fn unguarded_reads_panic_but_not_in_workers() {
            let r = std::panic::catch_unwind(|| settings::get_bool("Debug"));
            let msg = r.unwrap_err();
            let msg = msg.downcast_ref::<String>().unwrap();
            assert!(msg.starts_with("settings::get_bool reads process-wide state"));
            std::thread::spawn(|| settings::get_bool("Debug"))
                .join()
                .unwrap();
        }

        #[test]
        fn workers_of_a_locked_test_may_write() {
            let _lock = lock();
            std::thread::spawn(|| settings::set_bool("Debug", false))
                .join()
                .unwrap();
        }
    }
}
