//! CORE UPDATES (UPDATES, and UPDATES & DOWNLOADS): what changed in the
//! cores, re-implemented from the behaviour of Degauss's Core Updates (its
//! README; its code is not used), over `system::update::core_news`.
//!
//! * REFRESH reads the databases of `downloader.ini`: the one thing here
//!   that uses the network, only when the user asks. It is one of the
//!   updater's jobs (its progress card, CANCEL, never two at once) and
//!   installs nothing. Without a network it says so at once; what is below
//!   stays.
//! * WHAT'S NEW: INSTALLED BY THE UPDATES (the cores START UPDATE put in
//!   place, with the build each replaced), and NEW OR CHANGED LISTINGS
//!   (against the last complete check seen; leaving the screen makes the
//!   one shown the next reference).
//! * CORES: UPDATES AVAILABLE (a newer build is listed than the one on the
//!   card) and ALL CORES, by folder, those no database lists included.
//! * Each list is sorted by build date, latest first, or by name, and can
//!   be limited to one database, while it is open.
//!
//! Cost: nothing until opened; then what `core_news::load` reads, on the
//! background worker. The rows are held while the screen is open.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use super::system_screen::{self, Loaded};
use super::updates::{self, UpdatesBackend};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::update::core_news::{
    self, Change, CoreList, CoreNews, CoreRow, History, InstalledCore, OnCard, Refreshed,
};
use crate::core::locale::{self, tr};
use crate::core::utils::string_util::to_upper;
use crate::core::utils::time_util;

/// The result of the last REFRESH of this visit.
type Fresh = Arc<Mutex<Option<Refreshed>>>;

thread_local! {
    /// The screen last opened, and its REFRESH's result.
    static SCREEN: RefCell<Option<(Loaded<CoreNews>, Fresh)>> = const { RefCell::new(None) };
}

/// The CORE UPDATES row of the update screens.
pub fn add_row(s: &mut GuiSettings, backend: &Arc<dyn UpdatesBackend>) {
    let backend = backend.clone();
    s.add_with_description(
        tr("CORE UPDATES"),
        tr("WHAT CHANGED IN THE CORES, AND THE NEWER BUILDS"),
        Some(crate::core::components::menu_component::make_arrow()),
        Some(Rc::new(move || open(backend.clone()))),
        false,
        false,
    );
}

/// Opens CORE UPDATES.
pub fn open(backend: Arc<dyn UpdatesBackend>) {
    let fresh = Fresh::default();
    let (load, slot) = (backend.clone(), fresh.clone());
    let screen = Loaded::open(
        tr("CORE UPDATES"),
        move || {
            let fresh = slot.lock().unwrap_or_else(PoisonError::into_inner).clone();
            load.core_news(fresh)
        },
        move |s, news, screen| build(s, &backend, news, screen),
    );
    SCREEN.with(|s| *s.borrow_mut() = Some((screen, fresh)));
}

/// REFRESH ended (GUI thread): the open screen shows its result.
pub(super) fn refreshed(result: Result<Refreshed, String>) {
    let Some((screen, fresh)) = SCREEN.with(|s| s.borrow().clone()) else {
        return;
    };
    if screen.gui().is_none() {
        // a complete list was saved: shown at the next opening
        return;
    }
    let failure = match result {
        Ok(r) => {
            *fresh.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
            None
        }
        Err(e) => Some(e),
    };
    // under the message
    screen.refresh();
    match failure {
        Some(e) if e.contains(core_news::NO_NETWORK) => system_screen::message(tr(
            "NO NETWORK: CONNECT MISTER TO A NETWORK TO READ THE DATABASES. \
             THE LAST LIST AND THE CORES THE UPDATES INSTALLED STAY AVAILABLE.",
        )),
        Some(e) if e.contains(core_news::CANCELLED) => {}
        Some(e) => {
            system_screen::message_fmt(tr("COULD NOT READ THE DATABASES:\n{}"), &to_upper(&e));
        }
        None => {}
    }
}

fn date(at: Option<i64>) -> Option<String> {
    at.map(|t| time_util::time_to_string(t, "%Y-%m-%d"))
}

