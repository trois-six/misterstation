//! The Sinden light gun's driver (not part of ES; Batocera's
//! EmulationStation relies on Sinden's own driver, run as a service).
//!
//! The driver is the `sinden-driver` program, run as a child process
//! (`sinden-driver service run`, see `docs/porting/sinden.md`): the
//! serial link, the camera, the border detection and the aim are its own.
//! This module supervises it: where its configuration is (under the ES
//! folder), when it runs, the guns' status it reports, its configuration
//! read and changed through its control API, and its log, which goes into
//! MiSTerStation's.
//!
//! # Lifecycle (free when unused)
//!
//! Nothing runs while no Sinden is plugged: the gun manager's scan (start,
//! hotplug) recognises a Sinden by its USB identifiers and calls [`sync`]
//! with the guns present. At the first one a supervisor thread starts
//! (`supervisor`): if the system's driver answers on its socket (a
//! desktop with the sinden-ui package) it is followed, else the program is
//! started (its standard input a pipe MiSTerStation keeps open, so it
//! stops with MiSTerStation; its standard error re-logged), its guns'
//! status read from a subscription, and it is restarted with a growing
//! delay if it stops. When the last Sinden goes, the driver is stopped
//! (`SIGTERM`, `SIGKILL` past a bound, reaped) and the thread ends. The
//! driver follows the guns itself (hotplug): it is not restarted when a
//! second gun comes, and keeps running during a game.
//!
//! # Joystick mode only
//!
//! MiSTerStation supports the joystick mode only (the owner's decision of
//! 2026-11-26): the driver is started with `--set Joystick=1`, which
//! forces it for both players over the user's file (and makes the driver
//! refuse a `set_config` of `Joystick` or `JoystickP2`). Main_MiSTer's
//! input maps for a Sinden (`mister::light_gun`), `MrLightgun`'s MiSTer
//! guide and the gun manager's button roles assume it. The buttons keep
//! Sinden's default `JoystickModeButton*` table: MiSTerStation never
//! writes a `Button*` or `JoystickModeButton*` key (a layout is set in
//! MiSTerStation's own mapping). A system's service (a desktop) keeps its
//! own configuration: a gun it reports in another mode is logged. A
//! Batocera installation never starts this driver (its own Sinden service
//! drives the gun).

mod protocol;
mod supervisor;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use protocol::{DriverConfig, GunStatus};
pub use supervisor::Phase;
#[cfg(not(test))]
use supervisor::Timing;
use supervisor::{Plan, SharedRef};

use crate::core::sys::EventFd;

/// The system service's control socket (sinden-driver's
/// `docs/service.md` § 2).
pub const SYSTEM_SOCKET: &str = "/run/sinden-driver/control.sock";

/// The program on a MiSTer: next to MiSTerStation's
/// (`resources/mister/install.sh`), installed by the updater.
pub const MISTER_PROGRAM: &str = "/media/fat/misterstation/sinden-driver";

/// The program's name looked for in `PATH` elsewhere.
pub const PROGRAM_NAME: &str = "sinden-driver";

/// The environment variable naming the program (development; over the
/// setting).
pub const PROGRAM_ENV: &str = "MISTERSTATION_SINDEN_DRIVER";

/// The setting naming the program (empty: the default place).
pub const PROGRAM_SETTING: &str = "SindenDriverPath";

/// The running supervisor thread.
struct Supervisor {
    stop: Arc<EventFd>,
    handle: std::thread::JoinHandle<()>,
}

impl Supervisor {
    /// Asks the thread to stop (it stops the driver, then ends).
    fn signal(&self) {
        self.stop.signal();
    }

    fn join(self) {
        self.signal();
        let _ = self.handle.join();
    }
}

