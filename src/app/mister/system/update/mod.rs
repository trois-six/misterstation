//! The native updater: Downloader's databases checked and installed by
//! MiSTerStation, Downloader's store kept in Downloader's own format so
//! Downloader (and Update_All) stay usable afterwards (decisions,
//! "Updates"; study, "Updates", waves 6 and 7).
//!
//! * [`config`]: `downloader.ini` and its drop-ins; [`catalog`]: the
//!   list of optional databases OPTIONAL DATABASES offers, read from
//!   Update_All's sources by [`ua_catalog`] and updated by
//!   [`catalog_source`] when the user asks; [`ini_edit`]: their sections
//!   added to and removed from `downloader.ini`.
//! * [`db`]: a database (`db.json`/`db.json.zip`), validated.
//! * [`filter`]: download filters.
//! * [`paths`]: where entries go (SD card, system folder, external drives).
//! * [`store`]: Downloader's local store, its migrations, its fingerprints
//!   and the external drives' stores.
//! * [`importer`]: the update itself; [`check`]: "check for updates".
//! * [`fetch`]: HTTP(S) and local transfers, MD5 and size verified;
//!   [`json`]: the format (zip archives: `core::utils::zip`); [`space`]:
//!   free space; [`clock`]: the wait for a usable clock before HTTPS.
//! * `linux` (cargo feature `mister-linux-update`): the Linux image and
//!   bootloader update.
//! * [`sinden_driver`]: the Sinden light gun driver's program, installed
//!   and updated after the databases once a Sinden was plugged.
//! * [`local`]: START LOCAL MEDIA UPDATE, the same update read from a
//!   folder on the SD card or a USB drive ([`Setup::local`]);
//!   [`release`]: a MiSTerStation release installed from that folder.
//! * [`auto_check`]: the automatic check for updates' MiSTer check
//!   (`app::update_check`), [`run_check`] without a progress card.
//! * [`core_news`]: CORE UPDATES, what changed in the cores the updates
//!   install and the databases list.
//! * [`systems_catalogue`]: a newer MiSTer systems catalogue from
//!   MiSTerStation's releases or a file, without a MiSTerStation release.
//!
//! Nothing runs by itself: a menu calls [`UpdateTask::spawn`] (one worker
//! thread for the whole check or update, ended with it), which reports
//! through a progress card and hands the result to the UI thread. When no
//! update is running there is no thread, file descriptor or timer. The
//! one exception is the automatic check for updates ([`auto_check`]):
//! [`run_check`] on `app::update_check`'s thread, once a day while it is
//! on.

pub mod auto_check;
pub mod catalog;
pub mod catalog_source;
pub mod check;
pub mod clock;
pub mod config;
pub mod core_news;
pub mod db;
pub mod fetch;
pub mod filter;
pub mod importer;
pub mod ini_edit;
pub mod json;
#[cfg(any(feature = "mister-linux-update", test))]
pub mod linux;
pub mod local;
pub mod mister_ini;
pub mod paths;
pub mod ra_main;
pub mod release;
pub mod sinden_driver;
pub mod space;
pub mod store;
pub mod systems_catalogue;
pub mod ua_catalog;
pub mod ua_store;

#[cfg(all(test, feature = "perf-stats"))]
mod mem_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
pub(crate) mod tests;

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::Roots;
use crate::core::components::async_notification_component::AsyncNotificationHandle;
use crate::core::window::UiThread;
use config::{AllowReboot, Config};
use importer::Progress;

/// Stack of the update thread (JSON nesting, zip and LZMA decoders keep
/// their state on the heap).
pub const STACK_SIZE: usize = 512 * 1024;

/// How long a check or update waits for the clock (NTP) before giving up.
pub const CLOCK_TIMEOUT: Duration = Duration::from_secs(90);

/// Set once a file with `reboot: true` (`MiSTer`, `menu.rbf`) is about to
/// be installed, or a new Linux image was, until the system restarts.
static REBOOT_PENDING: AtomicBool = AtomicBool::new(false);

/// The file in `/tmp` (a tmpfs, empty after a reboot) that keeps
/// [`reboot_pending`] true when MiSTerStation restarts before the system
/// does.
pub const REBOOT_MARKER: &str = "misterstation_needs_reboot";

