//! Helpers shared by the unit tests (test builds only): a temporary home,
//! ES's gamelist settings, the fixture files, the test screen geometries
//! and the window pump. See `docs/development.md` ("Tests and global
//! state" and "Test helpers").

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[cfg(feature = "sdl")]
use crate::core::renderer::Geometry;
use crate::core::settings;
use crate::core::test_lock::{self, TestLock};
use crate::core::utils::file_system_util;
use crate::core::window;

/// A temporary home: the test lock (the home path and the settings are
/// process-wide), a temporary folder holding `.emulationstation`, made the
/// home. The folder is removed when the value is dropped; the lock restores
/// the previous home when the test's thread ends.
pub struct TempHome {
    _lock: TestLock,
    dir: tempfile::TempDir,
}

impl TempHome {
    pub fn new() -> Self {
        let lock = test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".emulationstation")).unwrap();
        file_system_util::set_home_path(dir.path().to_str().unwrap());
        Self { _lock: lock, dir }
    }

    /// The home folder.
    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    /// The home folder, as ES's string paths.
    pub fn path_str(&self) -> &str {
        self.dir.path().to_str().unwrap()
    }

    /// `~/.emulationstation`.
    pub fn es_dir(&self) -> PathBuf {
        self.dir.path().join(".emulationstation")
    }
}

/// The settings the gamelist tests share, all `false`: gamelists read
/// synchronously from `gamelist.xml` and the ROM folders, no hidden
/// files, no local art, no article skipping, no kid or kiosk mode and no
/// forced filters (a test sets the others it depends on).
pub fn set_gamelist_settings() {
    for key in [
        "ParseGamelistOnly",
        "IgnoreGamelist",
        "ShowHiddenFiles",
        "AsyncFileIO",
        "LocalArt",
        "IgnoreLeadingArticles",
        "ThreadedLoading",
        "ForceKid",
        "ForceKiosk",
        "ForceDisableFilters",
    ] {
        settings::set_bool(key, false);
    }
}

/// `tests/fixtures/<name>`.
pub fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The text of `tests/fixtures/<name>`.
pub fn fixture_string(name: &str) -> String {
    let path = fixture_path(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The bytes of `tests/fixtures/<name>`.
pub fn fixture_bytes(name: &str) -> Vec<u8> {
    let path = fixture_path(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A 640x480 screen at (10, 20) in a 1000x800 window, turned by `rotate`
/// quarter turns.
#[cfg(feature = "sdl")]
pub fn geometry(rotate: i32) -> Geometry {
    Geometry {
        window_width: 1000,
        window_height: 800,
        screen_width: 640,
        screen_height: 480,
        screen_offset_x: 10,
        screen_offset_y: 20,
        screen_rotate: rotate,
    }
}

/// A 16x12 screen at (3, 5) in a 30x26 window, turned by `rotate` quarter
/// turns (small enough to read back every pixel).
#[cfg(any(
    feature = "gl",
    feature = "gl14",
    feature = "gles1",
    feature = "vulkan"
))]
pub fn small_geometry(rotate: i32) -> Geometry {
    Geometry {
        window_width: 30,
        window_height: 26,
        screen_width: 16,
        screen_height: 12,
        screen_offset_x: 3,
        screen_offset_y: 5,
        screen_rotate: rotate,
    }
}

/// Runs the functions posted to the UI thread (`window::post_to_ui_thread`)
/// until `done`, failing after 30 s (background runs: the hasher, the
/// threaded scraper).
pub fn run_posted_until(done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(mut posted) = window::take_posted() {
            window::process_posted_functions(&mut posted);
        }
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "the run did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// How long [`wait_until`]'s callers wait for a thread, a socket or a
/// child process: far more than an idle machine needs, so a loaded one
/// (parallel tests, a forked child of another test holding a descriptor
/// until its `exec`) does not fail the test.
pub const WAIT: Duration = Duration::from_secs(30);

/// Calls `done` every 2 ms until it returns true; false once `timeout`
/// has passed (the caller asserts with its own message). A deadline, not
/// a number of tries: the time a try takes does not shorten the wait.
pub fn wait_until(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Updates the window (16 ms steps, background calls finishing and their
/// callbacks running) until `done`, failing after 20 s.
pub fn pump_until(done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "timed out");
        window::update(16);
        window::flush_deferred();
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Writes `contents` to `path` with permissions `mode`, for a program a
/// test runs (a script, a fake tool). A child process writes it: a
/// descriptor this process opened for writing would be copied into the
/// children the parallel tests fork, until their `exec` closes it, and an
/// `exec` of the file meanwhile fails with `ETXTBSY` (the shell reports
/// "not executable", exit code 126). The child forks nothing while the
/// file is open, and has ended when this returns: no descriptor open for
/// writing is left anywhere.
pub fn write_program(path: impl AsRef<Path>, contents: &str, mode: u32) {
    let path = path.as_ref();
    let status = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            "printf %s \"$2\" > \"$1\" && chmod \"$3\" \"$1\"",
            "sh",
        ])
        .arg(path)
        .arg(contents)
        .arg(format!("{mode:o}"))
        .status()
        .unwrap();
    assert!(status.success(), "{} not written: {status}", path.display());
}

/// A local TCP port nobody listens on, kept so while the returned socket
/// lives: it is bound without `listen`, so connections to it are refused
/// and no other socket can take the port. (A port freed after a bind could
/// be given to the server of a parallel test, which then answered.)
pub fn refused_port() -> (std::os::fd::OwnedFd, u16) {
    use rustix::net::{self, AddressFamily, SocketFlags, SocketType};
    use std::net::{Ipv4Addr, SocketAddrV4};
    let socket = net::socket_with(
        AddressFamily::INET,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )
    .unwrap();
    net::bind(&socket, &SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = SocketAddrV4::try_from(net::getsockname(&socket).unwrap()).unwrap();
    (socket, addr.port())
}

/// The variable listing what the test environment must provide:
/// comma-separated requirements of [`skip`] (`dbus`, `7z`, `cjk`, `gl`,
/// `vulkan`, `glslc`, `libvlc`, `sdl-audio`), or `all`.
pub const REQUIRE_VAR: &str = "MISTERSTATION_TESTS_REQUIRE";

/// Whether `requirement` is listed in [`REQUIRE_VAR`].
pub fn is_required(requirement: &str) -> bool {
    std::env::var(REQUIRE_VAR).is_ok_and(|list| {
        list.split(',')
            .map(str::trim)
            .any(|r| r == requirement || r == "all")
    })
}

/// A test that cannot run here (a tool, device or font missing) calls this
/// and returns. The note goes straight to the stderr descriptor, which the
/// test harness does not capture, so a skip shows in every run as
/// `SKIPPED <test> [requirement]: <reason>`; and when the environment
/// lists `requirement` in [`REQUIRE_VAR`] (the verification list and CI
/// do), the test fails instead: a green run there means the test ran.
pub fn skip(requirement: &str, reason: impl std::fmt::Display) {
    use std::io::Write;
    let current = std::thread::current();
    let test = current.name().unwrap_or("?");
    assert!(
        !is_required(requirement),
        "{test}: required by {REQUIRE_VAR} but cannot run: {reason}"
    );
    let _ = writeln!(
        std::io::stderr().lock(),
        "SKIPPED {test} [{requirement}]: {reason}"
    );
}