fn build(
    s: &mut GuiSettings,
    backend: &Arc<dyn UpdatesBackend>,
    news: CoreNews,
    screen: &Loaded<CoreNews>,
) {
    add_refresh(s, backend, news.list.as_ref(), screen);
    for (id, why) in &news.skipped {
        let label = locale::fmt(tr("{} COULD NOT BE READ"), &[&to_upper(id)]);
        system_screen::add_info(s, &label, &to_upper(why), "");
    }

    s.add_group(tr("WHAT'S NEW"));
    let installed = Rc::new(news.installed);
    add_count(
        s,
        tr("INSTALLED BY THE UPDATES"),
        if installed.is_empty() {
            tr("THE CORES INSTALLED BY START UPDATE FROM NOW ON")
        } else {
            ""
        },
        installed.len(),
        move || open_installed(&installed),
    );
    let rows = Rc::new(news.rows);
    let only = |keep: &dyn Fn(&CoreRow) -> bool| -> Rc<Vec<CoreRow>> {
        Rc::new(rows.iter().filter(|r| keep(r)).cloned().collect())
    };
    let changed = only(&|r| r.change.is_some());
    let notes = match (&news.list, news.history) {
        (None, _) => tr("REFRESH READS THE CORES THE DATABASES LIST"),
        (_, History::None) => {
            tr("NO EARLIER CHECK TO COMPARE WITH: CHANGES SHOW FROM THE NEXT ONE")
        }
        (_, History::Damaged) => tr("THE EARLIER CHECK'S FILE IS DAMAGED: A NEW COMPARISON STARTS"),
        (_, History::Compared) => tr("SINCE THE LAST LIST YOU SAW"),
    };
    add_list(s, tr("NEW OR CHANGED LISTINGS"), notes, changed);

    s.add_group(tr("CORES"));
    let older = only(&|r| r.source.is_some() && matches!(r.on_card, OnCard::Older(_)));
    add_list(s, tr("UPDATES AVAILABLE"), "", older);
    let all = rows.clone();
    add_count(s, tr("ALL CORES"), "", all.len(), move || open_kinds(&all));

    // the next comparison starts from the list shown, once it was seen
    // whole
    if news.unseen
        && news.skipped.is_empty()
        && let Some(list) = news.list
    {
        let backend = backend.clone();
        let list = RefCell::new(Some(list));
        s.add_save_func(move || {
            if let Some(list) = list.borrow_mut().take() {
                backend.core_news_seen(list);
            }
        });
    }
}

/// REFRESH with the date of the last list, or the job that runs.
fn add_refresh(
    s: &mut GuiSettings,
    backend: &Arc<dyn UpdatesBackend>,
    list: Option<&CoreList>,
    screen: &Loaded<CoreNews>,
) {
    let backend = backend.clone();
    if let Some(running) = updates::running() {
        if running == updates::Running::CoreList {
            system_screen::add_info(s, tr("READING THE DATABASES..."), "", "");
            system_screen::add_action(s, tr("CANCEL"), "", "", move || backend.cancel());
        } else {
            let busy = tr("AN UPDATE IS RUNNING: TRY AGAIN ONCE IT HAS ENDED.");
            system_screen::add_info(s, busy, "", "");
        }
        return;
    }
    let refreshed_on = match list {
        None => tr("NEVER").to_owned(),
        Some(list) => date(list.checked).unwrap_or_else(|| tr("UNKNOWN DATE").to_owned()),
    };
    let screen = screen.clone();
    system_screen::add_action(
        s,
        tr("REFRESH"),
        tr("READS THE DATABASES OF DOWNLOADER.INI (NETWORK). NOTHING IS INSTALLED"),
        &refreshed_on,
        move || updates::start_core_list(&backend, || screen.refresh()),
    );
}

/// A row with a number, opening something when it is not 0.
fn add_count(
    s: &mut GuiSettings,
    label: &str,
    notes: &str,
    count: usize,
    func: impl Fn() + 'static,
) {
    if count == 0 {
        system_screen::add_info(s, label, notes, "0");
    } else {
        system_screen::add_action(s, label, notes, &count.to_string(), func);
    }
}

fn add_list(s: &mut GuiSettings, label: &'static str, notes: &str, rows: Rc<Vec<CoreRow>>) {
    add_count(s, label, notes, rows.len(), move || {
        open_list(label, rows.clone());
    });
}

/// ALL CORES: Main's folders first, a list of every core being too long.
fn open_kinds(rows: &Rc<Vec<CoreRow>>) {
    let mut kinds: Vec<&str> = rows.iter().map(|r| core_news::core_kind(&r.path)).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let mut s = GuiSettings::new(tr("ALL CORES"));
    for kind in kinds {
        let of_kind: Rc<Vec<CoreRow>> = Rc::new(
            rows.iter()
                .filter(|r| core_news::core_kind(&r.path) == kind)
                .cloned()
                .collect(),
        );
        let title = to_upper(kind);
        let label = title.clone();
        add_count(&mut s, &label, "", of_kind.len(), move || {
            open_list(&title, of_kind.clone());
        });
    }
    crate::core::window::push_gui(crate::core::gui_component::make(s));
}

/// How a list is shown, while it is open.
#[derive(Clone, Default)]
struct ListView {
    by_name: bool,
    source: Option<String>,
}

