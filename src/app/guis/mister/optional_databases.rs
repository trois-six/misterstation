//! OPTIONAL DATABASES (UPDATES, DATABASES group): Batocera's content
//! downloader on MiSTer. The optional databases Update_All's settings
//! screen offers (`update::catalog`, in its groups), MiSTerStation's own,
//! and the other databases of `downloader.ini` (gone from Update_All's
//! list, or the user's own), each INSTALLED (listed in `downloader.ini` or
//! a drop-in file) or NOT INSTALLED, with what it adds; A adds a database
//! to `downloader.ini` or removes it, after a confirmation
//! (`update::ini_edit`). The files themselves are installed by START
//! UPDATE, as Batocera's store installs after its list; a removed
//! database's files stay on the card (Downloader and the updater never
//! delete the files of a database `downloader.ini` no longer lists).
//!
//! At the top: which list is in use (built in, or Update_All's release
//! or file it was updated from), UPDATE THE LIST (Update_All's latest
//! release, only when asked: `update::catalog_source`), LOAD THE LIST
//! FROM A FILE (an `update_all.pyz` on the SD card or a USB drive, with no
//! network) and ADD A DATABASE (the user's own, by its URL or from a
//! database file).
//!
//! Nothing changes while an update runs. Cost: nothing until opened;
//! opening reads the saved list, `downloader.ini` and its drop-ins on the
//! background worker, an edit reads them and writes `downloader.ini`
//! there too.
//!
//! [`offer_for_sinden`]: the first time a Sinden lightgun is seen
//! (`system::kernel_modules`), its databases not listed yet are offered
//! in one question.

use std::path::PathBuf;
use std::sync::Arc;

use super::system_screen::{self, Loaded};
use super::updates::{self, SystemUpdates, UpdatesBackend};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::update::catalog::{
    self, CatalogDb, InUse, OWN, OWN_GROUP, Origin, Other, Places,
};
use crate::app::mister::system::update::catalog_source::{CatalogError, CatalogUpdated};
use crate::app::mister::system::update::ini_edit::{self, Place, Removed};
use crate::app::mister::system::update::ua_store::ArtworkStyles;
use crate::core::locale::{self, tr};
use crate::core::utils::string_util::to_upper;
use crate::core::utils::time_util;
use crate::core::window;

/// What the screen shows: the list in use, and where each database is
/// listed (or why `downloader.ini` cannot be read).
#[derive(Debug, Clone)]
pub struct Listing {
    pub in_use: InUse,
    pub places: Result<Places, String>,
    /// Update_All's box styles (GAME ARTWORK DATABASES only, which reads
    /// them; empty otherwise).
    pub box_styles: ArtworkStyles,
}

impl Listing {
    /// Where the database `section` (any case) of the list or of
    /// MiSTerStation's is listed.
    ///
    /// # Errors
    ///
    /// Why `downloader.ini` cannot be read.
    pub fn place_of(&self, section: &str) -> Result<Place, String> {
        let places = self.places.as_ref().map_err(Clone::clone)?;
        let list = self
            .in_use
            .catalog
            .dbs
            .iter()
            .zip(&places.dbs)
            .chain(OWN.iter().zip(&places.own));
        Ok(list
            .into_iter()
            .find(|(d, _)| d.section.eq_ignore_ascii_case(section))
            .map_or(Place::Absent, |(_, p)| p.clone()))
    }
}

/// The screen's title.
const TITLE: &str = "OPTIONAL DATABASES";

/// Opens OPTIONAL DATABASES on `backend`.
pub fn open(backend: Arc<dyn UpdatesBackend>) {
    let load = backend.clone();
    Loaded::open(
        tr(TITLE),
        move || load.optional_databases(),
        move |s, listing, screen| build(s, &backend, listing, screen),
    );
}

