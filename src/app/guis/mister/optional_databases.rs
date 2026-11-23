//! OPTIONAL DATABASES (UPDATES, DATABASES group): Batocera's content
//! downloader on MiSTer. The well-known optional databases of
//! Downloader / Update_All (`update::catalog`), each INSTALLED (listed in
//! `downloader.ini` or a drop-in file) or NOT INSTALLED, with what it
//! adds; A adds a database to `downloader.ini` or removes it, after a
//! confirmation (`update::ini_edit`). The files themselves are installed
//! by START UPDATE, as Batocera's store installs after its list; a removed
//! database's files stay on the card (Downloader and the updater never
//! delete the files of a database `downloader.ini` no longer lists).
//!
//! Nothing changes while an update runs. Cost: nothing until opened;
//! opening reads `downloader.ini` and its drop-ins on the background
//! worker, an edit reads them and writes `downloader.ini` there too.
//!
//! [`offer_for_sinden`]: the first time a Sinden lightgun is seen
//! (`system::kernel_modules`), its databases not listed yet are offered
//! in one question.

use std::sync::Arc;

use super::system_screen::{self, Loaded};
use super::updates::{self, SystemUpdates, UpdatesBackend};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::update::catalog::{CATALOG, CatalogDb, Category};
use crate::app::mister::system::update::ini_edit::{Place, Removed};
use crate::core::locale::{self, tr};
use crate::core::utils::string_util::to_upper;
use crate::core::window;

/// What the screen shows: where each database of [`CATALOG`] is listed
/// (same order), or why `downloader.ini` cannot be read.
pub type Places = Result<Vec<Place>, String>;

/// Opens OPTIONAL DATABASES on `backend`.
pub fn open(backend: Arc<dyn UpdatesBackend>) {
    let load = backend.clone();
    Loaded::open(
        tr("OPTIONAL DATABASES"),
        move || load.optional_databases(),
        move |s, places, screen| build(s, &backend, places, screen),
    );
}

fn category_title(c: Category) -> &'static str {
    match c {
        Category::Cores => tr("CORES"),
        Category::Tools => tr("TOOLS"),
        Category::Roms => tr("BIOS AND ROMS"),
        Category::Extras => tr("DECORATIONS"),
    }
}

fn build(
    s: &mut GuiSettings,
    backend: &Arc<dyn UpdatesBackend>,
    places: Places,
    screen: &Loaded<Places>,
) {
    let places = match places {
        Ok(p) if p.len() == CATALOG.len() => p,
        Ok(_) => return,
        Err(e) => {
            system_screen::add_info(s, tr("DOWNLOADER.INI"), &to_upper(&e), "");
            return;
        }
    };
    for category in Category::ALL {
        s.add_group(category_title(category));
        for (db, place) in CATALOG.iter().zip(&places) {
            if db.category != category {
                continue;
            }
            let value = match place {
                Place::Absent => tr("NOT INSTALLED"),
                Place::Main | Place::DropIn(_) => tr("INSTALLED"),
            };
            let backend = backend.clone();
            let screen = screen.clone();
            let place = place.clone();
            system_screen::add_action(
                s,
                &to_upper(db.title),
                &to_upper(db.description),
                value,
                move || choose(&backend, &screen, db, &place),
            );
        }
    }
}

