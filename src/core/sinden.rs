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
//!
//! # Without the driver or the camera's modules (air-gapped installations)
//!
//! Neither the driver's program nor the camera's kernel modules are part
//! of the release: both are downloaded, and an air-gapped MiSTer may never
//! get them. The owner's decision of 2026-11-27: **no internet means no
//! modules and no driver, so no Sinden support**: when the driver cannot
//! run, or the camera's modules are not there, a plugged Sinden is
//! disabled, and that is all. MiSTerStation behaves as with no Sinden
//! plugged (the gun manager lists no such gun, so no border, crosshair,
//! navigation or prompt; a game launches as one without a Sinden).
//! [`serves`] is the one source of truth: true while the driver runs (or
//! starts) for the gun, which it only does once both are there.
//! Before disabling, a MiSTer tries to get what is missing once per plug
//! (what [`set_provision`] set: the driver first, then the modules, loaded
//! once the driver is there; one background job, never the UI thread). One
//! warning per plug says why (`program not found at <path>`, `no camera
//! modules for kernel <release>`, `gave up after N failures`, a gun's
//! driver stopped), no popup, no timer: what is missing is looked for once
//! per gun plug (the scan), a driver given up stays so until the Sinden is
//! plugged again or the program installed ([`restart`]).

mod protocol;
mod supervisor;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use protocol::DriverConfig;
#[cfg(test)]
pub use protocol::GunStatus;
pub use supervisor::Phase;
#[cfg(not(test))]
use supervisor::Timing;
use supervisor::{Notifier, Plan, SharedRef};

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

/// What was done to make the Sinden servable (the owner's decision of
/// 2026-11-27: the driver's program and the camera's kernel modules are
/// both needed, and a MiSTer fetches what is missing once per plug).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Provided {
    /// The driver's program was downloaded.
    pub driver_installed: bool,
    /// The camera's modules were loaded (downloaded first when missing).
    pub modules_loaded: bool,
}

/// Why the Sinden cannot be served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// The program is missing and its download failed.
    Driver(String),
    /// The camera's modules are missing (their download failed) or cannot
    /// be loaded: the whole sentence, after `Sinden: `.
    Camera(String),
}

/// What ends a [`Provision`] job (on any thread).
pub type Done = Box<dyn FnOnce(Result<Provided, Failed>) + Send>;

/// What a MiSTer does for a Sinden whose driver or camera modules are
/// missing ([`set_provision`]): all on the shared background worker, never
/// on the UI thread, once per plug.
#[derive(Clone, Copy)]
pub struct Provision {
    /// Whether the camera's modules are in: one `stat`, on the UI thread.
    pub camera_ready: fn() -> bool,
    /// Downloads the program when `program` (the MiSTer's own) is missing,
    /// then the camera's modules when missing, then loads them, in one
    /// job, calling `done` at its end. Loads nothing when the driver cannot
    /// be had. `false`: not handled (nothing started, `done` dropped).
    pub run: fn(&Path, Done) -> bool,
}

#[derive(Default)]
struct State {
    /// The Sindens present (their USB devices), as of the last scan.
    present: Vec<PathBuf>,
    /// The driver was tried for the Sindens present (it runs, ended, or
    /// the Sinden is disabled): a scan does not try again, a new Sinden
    /// does.
    attempted: bool,
    /// The download of what is missing was tried for this plug.
    install_tried: bool,
    /// The generation of the download running, if any.
    installing: Option<u64>,
    /// Counts the starts, to drop what a start's late messages say.
    generation: u64,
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
    static PROVISION: Cell<Option<Provision>> = const { Cell::new(None) };
}

/// Sets what fetches a missing program and camera modules (MiSTer mode);
/// `None` by default: a missing one only disables the Sinden.
pub fn set_provision(provision: Option<Provision>) {
    PROVISION.with(|p| p.set(provision));
}