#[derive(Default)]
struct State {
    /// The Sindens present (their USB devices), as of the last scan.
    present: Vec<PathBuf>,
    supervisor: Option<Supervisor>,
    /// A supervisor stopping (the last Sinden went): joined before the
    /// next one starts.
    stopping: Option<Supervisor>,
    /// Shared with the supervisor; created at the first Sinden.
    shared: Option<SharedRef>,
    /// Tests: the plan to start (none: nothing is started, see
    /// [`starts`]).
    #[cfg(test)]
    test_plan: Option<Plan>,
    #[cfg(test)]
    starts: u32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// `~/.emulationstation/sinden/sinden.config`: Sinden's
/// `LightgunMono.exe.config` format, the driver's `--config`.
#[must_use]
pub fn config_path() -> PathBuf {
    PathBuf::from(crate::core::paths::user_es()).join("sinden/sinden.config")
}

/// Whether a Sinden was ever seen here (or the user set the driver up):
/// the configuration's folder exists ([`sync`] creates it at the first
/// Sinden). The MiSTer updater installs the driver then.
#[must_use]
pub fn ever_seen() -> bool {
    config_path().parent().is_some_and(Path::is_dir)
}

/// Follows the Sinden guns present (their USB devices): the driver starts
/// with the first one and stops with the last one.
pub fn sync(present: &[PathBuf]) {
    let (stop, start) = with(|s| {
        let had = std::mem::replace(&mut s.present, present.to_vec());
        if present.is_empty() {
            return (s.supervisor.take(), false);
        }
        let running = s
            .supervisor
            .as_ref()
            .is_some_and(|sup| !sup.handle.is_finished());
        if running {
            return (None, false);
        }
        // not running: never started, stopped, or ended (the program is
        // missing, or it kept failing): started again for a new gun only
        let ended = s.supervisor.is_some();
        let new_gun = present.iter().any(|p| !had.contains(p));
        (None, !ended || new_gun)
    });
    if let Some(sup) = stop {
        // not joined: the driver may take a moment to stop
        sup.signal();
        with(|s| s.stopping = Some(sup));
    }
    if start {
        start_supervisor();
    }
}

/// Stops the driver and starts it again (a new program was installed),
/// if a Sinden is plugged.
pub fn restart() {
    let (old, present) = with(|s| (s.supervisor.take(), !s.present.is_empty()));
    if let Some(sup) = old {
        sup.join();
    }
    if present {
        start_supervisor();
    }
}

/// Stops the driver and waits for it (MiSTerStation's exit, before the
/// log closes; tests), saying so in the log when one ran.
pub fn shutdown() {
    let (running, stopping) = with(|s| {
        s.present.clear();
        (s.supervisor.take(), s.stopping.take())
    });
    let ran = running.is_some() || stopping.is_some();
    for sup in [running, stopping].into_iter().flatten() {
        sup.join();
    }
    if ran {
        log::info!("Sinden driver: stopped");
    }
}

fn start_supervisor() {
    // the previous one first: never two drivers at once
    if let Some(old) = with(|s| s.supervisor.take().or_else(|| s.stopping.take())) {
        old.join();
    }
    if let Some(old) = with(|s| s.stopping.take()) {
        old.join();
    }
    let Some(plan) = plan() else {
        return;
    };
    // the configuration's folder marks a Sinden seen ([`ever_seen`])
    if let Some(dir) = plan.config.parent()
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        log::warn!("Sinden driver: cannot create {}: {e}", dir.display());
    }
    let shared = with(|s| s.shared.get_or_insert_with(Default::default).clone());
    {
        let mut st = supervisor::lock(&shared);
        st.phase = Phase::Starting;
        st.guns.clear();
        st.socket = None;
    }
    let stop = match EventFd::new() {
        Ok(stop) => Arc::new(stop),
        Err(e) => {
            log::error!("Sinden driver: eventfd: {e}");
            return;
        }
    };
    let thread_stop = stop.clone();
    let thread_shared = shared.clone();
    let handle = std::thread::Builder::new()
        .name("sinden".to_owned())
        .stack_size(128 * 1024)
        .spawn(move || supervisor::run(&plan, &thread_shared, &thread_stop));
    match handle {
        Ok(handle) => with(|s| s.supervisor = Some(Supervisor { stop, handle })),
        Err(e) => {
            log::error!("Sinden driver: cannot start its thread: {e}");
            supervisor::lock(&shared).phase = Phase::Failed;
        }
    }
}

/// What the supervisor runs. Tests: the plan they set, or nothing.
#[cfg_attr(not(test), allow(clippy::unnecessary_wraps))]
fn plan() -> Option<Plan> {
    #[cfg(test)]
    {
        with(|s| {
            s.starts += 1;
            s.test_plan.clone()
        })
    }
    #[cfg(not(test))]
    {
        let mister = crate::app::mister::framebuffer::is_mister();
        Some(Plan {
            program: program(
                std::env::var_os(PROGRAM_ENV),
                &crate::core::settings::get_string(PROGRAM_SETTING),
                mister,
                std::env::var_os("PATH"),
            ),
            config: config_path(),
            socket_dirs: socket_dirs(std::env::var_os("XDG_RUNTIME_DIR"), is_tmpfs),
            system_socket: PathBuf::from(SYSTEM_SOCKET),
            set: forced_keys(),
            timing: Timing::default(),
            command: supervisor::plain_command,
        })
    }
}