/// A database was selected: add it, remove it, or say why not.
fn choose(
    backend: &Arc<dyn UpdatesBackend>,
    screen: &Loaded<Places>,
    db: &'static CatalogDb,
    place: &Place,
) {
    if updates::running().is_some() {
        system_screen::message(tr("AN UPDATE IS RUNNING: TRY AGAIN ONCE IT HAS ENDED."));
        return;
    }
    let title = to_upper(db.title);
    match place {
        Place::Absent => {
            let mut text = String::new();
            if !db.requires.is_empty() {
                text.push_str(&to_upper(db.requires));
                text.push('\n');
            }
            text.push_str(&locale::fmt(
                tr("ADD {} TO DOWNLOADER.INI? START UPDATE THEN INSTALLS ITS FILES."),
                &[&title],
            ));
            let backend = backend.clone();
            let screen = screen.clone();
            system_screen::confirm(&text, tr("YES"), tr("NO"), move || {
                let backend = backend.clone();
                let title = title.clone();
                screen.act(
                    tr("SAVING..."),
                    move || backend.add_database(db),
                    move |r| added(&title, r),
                );
            });
        }
        Place::Main => {
            let backend = backend.clone();
            let screen = screen.clone();
            let text = locale::fmt(
                tr(
                    "REMOVE {} FROM DOWNLOADER.INI? ITS FILES STAY ON THE CARD, UPDATES NO LONGER CHANGE THEM.",
                ),
                &[&title],
            );
            system_screen::confirm(&text, tr("REMOVE"), tr("NO"), move || {
                let backend = backend.clone();
                let title = title.clone();
                screen.act(
                    tr("SAVING..."),
                    move || backend.remove_database(db),
                    move |r| removed(&title, r),
                );
            });
        }
        Place::DropIn(file) => {
            let file = file
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            system_screen::message(&locale::fmt(
                tr("{} IS LISTED IN {}, NOT IN DOWNLOADER.INI: IT CANNOT BE REMOVED HERE."),
                &[&title, &to_upper(&file)],
            ));
        }
    }
}

/// A Sinden lightgun was seen for the first time and `dbs` (its camera
/// driver; the Sinden cores have their own offer, `sinden_cores`) are not
/// in `downloader.ini`: YES adds them
/// (on a worker thread, under the updater's run lock), each confirmed
/// like an addition from the list.
pub fn offer_for_sinden(dbs: &[&'static CatalogDb]) {
    let titles: Vec<String> = dbs.iter().map(|d| to_upper(d.title)).collect();
    let text = locale::fmt(
        tr(
            "SINDEN LIGHTGUN DETECTED. ADD {} TO DOWNLOADER.INI? START UPDATE THEN INSTALLS THEM, AND LATER UPDATES KEEP THEM UP TO DATE.",
        ),
        &[&titles.join(", ")],
    );
    let dbs = dbs.to_vec();
    system_screen::confirm(&text, tr("YES"), tr("NO"), move || {
        let dbs = dbs.clone();
        let ui = window::ui_thread();
        let spawned = std::thread::Builder::new()
            .name("optional-databases".into())
            .stack_size(crate::app::mister::system::update::STACK_SIZE)
            .spawn(move || {
                let backend = SystemUpdates::default();
                let results: Vec<(String, Result<(), String>)> = dbs
                    .iter()
                    .map(|d| (to_upper(d.title), backend.add_database(d)))
                    .collect();
                ui.post(move || {
                    for (title, result) in results {
                        added(&title, result);
                    }
                });
            });
        if let Err(e) = spawned {
            system_screen::message_fmt(
                tr("COULD NOT CHANGE DOWNLOADER.INI:\n{}"),
                &to_upper(&e.to_string()),
            );
        }
    });
}

/// The end of an addition: a toast, or why `downloader.ini` was left
/// unchanged (also for the Sinden cores' offer).
pub(super) fn added(title: &str, result: Result<(), String>) {
    match result {
        Ok(()) => {
            system_screen::toast(&locale::fmt(
                tr("{} ADDED: START UPDATE TO INSTALL IT"),
                &[&title],
            ));
            updates::refresh_screen();
        }
        Err(e) => {
            system_screen::message_fmt(tr("COULD NOT CHANGE DOWNLOADER.INI:\n{}"), &to_upper(&e));
        }
    }
}

fn removed(title: &str, result: Result<Removed, String>) {
    match result {
        Ok(r) => {
            system_screen::toast(&locale::fmt(tr("{} REMOVED"), &[&title]));
            updates::refresh_screen();
            if r.still_in_drop_in {
                system_screen::message(&locale::fmt(
                    tr("{} IS ALSO LISTED IN A DROP-IN FILE: DOWNLOADER STILL INSTALLS IT."),
                    &[&title],
                ));
            } else if r.distribution_back {
                system_screen::message(tr(
                    "DOWNLOADER.INI LISTS NO OTHER DATABASE: DOWNLOADER USES DISTRIBUTION_MISTER AGAIN.",
                ));
            }
        }
        Err(e) => {
            system_screen::message_fmt(tr("COULD NOT CHANGE DOWNLOADER.INI:\n{}"), &to_upper(&e));
        }
    }
}
