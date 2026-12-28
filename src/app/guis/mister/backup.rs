//! BACKUP USER DATA (SYSTEM SETTINGS > STORAGE): Batocera's screen on
//! MiSTer (TARGET DEVICE, START, BACK), on
//! [`backup`](crate::app::mister::system::backup).
//!
//! The settings and the gamelists waiting to be written are written first.
//! The copy runs on the background worker behind the busy animation, which
//! counts the files; B cancels it between two files.
//!
//! Cost: nothing until opened, then the drives' list, and the backup's own.

use std::cell::Cell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::storage::{drive_label, drive_text};
use super::system_screen;
use crate::app::gamelist;
use crate::app::guis::gui_loading::{GuiLoading, GuiLoadingHandler};
use crate::app::guis::gui_settings::{self, GuiSettings};
use crate::app::mister::system::Roots;
use crate::app::mister::system::backup::{self, BackupError, Outcome};
use crate::app::mister::system::info::available_space_text;
use crate::app::mister::system::storage::Drive;
use crate::app::system_data;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::gui_component::{self, GuiComponent};
use crate::core::locale::{self, tr};
use crate::core::utils::string_util::to_upper;
use crate::core::window;
use crate::core::{paths, settings};

/// What the screen needs from the system (a fake in tests).
pub trait BackupBackend: Send + Sync {
    fn targets(&self) -> Vec<Drive>;
    /// Copies the user's data and `gamelists` to the drive on
    /// `mount_point`.
    ///
    /// # Errors
    ///
    /// No backup was made.
    fn run(
        &self,
        mount_point: &str,
        gamelists: Vec<PathBuf>,
        cancel: &AtomicBool,
        progress: &dyn Fn(usize, usize),
    ) -> Result<Outcome, BackupError>;
}

/// The real system.
struct SystemBackup;

impl BackupBackend for SystemBackup {
    fn targets(&self) -> Vec<Drive> {
        backup::targets(&Roots::system())
    }

    fn run(
        &self,
        mount_point: &str,
        gamelists: Vec<PathBuf>,
        cancel: &AtomicBool,
        progress: &dyn Fn(usize, usize),
    ) -> Result<Outcome, BackupError> {
        let sources = backup::sources(&Roots::system(), Path::new(&paths::user_es()), gamelists);
        backup::run(sources, Path::new(mount_point), cancel, progress)
    }
}

/// Opens BACKUP USER DATA (the entry of STORAGE).
pub fn open() {
    open_with(Arc::new(SystemBackup));
}

/// Opens BACKUP USER DATA on `backend`.
pub fn open_with(backend: Arc<dyn BackupBackend>) {
    let load = backend.clone();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || load.targets(),
        move |targets| show(&backend, &targets),
    );
}

fn show(backend: &Arc<dyn BackupBackend>, targets: &[Drive]) {
    if targets.is_empty() {
        system_screen::message(tr(
            "NO DEVICE FOUND: CONNECT A USB DRIVE OR A NETWORK SHARE",
        ));
        return;
    }
    let list = OptionListComponent::<String>::new(tr("TARGET DEVICE"), false);
    {
        let mut l = list.borrow_mut();
        for d in targets {
            let name = format!("{} ({})", drive_label(d), drive_text(d));
            l.add(&name, d.mount_point.clone(), false);
        }
        l.select_first_item();
    }

    let id = Rc::new(Cell::new(None));
    let start = {
        let (backend, list, id) = (backend.clone(), list.clone(), id.clone());
        Rc::new(move || {
            let mount_point = list.borrow().get_selected();
            start_backup(&backend, mount_point);
            if let Some(id) = id.get() {
                gui_settings::delete_gui(id);
            }
        }) as Rc<dyn Fn()>
    };
    let mut s = GuiSettings::new_with_button(tr("BACKUP USER DATA"), tr("START"), Some(start));
    id.set(Some(s.id()));
    s.add_labelled(
        tr("TARGET DEVICE"),
        tr("SAVES, SAVE STATES, SETTINGS AND GAMELISTS, NOT THE GAMES"),
        list,
    );
    window::push_gui(gui_component::make(s));
}

fn start_backup(backend: &Arc<dyn BackupBackend>, mount_point: String) {
    settings::save_file();
    gamelist::wait_for_gamelist_writes();
    let gamelists = system_data::system_vector()
        .iter()
        .map(|s| PathBuf::from(s.get_gamelist_path(false)))
        .collect();
    let backend = backend.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let copying = tr("COPYING THE FILES: {} OF {}").to_owned();
    let loading = GuiLoading::new(
        tr("PLEASE WAIT"),
        move |handler: &dyn GuiLoadingHandler| {
            backend.run(&mount_point, gamelists, &flag, &|done, total| {
                handler.set_text(&locale::fmt(&copying, &[&(done + 1), &total]));
            })
        },
        Some(Box::new(|r| system_screen::message(&result_text(&r)))),
    );
    window::push_gui(gui_component::make(loading.with_cancel(cancel)));
}

