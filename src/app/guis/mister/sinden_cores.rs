//! The offer of MiSTerStation's Sinden cores database (not in Batocera):
//! the first time a Sinden light gun is plugged in (MiSTer mode), a
//! message box offers once to add the database
//! (`update::catalog::SINDEN_CORES`, the official cores rebuilt with the
//! white border the gun needs) to `downloader.ini`, as OPTIONAL DATABASES
//! adds any optional database. Nothing is downloaded here: the cores
//! arrive with the user's next update (START UPDATE, Downloader,
//! Update_All), and are updated with the other cores from then on. A gun
//! being plugged in never downloads the cores or updates anything; the one
//! exception is the Sinden driver's program (a missing one is downloaded
//! once per plug, the owner's decision of 2026-11-27: `update::sinden_driver`,
//! `core::sinden`). The offer is made whether or not the driver runs.
//!
//! The offer is made once, whatever the answer: `SindenCoresOffered` in
//! `es_settings.cfg` remembers it, also when the database is listed
//! already (nothing is asked then). Declined, the database stays in
//! OPTIONAL DATABASES.
//!
//! Cost: the gun manager calls [`on_sinden_added`] when a scan finds a new
//! Sinden (no scan of its own); once the offer has been made it is one
//! settings lookup. Before that, `downloader.ini` is read once on the
//! shared background worker to know whether the database is listed.

use std::cell::Cell;
use std::sync::Arc;

use super::optional_databases;
use super::system_screen;
use super::updates::{self, SystemUpdates, UpdatesBackend};
use crate::app::guis::gui_loading::run_in_background;
use crate::app::mister::system::update::catalog::SINDEN_CORES;
use crate::app::mister::system::update::ini_edit::Place;
use crate::core::locale::{self, tr};
use crate::core::settings;
use crate::core::utils::string_util::to_upper;
use crate::core::window;

/// The setting remembering that the offer was made.
pub const OFFERED: &str = "SindenCoresOffered";

thread_local! {
    /// A check of `downloader.ini` is on its way (a second Sinden plugged
    /// meanwhile asks nothing more).
    static PENDING: Cell<bool> = const { Cell::new(false) };
}

/// The gun manager's hook (`gun_manager::set_on_sinden_added`), set in
/// MiSTer mode: offers the database unless it was offered before.
pub fn on_sinden_added() {
    on_sinden_added_with(Arc::new(SystemUpdates::default()));
}

/// [`on_sinden_added`] on `backend`.
pub fn on_sinden_added_with(backend: Arc<dyn UpdatesBackend>) {
    if settings::get_bool(OFFERED) || PENDING.with(|p| p.replace(true)) {
        return;
    }
    let ui = window::ui_thread();
    run_in_background(move || {
        let place = backend.optional_databases().place_of(&SINDEN_CORES.section);
        ui.post(move || offer(&backend, place));
    });
}

