//! The schedule of the automatic check for updates, with fake checks: on
//! by default, nothing armed when off, silent without a network (one
//! retry when it comes up), the notice of an update, and a check that
//! never blocks the UI thread and whose thread ends.

use std::collections::VecDeque;
use std::sync::atomic::AtomicUsize;
use std::sync::{Condvar, Mutex, PoisonError};

use super::*;
use crate::core::test_lock;

/// What the fake check answers next (`UpToDate` once empty).
static ANSWERS: Mutex<VecDeque<Outcome>> = Mutex::new(VecDeque::new());
/// How many checks ran.
static CALLS: AtomicUsize = AtomicUsize::new(0);
/// The threads the checks ran on.
static THREADS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Whether the fake network has an address.
static CONNECTED: AtomicBool = AtomicBool::new(true);
/// Holds [`blocking`] until set.
static GATE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn fake(_cancel: &AtomicBool) -> Outcome {
    CALLS.fetch_add(1, Ordering::SeqCst);
    THREADS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(std::thread::current().name().unwrap_or("").to_owned());
    ANSWERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pop_front()
        .unwrap_or(Outcome::UpToDate)
}

/// A check that waits for [`GATE`] (a slow network).
fn blocking(cancel: &AtomicBool) -> Outcome {
    let (lock, cv) = &GATE;
    let mut open = lock.lock().unwrap_or_else(PoisonError::into_inner);
    while !*open {
        open = cv.wait(open).unwrap_or_else(PoisonError::into_inner);
    }
    fake(cancel)
}

fn fake_connected() -> bool {
    CONNECTED.load(Ordering::SeqCst)
}

fn busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

static BUSY: AtomicBool = AtomicBool::new(false);

const PLAN: Plan = Plan {
    name: "test",
    check: fake,
    busy,
    connected: fake_connected,
    process: None,
};

/// The test lock, the fakes reset and `answers` queued.
fn setup(answers: &[Outcome]) -> test_lock::TestLock {
    let lock = test_lock::lock();
    crate::core::settings::reset();
    *ANSWERS.lock().unwrap_or_else(PoisonError::into_inner) = answers.iter().cloned().collect();
    CALLS.store(0, Ordering::SeqCst);
    THREADS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
    CONNECTED.store(true, Ordering::SeqCst);
    BUSY.store(false, Ordering::SeqCst);
    *GATE.0.lock().unwrap_or_else(PoisonError::into_inner) = false;
    lock
}

/// The timer's delay, `None` when none is armed.
fn timer() -> Option<Duration> {
    with_state(|s| s.timer.as_ref().map(|Wait::Test(d)| *d)).flatten()
}

fn network_watched() -> bool {
    with_state(|s| s.network.is_some()).unwrap_or(false)
}

fn running() -> bool {
    with_state(|s| s.thread.is_some()).unwrap_or(false)
}

