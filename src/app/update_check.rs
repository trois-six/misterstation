//! The automatic check for updates (feature Y12, not an ES file):
//! Batocera's `CheckUpdatesComponent` (`NetworkThread.cpp`), run by its
//! `WatchersManager`, re-implemented from its behavior, on every
//! installation MiSTerStation runs on.
//!
//! The owner's decision of 2026-11-29: **on by default** (Batocera's
//! `updates.enabled`, `1` in Batocera's `batocera.conf`), turned off in
//! the update menu (CHECK FOR UPDATES on a Batocera installation, CHECK
//! FOR UPDATES AUTOMATICALLY in MiSTer's UPDATES); it **only checks**, and
//! shows Batocera's notice, `\u{F019}  UPDATE AVAILABLE: <what>`, once an
//! update is found (then, as Batocera, it checks no more until the next
//! start). The one exception to the air-gap rule's "no network access on
//! its own".
//!
//! # Schedule
//!
//! Batocera checks 5 s after its start, then every 24 hours, and not
//! while a game runs (its watchers are paused). Here:
//!
//! * the first check is due [`FIRST_DELAY`] after the main loop starts,
//!   then [`INTERVAL`] after each check; turning the setting on makes a
//!   check due within [`ENABLE_DELAY`] when one is overdue (Batocera's
//!   next one-second tick);
//! * the wait is a `timerfd` the main loop's wait watches
//!   (`core::wait_fds`): no thread and no wake-up until it expires. A game
//!   blocks the UI thread, so a check that falls due during a game starts
//!   once the user is back, as Batocera's paused watchers do;
//! * a check runs on **a short-lived thread of its own**
//!   (`update-check`), never on the UI thread nor on the shared
//!   background worker loading screens wait on; it ends with the check,
//!   its result posted to the UI thread. The MiSTer and release checks
//!   run in a child process the thread waits for ([`process`]): what
//!   they allocate goes back to the system with it;
//! * **without a network address** the check fails at once, silently (one
//!   debug line). It is tried again once when an address comes up (a
//!   netlink route socket in the main loop's wait, open only until then),
//!   else at the next scheduled check. Any other failure (no internet, a
//!   clock too far behind for TLS, a server) is silent too and waits for
//!   the next scheduled check: no retry storm;
//! * **off**: no timer, no socket, no thread, nothing read. A check
//!   running when the setting is turned off ends, and its result is
//!   dropped.
//!
//! # What is checked
//!
//! Chosen at the first check (nothing is looked up before):
//!
//! * MiSTer (`mister-system`): the databases of `downloader.ini` and the
//!   Linux release, as CHECK FOR UPDATES does (`update::auto_check`), and
//!   MiSTerStation's release ([`release`]); the result also fills the
//!   UPDATES menu, as a manual check would;
//! * a Batocera installation (`batocera-upgrade` installed, Batocera's
//!   condition): Batocera's check, `batocera-config canupdate`
//!   (`api_system::can_update`, Batocera 43.1's), its lines as the
//!   notice's text;
//! * anywhere else (an ES replacement on a Raspberry Pi or a PC):
//!   MiSTerStation's release.
//!
//! # Cost
//!
//! Off: one settings lookup at start. On: one `timerfd` in the main loop's
//! poll set, nothing else until it expires; a check is one thread
//! (512 KiB stack) and, but on Batocera, one child process for its
//! duration (nothing of it left in MiSTerStation's memory after it), its
//! own transfers (MiSTer: the
//! databases' JSON, as CHECK FOR UPDATES; elsewhere a few kilobytes of
//! GitHub's API, or Batocera's script) and no SD write. With the SDL
//! backends the `timerfd` is waited on by `wait_fds`' helper thread, shared
//! with the other watched descriptors.

pub mod process;
pub mod release;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::core::locale::tr;
use crate::core::system_conf;
use crate::core::window;

/// Batocera's setting (`batocera.conf` on a Batocera installation,
/// `es_settings.cfg` elsewhere), `1` by default.
pub const SETTING: &str = "updates.enabled";

/// When the first check is due after the main loop starts.
///
/// Batocera checks 5 s after its start. Deviation: 30 s, so that the
/// first check neither competes with the first screen's loads on the
/// DE10-Nano (the databases' JSON takes seconds of one core) nor runs
/// before a MiSTer's Wi-Fi, DHCP and network time are up at boot.
pub const FIRST_DELAY: Duration = Duration::from_secs(30);

/// Between two checks (Batocera's `updateTime`: 24 hours).
pub const INTERVAL: Duration = Duration::from_hours(24);

/// The soonest a check runs after the setting is turned on.
pub const ENABLE_DELAY: Duration = Duration::from_secs(1);