/// `UpdateAll_2026-12-10_22.45.44` → `2026-12-10`; another tag as it is.
fn tag_date(tag: &str) -> &str {
    tag.strip_prefix("UpdateAll_")
        .and_then(|t| t.get(..10))
        .filter(|d| d.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
        .unwrap_or(tag)
}

fn date(at: Option<i64>) -> Option<String> {
    at.map(|t| time_util::time_to_string(t, "%Y-%m-%d"))
}

/// The list in use: its row's value and description.
fn origin_text(origin: &Origin) -> (String, String) {
    match origin {
        Origin::BuiltIn { tag } => (
            tr("BUILT IN").to_owned(),
            locale::fmt(
                tr("UPDATE_ALL'S LIST OF {}, BUILT INTO MISTERSTATION"),
                &[&to_upper(tag_date(tag))],
            ),
        ),
        Origin::Release { tag, at, .. } => {
            let release = to_upper(tag_date(tag));
            let text = match date(*at) {
                Some(d) => locale::fmt(
                    tr("UPDATE_ALL'S LIST OF {}, UPDATED ON {}"),
                    &[&release, &d],
                ),
                None => locale::fmt(tr("UPDATE_ALL'S LIST OF {}"), &[&release]),
            };
            (tr("UPDATE_ALL").to_owned(), text)
        }
        Origin::File { name, commit, at } => {
            let what = to_upper(&match commit {
                Some(c) => format!("{name} ({c})"),
                None => name.clone(),
            });
            let text = match date(*at) {
                Some(d) => locale::fmt(tr("LOADED FROM {} ON {}"), &[&what, &d]),
                None => locale::fmt(tr("LOADED FROM {}"), &[&what]),
            };
            (tr("FILE").to_owned(), text)
        }
    }
}

fn place_text(place: &Place) -> &'static str {
    match place {
        Place::Absent => tr("NOT INSTALLED"),
        Place::Main | Place::UpdateAll(_) | Place::DropIn(_) => tr("INSTALLED"),
    }
}

/// What a row does on A.
#[derive(Clone)]
pub(super) struct Row {
    pub(super) section: String,
    pub(super) db_url: String,
    pub(super) title: String,
    pub(super) requires: String,
    pub(super) place: Place,
}

impl Row {
    fn of(db: &CatalogDb, place: &Place) -> Self {
        Self {
            section: db.section.to_string(),
            db_url: db.db_url.to_string(),
            title: to_upper(&db.title),
            requires: to_upper(&db.requires),
            place: place.clone(),
        }
    }
}

fn add_row(
    s: &mut GuiSettings,
    backend: &Arc<dyn UpdatesBackend>,
    screen: &Loaded<Listing>,
    row: Row,
    description: &str,
) {
    let backend = backend.clone();
    let screen = screen.clone();
    let value = place_text(&row.place);
    let label = row.title.clone();
    system_screen::add_action(s, &label, description, value, move || {
        choose(&backend, &screen, &row);
    });
}

/// The list in use and the rows that change it.
fn add_list_rows(
    s: &mut GuiSettings,
    backend: &Arc<dyn UpdatesBackend>,
    in_use: &InUse,
    screen: &Loaded<Listing>,
) {
    let (value, description) = origin_text(&in_use.catalog.origin);
    system_screen::add_info(s, tr("LIST IN USE"), &description, &value);
    if let Some(w) = &in_use.warning {
        system_screen::add_info(
            s,
            tr("SAVED LIST"),
            &locale::fmt(
                tr("UNREADABLE, THE BUILT-IN LIST IS USED: {}"),
                &[&to_upper(w)],
            ),
            "",
        );
    }
    {
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::add_action(
            s,
            tr("UPDATE THE LIST"),
            tr("FROM UPDATE_ALL'S LATEST RELEASE, ON THE NETWORK"),
            "",
            move || update_list(&backend, &screen),
        );
    }
    {
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::add_action(
            s,
            tr("LOAD THE LIST FROM A FILE"),
            tr("AN UPDATE_ALL.PYZ ON THE SD CARD OR A USB DRIVE, WITHOUT THE NETWORK"),
            "",
            move || load_list(&backend, &screen),
        );
    }
    {
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::add_action(
            s,
            tr("ADD A DATABASE"),
            tr("YOUR OWN, BY ITS URL OR FROM A DATABASE FILE"),
            "",
            move || add_own(&backend, &screen),
        );
    }
    {
        let backend = backend.clone();
        s.add_with_description(
            tr("GAME ARTWORK DATABASES"),
            tr("BOXES, SCREENSHOTS AND TITLE SCREENS FOR THE MISTER ARTWORK SCRAPER"),
            Some(crate::core::components::menu_component::make_arrow()),
            Some(std::rc::Rc::new(move || {
                super::artwork_databases::open(backend.clone());
            })),
            false,
            false,
        );
    }
}

