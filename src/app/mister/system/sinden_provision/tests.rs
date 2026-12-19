//! The driver's program: downloaded from a local copy of sinden-ui
//! (`file://`, or the updater's fixture server under `https://`), checked,
//! never for a program of the user's own, and only with a usable clock.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::update::tests::FixtureServer;
use super::*;

/// The fixture server's sources, asked under `https://` ([`AsHttps`]).
const HTTPS_BASE: &str = "https://fixture.mister.test";

/// A copy of sinden-ui serving a driver 9.9.9 (a shell script) under
/// `<root>/sinden-ui`, reached at `<base>/sinden-ui`; the setup installing
/// it to `program`. `good`: its `driver.lock` gives the right SHA-256.
fn sinden_ui(root: &Path, base: &str, program: PathBuf, good: bool) -> DriverSetup {
    let ui = root.join("sinden-ui");
    let rel = ui.join("releases/driver-v9.9.9");
    std::fs::create_dir_all(&rel).unwrap();
    let script = b"#!/bin/sh\necho sinden-driver 9.9.9\n";
    let file = format!("sinden-driver-9.9.9-{}", sinden_driver::TARGET);
    std::fs::write(rel.join(&file), script).unwrap();
    let sha = if good {
        sinden_driver::sha256_hex(script)
    } else {
        "0".repeat(64)
    };
    std::fs::write(
        ui.join("driver.lock"),
        format!(
            r#"{{"version":"9.9.9","tag":"driver-v9.9.9","assets":{{"{}":{{"file":"{file}","sha256":"{sha}"}}}}}}"#,
            sinden_driver::TARGET
        ),
    )
    .unwrap();
    DriverSetup {
        program,
        lock_url: format!("{base}/sinden-ui/driver.lock"),
        releases_url: format!("{base}/sinden-ui/releases"),
    }
}

/// [`sinden_ui`] read from the disk (`file://`).
fn driver_setup(root: &Path, program: PathBuf, good: bool) -> DriverSetup {
    sinden_ui(root, &format!("file://{}", root.display()), program, good)
}

/// Puts a runnable program at `program`.
fn put_program(program: &Path) {
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(program, b"#!/bin/sh\necho sinden-driver 1.0.0\n").unwrap();
    std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// What the machine says about its clock and its network.
struct Clock {
    usable: Arc<AtomicBool>,
    connected: bool,
    timeout: Duration,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            usable: Arc::new(AtomicBool::new(true)),
            connected: true,
            timeout: Duration::from_secs(30),
        }
    }
}

fn run_with(program: &Path, driver: &DriverSetup, fetcher: &dyn Fetcher, clock: &Clock) -> Outcome {
    let usable = clock.usable.clone();
    let cancel = AtomicBool::new(false);
    provision(&Parts {
        program,
        driver,
        fetcher,
        version_of: &sinden_driver::run_version,
        clock_usable: &move || usable.load(Ordering::Relaxed),
        connected: &|| clock.connected,
        clock_timeout: clock.timeout,
        cancel: &cancel,
    })
}

/// The clock set and an address: the plain case.
fn run(program: &Path, driver: &DriverSetup, server: &FixtureServer) -> Outcome {
    let fetcher = NetFetcher::new(60, &server.proxy()).unwrap();
    run_with(program, driver, &fetcher, &Clock::default())
}

/// Serves the fixture server's `http://` sources under `https://` (a real
/// HTTPS source is what asks for a clock).
struct AsHttps(NetFetcher);

impl Fetcher for AsHttps {
    fn open(&self, url: &str) -> io::Result<Box<dyn Read + '_>> {
        self.0.open(&url.replacen("https://", "http://", 1))
    }
}

#[test]
fn a_program_there_is_not_downloaded() {
    let t = tempfile::tempdir().unwrap();
    let program = t.path().join("fat/misterstation/sinden-driver");
    put_program(&program);
    // sources that would fail: nothing may be asked
    let server = FixtureServer::start_at(t.path().join("server"));
    let driver = DriverSetup {
        program: program.clone(),
        lock_url: "http://127.0.0.1:9/driver.lock".to_owned(),
        releases_url: "http://127.0.0.1:9/r".to_owned(),
    };
    assert_eq!(run(&program, &driver, &server), Ok(Provided::default()));
    assert_eq!(
        sinden_driver::run_version(&program).as_deref(),
        Some("1.0.0")
    );
}

