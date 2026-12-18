//! UPDATES > SYSTEMS CATALOGUE: the MiSTer systems catalogue in use and
//! newer revisions of it installed without a MiSTerStation release
//! (`mister::catalogue`, `system::update::systems_catalogue`).
//!
//! * IN USE: the catalogue's revision and where it comes from (built in,
//!   installed, the user's own `es_systems.cfg` or `es_systems_custom.cfg`),
//!   and why an installed one is not used.
//! * CHECK FOR A NEWER CATALOGUE: MiSTerStation's latest release, online,
//!   only when asked; a newer catalogue is downloaded and checked, then
//!   installed after a question that names the systems it adds and drops.
//! * INSTALL FROM A FILE: the same file from a
//!   `misterstation-offline-update` folder, with no network.
//! * RESTORE THE PREVIOUS CATALOGUE, USE THE BUILT-IN CATALOGUE: the
//!   rollbacks.
//!
//! After a change the systems are reloaded when the user says so
//! (`gui_menu::update_game_lists`), else at the next start.
//!
//! Cost: nothing until UPDATES opens; its overview then reads the start
//! of ES's file and of the installed catalogue (a few KB), on the menus'
//! background worker like every system call of these screens.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::system_screen::{self, Loaded};
use super::updates;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::catalogue::{Choice, Header, Source, Unusable};
use crate::app::mister::system::update::systems_catalogue::{
    self as sc, Candidate, CatalogueError, CatalogueFile, Checked, InUse, State,
};
use crate::core::locale::{self, n_, tr};
use crate::core::utils::string_util::to_upper;

/// What the screen needs from the system (a fake in tests).
pub trait CatalogueBackend: Send + Sync {
    /// The catalogues on the card (background).
    fn state(&self) -> State;
    /// CHECK FOR A NEWER CATALOGUE (background).
    ///
    /// # Errors
    ///
    /// Why no catalogue is offered.
    fn check(&self) -> Result<Checked, CatalogueError>;
    /// The catalogue files of the offline update folders (background).
    fn files(&self) -> Vec<CatalogueFile>;
    /// Reads and checks the catalogue file at `path` (background).
    ///
    /// # Errors
    ///
    /// Why it cannot be installed.
    fn read_file(&self, path: &Path) -> Result<Candidate, CatalogueError>;
    /// Installs a checked catalogue (background).
    ///
    /// # Errors
    ///
    /// Why it was not saved: the catalogue installed before stays.
    fn install(&self, candidate: &Candidate) -> Result<(), CatalogueError>;
    /// RESTORE THE PREVIOUS CATALOGUE (background).
    ///
    /// # Errors
    ///
    /// Why nothing changed.
    fn restore_previous(&self) -> Result<Header, CatalogueError>;
    /// USE THE BUILT-IN CATALOGUE (background).
    ///
    /// # Errors
    ///
    /// Why nothing changed.
    fn use_builtin(&self) -> Result<(), CatalogueError>;
    /// Reloads the systems (GUI thread).
    fn reload(&self);
}

/// The real system: `~/.emulationstation`, ES's systems file, this
/// MiSTerStation's version.
#[derive(Default)]
pub struct SystemCatalogue;

impl SystemCatalogue {
    fn user_es() -> PathBuf {
        PathBuf::from(crate::core::paths::user_es())
    }

    fn es_path() -> String {
        crate::app::system_data::SystemData::get_config_path(false)
    }

    fn in_use() -> InUse {
        InUse::read(&Self::user_es(), &Self::es_path(), PROGRAM)
    }
}

/// This MiSTerStation's version.
const PROGRAM: &str = crate::app::update_check::PROGRAM_VERSION;

impl CatalogueBackend for SystemCatalogue {
    fn state(&self) -> State {
        State::read(
            &Self::user_es(),
            &Self::es_path(),
            PROGRAM,
            crate::app::mister::catalogue::loaded(),
        )
    }

    fn check(&self) -> Result<Checked, CatalogueError> {
        use crate::app::mister::system::update::{self, Setup, config};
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
            .map_err(|e| CatalogueError::Fetch(e.to_string()))?;
        let sys = setup.roots.sys.clone();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        sc::check_online(
            &fetcher,
            &crate::app::update_check::release::url(),
            crate::core::components::system_status::ip_address_connected(),
            &|| {
                update::clock::wait_until_usable(
                    &|| update::clock::status(&sys).usable(),
                    sc::CLOCK_WAIT,
                    &cancel,
                )
                .is_ok()
            },
            &Self::in_use(),
            PROGRAM,
            &cancel,
        )
    }

    fn files(&self) -> Vec<CatalogueFile> {
        sc::catalogue_files(&crate::app::mister::system::Roots::system())
    }