fn build(
    s: &mut GuiSettings,
    backend: &Arc<dyn UpdatesBackend>,
    listing: Listing,
    screen: &Loaded<Listing>,
) {
    let Listing { in_use, places, .. } = listing;
    let catalog = &in_use.catalog;
    add_list_rows(s, backend, &in_use, screen);
    let places = match places {
        Ok(p) if p.dbs.len() == catalog.dbs.len() && p.own.len() == OWN.len() => p,
        Ok(_) => return,
        Err(e) => {
            system_screen::add_info(s, tr("DOWNLOADER.INI"), &to_upper(&e), "");
            return;
        }
    };
    // Update_All's groups, in its order
    let mut groups: Vec<&str> = Vec::new();
    for d in &catalog.dbs {
        if !groups.contains(&d.group.as_ref()) {
            groups.push(&d.group);
        }
    }
    for group in groups {
        s.add_group(&to_upper(group));
        for (db, place) in catalog.dbs.iter().zip(&places.dbs) {
            if db.group == group {
                add_row(
                    s,
                    backend,
                    screen,
                    Row::of(db, place),
                    &to_upper(&db.description),
                );
            }
        }
    }
    s.add_group(&to_upper(OWN_GROUP));
    for (db, place) in OWN.iter().zip(&places.own) {
        add_row(
            s,
            backend,
            screen,
            Row::of(db, place),
            &to_upper(&db.description),
        );
    }
    add_others(s, backend, screen, catalog, places.others);
}

/// OTHER DATABASES: those of `downloader.ini` out of the list.
fn add_others(
    s: &mut GuiSettings,
    backend: &Arc<dyn UpdatesBackend>,
    screen: &Loaded<Listing>,
    catalog: &catalog::Catalog,
    others: Vec<Other>,
) {
    if others.is_empty() {
        return;
    }
    s.add_group(tr("OTHER DATABASES"));
    for Other { id, former } in others {
        let (title, description) = match &former {
            Some(f) => {
                let text = match &f.replaced_by {
                    Some(new) => {
                        let new = catalog
                            .entry(new)
                            .map_or(new.as_str(), |d| d.title.as_ref());
                        locale::fmt(
                            tr("NO LONGER IN UPDATE_ALL'S LIST: REPLACED BY {}"),
                            &[&to_upper(new)],
                        )
                    }
                    None => tr("NO LONGER IN UPDATE_ALL'S LIST").to_owned(),
                };
                (to_upper(&f.title), text)
            }
            None => (to_upper(&id), tr("ADDED BY YOU").to_owned()),
        };
        let row = Row {
            section: id,
            db_url: String::new(),
            title,
            requires: String::new(),
            place: Place::Main,
        };
        add_row(s, backend, screen, row, &description);
    }
}

/// Whether an update runs (then nothing changes), said if so.
pub(super) fn refused_while_running() -> bool {
    if updates::running().is_some() {
        system_screen::message(tr("AN UPDATE IS RUNNING: TRY AGAIN ONCE IT HAS ENDED."));
        return true;
    }
    false
}