#[test]
fn a_missing_program_is_downloaded_and_checked() {
    let t = tempfile::tempdir().unwrap();
    let program = t.path().join("fat/misterstation/sinden-driver");
    let server = FixtureServer::start_at(t.path().join("server"));
    let driver = driver_setup(t.path(), program.clone(), true);

    let result = run(&program, &driver, &server);

    assert_eq!(
        result,
        Ok(Provided {
            driver_installed: true
        })
    );
    assert_eq!(
        sinden_driver::run_version(&program).as_deref(),
        Some("9.9.9")
    );
}

#[test]
fn a_program_that_cannot_be_had_is_one_failure() {
    let t = tempfile::tempdir().unwrap();
    let program = t.path().join("fat/misterstation/sinden-driver");
    let server = FixtureServer::start_at(t.path().join("server"));

    // no network: nothing listens
    let offline = DriverSetup {
        program: program.clone(),
        lock_url: "http://127.0.0.1:9/driver.lock".to_owned(),
        releases_url: "http://127.0.0.1:9/r".to_owned(),
    };
    let start = Instant::now();
    assert!(run(&program, &offline, &server).is_err());
    assert!(start.elapsed() < Duration::from_secs(10));
    // a bad hash
    let bad = driver_setup(t.path(), program.clone(), false);
    let Err(why) = run(&program, &bad, &server) else {
        panic!("a bad hash was installed");
    };
    assert!(why.contains("Bad hash"), "{why}");
    assert!(!program.exists());
}

#[test]
fn a_program_of_the_user_s_own_is_never_downloaded() {
    let t = tempfile::tempdir().unwrap();
    let mine = t.path().join("opt/sinden-driver");
    let driver = driver_setup(
        t.path(),
        t.path().join("fat/misterstation/sinden-driver"),
        true,
    );
    let server = FixtureServer::start_at(t.path().join("server"));
    let result = run(&mine, &driver, &server);
    assert!(result.is_err(), "{result:?}");
    assert!(!mine.exists() && !driver.program.exists());
}

/// A fake MiSTer without its driver, and an HTTPS sinden-ui to fetch it
/// from.
fn driver_to_fetch(t: &Path) -> (PathBuf, DriverSetup, FixtureServer) {
    let program = t.join("fat/misterstation/sinden-driver");
    let driver = sinden_ui(&t.join("server"), HTTPS_BASE, program.clone(), true);
    let server = FixtureServer::start_at(t.join("server"));
    (program, driver, server)
}

#[test]
fn with_no_network_address_an_unset_clock_fails_at_once() {
    let t = tempfile::tempdir().unwrap();
    let (program, driver, server) = driver_to_fetch(t.path());
    let fetcher = AsHttps(NetFetcher::new(60, &server.proxy()).unwrap());
    let clock = Clock {
        usable: Arc::new(AtomicBool::new(false)),
        connected: false,
        // far longer than the test: it must not be waited
        timeout: Duration::from_mins(10),
    };
    let start = Instant::now();
    let Err(why) = run_with(&program, &driver, &fetcher, &clock) else {
        panic!("downloaded without a clock");
    };
    assert!(why.contains("no network address"), "{why}");
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(!program.exists());
}