    fn read_file(&self, path: &Path) -> Result<Candidate, CatalogueError> {
        sc::read_file(path, &Self::in_use(), PROGRAM)
    }

    fn install(&self, candidate: &Candidate) -> Result<(), CatalogueError> {
        sc::install(&Self::user_es(), &candidate.data)?;
        log::info!(
            "MiSTer: systems catalogue revision {} installed",
            candidate.header.revision
        );
        Ok(())
    }

    fn restore_previous(&self) -> Result<Header, CatalogueError> {
        let header = sc::restore_previous(&Self::user_es(), PROGRAM)?;
        log::info!(
            "MiSTer: systems catalogue revision {} restored",
            header.revision
        );
        Ok(header)
    }

    fn use_builtin(&self) -> Result<(), CatalogueError> {
        sc::use_builtin(&Self::user_es())?;
        log::info!("MiSTer: the built-in systems catalogue is used");
        Ok(())
    }

    fn reload(&self) {
        crate::app::guis::gui_menu::update_game_lists(false);
    }
}

/// The screen's title.
const TITLE: &str = n_("SYSTEMS CATALOGUE");

/// What `choice` loads, as a row's value.
#[must_use]
pub fn choice_text(choice: &Choice) -> String {
    match (choice.source, choice.revision) {
        (Source::Installed, Some(r)) => locale::fmt(tr("REVISION {} (INSTALLED)"), &[&r]),
        (Source::BuiltIn, Some(r)) => locale::fmt(tr("REVISION {} (BUILT IN)"), &[&r]),
        (Source::Custom, _) => tr("ES_SYSTEMS_CUSTOM.CFG").to_owned(),
        _ => tr("YOUR ES_SYSTEMS.CFG").to_owned(),
    }
}

/// UPDATES' row: the catalogue in use (`state`: `None` when it could not
/// be read), opening SYSTEMS CATALOGUE.
pub fn add_row(s: &mut GuiSettings, state: Option<&State>) {
    let value = state.map_or_else(String::new, |st| choice_text(&st.in_use));
    system_screen::add_action(
        s,
        tr(TITLE),
        tr("THE SYSTEMS AND CORES MISTERSTATION KNOWS, UPDATED WITHOUT A MISTERSTATION UPDATE"),
        &value,
        || open(Arc::new(SystemCatalogue)),
    );
}

/// Opens SYSTEMS CATALOGUE on `backend`.
pub fn open(backend: Arc<dyn CatalogueBackend>) {
    let load = backend.clone();
    Loaded::open(
        tr(TITLE),
        move || load.state(),
        move |s, state, screen| build(s, &backend, &state, screen),
    );
}

fn build(
    s: &mut GuiSettings,
    backend: &Arc<dyn CatalogueBackend>,
    state: &State,
    screen: &Loaded<State>,
) {
    let mut notes: Vec<String> = Vec::new();
    if let Some(why) = &state.in_use.refused {
        notes.push(locale::fmt(
            tr("THE INSTALLED CATALOGUE IS NOT USED: {}"),
            &[&to_upper(why)],
        ));
    }
    if state.in_use.source == Source::Custom {
        notes.push(tr("ES_SYSTEMS_CUSTOM.CFG REPLACES EVERY CATALOGUE WHILE IT EXISTS").to_owned());
    }
    if state.reload_pending() {
        notes.push(
            tr("THE SYSTEMS LOADED NOW COME FROM ANOTHER CATALOGUE: RELOAD THEM TO USE THIS ONE")
                .to_owned(),
        );
    }
    system_screen::add_info(
        s,
        tr("IN USE"),
        &notes.join(" "),
        &choice_text(&state.in_use),
    );
    if let Some(r) = state.builtin {
        system_screen::add_info(
            s,
            tr("BUILT-IN CATALOGUE"),
            "",
            &locale::fmt(tr("REVISION {}"), &[&r]),
        );
    }
    {
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::add_action(
            s,
            tr("CHECK FOR A NEWER CATALOGUE"),
            tr("IN MISTERSTATION'S LATEST RELEASE, ONLINE"),
            "",
            move || check(&backend, &screen),
        );
    }
    {
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::add_action(
            s,
            tr("INSTALL FROM A FILE"),
            tr(
                "A MISTER-CATALOGUE-<REVISION>.CFG AND ITS .SHA256 IN A MISTERSTATION-OFFLINE-UPDATE \
                FOLDER ON THE SD CARD OR A USB DRIVE, WITHOUT THE NETWORK",
            ),
            "",
            move || from_file(&backend, &screen),
        );
    }
    if let Some(previous) = &state.previous {
        let value = match previous {
            Ok(h) => locale::fmt(tr("REVISION {}"), &[&h.revision]),
            Err(_) => tr("UNREADABLE").to_owned(),
        };
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::add_action(
            s,
            tr("RESTORE THE PREVIOUS CATALOGUE"),
            tr("THE INSTALLED ONE BECOMES THE PREVIOUS ONE"),
            &value,
            move || restore(&backend, &screen),
        );
    }
    if state.installed.is_some() {
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::add_action(
            s,
            tr("USE THE BUILT-IN CATALOGUE"),
            tr("THE INSTALLED ONE IS KEPT AS THE PREVIOUS ONE"),
            "",
            move || builtin(&backend, &screen),
        );
    }
}