/// A database was selected: add it, remove it, or say why not.
pub(super) fn choose(backend: &Arc<dyn UpdatesBackend>, screen: &Loaded<Listing>, row: &Row) {
    if refused_while_running() {
        return;
    }
    let title = row.title.clone();
    match &row.place {
        Place::Absent => confirm_add(
            backend,
            screen,
            &row.section,
            &row.db_url,
            &title,
            &row.requires,
        ),
        Place::Main | Place::UpdateAll(_) => {
            let backend = backend.clone();
            let screen = screen.clone();
            let section = row.section.clone();
            let text = match &row.place {
                Place::UpdateAll(file) => locale::fmt(
                    tr(
                        "REMOVE {} FROM {}, UPDATE_ALL'S LIST OF THESE DATABASES? ITS FILES STAY ON THE CARD, UPDATES NO LONGER CHANGE THEM.",
                    ),
                    &[&title, &file_name(file)],
                ),
                _ => locale::fmt(
                    tr(
                        "REMOVE {} FROM DOWNLOADER.INI? ITS FILES STAY ON THE CARD, UPDATES NO LONGER CHANGE THEM.",
                    ),
                    &[&title],
                ),
            };
            system_screen::confirm(&text, tr("REMOVE"), tr("NO"), move || {
                let backend = backend.clone();
                let title = title.clone();
                let section = section.clone();
                screen.act(
                    tr("SAVING..."),
                    move || backend.remove_database(&section),
                    move |r| removed(&title, r),
                );
            });
        }
        Place::DropIn(file) => {
            system_screen::message(&locale::fmt(
                tr("{} IS LISTED IN {}, NOT IN DOWNLOADER.INI: IT CANNOT BE REMOVED HERE."),
                &[&title, &file_name(file)],
            ));
        }
    }
}

/// A file's name, uppercased.
fn file_name(file: &std::path::Path) -> String {
    to_upper(
        &file
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default(),
    )
}

/// Asks to add `section` at `db_url` (`requires` first, when not empty),
/// then adds it.
pub(super) fn confirm_add(
    backend: &Arc<dyn UpdatesBackend>,
    screen: &Loaded<Listing>,
    section: &str,
    db_url: &str,
    title: &str,
    requires: &str,
) {
    let mut text = String::new();
    if !requires.is_empty() {
        text.push_str(requires);
        text.push('\n');
    }
    // Update_All's own file for it (the BIOS, the arcade ROMs, the packs)
    text.push_str(&match catalog::update_all_file(section) {
        Some(file) => locale::fmt(
            tr("ADD {} TO {}, UPDATE_ALL'S LIST OF THESE DATABASES? START UPDATE THEN INSTALLS ITS FILES."),
            &[&title, &to_upper(file)],
        ),
        None => locale::fmt(
            tr("ADD {} TO DOWNLOADER.INI? START UPDATE THEN INSTALLS ITS FILES."),
            &[&title],
        ),
    });
    // a reviewed database's MiSTer.ini lines (the RetroAchievements cores)
    let edits = catalog::ini_edits(section);
    if !edits.is_empty() {
        let lines = edits
            .iter()
            .map(|(s, k, v)| format!("[{s}] {k}={v}"))
            .collect::<Vec<_>>()
            .join(", ");
        text.push('\n');
        text.push_str(&locale::fmt(
            tr("MISTER.INI ALSO GETS {}."),
            &[&to_upper(&lines)],
        ));
    }
    let backend = backend.clone();
    let screen = screen.clone();
    let (section, db_url, title) = (section.to_owned(), db_url.to_owned(), title.to_owned());
    system_screen::confirm(&text, tr("YES"), tr("NO"), move || {
        let backend = backend.clone();
        let (section, db_url, title) = (section.clone(), db_url.clone(), title.clone());
        let ra = section.eq_ignore_ascii_case(catalog::RETROACHIEVEMENTS_DB_ID);
        screen.act(
            tr("SAVING..."),
            move || backend.add_database(&section, &db_url),
            move |r| {
                let ok = r.is_ok();
                added(&title, r);
                if ok && ra {
                    // Update_All's RetroAchievements setup message: the
                    // account goes into retroachievements.cfg
                    system_screen::message(tr(
                        "RETROACHIEVEMENTS: ENTER YOUR ACCOUNT IN RETROACHIEVEMENT SETTINGS ONCE THE UPDATE HAS INSTALLED THE CORES; IT IS WRITTEN TO /MEDIA/FAT/RETROACHIEVEMENTS.CFG.",
                    ));
                }
            },
        );
    });
}

