//! What a Sinden needs before MiSTerStation serves it: the driver's program
//! and the camera's kernel modules (not part of ES nor Batocera).
//!
//! The owner's decision of 2026-11-27: **no internet means no modules and
//! no driver, so no Sinden support**. When a Sinden is plugged
//! (`core::sinden`, from the gun manager's scan) and either is missing,
//! `core::sinden` hands one job to [`PROVISION`], on **a thread of its
//! own** (`sinden-provision`: never the UI thread, and not the shared
//! background worker either, which loading screens the user waits on
//! queue behind; once per plug):
//!
//! 1. the driver's program, when missing or not runnable: downloaded by
//!    the updater's step (`update::sinden_driver`: `driver.lock`, SHA-256,
//!    size bound, `--version`, atomic rename). If that fails, **nothing
//!    else is done**: no module is downloaded or loaded, no toast;
//! 2. then the camera's modules, unless the kernel drives UVC cameras
//!    (built in, or the modules already loaded): the installed ones for
//!    the running kernel are loaded; when none are installed
//!    (`/media/fat/linux_modules/<release>/<id>`), the modules database
//!    is installed on its own, by the updater's run over that database
//!    (`kernel_modules::install_modules`: the importer's manifest, size
//!    and hash checks and atomic installs, whether or not `downloader.ini`
//!    lists the database), then loaded.
//!
//! Loading modules only once the driver is there means a Sinden without
//! its driver costs no kernel memory and shows no module message. The
//! result goes back to the UI thread, which starts the driver (or
//! disables the Sinden with one warning). The loaded modules are recorded
//! with `kernel_modules`, which unloads them at the last Sinden's unplug.
//!
//! The thread is spawned when a plug needs a fetch and ends with the job:
//! none exists while idle. At most one runs: a plug while one runs joins
//! it (its `done` gets the same result, which counts as that plug's one
//! attempt). At exit [`cancel`] stops its waits and transfers and joins it
//! for a moment.
//!
//! # Cost
//!
//! Free without a Sinden: nothing is read until one is plugged. A plug
//! with both there: one `stat` (`/sys/module/uvcvideo`) when the modules
//! are loaded, else one job that reads and checks them (about 0.6 MB, as
//! before). A plug with something missing: one short-lived thread (512 KB
//! of stack, ending with its job), once, which may download about 1 MB (the driver) and 2 MB (the
//! three newest kernels' modules) over HTTPS; fails at once with no
//! address, route or clock, else at the 15 s connect timeout; no timer, no
//! retry until the next plug.

use std::cell::RefCell;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::Roots;
use super::kernel_modules::{self, Error, LinuxSystem, Loaded, System};
use super::update::fetch::{Fetcher, NetFetcher};
use super::update::sinden_driver::{self, DriverSetup};
use super::update::{self, Setup};
use crate::core::sinden::{Done, Failed, Provided, Provision};
use crate::core::window;

/// What `core::sinden` is given in MiSTer mode.
pub const PROVISION: Provision = Provision { camera_ready, run };

/// Whether the camera's modules are in (built in, or loaded): one `stat`.
fn camera_ready() -> bool {
    LinuxSystem {
        roots: Roots::system(),
    }
    .has_uvc()
}

/// What a job leaves: the result, and the modules it loaded.
type Outcome = (Result<Provided, Failed>, Vec<String>);

/// The `done`s waiting for the job running now; `None` when none runs.
static RUNNING: Mutex<Option<Vec<Done>>> = Mutex::new(None);

thread_local! {
    /// The job's thread (UI thread's), for [`cancel`].
    static THREAD: RefCell<Option<JoinHandle<()>>> = const { RefCell::new(None) };
}

/// Starts the job for the driver at `program`; its end goes to the UI
/// thread, which records the modules loaded and calls `done`.
fn run(program: &Path, done: Done) -> bool {
    let program = program.to_path_buf();
    start(move || provision_system(&program), done)
}