/// Whether the system must restart before anything else: Main_MiSTer or
/// its menu core was replaced. Main can no longer re-`exec` itself (its
/// executable is a deleted inode) and would cold-reset the board on the
/// next `load_core`, so nothing may ask Main to load a core until the
/// restart, which must go through init ([`reboot_via_init`]).
///
/// One atomic load; the first call of the process also looks for
/// [`REBOOT_MARKER`] (one `stat`).
pub fn reboot_pending() -> bool {
    #[cfg(not(test))]
    {
        static MARKER_CHECKED: std::sync::Once = std::sync::Once::new();
        MARKER_CHECKED.call_once(|| {
            if reboot_marked(&Setup::system().tmp) {
                REBOOT_PENDING.store(true, Ordering::Relaxed);
            }
        });
    }
    REBOOT_PENDING.load(Ordering::Relaxed)
}

/// Whether `tmp` holds [`REBOOT_MARKER`].
pub fn reboot_marked(tmp: &Path) -> bool {
    tmp.join(REBOOT_MARKER).exists()
}

/// Makes [`reboot_pending`] true, also for a later MiSTerStation process
/// ([`REBOOT_MARKER`] in `tmp`).
pub fn set_reboot_pending(tmp: &Path) {
    mark_reboot(&REBOOT_PENDING, tmp);
}

fn mark_reboot(flag: &AtomicBool, tmp: &Path) {
    flag.store(true, Ordering::Relaxed);
    if let Err(e) = store::touch(&tmp.join(REBOOT_MARKER)) {
        log::warn!("MiSTer: cannot write the restart marker: {e}");
    }
}

/// The progress of [`run_update`]: sets [`reboot_pending`] as soon as the
/// importer is about to replace a `reboot: true` file.
struct RebootWatch<'a> {
    inner: &'a dyn Progress,
    flag: &'a AtomicBool,
    tmp: &'a Path,
}

impl Progress for RebootWatch<'_> {
    fn step(&self, title: &str) {
        self.inner.step(title);
    }

    fn item(&self, text: &str, percent: i32) {
        self.inner.item(text, percent);
    }

    fn reboot_needed(&self) {
        mark_reboot(self.flag, self.tmp);
        self.inner.reboot_needed();
    }
}

/// Where the updater works.
#[derive(Debug, Clone)]
pub struct Setup {
    pub roots: Roots,
    /// `/media/fat/downloader.ini`.
    pub ini: PathBuf,
    /// `/tmp`: archives being extracted, the run lock, the reboot flag.
    pub tmp: PathBuf,
    /// Skip the free space reservation (Downloader's
    /// `SKIP_FREE_SPACE_CHECKS`).
    pub skip_free_space_checks: bool,
    /// The Sinden driver's program, installed or updated after the
    /// databases ([`sinden_driver`]); `None`: left alone.
    pub sinden_driver: Option<sinden_driver::DriverSetup>,
    /// START LOCAL MEDIA UPDATE: the offline update folder everything is
    /// read from instead of the network ([`local`]); `None`: the network.
    pub local: Option<PathBuf>,
}

impl Setup {
    /// The real layout.
    pub fn system() -> Self {
        Self::for_roots(Roots::system())
    }

    /// `roots`' layout (`downloader.ini` on the SD card, `<root>/tmp`).
    pub fn for_roots(roots: Roots) -> Self {
        Self {
            ini: roots.media_fat.join("downloader.ini"),
            tmp: roots.root.join("tmp"),
            roots,
            skip_free_space_checks: false,
            sinden_driver: None,
            local: None,
        }
    }

    /// Reading everything from the offline update `folder` ([`local`]).
    #[must_use]
    pub fn with_local(mut self, folder: PathBuf) -> Self {
        self.local = Some(folder);
        self
    }

    /// With the Sinden driver's step when a Sinden was ever plugged here
    /// (`core::sinden::ever_seen`) or `SindenDriverInstall` asks (free
    /// otherwise: nothing fetched). On the UI thread (settings).
    #[must_use]
    pub fn with_sinden_driver(mut self) -> Self {
        if crate::core::sinden::ever_seen()
            || crate::core::settings::get_bool(sinden_driver::INSTALL_SETTING)
        {
            self.sinden_driver = Some(sinden_driver::DriverSetup::system());
        }
        self
    }
}

