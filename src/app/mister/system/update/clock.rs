//! Waiting for a usable clock before HTTPS.
//!
//! The DE10-Nano has no RTC unless an add-on board is fitted: MiSTer
//! Linux boots at 1970 and `ntpd -g` steps the clock once it reaches a
//! server (study, "Hostname, MAC address, DNS, time"). Until then every
//! certificate looks "not yet valid" and TLS fails, which Downloader
//! reports as network problems. The updater instead waits for the clock:
//!
//! * a clock at or after [`MIN_PLAUSIBLE`] (this release's date) is
//!   usable: certificates are valid for years, so a clock set by NTP or an
//!   RTC is good enough even before `ntpd` disciplines the kernel;
//! * otherwise the wait sleeps on a `timerfd` armed with
//!   `TFD_TIMER_CANCEL_ON_SET`, which the kernel wakes when the clock is
//!   set (`ntpd`'s step, `settimeofday`), and re-checks; it never polls
//!   faster than once a second (to see the cancel flag) and gives up after
//!   the caller's timeout.
//!
//! [`status`] also reports whether the kernel considers the clock
//! synchronized (`adjtimex`, `STA_UNSYNC`) and whether an RTC exists, for
//! the menus.

use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 2026-01-01T00:00:00Z: no clock before this is right.
pub const MIN_PLAUSIBLE: i64 = 1_767_225_600;

/// What is known about the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockStatus {
    /// Seconds since the epoch.
    pub now: i64,
    /// The kernel's NTP state is synchronized (`adjtimex`).
    pub synced: bool,
    /// `/sys/class/rtc/rtc0` exists.
    pub rtc: bool,
}

impl ClockStatus {
    /// Whether HTTPS can trust this clock.
    pub fn usable(&self) -> bool {
        self.now >= MIN_PLAUSIBLE
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `adjtimex(2)` read-only: synchronized when the state is not
/// `TIME_ERROR` and `STA_UNSYNC` is clear.
fn kernel_synced() -> bool {
    crate::core::sys::time::adjtimex_read()
        .is_ok_and(|t| t.state != libc::TIME_ERROR && t.status & libc::STA_UNSYNC == 0)
}

/// The current state; `sys` is `/sys`.
pub fn status(sys: &Path) -> ClockStatus {
    ClockStatus {
        now: now_secs(),
        synced: kernel_synced(),
        rtc: sys.join("class/rtc/rtc0").exists(),
    }
}

/// Why the wait ended without a usable clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockError {
    TimedOut,
    Cancelled,
}

impl std::fmt::Display for ClockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClockError::TimedOut => f.write_str("The clock is not set (no network time yet)"),
            ClockError::Cancelled => f.write_str("cancelled"),
        }
    }
}

/// A `timerfd` that becomes readable (with `ECANCELED`) when the realtime
/// clock is set.
fn clock_set_watch() -> Option<OwnedFd> {
    use rustix::time::{
        Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, timerfd_create,
        timerfd_settime,
    };
    let fd = timerfd_create(
        TimerfdClockId::Realtime,
        TimerfdFlags::CLOEXEC | TimerfdFlags::NONBLOCK,
    )
    .ok()?;
    let spec = Itimerspec {
        it_interval: Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        },
        // far in the future: it never expires by itself
        it_value: Timespec {
            tv_sec: now_secs() + 10 * 365 * 86_400,
            tv_nsec: 0,
        },
    };
    let flags = TimerfdTimerFlags::ABSTIME | TimerfdTimerFlags::CANCEL_ON_SET;
    timerfd_settime(&fd, flags, &spec).ok()?;
    Some(fd)
}

/// Waits until `check()` says the clock is usable, `timeout` passes or
/// `cancel` is set. `check` is [`status`]`(sys).usable()` on the device.
pub fn wait_until_usable(
    check: &dyn Fn() -> bool,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<(), ClockError> {
    if check() {
        return Ok(());
    }
    let start = Instant::now();
    let mut watch = clock_set_watch();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(ClockError::Cancelled);
        }
        if check() {
            return Ok(());
        }
        let elapsed = start.elapsed();
        if elapsed >= timeout {
            return Err(ClockError::TimedOut);
        }
        let wait_ms = (timeout - elapsed).min(Duration::from_secs(1)).as_millis() as i32;
        match &watch {
            Some(fd) => {
                if crate::core::sys::poll_in(fd, wait_ms).unwrap_or(false) {
                    // the clock was set: re-arm against the new time
                    watch = clock_set_watch();
                }
            }
            None => std::thread::sleep(Duration::from_millis(wait_ms as u64)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn plausibility() {
        let s = ClockStatus {
            now: 0,
            synced: false,
            rtc: false,
        };
        assert!(!s.usable());
        let s = ClockStatus {
            now: MIN_PLAUSIBLE + 1,
            synced: false,
            rtc: false,
        };
        assert!(s.usable());
        // the test machine's clock is right
        assert!(status(Path::new("/sys")).usable());
    }

    #[test]
    fn waits_for_the_check_then_gives_up() {
        let calls = AtomicUsize::new(0);
        let check = || calls.fetch_add(1, Ordering::Relaxed) >= 2;
        assert_eq!(
            wait_until_usable(&check, Duration::from_secs(10), &AtomicBool::new(false)),
            Ok(())
        );
        let never = || false;
        let start = Instant::now();
        assert_eq!(
            wait_until_usable(&never, Duration::from_millis(50), &AtomicBool::new(false)),
            Err(ClockError::TimedOut)
        );
        assert!(start.elapsed() < crate::test_support::WAIT);
        assert_eq!(
            wait_until_usable(&never, Duration::from_secs(10), &AtomicBool::new(true)),
            Err(ClockError::Cancelled)
        );
        assert!(clock_set_watch().is_some());
    }
}