/// The check thread's stack (the MiSTer check parses the databases' JSON
/// with its state on the heap, as the updater's thread does).
const STACK_SIZE: usize = 512 * 1024;

/// The check thread's name.
pub const THREAD_NAME: &str = "update-check";

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing new.
    UpToDate,
    /// An update: the notice's text after "UPDATE AVAILABLE: ".
    Available(String),
    /// No network address: tried again once when one comes up.
    Offline,
    /// Anything else (no internet, the clock, a server): silent until the
    /// next scheduled check.
    Failed(String),
}

/// A check, run on the check thread; `cancel` is set at exit.
pub type Checker = fn(cancel: &AtomicBool) -> Outcome;

/// What an installation checks with.
#[derive(Clone, Copy)]
pub struct Plan {
    /// For the log.
    pub name: &'static str,
    pub check: Checker,
    /// Whether a check or an update the user started runs (UI thread):
    /// the scheduled check is then skipped until the next one.
    pub busy: fn() -> bool,
    /// Whether the machine has a network address (UI thread, after a
    /// network change).
    pub connected: fn() -> bool,
    /// The plan's name for a check in a child ([`process`]); `None`:
    /// checked on the thread.
    pub process: Option<&'static str>,
}

fn never_busy() -> bool {
    false
}

fn connected() -> bool {
    crate::core::components::system_status::ip_address_connected()
}

/// The running MiSTerStation's version (the crate's).
pub const PROGRAM_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Elsewhere: MiSTerStation's release ([`release`]).
pub const RELEASE_PLAN: Plan = Plan {
    name: "MiSTerStation release",
    check: check_release,
    busy: never_busy,
    connected,
    process: Some(process::RELEASE),
};

fn check_release(_cancel: &AtomicBool) -> Outcome {
    if !connected() {
        return Outcome::Offline;
    }
    match release::check(&release::fetch, &release::url(), PROGRAM_VERSION) {
        Ok(Some(version)) => Outcome::Available(release::notice_text(&version)),
        Ok(None) => Outcome::UpToDate,
        Err(e) => Outcome::Failed(e),
    }
}

/// A Batocera installation: Batocera's own check.
pub const BATOCERA_PLAN: Plan = Plan {
    name: "Batocera",
    check: check_batocera,
    busy: never_busy,
    connected,
    // a script already runs in a process of its own
    process: None,
};

/// `CheckUpdatesComponent::check`: `canUpdate`, its lines joined with
/// line breaks. Without an address the script is not run (it could only
/// fail).
fn check_batocera(_cancel: &AtomicBool) -> Outcome {
    if !connected() {
        return Outcome::Offline;
    }
    log::debug!("CheckUpdatesComponent : Checking for updates");
    let (can, lines) = crate::app::api_system::can_update();
    if can {
        let msg = lines.join("\n");
        log::debug!("CheckUpdatesComponent : Update available {msg}");
        Outcome::Available(msg)
    } else {
        log::debug!("NetworkThread : No update found");
        Outcome::UpToDate
    }
}

/// MiSTer: the native updater's check and MiSTerStation's release.
#[cfg(any(feature = "mister-system", test))]
pub const MISTER_PLAN: Plan = Plan {
    name: "MiSTer",
    check: crate::app::mister::system::update::auto_check::check,
    busy: mister_busy,
    connected,
    process: Some(process::MISTER),
};

#[cfg(any(feature = "mister-system", test))]
fn mister_busy() -> bool {
    crate::app::guis::mister::updates::running().is_some()
}

/// The plan of the installation MiSTerStation runs on (at the first
/// check: nothing is looked up before).
fn plan_for_installation() -> Plan {
    #[cfg(feature = "mister-system")]
    if crate::app::mister::system::enabled() {
        return MISTER_PLAN;
    }
    // Batocera's condition (`isScriptingSupported(UPGRADE)`)
    if crate::app::api_system::is_scripting_supported(crate::app::api_system::ScriptId::Upgrade) {
        return BATOCERA_PLAN;
    }
    RELEASE_PLAN
}

/// Whether the automatic check is on.
#[must_use]
pub fn enabled() -> bool {
    system_conf::get_bool(SETTING, false)
}

/// The notice of an update (Batocera's `OnWatcherChanged`).
#[must_use]
pub fn notice(text: &str) -> String {
    format!("\u{F019}  {}: {text}", tr("UPDATE AVAILABLE"))
}

// ---------------------------------------------------------------------------
// The schedule (UI thread)