/// UPDATE THE LIST: Update_All's latest release.
fn update_list(backend: &Arc<dyn UpdatesBackend>, screen: &Loaded<Listing>) {
    let backend = backend.clone();
    screen.act(
        tr("UPDATING THE LIST..."),
        move || backend.update_catalog(),
        list_updated,
    );
}

/// LOAD THE LIST FROM A FILE: the `update_all.pyz` files found now.
fn load_list(backend: &Arc<dyn UpdatesBackend>, screen: &Loaded<Listing>) {
    let find = backend.clone();
    let backend = backend.clone();
    let screen = screen.clone();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || find.catalog_files(),
        move |files| {
            if files.is_empty() {
                system_screen::message(tr(
                    "NO UPDATE_ALL.PYZ FOUND. COPY UPDATE_ALL.PYZ (AN ASSET OF UPDATE_ALL'S RELEASES) TO A MISTERSTATION-OFFLINE-UPDATE FOLDER ON THE SD CARD OR A USB DRIVE.",
                ));
                return;
            }
            let choices = files
                .iter()
                .map(|f| {
                    let label = locale::fmt(
                        tr("{} ON {}"),
                        &[
                            &to_upper(&f.path.to_string_lossy()),
                            &updates::drive_label(f.kind, &f.drive),
                        ],
                    );
                    (label, f.path.to_string_lossy().into_owned())
                })
                .collect();
            system_screen::pick(tr("LOAD THE LIST FROM A FILE"), choices, "", move |path| {
                let backend = backend.clone();
                screen.act(
                    tr("LOADING..."),
                    move || backend.load_catalog(&PathBuf::from(path)),
                    list_updated,
                );
            });
        },
    );
}

/// The end of UPDATE THE LIST or LOAD THE LIST FROM A FILE.
fn list_updated(result: Result<CatalogUpdated, CatalogError>) {
    match result {
        Ok(u) => {
            let mut text = locale::fmt(tr("THE LIST HAS {} DATABASES."), &[&u.count]);
            if !u.added.is_empty() {
                text.push('\n');
                text.push_str(&locale::fmt(
                    tr("NEW: {}"),
                    &[&to_upper(&u.added.join(", "))],
                ));
            }
            if !u.removed.is_empty() {
                text.push('\n');
                text.push_str(&locale::fmt(
                    tr("NO LONGER IN IT: {}"),
                    &[&to_upper(&u.removed.join(", "))],
                ));
            }
            system_screen::message(&text);
        }
        Err(CatalogError::NoNetwork) => system_screen::message(tr(
            "NO NETWORK: CONNECT MISTER TO A NETWORK, OR LOAD THE LIST FROM A FILE. THE LIST IN USE IS KEPT.",
        )),
        Err(CatalogError::Clock) => system_screen::message(tr(
            "MISTER'S CLOCK IS NOT SET YET (NO TIME SERVER REACHED): TRY AGAIN IN A MOMENT, OR LOAD THE LIST FROM A FILE. THE LIST IN USE IS KEPT.",
        )),
        Err(CatalogError::Format(e)) => system_screen::message_fmt(
            tr(
                "UPDATE_ALL'S LIST HAS CHANGED IN A WAY THIS MISTERSTATION CANNOT READ: THE LIST IN USE IS KEPT.\n{}",
            ),
            &to_upper(&e.to_string()),
        ),
        Err(e @ (CatalogError::Fetch(_) | CatalogError::Save(_))) => system_screen::message_fmt(
            tr("COULD NOT GET THE LIST: THE LIST IN USE IS KEPT.\n{}"),
            &to_upper(&e.to_string()),
        ),
    }
}

/// The picker value of ADD A DATABASE's URL entry.
const BY_URL: &str = "";