/// An error as shown.
fn error_text(e: &CatalogueError) -> String {
    match e {
        CatalogueError::NoNetwork => tr(
            "NO NETWORK: CONNECT MISTER TO A NETWORK, OR COPY THE CATALOGUE TO A \
            MISTERSTATION-OFFLINE-UPDATE FOLDER AND INSTALL IT FROM THE FILE.",
        )
        .to_owned(),
        CatalogueError::Clock => tr(
            "MISTER'S CLOCK IS NOT SET YET (NO TIME SERVER REACHED): TRY AGAIN IN A MOMENT, \
            OR INSTALL THE CATALOGUE FROM A FILE.",
        )
        .to_owned(),
        CatalogueError::NotInRelease(tag) => locale::fmt(
            tr("MISTERSTATION {} HAS NO SYSTEMS CATALOGUE."),
            &[&to_upper(tag)],
        ),
        CatalogueError::NotNewer { revision, in_use } => locale::fmt(
            tr("REVISION {} IS NOT NEWER THAN THE CATALOGUE IN USE (REVISION {})."),
            &[revision, in_use],
        ),
        CatalogueError::Unusable(Unusable::Version(v)) => locale::fmt(
            tr("THIS CATALOGUE NEEDS MISTERSTATION {} OR LATER: UPDATE MISTERSTATION FIRST."),
            &[&to_upper(v)],
        ),
        CatalogueError::Unusable(Unusable::Format(_)) => {
            tr("THIS CATALOGUE IS FOR A NEWER MISTERSTATION: UPDATE MISTERSTATION FIRST.")
                .to_owned()
        }
        e => to_upper(&e.to_string()),
    }
}

/// CHECK FOR A NEWER CATALOGUE.
fn check(backend: &Arc<dyn CatalogueBackend>, screen: &Loaded<State>) {
    let b = backend.clone();
    let backend = backend.clone();
    let screen = screen.clone();
    system_screen::busy(
        tr("CHECKING FOR A NEWER CATALOGUE..."),
        move || b.check(),
        move |r| match r {
            Ok(Checked::UpToDate(_)) => {
                system_screen::toast(tr("THE SYSTEMS CATALOGUE IS UP TO DATE"));
            }
            Ok(Checked::Available(c)) => offer(&backend, &screen, *c),
            Err(e) => system_screen::message_fmt(
                tr("COULD NOT CHECK FOR A NEWER CATALOGUE: THE CATALOGUE IN USE IS KEPT.\n{}"),
                &error_text(&e),
            ),
        },
    );
}

/// INSTALL FROM A FILE: the files found now; several: a picker.
fn from_file(backend: &Arc<dyn CatalogueBackend>, screen: &Loaded<State>) {
    let find = backend.clone();
    let backend = backend.clone();
    let screen = screen.clone();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || find.files(),
        move |files| match files.as_slice() {
            [] => system_screen::message(tr(
                "NO SYSTEMS CATALOGUE FOUND. COPY MISTER-CATALOGUE-<REVISION>.CFG AND ITS .SHA256 \
                (ASSETS OF MISTERSTATION'S RELEASES) TO A MISTERSTATION-OFFLINE-UPDATE FOLDER ON \
                THE SD CARD OR A USB DRIVE.",
            )),
            [one] => read(&backend, &screen, one.path.clone()),
            _ => {
                let choices = files
                    .iter()
                    .map(|f| {
                        let label = locale::fmt(
                            tr("REVISION {} ON {}"),
                            &[&f.revision, &updates::drive_label(f.kind, &f.drive)],
                        );
                        (label, f.path.to_string_lossy().into_owned())
                    })
                    .collect();
                system_screen::pick(tr("INSTALL FROM A FILE"), choices, "", move |path| {
                    read(&backend, &screen, PathBuf::from(path));
                });
            }
        },
    );
}