/// Asks, on the GUI thread, once `downloader.ini` was read.
fn offer(backend: &Arc<dyn UpdatesBackend>, place: Result<Place, String>) {
    PENDING.with(|p| p.set(false));
    if settings::get_bool(OFFERED) {
        return;
    }
    let place = match place {
        Ok(place) => place,
        Err(e) => {
            // asked again at the next Sinden
            log::warn!("Sinden cores: cannot read downloader.ini: {e}");
            return;
        }
    };
    settings::set_bool(OFFERED, true);
    settings::save_file();
    if place != Place::Absent {
        return;
    }
    let title = to_upper(&SINDEN_CORES.title);
    let text = locale::fmt(
        tr(
            "A SINDEN LIGHT GUN IS CONNECTED. ADD {} TO DOWNLOADER.INI? THE NEXT UPDATE INSTALLS THE OFFICIAL CORES REBUILT WITH THE SINDEN BORDER, WHICH LIGHT GUN GAMES THEN USE WHILE THE GUN IS PLUGGED IN.",
        ),
        &[&title],
    );
    let backend = backend.clone();
    system_screen::confirm(&text, tr("YES"), tr("NO"), move || {
        if updates::running().is_some() {
            system_screen::message(tr(
                "AN UPDATE IS RUNNING: ADD THE DATABASE IN OPTIONAL DATABASES ONCE IT HAS ENDED.",
            ));
            return;
        }
        let backend = backend.clone();
        let title = title.clone();
        system_screen::busy(
            tr("SAVING..."),
            move || backend.add_database(&SINDEN_CORES.section, &SINDEN_CORES.db_url),
            move |r| optional_databases::added(&title, r),
        );
    });
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::optional_databases::Listing;
    use crate::app::guis::mister::system_screen::test_util::*;
    use crate::app::guis::mister::updates::{JobDone, LinuxChecks, LinuxDone, Overview};
    use crate::app::mister::system::update::Job;
    use crate::app::mister::system::update::catalog::{Catalog, InUse, OWN, Places};
    use crate::app::mister::system::update::catalog_source::{
        CatalogError, CatalogUpdated, FoundFile,
    };
    use crate::app::mister::system::update::ini_edit::Removed;
    use crate::app::mister::system::update::linux::Release;
    use crate::app::mister::system::update::ua_store::ArtworkStyles;

    /// `downloader.ini`: where the Sinden database is, the edits made.
    struct FakeIni {
        place: Mutex<Result<Place, String>>,
        calls: Mutex<Vec<String>>,
    }

    impl FakeIni {
        fn new(place: Result<Place, String>) -> Arc<Self> {
            Arc::new(Self {
                place: Mutex::new(place),
                calls: Mutex::new(Vec::new()),
            })
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl UpdatesBackend for FakeIni {
        fn core_news(
            &self,
            _: Option<crate::app::mister::system::update::core_news::Refreshed>,
        ) -> crate::app::mister::system::update::core_news::CoreNews {
            unreachable!("not asked")
        }
        fn core_news_seen(&self, _: crate::app::mister::system::update::core_news::CoreList) {}
        fn overview(&self) -> Overview {
            unreachable!()
        }
        fn start(&self, _: Job, _: JobDone) -> Result<(), String> {
            unreachable!()
        }
        fn cancel(&self) {}
        fn restart(&self) -> Result<(), String> {
            unreachable!()
        }
        fn optional_databases(&self) -> Listing {
            self.calls.lock().unwrap().push("read".into());
            let in_use = InUse {
                catalog: Catalog::builtin(),
                warning: None,
            };
            let places = self.place.lock().unwrap().clone().map(|place| Places {
                dbs: vec![Place::Absent; in_use.catalog.dbs.len()],
                own: OWN
                    .iter()
                    .map(|d| {
                        if *d == SINDEN_CORES {
                            place.clone()
                        } else {
                            Place::Absent
                        }
                    })
                    .collect(),
                others: Vec::new(),
                packs: Vec::new(),
            });
            Listing {
                in_use,
                places,
                box_styles: ArtworkStyles::default(),
            }
        }
        fn box_styles(&self) -> ArtworkStyles {
            unreachable!()
        }
        fn add_database(&self, section: &str, db_url: &str) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("add {section} {db_url}"));
            *self.place.lock().unwrap() = Ok(Place::Main);
            Ok(())
        }
        fn remove_database(&self, _: &str) -> Result<Removed, String> {
            unreachable!()
        }
        fn update_catalog(&self) -> Result<CatalogUpdated, CatalogError> {
            unreachable!()
        }
        fn load_catalog(&self, _: &std::path::Path) -> Result<CatalogUpdated, CatalogError> {
            unreachable!()
        }
        fn catalog_files(&self) -> Vec<FoundFile> {
            unreachable!()
        }
        fn database_files(&self) -> Vec<FoundFile> {
            unreachable!()
        }
        fn database_id(&self, _: &std::path::Path) -> Result<String, String> {
            unreachable!()
        }
        fn linux_checks(&self, _: &Release) -> LinuxChecks {
            unreachable!()
        }
        fn linux_start(
            &self,
            _: Release,
            _: Option<std::path::PathBuf>,
            _: LinuxDone,
        ) -> Result<(), String> {
            unreachable!()
        }
        fn local_sources(&self) -> Vec<crate::app::mister::system::update::local::LocalSource> {
            unreachable!()
        }
        fn start_local(&self, _: std::path::PathBuf, _: JobDone) -> Result<(), String> {
            unreachable!()
        }
    }

    fn offered() -> bool {
        settings::get_bool(OFFERED)
    }

    #[test]
    fn the_first_sinden_offers_the_database_once() {
        let _env = Env::new();
        assert!(!offered());
        let ini = FakeIni::new(Ok(Place::Absent));
        on_sinden_added_with(ini.clone());
        pump_until(|| top_message().is_some());
        let text = top_message().unwrap();
        assert!(
            text.starts_with(
                "A SINDEN LIGHT GUN IS CONNECTED. ADD MISTERSTATION SINDEN CORES TO DOWNLOADER.INI?"
            ),
            "{text}"
        );
        // remembered as soon as asked
        assert!(offered());
        press_button("YES");
        pump_until(|| ini.calls().len() == 2);
        assert_eq!(
            ini.calls(),
            [
                "read",
                "add misterstation_sinden_cores https://raw.githubusercontent.com/trois-six/misterstation-sinden-cores/db/db.json.zip"
            ]
        );

        // plugged again, or another Sinden: nothing more
        on_sinden_added_with(ini.clone());
        window::flush_deferred();
        assert_eq!(ini.calls().len(), 2);
    }

    #[test]
    fn declined_it_is_not_asked_again() {
        let _env = Env::new();
        let ini = FakeIni::new(Ok(Place::Absent));
        on_sinden_added_with(ini.clone());
        pump_until(|| top_message().is_some());
        press_button("NO");
        assert_eq!(ini.calls(), ["read"]);
        assert!(offered());
        on_sinden_added_with(ini.clone());
        assert_eq!(ini.calls(), ["read"]);
    }

    #[test]
    fn a_listed_database_is_not_offered() {
        let _env = Env::new();
        let ini = FakeIni::new(Ok(Place::DropIn("/media/fat/downloader_sinden.ini".into())));
        on_sinden_added_with(ini.clone());
        pump_until(offered);
        assert!(top_message().is_none());
        assert_eq!(ini.calls(), ["read"]);
    }

    #[test]
    fn an_unreadable_ini_asks_at_the_next_sinden() {
        let _env = Env::new();
        let ini = FakeIni::new(Err("bad line 3".into()));
        on_sinden_added_with(ini.clone());
        pump_until(|| !PENDING.with(Cell::get));
        assert!(!offered() && top_message().is_none());
        *ini.place.lock().unwrap() = Ok(Place::Absent);
        on_sinden_added_with(ini.clone());
        pump_until(|| top_message().is_some());
        assert!(offered());
    }

    #[test]
    fn nothing_is_added_while_an_update_runs() {
        let _env = Env::new();
        let ini = FakeIni::new(Ok(Place::Absent));
        on_sinden_added_with(ini.clone());
        pump_until(|| top_message().is_some());
        updates::set_running_for_tests(Some(updates::Running::Update));
        press_button("YES");
        assert!(top_message().unwrap().contains("AN UPDATE IS RUNNING"));
        press_button("OK");
        updates::set_running_for_tests(None);
        assert_eq!(ini.calls(), ["read"]);
    }
}
