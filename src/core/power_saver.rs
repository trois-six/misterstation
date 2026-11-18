//! Port of `es-core/src/PowerSaver.{h,cpp}`: decides how long the main loop
//! may sleep waiting for events (`SDL_WaitEventTimeout`).
//!
//! `PowerSaver` only has static members in ES; they are process-wide atomics
//! here, reached through free functions (`PowerSaver::getTimeout()` is
//! `power_saver::get_timeout()`).
//!
//! # Additions (Batocera)
//!
//! * [`hold`] / [`release`]: Batocera's counted `pause` / `resume`
//!   (`mPauseCounter`), for the new users only (toasts, progress cards);
//!   ES's own [`pause`] / [`resume`] keep ES's uncounted behavior. The
//!   loop may wait only when [`get_state`] is true, which it no longer is
//!   while something holds the power saver.
//! * [`wake_in`]: a deadline shortening the next wait, so a static toast
//!   needs no frame until its fade-out starts (no timer thread: the main
//!   loop's own `SDL_WaitEventTimeout` ends earlier).
//! * [`push_refresh_event`] (`PowerSaver::pushRefreshEvent`): ends the
//!   main loop's wait from any thread. The wake goes through an `eventfd`
//!   the fbdev/evdev backend polls with its devices ([`refresh_fd`]), and
//!   through a hook a backend that cannot poll a descriptor (SDL:
//!   `SDL_PushEvent`) registers with [`set_refresh_hook`]. Nothing is
//!   created until the UI thread calls [`enable_refresh_events`] (the first
//!   cross-thread user), and pushes are coalesced until the UI thread takes
//!   them with [`take_refresh_event`] (`resetRefreshEvent`).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use super::settings;
use super::test_lock;

/// `PowerSaver::mode`; the value is a timeout in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Mode {
    Disabled = -1,
    Instant = 200,
    Enhanced = 3000,
    Default = 10000,
}

impl Mode {
    /// The mode as ES's `int` enum value.
    pub fn value(self) -> i32 {
        self as i32
    }

    fn from_i32(v: i32) -> Self {
        match v {
            200 => Self::Instant,
            3000 => Self::Enhanced,
            10000 => Self::Default,
            _ => Self::Disabled,
        }
    }
}

static STATE: AtomicBool = AtomicBool::new(false);
static RUNNING_SCREEN_SAVER: AtomicBool = AtomicBool::new(false);

static WAKEUP_TIMEOUT: AtomicI32 = AtomicI32::new(-1);
static SCREEN_SAVER_TIMEOUT: AtomicI32 = AtomicI32::new(-1);
static MODE: AtomicI32 = AtomicI32::new(Mode::Disabled as i32);

/// What `getTimeout` does first in ES: `if (SDL_GetAudioStatus() ==
/// SDL_AUDIO_PAUSED) AudioManager::getInstance()->deinit();`. The audio
/// manager registers it with [`set_audio_check`] (this module cannot depend
/// on the audio backend).
static AUDIO_CHECK: Mutex<Option<fn()>> = Mutex::new(None);

/// Registers the audio check run by [`get_timeout`] (see [`AUDIO_CHECK`]).
pub fn set_audio_check(check: Option<fn()>) {
    test_lock::assert_held("power_saver::set_audio_check");
    *AUDIO_CHECK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = check;
}

/// `init`: Call when you want PS to reload all state and settings.
pub fn init() {
    test_lock::assert_held("power_saver::init");
    set_state(true);
    update_mode();
}

/// `getTimeout`: Get timeout to wake up from for the next event.
pub fn get_timeout() -> i32 {
    test_lock::assert_read("power_saver::get_timeout");
    let check = *AUDIO_CHECK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(check) = check {
        check();
    }

    // Used only for SDL_WaitEventTimeout. Use `getMode()` for modes.
    // Batocera: the `instant` and `enhanced` modes keep ES's timeouts; in
    // its `default` mode (the default) the loop in standby wakes every
    // 40 ms, where ES's sleeps until the screensaver is due (time-driven
    // changes, a clock, a marquee, were frozen until then)
    let timeout = match get_mode() {
        Mode::Instant | Mode::Enhanced => {
            if RUNNING_SCREEN_SAVER.load(Ordering::Relaxed) {
                WAKEUP_TIMEOUT.load(Ordering::Relaxed)
            } else {
                SCREEN_SAVER_TIMEOUT.load(Ordering::Relaxed)
            }
        }
        Mode::Default | Mode::Disabled => BATOCERA_STANDBY_WAKE_MS,
    };
    apply_wake_deadline(timeout)
}

