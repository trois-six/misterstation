//! Physical discs on MiSTer (a Degauss feature, done with stock
//! `Main_MiSTer`): PHYSICAL DISCS (SYSTEM SETTINGS > STORAGE: OFF by
//! default, ASK, AUTO-LAUNCH), the drives' disc changes, the box offering
//! LAUNCH and COPY TO LIBRARY, the launch and the copy. The backend is
//! `app::mister::system::disc`.
//!
//! * The disc changes come with the block uevents MiSTer mode already
//!   watches for game drives ([`super::game_drives`]): a `change` with
//!   `DISK_MEDIA_CHANGE=1` (or `DISK_EJECT_REQUEST=1`), or an `add`, of a
//!   `srN` device. While the option is off they are dropped by one atomic
//!   test ([`is_disc_change`]); nothing else runs, no drive is opened.
//! * On, each change (and the start, and turning the option on) looks at
//!   the drives on a short-lived thread ([`scan`]); a game disc is offered
//!   once while it stays in the drive (its table of contents' fingerprint:
//!   the uevents a game left queued, or the kernel sends twice, do not
//!   offer it again), an empty drive forgets it.
//! * The disc's name: the game of its system's list with the same
//!   RetroAchievements hash (`cheevosHash`, which RetroAchievements'
//!   indexing stores), else "<Console> disc <serial>".
//! * ASK: a box "<CONSOLE> DISC" with the name, LAUNCH, COPY TO LIBRARY,
//!   CANCEL. AUTO-LAUNCH: launched at once.
//! * LAUNCH: the disc served at `/tmp/misterstation/disc` and launched
//!   through its system's `<mister>` spec and choices (core, core build),
//!   the UI released as for a game until the menu core is back, then the
//!   disc no longer served. Not while an update runs or waits for a
//!   restart (the same boxes as a game's launch).
//! * COPY TO LIBRARY: the disc written to the system's games folder as
//!   `<name>/<name>.cue` and its tracks, with a progress box that B
//!   cancels; the game lists are reloaded after it.

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::app::guis::gui_loading::GuiLoading;
use crate::app::mister::launcher::{self, GameChoice};
use crate::app::mister::spec::MisterSpec;
use crate::app::mister::system::disc::layout::file_stem;
use crate::app::mister::system::disc::rip::{self, Rip, RipError};
use crate::app::mister::system::disc::{self, Disc, Mode, Probe};
use crate::app::mister::{self, framebuffer};
use crate::app::system_data::{self, SystemData, SystemDataRef};
use crate::app::views::view_controller;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::{self, tr};
use crate::core::utils::string_util::to_upper;
use crate::core::{settings, system_conf, window};

const MB: u64 = 1024 * 1024;

/// What the screens need from the system (a fake in tests).
pub trait Backend: Send + Sync {
    /// The optical drives.
    fn devices(&self) -> Vec<PathBuf>;
    /// What a drive holds (on a worker thread).
    ///
    /// # Errors
    ///
    /// The drive cannot be opened.
    fn probe(&self, device: &Path) -> io::Result<Probe>;
    /// The system playing `disc` and the disc's name (UI thread).
    fn system_for(&self, disc: &Disc) -> Option<(DiscSystem, String)>;
    /// Plays `disc` with `system`'s core (UI thread, blocking: the UI is
    /// released while the core runs).
    ///
    /// # Errors
    ///
    /// The disc cannot be served (its message), or the launch failed.
    fn play(&self, disc: &Disc, system: &DiscSystem) -> Result<(), PlayError>;
    /// COPY TO LIBRARY (on a worker thread).
    ///
    /// # Errors
    ///
    /// See [`RipError`].
    fn rip(
        &self,
        disc: &Disc,
        rip: &Rip,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<PathBuf, RipError>;
    /// The game lists again, after a copy (UI thread).
    fn reload(&self);
}

/// Why a disc did not play.
#[derive(Debug)]
pub enum PlayError {
    /// The disc could not be served.
    Serve(String),
    /// The core could not be launched.
    Launch(mister::MisterError),
}

/// The system playing a disc: what its launch and its copy need.
#[derive(Debug, Clone)]
pub struct DiscSystem {
    pub name: String,
    /// The system's games folder.
    pub folder: PathBuf,
    pub spec: MisterSpec,
    pub choice: GameChoice,
}

/// The real system.
struct SystemBackend;

impl Backend for SystemBackend {
    fn devices(&self) -> Vec<PathBuf> {
        disc::devices()
    }