/// Why a check or an update could not run.
#[derive(Debug)]
pub enum UpdateError {
    Config(config::ConfigError),
    /// Downloader or Update_All is running, or another update.
    Busy(String),
    Clock(clock::ClockError),
    Run(importer::RunError),
    /// CORE UPDATES: no database could be read.
    CoreList(String),
    Io(io::Error),
    /// START LOCAL MEDIA UPDATE: the folder is gone or holds nothing to
    /// install.
    Local(local::LocalError),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UpdateError::Config(e) => write!(f, "{e}"),
            UpdateError::Busy(who) => write!(f, "{who} is already running"),
            UpdateError::Clock(e) => write!(f, "{e}"),
            UpdateError::Run(e) => write!(f, "{e}"),
            UpdateError::CoreList(e) => f.write_str(e),
            UpdateError::Io(e) => write!(f, "{e}"),
            UpdateError::Local(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for UpdateError {}

/// An exclusive run: our lock file is held and neither Downloader nor
/// Update_All is running. Released when dropped.
pub struct RunLock {
    file: File,
}

impl Drop for RunLock {
    /// Unlocks before the close: the lock belongs to the open file, which
    /// a child forked meanwhile by another thread shares until its `exec`;
    /// closing only our descriptor would leave the lock held by that copy,
    /// and the next run refused as "Another update".
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// Processes that write the same files (`/proc/<pid>/cmdline` contains
/// one of these, case-insensitively).
const CONCURRENT: [(&str, &str); 3] = [
    ("update_all", "Update_All"),
    ("downloader", "Downloader"),
    ("/update.sh", "Downloader"),
];

/// Who else is updating the card, from `/proc`.
pub fn concurrent_updater(proc_dir: &Path) -> Option<&'static str> {
    let me = std::process::id().to_string();
    for e in std::fs::read_dir(proc_dir).ok()?.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !name.bytes().all(|b| b.is_ascii_digit()) || name == me.as_str() {
            continue;
        }
        let Ok(cmd) = std::fs::read(e.path().join("cmdline")) else {
            continue;
        };
        let cmd = String::from_utf8_lossy(&cmd).to_lowercase();
        if let Some((_, who)) = CONCURRENT.iter().find(|(needle, _)| cmd.contains(needle)) {
            return Some(who);
        }
    }
    None
}

/// Takes the run lock (`<tmp>/misterstation-update.lock`, `flock`), then
/// checks that no Downloader or Update_All is running.
pub fn acquire_lock(setup: &Setup) -> Result<RunLock, UpdateError> {
    // unlocked when dropped, on the refusal below too
    let lock = lock_file(setup)?;
    if let Some(who) = concurrent_updater(&setup.roots.proc_dir) {
        return Err(UpdateError::Busy(who.to_owned()));
    }
    Ok(lock)
}

/// The run lock's file alone (`flock(LOCK_EX | LOCK_NB)`), without
/// looking for Downloader or Update_All: what a MiSTer script's session
/// holds (`system::scripts`), the script being possibly one of them. While
/// it is held, no update of ours starts, and a script does not start while
/// one runs.
///
/// # Errors
///
/// [`UpdateError::Busy`] while the lock is held, [`UpdateError::Io`] when
/// its file cannot be made.
pub fn lock_file(setup: &Setup) -> Result<RunLock, UpdateError> {
    std::fs::create_dir_all(&setup.tmp).map_err(UpdateError::Io)?;
    let file =
        File::create(setup.tmp.join("misterstation-update.lock")).map_err(UpdateError::Io)?;
    if file.try_lock().is_err() {
        return Err(UpdateError::Busy("Another update".to_owned()));
    }
    Ok(RunLock { file })
}

/// Runs `f` holding the run lock ([`acquire_lock`]): the Linux update.
pub fn with_run_lock<T>(setup: &Setup, f: impl FnOnce() -> T) -> Result<T, UpdateError> {
    let _lock = acquire_lock(setup)?;
    Ok(f())
}

/// Reads the configuration and the connected drives.
fn prepare(setup: &Setup) -> Result<(Config, Vec<String>, String), UpdateError> {
    // the defaults are real paths too (the card), like the INI's settings:
    // mapped once, below
    let mut config = config::read(&setup.ini, crate::app::mister::paths::MEDIA_FAT)
        .map_err(UpdateError::Config)?;
    // `base_path` settings are real paths: map them into the roots
    config.base_path = map_path(&setup.roots, &config.base_path);
    config.base_system_path = map_path(&setup.roots, &config.base_system_path);
    let mounts = std::fs::read_to_string(setup.roots.proc_dir.join("mounts")).unwrap_or_default();
    let roots = setup.roots.clone();
    let drives = paths::connected_drives(&mounts, &|d| map_path(&roots, d));
    Ok((config, drives, mounts))
}

fn map_path(roots: &Roots, p: &str) -> String {
    roots.map(p).to_string_lossy().into_owned()
}

fn store_paths(config: &Config) -> store::StorePaths {
    store::StorePaths {
        system: PathBuf::from(&config.base_system_path),
        stem: config.config_stem(),
    }
}

/// Waits for a usable clock (`timeout` at most) when a database is
/// fetched over HTTPS.
fn wait_for_clock(
    setup: &Setup,
    config: &Config,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<(), UpdateError> {
    if !config
        .databases
        .iter()
        .any(|d| d.db_url.starts_with("https"))
    {
        return Ok(());
    }
    let sys = setup.roots.sys.clone();
    clock::wait_until_usable(&|| clock::status(&sys).usable(), timeout, cancel)
        .map_err(UpdateError::Clock)
}

/// Runs `f` with what reading the databases needs (`fetcher`, else the
/// network): the checks, which hold no lock and install nothing.
fn with_read_env<T>(
    setup: &Setup,
    (config, drives, mounts): (&Config, Vec<String>, String),
    fetcher: Option<&dyn fetch::Fetcher>,
    progress: &dyn Progress,
    cancel: &AtomicBool,
    f: impl FnOnce(&importer::Env) -> T,
) -> Result<T, UpdateError> {
    let net;
    let fetcher = match fetcher {
        Some(f) => f,
        None => {
            net = fetch::NetFetcher::new(config.downloader_timeout, &config.http_proxy)
                .map_err(UpdateError::Io)?;
            &net
        }
    };
    let roots = setup.roots.clone();
    let map = move |p: &str| map_path(&roots, p);
    Ok(f(&importer::Env {
        config,
        fetcher,
        space: &space::Statvfs,
        drives,
        mounts,
        map: &map,
        tmp_dir: setup.tmp.clone(),
        cancel,
        progress,
        skip_free_space_checks: setup.skip_free_space_checks,
    }))
}

/// Checks for updates (read-only). Blocking: call it on a worker thread.
pub fn run_check(
    setup: &Setup,
    fetcher: Option<&dyn fetch::Fetcher>,
    progress: &dyn Progress,
    cancel: &AtomicBool,
) -> Result<check::CheckReport, UpdateError> {
    let (config, drives, mounts) = prepare(setup)?;
    wait_for_clock(setup, &config, CLOCK_TIMEOUT, cancel)?;
    let read = (&config, drives, mounts);
    with_read_env(setup, read, fetcher, progress, cancel, |env| {
        check::check(env, &store_paths(&config), &setup.roots.root)
    })
}

/// Reads the databases for CORE UPDATES ([`core_news::refresh`]).
/// Blocking: call it on a worker thread. `online`: whether MiSTer has a
/// network address; the databases on the network fail at once without one.
pub fn run_core_list(
    setup: &Setup,
    fetcher: Option<&dyn fetch::Fetcher>,
    online: bool,
    progress: &dyn Progress,
    cancel: &AtomicBool,
) -> Result<core_news::Refreshed, UpdateError> {
    let (config, drives, mounts) = prepare(setup)?;
    if online {
        wait_for_clock(setup, &config, catalog_source::CLOCK_WAIT, cancel)?;
    }
    let read = (&config, drives, mounts);
    with_read_env(setup, read, fetcher, progress, cancel, |env| {
        core_news::refresh(env, &setup.roots, catalog_source::now(), online)
    })?
    .map_err(UpdateError::CoreList)
}

/// What CORE UPDATES shows ([`core_news::load`]): `fresh`, the result of
/// [`run_core_list`], instead of the saved list. No network. Blocking.
#[must_use]
pub fn core_news(setup: &Setup, fresh: Option<core_news::Refreshed>) -> core_news::CoreNews {
    let config = prepare(setup)
        .map(|(config, _, _)| config)
        .unwrap_or_else(|e| {
            log::warn!("MiSTer: core list: {e}");
            let base = setup.roots.media_fat.to_string_lossy();
            Config::defaults(&base, setup.ini.clone())
        });
    core_news::load(&setup.roots, &config, &store_paths(&config), fresh)
}

/// What an update did, and what should follow.
#[derive(Debug, Clone)]
pub struct UpdateOutcome {
    pub report: importer::Report,
    pub reboot: RebootAdvice,
    /// A Linux release newer than `/MiSTer.version`, offered by the first
    /// database (INI order) that has one: `(current, version)`. Installing
    /// it is a separate, confirmed step (`linux`).
    pub linux: Option<(String, String)>,
    /// The Sinden driver's step, when it ran ([`Setup::sinden_driver`]).
    pub sinden_driver: Option<Result<sinden_driver::DriverUpdate, String>>,
    /// The offline update folder the update read ([`Setup::local`]): the
    /// Linux release it offers comes from there too.
    pub local: Option<PathBuf>,
    /// The databases of `downloader.ini` the offline update folder did not
    /// hold: left as they are.
    pub not_in_folder: Vec<String>,
    /// The MiSTerStation release of the offline update folder, when it had
    /// one ([`release::install`]).
    pub misterstation: Option<Result<release::Installed, String>>,
}

/// Installs every database's updates. Blocking: call it on a worker
/// thread (see [`UpdateTask`]).
///
/// With [`Setup::local`] (START LOCAL MEDIA UPDATE), everything is read
/// from that folder ([`local::MirrorFetcher`], unless `fetcher` is given):
/// the databases of `downloader.ini` it holds (the others are left alone
/// and named in [`UpdateOutcome::not_in_folder`]), the Sinden driver's
/// step, then its MiSTerStation release ([`release::install`]); no network
/// and no wait for the clock.
pub fn run_update(
    setup: &Setup,
    fetcher: Option<&dyn fetch::Fetcher>,
    progress: &dyn Progress,
    cancel: &AtomicBool,
) -> Result<UpdateOutcome, UpdateError> {
    let _lock = acquire_lock(setup)?;
    let (mut config, drives, mounts) = prepare(setup)?;
    let net;
    let mirror;
    let mut plan = None;
    let fetcher = if let Some(folder) = &setup.local {
        // fails before anything is written: the drive was removed, or the
        // folder holds nothing for this MiSTer
        let p = local::plan(folder, &config).map_err(UpdateError::Local)?;
        config.databases.clone_from(&p.databases);
        plan = Some(p);
        mirror = local::MirrorFetcher::new(folder);
        fetcher.unwrap_or(&mirror)
    } else {
        wait_for_clock(setup, &config, CLOCK_TIMEOUT, cancel)?;
        match fetcher {
            Some(f) => f,
            None => {
                net = fetch::NetFetcher::new(config.downloader_timeout, &config.http_proxy)
                    .map_err(UpdateError::Io)?;
                &net
            }
        }
    };
    let roots = setup.roots.clone();
    let map = move |p: &str| map_path(&roots, p);
    // Quality fix: the flag was set when the whole update had ended (and
    // never when saving the store failed), so a core launched while it
    // ran, after `MiSTer` was replaced, cold-reset the board
    let progress = RebootWatch {
        inner: progress,
        flag: &REBOOT_PENDING,
        tmp: &setup.tmp,
    };
    let env = importer::Env {
        config: &config,
        fetcher,
        space: &space::Statvfs,
        drives,
        mounts,
        map: &map,
        tmp_dir: setup.tmp.clone(),
        cancel,
        progress: &progress,
        skip_free_space_checks: setup.skip_free_space_checks,
    };
    // a local folder with a release alone: no database to run, the store
    // is left as it is
    let report = if config.databases.is_empty() {
        importer::Report::default()
    } else {
        importer::run(&env, &store_paths(&config)).map_err(UpdateError::Run)?
    };
    let now = catalog_source::now();
    let cores: Vec<core_news::InstalledCore> = report
        .installed_cores
        .iter()
        .map(|(db, path, previous)| core_news::InstalledCore {
            at: now,
            db: db.clone(),
            path: path.clone(),
            previous: previous.clone(),
        })
        .collect();
    core_news::record_installed(&setup.roots, &cores);
    if report.needs_reboot {
        set_reboot_pending(&setup.tmp);
    }
    let linux = if config.update_linux {
        linux_offer(&report.installed_dbs, &setup.roots.root)
    } else {
        None
    };
    let reboot = reboot_advice(config.allow_reboot, false, report.needs_reboot);
    if matches!(reboot, RebootAdvice::Recommended { .. }) {
        let _ = store::touch(&setup.tmp.join("MiSTer_downloader_needs_reboot"));
    }
    let sinden_driver = setup
        .sinden_driver
        .as_ref()
        // offline: only when the folder has the driver (prepared with it)
        .filter(|d| setup.local.is_none() || fetcher_has(fetcher, &d.lock_url))
        .map(|driver| {
            progress.step("Sinden driver");
            let result =
                sinden_driver::update(driver, fetcher, &sinden_driver::run_version, cancel);
            match &result {
                Ok(sinden_driver::DriverUpdate::UpToDate(v)) => {
                    log::info!("MiSTer: the Sinden driver {v} is up to date");
                }
                Ok(sinden_driver::DriverUpdate::Installed { version, .. }) => {
                    log::info!("MiSTer: Sinden driver {version} installed");
                }
                Err(e) => log::warn!("MiSTer: Sinden driver: {e}"),
            }
            result
        });
    let (not_in_folder, tarball) = plan.map_or((Vec::new(), None), |p| (p.missing, p.release));
    let misterstation = tarball.map(|tarball| {
        progress.step("MiSTerStation");
        release::install(
            &tarball,
            &release::ReleaseSetup::for_roots(&setup.roots),
            cancel,
        )
    });
    Ok(UpdateOutcome {
        report,
        reboot,
        linux,
        sinden_driver,
        local: setup.local.clone(),
        not_in_folder,
        misterstation,
    })
}

/// Whether `url` can be opened (a local update's optional files).
fn fetcher_has(fetcher: &dyn fetch::Fetcher, url: &str) -> bool {
    fetcher
        .open(url.strip_prefix("file://").unwrap_or(url))
        .is_ok()
}

/// Whether a database may offer a Linux release (its `linux` entry).
///
/// Downloader bug fixed: Downloader takes the `linux` entry of any
/// database (it only gives up when several have one), so a third-party
/// database in `downloader.ini`, or whoever controls it, could install its
/// own kernel, root file system and bootloader with one confirmation. As
/// for `MiSTer` and `menu.rbf` ([`db::validate_path`]), only Distribution
/// (`distribution_mister`, which Update_All's alternative main databases
/// also use as their id) may: the others' `linux` entries are ignored.
pub fn may_offer_linux(db_id: &str) -> bool {
    db_id == config::DISTRIBUTION_MISTER_DB_ID
}

/// The `linux` entry of the processed database allowed to offer one
/// ([`may_offer_linux`]).
pub fn linux_entry(installed: &[importer::InstalledDb]) -> Option<&json::Json> {
    installed
        .iter()
        .find(|d| may_offer_linux(&d.db_id))?
        .linux
        .as_ref()
}

/// The Linux release to offer: Distribution's `linux` entry
/// ([`linux_entry`]), when its version differs from `/MiSTer.version`.
pub fn linux_offer(installed: &[importer::InstalledDb], root: &Path) -> Option<(String, String)> {
    let version = linux_entry(installed)?.str_of("version")?;
    let chars: Vec<char> = version.chars().collect();
    let short: String = chars[chars.len().saturating_sub(6)..].iter().collect();
    let current = check::current_linux_version(root);
    (current != short).then_some((current, short))
}

/// What to do after an update (Downloader's reboot calculation with
/// `allow_reboot`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebootAdvice {
    None,
    /// Restart now (`allow_reboot` allows it).
    Reboot {
        linux: bool,
    },
    /// Tell the user a restart is needed (`allow_reboot` forbids doing
    /// it); Downloader's `/tmp/MiSTer_downloader_needs_reboot` is written.
    Recommended {
        linux: bool,
    },
}

/// Downloader's `RebootCalculator`.
pub fn reboot_advice(allow: AllowReboot, linux: bool, files: bool) -> RebootAdvice {
    let (will, should) = match allow {
        AllowReboot::Never => (false, linux || files),
        AllowReboot::OnlyAfterLinuxUpdate => (linux, files),
        AllowReboot::Always => (linux || files, false),
    };
    if will {
        RebootAdvice::Reboot { linux }
    } else if should {
        RebootAdvice::Recommended { linux }
    } else {
        RebootAdvice::None
    }
}

/// Restarts the system through BusyBox init (`sync`, then `SIGTERM` to
/// PID 1: init runs `rcK` and unmounts before rebooting). Never Main's
/// own restart and never `reboot(2)` directly (study, "Power").
pub fn reboot_via_init() -> io::Result<()> {
    rustix::fs::sync();
    crate::core::sys::process::kill(1, libc::SIGTERM)
}

/// Progress shown on a Batocera-style progress card (title: the step,
/// text: the file, bar: the percentage).
pub struct CardProgress(pub AsyncNotificationHandle);

impl Progress for CardProgress {
    fn step(&self, title: &str) {
        self.0.update_title(title);
    }

