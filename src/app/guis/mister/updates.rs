//! UPDATES (SYSTEM SETTINGS) and UPDATES & DOWNLOADS (main menu): Batocera's
//! update menu on MiSTer, over the native updater (Downloader's databases
//! of `downloader.ini`, Downloader's store kept in its own format).
//!
//! * CHECK FOR UPDATES: per database, up to date or how many files would
//!   change, and whether another Linux release is offered.
//! * START UPDATE: installs everything, with Batocera's progress card
//!   (the database or archive, the file, a bar). The update keeps running
//!   when the menus are closed; the card follows it.
//! * After an update that replaced Main_MiSTer or its menu core, MiSTer
//!   must restart before a game starts (Main could only cold-reset the
//!   board): the menu asks to restart now, and keeps a RESTART MISTER
//!   entry until then.
//! * START LOCAL MEDIA UPDATE (Batocera's entry): the same update read
//!   from a `misterstation-offline-update` folder on the SD card, a USB
//!   drive or a share, picked in LOCAL MEDIA UPDATE (the folders found when
//!   it opens, with what each holds) after Batocera's question REALLY
//!   UPDATE FROM LOCAL MEDIA?, with no network at all. A MiSTerStation
//!   release in the folder is installed too, then a restart is offered.
//! * OPTIONAL DATABASES (`optional_databases.rs`): Batocera's content
//!   downloader, the well-known optional databases added to or removed
//!   from `downloader.ini`; START UPDATE installs them.
//! * CORE UPDATES (`core_updates.rs`): what changed in the cores the
//!   updates installed and the databases list.
//! * SYSTEMS CATALOGUE (`systems_catalogue.rs`): the MiSTer systems
//!   catalogue in use, a newer one from MiSTerStation's releases or a
//!   file, the rollbacks.
//! * LINUX UPDATE (cargo feature `mister-linux-update`): every safeguard
//!   of the updater is shown with its state (memory, free space, boot
//!   disk layout, checksums, previous system kept, bootloader read back,
//!   settings re-applied, clean restart), and the install starts only
//!   after a final explicit confirmation.
//!
//! Cost: nothing until opened; opening reads `downloader.ini` (and its
//! drop-ins) on the background worker; LOCAL MEDIA UPDATE looks for its
//! folders only when it opens (one `stat` per drive). A check or an update
//! is one thread for its duration (`UpdateTask`); no thread, timer or
//! descriptor otherwise.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::system_screen::{self, Loaded};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::info::StorageKind;
use crate::app::mister::system::update::catalog;
use crate::app::mister::system::update::catalog_source::{
    self, CatalogError, CatalogUpdated, FoundFile,
};
use crate::app::mister::system::update::check::{self, CheckReport, DbState};
use crate::app::mister::system::update::core_news;
use crate::app::mister::system::update::ini_edit::{self, Removed};
use crate::app::mister::system::update::local::LocalSource;
use crate::app::mister::system::update::mister_ini;
use crate::app::mister::system::update::ua_store;
use crate::app::mister::system::update::{
    self, Job, RebootAdvice, Setup, TaskResult, UpdateOutcome, UpdateTask, config,
};
use crate::core::locale::{self, tr};
use crate::core::utils::string_util::to_upper;
use crate::core::window;

#[cfg(any(feature = "mister-linux-update", test))]
use crate::app::mister::system::update::linux::{LinuxError, LinuxUpdated, Release};

/// What the screen shows besides the results of the jobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overview {
    /// `/MiSTer.version`.
    pub linux_version: String,
    /// The databases of `downloader.ini`: `(id, description)`; the error
    /// when the file cannot be read.
    pub databases: Result<Vec<(String, String)>, String>,
    /// Main_MiSTer or its menu core was replaced: restart before anything.
    pub reboot_pending: bool,
    /// The MiSTer systems catalogues (SYSTEMS CATALOGUE's row).
    pub catalogue: Option<crate::app::mister::system::update::systems_catalogue::State>,
}

/// A finished check or update.
#[derive(Debug, Clone)]
pub enum Outcome {
    Check(Result<CheckReport, String>),
    Update(Result<Box<UpdateOutcome>, String>),
    CoreList(Result<core_news::Refreshed, String>),
}

impl Outcome {
    /// From the updater's result.
    pub fn from_task(result: &TaskResult) -> Self {
        match result {
            TaskResult::Check(r) => Self::Check(r.as_ref().cloned().map_err(ToString::to_string)),
            TaskResult::Update(r) => Self::Update(match r {
                Ok(o) => Ok(o.clone()),
                Err(e) => Err(e.to_string()),
            }),
            TaskResult::CoreList(r) => {
                Self::CoreList(r.as_ref().cloned().map_err(ToString::to_string))
            }
        }
    }
}

/// What a finished job hands back (on the GUI thread).
pub type JobDone = Box<dyn FnOnce(Outcome) + Send>;

/// What the Linux update checks before anything is written.
#[cfg(any(feature = "mister-linux-update", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxChecks {
    /// `/MiSTer.version`.
    pub current: String,
    /// `MemAvailable`, bytes.
    pub memory: Option<u64>,
    /// Free space on the SD card, bytes.
    pub free: Option<u64>,
    /// Space the update needs.
    pub needed: u64,
    /// The boot disk's layout and bootloader partition.
    pub boot_disk: Result<(), String>,
}

#[cfg(any(feature = "mister-linux-update", test))]
impl LinuxChecks {
    pub fn memory_ok(&self) -> bool {
        self.memory
            .is_some_and(|m| m >= update::linux::MEMORY_NEEDED)
    }

    pub fn space_ok(&self) -> bool {
        self.free.is_some_and(|f| f >= self.needed)
    }

    /// Every check passed: the install is offered.
    pub fn ok(&self) -> bool {
        self.memory_ok() && self.space_ok() && self.boot_disk.is_ok()
    }
}

/// What a finished Linux update hands back (on the GUI thread).
#[cfg(any(feature = "mister-linux-update", test))]
pub type LinuxDone = Box<dyn FnOnce(Result<LinuxUpdated, LinuxError>) + Send>;

/// What the screens need from the system (a fake in tests).
pub trait UpdatesBackend: Send + Sync {
    fn overview(&self) -> Overview;
    /// Starts a check or an update; `done` runs on the GUI thread.
    fn start(&self, job: Job, done: JobDone) -> Result<(), String>;
    /// Asks the running job (or Linux update) to stop.
    fn cancel(&self);
    /// Restarts the system through init.
    fn restart(&self) -> Result<(), String>;
    /// The list of optional databases in use, and where each database is
    /// listed (background).
    fn optional_databases(&self) -> super::optional_databases::Listing;
    /// Update_All's saved box styles of the artwork packs, for GAME
    /// ARTWORK DATABASES' style picker (background; none when its store
    /// cannot be read).
    fn box_styles(&self) -> ua_store::ArtworkStyles;
    /// Adds the database `section` at `db_url` to `downloader.ini`
    /// (background).
    ///
    /// # Errors
    ///
    /// Why the file was left unchanged (an update runs, it cannot be
    /// read or written, the database is listed already), as shown.
    fn add_database(&self, section: &str, db_url: &str) -> Result<(), String>;
    /// Removes the database `section` from `downloader.ini` (background).
    ///
    /// # Errors
    ///
    /// Why the file was left unchanged (an update runs, it cannot be
    /// read or written, only a drop-in file lists the database), as shown.
    fn remove_database(&self, section: &str) -> Result<Removed, String>;
    /// UPDATE THE LIST: Update_All's latest release (background).
    ///
    /// # Errors
    ///
    /// Why the list in use was kept.
    fn update_catalog(&self) -> Result<CatalogUpdated, CatalogError>;
    /// LOAD THE LIST FROM A FILE: the `update_all.pyz` at `path`
    /// (background).
    ///
    /// # Errors
    ///
    /// Why the list in use was kept.
    fn load_catalog(&self, path: &Path) -> Result<CatalogUpdated, CatalogError>;
    /// The `update_all.pyz` files of the SD card and the drives
    /// (background).
    fn catalog_files(&self) -> Vec<FoundFile>;
    /// The database files of the offline update folders (background).
    fn database_files(&self) -> Vec<FoundFile>;
    /// The `db_id` of the database file at `path` (background).
    ///
    /// # Errors
    ///
    /// Why it cannot be read, as shown.
    fn database_id(&self, path: &Path) -> Result<String, String>;
    /// Checks the Linux update's preconditions (background).
    #[cfg(any(feature = "mister-linux-update", test))]
    fn linux_checks(&self, release: &Release) -> LinuxChecks;
    /// Starts the Linux update, read from the offline update folder
    /// `local` when the release came from one; `done` runs on the GUI
    /// thread.
    ///
    /// # Errors
    ///
    /// Why the update could not start, as shown.
    #[cfg(any(feature = "mister-linux-update", test))]
    fn linux_start(
        &self,
        release: Release,
        local: Option<PathBuf>,
        done: LinuxDone,
    ) -> Result<(), String>;
    /// The offline update folders of the card and the drives, with what
    /// each holds (background).
    fn local_sources(&self) -> Vec<LocalSource>;
    /// Starts START LOCAL MEDIA UPDATE from `folder`; `done` runs on the
    /// GUI thread.
    ///
    /// # Errors
    ///
    /// Why the update could not start (its thread), as shown.
    fn start_local(&self, folder: PathBuf, done: JobDone) -> Result<(), String>;
    /// What CORE UPDATES shows, `fresh` being its REFRESH's result
    /// (background, no network).
    fn core_news(&self, fresh: Option<core_news::Refreshed>) -> core_news::CoreNews;
    /// The user saw `list`: CORE UPDATES compares the next one with it
    /// (written in the background).
    fn core_news_seen(&self, list: core_news::CoreList);
}

/// The real system.
#[derive(Default)]
pub struct SystemUpdates {
    task: Mutex<Option<UpdateTask>>,
    #[cfg(any(feature = "mister-linux-update", test))]
    linux_cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl SystemUpdates {
    /// Starts `job` on `setup` (START UPDATE's or the local one's).
    fn spawn(&self, job: Job, setup: Setup, done: JobDone) -> Result<(), String> {
        let mut task = self.task.lock().unwrap_or_else(PoisonError::into_inner);
        // the previous task has ended: join it
        drop(task.take());
        let on_done: update::DoneCallback = Box::new(move |r: &TaskResult| {
            // a new Sinden driver: the running one replaced
            if let TaskResult::Update(Ok(o)) = r
                && matches!(
                    o.sinden_driver,
                    Some(Ok(update::sinden_driver::DriverUpdate::Installed { .. }))
                )
            {
                crate::core::sinden::restart();
            }
            done(Outcome::from_task(r));
        });
        *task = Some(
            UpdateTask::spawn(job, setup, Some(window::ui_thread()), Some(on_done))
                .map_err(|e| e.to_string())?,
        );
        Ok(())
    }
}

impl UpdatesBackend for SystemUpdates {
    fn overview(&self) -> Overview {
        let setup = Setup::system();
        let base = setup.roots.media_fat.to_string_lossy().into_owned();
        Overview {
            linux_version: check::current_linux_version(&setup.roots.root)
                .trim()
                .to_owned(),
            databases: config::read(&setup.ini, &base)
                .map(|c| {
                    c.databases
                        .into_iter()
                        .map(|d| {
                            let description = d.description.unwrap_or_default();
                            (d.id, description)
                        })
                        .collect()
                })
                .map_err(|e| e.to_string()),
            reboot_pending: update::reboot_pending(),
            catalogue: Some(super::systems_catalogue::CatalogueBackend::state(
                &super::systems_catalogue::SystemCatalogue,
            )),
        }
    }