/// How often Batocera's loop wakes in standby in the `default` mode.
const BATOCERA_STANDBY_WAKE_MS: i32 = 40;

/// `loadWakeupTime`.
fn load_wakeup_time() {
    // TODO : Move this to Screensaver Class
    let behaviour = settings::get_string("ScreenSaverBehavior");
    let wakeup = if behaviour == "random video" {
        settings::get_int("ScreenSaverSwapVideoTimeout") - get_mode().value()
    } else if behaviour == "slideshow" {
        settings::get_int("ScreenSaverSwapMediaTimeout") - get_mode().value()
    } else {
        // Dim and Blank
        -1
    };
    WAKEUP_TIMEOUT.store(wakeup, Ordering::Relaxed);
}

/// `updateTimeouts`: Update currently set timeouts after User changes
/// Timeout settings.
pub fn update_timeouts() {
    test_lock::assert_held("power_saver::update_timeouts");
    // ES: (unsigned int) getInt(...) stored back into an int (no change)
    let time = settings::get_int("ScreenSaverTime");
    let timeout = if time > 0 {
        time - get_mode().value()
    } else {
        -1
    };
    SCREEN_SAVER_TIMEOUT.store(timeout, Ordering::Relaxed);
    load_wakeup_time();
}

/// `getMode`: Use this to check which mode you are in or get the mode
/// timeout.
pub fn get_mode() -> Mode {
    test_lock::assert_read("power_saver::get_mode");
    Mode::from_i32(MODE.load(Ordering::Relaxed))
}

/// What ES's and Batocera's menus do when a setting the `instant` mode
/// turns off is turned back on (navigation sounds, carousel transitions,
/// a list transition other than `instant`): in the `instant` mode, back
/// to the `default` mode (`PowerSaverMode`), reloaded (`init`).
pub fn leave_instant_mode() {
    if get_mode() == Mode::Instant {
        settings::set_string("PowerSaverMode", "default");
        init();
    }
}

/// `updateMode`: Called when user changes mode from Settings.
pub fn update_mode() {
    test_lock::assert_held("power_saver::update_mode");
    let mode = settings::get_string("PowerSaverMode");

    let mode = match mode.as_str() {
        "disabled" => Mode::Disabled,
        "instant" => Mode::Instant,
        "enhanced" => Mode::Enhanced,
        _ => Mode::Default,
    };
    MODE.store(mode as i32, Ordering::Relaxed);
    update_timeouts();
}

/// `getState`: Get current state of PS. Not to be confused with Mode.
///
/// Also false while something [`hold`]s the power saver.
pub fn get_state() -> bool {
    test_lock::assert_read("power_saver::get_state");
    STATE.load(Ordering::Relaxed) && HOLDS.load(Ordering::Relaxed) == 0
}

/// `setState`: State is used to temporarily pause and resume PS.
pub fn set_state(state: bool) {
    test_lock::assert_held("power_saver::set_state");
    let ps_enabled = settings::get_string("PowerSaverMode") != "disabled";
    STATE.store(ps_enabled && state, Ordering::Relaxed);
}

/// `pause`: Paired calls when you want to pause PS briefly till you finish
/// animating or processing over cycles.
pub fn pause() {
    PAUSED.store(true, Ordering::Relaxed);
    set_state(false);
}

/// `resume`.
pub fn resume() {
    PAUSED.store(false, Ordering::Relaxed);
    set_state(true);
}

/// Something animates ([`pause`] without its [`resume`]), whatever the
/// mode (the state is always false when the power saver is disabled).
static PAUSED: AtomicBool = AtomicBool::new(false);

/// [`clock`] milliseconds of the earliest [`wake_in`] deadline not yet
/// passed to the frame elision, `u64::MAX` for none.
static FRAME_AT: AtomicU64 = AtomicU64::new(u64::MAX);

