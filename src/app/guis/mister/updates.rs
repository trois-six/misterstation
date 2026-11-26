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
//! * OPTIONAL DATABASES (`optional_databases.rs`): Batocera's content
//!   downloader, the well-known optional databases added to or removed
//!   from `downloader.ini`; START UPDATE installs them.
//! * LINUX UPDATE (cargo feature `mister-linux-update`): every safeguard
//!   of the updater is shown with its state (memory, free space, boot
//!   disk layout, checksums, previous system kept, bootloader read back,
//!   settings re-applied, clean restart), and the install starts only
//!   after a final explicit confirmation.
//!
//! Cost: nothing until opened; opening reads `downloader.ini` (and its
//! drop-ins) on the background worker. A check or an update is one thread
//! for its duration (`UpdateTask`); no thread, timer or descriptor
//! otherwise.

use std::cell::RefCell;
use std::sync::{Arc, Mutex, PoisonError};

use super::system_screen::{self, Loaded};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::update::catalog::{CATALOG, CatalogDb};
use crate::app::mister::system::update::check::{self, CheckReport, DbState};
use crate::app::mister::system::update::ini_edit::{self, Removed};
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
}

/// A finished check or update.
#[derive(Debug, Clone)]
pub enum Outcome {
    Check(Result<CheckReport, String>),
    Update(Result<Box<UpdateOutcome>, String>),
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
    /// Where each optional database (`catalog::CATALOG`, same order) is
    /// listed (background).
    ///
    /// # Errors
    ///
    /// Why `downloader.ini` cannot be read, as shown to the user.
    fn optional_databases(&self) -> super::optional_databases::Places;
    /// Adds an optional database to `downloader.ini` (background).
    ///
    /// # Errors
    ///
    /// Why the file was left unchanged (an update runs, it cannot be
    /// read or written, the database is listed already), as shown.
    fn add_database(&self, db: &'static CatalogDb) -> Result<(), String>;
    /// Removes an optional database from `downloader.ini` (background).
    ///
    /// # Errors
    ///
    /// Why the file was left unchanged (an update runs, it cannot be
    /// read or written, only a drop-in file lists the database), as shown.
    fn remove_database(&self, db: &'static CatalogDb) -> Result<Removed, String>;
    /// Checks the Linux update's preconditions (background).
    #[cfg(any(feature = "mister-linux-update", test))]
    fn linux_checks(&self, release: &Release) -> LinuxChecks;
    /// Starts the Linux update; `done` runs on the GUI thread.
    #[cfg(any(feature = "mister-linux-update", test))]
    fn linux_start(&self, release: Release, done: LinuxDone) -> Result<(), String>;
}

/// The real system.
#[derive(Default)]
pub struct SystemUpdates {
    task: Mutex<Option<UpdateTask>>,
    #[cfg(any(feature = "mister-linux-update", test))]
    linux_cancel: Arc<std::sync::atomic::AtomicBool>,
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
        }
    }

    fn start(&self, job: Job, done: JobDone) -> Result<(), String> {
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
            UpdateTask::spawn(
                job,
                Setup::system().with_sinden_driver(),
                Some(window::ui_thread()),
                Some(on_done),
            )
            .map_err(|e| e.to_string())?,
        );
        Ok(())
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

    fn optional_databases(&self) -> super::optional_databases::Places {
        let setup = Setup::system();
        let base = setup.roots.media_fat.to_string_lossy().into_owned();
        let c = config::read(&setup.ini, &base).map_err(|e| e.to_string())?;
        Ok(CATALOG
            .iter()
            .map(|d| ini_edit::place(&c, d.section))
            .collect())
    }

    fn add_database(&self, db: &'static CatalogDb) -> Result<(), String> {
        let setup = Setup::system();
        let base = setup.roots.media_fat.to_string_lossy().into_owned();
        // under the run lock: not while Downloader or Update_All runs
        update::with_run_lock(&setup, || {
            ini_edit::add_database(&setup.ini, &base, db.section, db.db_url)
        })
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
    }