#[test]
fn an_address_and_a_clock_that_comes_later_fetch_the_program() {
    let t = tempfile::tempdir().unwrap();
    let (program, driver, server) = driver_to_fetch(t.path());
    let fetcher = AsHttps(NetFetcher::new(60, &server.proxy()).unwrap());
    let clock = Clock {
        usable: Arc::new(AtomicBool::new(false)),
        connected: true,
        timeout: Duration::from_mins(1),
    };
    // NTP sets the clock a moment after the job started waiting
    let usable = clock.usable.clone();
    let setter = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        usable.store(true, Ordering::Relaxed);
    });
    let start = Instant::now();
    let result = run_with(&program, &driver, &fetcher, &clock);
    setter.join().unwrap();
    assert_eq!(
        result,
        Ok(Provided {
            driver_installed: true
        })
    );
    // it did wait for the clock, and no longer than its next look
    assert!(start.elapsed() >= Duration::from_millis(250));
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_clock_that_never_comes_is_one_failure() {
    let t = tempfile::tempdir().unwrap();
    let (program, driver, server) = driver_to_fetch(t.path());
    let fetcher = AsHttps(NetFetcher::new(60, &server.proxy()).unwrap());
    let clock = Clock {
        usable: Arc::new(AtomicBool::new(false)),
        connected: true,
        timeout: Duration::from_millis(300),
    };
    let Err(why) = run_with(&program, &driver, &fetcher, &clock) else {
        panic!("downloaded without a clock");
    };
    assert!(why.contains("clock is not set"), "{why}");
    assert!(!program.exists());
}

#[test]
fn the_exit_cancels_the_wait_for_the_clock() {
    let t = tempfile::tempdir().unwrap();
    let (program, driver, server) = driver_to_fetch(t.path());
    let fetcher = AsHttps(NetFetcher::new(60, &server.proxy()).unwrap());
    let cancel = AtomicBool::new(true);
    let result = provision(&Parts {
        program: &program,
        driver: &driver,
        fetcher: &fetcher,
        version_of: &sinden_driver::run_version,
        clock_usable: &|| false,
        connected: &|| true,
        clock_timeout: Duration::from_mins(10),
        cancel: &cancel,
    });
    let Err(why) = result else {
        panic!("{result:?}");
    };
    assert!(why.contains("cancelled"), "{why}");
}

#[test]
fn the_job_has_a_thread_of_its_own_and_the_shared_worker_stays_free() {
    use crate::app::guis::gui_loading::run_in_background;
    use std::sync::mpsc;
    let _lock = crate::core::test_lock::lock();
    let (release, released) = mpsc::channel::<()>();
    let (started_tx, started) = mpsc::channel::<String>();
    let results: Arc<Mutex<Vec<Outcome>>> = Arc::default();
    let keep = |results: &Arc<Mutex<Vec<_>>>| -> Done {
        let results = results.clone();
        Box::new(move |r| results.lock().unwrap().push(r))
    };
    let installed = Provided {
        driver_installed: true,
    };

    // a slow job (a clock that takes its time, a download)
    assert!(start(
        move || {
            let name = std::thread::current().name().unwrap_or_default().to_owned();
            started_tx.send(name).unwrap();
            released.recv().unwrap();
            Ok(installed)
        },
        keep(&results),
    ));
    assert_eq!(
        started.recv_timeout(crate::test_support::WAIT).unwrap(),
        "sinden-provision"
    );

    // a loading screen's job queued on the shared worker meanwhile runs
    // at once, not behind the provisioning
    let (tx, shared_ran) = mpsc::channel();
    run_in_background(move || tx.send(()).unwrap());
    shared_ran
        .recv_timeout(Duration::from_secs(10))
        .expect("the shared worker waited for the provisioning");

    // a plug while it runs does not start a second one: it gets the same
    // result
    assert!(start(
        || panic!("a second provisioning thread"),
        keep(&results)
    ));
    assert!(results.lock().unwrap().is_empty());

    release.send(()).unwrap();
    crate::test_support::run_posted_until(|| results.lock().unwrap().len() == 2);
    let got = results.lock().unwrap().clone();
    assert_eq!(got[0], got[1]);
    assert_eq!(got[0], Ok(installed));
    // idle again: the next plug starts a new one, and exit joins it
    assert!(RUNNING.lock().unwrap().is_none());
    let (tx, ran) = mpsc::channel();
    assert!(start(
        move || {
            tx.send(()).unwrap();
            Ok(Provided::default())
        },
        keep(&results)
    ));
    ran.recv_timeout(crate::test_support::WAIT).unwrap();
    crate::test_support::run_posted_until(|| results.lock().unwrap().len() == 3);
}