/// The scheduler's state (UI thread).
struct State {
    /// Set by the tests; chosen at the first check otherwise.
    plan: Option<Plan>,
    /// When the next scheduled check is due (Batocera's `nextCheckTime`).
    due: Instant,
    /// The wait for [`Self::due`], while the setting is on.
    timer: Option<Wait>,
    /// The wait for a network address, after a check found none.
    network: Option<Wait>,
    /// The check running.
    thread: Option<JoinHandle<()>>,
    /// The network's retry was used since the last scheduled check.
    retried: bool,
    /// An update was found: no more checks (Batocera's `mEnabled = false`).
    found: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// Set at exit: a check waiting for the clock or transferring stops.
static CANCEL: AtomicBool = AtomicBool::new(false);

/// Starts the schedule (the main loop is about to start, the UI is up):
/// the first check is due in [`FIRST_DELAY`]. Nothing is armed while the
/// setting is off.
pub fn start() {
    start_with(None);
}

/// [`start`] with `plan` (tests) instead of the installation's.
fn start_with(plan: Option<Plan>) {
    CANCEL.store(false, Ordering::Relaxed);
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            plan,
            due: Instant::now() + FIRST_DELAY,
            timer: None,
            network: None,
            thread: None,
            retried: false,
            found: false,
        });
    });
    reschedule();
}

/// Arms the wait for the next scheduled check when one is to come.
fn reschedule() {
    let on = enabled();
    with_state(|s| {
        if !on || s.found || s.thread.is_some() {
            s.timer = None;
            s.network = None;
            return;
        }
        let delay = s.due.saturating_duration_since(Instant::now());
        s.timer = wait::timer(delay);
    });
}

/// The setting changed (its switch's `on_changed`, UI thread): turned on,
/// a check overdue runs within [`ENABLE_DELAY`]; turned off, nothing is
/// left armed.
pub fn setting_changed() {
    if enabled() {
        with_state(|s| s.due = s.due.max(Instant::now() + ENABLE_DELAY));
    }
    reschedule();
}

/// The timer expired (UI thread).
fn on_timer(failed: bool) {
    with_state(|s| {
        s.timer = None;
        s.retried = false;
    });
    if failed {
        log::error!("Update check: the timer failed");
        schedule_next();
        return;
    }
    run_check();
}

/// The network changed while a check waits for an address (UI thread).
fn on_network_change(failed: bool) {
    let Some(is_connected) =
        with_state(|s| s.plan.map_or(connected as fn() -> bool, |p| p.connected))
    else {
        return;
    };
    if failed {
        with_state(|s| s.network = None);
        return;
    }
    if !is_connected() {
        return;
    }
    with_state(|s| {
        s.network = None;
        s.retried = true;
    });
    log::debug!("Update check: the network is up, checking again");
    run_check();
}

/// The next check in [`INTERVAL`].
fn schedule_next() {
    with_state(|s| s.due = Instant::now() + INTERVAL);
    reschedule();
}

/// Starts a check on its own thread, unless the setting is off, an update
/// was found or a check runs.
fn run_check() {
    let ready = with_state(|s| {
        if s.found || s.thread.is_some() {
            return None;
        }
        Some(*s.plan.get_or_insert_with(plan_for_installation))
    })
    .flatten();
    let Some(plan) = ready.filter(|_| enabled()) else {
        reschedule();
        return;
    };
    if (plan.busy)() {
        log::debug!("Update check: an update or a check runs, skipped");
        schedule_next();
        return;
    }
    with_state(|s| s.network = None);
    log::debug!("Update check: checking ({})", plan.name);
    let ui = window::ui_thread();
    let spawned = std::thread::Builder::new()
        .name(THREAD_NAME.to_owned())
        .stack_size(STACK_SIZE)
        .spawn(move || {
            let outcome = plan
                .process
                .and_then(|name| process::check(name, &CANCEL))
                .unwrap_or_else(|| (plan.check)(&CANCEL));
            ui.post(move || on_result(outcome));
        });
    match spawned {
        Ok(handle) => {
            with_state(|s| s.thread = Some(handle));
        }
        Err(e) => {
            log::error!("Update check: cannot start its thread: {e}");
            schedule_next();
        }
    }
}

/// A check ended (UI thread).
fn on_result(outcome: Outcome) {
    let Some(thread) = with_state(|s| s.thread.take()).flatten() else {
        return;
    };
    // it has posted this: it is ending
    if thread.join().is_err() {
        log::error!("Update check: its thread panicked");
    }
    with_state(|s| s.due = Instant::now() + INTERVAL);
    if !enabled() {
        reschedule();
        return;
    }
    match outcome {
        Outcome::Available(text) => {
            log::info!("Update check: update available: {text}");
            with_state(|s| s.found = true);
            window::display_notification_message(&notice(&text), -1);
        }
        Outcome::UpToDate => log::debug!("Update check: no update found"),
        Outcome::Offline => {
            log::debug!("Update check: no network address, not checked");
            let retry = with_state(|s| !s.retried).unwrap_or(false);
            if retry {
                with_state(|s| s.network = wait::network());
            }
        }
        Outcome::Failed(e) => log::debug!("Update check: not checked: {e}"),
    }
    reschedule();
}

