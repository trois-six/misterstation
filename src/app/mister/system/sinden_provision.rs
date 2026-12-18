//! What a Sinden needs before MiSTerStation serves it: the driver's
//! program (not part of ES nor Batocera).
//!
//! The owner's decision of 2026-11-27: **no internet means no driver, so
//! no Sinden support**. When a Sinden is plugged (`core::sinden`, from the
//! gun manager's scan) and the driver's program is missing or not runnable,
//! `core::sinden` hands one job to [`PROVISION`], on **a thread of its
//! own** (`sinden-provision`: never the UI thread, and not the shared
//! background worker either, which loading screens the user waits on
//! queue behind; once per plug): the program is downloaded by the
//! updater's step (`update::sinden_driver`: `driver.lock`, SHA-256, size
//! bound, `--version`, atomic rename). The result goes back to the UI
//! thread, which starts the driver (or disables the Sinden with one
//! warning).
//!
//! Nothing else is needed: since driver 0.4.0 the driver captures the
//! gun's camera itself over usbfs (`/dev/bus/usb/BBB/DDD`), with no V4L2
//! and no `uvcvideo`, so the stock MiSTer kernel (no media support) serves
//! it as it is. The camera's kernel modules MiSTerStation used to fetch and
//! load for that kernel are gone (the owner's decision of 2026-12-18).
//!
//! The thread is spawned when a plug needs a fetch and ends with the job:
//! none exists while idle. At most one runs: a plug while one runs joins
//! it (its `done` gets the same result, which counts as that plug's one
//! attempt). At exit [`cancel`] stops its waits and transfers and joins it
//! for a moment.
//!
//! # Cost
//!
//! Free without a Sinden: nothing is read until one is plugged. A plug with
//! the program there: nothing here. A plug with it missing: one short-lived
//! thread (512 KB of stack, ending with its job), once, which may download
//! about 1 MB (the driver) over HTTPS; fails at once with no address, route
//! or clock, else at the 15 s connect timeout; no timer, no retry until the
//! next plug.

use std::cell::RefCell;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::update::fetch::{Fetcher, NetFetcher};
use super::update::sinden_driver::{self, DriverSetup};
use super::update::{self, Setup};
use crate::core::sinden::{Done, Provided, Provision};
use crate::core::window;

/// What `core::sinden` is given in MiSTer mode.
pub const PROVISION: Provision = Provision { run };

/// What a job leaves: what was done, or why the driver cannot be had.
type Outcome = Result<Provided, String>;

/// The `done`s waiting for the job running now; `None` when none runs.
static RUNNING: Mutex<Option<Vec<Done>>> = Mutex::new(None);

thread_local! {
    /// The job's thread (UI thread's), for [`cancel`].
    static THREAD: RefCell<Option<JoinHandle<()>>> = const { RefCell::new(None) };
}

/// Starts the job for the driver at `program`; its end goes to the UI
/// thread, which calls `done`.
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
            let result = job();
            let waiters = RUNNING
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
                .unwrap_or_default();
            ui.post(move || {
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
/// the real `/sys` (the clock).
fn provision_system(program: &Path) -> Outcome {
    let setup = Setup::system();
    let (timeout, proxy) = update::config::read(&setup.ini, crate::app::mister::paths::MEDIA_FAT)
        .map_or((180, String::new()), |c| {
            (c.downloader_timeout, c.http_proxy)
        });
    let fetcher: Box<dyn Fetcher> = match NetFetcher::new(timeout, &proxy) {
        Ok(f) => Box::new(f),
        Err(e) => Box::new(Failing(e.to_string())),
    };
    provision(&Parts {
        program,
        driver: &DriverSetup::system(),
        fetcher: &*fetcher,
        version_of: &sinden_driver::run_version,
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

/// The job (see the module documentation): the driver's program, when
/// missing or not runnable, downloaded. What was done, or why the driver
/// cannot be had.
///
/// # Errors
///
/// The program is not the MiSTer's own (never downloaded), or its download
/// failed (no network, no clock, the lock, the hash, the program not
/// running).
pub fn provision(p: &Parts) -> Outcome {
    if runnable(p.program) {
        return Ok(Provided::default());
    }
    if p.program != p.driver.program {
        return Err("the program is not the MiSTer's own, it is not downloaded".to_owned());
    }
    clock_ok(p, &p.driver.lock_url)
        .and_then(|()| sinden_driver::install_now(p.driver, p.fetcher, p.version_of, p.cancel))
        .map(|version| {
            log::info!("Sinden driver: {version} downloaded");
            Provided {
                driver_installed: true,
            }
        })
}

#[cfg(test)]
mod tests;