/// What the message says of a backup.
fn result_text(result: &Result<Outcome, BackupError>) -> String {
    let outcome = match result {
        Ok(o) => o,
        Err(BackupError::NoSpace(needed, free)) => {
            return locale::fmt(
                tr("NOT ENOUGH ROOM ON THE DRIVE: {} NEEDED, {} FREE."),
                &[
                    &to_upper(&available_space_text(*needed)),
                    &to_upper(&available_space_text(*free)),
                ],
            );
        }
        Err(BackupError::Io(e)) => {
            log::error!("backup: {e}");
            return locale::fmt(tr("THE BACKUP FAILED:\n{}"), &[e]);
        }
    };
    let title = match (outcome.cancelled, outcome.failed.is_empty()) {
        (true, _) => tr("THE BACKUP WAS CANCELLED."),
        (false, true) => tr("THE BACKUP IS DONE."),
        (false, false) => tr("THE BACKUP IS NOT COMPLETE."),
    };
    let mut text = format!(
        "{title}\n{}",
        locale::fmt(
            tr("FILES COPIED: {}, UNCHANGED: {}"),
            &[&outcome.copied, &outcome.unchanged],
        )
    );
    if let Some((path, why)) = outcome.failed.first() {
        text.push('\n');
        text.push_str(&locale::fmt(
            tr("FILES NOT COPIED: {}. THE FIRST ONE:"),
            &[&outcome.failed.len()],
        ));
        let _ = write!(text, "\n{}: {why}", path.display());
    }
    text
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::system_screen::test_util::*;
    use crate::app::mister::system::info::StorageKind;
    use crate::core::components::menu_component::MenuComponent;

    struct Fake {
        targets: Vec<Drive>,
        runs: Mutex<Vec<String>>,
    }

    impl Fake {
        fn new(mounts: &[&str]) -> Arc<Self> {
            Arc::new(Self {
                targets: mounts
                    .iter()
                    .map(|m| Drive {
                        kind: StorageKind::Usb,
                        mount_point: (*m).to_owned(),
                        source: "/dev/x".into(),
                        fs_type: "exfat".into(),
                        space: Some((64 << 30, 20 << 30)),
                        main_root: false,
                    })
                    .collect(),
                runs: Mutex::new(Vec::new()),
            })
        }
    }

    impl BackupBackend for Fake {
        fn targets(&self) -> Vec<Drive> {
            self.targets.clone()
        }
        fn run(
            &self,
            mount_point: &str,
            _: Vec<PathBuf>,
            _: &AtomicBool,
            progress: &dyn Fn(usize, usize),
        ) -> Result<Outcome, BackupError> {
            progress(0, 3);
            self.runs.lock().unwrap().push(mount_point.to_owned());
            Ok(Outcome {
                copied: 3,
                unchanged: 4,
                ..Outcome::default()
            })
        }
    }

    fn press_start(menu: &Rc<std::cell::RefCell<MenuComponent>>) {
        let start = menu
            .borrow()
            .buttons()
            .iter()
            .find(|b| b.borrow().get_text() == "START")
            .and_then(|b| b.borrow().get_pressed_func())
            .expect("START");
        start();
        window::flush_deferred();
    }

    #[test]
    fn copies_to_the_chosen_drive() {
        let _env = Env::new();
        let f = Fake::new(&["/media/usb0", "/media/usb1"]);
        open_with(f.clone());
        let gui = wait_for_menu("BACKUP USER DATA");
        assert_eq!(
            value(&gui, "TARGET DEVICE"),
            "USB 0 (EXFAT, 20GB FREE OF 64GB)"
        );
        let menu = gui
            .borrow()
            .as_any()
            .downcast_ref::<GuiSettings>()
            .unwrap()
            .menu()
            .clone();
        press_start(&menu);
        pump_until(|| top_message().is_some());
        assert_eq!(
            top_message().unwrap(),
            "THE BACKUP IS DONE.\nFILES COPIED: 3, UNCHANGED: 4"
        );
        assert_eq!(*f.runs.lock().unwrap(), ["/media/usb0"]);
    }

    #[test]
    fn says_when_there_is_no_drive() {
        let _env = Env::new();
        open_with(Fake::new(&[]));
        pump_until(|| top_message().is_some());
        assert!(top_message().unwrap().starts_with("NO DEVICE FOUND"));
    }

    #[test]
    fn says_what_went_wrong() {
        let _env = Env::new();
        assert_eq!(
            result_text(&Err(BackupError::NoSpace(20 << 30, 5 << 20))),
            "NOT ENOUGH ROOM ON THE DRIVE: 20GB NEEDED, 5MB FREE."
        );
        let mut o = Outcome {
            failed: vec![("/media/fat/saves/a".into(), "bad".into())],
            ..Outcome::default()
        };
        assert_eq!(
            result_text(&Ok(o.clone())),
            "THE BACKUP IS NOT COMPLETE.\nFILES COPIED: 0, UNCHANGED: 0\n\
             FILES NOT COPIED: 1. THE FIRST ONE:\n/media/fat/saves/a: bad"
        );
        o.cancelled = true;
        assert!(result_text(&Ok(o)).starts_with("THE BACKUP WAS CANCELLED."));
    }
}