    fn probe(&self, device: &Path) -> io::Result<Probe> {
        disc::probe(device)
    }

    fn system_for(&self, disc: &Disc) -> Option<(DiscSystem, String)> {
        let (system, loaded) = find_system(disc.systems())?;
        Some((system, title(disc, loaded.as_ref())))
    }

    fn play(&self, disc: &Disc, system: &DiscSystem) -> Result<(), PlayError> {
        let served = disc::serve(disc, Path::new(disc::MOUNT_POINT)).map_err(PlayError::Serve)?;
        let cue = served.cue_path().to_path_buf();
        let result = crate::app::file_data::run_core_session(|| {
            let outcome = launcher::launch_with(&system.spec, &cue, &system.choice)?;
            let launcher::LaunchOutcome::Started { core, .. } = &outcome;
            log::info!("\tMiSTer core \"{core}\" running {}", cue.display());
            if let Err(e) = launcher::wait_until_menu_after(&outcome) {
                log::error!("MiSTer: waiting for the menu core failed: {e}");
            }
            Ok(())
        });
        drop(served);
        result.map_err(PlayError::Launch)
    }

    fn rip(
        &self,
        disc: &Disc,
        plan: &Rip,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<PathBuf, RipError> {
        let mut drive = disc::drive::Drive::open(&disc.device).map_err(|error| RipError::Io {
            what: format!("open {}", disc.device.display()),
            error,
        })?;
        if !disc::drive::SectorReader::same_disc(&mut drive, &disc.layout) {
            return Err(RipError::Io {
                what: disc.device.display().to_string(),
                error: io::Error::new(
                    io::ErrorKind::NotFound,
                    "the disc is no longer in the drive",
                ),
            });
        }
        rip::rip(&mut drive, plan, cancel, progress)
    }

    fn reload(&self) {
        view_controller::reload_all_games(false);
    }
}

/// The disc changes seen by the uevent filter (any thread), and whether
/// they are looked at.
static ENABLED: AtomicBool = AtomicBool::new(false);
static DISC_EVENT: AtomicBool = AtomicBool::new(false);

/// The watch's state (UI thread).
struct State {
    backend: Arc<dyn Backend>,
    /// A scan runs.
    scanning: bool,
    /// Another one is due after it.
    rescan: bool,
    /// The disc offered (or not a game), until a scan finds no disc.
    offered: Option<u64>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// PHYSICAL DISCS now.
#[must_use]
pub fn mode() -> Mode {
    Mode::from_setting(&settings::get_string(disc::SETTING))
}

/// Starts following the drives (MiSTer mode only); with the option on,
/// a disc already in a drive is offered (or launched).
pub fn start() {
    if framebuffer::is_mister() {
        start_with(Arc::new(SystemBackend));
    }
}

fn start_with(backend: Arc<dyn Backend>) {
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            backend,
            scanning: false,
            rescan: false,
            offered: None,
        });
    });
    apply_mode(mode());
}

/// Stops (quitting).
pub fn stop() {
    ENABLED.store(false, Ordering::Release);
    drop(STATE.with_borrow_mut(Option::take));
}

/// PHYSICAL DISCS changed (the STORAGE row): saved at once, and a disc
/// already in a drive is looked at when it is turned on.
pub fn set_mode(new: Mode) {
    if mode() == new {
        return;
    }
    settings::set_string(disc::SETTING, new.as_setting());
    settings::save_file();
    log::info!("Physical discs: {}", new.as_setting());
    apply_mode(new);
}