/// Whether the main loop's next frame must be rendered by the power
/// saver's own change tracking (see `frame_elision`): something animates
/// ([`pause`], [`hold`]), or a [`wake_in`] deadline passed (taken).
#[cfg(test)]
pub fn frame_due() -> bool {
    if PAUSED.load(Ordering::Relaxed) || HOLDS.load(Ordering::Relaxed) > 0 {
        return true;
    }
    let at = FRAME_AT.load(Ordering::Relaxed);
    if at == u64::MAX || clock() < at {
        return false;
    }
    // (a later deadline asked for meanwhile stays)
    let _ = FRAME_AT.compare_exchange(at, u64::MAX, Ordering::Relaxed, Ordering::Relaxed);
    true
}

/// `runningScreenSaver`: This is used by ScreenSaver to let PS know when to
/// switch to SS timeouts.
pub fn running_screen_saver(state: bool) {
    test_lock::assert_held("power_saver::running_screen_saver");
    RUNNING_SCREEN_SAVER.store(state, Ordering::Relaxed);
    if WAKEUP_TIMEOUT.load(Ordering::Relaxed) < get_mode().value() {
        // Disable PS if wake up time is less than mode as PS will never trigger
        set_state(!state);
    }
}

/// `isScreenSaverActive`.
#[cfg(test)]
pub fn is_screen_saver_active() -> bool {
    test_lock::assert_read("power_saver::is_screen_saver_active");
    RUNNING_SCREEN_SAVER.load(Ordering::Relaxed)
}

// Batocera additions ----------------------------------------------------------

/// Batocera's `mPauseCounter`, for [`hold`] / [`release`].
static HOLDS: AtomicI32 = AtomicI32::new(0);

/// Batocera's `PowerSaver::pause` (counted): keeps the main loop rendering
/// frames (no wait for events) until the matching [`release`].
pub fn hold() {
    test_lock::assert_held("power_saver::hold");
    HOLDS.fetch_add(1, Ordering::Relaxed);
}

/// Batocera's `PowerSaver::resume` (counted, never below zero).
pub fn release() {
    test_lock::assert_held("power_saver::release");
    let mut n = HOLDS.load(Ordering::Relaxed);
    while n > 0 {
        match HOLDS.compare_exchange_weak(n, n - 1, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(current) => n = current,
        }
    }
}

/// [`clock`] milliseconds at which the next wait must end, `u64::MAX` when
/// no wake is requested.
static WAKE_AT: AtomicU64 = AtomicU64::new(u64::MAX);

/// A monotonic millisecond clock for [`wake_in`].
fn clock() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Ends the main loop's next wait for events after at most `ms`
/// milliseconds (the earliest request wins; it is forgotten once passed).
/// Lets an animation that stays static for a while (a toast between its
/// fade-in and fade-out) release its [`hold`] without a timer.
pub fn wake_in(ms: i32) {
    test_lock::assert_held("power_saver::wake_in");
    let at = clock() + u64::from(ms.max(0).unsigned_abs());
    WAKE_AT.fetch_min(at, Ordering::Relaxed);
    FRAME_AT.fetch_min(at, Ordering::Relaxed);
}

/// `timeout` shortened to the [`wake_in`] deadline.
fn apply_wake_deadline(timeout: i32) -> i32 {
    let at = WAKE_AT.load(Ordering::Relaxed);
    if at == u64::MAX {
        return timeout;
    }
    let now = clock();
    if at <= now {
        WAKE_AT.store(u64::MAX, Ordering::Relaxed);
        return 0;
    }
    let left = i32::try_from(at - now).unwrap_or(i32::MAX);
    if timeout < 0 { left } else { timeout.min(left) }
}

/// A refresh event was pushed and not taken yet (`mHasPushedEvent`).
static REFRESH_PENDING: AtomicBool = AtomicBool::new(false);

/// What a backend that cannot poll [`refresh_fd`] does to end its wait
/// (SDL: `SDL_PushEvent` of an event it reports as `Event::Other`).
static REFRESH_HOOK: Mutex<Option<fn()>> = Mutex::new(None);