/// Reads and checks the file at `path`, then offers it.
fn read(backend: &Arc<dyn CatalogueBackend>, screen: &Loaded<State>, path: PathBuf) {
    let b = backend.clone();
    let backend = backend.clone();
    let screen = screen.clone();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || b.read_file(&path),
        move |r| match r {
            Ok(c) => offer(&backend, &screen, c),
            Err(e) => system_screen::message_fmt(
                tr("THIS CATALOGUE CANNOT BE INSTALLED: THE CATALOGUE IN USE IS KEPT.\n{}"),
                &error_text(&e),
            ),
        },
    );
}

/// A few names of `names`, and how many more.
fn some_names(names: &[String]) -> String {
    const SHOWN: usize = 8;
    let mut text = to_upper(&names[..names.len().min(SHOWN)].join(", "));
    if names.len() > SHOWN {
        text.push(' ');
        text.push_str(&locale::fmt(tr("AND {} MORE"), &[&(names.len() - SHOWN)]));
    }
    text
}

/// Asks to install the checked catalogue `c`.
fn offer(backend: &Arc<dyn CatalogueBackend>, screen: &Loaded<State>, c: Candidate) {
    let mut text = locale::fmt(
        tr("SYSTEMS CATALOGUE REVISION {} ({} SYSTEMS) IS READY."),
        &[&c.header.revision, &c.systems],
    );
    if !c.added.is_empty() {
        text.push('\n');
        text.push_str(&locale::fmt(tr("NEW: {}"), &[&some_names(&c.added)]));
    }
    if !c.removed.is_empty() {
        text.push('\n');
        text.push_str(&locale::fmt(
            tr("NO LONGER LISTED: {}"),
            &[&some_names(&c.removed)],
        ));
    }
    text.push('\n');
    text.push_str(tr("INSTALL IT?"));
    let backend = backend.clone();
    let screen = screen.clone();
    let c = Arc::new(c);
    system_screen::confirm(&text, tr("INSTALL"), tr("NO"), move || {
        let b = backend.clone();
        let backend = backend.clone();
        let c = c.clone();
        screen.act(
            tr("SAVING..."),
            move || {
                let r = b.install(&c);
                (r, b.state())
            },
            move |(r, state)| changed(&backend, r.map(drop), &state),
        );
    });
}

/// RESTORE THE PREVIOUS CATALOGUE.
fn restore(backend: &Arc<dyn CatalogueBackend>, screen: &Loaded<State>) {
    let backend = backend.clone();
    let screen = screen.clone();
    system_screen::confirm(
        tr("RESTORE THE PREVIOUS SYSTEMS CATALOGUE?"),
        tr("RESTORE"),
        tr("NO"),
        move || {
            let b = backend.clone();
            let backend = backend.clone();
            screen.act(
                tr("SAVING..."),
                move || {
                    let r = b.restore_previous();
                    (r, b.state())
                },
                move |(r, state)| changed(&backend, r.map(drop), &state),
            );
        },
    );
}

/// USE THE BUILT-IN CATALOGUE.
fn builtin(backend: &Arc<dyn CatalogueBackend>, screen: &Loaded<State>) {
    let backend = backend.clone();
    let screen = screen.clone();
    system_screen::confirm(
        tr(
            "USE THE BUILT-IN SYSTEMS CATALOGUE? THE INSTALLED ONE IS KEPT: RESTORE THE PREVIOUS CATALOGUE BRINGS IT BACK.",
        ),
        tr("YES"),
        tr("NO"),
        move || {
            let b = backend.clone();
            let backend = backend.clone();
            screen.act(
                tr("SAVING..."),
                move || {
                    let r = b.use_builtin();
                    (r, b.state())
                },
                move |(r, state)| changed(&backend, r, &state),
            );
        },
    );
}

/// The end of a change: UPDATES' row refreshed, then what follows (the
/// reload, or why the change is not used).
fn changed(backend: &Arc<dyn CatalogueBackend>, result: Result<(), CatalogueError>, state: &State) {
    updates::refresh_screen();
    if let Err(e) = result {
        system_screen::message_fmt(
            tr("THE SYSTEMS CATALOGUE WAS NOT CHANGED.\n{}"),
            &error_text(&e),
        );
        return;
    }
    let mut text = locale::fmt(tr("IN USE: {}."), &[&choice_text(&state.in_use)]);
    if let Some(why) = &state.in_use.refused {
        text.push('\n');
        text.push_str(&locale::fmt(
            tr("THE INSTALLED CATALOGUE IS NOT USED: {}"),
            &[&to_upper(why)],
        ));
    }
    if !state.reload_pending() {
        system_screen::message(&text);
        return;
    }
    text.push('\n');
    text.push_str(tr("RELOAD THE SYSTEMS NOW? OTHERWISE AT THE NEXT START."));
    let backend = backend.clone();
    system_screen::confirm(&text, tr("RELOAD"), tr("LATER"), move || backend.reload());
}

#[cfg(test)]
mod tests;