fn apply_mode(mode: Mode) {
    let on = mode != Mode::Off;
    let was = ENABLED.swap(on, Ordering::AcqRel);
    if !on {
        with_state(|s| s.offered = None);
    } else if !was {
        scan();
    }
}

/// Whether a uevent datagram is a disc change the option looks at (run
/// by the uevent filter, on whatever thread polls; remembered for
/// [`take_event`]).
pub fn is_disc_change(datagram: &[u8]) -> bool {
    if !ENABLED.load(Ordering::Acquire) {
        return false;
    }
    let mut block = false;
    let mut optical = false;
    let mut add = false;
    let mut change = false;
    let mut media = false;
    for field in datagram.split(|&b| b == 0) {
        match field {
            b"SUBSYSTEM=block" => block = true,
            b"ACTION=add" => add = true,
            b"ACTION=change" => change = true,
            b"DISK_MEDIA_CHANGE=1" | b"DISK_EJECT_REQUEST=1" => media = true,
            _ => {
                if let Some(name) = field.strip_prefix(b"DEVNAME=") {
                    let name = name.strip_prefix(b"/dev/").unwrap_or(name);
                    optical = name
                        .strip_prefix(b"sr")
                        .is_some_and(|n| !n.is_empty() && n.iter().all(u8::is_ascii_digit));
                }
            }
        }
    }
    let seen = block && optical && (add || (change && media));
    if seen {
        DISC_EVENT.store(true, Ordering::Release);
    }
    seen
}

/// Whether a disc change was seen since the last call.
pub fn take_event() -> bool {
    DISC_EVENT.swap(false, Ordering::AcqRel)
}

/// The block uevents changed something (or were lost): the drives are
/// looked at again when the option is on.
pub fn on_uevent() {
    if ENABLED.load(Ordering::Acquire) {
        scan();
    }
}

/// Looks at the drives on a worker thread (one at a time).
fn scan() {
    let backend = with_state(|s| {
        if s.scanning {
            s.rescan = true;
            None
        } else {
            s.scanning = true;
            Some(s.backend.clone())
        }
    })
    .flatten();
    let Some(backend) = backend else {
        return;
    };
    let ui = window::ui_thread();
    let spawned = std::thread::Builder::new()
        .name("physical-disc".into())
        .stack_size(256 << 10)
        .spawn(move || {
            let probe = probe_drives(&*backend);
            ui.post(move || on_probe(probe));
        });
    if let Err(e) = spawned {
        log::error!("Physical disc: cannot look at the drives: {e}");
        with_state(|s| s.scanning = false);
    }
}

/// The first game disc of the drives, else the first other disc.
fn probe_drives(backend: &dyn Backend) -> Probe {
    let mut found = Probe::NoDisc;
    for device in backend.devices() {
        match backend.probe(&device) {
            Ok(Probe::Disc(d)) => return Probe::Disc(d),
            Ok(Probe::Unknown(f)) if found == Probe::NoDisc => found = Probe::Unknown(f),
            Ok(_) => {}
            Err(e) => log::warn!("Physical disc: {}: {e}", device.display()),
        }
    }
    found
}

/// A scan's result, on the UI thread.
fn on_probe(probe: Probe) {
    let enabled = ENABLED.load(Ordering::Acquire);
    let Some((rescan, new)) = with_state(|s| {
        s.scanning = false;
        // turned off meanwhile: nothing offered, nothing remembered
        let fingerprint = probe.fingerprint().filter(|_| enabled);
        let new = fingerprint.is_some() && s.offered != fingerprint;
        s.offered = fingerprint;
        (std::mem::take(&mut s.rescan) && enabled, new)
    }) else {
        return;
    };
    if new {
        match probe {
            Probe::Disc(d) => offer(*d),
            Probe::Unknown(_) => log::info!("Physical disc: not a game disc MiSTer plays"),
            Probe::NoDisc => {}
        }
    }
    if rescan {
        scan();
    }
}