/// The `eventfd` ending the evdev backend's `poll`.
#[cfg(target_os = "linux")]
static REFRESH_FD: OnceLock<super::sys::EventFd> = OnceLock::new();

/// Creates the wake descriptor (once). Called on the UI thread by the first
/// user of cross-thread events (`window::ui_thread`), before the main loop
/// can wait for them; costs one file descriptor, no thread.
pub fn enable_refresh_events() {
    #[cfg(target_os = "linux")]
    if REFRESH_FD.get().is_none() {
        match super::sys::EventFd::new() {
            // only the UI thread creates it; a lost race just closes `fd`
            Ok(fd) => {
                let _ = REFRESH_FD.set(fd);
            }
            Err(e) => log::error!("PowerSaver: eventfd failed: {e}"),
        }
    }
}

/// The descriptor that becomes readable when a refresh event is pushed,
/// once [`enable_refresh_events`] created it. A backend polling
/// descriptors adds it to its set and ends its wait with `Event::Other`
/// when it is readable (the UI thread drains it in
/// [`take_refresh_event`]).
///
/// Tests: none on the thread of a test that does not hold the test lock
/// (see [`take_refresh_event`]).
#[cfg(target_os = "linux")]
pub fn refresh_fd() -> Option<std::os::fd::RawFd> {
    use std::os::fd::AsRawFd;
    if test_lock::unowned_test_thread() {
        return None;
    }
    REFRESH_FD.get().map(AsRawFd::as_raw_fd)
}

/// The wake descriptor itself, for a signal handler that ends the main
/// loop's wait (see [`refresh_fd`]).
#[cfg(target_os = "linux")]
pub fn refresh_eventfd() -> Option<&'static super::sys::EventFd> {
    REFRESH_FD.get()
}

/// Registers the backend's wake hook (see [`REFRESH_HOOK`]). The hook runs
/// on the thread pushing the event.
pub fn set_refresh_hook(hook: Option<fn()>) {
    test_lock::assert_held("power_saver::set_refresh_hook");
    *REFRESH_HOOK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = hook;
}

/// Whether a backend registered a wake hook: it cannot poll descriptors
/// (`wait_fds` then waits on its descriptors with a helper thread).
pub fn has_refresh_hook() -> bool {
    REFRESH_HOOK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_some()
}

/// `pushRefreshEvent`: ends the main loop's wait for events, from any
/// thread. Nothing to do while the power saver is off or held, as in
/// Batocera: the loop does not wait for events then, only for its frame
/// pacing (at most one frame period), and runs a frame (which takes the
/// posted work) before it can wait again. Pushes are coalesced until
/// [`take_refresh_event`], which the main loop calls at the start of each
/// frame.
pub fn push_refresh_event() {
    // whatever the power saver's state: the frame shows the change
    super::frame_elision::wake();
    if !get_state() || REFRESH_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    #[cfg(target_os = "linux")]
    if let Some(fd) = REFRESH_FD.get() {
        fd.signal();
    }
    #[cfg(not(target_os = "linux"))]
    REFRESH_WAKE.store(true, Ordering::Release);
    let hook = *REFRESH_HOOK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(hook) = hook {
        hook();
    }
}

/// A wake-up of the refresh descriptor not reported by a backend yet (the
/// desktop window outside Linux, which has no descriptor to poll).
#[cfg(not(target_os = "linux"))]
static REFRESH_WAKE: AtomicBool = AtomicBool::new(false);

/// For a backend's poll: true once per wake-up of the main loop's wait
/// (a [`push_refresh_event`], or a write to [`refresh_fd`] such as the
/// `SIGTERM` handler's), which the backend reports as one `Event::Other`.
/// On Linux it drains the descriptor, so a poll loop does not see the
/// same wake-up again before the frame takes the pushed work with
/// [`take_refresh_event`] (which the pending flag drives).
///
/// Tests: false, draining nothing, on the thread of a test that does not
/// hold the test lock (see [`take_refresh_event`]).
pub fn take_refresh_wake() -> bool {
    if test_lock::unowned_test_thread() {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        REFRESH_FD.get().is_some_and(|fd| fd.take().is_some())
    }
    #[cfg(not(target_os = "linux"))]
    {
        REFRESH_WAKE.swap(false, Ordering::AcqRel)
    }
}