    fn item(&self, text: &str, percent: i32) {
        self.0.update_text(text, "");
        self.0.update_percent(percent);
    }
}

/// Which job a task runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Check,
    Update,
    /// CORE UPDATES' REFRESH ([`run_core_list`]).
    CoreList,
}

/// A finished task's result.
#[derive(Debug)]
pub enum TaskResult {
    Check(Result<check::CheckReport, UpdateError>),
    Update(Result<Box<UpdateOutcome>, UpdateError>),
    CoreList(Result<core_news::Refreshed, UpdateError>),
}

/// What runs on the UI thread when a task ends.
pub type DoneCallback = Box<dyn FnOnce(&TaskResult) + Send>;

/// A check or an update on its own thread.
pub struct UpdateTask {
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<TaskResult>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl UpdateTask {
    /// Starts `job`. Progress goes to a card created through `ui` (or
    /// nowhere); `on_done` gets the result on the UI thread (or on the
    /// task's thread without `ui`); [`Self::take`] gives it too.
    pub fn spawn(
        job: Job,
        setup: Setup,
        ui: Option<UiThread>,
        on_done: Option<DoneCallback>,
    ) -> io::Result<Self> {
        let progress: Box<dyn Progress> = match &ui {
            Some(ui) => Box::new(CardProgress(ui.create_async_notification(true))),
            None => Box::new(importer::NoProgress),
        };
        Self::spawn_with(job, setup, progress, None, move |slot| {
            let Some(done) = on_done else { return };
            let call = move |slot: &Mutex<Option<TaskResult>>| {
                if let Some(r) = slot.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
                    done(r);
                }
            };
            match ui {
                Some(ui) => {
                    let slot = slot.clone();
                    ui.post(move || call(&slot));
                }
                None => call(slot),
            }
        })
    }

