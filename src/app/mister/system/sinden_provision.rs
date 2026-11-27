//! What a Sinden needs before MiSTerStation serves it: the driver's program
//! and the camera's kernel modules (not part of ES nor Batocera).
//!
//! The owner's decision of 2026-11-27: **no internet means no modules and
//! no driver, so no Sinden support**. When a Sinden is plugged
//! (`core::sinden`, from the gun manager's scan) and either is missing,
//! `core::sinden` hands one job to [`PROVISION`], on the shared background
//! worker (never the UI thread, once per plug):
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
//! # Cost
//!
//! Free without a Sinden: nothing is read until one is plugged. A plug
//! with both there: one `stat` (`/sys/module/uvcvideo`) when the modules
//! are loaded, else one job that reads and checks them (about 0.6 MB, as
//! before). A plug with something missing: one job on the background
//! worker, once, which may download about 1 MB (the driver) and 2 MB (the
//! three newest kernels' modules) over HTTPS; fails at once with no
//! address, route or clock, else at the 15 s connect timeout; no timer, no
//! retry until the next plug.

use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::Roots;
use super::kernel_modules::{self, Error, LinuxSystem, Loaded, System};
use super::update::fetch::{Fetcher, NetFetcher};
use super::update::sinden_driver::{self, DriverSetup};
use super::update::{self, Setup};
use crate::app::guis::gui_loading::run_in_background;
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

/// Starts the job for the driver at `program`; its end goes to the UI
/// thread, which records the modules loaded and calls `done`.
fn run(program: &Path, done: Done) -> bool {
    let program = program.to_path_buf();
    let ui = window::ui_thread();
    run_in_background(move || {
        let (result, loaded) = provision_system(&program);
        ui.post(move || {
            kernel_modules::record_loaded(loaded);
            done(result);
        });
    });
    true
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
    })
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
}

/// A program that can be run.
fn runnable(program: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(program).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Whether HTTPS can be tried: a source that is not HTTPS needs no clock.
fn clock_ok(url: &str, setup: &Setup) -> Result<(), String> {
    if url.starts_with("https") && !update::clock::status(&setup.roots.sys).usable() {
        return Err("the clock is not set".to_owned());
    }
    Ok(())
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
        let installed = clock_ok(&p.driver.lock_url, p.setup)
            .and_then(|()| sinden_driver::install_now(p.driver, p.fetcher, p.version_of));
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
    let cancel = AtomicBool::new(false);
    clock_ok(p.db_url, p.setup)
        .and_then(|()| kernel_modules::install_modules(p.setup, p.db_url, Some(p.fetcher), &cancel))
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