/// Stops the schedule (MiSTerStation's exit, UI thread): the waits are
/// closed, a running check's waits and transfers end, and its thread is
/// joined for up to two seconds (a connection being opened is not
/// interrupted: the process ends anyway).
pub fn stop() {
    CANCEL.store(true, Ordering::Relaxed);
    process::kill();
    let Some(state) = STATE.with_borrow_mut(Option::take) else {
        return;
    };
    let Some(handle) = state.thread else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    while !handle.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    if handle.is_finished() {
        let _ = handle.join();
    }
}

/// The waits: a `timerfd` and a netlink route socket watched by the main
/// loop's wait (the tests' record what was asked).
mod wait {
    use std::time::Duration;

    /// An armed wait: closed when dropped.
    #[derive(Debug)]
    pub(super) enum Wait {
        #[cfg(all(target_os = "linux", not(test)))]
        Watched(
            #[allow(dead_code, reason = "held: dropping it closes the wait")]
            crate::core::wait_fds::Watch,
        ),
        /// The tests': the timer's delay (zero for the network).
        #[cfg(test)]
        Test(Duration),
    }

    /// Expires after `delay`; `None` when it cannot be armed (logged:
    /// no automatic check until the setting changes or MiSTerStation
    /// restarts).
    #[cfg(all(target_os = "linux", not(test)))]
    pub(super) fn timer(delay: Duration) -> Option<Wait> {
        use rustix::time::{
            Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, timerfd_create,
            timerfd_settime,
        };
        // a zero delay would disarm it
        let delay = delay.max(Duration::from_millis(1));
        let armed = timerfd_create(
            TimerfdClockId::Monotonic,
            TimerfdFlags::CLOEXEC | TimerfdFlags::NONBLOCK,
        )
        .and_then(|fd| {
            let spec = Itimerspec {
                it_interval: Timespec {
                    tv_sec: 0,
                    tv_nsec: 0,
                },
                it_value: Timespec {
                    tv_sec: i64::try_from(delay.as_secs()).unwrap_or(i64::MAX),
                    tv_nsec: i64::from(delay.subsec_nanos()),
                },
            };
            timerfd_settime(&fd, TimerfdTimerFlags::empty(), &spec).map(|_| fd)
        });
        match armed {
            Ok(fd) => Some(Wait::Watched(crate::core::wait_fds::watch(
                fd,
                timer_filter,
                super::on_timer,
            ))),
            Err(e) => {
                log::error!("Update check: no timer ({e})");
                None
            }
        }
    }

    /// The timer's filter: its expiration count read.
    #[cfg(all(target_os = "linux", not(test)))]
    fn timer_filter(fd: std::os::fd::BorrowedFd<'_>) -> crate::core::wait_fds::Seen {
        use crate::core::wait_fds::Seen;
        let mut count = [0u8; 8];
        match rustix::io::read(fd, &mut count) {
            Ok(8) => Seen::Changed,
            Ok(_) | Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => Seen::Nothing,
            Err(_) => Seen::Failed,
        }
    }

    /// Reports the network's changes; `None` when it cannot (the next
    /// scheduled check then tries).
    #[cfg(all(target_os = "linux", not(test)))]
    pub(super) fn network() -> Option<Wait> {
        use crate::core::components::system_status::events;
        match events::route_socket() {
            Ok(fd) => Some(Wait::Watched(crate::core::wait_fds::watch(
                fd,
                events::route_filter,
                super::on_network_change,
            ))),
            Err(e) => {
                log::debug!("Update check: no network change reports ({e})");
                None
            }
        }
    }

    #[cfg(all(not(target_os = "linux"), not(test)))]
    pub(super) fn timer(_delay: Duration) -> Option<Wait> {
        None
    }

    #[cfg(all(not(target_os = "linux"), not(test)))]
    pub(super) fn network() -> Option<Wait> {
        None
    }

    #[cfg(test)]
    #[allow(clippy::unnecessary_wraps)]
    pub(super) fn timer(delay: Duration) -> Option<Wait> {
        Some(Wait::Test(delay))
    }

    #[cfg(test)]
    #[allow(clippy::unnecessary_wraps)]
    pub(super) fn network() -> Option<Wait> {
        Some(Wait::Test(Duration::ZERO))
    }
}

use wait::Wait;

#[cfg(test)]
mod tests;