/// ADD A DATABASE: by its URL, or one of the database files found now.
fn add_own(backend: &Arc<dyn UpdatesBackend>, screen: &Loaded<Listing>) {
    if refused_while_running() {
        return;
    }
    let find = backend.clone();
    let backend = backend.clone();
    let screen = screen.clone();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || find.database_files(),
        move |files| {
            let mut choices = vec![(tr("ENTER ITS URL").to_owned(), BY_URL.to_owned())];
            choices.extend(files.iter().map(|f| {
                let name = f
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let label = locale::fmt(
                    tr("{} ON {}"),
                    &[&to_upper(&name), &updates::drive_label(f.kind, &f.drive)],
                );
                (label, f.path.to_string_lossy().into_owned())
            }));
            system_screen::pick(tr("ADD A DATABASE"), choices, "", move |value| {
                if value == BY_URL {
                    enter_url(&backend, &screen);
                } else {
                    add_from_file(&backend, &screen, value);
                }
            });
        },
    );
}

/// The URL entry: a local path or `file://` is read for its id, an
/// `http(s)` URL asks for the id.
fn enter_url(backend: &Arc<dyn UpdatesBackend>, screen: &Loaded<Listing>) {
    let backend = backend.clone();
    let screen = screen.clone();
    system_screen::edit_text(tr("DATABASE URL OR FILE"), "https://", move |url| {
        let url = url.trim().to_owned();
        if !url.to_ascii_lowercase().starts_with("http") {
            add_from_file(&backend, &screen, url);
            return;
        }
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::edit_text(tr("DATABASE ID"), "", move |id| {
            checked_add(&backend, &screen, id, &url);
        });
    });
}

/// A database file: its id read, then added at its path.
fn add_from_file(backend: &Arc<dyn UpdatesBackend>, screen: &Loaded<Listing>, path: String) {
    let read = backend.clone();
    let backend = backend.clone();
    let screen = screen.clone();
    let file = crate::app::mister::system::update::catalog_source::local_path(&path).to_owned();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || read.database_id(&PathBuf::from(file)),
        move |id| match id {
            Ok(id) => checked_add(&backend, &screen, &id, &path),
            Err(e) => cannot_add(&e),
        },
    );
}

fn cannot_add(e: &str) {
    system_screen::message_fmt(tr("THIS DATABASE CANNOT BE ADDED:\n{}"), &to_upper(e));
}

/// Checks `id` and `url` as Downloader would, then asks to add them.
fn checked_add(backend: &Arc<dyn UpdatesBackend>, screen: &Loaded<Listing>, id: &str, url: &str) {
    match ini_edit::custom_database(id, url) {
        Ok((section, db_url)) => {
            if refused_while_running() {
                return;
            }
            confirm_add(backend, screen, &section, &db_url, &to_upper(&section), "");
        }
        Err(e) => cannot_add(&e),
    }
}

/// A Sinden lightgun was seen for the first time and `dbs` (its camera
/// driver; the Sinden cores have their own offer, `sinden_cores`) are not
/// in `downloader.ini`: YES adds them
/// (on a worker thread, under the updater's run lock), each confirmed
/// like an addition from the list.
pub fn offer_for_sinden(dbs: &[&'static CatalogDb]) {
    let titles: Vec<String> = dbs.iter().map(|d| to_upper(&d.title)).collect();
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
                    .map(|d| {
                        (
                            to_upper(&d.title),
                            backend.add_database(&d.section, &d.db_url),
                        )
                    })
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

/// The screen's pure parts.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_in_use_is_named() {
        let (v, d) = origin_text(&Origin::BuiltIn {
            tag: "UpdateAll_2026-12-10_22.45.44".into(),
        });
        assert_eq!(v, "BUILT IN");
        assert_eq!(
            d,
            "UPDATE_ALL'S LIST OF 2026-12-10, BUILT INTO MISTERSTATION"
        );
        let (v, d) = origin_text(&Origin::Release {
            tag: "v2".into(),
            published: None,
            at: None,
        });
        assert_eq!(
            (v.as_str(), d.as_str()),
            ("UPDATE_ALL", "UPDATE_ALL'S LIST OF V2")
        );
        let (_, d) = origin_text(&Origin::File {
            name: "update_all.pyz".into(),
            commit: Some("ece63f8".into()),
            at: None,
        });
        assert_eq!(d, "LOADED FROM UPDATE_ALL.PYZ (ECE63F8)");
    }
}
