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
    assert!(!supervising());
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