/// Runs what the check posted until it has ended; the notices shown.
fn finish() -> Vec<String> {
    let mut notices = Vec::new();
    let deadline = Instant::now() + crate::test_support::WAIT;
    loop {
        if let Some(mut posted) = window::take_posted() {
            window::process_posted_functions(&mut posted);
            notices.extend(posted.messages.drain(..).map(|(m, _)| m));
        }
        if !running() {
            // the notice the result queued
            if let Some(mut posted) = window::take_posted() {
                notices.extend(posted.messages.drain(..).map(|(m, _)| m));
            }
            return notices;
        }
        assert!(Instant::now() < deadline, "the check did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The scheduled check is due now.
fn fire() {
    assert!(timer().is_some(), "no check scheduled");
    on_timer(false);
}

fn set_enabled(on: bool) {
    system_conf::set_bool(SETTING, on);
    setting_changed();
}

#[test]
fn on_by_default_the_first_check_waits_for_the_ui() {
    let _lock = setup(&[]);
    assert!(enabled());
    assert_eq!(system_conf::get(SETTING), "1");
    start_with(Some(PLAN));
    let delay = timer().expect("the first check is scheduled");
    assert!(delay > FIRST_DELAY.saturating_sub(Duration::from_secs(1)) && delay <= FIRST_DELAY);
    assert_eq!(CALLS.load(Ordering::SeqCst), 0, "nothing runs at start");
    assert!(!network_watched());

    fire();
    assert!(finish().is_empty(), "up to date: no notice");
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    // the next one in 24 hours
    let delay = timer().expect("the next check is scheduled");
    assert!(delay > INTERVAL.saturating_sub(Duration::from_secs(5)) && delay <= INTERVAL);
    stop();
}

#[test]
fn off_nothing_is_armed_or_run() {
    let _lock = setup(&[]);
    system_conf::set_bool(SETTING, false);
    start_with(Some(PLAN));
    assert_eq!(timer(), None);
    assert!(!network_watched());
    // a stray expiry runs nothing
    on_timer(false);
    assert!(!running());
    assert_eq!(CALLS.load(Ordering::SeqCst), 0);
    assert_eq!(timer(), None);

    // turned on: the overdue first check runs within a second
    with_state(|s| s.due = Instant::now());
    set_enabled(true);
    let delay = timer().expect("scheduled once on");
    assert!(delay <= ENABLE_DELAY);
    // turned off again: disarmed
    set_enabled(false);
    assert_eq!(timer(), None);
    stop();
}

#[test]
fn no_network_is_silent_and_retried_once_when_it_comes_up() {
    let _lock = setup(&[Outcome::Offline, Outcome::Offline, Outcome::Offline]);
    start_with(Some(PLAN));
    fire();
    assert!(finish().is_empty(), "no notice without a network");
    assert!(network_watched(), "the network is watched for one retry");
    assert!(timer().is_some(), "the next scheduled check stays");

    // a change without an address: still waiting
    CONNECTED.store(false, Ordering::SeqCst);
    on_network_change(false);
    assert!(!running());
    assert!(network_watched());

    // an address: one retry, then no more watching
    CONNECTED.store(true, Ordering::SeqCst);
    on_network_change(false);
    assert!(!network_watched());
    assert!(finish().is_empty());
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);
    assert!(!network_watched(), "no retry storm");
    assert!(timer().is_some());

    // the next scheduled check may retry once again
    fire();
    assert!(finish().is_empty());
    assert!(network_watched());
    stop();
}

#[test]
fn other_failures_wait_for_the_next_check() {
    let _lock = setup(&[Outcome::Failed("HTTP 500".to_owned())]);
    start_with(Some(PLAN));
    fire();
    assert!(finish().is_empty(), "silent");
    assert!(!network_watched());
    let delay = timer().expect("the next check is scheduled");
    assert!(delay > INTERVAL.saturating_sub(Duration::from_secs(5)));
    stop();
}

#[test]
fn an_update_shows_the_notice_and_ends_the_checks() {
    let _lock = setup(&[Outcome::Available("MISTERSTATION 0.2.0".to_owned())]);
    start_with(Some(PLAN));
    fire();
    assert_eq!(
        finish(),
        ["\u{F019}  UPDATE AVAILABLE: MISTERSTATION 0.2.0"]
    );
    // Batocera: no more checks once an update is found
    assert_eq!(timer(), None);
    assert!(!network_watched());
    set_enabled(true);
    assert_eq!(timer(), None);
    stop();
}

#[test]
fn the_check_never_blocks_and_its_thread_ends() {
    let _lock = setup(&[Outcome::Available("43.2".to_owned())]);
    let plan = Plan {
        check: blocking,
        ..PLAN
    };
    start_with(Some(plan));
    let started = Instant::now();
    fire();
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "the UI thread does not wait for the check"
    );
    assert!(running());
    // a second expiry while it runs starts nothing more
    on_timer(false);
    let handle_finished = with_state(|s| s.thread.as_ref().map(JoinHandle::is_finished))
        .flatten()
        .expect("a check thread");
    assert!(!handle_finished);
    // turned off meanwhile: its result is dropped
    system_conf::set_bool(SETTING, false);
    {
        let (lock, cv) = &GATE;
        *lock.lock().unwrap_or_else(PoisonError::into_inner) = true;
        cv.notify_all();
    }
    assert!(finish().is_empty(), "no notice once turned off");
    assert!(!running(), "the thread ended and was joined");
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(
        *THREADS.lock().unwrap_or_else(PoisonError::into_inner),
        [THREAD_NAME],
        "on its own thread"
    );
    assert_eq!(timer(), None);
    stop();
}

#[test]
fn a_check_the_user_started_skips_the_scheduled_one() {
    let _lock = setup(&[]);
    BUSY.store(true, Ordering::SeqCst);
    start_with(Some(PLAN));
    fire();
    assert!(!running());
    assert_eq!(CALLS.load(Ordering::SeqCst), 0);
    let delay = timer().expect("the next check is scheduled");
    assert!(delay > INTERVAL.saturating_sub(Duration::from_secs(5)));
    stop();
}

#[test]
fn the_notice_is_batoceras() {
    let _lock = setup(&[]);
    assert_eq!(notice("43.2"), "\u{F019}  UPDATE AVAILABLE: 43.2");
}

/// A Batocera installation: `canupdate`'s lines, the script not run
/// without an address.
#[test]
fn batocera_check_uses_canupdate() {
    use crate::app::api_system::runner as fake_runner;
    let _lock = setup(&[]);
    fake_runner::set_output("batocera-config canupdate", &["43.2"], 0);
    let connected = crate::core::components::system_status::ip_address_connected();
    let outcome = check_batocera(&AtomicBool::new(false));
    if connected {
        assert_eq!(outcome, Outcome::Available("43.2".to_owned()));
        fake_runner::set_output("batocera-config canupdate", &[], 1);
        assert_eq!(check_batocera(&AtomicBool::new(false)), Outcome::UpToDate);
    } else {
        assert_eq!(outcome, Outcome::Offline);
    }
}
