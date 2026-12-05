//! The supervisor with a fake driver (`fake`, the test binary run again):
//! start, subscription, status and mode, stop, restart, the end of its
//! standard input, a missing program, the system's driver; and the pure
//! parts (the program found, the command line, the socket's folder).

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::supervisor;
use super::*;
use crate::test_support::{TempHome, WAIT, wait_until};

use fake::{plan as fake_plan, scenario};

/// The pids of the fake's runs.
fn runs(dir: &Path) -> Vec<i32> {
    std::fs::read_to_string(dir.join("sinden/fake-runs"))
        .unwrap_or_default()
        .lines()
        .map(|l| l.parse().unwrap())
        .collect()
}

/// Whether process `pid` exists (a zombie does: it was not reaped).
fn exists(pid: i32) -> bool {
    rustix::process::Pid::from_raw(pid)
        .is_some_and(|p| rustix::process::test_kill_process(p).is_ok())
}

/// The mode the driver reports for `player`'s gun.
fn gun_mode(player: u8) -> Option<String> {
    guns().into_iter().find(|g| g.player == player)?.mode
}

/// The USB device the driver reports for `player`'s gun.
fn gun_device(player: u8) -> Option<PathBuf> {
    guns().into_iter().find(|g| g.player == player)?.device
}

fn running() -> bool {
    matches!(phase(), Phase::Running { .. })
}

fn wait_for(what: &str, done: impl FnMut() -> bool) {
    assert!(wait_until(WAIT, done), "timed out waiting for {what}");
}

/// A Sinden's USB device under `dir` (canonical, as the gun manager
/// names it).
fn device(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join("devices").join(name);
    std::fs::create_dir_all(&path).unwrap();
    std::fs::canonicalize(path).unwrap()
}

#[test]
fn the_configuration_is_under_the_es_folder() {
    let home = TempHome::new();
    assert_eq!(config_path(), home.es_dir().join("sinden/sinden.config"));
    assert!(!ever_seen());
    std::fs::create_dir_all(home.es_dir().join("sinden")).unwrap();
    assert!(ever_seen());
}

#[test]
fn the_program_is_found_by_env_setting_mister_then_path() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let path = Some(OsString::from(format!("/nonexistent:{}", bin.display())));
    // not in PATH
    assert_eq!(program(None, "", false, path.clone()), None);
    // a file that cannot be run is not the program
    std::fs::write(bin.join(PROGRAM_NAME), "").unwrap();
    assert_eq!(program(None, "", false, path.clone()), None);
    crate::test_support::write_by_child(bin.join(PROGRAM_NAME), "#!/bin/sh\n", 0o755);
    assert_eq!(
        program(None, "", false, path.clone()),
        Some(bin.join(PROGRAM_NAME))
    );
    // a MiSTer: next to MiSTerStation, whatever PATH has
    assert_eq!(
        program(None, "", true, path.clone()),
        Some(PathBuf::from(MISTER_PROGRAM))
    );
    // the setting, then the environment, first
    assert_eq!(
        program(None, "/opt/d", true, path.clone()),
        Some(PathBuf::from("/opt/d"))
    );
    assert_eq!(
        program(Some("/dev/d".into()), "/opt/d", true, path.clone()),
        Some(PathBuf::from("/dev/d"))
    );
    assert_eq!(
        program(Some("".into()), "", false, path),
        Some(bin.join(PROGRAM_NAME))
    );
}

#[test]
fn the_command_line_forces_the_joystick_mode() {
    let args = supervisor::arguments(
        Path::new("/home/x/sinden.config"),
        Path::new("/run/misterstation/sinden-driver.sock"),
        &forced_keys(),
    );
    assert_eq!(
        args,
        [
            "service",
            "run",
            "--config",
            "/home/x/sinden.config",
            "--socket",
            "/run/misterstation/sinden-driver.sock",
            "--set",
            "Joystick=1",
            "--exit-on-stdin-eof"
        ]
        .map(OsString::from)
    );
}

#[test]
fn the_socket_is_in_a_private_folder_on_a_tmpfs() {
    assert_eq!(
        socket_dirs(Some("/run/user/1000".into()), |_| true),
        [
            PathBuf::from("/run/user/1000/misterstation"),
            PathBuf::from("/run/misterstation"),
            PathBuf::from("/tmp/misterstation"),
        ]
    );
    // MiSTer Linux: no runtime folder, /run a tmpfs or not
    assert_eq!(
        socket_dirs(None, |_| false),
        [PathBuf::from("/tmp/misterstation")]
    );
    assert_eq!(socket_dirs(Some("relative".into()), |_| true).len(), 2);

    let dir = tempfile::tempdir().unwrap();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    // made 0700; an existing folder of this user's made private
    let new = dir.path().join("new");
    assert_eq!(
        supervisor::private_dir(std::slice::from_ref(&new)).unwrap(),
        new
    );
    assert_eq!(mode(&new), 0o700);
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        supervisor::private_dir(std::slice::from_ref(&new)).unwrap(),
        new
    );
    assert_eq!(mode(&new), 0o700);
    // a link is refused, the next folder taken
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&new, &link).unwrap();
    let other = dir.path().join("other");
    assert_eq!(
        supervisor::private_dir(&[link.clone(), other.clone()]).unwrap(),
        other
    );
    assert!(supervisor::private_dir(&[link]).is_err());
}