    fn start(&self, job: Job, done: JobDone) -> Result<(), String> {
        self.spawn(job, Setup::system().with_sinden_driver(), done)
    }

    fn local_sources(&self) -> Vec<LocalSource> {
        let setup = Setup::system();
        let base = setup.roots.media_fat.to_string_lossy().into_owned();
        // an unreadable downloader.ini: the folders are still listed
        let config = config::read(&setup.ini, &base).ok();
        update::local::find_sources(&setup.roots, config.as_ref())
    }

    fn start_local(&self, folder: PathBuf, done: JobDone) -> Result<(), String> {
        self.spawn(
            Job::Update,
            Setup::system().with_sinden_driver().with_local(folder),
            done,
        )
    }

    fn core_news(&self, fresh: Option<core_news::Refreshed>) -> core_news::CoreNews {
        update::core_news(&Setup::system(), fresh)
    }

    fn core_news_seen(&self, list: core_news::CoreList) {
        let write = move || core_news::mark_seen(&Setup::system().roots, &list);
        if let Err(e) = std::thread::Builder::new()
            .name("misterstation-seen".into())
            .spawn(write)
        {
            log::warn!("MiSTer: core list: {e}");
        }
    }

    fn cancel(&self) {
        if let Some(task) = self
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            task.cancel();
        }
        #[cfg(any(feature = "mister-linux-update", test))]
        self.linux_cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    fn restart(&self) -> Result<(), String> {
        update::reboot_via_init().map_err(|e| e.to_string())
    }

    fn optional_databases(&self) -> super::optional_databases::Listing {
        let setup = Setup::system();
        let base = setup.roots.media_fat.to_string_lossy().into_owned();
        let in_use = catalog::load(&catalog::cache_path(&setup.roots));
        let places = config::read(&setup.ini, &base)
            .map(|c| in_use.catalog.places(&c))
            .map_err(|e| e.to_string());
        super::optional_databases::Listing {
            in_use,
            places,
            box_styles: ua_store::ArtworkStyles::default(),
        }
    }

    fn box_styles(&self) -> ua_store::ArtworkStyles {
        let root = Setup::system().roots.media_fat;
        ua_store::artwork_styles(&root).unwrap_or_else(|e| {
            log::warn!("MiSTer: Update_All's artwork styles not read: {e}");
            ua_store::ArtworkStyles::default()
        })
    }