/// Whether the camera's modules are missing (a MiSTer only).
fn camera_missing() -> bool {
    PROVISION
        .with(Cell::get)
        .is_some_and(|p| !(p.camera_ready)())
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
/// with the first one and stops with the last one. Returns whether a Sinden
/// came that was not there at the previous call.
#[allow(clippy::must_use_candidate)]
pub fn sync(present: &[PathBuf]) -> bool {
    let (stop, start, new_sinden) = with(|s| {
        let had = std::mem::replace(&mut s.present, present.to_vec());
        let new_sinden = present.iter().any(|p| !had.contains(p));
        if present.is_empty() {
            s.attempted = false;
            s.install_tried = false;
            s.installing = None;
            s.generation += 1;
            let stop = s.supervisor.take();
            if stop.is_none()
                && let Some(shared) = &s.shared
            {
                // nothing ran (disabled, downloading): nothing to wait for
                supervisor::lock(shared).phase = Phase::Idle;
            }
            return (stop, false, false);
        }
        let running = s.installing.is_some()
            || s.supervisor
                .as_ref()
                .is_some_and(|sup| !sup.handle.is_finished());
        if running {
            return (None, false, new_sinden);
        }
        // not running: never tried, stopped, ended (the program is
        // missing, or it kept failing) or disabled: tried again for a new
        // gun only
        let start = !s.attempted || new_sinden;
        if start {
            s.install_tried = false;
        }
        (None, start, new_sinden)
    });
    if let Some(sup) = stop {
        // not joined: the driver may take a moment to stop
        sup.signal();
        with(|s| s.stopping = Some(sup));
    }
    if start {
        start_supervisor();
    }
    new_sinden
}

/// Whether the driver runs, or starts, for the Sinden at the USB device
/// `usb`: the one source of truth of "the Sinden is active". False while no
/// driver can run (its program missing or downloading, given up after
/// failures) and for a gun whose driver stopped (its camera cannot be
/// opened...): MiSTerStation then behaves as with no such Sinden plugged.
#[must_use]
pub fn serves(usb: &Path) -> bool {
    let Some(shared) = with(|s| s.shared.clone()) else {
        return false;
    };
    let s = supervisor::lock(&shared);
    match s.phase {
        Phase::Starting => true,
        Phase::Running { .. } => !s
            .guns
            .iter()
            .any(|g| g.state == "stopped" && g.device.as_deref() == Some(usb)),
        Phase::Idle | Phase::Installing | Phase::NotInstalled | Phase::Failed => false,
    }
}

/// Stops the driver and starts it again (a new program was installed),
/// if a Sinden is plugged. The gun manager lists the guns again.
pub fn restart() {
    let (old, present) = with(|s| {
        s.installing = None;
        // the program was just installed: no download on top of it
        s.install_tried = true;
        (s.supervisor.take(), !s.present.is_empty())
    });
    if let Some(sup) = old {
        sup.join();
    }
    if present {
        start_supervisor();
        rescan_later();
    }
}

/// Stops the driver and waits for it (MiSTerStation's exit, before the
/// log closes; tests), saying so in the log when one ran.
pub fn shutdown() {
    let (running, stopping) = with(|s| {
        s.present.clear();
        s.installing = None;
        s.generation += 1;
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

/// The gun manager scans again at the UI thread's next update.
fn rescan_later() {
    crate::core::window::ui_thread().post(crate::core::gun_manager::rescan);
}

fn start_supervisor() {
    // the previous one first: never two drivers at once
    if let Some(old) = with(|s| s.supervisor.take().or_else(|| s.stopping.take())) {
        old.join();
    }
    if let Some(old) = with(|s| s.stopping.take()) {
        old.join();
    }
    let shared = with(|s| {
        s.attempted = true;
        s.generation += 1;
        s.shared.get_or_insert_with(Default::default).clone()
    });
    let Some(plan) = plan() else {
        // tests without a plan: nothing runs, the Sinden counts as started
        lock_starting(&shared);
        return;
    };
    // the configuration's folder marks a Sinden seen ([`ever_seen`])
    if let Some(dir) = plan.config.parent()
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        log::warn!("Sinden driver: cannot create {}: {e}", dir.display());
    }
    lock_starting(&shared);
    if let Some(why) = unrunnable(&plan) {
        unavailable(plan.program.as_deref(), Some(&why));
        return;
    }
    // our own driver needs the camera's modules (a system's service has
    // its own)
    if !plan.system_socket.exists() && camera_missing() {
        unavailable(plan.program.as_deref(), None);
        return;
    }
    let stop = match EventFd::new() {
        Ok(stop) => Arc::new(stop),
        Err(e) => {
            log::error!("Sinden driver: eventfd: {e}");
            supervisor::lock(&shared).phase = Phase::Failed;
            return;
        }
    };
    let thread_stop = stop.clone();
    let thread_shared = shared.clone();
    let notify = Notifier::new(crate::core::window::ui_thread(), with(|s| s.generation));
    let handle = std::thread::Builder::new()
        .name("sinden".to_owned())
        .stack_size(128 * 1024)
        .spawn(move || supervisor::run(&plan, &thread_shared, &thread_stop, &notify));
    match handle {
        Ok(handle) => with(|s| s.supervisor = Some(Supervisor { stop, handle })),
        Err(e) => {
            log::error!("Sinden driver: cannot start its thread: {e}");
            supervisor::lock(&shared).phase = Phase::Failed;
        }
    }
}

fn lock_starting(shared: &SharedRef) {
    let mut st = supervisor::lock(shared);
    st.phase = Phase::Starting;
    st.guns.clear();
    st.socket = None;
}

/// Why no driver can run, found without running anything (two `stat`s per
/// plug): the program is not there, or not executable, and the system's
/// service (which the thread probes) is not there either.
fn unrunnable(plan: &Plan) -> Option<String> {
    if plan.system_socket.exists() {
        return None;
    }
    match &plan.program {
        None => Some(supervisor::not_found(None)),
        Some(program) if !program.exists() => Some(supervisor::not_found(Some(program))),
        Some(program) if !is_executable(program) => {
            Some(format!("cannot run {}: not executable", program.display()))
        }
        Some(_) => None,
    }
}

/// The Sinden cannot be served yet (UI thread): `driver_why` is why the
/// driver cannot run, `None` when only the camera's modules are missing.
/// A MiSTer fetches what is missing once per plug ([`set_provision`]);
/// otherwise, or when that fails, the Sinden is disabled, with one warning
/// saying why.
fn unavailable(program: Option<&Path>, driver_why: Option<&str>) {
    let first = with(|s| !std::mem::replace(&mut s.install_tried, true));
    if first
        && let Some(path) = program
        && let Some(provision) = PROVISION.with(Cell::get)
    {
        let generation = with(|s| {
            s.installing = Some(s.generation);
            s.generation
        });
        let ui = crate::core::window::ui_thread();
        let why = driver_why.map(str::to_owned);
        let done: Done = Box::new(move |result| {
            ui.post(move || installed(generation, why.as_deref(), result));
        });
        if (provision.run)(path, done) {
            if let Some(shared) = with(|s| s.shared.clone()) {
                supervisor::lock(&shared).phase = Phase::Installing;
            }
            match driver_why {
                Some(why) => log::info!("Sinden driver: {why}, downloading it"),
                None => log::info!("Sinden: the camera's modules are not loaded, getting them"),
            }
            return;
        }
        with(|s| s.installing = None);
    }
    match driver_why {
        Some(why) => disable("Sinden driver", why),
        None => disable("Sinden", "no camera modules"),
    }
}

/// The Sinden is disabled for this plug: one warning, `who`'s own words.
fn disable(who: &str, why: &str) {
    if let Some(shared) = with(|s| s.shared.clone()) {
        supervisor::lock(&shared).phase = Phase::NotInstalled;
    }
    log::warn!("{who}: {why}, the Sinden is disabled");
}

/// The provisioning ended (UI thread).
fn installed(generation: u64, driver_why: Option<&str>, result: Result<Provided, Failed>) {
    use crate::core::locale::tr;
    let current = with(|s| {
        let current = s.installing == Some(generation);
        if current {
            s.installing = None;
        }
        current
    });
    if !current {
        // unplugged meanwhile, or the update installed it: nothing waits
        log::info!("Sinden: provisioning ended: {result:?}");
        return;
    }
    match result {
        Ok(provided) => {
            log::info!(
                "Sinden: ready (driver downloaded: {}, camera modules loaded: {})",
                provided.driver_installed,
                provided.modules_loaded
            );
            if provided.driver_installed {
                crate::core::window::display_notification_message(
                    tr("SINDEN LIGHTGUN: DRIVER INSTALLED"),
                    0,
                );
            }
            if provided.modules_loaded {
                crate::core::window::display_notification_message(
                    tr("SINDEN LIGHTGUN: CAMERA DRIVER LOADED"),
                    0,
                );
            }
            start_supervisor();
        }
        Err(Failed::Driver(e)) => disable(
            "Sinden driver",
            &format!(
                "{} and its download failed: {e}",
                driver_why.unwrap_or("program not found")
            ),
        ),
        Err(Failed::Camera(why)) => disable("Sinden", &why),
    }
    crate::core::gun_manager::rescan();
}

/// The supervisor thread found its program missing or not runnable (UI
/// thread), unless that start is over.
fn on_missing(generation: u64, program: Option<&Path>, why: &str) {
    if with(|s| s.generation != generation || s.present.is_empty()) {
        return;
    }
    unavailable(program, Some(why));
    crate::core::gun_manager::rescan();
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
/// Tests: the menus ask [`serves`], which is all the program needs.
#[cfg(test)]
#[must_use]
pub fn phase() -> Phase {
    with(|s| s.shared.clone()).map_or(Phase::Idle, |sh| supervisor::lock(&sh).phase)
}

/// The guns the driver reports (tests).
#[cfg(test)]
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

/// Tests: one of the fake driver's own requests (`fake_state`) to the
/// socket of its run.
#[cfg(test)]
pub(crate) fn protocol_call(socket: &Path, params: &str) {
    protocol::call(
        socket,
        "fake_state",
        Some(params),
        std::time::Duration::from_secs(5),
    )
    .unwrap();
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
        s.attempted = false;
        s.install_tried = false;
        s.installing = None;
    });
    set_provision(None);
}