    fn remove_database(&self, db: &'static CatalogDb) -> Result<Removed, String> {
        let setup = Setup::system();
        let base = setup.roots.media_fat.to_string_lossy().into_owned();
        update::with_run_lock(&setup, || {
            ini_edit::remove_database(&setup.ini, &base, db.section)
        })
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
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
    fn linux_start(&self, release: Release, done: LinuxDone) -> Result<(), String> {
        #[cfg(feature = "mister-linux-update")]
        {
            use std::sync::atomic::Ordering;
            use update::linux::{self, LinuxSetup, RealSystem, SevenZip};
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
                        let fetcher =
                            update::fetch::NetFetcher::new(c.downloader_timeout, &c.http_proxy)
                                .map_err(|e| failed(&e))?;
                        linux::update(
                            &LinuxSetup::system(),
                            &release,
                            &fetcher,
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
            let _ = (release, done);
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
}

struct State {
    backend: Arc<dyn UpdatesBackend>,
    running: Option<Running>,
    check: Option<Result<CheckReport, String>>,
    /// The Linux release the last update offered.
    #[cfg(any(feature = "mister-linux-update", test))]
    release: Option<Release>,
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
        }
    }
    if let Some(Ok(report)) = &check {
        if let Some((current, available)) = &report.linux {
            linux_rows(s, backend, current, available, running.is_none());
        }
    } else {
        linux_rows(s, backend, &overview.linux_version, "", running.is_none());
    }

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
    let release = with_state(|s| s.release.clone()).flatten();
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
    if running().is_some() {
        return;
    }
    let done: JobDone = Box::new(finished);
    match backend.start(job, done) {
        Ok(()) => {
            with_state(|s| {
                s.running = Some(match job {
                    Job::Check => Running::Check,
                    Job::Update => Running::Update,
                })
            });
            if job == Job::Update {
                system_screen::toast(tr("UPDATE STARTED"));
            }
            screen.refresh();
        }
        Err(e) => system_screen::message_fmt(tr("COULD NOT START:\n{}"), &e),
    }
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

    #[cfg(any(feature = "mister-linux-update", test))]
    {
        let release = linux_release(outcome);
        with_state(|s| s.release.clone_from(&release));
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
    if outcome.reboot != RebootAdvice::None || report.needs_reboot {
        offer_restart(backend, true);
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
    match backend.linux_start(release, Box::new(linux_finished)) {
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
    use crate::app::mister::system::update::importer::{InstalledDb, Report};
    use crate::app::mister::system::update::ini_edit::Place;

    #[derive(Default)]
    struct FakeUpdates {
        jobs: Mutex<Vec<Job>>,
        done: Mutex<Option<JobDone>>,
        linux_done: Mutex<Option<LinuxDone>>,
        calls: Mutex<Vec<String>>,
        checks_ok: Mutex<bool>,
        reboot_pending: Mutex<bool>,
        /// The optional databases' places (empty: JTCORES in
        /// `downloader.ini`, BIOS in a drop-in, the others absent).
        places: Mutex<Vec<Place>>,
    }

    impl FakeUpdates {
        fn places(&self) -> std::sync::MutexGuard<'_, Vec<Place>> {
            let mut places = self.places.lock().unwrap();
            if places.is_empty() {
                *places = CATALOG
                    .iter()
                    .map(|d| match d.section {
                        "jtcores" => Place::Main,
                        "bios_db" => Place::DropIn("/media/fat/downloader_bios_db.ini".into()),
                        _ => Place::Absent,
                    })
                    .collect();
            }
            places
        }

        fn set_place(&self, db: &CatalogDb, place: Place) {
            let i = CATALOG.iter().position(|d| d == db).unwrap();
            self.places()[i] = place;
        }

        fn finish(&self, outcome: Outcome) {
            let done = self.done.lock().unwrap().take().unwrap();
            done(outcome);
            window::flush_deferred();
        }
    }

    impl UpdatesBackend for FakeUpdates {
        fn overview(&self) -> Overview {
            Overview {
                linux_version: "260912".into(),
                databases: Ok(std::iter::once((
                    "distribution_mister".to_owned(),
                    "MiSTer Distribution".to_owned(),
                ))
                .chain(
                    CATALOG
                        .iter()
                        .zip(self.places().iter())
                        .filter(|(_, p)| **p == Place::Main)
                        .map(|(d, _)| (d.id(), String::new())),
                )
                .collect()),
                reboot_pending: *self.reboot_pending.lock().unwrap(),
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
        fn optional_databases(&self) -> super::super::optional_databases::Places {
            Ok(self.places().clone())
        }
        fn add_database(&self, db: &'static CatalogDb) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("add {}", db.section));
            self.set_place(db, Place::Main);
            Ok(())
        }
        fn remove_database(&self, db: &'static CatalogDb) -> Result<Removed, String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("remove {}", db.section));
            self.set_place(db, Place::Absent);
            Ok(Removed::default())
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
        fn linux_start(&self, release: Release, done: LinuxDone) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("linux {}", release.version));
            *self.linux_done.lock().unwrap() = Some(done);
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
                "OPTIONAL DATABASES",
                "DISTRIBUTION_MISTER",
                "JTCORES"
            ]
        );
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

    #[test]
    fn optional_databases_are_added_and_removed() {
        let env = Env::new();
        reset();
        let f = Arc::new(FakeUpdates::default());
        open_with("UPDATES", f.clone());
        let gui = wait_for_menu("UPDATES");
        select(&env, &gui, "OPTIONAL DATABASES");
        let list = wait_for_menu("OPTIONAL DATABASES");
        assert_eq!(labels(&list).len(), CATALOG.len());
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
        assert_eq!(*f.calls.lock().unwrap(), ["add llapi_folder"]);
        // the update screen lists it
        pump_until(|| labels(&gui).contains(&"LLAPI_FOLDER".to_owned()));

        // what a database needs is said before it is added
        select(&env, &list, "DUAL RAM CONSOLE CORES (THEJESUSFISH)");
        assert!(
            top_message()
                .unwrap()
                .starts_with("ONLY FOR A MISTER WITH TWO SDRAM MODULES.\n")
        );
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
        assert_eq!(f.calls.lock().unwrap().len(), 2);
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