/// The first system of `names` that is there: a loaded one, else one of
/// `es_systems.cfg` without games yet.
fn find_system(names: &[&str]) -> Option<(DiscSystem, Option<SystemDataRef>)> {
    let loaded = system_data::system_vector();
    for name in names {
        if let Some(system) = loaded
            .iter()
            .find(|s| s.is_game_system() && s.get_name() == *name)
            && let Some(found) = disc_system(system)
        {
            return Some((found, Some(system.clone())));
        }
    }
    for name in names {
        if let Ok(system) = SystemData::load_system_named(name) {
            let found = disc_system(&system);
            system.destroy();
            if let Some(found) = found {
                return Some((found, None));
            }
        }
    }
    None
}

fn disc_system(system: &SystemData) -> Option<DiscSystem> {
    let spec = system.get_system_env_data().mister.clone()?;
    let name = system.get_name().to_owned();
    let key = mister::core_variants::CHOICE_KEY;
    let variant = system_conf::get(&format!("{name}.{key}"));
    Some(DiscSystem {
        folder: PathBuf::from(system.get_start_path()),
        spec,
        choice: GameChoice {
            core: system.get_core(true),
            core_variant: if variant == "auto" {
                String::new()
            } else {
                variant
            },
            retroachievements_first: settings::get_string(
                mister::core_variants::PREFERENCE_SETTING,
            ) == mister::core_variants::PREFER_RETROACHIEVEMENTS,
            ..GameChoice::default()
        },
        name,
    })
}

/// The disc's name: its game in `system`'s list (same RetroAchievements
/// hash), else [`Disc::default_title`].
fn title(disc: &Disc, system: Option<&SystemDataRef>) -> String {
    if let (Some(system), Some(hash)) = (system, &disc.id.hash) {
        let game = system
            .get_root_folder()
            .get_files_recursive(crate::app::file_data::FileType::Game as u32, false)
            .into_iter()
            .find(|g| {
                g.metadata
                    .borrow()
                    .get("cheevosHash")
                    .eq_ignore_ascii_case(hash)
            });
        if let Some(game) = game {
            return game.get_name();
        }
    }
    disc.default_title()
}

/// A game disc arrived: asked about, or launched.
fn offer(disc: Disc) {
    let Some(backend) = with_state(|s| s.backend.clone()) else {
        return;
    };
    let Some((system, name)) = backend.system_for(&disc) else {
        log::warn!(
            "Physical disc: no system plays {} discs",
            disc.console_name()
        );
        crate::app::guis::mister::system_screen::toast(&locale::fmt(
            tr("{} DISC: NO SYSTEM PLAYS IT"),
            &[&to_upper(disc.console_name())],
        ));
        return;
    };
    log::info!(
        "Physical disc: {} disc \"{name}\" ({}), system {}",
        disc.console_name(),
        disc.stem(),
        system.name
    );
    if mode() == Mode::Auto {
        launch(disc, system);
        return;
    }
    let text = locale::fmt(tr("{} DISC\n{}"), &[&to_upper(disc.console_name()), &name]);
    let disc = Rc::new(disc);
    let system = Rc::new(system);
    let (d1, s1) = (disc.clone(), system.clone());
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        &text,
        tr("LAUNCH"),
        Some(Rc::new(move || launch((*d1).clone(), (*s1).clone()))),
        tr("COPY TO LIBRARY"),
        Some(Rc::new(move || {
            copy_to_library((*disc).clone(), (*system).clone(), &name);
        })),
        tr("CANCEL"),
        None,
    )));
}