/// `resetRefreshEvent`: true once per burst of [`push_refresh_event`],
/// draining the wake descriptor. One atomic load when nothing was pushed.
///
/// Tests: the event is process-wide, and the tests run in parallel, one
/// thread each. It belongs to the test holding the test lock: the frames
/// of the other tests (any `window::take_posted`) neither take it nor
/// drain its descriptor (false), so a locked test waiting for a wake-up
/// sees it. They still push events, which only wake the locked test's
/// loop early.
pub fn take_refresh_event() -> bool {
    if test_lock::unowned_test_thread() {
        return false;
    }
    if !REFRESH_PENDING.load(Ordering::Acquire) || !REFRESH_PENDING.swap(false, Ordering::AcqRel) {
        return false;
    }
    #[cfg(target_os = "linux")]
    if let Some(fd) = REFRESH_FD.get() {
        drain_keeping_pending(fd);
    }
    true
}

/// Drains the wake descriptor, then signals it again if an event is
/// pending: a push between the taking of the flag and the drain set the
/// flag again and signalled the descriptor, and the drain took that
/// wake-up. Left pending without a wake-up, the event would end no wait,
/// and every later push would be coalesced into it: the main loop would
/// sleep through the posted work until an input or its timeout. (Port
/// bug fixed.)
#[cfg(target_os = "linux")]
fn drain_keeping_pending(fd: &super::sys::EventFd) {
    let _ = fd.take();
    if REFRESH_PENDING.load(Ordering::Acquire) {
        fd.signal();
    }
}

/// The statics, saved and restored by the test lock.
#[cfg(test)]
pub(crate) struct TestState {
    state: bool,
    running_screen_saver: bool,
    wakeup_timeout: i32,
    screen_saver_timeout: i32,
    mode: i32,
    audio_check: Option<fn()>,
    holds: i32,
    wake_at: u64,
    refresh_pending: bool,
    refresh_hook: Option<fn()>,
}

/// Milliseconds until the [`wake_in`] deadline, `None` without one
/// (tests).
#[cfg(test)]
pub(crate) fn wake_in_ms_for_test() -> Option<u64> {
    let at = WAKE_AT.load(Ordering::Relaxed);
    (at != u64::MAX).then(|| at.saturating_sub(clock()))
}

/// Forgets the [`wake_in`] deadline (tests).
#[cfg(test)]
pub(crate) fn clear_wake_for_test() {
    WAKE_AT.store(u64::MAX, Ordering::Relaxed);
}

#[cfg(test)]
pub(crate) fn test_state() -> TestState {
    TestState {
        state: STATE.load(Ordering::Relaxed),
        running_screen_saver: RUNNING_SCREEN_SAVER.load(Ordering::Relaxed),
        wakeup_timeout: WAKEUP_TIMEOUT.load(Ordering::Relaxed),
        screen_saver_timeout: SCREEN_SAVER_TIMEOUT.load(Ordering::Relaxed),
        mode: MODE.load(Ordering::Relaxed),
        audio_check: *AUDIO_CHECK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        holds: HOLDS.load(Ordering::Relaxed),
        wake_at: WAKE_AT.load(Ordering::Relaxed),
        refresh_pending: REFRESH_PENDING.load(Ordering::Relaxed),
        refresh_hook: *REFRESH_HOOK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    }
}