    fn add_database(&self, section: &str, db_url: &str) -> Result<(), String> {
        let setup = Setup::system();
        let base = setup.roots.media_fat.to_string_lossy().into_owned();
        // under the run lock: not while Downloader or Update_All runs
        update::with_run_lock(&setup, || {
            ini_edit::add_database(&setup.ini, &base, section, db_url)
                .map_err(|e| e.to_string())?;
            // a reviewed database's MiSTer.ini lines ([RA_*] main=MiSTer_RA);
            // a failure takes the database back out
            let mister_ini = setup.roots.media_fat.join("MiSTer.ini");
            if let Err(e) = mister_ini::add(&mister_ini, catalog::ini_edits(section)) {
                let _ = ini_edit::remove_database(&setup.ini, &base, section);
                return Err(format!("MiSTer.ini: {e}"));
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?
    }

    fn remove_database(&self, section: &str) -> Result<Removed, String> {
        let setup = Setup::system();
        let base = setup.roots.media_fat.to_string_lossy().into_owned();
        update::with_run_lock(&setup, || {
            // a pack: Update_All's "select all" of its kind turned off
            // first (as Update_All's screen does), else its next run would
            // add it back; a store that cannot be changed changes nothing
            ua_store::database_removed(&setup.roots.media_fat, section)
                .map_err(|e| format!("{}: {e}", ua_store::UA_STORE))?;
            let removed =
                ini_edit::remove_database(&setup.ini, &base, section).map_err(|e| e.to_string())?;
            let mister_ini = setup.roots.media_fat.join("MiSTer.ini");
            mister_ini::remove(&mister_ini, catalog::ini_edits(section))
                .map_err(|e| format!("MiSTer.ini: {e}"))?;
            Ok(removed)
        })
        .map_err(|e| e.to_string())?
    }

    fn update_catalog(&self) -> Result<CatalogUpdated, CatalogError> {
        let setup = Setup::system();
        let base = setup.roots.media_fat.to_string_lossy().into_owned();
        // Downloader's timeouts and proxy
        let (timeout, proxy) = config::read(&setup.ini, &base).map_or_else(
            |_| {
                (
                    config::Config::defaults(&base, setup.ini.clone()).downloader_timeout,
                    String::new(),
                )
            },
            |c| (c.downloader_timeout, c.http_proxy),
        );
        let fetcher = update::fetch::NetFetcher::new(timeout, &proxy)
            .map_err(|e| CatalogError::Fetch(e.to_string()))?;
        let sys = setup.roots.sys.clone();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        catalog_source::update_from_network(
            &fetcher,
            &catalog::cache_path(&setup.roots),
            crate::core::components::system_status::ip_address_connected(),
            &|| {
                update::clock::wait_until_usable(
                    &|| update::clock::status(&sys).usable(),
                    catalog_source::CLOCK_WAIT,
                    &cancel,
                )
                .is_ok()
            },
            catalog_source::now(),
            &cancel,
        )
    }

    fn load_catalog(&self, path: &Path) -> Result<CatalogUpdated, CatalogError> {
        let setup = Setup::system();
        let (new, origin) = catalog_source::read_pyz(path, catalog_source::now())?;
        catalog_source::save_new(&catalog::cache_path(&setup.roots), new, origin)
    }

    fn catalog_files(&self) -> Vec<FoundFile> {
        catalog_source::catalog_files(&Setup::system().roots)
    }

    fn database_files(&self) -> Vec<FoundFile> {
        catalog_source::database_files(&Setup::system().roots)
    }

    fn database_id(&self, path: &Path) -> Result<String, String> {
        catalog_source::database_id(path)
    }

    #[cfg(any(feature = "mister-linux-update", test))]
    fn linux_checks(&self, release: &Release) -> LinuxChecks {
        use update::linux::{self, LinuxSetup, RealSystem, System};
        let setup = LinuxSetup::system();
        let meminfo = std::fs::read_to_string(&setup.meminfo).unwrap_or_default();
        LinuxChecks {
            current: check::current_linux_version(&setup.root).trim().to_owned(),
            memory: linux::mem_available(&meminfo),
            free: RealSystem.available_space(&setup.media_fat),
            needed: release.size + release.size * linux::UNPACKED_ESTIMATE + linux::SPACE_MARGIN,
            boot_disk: linux::check_boot_disk(&setup, &RealSystem, 0).map(drop),
        }
    }

    #[cfg(any(feature = "mister-linux-update", test))]
    fn linux_start(
        &self,
        release: Release,
        local: Option<PathBuf>,
        done: LinuxDone,
    ) -> Result<(), String> {
        #[cfg(feature = "mister-linux-update")]
        {
            use std::sync::atomic::Ordering;
            use update::fetch::{Fetcher, NetFetcher};
            use update::linux::{self, LinuxSetup, RealSystem, SevenZip};
            use update::local::MirrorFetcher;
            let cancel = self.linux_cancel.clone();
            cancel.store(false, Ordering::Relaxed);
            let ui = window::ui_thread();
            let card = update::CardProgress(ui.create_async_notification(true));
            std::thread::Builder::new()
                .name("misterstation-linux".into())
                .stack_size(update::STACK_SIZE)
                .spawn(move || {
                    let setup = Setup::system();
                    let base = setup.roots.media_fat.to_string_lossy().into_owned();
                    let failed = |e: &dyn std::fmt::Display| LinuxError::Failed(e.to_string());
                    // Quality fix: the Linux update took no run lock, so
                    // Downloader, Update_All or another update could write
                    // linux/ and u-boot at the same time
                    let result = update::with_run_lock(&setup, || {
                        let c = config::read(&setup.ini, &base).map_err(|e| failed(&e))?;
                        // from the offline update folder the release came
                        // from: no network
                        let fetcher: Box<dyn Fetcher> = match &local {
                            Some(folder) => Box::new(MirrorFetcher::new(folder)),
                            None => Box::new(
                                NetFetcher::new(c.downloader_timeout, &c.http_proxy)
                                    .map_err(|e| failed(&e))?,
                            ),
                        };
                        linux::update(
                            &LinuxSetup::system(),
                            &release,
                            fetcher.as_ref(),
                            &SevenZip,
                            &RealSystem,
                            &card,
                            &cancel,
                        )
                    })
                    .map_err(|e| failed(&e))
                    .and_then(|r| r);
                    drop(card);
                    ui.post(move || done(result));
                })
                .map(drop)
                .map_err(|e| e.to_string())
        }
        #[cfg(not(feature = "mister-linux-update"))]
        {
            let _ = (release, local, done);
            Err("this build has no Linux update".to_owned())
        }
    }
}

// ---------------------------------------------------------------------
// State kept across openings while a job runs
// ---------------------------------------------------------------------

/// What runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Running {
    Check,
    Update,
    Linux,
    /// CORE UPDATES' REFRESH.
    CoreList,
}

struct State {
    backend: Arc<dyn UpdatesBackend>,
    running: Option<Running>,
    check: Option<Result<CheckReport, String>>,
    /// The Linux release the last update offered, and the offline update
    /// folder it came from (START LOCAL MEDIA UPDATE).
    #[cfg(any(feature = "mister-linux-update", test))]
    release: Option<(Release, Option<PathBuf>)>,
    screen: Option<Loaded<Overview>>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

/// What runs now.
pub fn running() -> Option<Running> {
    with_state(|s| s.running).flatten()
}

/// Whether an update runs (the databases' or Linux's; not a check): no
/// game may then be launched as a core (`ViewController::launch`).
pub fn update_running() -> bool {
    matches!(running(), Some(Running::Update | Running::Linux))
}

/// Tests: makes [`running`] answer `running` on this thread.
#[cfg(test)]
pub(crate) fn set_running_for_tests(running: Option<Running>) {
    STATE.with(|s| {
        s.borrow_mut()
            .get_or_insert_with(|| State {
                backend: Arc::new(SystemUpdates::default()),
                running: None,
                check: None,
                release: None,
                screen: None,
            })
            .running = running;
    });
}

/// Opens UPDATES (SYSTEM SETTINGS).
pub fn open() {
    open_with(tr("UPDATES"), Arc::new(SystemUpdates::default()));
}

/// Opens UPDATES & DOWNLOADS (main menu).
pub fn open_downloads() {
    open_with(
        tr("UPDATES & DOWNLOADS"),
        Arc::new(SystemUpdates::default()),
    );
}

/// Opens the update screen titled `title` on `backend` (the running job's
/// backend when a job runs).
pub fn open_with(title: &str, backend: Arc<dyn UpdatesBackend>) {
    let backend = STATE.with(|s| {
        let mut s = s.borrow_mut();
        match s.as_mut() {
            Some(state) if state.running.is_some() => state.backend.clone(),
            Some(state) => {
                state.backend = backend.clone();
                backend
            }
            None => {
                *s = Some(State {
                    backend: backend.clone(),
                    running: None,
                    check: None,
                    #[cfg(any(feature = "mister-linux-update", test))]
                    release: None,
                    screen: None,
                });
                backend
            }
        }
    });
    take_auto_check_report();
    let load = backend.clone();
    // the main menu's UPDATES & DOWNLOADS also offers the downloads
    let downloads = title == tr("UPDATES & DOWNLOADS");
    let screen = Loaded::open(
        title,
        move || load.overview(),
        move |s, overview, screen| build(s, &backend, overview, screen, downloads),
    );
    with_state(|s| s.screen = Some(screen));
}

/// What a database's last check says.
pub fn db_state_text(state: &DbState) -> String {
    match state {
        DbState::UpToDate => tr("UP TO DATE").to_owned(),
        DbState::UpdateAvailable { changed_files } => {
            locale::fmt(tr("{} FILES TO UPDATE"), &[changed_files])
        }
        DbState::Failed(e) => locale::fmt(tr("FAILED: {}"), &[&to_upper(e)]),
    }
}

fn build(
    s: &mut GuiSettings,
    backend: &Arc<dyn UpdatesBackend>,
    overview: Overview,
    screen: &Loaded<Overview>,
    downloads: bool,
) {
    let running = running();
    let check = with_state(|s| s.check.clone()).flatten();

    // Batocera: DOWNLOADS (THEMES) first
    if downloads {
        crate::app::guis::gui_theme_installer::add_downloads_rows(s);
    }
    s.add_group(tr("MISTER UPDATES"));
    system_screen::add_info(s, tr("LINUX VERSION"), "", &overview.linux_version);
    if overview.reboot_pending {
        let backend = backend.clone();
        system_screen::add_action(
            s,
            tr("RESTART MISTER"),
            tr("TO FINISH THE UPDATE OF MAIN_MISTER"),
            "",
            move || offer_restart(&backend, false),
        );
    }
    match running {
        Some(job) => {
            let what = match job {
                Running::Check => tr("CHECKING FOR UPDATES..."),
                Running::Update => tr("UPDATING..."),
                Running::Linux => tr("UPDATING LINUX..."),
                Running::CoreList => tr("READING THE DATABASES..."),
            };
            system_screen::add_info(s, what, "", "");
            let backend = backend.clone();
            system_screen::add_action(s, tr("CANCEL"), "", "", move || backend.cancel());
        }
        None => {
            let summary = match &check {
                None => String::new(),
                Some(Ok(r)) => match r.status() {
                    "UPDATE_AVAILABLE" => tr("UPDATES AVAILABLE").to_owned(),
                    "FAILED" => tr("SOME DATABASES COULD NOT BE CHECKED").to_owned(),
                    _ => tr("UP TO DATE").to_owned(),
                },
                Some(Err(e)) => locale::fmt(tr("FAILED: {}"), &[&to_upper(e)]),
            };
            {
                let backend = backend.clone();
                let screen = screen.clone();
                system_screen::add_action(s, tr("CHECK FOR UPDATES"), &summary, "", move || {
                    start(&backend, &screen, Job::Check);
                });
            }
            let backend2 = backend.clone();
            let screen = screen.clone();
            system_screen::add_action(
                s,
                tr("START UPDATE"),
                tr("CORES, MAIN_MISTER AND THE OTHER FILES OF DOWNLOADER.INI"),
                "",
                move || start(&backend2, &screen, Job::Update),
            );
            add_local_row(s, backend);
        }
    }
    if let Some(Ok(report)) = &check {
        if let Some((current, available)) = &report.linux {
            linux_rows(s, backend, current, available, running.is_none());
        }
    } else {
        linux_rows(s, backend, &overview.linux_version, "", running.is_none());
    }
    super::core_updates::add_row(s, backend);
    super::systems_catalogue::add_row(s, overview.catalogue.as_ref());
    add_auto_check_switch(s);

    s.add_group(tr("DATABASES"));
    let optional = tr("ADD OR REMOVE THE OPTIONAL DATABASES OF MISTER'S COMMUNITY");
    if running.is_some() {
        system_screen::add_info(s, tr("OPTIONAL DATABASES"), optional, "");
    } else {
        let backend = backend.clone();
        s.add_with_description(
            tr("OPTIONAL DATABASES"),
            optional,
            Some(crate::core::components::menu_component::make_arrow()),
            Some(std::rc::Rc::new(move || {
                super::optional_databases::open(backend.clone());
            })),
            false,
            false,
        );
    }
    match &overview.databases {
        Ok(dbs) => {
            for (id, description) in dbs {
                let state = check
                    .as_ref()
                    .and_then(|c| c.as_ref().ok())
                    .and_then(|r| r.dbs.iter().find(|(d, _)| d == id))
                    .map(|(_, st)| db_state_text(st))
                    .unwrap_or_default();
                system_screen::add_info(s, &to_upper(id), &to_upper(description), &state);
            }
        }
        Err(e) => system_screen::add_info(s, tr("DOWNLOADER.INI"), &to_upper(e), ""),
    }
}

/// The LINUX UPDATE entry: the release the last update offered, or what
/// the last check found (an update must run first: it brings the
/// release's description).
#[cfg(any(feature = "mister-linux-update", test))]
fn linux_rows(
    s: &mut GuiSettings,
    backend: &Arc<dyn UpdatesBackend>,
    current: &str,
    available: &str,
    idle: bool,
) {
    let release = with_state(|s| s.release.as_ref().map(|(r, _)| r.clone())).flatten();
    match release {
        Some(release) if idle => {
            let description = locale::fmt(tr("{} TO {}"), &[&current, &release.version]);
            let backend = backend.clone();
            s.add_with_description(
                tr("LINUX UPDATE"),
                &description,
                Some(crate::core::components::menu_component::make_arrow()),
                Some(std::rc::Rc::new(move || {
                    open_linux(&backend, release.clone());
                })),
                false,
                false,
            );
        }
        Some(_) => {}
        None if !available.is_empty() => system_screen::add_info(
            s,
            tr("LINUX UPDATE"),
            &locale::fmt(
                tr("{} AVAILABLE, OFFERED AFTER START UPDATE"),
                &[&available],
            ),
            "",
        ),
        None => {}
    }
}

#[cfg(not(any(feature = "mister-linux-update", test)))]
fn linux_rows(
    s: &mut GuiSettings,
    _backend: &Arc<dyn UpdatesBackend>,
    _current: &str,
    available: &str,
    _idle: bool,
) {
    if !available.is_empty() {
        system_screen::add_info(
            s,
            tr("LINUX UPDATE"),
            &locale::fmt(tr("{} AVAILABLE, NOT IN THIS BUILD"), &[&available]),
            "",
        );
    }
}

/// Starts a check or an update.
fn start(backend: &Arc<dyn UpdatesBackend>, screen: &Loaded<Overview>, job: Job) {
    if start_job(backend, job) {
        if job == Job::Update {
            system_screen::toast(tr("UPDATE STARTED"));
        }
        screen.refresh();
    }
}

/// CORE UPDATES' REFRESH: `started` once it runs.
pub(super) fn start_core_list(backend: &Arc<dyn UpdatesBackend>, started: impl FnOnce()) {
    if start_job(backend, Job::CoreList) {
        started();
    }
}

/// Starts `job` unless one runs; whether it was started (the user is told
/// why it could not).
fn start_job(backend: &Arc<dyn UpdatesBackend>, job: Job) -> bool {
    if running().is_some() {
        return false;
    }
    let done: JobDone = Box::new(finished);
    if let Err(e) = backend.start(job, done) {
        system_screen::message_fmt(tr("COULD NOT START:\n{}"), &e);
        return false;
    }
    with_state(|s| {
        s.running = Some(match job {
            Job::Check => Running::Check,
            Job::Update => Running::Update,
            Job::CoreList => Running::CoreList,
        });
    });
    true
}

/// The automatic check for updates' switch (Batocera's CHECK FOR UPDATES,
/// `updates.enabled`; named apart from the manual CHECK FOR UPDATES above
/// it), applied when the menu closes.
fn add_auto_check_switch(s: &mut GuiSettings) {
    s.add_switch(
        tr("CHECK FOR UPDATES AUTOMATICALLY"),
        tr("AFTER STARTING, THEN EVERY 24 HOURS. NOTHING IS DOWNLOADED"),
        crate::app::update_check::SETTING,
        false,
        Some(std::rc::Rc::new(crate::app::update_check::setting_changed)),
    );
}

/// The last automatic check's report, shown as a manual check's when no
/// job runs.
fn take_auto_check_report() {
    with_state(|s| {
        if s.running.is_none()
            && let Some(report) = update::auto_check::take_report()
        {
            s.check = Some(Ok(report));
        }
    });
}

/// A check or an update ended (GUI thread).
fn finished(outcome: Outcome) {
    let Some(backend) = with_state(|s| {
        s.running = None;
        s.backend.clone()
    }) else {
        return;
    };
    // the reload (under the busy popup) first, so that the messages below
    // stay on top; it builds once the state below is set
    refresh_screen();
    match outcome {
        Outcome::Check(result) => {
            match &result {
                Ok(r) if r.status() == "UPDATE_AVAILABLE" => {
                    system_screen::toast(tr("UPDATES AVAILABLE"));
                }
                Ok(r) if r.status() == "UP_TO_DATE" && r.linux.is_none() => {
                    system_screen::toast(tr("MISTER IS UP TO DATE"));
                }
                Ok(_) => {}
                Err(e) => {
                    system_screen::message_fmt(tr("COULD NOT CHECK FOR UPDATES:\n{}"), &to_upper(e))
                }
            }
            with_state(|s| s.check = Some(result));
        }
        Outcome::Update(Err(e)) => {
            system_screen::message_fmt(tr("THE UPDATE FAILED:\n{}"), &to_upper(&e));
        }
        Outcome::Update(Ok(outcome)) => update_done(&backend, &outcome),
        Outcome::CoreList(result) => super::core_updates::refreshed(result),
    }
}

/// Reloads the screen if it is open.
pub(super) fn refresh_screen() {
    let screen = with_state(|s| s.screen.clone()).flatten();
    if let Some(screen) = screen
        && screen.gui().is_some()
    {
        screen.refresh();
    }
}

/// What an update did, and what follows.
fn update_done(backend: &Arc<dyn UpdatesBackend>, outcome: &UpdateOutcome) {
    let report = &outcome.report;
    // a new check is needed to know what is left
    with_state(|s| s.check = None);
    // a RetroAchievements Main may have arrived: looked for again
    crate::app::retro_achievements::reset_mister_unlock();
    if report.cancelled {
        system_screen::toast(tr("UPDATE CANCELLED"));
    } else if report.failed_dbs.is_empty() && report.failed_files.is_empty() {
        system_screen::toast(&locale::fmt(
            tr("UPDATE DONE: {} FILES INSTALLED, {} REMOVED"),
            &[&report.installed_files.len(), &report.removed_files.len()],
        ));
    } else {
        let mut lines: Vec<String> = report
            .failed_dbs
            .iter()
            .map(|d| locale::fmt(tr("DATABASE {}"), &[&to_upper(d)]))
            .collect();
        lines.extend(report.failed_files.iter().take(5).cloned());
        if report.failed_files.len() > 5 {
            lines.push(locale::fmt(
                tr("AND {} MORE FILES"),
                &[&(report.failed_files.len() - 5)],
            ));
        }
        system_screen::message_fmt(
            tr("THE UPDATE COULD NOT INSTALL EVERYTHING:\n{}"),
            &lines.join("\n"),
        );
    }
    if !outcome.not_in_folder.is_empty() {
        system_screen::message_fmt(
            tr("NOT IN THE UPDATE FOLDER, LEFT AS THEY ARE:\n{}"),
            &to_upper(&outcome.not_in_folder.join(", ")),
        );
    }
    // a MiSTerStation release of the offline update folder: it runs from
    // the next start (its restart question below the Linux offer)
    let misterstation = match &outcome.misterstation {
        Some(Ok(installed)) => {
            let mut text = locale::fmt(
                tr("MISTERSTATION {} IS INSTALLED: IT RUNS FROM THE NEXT START."),
                &[&to_upper(&installed.name)],
            );
            if installed.es_systems_new {
                text.push('\n');
                text.push_str(tr(
                    "YOUR ES_SYSTEMS.CFG WAS KEPT: THE RELEASE'S IS ES_SYSTEMS.CFG.NEW.",
                ));
            }
            if let Some(revision) = installed.catalogue {
                text.push('\n');
                text.push_str(&locale::fmt(
                    tr("ITS SYSTEMS CATALOGUE (REVISION {}) REPLACES THE INSTALLED ONE."),
                    &[&revision],
                ));
            }
            text.push('\n');
            text.push_str(tr("RESTART MISTER NOW?"));
            ask_restart(&text, backend);
            true
        }
        Some(Err(e)) => {
            system_screen::message_fmt(tr("MISTERSTATION WAS NOT UPDATED:\n{}"), &to_upper(e));
            false
        }
        None => false,
    };

    #[cfg(any(feature = "mister-linux-update", test))]
    {
        let release = linux_release(outcome);
        with_state(|s| {
            s.release = release.clone().map(|r| (r, outcome.local.clone()));
        });
        if let Some(release) = release {
            let backend = backend.clone();
            let current = outcome
                .linux
                .as_ref()
                .map_or("", |(c, _)| c.as_str())
                .trim()
                .to_owned();
            system_screen::confirm(
                &locale::fmt(
                    tr("LINUX {} IS AVAILABLE (INSTALLED: {}).\nSEE THE LINUX UPDATE?"),
                    &[&release.version, &current],
                ),
                tr("YES"),
                tr("NO"),
                move || open_linux(&backend, release.clone()),
            );
            return;
        }
    }
    if !misterstation && (outcome.reboot != RebootAdvice::None || report.needs_reboot) {
        offer_restart(backend, true);
    }
}

// ---------------------------------------------------------------------
// START LOCAL MEDIA UPDATE
// ---------------------------------------------------------------------

/// START LOCAL MEDIA UPDATE, Batocera's "Start manual update"; the
/// folders are looked for when it opens.
fn add_local_row(s: &mut GuiSettings, backend: &Arc<dyn UpdatesBackend>) {
    let backend = backend.clone();
    system_screen::add_action(
        s,
        tr("START LOCAL MEDIA UPDATE"),
        tr(
            "FROM A MISTERSTATION-OFFLINE-UPDATE FOLDER ON THE SD CARD OR A USB DRIVE, \
            WITHOUT THE NETWORK",
        ),
        "",
        move || open_local(&backend),
    );
}

/// The picker's title.
const LOCAL_TITLE: &str = "LOCAL MEDIA UPDATE";

/// Opens LOCAL MEDIA UPDATE: the offline update folders found now.
fn open_local(backend: &Arc<dyn UpdatesBackend>) {
    let load = backend.clone();
    let backend = backend.clone();
    Loaded::open(
        tr(LOCAL_TITLE),
        move || load.local_sources(),
        move |s, sources, _| build_local(s, &backend, &sources),
    );
}

/// The name of a drive: SD CARD, USB DRIVE USB0...
pub(super) fn drive_label(kind: StorageKind, drive: &str) -> String {
    let drive = drive.rsplit('/').next().unwrap_or("");
    match kind {
        StorageKind::Sd => tr("SD CARD").to_owned(),
        StorageKind::Usb => locale::fmt(tr("USB DRIVE {}"), &[&to_upper(drive)]),
        StorageKind::Network => locale::fmt(tr("NETWORK SHARE {}"), &[&to_upper(drive)]),
    }
}

/// A folder's row: its drive and what it holds.
fn local_row(source: &LocalSource) -> (String, String) {
    let label = drive_label(source.kind, &source.drive);
    let mut what: Vec<String> = Vec::new();
    if !source.databases.is_empty() {
        what.push(to_upper(&source.databases.join(", ")));
    }
    if let Some(release) = &source.release {
        what.push(to_upper(release));
    }
    let description = if what.is_empty() {
        tr("NOTHING FOR THIS MISTER: NO DATABASE OF DOWNLOADER.INI, NO RELEASE").to_owned()
    } else {
        what.join(" + ")
    };
    (label, description)
}

fn build_local(s: &mut GuiSettings, backend: &Arc<dyn UpdatesBackend>, sources: &[LocalSource]) {
    if sources.is_empty() {
        system_screen::add_info(
            s,
            tr("NO UPDATE FOLDER FOUND"),
            tr("COPY A MISTERSTATION-OFFLINE-UPDATE FOLDER TO THE SD CARD OR A USB DRIVE"),
            "",
        );
        return;
    }
    for source in sources {
        let (label, description) = local_row(source);
        if source.is_empty() {
            system_screen::add_info(s, &label, &description, "");
            continue;
        }
        let backend = backend.clone();
        let folder = source.path.clone();
        system_screen::add_action(s, &label, &description, "", move || {
            let backend = backend.clone();
            let folder = folder.clone();
            // Batocera's question
            system_screen::confirm(
                tr("REALLY UPDATE FROM LOCAL MEDIA?"),
                tr("YES"),
                tr("NO"),
                move || start_local(&backend, folder.clone()),
            );
        });
    }
}

/// Starts the local update; the picker closes, the update screen shows it
/// running.
fn start_local(backend: &Arc<dyn UpdatesBackend>, folder: PathBuf) {
    if running().is_some() {
        system_screen::message(tr("AN UPDATE IS RUNNING: TRY AGAIN ONCE IT HAS ENDED."));
        return;
    }
    match backend.start_local(folder, Box::new(finished)) {
        Ok(()) => {
            with_state(|s| s.running = Some(Running::Update));
            if let Some(top) = window::peek_gui_id()
                && system_screen::is_titled(top, tr(LOCAL_TITLE))
            {
                crate::app::guis::gui_settings::delete_gui(top);
            }
            system_screen::toast(tr("UPDATE STARTED"));
            refresh_screen();
        }
        Err(e) => system_screen::message_fmt(tr("COULD NOT START:\n{}"), &e),
    }
}

/// The release offered by an update (`UpdateOutcome::linux`): the `linux`
/// entry of Distribution, the only database allowed to offer one
/// (`update::may_offer_linux`).
#[cfg(any(feature = "mister-linux-update", test))]
pub fn linux_release(outcome: &UpdateOutcome) -> Option<Release> {
    let (_, version) = outcome.linux.as_ref()?;
    update::linux_entry(&outcome.report.installed_dbs)
        .and_then(Release::from_json)
        .filter(|r| &r.version == version)
}

/// Asks to restart now (`after_update`: right after the update that needs
/// it).
fn offer_restart(backend: &Arc<dyn UpdatesBackend>, after_update: bool) {
    let text = if after_update {
        tr(
            "MAIN_MISTER OR ITS MENU WAS UPDATED: MISTER MUST RESTART BEFORE A GAME CAN START.\n\
             RESTART NOW?",
        )
    } else {
        tr("RESTART MISTER NOW?")
    };
    ask_restart(text, backend);
}

/// The question `text` with RESTART and LATER; RESTART restarts MiSTer
/// under RESTARTING..., or says why it could not.
fn ask_restart(text: &str, backend: &Arc<dyn UpdatesBackend>) {
    let backend = backend.clone();
    system_screen::confirm(text, tr("RESTART"), tr("LATER"), move || {
        let backend = backend.clone();
        system_screen::busy(
            tr("RESTARTING..."),
            move || backend.restart(),
            |r| {
                if let Err(e) = r {
                    system_screen::message_fmt(tr("COULD NOT RESTART:\n{}"), &e);
                }
            },
        );
    });
}

// ---------------------------------------------------------------------
// LINUX UPDATE
// ---------------------------------------------------------------------

#[cfg(any(feature = "mister-linux-update", test))]
fn mib(bytes: u64) -> u64 {
    bytes >> 20
}

/// Opens LINUX UPDATE for `release`.
#[cfg(any(feature = "mister-linux-update", test))]
fn open_linux(backend: &Arc<dyn UpdatesBackend>, release: Release) {
    let load = backend.clone();
    let backend = backend.clone();
    let r = release.clone();
    Loaded::open(
        tr("LINUX UPDATE"),
        move || load.linux_checks(&r),
        move |s, checks, _| build_linux(s, &backend, &release, &checks),
    );
}

#[cfg(any(feature = "mister-linux-update", test))]
fn build_linux(
    s: &mut GuiSettings,
    backend: &Arc<dyn UpdatesBackend>,
    release: &Release,
    checks: &LinuxChecks,
) {
    use update::linux::MEMORY_NEEDED;
    let ok = |b: bool| if b { tr("OK") } else { tr("NOT MET") };

    system_screen::add_info(s, tr("INSTALLED"), "", &checks.current);
    system_screen::add_info(s, tr("NEW VERSION"), "", &release.version);

    s.add_group(tr("SAFEGUARDS"));
    let memory = checks.memory.map_or_else(
        || tr("AVAILABLE MEMORY UNKNOWN").to_owned(),
        |m| locale::fmt(tr("{} MB AVAILABLE"), &[&mib(m)]),
    );
    system_screen::add_info(
        s,
        tr("MEMORY"),
        &locale::fmt(tr("{}, {} MB NEEDED"), &[&memory, &mib(MEMORY_NEEDED)]),
        ok(checks.memory_ok()),
    );
    let free = checks.free.map_or_else(
        || tr("FREE SPACE UNKNOWN").to_owned(),
        |f| locale::fmt(tr("{} MB FREE"), &[&mib(f)]),
    );
    system_screen::add_info(
        s,
        tr("FREE SPACE"),
        &locale::fmt(tr("{}, {} MB NEEDED"), &[&free, &mib(checks.needed)]),
        ok(checks.space_ok()),
    );
    let disk = match &checks.boot_disk {
        Ok(()) => tr("SD CARD LAYOUT AND BOOTLOADER PARTITION CHECKED").to_owned(),
        Err(e) => to_upper(e),
    };
    system_screen::add_info(s, tr("BOOT DISK"), &disk, ok(checks.boot_disk.is_ok()));
    for (label, description) in [
        (
            tr("DOWNLOAD"),
            tr("MD5 AND SIZE CHECKED, EVERY FILE VERIFIED BEFORE ANYTHING IS REPLACED"),
        ),
        (
            tr("PREVIOUS SYSTEM"),
            tr("KEPT AS LINUX.IMG.PREV AND ZIMAGE_DTB.PREV"),
        ),
        (tr("BOOTLOADER"), tr("WRITTEN, THEN READ BACK AND COMPARED")),
        (
            tr("SETTINGS"),
            tr("NETWORK FILES CARRIED OVER; ROOT PASSWORD, SSH, FTP AND NTP RE-APPLIED"),
        ),
        (tr("RESTART"), tr("A CLEAN RESTART THROUGH INIT")),
    ] {
        system_screen::add_info(s, label, description, "");
    }

    s.add_group(tr("INSTALL"));
    if checks.ok() {
        let backend = backend.clone();
        let release = release.clone();
        system_screen::add_action(
            s,
            &locale::fmt(tr("INSTALL LINUX {}"), &[&release.version]),
            "",
            "",
            move || confirm_linux(&backend, &release),
        );
    } else {
        system_screen::add_info(
            s,
            tr("CANNOT INSTALL"),
            tr("A SAFEGUARD ABOVE IS NOT MET"),
            "",
        );
    }
}

/// The final, explicit confirmation.
#[cfg(any(feature = "mister-linux-update", test))]
fn confirm_linux(backend: &Arc<dyn UpdatesBackend>, release: &Release) {
    let backend = backend.clone();
    let release = release.clone();
    system_screen::confirm(
        &locale::fmt(
            tr(
                "THE LINUX SYSTEM WILL BE REPLACED AND THE BOOTLOADER REWRITTEN. KEEP MISTER \
                 POWERED UNTIL IT RESTARTS. A BACKUP OF THE SD CARD IS RECOMMENDED.\n\
                 INSTALL LINUX {} NOW?",
            ),
            &[&release.version],
        ),
        tr("INSTALL"),
        tr("NO"),
        move || start_linux(&backend, release.clone()),
    );
}

#[cfg(any(feature = "mister-linux-update", test))]
fn start_linux(backend: &Arc<dyn UpdatesBackend>, release: Release) {
    if running().is_some() {
        system_screen::message(tr("AN UPDATE IS RUNNING: TRY AGAIN ONCE IT HAS ENDED."));
        return;
    }
    // the offline update folder the release came from, if any
    let local = with_state(|s| {
        s.release
            .as_ref()
            .filter(|(r, _)| *r == release)
            .and_then(|(_, local)| local.clone())
    })
    .flatten();
    match backend.linux_start(release, local, Box::new(linux_finished)) {
        Ok(()) => {
            with_state(|s| s.running = Some(Running::Linux));
            // back to the update screen, which shows the update running
            if let Some(top) = window::peek_gui_id()
                && crate::app::guis::mister::system_screen::is_titled(top, tr("LINUX UPDATE"))
            {
                crate::app::guis::gui_settings::delete_gui(top);
            }
            refresh_screen();
        }
        Err(e) => system_screen::message_fmt(tr("COULD NOT START:\n{}"), &e),
    }
}

/// The Linux update ended (GUI thread).
#[cfg(any(feature = "mister-linux-update", test))]
fn linux_finished(result: Result<LinuxUpdated, LinuxError>) {
    let Some(backend) = with_state(|s| {
        s.running = None;
        s.backend.clone()
    }) else {
        return;
    };
    // the reload (under the busy popup) first, so that the messages below
    // stay on top; it builds once the state below is set
    refresh_screen();
    match result {
        Ok(updated) => {
            with_state(|s| s.release = None);
            ask_restart(
                &locale::fmt(
                    tr("LINUX {} IS INSTALLED. MISTER MUST RESTART TO USE IT.\nRESTART NOW?"),
                    &[&updated.version],
                ),
                &backend,
            );
        }
        Err(LinuxError::UpToDate) => system_screen::toast(tr("LINUX IS UP TO DATE")),
        Err(LinuxError::Cancelled) => system_screen::toast(tr("LINUX UPDATE CANCELLED")),
        Err(e @ (LinuxError::Refused(_) | LinuxError::Failed(_))) => system_screen::message_fmt(
            tr("LINUX WAS NOT UPDATED; NOTHING INSTALLED WAS CHANGED.\n{}"),
            &to_upper(&e.to_string()),
        ),
        Err(e) => system_screen::message(&to_upper(&e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::system_screen::test_util::*;
    use crate::app::mister::system::update::catalog::{Catalog, InUse, OWN, Other, Places};
    use crate::app::mister::system::update::importer::{InstalledDb, Report};
    use crate::app::mister::system::update::ini_edit::Place;
    use crate::core::gui_component::ComponentRef;

    #[derive(Default)]
    struct FakeUpdates {
        jobs: Mutex<Vec<Job>>,
        done: Mutex<Option<JobDone>>,
        linux_done: Mutex<Option<LinuxDone>>,
        calls: Mutex<Vec<String>>,
        checks_ok: Mutex<bool>,
        reboot_pending: Mutex<bool>,
        /// The databases of `downloader.ini` and its drop-ins (`None`:
        /// JTCORES in `downloader.ini`, BIOS in a drop-in).
        ini: Mutex<Option<Vec<(String, Place)>>>,
        /// The list in use (`None`: the built-in one).
        catalog: Mutex<Option<Catalog>>,
        /// What UPDATE THE LIST and LOAD THE LIST FROM A FILE give (`None`:
        /// no network); the list they install.
        list_update: Mutex<Option<(CatalogUpdated, Catalog)>>,
        /// The files LOAD THE LIST FROM A FILE and ADD A DATABASE find.
        files: Mutex<Vec<FoundFile>>,
        /// What LOCAL MEDIA UPDATE finds.
        sources: Mutex<Vec<LocalSource>>,
        /// Update_All's saved box styles.
        box_styles: Mutex<ua_store::ArtworkStyles>,
    }

    impl FakeUpdates {
        fn ini(&self) -> Vec<(String, Place)> {
            self.ini.lock().unwrap().clone().unwrap_or_else(|| {
                vec![
                    ("jtcores".into(), Place::Main),
                    (
                        "bios_db".into(),
                        Place::DropIn("/media/fat/downloader_bios_db.ini".into()),
                    ),
                ]
            })
        }

        fn set_place(&self, section: &str, place: Place) {
            let mut ini = self.ini();
            ini.retain(|(s, _)| !s.eq_ignore_ascii_case(section));
            if place != Place::Absent {
                ini.push((section.to_lowercase(), place));
            }
            *self.ini.lock().unwrap() = Some(ini);
        }

        fn catalog(&self) -> Catalog {
            self.catalog
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(Catalog::builtin)
        }

        fn place(&self, section: &str) -> Place {
            self.ini()
                .into_iter()
                .find(|(s, _)| s.eq_ignore_ascii_case(section))
                .map_or(Place::Absent, |(_, p)| p)
        }

        fn finish(&self, outcome: Outcome) {
            let done = self.done.lock().unwrap().take().unwrap();
            done(outcome);
            window::flush_deferred();
        }
    }

    impl UpdatesBackend for FakeUpdates {
        fn core_news(&self, _: Option<core_news::Refreshed>) -> core_news::CoreNews {
            core_news::CoreNews::default()
        }
        fn core_news_seen(&self, _: core_news::CoreList) {}
        fn overview(&self) -> Overview {
            Overview {
                linux_version: "260912".into(),
                databases: Ok(std::iter::once((
                    "distribution_mister".to_owned(),
                    "MiSTer Distribution".to_owned(),
                ))
                .chain(
                    self.ini()
                        .into_iter()
                        .filter(|(_, p)| *p == Place::Main)
                        .map(|(id, _)| (id, String::new())),
                )
                .collect()),
                reboot_pending: *self.reboot_pending.lock().unwrap(),
                catalogue: None,
            }
        }
        fn start(&self, job: Job, done: JobDone) -> Result<(), String> {
            self.jobs.lock().unwrap().push(job);
            *self.done.lock().unwrap() = Some(done);
            Ok(())
        }
        fn cancel(&self) {
            self.calls.lock().unwrap().push("cancel".into());
        }
        fn restart(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("restart".into());
            Ok(())
        }
        fn optional_databases(&self) -> super::super::optional_databases::Listing {
            let catalog = self.catalog();
            let place = |d: &catalog::CatalogDb| self.place(&d.section);
            let places = Places {
                dbs: catalog.dbs.iter().map(place).collect(),
                own: OWN.iter().map(place).collect(),
                others: self
                    .ini()
                    .into_iter()
                    .filter(|(id, p)| {
                        *p == Place::Main && catalog.entry(id).is_none() && !catalog.is_managed(id)
                    })
                    .map(|(id, _)| Other {
                        former: catalog.former(&id).cloned(),
                        id,
                    })
                    .collect(),
                packs: self
                    .ini()
                    .into_iter()
                    .filter(|(id, _)| id.starts_with(catalog::ARTWORK_DB_ID_PREFIX))
                    .map(|(id, place)| catalog::PackPlace {
                        db_url: format!("https://example.invalid/{id}/x_box3d.json.zip"),
                        id,
                        place,
                    })
                    .collect(),
            };
            super::super::optional_databases::Listing {
                in_use: InUse {
                    catalog,
                    warning: None,
                },
                places: Ok(places),
                box_styles: ua_store::ArtworkStyles::default(),
            }
        }
        fn box_styles(&self) -> ua_store::ArtworkStyles {
            self.box_styles.lock().unwrap().clone()
        }
        fn add_database(&self, section: &str, db_url: &str) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("add {section} {db_url}"));
            self.set_place(section, Place::Main);
            Ok(())
        }
        fn remove_database(&self, section: &str) -> Result<Removed, String> {
            self.calls.lock().unwrap().push(format!("remove {section}"));
            self.set_place(section, Place::Absent);
            Ok(Removed::default())
        }
        fn update_catalog(&self) -> Result<CatalogUpdated, CatalogError> {
            self.calls.lock().unwrap().push("update list".into());
            let (updated, catalog) = self
                .list_update
                .lock()
                .unwrap()
                .clone()
                .ok_or(CatalogError::NoNetwork)?;
            *self.catalog.lock().unwrap() = Some(catalog);
            Ok(updated)
        }
        fn load_catalog(&self, path: &Path) -> Result<CatalogUpdated, CatalogError> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("load list {}", path.display()));
            Err(CatalogError::Format(
                crate::app::mister::system::update::ua_catalog::ParseError {
                    file: "databases.py",
                    message: "class AllDBs not found".into(),
                },
            ))
        }
        fn catalog_files(&self) -> Vec<FoundFile> {
            self.files
                .lock()
                .unwrap()
                .iter()
                .filter(|f| f.path.ends_with("update_all.pyz"))
                .cloned()
                .collect()
        }
        fn database_files(&self) -> Vec<FoundFile> {
            self.files
                .lock()
                .unwrap()
                .iter()
                .filter(|f| !f.path.ends_with("update_all.pyz"))
                .cloned()
                .collect()
        }
        fn database_id(&self, path: &Path) -> Result<String, String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("read {}", path.display()));
            if path.to_string_lossy().contains("mine") {
                Ok("Me/Mine".into())
            } else {
                Err(format!("{}: not a database (no db_id)", path.display()))
            }
        }
        fn linux_checks(&self, release: &Release) -> LinuxChecks {
            let ok = *self.checks_ok.lock().unwrap();
            LinuxChecks {
                current: "260912".into(),
                memory: Some(if ok { 300 << 20 } else { 40 << 20 }),
                free: Some(4 << 30),
                needed: release.size * 5 + (64 << 20),
                boot_disk: Ok(()),
            }
        }
        fn linux_start(
            &self,
            release: Release,
            local: Option<PathBuf>,
            done: LinuxDone,
        ) -> Result<(), String> {
            let from = local.map_or_else(String::new, |l| format!(" from {}", l.display()));
            self.calls
                .lock()
                .unwrap()
                .push(format!("linux {}{from}", release.version));
            *self.linux_done.lock().unwrap() = Some(done);
            Ok(())
        }
        fn local_sources(&self) -> Vec<LocalSource> {
            self.calls.lock().unwrap().push("scan".into());
            self.sources.lock().unwrap().clone()
        }
        fn start_local(&self, folder: PathBuf, done: JobDone) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("local {}", folder.display()));
            *self.done.lock().unwrap() = Some(done);
            Ok(())
        }
    }

    fn reset() {
        STATE.with(|s| *s.borrow_mut() = None);
    }

    fn report(linux: bool) -> UpdateOutcome {
        let db = InstalledDb {
            db_id: "distribution_mister".into(),
            linux: linux.then(|| {
                crate::app::mister::system::update::json::parse(
                    br#"{"url":"https://x/linux.7z","hash":"abc","size":126000000,"version":"MiSTer_linux_261001"}"#,
                )
                .unwrap()
            }),
        };
        UpdateOutcome {
            report: Report {
                installed_files: vec!["MiSTer".into(), "_Console/NES.rbf".into()],
                needs_reboot: true,
                installed_dbs: vec![db],
                ..Report::default()
            },
            reboot: RebootAdvice::Reboot { linux: false },
            linux: linux.then(|| ("260912".to_owned(), "261001".to_owned())),
            sinden_driver: None,
            local: None,
            not_in_folder: Vec::new(),
            misterstation: None,
        }
    }

    #[test]
    fn check_shows_each_database() {
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        open_with("UPDATES", f.clone());
        let gui = wait_for_menu("UPDATES");
        assert_eq!(
            labels(&gui),
            [
                "LINUX VERSION",
                "CHECK FOR UPDATES",
                "START UPDATE",
                "START LOCAL MEDIA UPDATE",
                "CORE UPDATES",
                "SYSTEMS CATALOGUE",
                "CHECK FOR UPDATES AUTOMATICALLY",
                "OPTIONAL DATABASES",
                "DISTRIBUTION_MISTER",
                "JTCORES"
            ]
        );
        // nothing looked for until START LOCAL MEDIA UPDATE opens
        assert!(f.calls.lock().unwrap().is_empty());
        select(&env, &gui, "CHECK FOR UPDATES");
        pump_until(|| labels(&gui).contains(&"CHECKING FOR UPDATES...".to_owned()));
        assert_eq!(*f.jobs.lock().unwrap(), [Job::Check]);
        f.finish(Outcome::Check(Ok(CheckReport {
            dbs: vec![
                (
                    "distribution_mister".into(),
                    DbState::UpdateAvailable { changed_files: 3 },
                ),
                ("jtcores".into(), DbState::UpToDate),
            ],
            linux: Some(("260912".into(), "261001".into())),
        })));
        pump_until(|| labels(&gui).contains(&"CHECK FOR UPDATES".to_owned()));
        assert_eq!(row(&gui, "CHECK FOR UPDATES")[1], "UPDATES AVAILABLE");
        assert_eq!(value(&gui, "DISTRIBUTION_MISTER"), "3 FILES TO UPDATE");
        assert_eq!(value(&gui, "JTCORES"), "UP TO DATE");
        assert_eq!(
            row(&gui, "LINUX UPDATE")[1],
            "261001 AVAILABLE, OFFERED AFTER START UPDATE"
        );
        reset();
    }

    /// The automatic check's switch, on by default, and its last report
    /// shown when the screen opens (feature Y12).
    #[test]
    fn the_automatic_check_shows_its_switch_and_report() {
        use crate::app::mister::system::update::auto_check;
        let _env = Env::new();
        reset();
        auto_check::keep_report(Some(CheckReport {
            dbs: vec![
                ("distribution_mister".into(), DbState::UpToDate),
                (
                    "jtcores".into(),
                    DbState::UpdateAvailable { changed_files: 2 },
                ),
            ],
            linux: None,
        }));
        let f = Arc::new(FakeUpdates::default());
        open_with("UPDATES", f.clone());
        let gui = wait_for_menu("UPDATES");
        assert_eq!(row(&gui, "CHECK FOR UPDATES")[1], "UPDATES AVAILABLE");
        assert_eq!(value(&gui, "JTCORES"), "2 FILES TO UPDATE");
        assert_eq!(value(&gui, "DISTRIBUTION_MISTER"), "UP TO DATE");
        assert!(f.jobs.lock().unwrap().is_empty(), "no check started");
        assert_eq!(auto_check::take_report(), None, "taken by the screen");
        let switch = row_component(&gui, "CHECK FOR UPDATES AUTOMATICALLY");
        let on = switch
            .borrow()
            .as_any()
            .downcast_ref::<crate::core::components::switch_component::SwitchComponent>()
            .expect("a switch")
            .get_state();
        assert!(on, "on by default");
        reset();
    }

    /// OPTIONAL DATABASES opened from UPDATES on `f`.
    fn open_optional(env: &Env, f: &Arc<FakeUpdates>) -> (ComponentRef, ComponentRef) {
        open_with("UPDATES", f.clone());
        let gui = wait_for_menu("UPDATES");
        select(env, &gui, "OPTIONAL DATABASES");
        (gui, wait_for_menu("OPTIONAL DATABASES"))
    }

    #[test]
    fn optional_databases_are_added_and_removed() {
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        let (gui, list) = open_optional(&env, &f);
        let builtin = Catalog::builtin();
        let rows = labels(&list);
        // (the menu theme of the tests hides the group headers)
        assert_eq!(
            rows[..6],
            [
                "LIST IN USE",
                "UPDATE THE LIST",
                "LOAD THE LIST FROM A FILE",
                "ADD A DATABASE",
                "GAME ARTWORK DATABASES",
                "JTCORES FOR MISTER"
            ]
        );
        // the list's rows, Update_All's databases, MiSTerStation's one
        assert_eq!(rows.len(), 5 + builtin.dbs.len() + OWN.len());
        assert_eq!(rows.last().unwrap(), "MISTERSTATION SINDEN CORES");
        assert_eq!(
            row(&list, "LIST IN USE"),
            [
                "LIST IN USE",
                "UPDATE_ALL'S LIST OF 2026-12-10, BUILT INTO MISTERSTATION",
                "BUILT IN"
            ]
        );
        assert_eq!(value(&list, "JTCORES FOR MISTER"), "INSTALLED");
        assert_eq!(value(&list, "BIOS DATABASE"), "INSTALLED");
        assert_eq!(
            row(&list, "LLAPI FOLDER"),
            [
                "LLAPI FOLDER",
                "CORE FORKS WITH LLAPI SUPPORT",
                "NOT INSTALLED"
            ]
        );

        // add: asked first, NO changes nothing
        select(&env, &list, "LLAPI FOLDER");
        assert_eq!(
            top_message().unwrap(),
            "ADD LLAPI FOLDER TO DOWNLOADER.INI? START UPDATE THEN INSTALLS ITS FILES."
        );
        press_button("NO");
        assert!(f.calls.lock().unwrap().is_empty());
        select(&env, &list, "LLAPI FOLDER");
        press_button("YES");
        pump_until(|| value(&list, "LLAPI FOLDER") == "INSTALLED");
        assert_eq!(
            *f.calls.lock().unwrap(),
            [
                "add llapi_folder https://raw.githubusercontent.com/MiSTer-LLAPI/LLAPI_folder_MiSTer/main/llapidb.json.zip"
            ]
        );
        // the update screen lists it
        pump_until(|| labels(&gui).contains(&"LLAPI_FOLDER".to_owned()));

        // what a database needs is said before it is added (Update_All's
        // confirmation)
        select(&env, &list, "DIABLO MISTER");
        let text = top_message().unwrap();
        assert!(text.contains("DIABDAT.MPQ"), "{text}");
        assert!(text.ends_with(
            "\nADD DIABLO MISTER TO DOWNLOADER.INI? START UPDATE THEN INSTALLS ITS FILES."
        ));
        press_button("NO");

        // remove: asked first, files kept
        select(&env, &list, "JTCORES FOR MISTER");
        assert!(
            top_message()
                .unwrap()
                .contains("ITS FILES STAY ON THE CARD")
        );
        press_button("REMOVE");
        pump_until(|| value(&list, "JTCORES FOR MISTER") == "NOT INSTALLED");
        assert_eq!(f.calls.lock().unwrap()[1], "remove jtcores");
        pump_until(|| !labels(&gui).contains(&"JTCORES".to_owned()));

        // a drop-in's database is not removed here
        select(&env, &list, "BIOS DATABASE");
        assert!(top_message().unwrap().contains("DOWNLOADER_BIOS_DB.INI"));
        press_button("OK");

        // nothing changes while an update runs
        set_running_for_tests(Some(Running::Update));
        select(&env, &list, "LLAPI FOLDER");
        assert!(top_message().unwrap().contains("AN UPDATE IS RUNNING"));
        press_button("OK");
        select(&env, &list, "ADD A DATABASE");
        assert!(top_message().unwrap().contains("AN UPDATE IS RUNNING"));
        press_button("OK");
        assert_eq!(f.calls.lock().unwrap().len(), 2);
        reset();
    }

    #[test]
    fn game_artwork_databases_are_added_with_their_style() {
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        *f.ini.lock().unwrap() = Some(vec![
            // enabled in Update_All: in its own file
            (
                "chipster6502/artworkdb-psx".into(),
                Place::UpdateAll("/media/fat/downloader_chipster6502_artworkdb.ini".into()),
            ),
            ("chipster6502/artworkdb-psx-titles".into(), Place::Main),
        ]);
        let (_gui, list) = open_optional(&env, &f);
        select(&env, &list, "GAME ARTWORK DATABASES");
        let art = wait_for_menu("GAME ARTWORK DATABASES");
        let rows = labels(&art);
        // the offline note, then 39 systems in each of the three packs
        assert_eq!(rows[0], "WITHOUT A NETWORK");
        assert_eq!(rows.iter().filter(|r| *r == "PSX").count(), 3);
        assert_eq!(rows.len(), 1 + 3 * 39);
        // the boxes' row says the style installed (the fake's: 3D)
        assert_eq!(value(&art, "PSX"), "3D BOXES");
        assert_eq!(value(&art, "SNES"), "NOT INSTALLED");

        // a box database: its style first, then the usual confirmation
        select(&env, &art, "SNES");
        let style = wait_for_menu("STYLE");
        assert_eq!(labels(&style), ["2D BOXES", "3D BOXES", "BOX + SCREENSHOT"]);
        select(&env, &style, "BOX + SCREENSHOT");
        assert_eq!(
            top_message().unwrap(),
            "ADD SNES (BOXES) TO DOWNLOADER_CHIPSTER6502_ARTWORKDB.INI, UPDATE_ALL'S LIST OF THESE DATABASES? START UPDATE THEN INSTALLS ITS FILES."
        );
        press_button("YES");
        pump_until(|| f.calls.lock().unwrap().len() == 1);
        assert_eq!(
            f.calls.lock().unwrap()[0],
            "add chipster6502/artworkdb-snes https://raw.githubusercontent.com/chipster6502/artworkdb-nintendo-consoles/db/snes_mixrbv2.json.zip"
        );

        // an installed one is removed after the usual confirmation
        let art = wait_for_menu("GAME ARTWORK DATABASES");
        select(&env, &art, "PSX");
        assert_eq!(
            top_message().unwrap(),
            "REMOVE PSX (BOXES) FROM DOWNLOADER_CHIPSTER6502_ARTWORKDB.INI, UPDATE_ALL'S LIST OF THESE DATABASES? ITS FILES STAY ON THE CARD, UPDATES NO LONGER CHANGE THEM."
        );
        press_button("REMOVE");
        pump_until(|| f.calls.lock().unwrap().len() == 2);
        assert_eq!(
            f.calls.lock().unwrap()[1],
            "remove chipster6502/artworkdb-psx"
        );

        reset();
    }

    #[test]
    fn the_style_picker_starts_from_update_all_s_style() {
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        *f.ini.lock().unwrap() = Some(Vec::new());
        // Update_All's saved style for a pack, read when the screen opens
        let store = tempfile::tempdir().unwrap();
        let path = store.path().join(ua_store::UA_STORE);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"chipster6502_artwork_default_style": "mixrbv2", "chipster6502_artwork_db_styles": {"chipster6502/artworkdb-gba": "box3d"}}"#,
        )
        .unwrap();
        *f.box_styles.lock().unwrap() = ua_store::artwork_styles(store.path()).unwrap();
        let (_gui, list) = open_optional(&env, &f);
        select(&env, &list, "GAME ARTWORK DATABASES");
        let art = wait_for_menu("GAME ARTWORK DATABASES");
        // its own style, else its default one
        for (system, style) in [("GBA", "3D BOXES"), ("SNES", "BOX + SCREENSHOT")] {
            select(&env, &art, system);
            let picker = wait_for_menu("STYLE");
            assert_eq!(cursor_label(&picker), style, "{system}");
            back(&env);
            wait_for_menu("GAME ARTWORK DATABASES");
        }
        // A on the row the cursor starts on adds that style
        select(&env, &art, "SNES");
        wait_for_menu("STYLE");
        env.press(crate::app::guis::gui_settings::test_util::KEY_A);
        window::flush_deferred();
        press_button("YES");
        pump_until(|| f.calls.lock().unwrap().len() == 1);
        let call = f.calls.lock().unwrap()[0].clone();
        assert!(call.ends_with("/snes_mixrbv2.json.zip"), "{call}");
        reset();
    }

    #[test]
    fn databases_out_of_the_list_stay_removable() {
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        *f.ini.lock().unwrap() = Some(vec![
            ("dinierto/mister-gba-borders".into(), Place::Main),
            ("atrac17/coin-op_collection".into(), Place::Main),
            ("update_all_mister".into(), Place::Main),
            ("me/mine".into(), Place::Main),
            (
                "other/drop-in".into(),
                Place::DropIn("/media/fat/downloader/x.ini".into()),
            ),
        ]);
        let (_gui, list) = open_optional(&env, &f);
        let rows = labels(&list);
        // after MiSTerStation's, in downloader.ini's order; Update_All's own
        // and a drop-in's not
        assert_eq!(
            rows[rows.len() - 3..],
            [
                "DINIERTO GBA BORDERS",
                "ATRAC17/COIN-OP_COLLECTION",
                "ME/MINE"
            ]
        );
        assert_eq!(
            row(&list, "DINIERTO GBA BORDERS"),
            [
                "DINIERTO GBA BORDERS",
                "NO LONGER IN UPDATE_ALL'S LIST",
                "INSTALLED"
            ]
        );
        assert_eq!(
            row(&list, "ATRAC17/COIN-OP_COLLECTION")[1],
            "NO LONGER IN UPDATE_ALL'S LIST: REPLACED BY COIN-OP COLLECTION"
        );
        assert_eq!(row(&list, "ME/MINE")[1], "ADDED BY YOU");
        select(&env, &list, "DINIERTO GBA BORDERS");
        assert!(
            top_message()
                .unwrap()
                .starts_with("REMOVE DINIERTO GBA BORDERS FROM DOWNLOADER.INI?")
        );
        press_button("REMOVE");
        pump_until(|| !labels(&list).contains(&"DINIERTO GBA BORDERS".to_owned()));
        assert_eq!(
            *f.calls.lock().unwrap(),
            ["remove dinierto/mister-gba-borders"]
        );
        reset();
    }

    #[test]
    fn the_list_is_updated_only_when_asked() {
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        let (_gui, list) = open_optional(&env, &f);
        assert!(f.calls.lock().unwrap().is_empty());
        // no network: said, the list kept
        select(&env, &list, "UPDATE THE LIST");
        pump_until(|| top_message().is_some());
        assert!(
            top_message().unwrap().starts_with("NO NETWORK:"),
            "{:?}",
            top_message()
        );
        press_button("OK");
        assert_eq!(value(&list, "LIST IN USE"), "BUILT IN");

        // a release without LLAPI
        let mut catalog = Catalog::builtin();
        let llapi = catalog
            .dbs
            .iter()
            .position(|d| d.section == "llapi_folder")
            .unwrap();
        catalog.dbs.remove(llapi);
        catalog.origin = catalog::Origin::Release {
            tag: "UpdateAll_2027-01-02_03.04.05".into(),
            published: None,
            at: None,
        };
        let updated = CatalogUpdated {
            origin: catalog.origin.clone(),
            count: catalog.dbs.len(),
            added: Vec::new(),
            removed: vec!["LLAPI Folder".into()],
        };
        *f.list_update.lock().unwrap() = Some((updated, catalog.clone()));
        select(&env, &list, "UPDATE THE LIST");
        pump_until(|| top_message().is_some());
        assert_eq!(
            top_message().unwrap(),
            format!(
                "THE LIST HAS {} DATABASES.\nNO LONGER IN IT: LLAPI FOLDER",
                catalog.dbs.len()
            )
        );
        press_button("OK");
        pump_until(|| value(&list, "LIST IN USE") == "UPDATE_ALL");
        assert_eq!(
            row(&list, "LIST IN USE")[1],
            "UPDATE_ALL'S LIST OF 2027-01-02"
        );
        assert!(!labels(&list).contains(&"LLAPI FOLDER".to_owned()));
        assert_eq!(*f.calls.lock().unwrap(), ["update list", "update list"]);
        reset();
    }

    #[test]
    fn the_list_is_loaded_from_a_file_found() {
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        let (_gui, list) = open_optional(&env, &f);
        select(&env, &list, "LOAD THE LIST FROM A FILE");
        pump_until(|| top_message().is_some());
        assert!(
            top_message()
                .unwrap()
                .starts_with("NO UPDATE_ALL.PYZ FOUND.")
        );
        press_button("OK");
        *f.files.lock().unwrap() = vec![FoundFile {
            path: "/media/usb0/misterstation-offline-update/update_all.pyz".into(),
            drive: "/media/usb0".into(),
            kind: StorageKind::Usb,
        }];
        select(&env, &list, "LOAD THE LIST FROM A FILE");
        let picker = wait_for_menu("LOAD THE LIST FROM A FILE");
        let label = "/MEDIA/USB0/MISTERSTATION-OFFLINE-UPDATE/UPDATE_ALL.PYZ ON USB DRIVE USB0";
        assert_eq!(labels(&picker), [label]);
        select(&env, &picker, label);
        pump_until(|| top_message().is_some());
        // a file this MiSTerStation cannot read: the list kept
        assert_eq!(
            top_message().unwrap(),
            "UPDATE_ALL'S LIST HAS CHANGED IN A WAY THIS MISTERSTATION CANNOT READ: THE LIST IN USE IS KEPT.\nDATABASES.PY: CLASS ALLDBS NOT FOUND"
        );
        press_button("OK");
        assert_eq!(
            *f.calls.lock().unwrap(),
            ["load list /media/usb0/misterstation-offline-update/update_all.pyz"]
        );
        reset();
    }

    #[test]
    fn a_database_of_the_user_s_own_is_added() {
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        *f.files.lock().unwrap() = vec![
            FoundFile {
                path: "/media/usb0/misterstation-offline-update/mine.json".into(),
                drive: "/media/usb0".into(),
                kind: StorageKind::Usb,
            },
            FoundFile {
                path: "/media/fat/misterstation-offline-update/bad.json.zip".into(),
                drive: "/media/fat".into(),
                kind: StorageKind::Sd,
            },
        ];
        let (_gui, list) = open_optional(&env, &f);
        // from a file: its id read
        select(&env, &list, "ADD A DATABASE");
        let picker = wait_for_menu("ADD A DATABASE");
        assert_eq!(
            labels(&picker),
            [
                "ENTER ITS URL",
                "MINE.JSON ON USB DRIVE USB0",
                "BAD.JSON.ZIP ON SD CARD"
            ]
        );
        select(&env, &picker, "BAD.JSON.ZIP ON SD CARD");
        pump_until(|| top_message().is_some());
        assert!(
            top_message()
                .unwrap()
                .starts_with("THIS DATABASE CANNOT BE ADDED:\n/MEDIA/FAT/"),
            "{:?}",
            top_message()
        );
        press_button("OK");
        select(&env, &list, "ADD A DATABASE");
        let picker = wait_for_menu("ADD A DATABASE");
        select(&env, &picker, "MINE.JSON ON USB DRIVE USB0");
        pump_until(|| top_message().is_some());
        assert_eq!(
            top_message().unwrap(),
            "ADD ME/MINE TO DOWNLOADER.INI? START UPDATE THEN INSTALLS ITS FILES."
        );
        press_button("YES");
        pump_until(|| labels(&list).contains(&"ME/MINE".to_owned()));
        assert_eq!(row(&list, "ME/MINE")[1..], ["ADDED BY YOU", "INSTALLED"]);
        assert_eq!(
            f.calls.lock().unwrap()[2],
            "add Me/Mine /media/usb0/misterstation-offline-update/mine.json"
        );
        // (the update screen below is loaded again)
        let list = wait_for_menu("OPTIONAL DATABASES");

        // by URL, then its id (checked as Downloader would)
        type_each(&["https://example.org/db.json.zip", "bad id"]);
        select(&env, &list, "ADD A DATABASE");
        let picker = wait_for_menu("ADD A DATABASE");
        select(&env, &picker, "ENTER ITS URL");
        assert!(
            top_message()
                .unwrap()
                .starts_with("THIS DATABASE CANNOT BE ADDED:\n'BAD ID' CANNOT BE A DATABASE ID"),
            "{:?}",
            top_message()
        );
        press_button("OK");
        type_each(&["https://example.org/db.json.zip", " Some/DB "]);
        select(&env, &list, "ADD A DATABASE");
        let picker = wait_for_menu("ADD A DATABASE");
        select(&env, &picker, "ENTER ITS URL");
        assert_eq!(
            top_message().unwrap(),
            "ADD SOME/DB TO DOWNLOADER.INI? START UPDATE THEN INSTALLS ITS FILES."
        );
        press_button("YES");
        pump_until(|| labels(&list).contains(&"SOME/DB".to_owned()));
        assert_eq!(
            f.calls.lock().unwrap().last().unwrap(),
            "add Some/DB https://example.org/db.json.zip"
        );
        let list = wait_for_menu("OPTIONAL DATABASES");
        // a path typed: the file's id
        type_each(&["file:///media/usb0/mine.json"]);
        select(&env, &list, "ADD A DATABASE");
        let picker = wait_for_menu("ADD A DATABASE");
        select(&env, &picker, "ENTER ITS URL");
        pump_until(|| top_message().is_some());
        assert!(
            top_message()
                .unwrap()
                .starts_with("ADD ME/MINE TO DOWNLOADER.INI?")
        );
        press_button("NO");
        assert!(
            f.calls
                .lock()
                .unwrap()
                .contains(&"read /media/usb0/mine.json".to_owned())
        );
        reset();
    }

    #[test]
    fn an_update_of_main_asks_to_restart() {
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        open_with("UPDATES & DOWNLOADS", f.clone());
        let gui = wait_for_menu("UPDATES & DOWNLOADS");
        select(&env, &gui, "START UPDATE");
        pump_until(|| labels(&gui).contains(&"UPDATING...".to_owned()));
        // closing the menu leaves the update running; reopening shows it
        back(&env);
        open_with("UPDATES & DOWNLOADS", f.clone());
        let gui = wait_for_menu("UPDATES & DOWNLOADS");
        assert!(labels(&gui).contains(&"UPDATING...".to_owned()));
        select(&env, &gui, "CANCEL");
        assert_eq!(*f.calls.lock().unwrap(), ["cancel"]);

        *f.reboot_pending.lock().unwrap() = true;
        f.finish(Outcome::Update(Ok(Box::new(report(false)))));
        assert!(top_message().unwrap().contains("MUST RESTART"));
        press_button("LATER");
        pump_until(|| labels(&gui).contains(&"RESTART MISTER".to_owned()));
        select(&env, &gui, "RESTART MISTER");
        press_button("RESTART");
        pump_until(|| f.calls.lock().unwrap().len() == 2);
        assert_eq!(f.calls.lock().unwrap()[1], "restart");
        reset();
    }

    #[test]
    fn the_linux_update_shows_its_safeguards_and_asks_last() {
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        open_with("UPDATES", f.clone());
        let gui = wait_for_menu("UPDATES");
        select(&env, &gui, "START UPDATE");
        f.finish(Outcome::Update(Ok(Box::new(report(true)))));
        assert!(top_message().unwrap().contains("LINUX 261001 IS AVAILABLE"));

        // a safeguard not met: no install
        press_button("YES");
        let linux = wait_for_menu("LINUX UPDATE");
        assert_eq!(value(&linux, "MEMORY"), "NOT MET");
        assert_eq!(row(&linux, "MEMORY")[1], "40 MB AVAILABLE, 80 MB NEEDED");
        assert!(labels(&linux).contains(&"CANNOT INSTALL".to_owned()));
        back(&env);

        // every safeguard met: the install, after the final confirmation
        *f.checks_ok.lock().unwrap() = true;
        // the reload the update's end started finishes first
        wait_for_menu("UPDATES");
        select(&env, &gui, "LINUX UPDATE");
        let linux = wait_for_menu("LINUX UPDATE");
        assert_eq!(
            labels(&linux),
            [
                "INSTALLED",
                "NEW VERSION",
                "MEMORY",
                "FREE SPACE",
                "BOOT DISK",
                "DOWNLOAD",
                "PREVIOUS SYSTEM",
                "BOOTLOADER",
                "SETTINGS",
                "RESTART",
                "INSTALL LINUX 261001",
            ]
        );
        select(&env, &linux, "INSTALL LINUX 261001");
        assert!(top_message().unwrap().contains("INSTALL LINUX 261001 NOW?"));
        press_button("NO");
        assert!(f.calls.lock().unwrap().is_empty());
        select(&env, &linux, "INSTALL LINUX 261001");
        press_button("INSTALL");
        assert_eq!(*f.calls.lock().unwrap(), ["linux 261001"]);
        assert_eq!(running(), Some(Running::Linux));
        pump_until(|| labels(&gui).contains(&"UPDATING LINUX...".to_owned()));

        let done = f.linux_done.lock().unwrap().take().unwrap();
        done(Ok(LinuxUpdated {
            previous: "260912".into(),
            version: "261001".into(),
            uboot_written: true,
        }));
        window::flush_deferred();
        assert!(top_message().unwrap().contains("MUST RESTART"));
        press_button("RESTART");
        pump_until(|| f.calls.lock().unwrap().len() == 2);
        reset();
    }

    #[test]
    fn a_local_media_update_picks_a_folder_then_runs_from_it() {
        use crate::app::mister::system::update::release::Installed;
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        open_with("UPDATES", f.clone());
        let gui = wait_for_menu("UPDATES");

        // no folder: said so
        select(&env, &gui, "START LOCAL MEDIA UPDATE");
        let picker = wait_for_menu("LOCAL MEDIA UPDATE");
        assert_eq!(labels(&picker), ["NO UPDATE FOLDER FOUND"]);
        assert_eq!(*f.calls.lock().unwrap(), ["scan"]);
        back(&env);

        // the card's folder holds nothing usable, the USB drive's does
        let usb = PathBuf::from("/media/usb0/misterstation-offline-update");
        *f.sources.lock().unwrap() = vec![
            LocalSource {
                path: "/media/fat/misterstation-offline-update".into(),
                drive: "/media/fat".into(),
                kind: StorageKind::Sd,
                databases: Vec::new(),
                release: None,
            },
            LocalSource {
                path: usb.clone(),
                drive: "/media/usb0".into(),
                kind: StorageKind::Usb,
                databases: vec!["distribution_mister".into(), "jtcores".into()],
                release: Some("misterstation-v9-mister.tar.gz".into()),
            },
        ];
        select(&env, &gui, "START LOCAL MEDIA UPDATE");
        let picker = wait_for_menu("LOCAL MEDIA UPDATE");
        assert_eq!(labels(&picker), ["SD CARD", "USB DRIVE USB0"]);
        assert!(row(&picker, "SD CARD")[1].starts_with("NOTHING FOR THIS MISTER"));
        assert_eq!(
            row(&picker, "USB DRIVE USB0")[1],
            "DISTRIBUTION_MISTER, JTCORES + MISTERSTATION-V9-MISTER.TAR.GZ"
        );
        // Batocera's question; NO starts nothing
        select(&env, &picker, "USB DRIVE USB0");
        assert_eq!(top_message().unwrap(), "REALLY UPDATE FROM LOCAL MEDIA?");
        press_button("NO");
        assert_eq!(f.calls.lock().unwrap().len(), 2);
        select(&env, &picker, "USB DRIVE USB0");
        press_button("YES");
        assert_eq!(
            f.calls.lock().unwrap()[2],
            "local /media/usb0/misterstation-offline-update"
        );
        assert_eq!(running(), Some(Running::Update));
        // the picker closed, the update screen shows the update running
        pump_until(|| labels(&gui).contains(&"UPDATING...".to_owned()));
        assert_eq!(top_menu_title().as_deref(), Some("UPDATES"));

        // the end: Linux offered, MiSTerStation installed, a database not
        // in the folder named
        let mut outcome = report(true);
        outcome.local = Some(usb.clone());
        outcome.not_in_folder = vec!["other_db".into()];
        outcome.misterstation = Some(Ok(Installed {
            name: "misterstation-v9-mister".into(),
            files: 120,
            es_systems_new: true,
            catalogue: Some(4),
        }));
        f.finish(Outcome::Update(Ok(Box::new(outcome))));
        assert!(top_message().unwrap().contains("LINUX 261001 IS AVAILABLE"));
        press_button("NO");
        let restart = top_message().unwrap();
        assert!(
            restart.starts_with("MISTERSTATION MISTERSTATION-V9-MISTER IS INSTALLED"),
            "{restart}"
        );
        assert!(restart.contains("ES_SYSTEMS.CFG.NEW"));
        assert!(restart.contains("ITS SYSTEMS CATALOGUE (REVISION 4) REPLACES THE INSTALLED ONE."));
        press_button("LATER");
        assert_eq!(
            top_message().unwrap(),
            "NOT IN THE UPDATE FOLDER, LEFT AS THEY ARE:\nOTHER_DB"
        );
        press_button("OK");

        // the Linux release is read from the same folder
        *f.checks_ok.lock().unwrap() = true;
        wait_for_menu("UPDATES");
        select(&env, &gui, "LINUX UPDATE");
        let linux = wait_for_menu("LINUX UPDATE");
        select(&env, &linux, "INSTALL LINUX 261001");
        press_button("INSTALL");
        assert_eq!(
            f.calls.lock().unwrap().last().unwrap(),
            "linux 261001 from /media/usb0/misterstation-offline-update"
        );
        reset();
    }

    #[test]
    fn the_release_is_the_offered_version() {
        let outcome = report(true);
        let release = linux_release(&outcome).unwrap();
        assert_eq!(release.version, "261001");
        assert_eq!(release.size, 126_000_000);
        assert!(linux_release(&report(false)).is_none());
        // a third-party database's release is never offered, even with the
        // version the updater named
        let mut outcome = report(true);
        outcome.report.installed_dbs[0].db_id = "my_custom_db".into();
        assert!(linux_release(&outcome).is_none());
    }
}