/// LAUNCH (see the module docs).
fn launch(disc: Disc, system: DiscSystem) {
    if launcher::reboot_pending() {
        view_controller::offer_restart_for_update();
        return;
    }
    if super::updates::update_running() {
        view_controller::refuse_launch_during_update();
        return;
    }
    let Some(backend) = with_state(|s| s.backend.clone()) else {
        return;
    };
    // the window must not be in use up the stack when it is released
    window::defer(move || {
        log::info!("Physical disc: launching {}", disc.stem());
        match backend.play(&disc, &system) {
            Ok(()) => {}
            Err(PlayError::Serve(e)) => {
                log::error!("Physical disc: cannot serve the disc: {e}");
                super::system_screen::message_fmt(tr("THE DISC CANNOT BE READ:\n{}"), &e);
            }
            Err(PlayError::Launch(e)) => {
                log::error!("...MiSTer launch of the disc failed: {e}");
                let text = match e {
                    mister::MisterError::CoreNotFound(_) => tr("CORE IS MISSING").to_owned(),
                    e => locale::fmt(tr("THE DISC COULD NOT BE LAUNCHED:\n{}"), &[&e.to_string()]),
                };
                super::system_screen::message(&text);
            }
        }
    });
}

/// COPY TO LIBRARY (see the module docs).
fn copy_to_library(disc: Disc, system: DiscSystem, name: &str) {
    let Some(backend) = with_state(|s| s.backend.clone()) else {
        return;
    };
    let plan = Rip {
        folder: system.folder,
        name: file_stem(name),
        layout: disc.layout.clone(),
    };
    if plan.destination().exists() {
        super::system_screen::message(&error_text(&RipError::Exists(plan.destination())));
        return;
    }
    log::info!(
        "Physical disc: copying {} to {}",
        disc.stem(),
        plan.destination().display()
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let reload = backend.clone();
    let popup = GuiLoading::new(
        tr("COPYING THE DISC..."),
        move |handler| {
            let mut shown = None;
            backend.rip(&disc, &plan, &flag, &mut |done, total| {
                let key = (percent(done, total), done / MB);
                if shown != Some(key) {
                    shown = Some(key);
                    handler.set_text(&progress_text(done, total));
                }
            })
        },
        Some(Box::new(
            move |result: Result<PathBuf, RipError>| match result {
                Ok(cue) => {
                    log::info!("Physical disc: copied to {}", cue.display());
                    super::system_screen::toast(tr("THE DISC WAS COPIED TO THE LIBRARY"));
                    reload.reload();
                }
                Err(RipError::Cancelled) => log::info!("Physical disc: copy cancelled"),
                Err(e) => {
                    log::error!("Physical disc: copy failed: {e}");
                    super::system_screen::message(&error_text(&e));
                }
            },
        )),
    )
    .with_cancel(cancel);
    window::push_gui(gui_component::make(popup));
}

fn percent(done: u64, total: u64) -> u64 {
    (done.min(total) * 100).checked_div(total).unwrap_or(100)
}

/// The copy's progress: `COPYING THE DISC 42% (280 / 663 MB)`.
fn progress_text(done: u64, total: u64) -> String {
    format!(
        "{} {}% ({} / {} MB)",
        tr("COPYING THE DISC"),
        percent(done, total),
        done / MB,
        total.div_ceil(MB)
    )
}

/// The message of a failed copy.
fn error_text(error: &RipError) -> String {
    match error {
        RipError::Exists(path) => locale::fmt(
            tr("\"{}\" IS ALREADY IN THE LIBRARY."),
            &[&path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())],
        ),
        RipError::NoSpace { needed, available } => locale::fmt(
            tr("NOT ENOUGH FREE SPACE TO COPY THIS DISC: {} MB NEEDED, {} MB AVAILABLE."),
            &[&needed.div_ceil(MB), &(available / MB)],
        ),
        RipError::Read { lba, error } => locale::fmt(
            tr("THE DISC COULD NOT BE READ AT SECTOR {}:\n{}"),
            &[lba, error],
        ),
        RipError::Io { .. } => locale::fmt(
            tr("THE DISC COULD NOT BE COPIED:\n{}"),
            &[&error.to_string()],
        ),
        RipError::Cancelled => tr("COPY CANCELLED").to_owned(),
    }
}

#[cfg(test)]
mod tests;