#[cfg(test)]
pub(crate) fn restore_test_state(s: TestState) {
    STATE.store(s.state, Ordering::Relaxed);
    RUNNING_SCREEN_SAVER.store(s.running_screen_saver, Ordering::Relaxed);
    WAKEUP_TIMEOUT.store(s.wakeup_timeout, Ordering::Relaxed);
    SCREEN_SAVER_TIMEOUT.store(s.screen_saver_timeout, Ordering::Relaxed);
    MODE.store(s.mode, Ordering::Relaxed);
    *AUDIO_CHECK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = s.audio_check;
    HOLDS.store(s.holds, Ordering::Relaxed);
    WAKE_AT.store(s.wake_at, Ordering::Relaxed);
    REFRESH_PENDING.store(s.refresh_pending, Ordering::Release);
    // the wake descriptor follows the flag: readable with an event pending
    // only (a descriptor left readable with no event would end the next
    // test's wait with nothing to take; one drained with the flag set
    // would leave the next pushes coalesced without a wake-up)
    #[cfg(target_os = "linux")]
    if let Some(fd) = REFRESH_FD.get() {
        drain_keeping_pending(fd);
    }
    *REFRESH_HOOK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = s.refresh_hook;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static CHECKS: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn modes_and_timeouts() {
        let _home = crate::core::utils::file_system_util::test_home_lock();

        settings::set_string("PowerSaverMode", "enhanced");
        settings::set_string("ScreenSaverBehavior", "slideshow");
        settings::set_int("ScreenSaverTime", 60000);
        settings::set_int("ScreenSaverSwapMediaTimeout", 10000);
        set_audio_check(Some(|| {
            CHECKS.fetch_add(1, Ordering::SeqCst);
        }));
        init();
        assert!(get_state());
        assert_eq!(get_mode(), Mode::Enhanced);
        assert_eq!(get_timeout(), 60000 - 3000);
        assert!(CHECKS.load(Ordering::SeqCst) >= 1);
        running_screen_saver(true);
        assert!(is_screen_saver_active());
        assert_eq!(get_timeout(), 10000 - 3000);
        assert!(get_state());
        running_screen_saver(false);

        settings::set_string("ScreenSaverBehavior", "dim");
        settings::set_int("ScreenSaverTime", 0);
        update_mode();
        assert_eq!(get_timeout(), -1);
        // wake up (-1) < mode: PS disabled while the screensaver runs
        running_screen_saver(true);
        assert!(!get_state());
        running_screen_saver(false);
        assert!(get_state());

        settings::set_string("PowerSaverMode", "disabled");
        init();
        assert!(!get_state());
        assert_eq!(get_mode().value(), -1);
        settings::set_string("PowerSaverMode", "something");
        update_mode();
        assert_eq!(get_mode(), Mode::Default);
        // Batocera: the `default` mode wakes every 40 ms in standby, with
        // or without a screensaver due
        settings::set_int("ScreenSaverTime", 60000);
        update_timeouts();
        assert_eq!(get_timeout(), 40);
        running_screen_saver(true);
        assert_eq!(get_timeout(), 40);
        running_screen_saver(false);

        settings::set_string("PowerSaverMode", "disabled");
        set_audio_check(None);
    }

    #[test]
    fn holds_are_counted_and_keep_the_loop_awake() {
        let _lock = test_lock::lock();
        settings::set_string("PowerSaverMode", "instant");
        init();
        assert!(get_state());
        hold();
        hold();
        assert!(!get_state());
        release();
        assert!(!get_state());
        release();
        assert!(get_state());
        // never below zero
        release();
        hold();
        assert!(!get_state());
        release();
        assert!(get_state());
        // ES's uncounted pause / resume are unchanged
        pause();
        pause();
        resume();
        assert!(get_state());
    }

    #[test]
    fn animations_holds_and_deadlines_keep_frames_drawn() {
        let _lock = test_lock::lock();
        // whatever the mode: the state is always false when disabled
        settings::set_string("PowerSaverMode", "disabled");
        init();
        while frame_due() {
            // (a deadline left by another test)
            resume();
            while HOLDS.load(Ordering::Relaxed) > 0 {
                release();
            }
        }
        pause();
        assert!(frame_due() && frame_due());
        resume();
        assert!(!frame_due());
        hold();
        assert!(frame_due());
        release();
        assert!(!frame_due());
        // a deadline: due once passed, then forgotten
        wake_in(60_000);
        assert!(!frame_due());
        FRAME_AT.store(u64::MAX, Ordering::Relaxed);
        wake_in(0);
        assert!(frame_due());
        assert!(!frame_due());
        // a refresh pushed by another thread asks for a frame even when
        // the power saver is off
        crate::core::frame_elision::clear_request();
        std::thread::spawn(push_refresh_event).join().unwrap();
        assert!(crate::core::frame_elision::should_render(0));
    }

    #[test]
    fn wake_in_shortens_the_next_wait_once() {
        let _lock = test_lock::lock();
        settings::set_string("PowerSaverMode", "instant");
        settings::set_string("ScreenSaverBehavior", "dim");
        settings::set_int("ScreenSaverTime", 60000);
        init();
        assert_eq!(get_timeout(), 60000 - 200);
        wake_in(5000);
        let t = get_timeout();
        assert!(t <= 5000 && t > 4000, "{t}");
        // the earliest request wins
        wake_in(100_000);
        assert!(get_timeout() <= 5000);
        wake_in(0);
        assert_eq!(get_timeout(), 0);
        // forgotten once passed
        assert_eq!(get_timeout(), 60000 - 200);
        settings::set_int("ScreenSaverTime", 0);
        update_mode();
        assert_eq!(get_timeout(), -1);
        wake_in(300);
        let t = get_timeout();
        assert!((0..=300).contains(&t), "{t}");
        WAKE_AT.store(u64::MAX, Ordering::Relaxed);
    }

    #[test]
    fn leaving_instant_mode_goes_back_to_default() {
        let _lock = test_lock::lock();
        // only from the instant mode
        for (mode, after) in [
            ("instant", "default"),
            ("enhanced", "enhanced"),
            ("disabled", "disabled"),
        ] {
            settings::set_string("PowerSaverMode", mode);
            init();
            leave_instant_mode();
            assert_eq!(settings::get_string("PowerSaverMode"), after);
            assert_ne!(get_mode(), Mode::Instant);
        }
        settings::set_string("PowerSaverMode", "default");
        init();
    }

    static HOOK_CALLS: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn refresh_events_are_coalesced_and_wake_the_descriptor() {
        let _lock = test_lock::lock();
        settings::set_string("PowerSaverMode", "default");
        init();
        enable_refresh_events();
        HOOK_CALLS.store(0, Ordering::SeqCst);
        set_refresh_hook(Some(|| {
            HOOK_CALLS.fetch_add(1, Ordering::SeqCst);
        }));
        while take_refresh_event() {}

        assert!(!take_refresh_event());
        // from another thread, twice: one wake
        std::thread::spawn(|| {
            push_refresh_event();
            push_refresh_event();
        })
        .join()
        .unwrap();
        assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 1);
        #[cfg(target_os = "linux")]
        assert!(crate::core::sys::poll_in(refresh_eventfd().unwrap(), 0).unwrap());
        // a backend's poll reports the wake-up once, the frame still takes
        // the pushed work
        assert!(take_refresh_wake());
        assert!(!take_refresh_wake());
        assert!(REFRESH_PENDING.load(Ordering::SeqCst));
        assert!(take_refresh_event());
        assert!(!REFRESH_PENDING.load(Ordering::SeqCst));
        assert!(!take_refresh_event());
        assert!(!take_refresh_wake());
        #[cfg(target_os = "linux")]
        assert!(!crate::core::sys::poll_in(refresh_eventfd().unwrap(), 0).unwrap());

        // the loop is not waiting while held or disabled: nothing to wake
        hold();
        push_refresh_event();
        assert!(!take_refresh_event());
        release();
        settings::set_string("PowerSaverMode", "disabled");
        init();
        push_refresh_event();
        assert!(!take_refresh_event());
        assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 1);
        set_refresh_hook(None);
    }

    /// A push landing while the frame takes the event (between the taking
    /// of the flag and the drain of the descriptor) still wakes the next
    /// wait.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_push_during_the_take_keeps_its_wake_up() {
        let _lock = test_lock::lock();
        // no push from the workers of other tests (none while disabled)
        settings::set_string("PowerSaverMode", "disabled");
        init();
        enable_refresh_events();
        while take_refresh_wake() {}
        while take_refresh_event() {}
        let fd = refresh_eventfd().unwrap();
        let readable = || crate::core::sys::poll_in(fd, 0).unwrap();
        // the frame took the flag; the push sets it and signals...
        REFRESH_PENDING.store(true, Ordering::SeqCst);
        fd.signal();
        // ...before the frame drains the descriptor
        drain_keeping_pending(fd);
        assert!(readable(), "the wait ends");
        assert!(take_refresh_wake());
        assert!(take_refresh_event());
        // nothing pushed meanwhile: drained for good
        drain_keeping_pending(fd);
        assert!(!readable());
    }
}
