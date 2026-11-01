//! Port of `es-core/src/PowerSaver.{h,cpp}`: decides how long the main loop
//! may sleep waiting for events (`SDL_WaitEventTimeout`).
//!
//! `PowerSaver` only has static members in ES; they are process-wide atomics
//! here, reached through free functions (`PowerSaver::getTimeout()` is
//! `power_saver::get_timeout()`).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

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
    if RUNNING_SCREEN_SAVER.load(Ordering::Relaxed) {
        WAKEUP_TIMEOUT.load(Ordering::Relaxed)
    } else {
        SCREEN_SAVER_TIMEOUT.load(Ordering::Relaxed)
    }
}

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
pub fn get_state() -> bool {
    test_lock::assert_read("power_saver::get_state");
    STATE.load(Ordering::Relaxed)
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
    set_state(false);
}

/// `resume`.
pub fn resume() {
    set_state(true);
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
pub fn is_screen_saver_active() -> bool {
    test_lock::assert_read("power_saver::is_screen_saver_active");
    RUNNING_SCREEN_SAVER.load(Ordering::Relaxed)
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

        settings::set_string("PowerSaverMode", "disabled");
        set_audio_check(None);
    }
}