/// The driver's program: [`PROGRAM_ENV`], else [`PROGRAM_SETTING`], else
/// [`MISTER_PROGRAM`] on a MiSTer, else `sinden-driver` in `path`.
#[must_use]
pub fn program(
    env: Option<std::ffi::OsString>,
    setting: &str,
    mister: bool,
    path: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    if let Some(env) = env.filter(|e| !e.is_empty()) {
        return Some(PathBuf::from(env));
    }
    if !setting.is_empty() {
        return Some(PathBuf::from(setting));
    }
    if mister {
        return Some(PathBuf::from(MISTER_PROGRAM));
    }
    std::env::split_paths(&path?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(PROGRAM_NAME))
        .find(|p| is_executable(p))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The `--set` arguments: the joystick mode, for both players, over the
/// user's file (the only mode MiSTerStation supports: the owner's
/// decision of 2026-11-26; the driver refuses a `set_config` of
/// `Joystick` or `JoystickP2` then).
#[must_use]
pub fn forced_keys() -> Vec<(String, String)> {
    vec![("Joystick".to_owned(), "1".to_owned())]
}

/// Where the socket's private folder may go, best first: the user's
/// runtime folder (`XDG_RUNTIME_DIR`), `/run` when it is a tmpfs (MiSTer
/// Linux), `/tmp`; each `<dir>/misterstation`.
fn socket_dirs(runtime: Option<std::ffi::OsString>, tmpfs: fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(runtime) = runtime.map(PathBuf::from).filter(|p| p.is_absolute()) {
        dirs.push(runtime.join("misterstation"));
    }
    if tmpfs(Path::new("/run")) {
        dirs.push(PathBuf::from("/run/misterstation"));
    }
    dirs.push(PathBuf::from("/tmp/misterstation"));
    dirs
}

/// Whether `path` is on a tmpfs (`statfs`'s `TMPFS_MAGIC`).
#[cfg_attr(test, allow(dead_code))]
fn is_tmpfs(path: &Path) -> bool {
    const TMPFS_MAGIC: i64 = 0x0102_1994;
    #[allow(clippy::unnecessary_cast)]
    rustix::fs::statfs(path).is_ok_and(|s| s.f_type as i64 == TMPFS_MAGIC)
}

/// What the driver is doing ([`Phase::Idle`] while no Sinden is plugged).
#[must_use]
pub fn phase() -> Phase {
    with(|s| s.shared.clone()).map_or(Phase::Idle, |sh| supervisor::lock(&sh).phase)
}

/// The guns the driver reports.
#[must_use]
pub fn guns() -> Vec<GunStatus> {
    with(|s| s.shared.clone()).map_or_else(Vec::new, |sh| supervisor::lock(&sh).guns.clone())
}

/// The control socket of the driver in use, while one answers.
fn socket() -> Option<PathBuf> {
    let shared = with(|s| s.shared.clone())?;
    let s = supervisor::lock(&shared);
    matches!(s.phase, Phase::Running { .. })
        .then(|| s.socket.clone())
        .flatten()
}

/// The driver's configuration (`get_config`), while a driver answers.
/// Blocks for one local request.
#[must_use]
pub fn get_config() -> Option<DriverConfig> {
    let socket = socket()?;
    // on the UI thread: a second at most (the driver answers at once)
    match protocol::config(&socket, None, std::time::Duration::from_secs(1)) {
        Ok(config) => Some(config),
        Err(e) => {
            log::warn!("Sinden driver: get_config: {e}");
            None
        }
    }
}

/// Changes keys of the driver's configuration (`set_config`: the file is
/// written and the guns restarted by the driver), on a short-lived thread;
/// `done` gets the result there. Nothing when no driver answers (`false`).
pub fn set_config(
    values: Vec<(String, String)>,
    done: impl FnOnce(std::io::Result<DriverConfig>) + Send + 'static,
) -> bool {
    let Some(socket) = socket() else {
        return false;
    };
    let spawned = std::thread::Builder::new()
        .name("sinden-config".to_owned())
        .stack_size(64 * 1024)
        .spawn(move || {
            let result = protocol::config(&socket, Some(&values), protocol::REQUEST_TIMEOUT);
            match &result {
                Ok(_) => log::info!("Sinden driver: configuration changed"),
                Err(e) => log::warn!("Sinden driver: set_config: {e}"),
            }
            done(result);
        });
    spawned.is_ok()
}

/// Tests: the plan the next start runs (`None`: nothing starts).
#[cfg(test)]
pub(crate) fn set_test_plan(plan: Option<Plan>) {
    with(|s| {
        s.test_plan = plan;
        s.starts = 0;
    });
}

/// Tests: how many times a start was asked since [`set_test_plan`].
#[cfg(test)]
pub(crate) fn starts() -> u32 {
    with(|s| s.starts)
}

/// Tests: whether the supervisor thread runs.
#[cfg(test)]
pub(crate) fn supervising() -> bool {
    with(|s| {
        s.supervisor
            .as_ref()
            .is_some_and(|sup| !sup.handle.is_finished())
    })
}

/// Tests: the shared state, cleared.
#[cfg(test)]
pub(crate) fn reset() {
    shutdown();
    with(|s| {
        s.shared = None;
        s.test_plan = None;
        s.starts = 0;
    });
}