fn open_list(title: &str, rows: Rc<Vec<CoreRow>>) {
    Loaded::open_with(
        title,
        ListView::default(),
        ListView::default,
        move |s, view, screen| build_list(s, &rows, &view, screen),
    );
}

fn build_list(
    s: &mut GuiSettings,
    rows: &Rc<Vec<CoreRow>>,
    view: &ListView,
    screen: &Loaded<ListView>,
) {
    let sort = if view.by_name {
        tr("NAME")
    } else {
        tr("LATEST BUILD")
    };
    {
        let (view, screen) = (view.clone(), screen.clone());
        system_screen::add_action(s, tr("SORT BY"), "", sort, move || {
            screen.show(ListView {
                by_name: !view.by_name,
                ..view.clone()
            });
        });
    }
    let mut sources: Vec<&str> = rows.iter().filter_map(|r| r.source.as_deref()).collect();
    sources.sort_unstable();
    sources.dedup();
    if sources.len() > 1 {
        let all = tr("ALL").to_owned();
        let shown = view.source.as_deref().map_or_else(|| all.clone(), to_upper);
        let mut choices = vec![(all, String::new())];
        choices.extend(sources.iter().map(|s| (to_upper(s), (*s).to_owned())));
        let (view, screen) = (view.clone(), screen.clone());
        system_screen::add_action(s, tr("DATABASE"), "", &shown, move || {
            let (view, screen) = (view.clone(), screen.clone());
            let selected = view.source.clone().unwrap_or_default();
            system_screen::pick(tr("DATABASE"), choices.clone(), &selected, move |source| {
                screen.show(ListView {
                    source: (!source.is_empty()).then_some(source),
                    ..view
                });
            });
        });
    }
    let mut shown: Vec<(&CoreRow, Option<String>, String)> = rows
        .iter()
        .filter(|r| view.source.is_none() || r.source == view.source)
        .map(|r| {
            (
                r,
                core_news::build_date(&r.path),
                to_upper(core_news::core_name(&r.path)),
            )
        })
        .collect();
    shown.sort_by(|(_, da, na), (_, db, nb)| {
        let by_date = if view.by_name {
            std::cmp::Ordering::Equal
        } else {
            db.cmp(da)
        };
        by_date.then_with(|| na.cmp(nb))
    });
    s.add_group(tr("CORES"));
    for (row, date, name) in shown {
        let value = date.unwrap_or_default();
        system_screen::add_info(s, &name, &row_notes(row), &value);
    }
}

/// A listed core's state: `CONSOLE, DISTRIBUTION_MISTER, NOT INSTALLED`.
fn row_notes(row: &CoreRow) -> String {
    let mut notes = vec![to_upper(core_news::core_kind(&row.path))];
    notes.push(row.source.as_deref().map_or_else(
        || tr("IN NO DATABASE OF DOWNLOADER.INI").to_owned(),
        to_upper,
    ));
    match row.change {
        Some(Change::New) => notes.push(tr("NEW LISTING").to_owned()),
        Some(Change::Changed) => notes.push(tr("CHANGED LISTING").to_owned()),
        None => {}
    }
    notes.push(match &row.on_card {
        OnCard::No => tr("NOT INSTALLED").to_owned(),
        OnCard::Current(_) => tr("INSTALLED").to_owned(),
        OnCard::Older(file) => match core_news::build_date(file) {
            Some(date) => locale::fmt(tr("INSTALLED: BUILD OF {}"), &[&date]),
            None => tr("INSTALLED: ANOTHER BUILD").to_owned(),
        },
    });
    notes.join(", ")
}

/// INSTALLED BY THE UPDATES, newest first.
fn open_installed(cores: &[InstalledCore]) {
    let mut s = GuiSettings::new(tr("INSTALLED BY THE UPDATES"));
    for core in cores {
        let mut notes = vec![
            to_upper(core_news::core_kind(&core.path)),
            to_upper(&core.db),
        ];
        if let Some(at) = date(core.at) {
            notes.push(locale::fmt(tr("INSTALLED ON {}"), &[&at]));
        }
        notes.push(match &core.previous {
            None => tr("NEW ON THIS MISTER").to_owned(),
            Some(file) => match core_news::build_date(file) {
                Some(date) => locale::fmt(tr("REPLACES THE BUILD OF {}"), &[&date]),
                None => tr("REPLACES ANOTHER BUILD").to_owned(),
            },
        });
        let build = core_news::build_date(&core.path).unwrap_or_default();
        let name = to_upper(core_news::core_name(&core.path));
        system_screen::add_info(&mut s, &name, &notes.join(", "), &build);
    }
    crate::core::window::push_gui(crate::core::gui_component::make(s));
}

#[cfg(test)]
mod tests;