#[test]
fn nothing_runs_while_no_sinden_is_plugged() {
    reset();
    set_test_plan(None);
    sync(&[]);
    assert_eq!(starts(), 0);
    assert_eq!(phase(), Phase::Idle);
    assert!(with(|s| s.shared.is_none()));
    assert!(get_config().is_none());
    assert!(!set_config(Vec::new(), |_| {}));
}

#[test]
fn the_driver_runs_while_a_sinden_is_plugged() {
    reset();
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (device(dir.path(), "a"), device(dir.path(), "b"));
    scenario(
        dir.path(),
        &format!("guns=1:{}:joystick,2:{}:mouse\n", a.display(), b.display()),
    );
    set_test_plan(Some(fake_plan(dir.path())));

    sync(std::slice::from_ref(&a));
    wait_for("the driver", || running() && guns().len() == 2);
    assert_eq!(phase(), Phase::Running { system: false });
    // each gun's USB device; the joystick mode forced over the file's
    // (player 2's file says mouse)
    assert_eq!(gun_device(1).as_deref(), Some(a.as_path()));
    assert_eq!(gun_device(2).as_deref(), Some(b.as_path()));
    assert_eq!(gun_mode(1).as_deref(), Some("joystick"));
    assert_eq!(gun_mode(2).as_deref(), Some("joystick"));
    let pid = runs(dir.path())[0];
    assert!(exists(pid));
    // its socket in the private folder, nobody else's
    let socket = dir.path().join("run").join(supervisor::SOCKET_NAME);
    assert!(socket.exists());

    // a second gun: the driver follows it itself, not started again
    sync(&[a.clone(), b.clone()]);
    assert!(supervising());
    assert_eq!(starts(), 1);

    // a state change reaches the status
    protocol::call(
        &socket,
        "fake_state",
        Some(r#"{"player":2,"state":"aimed_away"}"#),
        Duration::from_secs(5),
    )
    .unwrap();
    wait_for("the state", || {
        guns()
            .iter()
            .any(|g| g.player == 2 && g.state == "aimed_away")
    });

    // the last gun goes: stopped (SIGTERM) and reaped
    sync(&[]);
    wait_for("the stop", || !exists(pid));
    wait_for("the thread", || phase() == Phase::Idle);
    assert!(guns().is_empty());
    assert_eq!(runs(dir.path()).len(), 1);
    reset();
}

#[test]
fn a_driver_that_stops_is_restarted() {
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    scenario(dir.path(), &format!("guns=1:{}:joystick\n", a.display()));
    set_test_plan(Some(fake_plan(dir.path())));
    sync(std::slice::from_ref(&a));
    wait_for("the driver", || running() && !guns().is_empty());
    let socket = dir.path().join("run").join(supervisor::SOCKET_NAME);
    let _ = protocol::call(&socket, "fake_exit", None, Duration::from_secs(5));
    wait_for("the restart", || {
        runs(dir.path()).len() == 2 && running() && !guns().is_empty()
    });
    let first = runs(dir.path())[0];
    // the first one reaped, no zombie
    assert!(!exists(first));
    assert_eq!(gun_device(1).as_deref(), Some(a.as_path()));
    shutdown();
    assert!(runs(dir.path()).iter().all(|&p| !exists(p)));
    reset();
}

#[test]
fn a_driver_that_keeps_failing_is_given_up_until_a_new_sinden() {
    reset();
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (device(dir.path(), "a"), device(dir.path(), "b"));
    scenario(dir.path(), "exit-at-once\n");
    set_test_plan(Some(fake_plan(dir.path())));
    sync(std::slice::from_ref(&a));
    // the first run, then two restarts (20 ms, 40 ms later)
    wait_for("giving up", || phase() == Phase::Failed);
    assert_eq!(runs(dir.path()).len(), 3);
    assert!(runs(dir.path()).iter().all(|&p| !exists(p)));
    // the supervisor's thread ends just after it publishes the phase
    wait_for("the supervisor's end", || !supervising());
    // the same guns: not started again
    sync(std::slice::from_ref(&a));
    assert_eq!(starts(), 1);
    // a new Sinden: tried again
    sync(&[a, b]);
    assert_eq!(starts(), 2);
    wait_for("giving up again", || {
        phase() == Phase::Failed && !supervising()
    });
    assert_eq!(runs(dir.path()).len(), 6);
    reset();
}

#[test]
fn a_missing_program_is_said_once_and_the_gun_stays_a_pointer() {
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    let mut plan = fake_plan(dir.path());
    plan.program = Some(dir.path().join("no-such-driver"));
    plan.command = supervisor::plain_command;
    set_test_plan(Some(plan.clone()));
    sync(std::slice::from_ref(&a));
    wait_for("the end", || {
        phase() == Phase::NotInstalled && !supervising()
    });
    assert!(guns().is_empty());
    assert!(get_config().is_none());
    // not tried again for the same gun
    sync(std::slice::from_ref(&a));
    assert_eq!(starts(), 1);
    // none found in PATH: the same
    reset();
    plan.program = None;
    set_test_plan(Some(plan));
    sync(std::slice::from_ref(&a));
    wait_for("the end", || {
        phase() == Phase::NotInstalled && !supervising()
    });
    reset();
}

#[test]
fn a_stubborn_driver_is_killed_and_reaped() {
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    scenario(
        dir.path(),
        &format!("ignore-term\nguns=1:{}:mouse\n", a.display()),
    );
    let mut plan = fake_plan(dir.path());
    plan.timing.stop_wait = Duration::from_millis(300);
    set_test_plan(Some(plan));
    sync(std::slice::from_ref(&a));
    wait_for("the driver", || running() && !guns().is_empty());
    let pid = runs(dir.path())[0];
    let start = Instant::now();
    shutdown();
    // SIGTERM ignored: SIGKILL once the bound passed, then reaped
    assert!(!exists(pid));
    assert!(start.elapsed() < Duration::from_secs(5));
    reset();
}

#[test]
fn the_driver_stops_when_its_standard_input_ends() {
    // what happens when MiSTerStation goes without stopping it (a crash)
    let dir = tempfile::tempdir().unwrap();
    let plan = fake_plan(dir.path());
    let socket_dir = supervisor::private_dir(&plan.socket_dirs).unwrap();
    let args = supervisor::arguments(
        &plan.config,
        &socket_dir.join(supervisor::SOCKET_NAME),
        &plan.set,
    );
    assert_eq!(args.last().unwrap(), "--exit-on-stdin-eof");
    let mut child = fake::command(&fake::program(), &args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    wait_for("the run", || runs(dir.path()).len() == 1);
    drop(child.stdin.take());
    let mut status = None;
    wait_for("the end", || {
        status = child.try_wait().unwrap();
        status.is_some()
    });
    assert!(status.unwrap().success());
}

#[test]
fn the_system_s_driver_is_used_when_it_answers() {
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    // "the system's service": a fake of its own, at the plan's system
    // socket
    let system = dir.path().join("system");
    scenario(&system, &format!("guns=1:{}:joystick\n", a.display()));
    let system_socket = dir.path().join("system.sock");
    let mut service = fake::command(
        &fake::program(),
        &supervisor::arguments(&system.join("sinden/sinden.config"), &system_socket, &[]),
    )
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .spawn()
    .unwrap();
    wait_for("the service", || {
        protocol::answers_version(&system_socket, Duration::from_secs(1))
    });

    set_test_plan(Some(fake_plan(dir.path())));
    sync(std::slice::from_ref(&a));
    wait_for("the service's guns", || {
        phase() == Phase::Running { system: true } && !guns().is_empty()
    });
    assert_eq!(gun_mode(1).as_deref(), Some("joystick"));
    // no driver of MiSTerStation's
    assert!(runs(dir.path()).is_empty());
    // the configuration goes to the service
    assert_eq!(
        get_config().unwrap().path,
        system.join("sinden/sinden.config").to_str().unwrap()
    );
    // stopping MiSTerStation's side leaves the service running
    sync(&[]);
    wait_for("the thread", || phase() == Phase::Idle);
    assert_eq!(service.try_wait().unwrap(), None);
    drop(service.stdin.take());
    service.wait().unwrap();
    reset();
}

#[test]
fn the_configuration_is_read_and_changed_through_the_driver() {
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    scenario(dir.path(), &format!("guns=1:{}:joystick\n", a.display()));
    set_test_plan(Some(fake_plan(dir.path())));
    sync(std::slice::from_ref(&a));
    wait_for("the driver", || running() && !guns().is_empty());
    let config = get_config().unwrap();
    assert_eq!(
        config.path,
        dir.path().join("sinden/sinden.config").to_str().unwrap()
    );
    // `--set Joystick=1`
    assert_eq!(config.get("Joystick"), Some("1"));
    assert_eq!(config.get("CameraContrast"), Some("50"));

    let (tx, rx) = std::sync::mpsc::channel();
    assert!(set_config(
        vec![("CameraContrast".into(), "60".into())],
        move |r| tx
            .send(r.map(|c| c.get("CameraContrast").map(str::to_owned)))
            .unwrap(),
    ));
    let changed = rx.recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(changed.as_deref(), Some("60"));
    // the mode cannot be changed: the driver refuses
    let (tx, rx) = std::sync::mpsc::channel();
    assert!(set_config(
        vec![("JoystickP2".into(), "0".into())],
        move |r| tx.send(r.is_err()).unwrap()
    ));
    assert!(rx.recv_timeout(WAIT).unwrap());
    assert_eq!(get_config().unwrap().get("Joystick"), Some("1"));
    assert_eq!(gun_mode(1).as_deref(), Some("joystick"));
    reset();
}

#[test]
fn the_driver_s_log_reaches_misterstation_s() {
    let home = TempHome::new();
    crate::core::log::open();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    scenario(dir.path(), &format!("guns=1:{}:joystick\n", a.display()));
    set_test_plan(Some(fake_plan(dir.path())));
    sync(std::slice::from_ref(&a));
    wait_for("the driver", || running() && !guns().is_empty());
    shutdown();
    crate::core::log::flush();
    let log = std::fs::read_to_string(home.es_dir().join("es_log.txt")).unwrap();
    crate::core::log::close();
    // its own records, its arguments among them
    assert!(
        log.contains("lvl2: \tstarted: service run --config ")
            && log.contains("--set Joystick=1 --exit-on-stdin-eof"),
        "{log}"
    );
    // a line of another form, as a warning; another target's, dropped
    assert!(log.contains("lvl1: \ta line of another form"), "{log}");
    assert!(!log.contains("not MiSTerStation's"), "{log}");
    // MiSTerStation's own lines about it
    assert!(log.contains("Sinden gun 1: joystick mode"), "{log}");
    assert!(log.contains("Sinden driver: started "), "{log}");
    // the stop said, the driver's end too
    assert!(log.contains("lvl2: \tSinden driver: stopped\n"), "{log}");
    assert!(log.contains("Sinden driver: ended ("), "{log}");
    reset();
}

// ---------------------------------------------------------------------------
// A Sinden without its driver: disabled (the owner's decision of 2026-11-27)
// ---------------------------------------------------------------------------

/// Runs what other threads posted to the UI thread (the gun manager's
/// rescans, the end of a download); the toasts that queued.
fn run_posted() -> Vec<String> {
    let Some(mut posted) = crate::core::window::take_posted() else {
        return Vec::new();
    };
    crate::core::window::process_posted_functions(&mut posted);
    // the messages queued by the functions, shown by the next update
    let mut more = crate::core::window::take_posted();
    more.iter_mut()
        .flat_map(|p| std::mem::take(&mut p.messages))
        .chain(std::mem::take(&mut posted.messages))
        .map(|(m, _)| m)
        .collect()
}

/// Runs what was posted to the UI thread; whether something was.
fn posted() -> bool {
    match crate::core::window::take_posted() {
        Some(mut posted) => {
            crate::core::window::process_posted_functions(&mut posted);
            true
        }
        None => false,
    }
}

/// The log's text so far.
fn logged(home: &TempHome) -> String {
    crate::core::log::flush();
    std::fs::read_to_string(home.es_dir().join("es_log.txt")).unwrap_or_default()
}

/// The fake's plan with a program that is not there yet (a link to the
/// test binary once it is, see [`put_program`]).
fn plan_without_program(dir: &Path) -> (supervisor::Plan, PathBuf) {
    let program = dir.join("bin/sinden-driver");
    let mut plan = fake_plan(dir);
    plan.program = Some(program.clone());
    (plan, program)
}

/// What a MiSTer's installer does, in the tests: the program appears (a
/// link to the test binary).
fn put_program(program: &Path) {
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(fake::program(), program).unwrap();
}

thread_local! {
    /// The jobs asked: the program, and what ends them.
    static DOWNLOADS: std::cell::RefCell<Vec<(PathBuf, Done)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Whether the camera's modules are in.
    static CAMERA: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

fn camera_ready() -> bool {
    CAMERA.with(std::cell::Cell::get)
}

/// A provisioning taking the job: it ends when the test says
/// ([`finish_download`]).
fn slow_run(program: &Path, done: Done) -> bool {
    DOWNLOADS.with_borrow_mut(|d| d.push((program.to_owned(), done)));
    true
}

/// A provisioning for a program it does not handle.
fn declining_run(_: &Path, _: Done) -> bool {
    false
}

fn slow_provision() -> Provision {
    Provision {
        camera_ready,
        run: slow_run,
    }
}

fn downloads() -> usize {
    DOWNLOADS.with_borrow(Vec::len)
}

/// Ends the oldest job: what it did, or why not. A program downloaded
/// appears, modules loaded make the camera ready.
fn finish_download(result: Result<Provided, Failed>) {
    let (program, done) = DOWNLOADS.with_borrow_mut(|d| d.remove(0));
    if let Ok(provided) = &result {
        if provided.driver_installed {
            put_program(&program);
        }
        if provided.modules_loaded {
            CAMERA.with(|c| c.set(true));
        }
    }
    done(result);
}

const BOTH: Provided = Provided {
    driver_installed: true,
    modules_loaded: true,
};

fn count(log: &str, text: &str) -> usize {
    log.matches(text).count()
}

#[test]
fn a_missing_program_disables_the_sinden_with_one_warning() {
    let home = TempHome::new();
    crate::core::log::open();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (device(dir.path(), "a"), device(dir.path(), "b"));
    let (plan, program) = plan_without_program(dir.path());
    set_test_plan(Some(plan));

    assert!(sync(std::slice::from_ref(&a)));
    // decided on the UI thread, with two stats: no thread, nothing run
    assert_eq!(phase(), Phase::NotInstalled);
    assert!(!supervising());
    assert!(!serves(&a));
    assert!(runs(dir.path()).is_empty());
    // the folder marking a Sinden seen is made all the same: the updater
    // installs the driver
    assert!(ever_seen_in(dir.path()));
    // the scans that follow (hotplug, return from a game) look again at
    // nothing and say nothing
    for _ in 0..3 {
        assert!(!sync(std::slice::from_ref(&a)));
    }
    assert_eq!(starts(), 1);
    // a second Sinden is a new plug: said again, once
    assert!(sync(&[a.clone(), b]));
    assert_eq!(starts(), 2);
    let text = logged(&home);
    let said = format!(
        "Sinden driver: program not found at {}, the Sinden is disabled",
        program.display()
    );
    assert_eq!(count(&text, &said), 2, "{text}");
    // nothing polls: no thread, no timer, nothing posted
    assert!(!posted());

    // unplugged: idle; plugged again: tried again (the program may be there)
    sync(&[]);
    assert_eq!(phase(), Phase::Idle);
    assert!(!serves(&a));
    put_program(&program);
    sync(std::slice::from_ref(&a));
    assert!(serves(&a));
    wait_for("the driver", running);
    crate::core::log::close();
    reset();
}

/// Whether the plan's configuration folder (what [`ever_seen`] looks for)
/// exists under `dir`.
fn ever_seen_in(dir: &Path) -> bool {
    dir.join("sinden").is_dir()
}

#[test]
fn no_program_in_path_is_said_as_such() {
    let home = TempHome::new();
    crate::core::log::open();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    let mut plan = fake_plan(dir.path());
    plan.program = None;
    set_test_plan(Some(plan));
    sync(std::slice::from_ref(&a));
    assert_eq!(phase(), Phase::NotInstalled);
    assert!(!serves(&a));
    let text = logged(&home);
    assert_eq!(
        count(
            &text,
            "Sinden driver: no sinden-driver program found in PATH, the Sinden is disabled"
        ),
        1,
        "{text}"
    );
    crate::core::log::close();
    reset();
}

#[test]
fn a_program_that_cannot_run_disables_the_sinden() {
    let home = TempHome::new();
    crate::core::log::open();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    let (plan, program) = plan_without_program(dir.path());
    // there, but not executable
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(&program, "").unwrap();
    set_test_plan(Some(plan));
    sync(std::slice::from_ref(&a));
    assert_eq!(phase(), Phase::NotInstalled);
    assert!(!serves(&a));
    let text = logged(&home);
    assert_eq!(
        count(&text, ": not executable, the Sinden is disabled"),
        1,
        "{text}"
    );
    crate::core::log::close();
    reset();
}

#[test]
fn a_driver_that_kept_failing_disables_the_sinden_until_a_new_plug() {
    let home = TempHome::new();
    crate::core::log::open();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (device(dir.path(), "a"), device(dir.path(), "b"));
    scenario(dir.path(), "exit-at-once\n");
    set_test_plan(Some(fake_plan(dir.path())));
    sync(std::slice::from_ref(&a));
    // starting: counted as active
    assert!(serves(&a));
    wait_for("giving up", || phase() == Phase::Failed);
    assert!(!serves(&a));
    // the gun manager is told to scan again, and finds it disabled
    wait_for("the rescan", posted);
    // the same plug: not tried again, not said again
    sync(std::slice::from_ref(&a));
    assert_eq!(starts(), 1);
    // (the log is the process's: other tests write to it, a lower bound)
    let text = logged(&home);
    assert!(
        count(
            &text,
            "Sinden driver: gave up after 3 failures in a row, the Sinden is disabled until it is plugged again"
        ) >= 1,
        "{text}"
    );
    // a new plug: tried again
    sync(&[a.clone(), b]);
    assert_eq!(starts(), 2);
    wait_for("giving up again", || {
        phase() == Phase::Failed && !supervising()
    });
    assert!(!serves(&a));
    crate::core::log::close();
    reset();
}

#[test]
fn a_gun_whose_driver_stopped_is_disabled_alone() {
    let home = TempHome::new();
    crate::core::log::open();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (device(dir.path(), "a"), device(dir.path(), "b"));
    scenario(
        dir.path(),
        &format!(
            "guns=1:{}:joystick,2:{}:joystick\n",
            a.display(),
            b.display()
        ),
    );
    set_test_plan(Some(fake_plan(dir.path())));
    sync(&[a.clone(), b.clone()]);
    wait_for("the driver", || running() && guns().len() == 2);
    assert!(serves(&a) && serves(&b));
    let _ = posted();
    let socket = dir.path().join("run").join(supervisor::SOCKET_NAME);

    // the camera cannot be opened: the driver keeps running, the gun's
    // own driver stops with its reason
    protocol::call(
        &socket,
        "fake_state",
        Some(r#"{"player":2,"state":"stopped","error":"cannot open the camera /dev/video1"}"#),
        Duration::from_secs(5),
    )
    .unwrap();
    wait_for("the status", || !serves(&b));
    assert!(serves(&a));
    // the gun manager is told to scan again
    wait_for("the rescan", posted);
    // said once, with the driver's reason
    let text = logged(&home);
    assert_eq!(
        count(
            &text,
            "Sinden gun 2: its driver stopped (cannot open the camera /dev/video1), the Sinden is disabled"
        ),
        1,
        "{text}"
    );
    // the driver starts it again: served again, and listed again
    protocol::call(
        &socket,
        "fake_state",
        Some(r#"{"player":2,"state":"starting"}"#),
        Duration::from_secs(5),
    )
    .unwrap();
    wait_for("the status", || serves(&b));
    wait_for("the rescan", posted);
    crate::core::log::close();
    reset();
}

#[test]
fn the_program_appearing_later_enables_the_sinden_without_a_restart() {
    let _lock = crate::core::test_lock::lock();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    let (plan, program) = plan_without_program(dir.path());
    set_test_plan(Some(plan));
    sync(std::slice::from_ref(&a));
    assert!(!serves(&a));
    // a scan alone does not look again
    sync(std::slice::from_ref(&a));
    assert_eq!(starts(), 1);
    // the updater installed it (`restart`): the driver starts, the gun
    // manager is asked to list the gun
    put_program(&program);
    restart();
    assert!(serves(&a));
    assert!(posted());
    wait_for("the driver", running);
    shutdown();
    reset();
}

#[test]
fn a_missing_program_is_downloaded_once_per_plug_then_the_driver_starts() {
    let _lock = crate::core::test_lock::lock();
    let home = TempHome::new();
    crate::core::log::open();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    let (plan, program) = plan_without_program(dir.path());
    scenario(dir.path(), &format!("guns=1:{}:joystick\n", a.display()));
    set_test_plan(Some(plan));
    set_provision(Some(slow_provision()));
    CAMERA.with(|c| c.set(false));
    // the log is the process's, other tests write to it: lines with this
    // test's path only
    let here = program.display().to_string();

    sync(std::slice::from_ref(&a));
    // the UI thread did not wait: disabled while it downloads
    assert_eq!(downloads(), 1);
    assert_eq!(phase(), Phase::Installing);
    assert!(!serves(&a));
    assert!(!supervising());
    // the scans meanwhile do not ask again
    sync(std::slice::from_ref(&a));
    sync(&[a.clone(), device(dir.path(), "b")]);
    sync(std::slice::from_ref(&a));
    assert_eq!(downloads(), 1);

    finish_download(Ok(BOTH));
    let toasts = run_posted();
    // the driver starts, the Sinden is active without a restart
    assert!(serves(&a));
    wait_for("the driver", || running() && !guns().is_empty());
    let text = logged(&home);
    assert_eq!(
        count(
            &text,
            &format!("program not found at {here}, downloading it")
        ),
        1,
        "{text}"
    );
    // (the log is the process's: other tests write to it, a lower bound)
    assert!(
        count(&text, "Sinden: ready (driver downloaded: true") >= 1,
        "{text}"
    );
    // no warning at all
    assert_eq!(
        count(&text, &format!("{here} and its download")),
        0,
        "{text}"
    );
    assert_eq!(
        count(&text, &format!("{here}, the Sinden is disabled")),
        0,
        "{text}"
    );
    assert_eq!(
        toasts,
        [
            "SINDEN LIGHTGUN: DRIVER INSTALLED",
            "SINDEN LIGHTGUN: CAMERA DRIVER LOADED"
        ]
    );
    // nothing more asked
    sync(std::slice::from_ref(&a));
    assert_eq!(downloads(), 0);
    crate::core::log::close();
    shutdown();
    reset();
}

#[test]
fn a_failed_download_disables_the_sinden_and_is_not_tried_again_in_the_plug() {
    let _lock = crate::core::test_lock::lock();
    let home = TempHome::new();
    crate::core::log::open();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    let (plan, program) = plan_without_program(dir.path());
    set_test_plan(Some(plan));
    set_provision(Some(slow_provision()));

    sync(std::slice::from_ref(&a));
    assert_eq!(downloads(), 1);
    finish_download(Err(Failed::Driver("driver.lock: Bad hash on x".to_owned())));
    // no popup for a failure
    assert!(run_posted().is_empty());
    assert_eq!(phase(), Phase::NotInstalled);
    assert!(!serves(&a));
    assert!(!supervising());
    let text = logged(&home);
    let said = format!(
        "Sinden driver: program not found at {} and its download failed: driver.lock: Bad hash on x, the Sinden is disabled",
        program.display()
    );
    assert_eq!(count(&text, &said), 1, "{text}");
    // the scans that follow: not again (no loop, no timer)
    for _ in 0..3 {
        sync(std::slice::from_ref(&a));
    }
    assert_eq!(downloads(), 0);
    assert!(!posted());
    // a replug: tried again, once
    sync(&[]);
    sync(std::slice::from_ref(&a));
    assert_eq!(downloads(), 1);
    // the second one ends, with no network: still disabled, one more line
    finish_download(Err(Failed::Driver("no network".to_owned())));
    assert!(run_posted().is_empty());
    assert!(!serves(&a));
    let text = logged(&home);
    let here = format!("{}, the Sinden is disabled", program.display());
    // the first one said it with its reason, the second one too
    assert_eq!(count(&text, &here), 0, "{text}");
    assert_eq!(
        count(
            &text,
            &format!(
                "program not found at {} and its download failed",
                program.display()
            )
        ),
        2,
        "{text}"
    );
    crate::core::log::close();
    reset();
}

#[test]
fn a_download_that_ends_after_the_unplug_changes_nothing() {
    let _lock = crate::core::test_lock::lock();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    let (plan, _) = plan_without_program(dir.path());
    set_test_plan(Some(plan));
    set_provision(Some(slow_provision()));
    CAMERA.with(|c| c.set(false));
    sync(std::slice::from_ref(&a));
    assert_eq!(phase(), Phase::Installing);
    sync(&[]);
    assert_eq!(phase(), Phase::Idle);
    finish_download(Ok(BOTH));
    run_posted();
    // nothing started for a gun that is gone
    assert_eq!(phase(), Phase::Idle);
    assert!(!supervising());
    assert_eq!(starts(), 1);
    reset();
}

#[test]
fn a_program_the_installer_does_not_handle_is_only_disabled() {
    let home = TempHome::new();
    crate::core::log::open();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    let (plan, program) = plan_without_program(dir.path());
    set_test_plan(Some(plan));
    set_provision(Some(Provision {
        camera_ready,
        run: declining_run,
    }));
    sync(std::slice::from_ref(&a));
    assert_eq!(phase(), Phase::NotInstalled);
    assert!(!serves(&a));
    let text = logged(&home);
    let here = program.display().to_string();
    assert_eq!(
        count(&text, &format!("{here}, the Sinden is disabled")),
        1,
        "{text}"
    );
    assert_eq!(count(&text, &format!("{here}, downloading")), 0, "{text}");
    crate::core::log::close();
    reset();
}

#[test]
fn the_system_s_service_serves_a_sinden_without_a_program() {
    // a desktop with the sinden-ui package: no program of ours is needed
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    let system = dir.path().join("system");
    scenario(&system, &format!("guns=1:{}:joystick\n", a.display()));
    let system_socket = dir.path().join("system.sock");
    let mut service = fake::command(
        &fake::program(),
        &supervisor::arguments(&system.join("sinden/sinden.config"), &system_socket, &[]),
    )
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .spawn()
    .unwrap();
    wait_for("the service", || {
        protocol::answers_version(&system_socket, Duration::from_secs(1))
    });
    let (plan, _) = plan_without_program(dir.path());
    set_test_plan(Some(plan));
    sync(std::slice::from_ref(&a));
    wait_for("the service's guns", || {
        phase() == Phase::Running { system: true } && !guns().is_empty()
    });
    assert!(serves(&a));
    sync(&[]);
    wait_for("the thread", || phase() == Phase::Idle);
    drop(service.stdin.take());
    service.wait().unwrap();
    reset();
}

#[test]
fn with_both_there_nothing_is_fetched_and_the_driver_starts() {
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    scenario(dir.path(), &format!("guns=1:{}:joystick\n", a.display()));
    set_test_plan(Some(fake_plan(dir.path())));
    set_provision(Some(slow_provision()));
    CAMERA.with(|c| c.set(true));
    sync(std::slice::from_ref(&a));
    assert_eq!(downloads(), 0);
    assert!(serves(&a));
    wait_for("the driver", || running() && !guns().is_empty());
    shutdown();
    reset();
}

#[test]
fn missing_camera_modules_are_fetched_once_per_plug_before_the_driver_starts() {
    let _lock = crate::core::test_lock::lock();
    let home = TempHome::new();
    crate::core::log::open();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    scenario(dir.path(), &format!("guns=1:{}:joystick\n", a.display()));
    set_test_plan(Some(fake_plan(dir.path())));
    set_provision(Some(slow_provision()));
    CAMERA.with(|c| c.set(false));

    // the driver is there, the modules are not: disabled meanwhile, the
    // driver not started (it would find no camera)
    sync(std::slice::from_ref(&a));
    assert_eq!(downloads(), 1);
    assert_eq!(phase(), Phase::Installing);
    assert!(!serves(&a) && !supervising());
    for _ in 0..3 {
        sync(std::slice::from_ref(&a));
    }
    assert_eq!(downloads(), 1);

    finish_download(Ok(Provided {
        driver_installed: false,
        modules_loaded: true,
    }));
    // a toast for the modules, none for a driver that was there
    assert_eq!(run_posted(), ["SINDEN LIGHTGUN: CAMERA DRIVER LOADED"]);
    assert!(serves(&a));
    wait_for("the driver", || running() && !guns().is_empty());
    let text = logged(&home);
    assert!(
        count(
            &text,
            "Sinden: the camera's modules are not loaded, getting them"
        ) >= 1,
        "{text}"
    );
    crate::core::log::close();
    shutdown();
    reset();
}

#[test]
fn camera_modules_that_cannot_be_had_disable_the_sinden_and_a_replug_tries_again() {
    let _lock = crate::core::test_lock::lock();
    let home = TempHome::new();
    crate::core::log::open();
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    set_test_plan(Some(fake_plan(dir.path())));
    set_provision(Some(slow_provision()));
    CAMERA.with(|c| c.set(false));
    let why = format!(
        "no camera modules for kernel k-{}, and their download failed: no network",
        dir.path().display()
    );

    sync(std::slice::from_ref(&a));
    finish_download(Err(Failed::Camera(why.clone())));
    // no popup, no driver
    assert!(run_posted().is_empty());
    assert_eq!(phase(), Phase::NotInstalled);
    assert!(!serves(&a) && !supervising());
    assert!(runs(dir.path()).is_empty());
    let text = logged(&home);
    assert_eq!(
        count(&text, &format!("Sinden: {why}, the Sinden is disabled")),
        1,
        "{text}"
    );
    // the scans that follow: no second attempt in this plug
    for _ in 0..3 {
        sync(std::slice::from_ref(&a));
    }
    assert_eq!(downloads(), 0);
    assert!(!posted());
    // a replug tries again
    sync(&[]);
    sync(std::slice::from_ref(&a));
    assert_eq!(downloads(), 1);
    finish_download(Err(Failed::Camera(why.clone())));
    let _ = run_posted();
    let text = logged(&home);
    assert_eq!(
        count(&text, &format!("Sinden: {why}, the Sinden is disabled")),
        2,
        "{text}"
    );
    crate::core::log::close();
    reset();
}

#[test]
fn the_system_s_service_needs_no_camera_modules_of_ours() {
    reset();
    let dir = tempfile::tempdir().unwrap();
    let a = device(dir.path(), "a");
    let system = dir.path().join("system");
    scenario(&system, &format!("guns=1:{}:joystick\n", a.display()));
    let system_socket = dir.path().join("system.sock");
    let mut service = fake::command(
        &fake::program(),
        &supervisor::arguments(&system.join("sinden/sinden.config"), &system_socket, &[]),
    )
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .spawn()
    .unwrap();
    wait_for("the service", || {
        protocol::answers_version(&system_socket, Duration::from_secs(1))
    });
    set_test_plan(Some(fake_plan(dir.path())));
    set_provision(Some(slow_provision()));
    CAMERA.with(|c| c.set(false));
    sync(std::slice::from_ref(&a));
    wait_for("the service's guns", || {
        phase() == Phase::Running { system: true } && !guns().is_empty()
    });
    assert_eq!(downloads(), 0);
    sync(&[]);
    wait_for("the thread", || phase() == Phase::Idle);
    drop(service.stdin.take());
    service.wait().unwrap();
    reset();
}