/// Runs `job` on a thread of its own, unless one runs: then `done` waits
/// for that one's result. `false` when the thread cannot be spawned.
fn start(job: impl FnOnce() -> Outcome + Send + 'static, done: Done) -> bool {
    {
        let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(waiters) = running.as_mut() {
            waiters.push(done);
            return true;
        }
        *running = Some(vec![done]);
    }
    let ui = window::ui_thread();
    let spawned = std::thread::Builder::new()
        .name("sinden-provision".to_owned())
        .stack_size(update::STACK_SIZE)
        .spawn(move || {
            let (result, loaded) = job();
            let waiters = RUNNING
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
                .unwrap_or_default();
            ui.post(move || {
                kernel_modules::record_loaded(loaded);
                for done in waiters {
                    done(result.clone());
                }
            });
        });
    match spawned {
        Ok(handle) => {
            // the previous one has ended (or is about to): not waited for
            THREAD.with_borrow_mut(|t| *t = Some(handle));
            true
        }
        Err(e) => {
            log::error!("Sinden: cannot start the provisioning thread: {e}");
            *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) = None;
            false
        }
    }
}

/// A fetcher that fails the same way every time (no usable settings).
struct Failing(String);

impl Fetcher for Failing {
    fn open(&self, _: &str) -> io::Result<Box<dyn Read + '_>> {
        Err(io::Error::other(self.0.clone()))
    }
}

/// [`provision`] on the real places: `downloader.ini`'s timeout and proxy,
/// the real `/sys`, `/proc` and card.
fn provision_system(program: &Path) -> (Result<Provided, Failed>, Vec<String>) {
    let setup = Setup::system();
    let (timeout, proxy) = update::config::read(&setup.ini, crate::app::mister::paths::MEDIA_FAT)
        .map_or((180, String::new()), |c| {
            (c.downloader_timeout, c.http_proxy)
        });
    let fetcher: Box<dyn Fetcher> = match NetFetcher::new(timeout, &proxy) {
        Ok(f) => Box::new(f),
        Err(e) => Box::new(Failing(e.to_string())),
    };
    let system = LinuxSystem {
        roots: setup.roots.clone(),
    };
    provision(&Parts {
        program,
        driver: &DriverSetup::system(),
        fetcher: &*fetcher,
        version_of: &sinden_driver::run_version,
        setup: &setup,
        db_url: &kernel_modules::database_url(),
        system: &system,
        clock_usable: &|| update::clock::status(&setup.roots.sys).usable(),
        connected: &crate::core::components::system_status::ip_address_connected,
        clock_timeout: update::CLOCK_TIMEOUT,
        cancel: &CANCEL,
    })
}

/// Set when MiSTerStation quits ([`cancel`]): a job waiting for the clock
/// or transferring stops.
static CANCEL: AtomicBool = AtomicBool::new(false);