    /// [`Self::spawn`] with any progress sink and fetcher (tests).
    pub fn spawn_with(
        job: Job,
        setup: Setup,
        progress: Box<dyn Progress>,
        fetcher: Option<Arc<dyn fetch::Fetcher>>,
        finish: impl FnOnce(&Arc<Mutex<Option<TaskResult>>>) + Send + 'static,
    ) -> io::Result<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let result: Arc<Mutex<Option<TaskResult>>> = Arc::new(Mutex::new(None));
        let (c, slot) = (cancel.clone(), result.clone());
        let thread = std::thread::Builder::new()
            .name("misterstation-update".into())
            .stack_size(STACK_SIZE)
            .spawn(move || {
                let f = fetcher.as_deref();
                let r = match job {
                    Job::Check => TaskResult::Check(run_check(&setup, f, progress.as_ref(), &c)),
                    Job::Update => TaskResult::Update(
                        run_update(&setup, f, progress.as_ref(), &c).map(Box::new),
                    ),
                    Job::CoreList => {
                        let online = crate::core::components::system_status::ip_address_connected();
                        let p = progress.as_ref();
                        TaskResult::CoreList(run_core_list(&setup, f, online, p, &c))
                    }
                };
                progress.item("", -1);
                drop(progress);
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
                finish(&slot);
            })?;
        Ok(Self {
            cancel,
            result,
            thread: Some(thread),
        })
    }

    /// Asks the task to stop: transfers end within one read, what was
    /// installed is recorded in the store.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }

    /// The result, once finished.
    pub fn take(&self) -> Option<TaskResult> {
        if !self.is_finished() {
            return None;
        }
        self.result
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl Drop for UpdateTask {
    /// Dropping a running task cancels it and waits for it (at most one
    /// read, or the file being written).
    fn drop(&mut self) {
        self.cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