/// Stops the job (MiSTerStation's exit, on the UI thread): its waits and
/// transfers end, and its thread is joined for up to two seconds (a
/// connection being opened is not interrupted: the process ends anyway).
pub fn cancel() {
    CANCEL.store(true, Ordering::Relaxed);
    let Some(handle) = THREAD.with_borrow_mut(Option::take) else {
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

/// Everything [`provision`] needs (the tests' fakes).
pub struct Parts<'a> {
    /// The driver's program the Sinden runs.
    pub program: &'a Path,
    /// Where the updater's step installs it (and from where).
    pub driver: &'a DriverSetup,
    pub fetcher: &'a dyn Fetcher,
    /// Runs a program's `--version`.
    pub version_of: &'a dyn Fn(&Path) -> Option<String>,
    /// The card, `downloader.ini`, the temporary folder.
    pub setup: &'a Setup,
    /// The modules database ([`kernel_modules::database_url`]).
    pub db_url: &'a str,
    pub system: &'a dyn System,
    /// Whether the clock is set (HTTPS certificates are checked against it).
    pub clock_usable: &'a dyn Fn() -> bool,
    /// Whether the machine has a network address at all.
    pub connected: &'a dyn Fn() -> bool,
    /// How long to wait for the clock when there is an address.
    pub clock_timeout: Duration,
    /// Set at exit: the wait ends.
    pub cancel: &'a AtomicBool,
}

/// A program that can be run.
fn runnable(program: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(program).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Whether HTTPS can be tried: a source that is not HTTPS needs no clock.
///
/// A MiSTer has no RTC: powered on with the gun plugged, MiSTerStation
/// scans before NTP has set the clock, even with a network. So, in the
/// background job only:
///
/// * **no network address at all** (offline): fails at once;
/// * **an address but the clock not usable yet**: waits for it with the
///   updater's own bounded wait (`clock::wait_until_usable`,
///   [`update::CLOCK_TIMEOUT`], cancelled at exit), then fetches; a
///   timeout is the failure of any download.
///
/// A network that comes up after the plug is not watched: the next plug or
/// start tries again.
fn clock_ok(p: &Parts, url: &str) -> Result<(), String> {
    if !url.starts_with("https") || (p.clock_usable)() {
        return Ok(());
    }
    if !(p.connected)() {
        return Err("the clock is not set and there is no network address".to_owned());
    }
    update::clock::wait_until_usable(p.clock_usable, p.clock_timeout, p.cancel)
        .map_err(|e| e.to_string())
}

/// The job (see the module documentation): the driver, then the modules.
/// Returns what happened and the modules loaded here (in load order).
pub fn provision(p: &Parts) -> (Result<Provided, Failed>, Vec<String>) {
    let mut provided = Provided::default();
    // 1. the driver: nothing else is done without it
    if !runnable(p.program) {
        if p.program != p.driver.program {
            return (
                Err(Failed::Driver(
                    "the program is not the MiSTer's own, it is not downloaded".to_owned(),
                )),
                Vec::new(),
            );
        }
        let installed = clock_ok(p, &p.driver.lock_url)
            .and_then(|()| sinden_driver::install_now(p.driver, p.fetcher, p.version_of, p.cancel));
        match installed {
            Ok(version) => {
                log::info!("Sinden driver: {version} downloaded");
                provided.driver_installed = true;
            }
            Err(e) => return (Err(Failed::Driver(e)), Vec::new()),
        }
    }
    // 2. the camera's modules
    match modules(p) {
        Ok(ours) => {
            provided.modules_loaded = !ours.is_empty();
            (Ok(provided), ours)
        }
        Err(why) => (Err(Failed::Camera(why)), Vec::new()),
    }
}

/// Loads the camera's modules, downloading them first when none are
/// installed for the running kernel. The modules loaded here, or the
/// sentence saying why not.
fn modules(p: &Parts) -> Result<Vec<String>, String> {
    let media_fat = &p.setup.roots.media_fat;
    let loaded = |l: Loaded| match l {
        Loaded::Builtin => Vec::new(),
        Loaded::Modules { ours } => ours,
    };
    let not_loaded = |e: &Error| format!("camera modules not loaded: {e}");
    match kernel_modules::ensure_loaded(p.system, media_fat) {
        Ok(l) => return Ok(loaded(l)),
        Err(Error::NotInstalled | Error::NoModules { .. }) => {}
        Err(e) => return Err(not_loaded(&e)),
    }
    // none installed for this kernel: the database, on its own
    let release = p
        .system
        .running_kernel()
        .map(|k| k.release)
        .unwrap_or_default();
    log::info!("Sinden: no camera modules for kernel {release}, downloading them");
    clock_ok(p, p.db_url)
        .and_then(|()| {
            kernel_modules::install_modules(p.setup, p.db_url, Some(p.fetcher), p.cancel)
        })
        .map_err(|why| {
            format!("no camera modules for kernel {release}, and their download failed: {why}")
        })?;
    match kernel_modules::ensure_loaded(p.system, media_fat) {
        Ok(l) => Ok(loaded(l)),
        Err(Error::NotInstalled | Error::NoModules { .. }) => Err(format!(
            "no camera modules for kernel {release}, and the database has none for it"
        )),
        Err(e) => Err(not_loaded(&e)),
    }
}

#[cfg(test)]
mod tests;
