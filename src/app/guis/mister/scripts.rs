//! SYSTEM SETTINGS > SCRIPTS: MiSTer's scripts (`Scripts/*.sh` on Main's
//! storage) listed and run as from Main_MiSTer's System menu > Scripts,
//! without leaving MiSTerStation (the owner's decisions of 2026-12-14: an
//! entry of the MiSTer menus only, Degauss's feature with our rules). The
//! backend is `app::mister::system::scripts`.
//!
//! * Main's one-time warning first, unless "YES, AND DON'T ASK AGAIN" was
//!   chosen on this SD card, here or in Main's menu (Main's
//!   `config/script_confirm`).
//! * The folders first, then the scripts, in Main's order; a folder opens
//!   its own list (B goes back to its parent).
//! * A script asks first (Degauss does; Main runs it at once), then runs on
//!   tty2 with the UI released as for a game; the menus stay as they were,
//!   so the user is back on the same row.
//! * A script does not start while an update of ours runs, nor while a
//!   script left running by an earlier session does (they share the
//!   updater's run lock and tty2).
//!
//! Cost: nothing until opened; each list is one `readdir` on the
//! background worker; the warning reads two small files once per opening.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use super::system_screen;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::Roots;
use crate::app::mister::system::scripts::{self, CID_LEN, End, Entry, Warning};
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::{self, tr};
use crate::core::window;

/// Why a script did not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// An update of ours holds the run lock.
    UpdateRunning,
    /// A script of an earlier session still runs (its label).
    ScriptRunning(String),
}

/// What the screen needs from the system (a fake in tests).
pub trait ScriptsBackend: Send + Sync {
    /// Whether Main's warning is due.
    fn warning(&self) -> Warning;
    /// "Don't ask again" for this SD card.
    ///
    /// # Errors
    ///
    /// The file could not be written (the error's text).
    fn remember(&self, cid: &[u8; CID_LEN]) -> Result<(), String>;
    /// The Scripts folder.
    fn top(&self) -> PathBuf;
    /// A folder's rows (`top`: the Scripts folder itself).
    ///
    /// # Errors
    ///
    /// The folder could not be read (the error's text).
    fn list(&self, dir: &Path, top: bool) -> Result<Vec<Entry>, String>;
    /// Runs a script (GUI thread, blocking: the UI is released meanwhile).
    ///
    /// # Errors
    ///
    /// Why the script did not start.
    fn run(&self, script: &Path, label: &str) -> Result<End, Refused>;
}

/// The real system.
pub struct SystemScripts;

impl ScriptsBackend for SystemScripts {
    fn warning(&self) -> Warning {
        scripts::warning(&Roots::system())
    }

    fn remember(&self, cid: &[u8; CID_LEN]) -> Result<(), String> {
        scripts::remember(&Roots::system(), cid).map_err(|e| e.to_string())
    }

    fn top(&self) -> PathBuf {
        scripts::scripts_dir(&Roots::system())
    }

    fn list(&self, dir: &Path, top: bool) -> Result<Vec<Entry>, String> {
        scripts::list(dir, top).map_err(|e| e.to_string())
    }

    fn run(&self, script: &Path, label: &str) -> Result<End, Refused> {
        if let Some(running) = scripts::still_running() {
            return Err(Refused::ScriptRunning(running));
        }
        // the updater's run lock, for the whole session
        let Ok(_lock) = crate::app::mister::system::update::lock_file(
            &crate::app::mister::system::update::Setup::system(),
        ) else {
            return Err(Refused::UpdateRunning);
        };
        Ok(crate::app::file_data::run_console_session(|| {
            scripts::run(script, label, &crate::app::es_main::term_requested)
        }))
    }
}

/// Opens SCRIPTS (the menu entry).
pub fn open() {
    open_with(Arc::new(SystemScripts));
}

/// What opening needs: the warning's state and the top folder's rows.
struct Opening {
    warning: Warning,
    top: PathBuf,
    rows: Result<Vec<Entry>, String>,
}

/// Opens SCRIPTS on `backend`.
pub fn open_with(backend: Arc<dyn ScriptsBackend>) {
    let load = backend.clone();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || {
            let top = load.top();
            Opening {
                warning: load.warning(),
                rows: load.list(&top, true),
                top,
            }
        },
        move |opening| match opening.warning {
            Warning::Confirmed => show_folder(&backend, &opening.top, tr("SCRIPTS"), opening.rows),
            Warning::Ask { cid } => ask(backend, opening, cid),
        },
    );
}

/// Main's warning (`MENU_SCRIPTS_PRE`), its buttons in Main's order, NO
/// first (and on B).
fn ask(backend: Arc<dyn ScriptsBackend>, opening: Opening, cid: Option<[u8; CID_LEN]>) {
    let opening = Rc::new(std::cell::RefCell::new(Some(opening)));
    let show = {
        let backend = backend.clone();
        let opening = opening.clone();
        move || {
            if let Some(o) = opening.borrow_mut().take() {
                show_folder(&backend, &o.top, tr("SCRIPTS"), o.rows);
            }
        }
    };
    let remember = cid.map(|cid| {
        let show = show.clone();
        move || {
            let backend = backend.clone();
            let show = show.clone();
            system_screen::busy(
                tr(system_screen::LOADING),
                move || backend.remember(&cid),
                move |result| {
                    if let Err(e) = result {
                        log::warn!("MiSTer scripts: cannot remember the warning: {e}");
                    }
                    show();
                },
            );
        }
    });
    let text = tr(
        "ATTENTION: THIS IS A DANGEROUS OPERATION! A SCRIPT HAS CONTROL OVER THE \
         WHOLE SYSTEM AND MAY DAMAGE FILES OR SETTINGS SO THAT MISTER NO LONGER \
         STARTS: THE SD CARD WOULD THEN HAVE TO BE FORMATTED AND FILLED AGAIN.\n\
         DO YOU WANT TO CONTINUE?",
    );
    let (name3, func3): (&str, Option<Rc<dyn Fn()>>) = match remember {
        Some(f) => (tr("YES, AND DON'T ASK AGAIN"), Some(Rc::new(f))),
        None => ("", None),
    };
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        text,
        tr("NO"),
        None,
        tr("YES"),
        Some(Rc::new(show)),
        name3,
        func3,
    )));
}

/// Pushes a folder's list, or says why there is none.
fn show_folder(
    backend: &Arc<dyn ScriptsBackend>,
    dir: &Path,
    title: &str,
    rows: Result<Vec<Entry>, String>,
) {
    let rows = match rows {
        Ok(rows) if rows.is_empty() => {
            system_screen::message_fmt(tr("NO SCRIPTS FOUND IN {}"), &dir.display());
            return;
        }
        Ok(rows) => rows,
        Err(e) => {
            system_screen::message(&locale::fmt(
                tr("COULD NOT READ {}:\n{}"),
                &[&dir.display(), &e],
            ));
            return;
        }
    };
    let mut s = GuiSettings::new(title);
    for entry in rows {
        let backend = backend.clone();
        let label = entry.label.clone();
        if entry.folder {
            s.add_entry(
                &label,
                true,
                Some(Rc::new(move || open_folder(&backend, &entry))),
                false,
                false,
            );
        } else {
            s.add_entry(
                &label,
                false,
                Some(Rc::new(move || confirm_run(&backend, &entry))),
                false,
                false,
            );
        }
    }
    window::push_gui(gui_component::make(s));
}

/// A subfolder's list, read in the background.
fn open_folder(backend: &Arc<dyn ScriptsBackend>, entry: &Entry) {
    let load = backend.clone();
    let backend = backend.clone();
    let dir = entry.path.clone();
    let title = entry.label.clone();
    system_screen::busy(
        tr(system_screen::LOADING),
        {
            let dir = dir.clone();
            move || load.list(&dir, false)
        },
        move |rows| show_folder(&backend, &dir, &title, rows),
    );
}

/// "RUN THIS SCRIPT?", then the run once the box is gone.
fn confirm_run(backend: &Arc<dyn ScriptsBackend>, entry: &Entry) {
    let backend = backend.clone();
    let path = entry.path.clone();
    let label = entry.label.clone();
    system_screen::confirm(
        &locale::fmt(tr("RUN THIS SCRIPT?\n{}"), &[&entry.label]),
        tr("YES"),
        tr("NO"),
        move || {
            let backend = backend.clone();
            let path = path.clone();
            let label = label.clone();
            // the box is borrowed while its button runs, and releasing the
            // UI closes the window: after this event
            window::defer(move || run(&backend, &path, &label));
        },
    );
}

/// Runs a script, then says what went wrong, if anything.
fn run(backend: &Arc<dyn ScriptsBackend>, path: &Path, label: &str) {
    match backend.run(path, label) {
        Ok(End::Ended | End::Quit) => {}
        Ok(End::Abandoned) => {
            system_screen::message(tr("THE SCRIPT IS STILL RUNNING IN THE BACKGROUND."));
        }
        Ok(End::NotShown) => {
            system_screen::message(tr("THE SCRIPT'S TERMINAL COULD NOT BE SHOWN."));
        }
        Ok(End::Failed(e)) => system_screen::message_fmt(tr("THE SCRIPT COULD NOT RUN:\n{}"), &e),
        Err(Refused::UpdateRunning) => {
            system_screen::message(tr("AN UPDATE IS RUNNING. TRY AGAIN ONCE IT IS DONE."));
        }
        Err(Refused::ScriptRunning(other)) => {
            system_screen::message_fmt(tr("A SCRIPT IS STILL RUNNING: {}"), &other);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::system_screen::test_util::*;

    struct FakeScripts {
        warning: Mutex<Warning>,
        remembered: Mutex<Vec<[u8; CID_LEN]>>,
        runs: Mutex<Vec<(PathBuf, String)>>,
        result: Mutex<Result<End, Refused>>,
    }

    const CARD: [u8; CID_LEN] = *b"0123456789abcdef0123456789abcdef";

    impl FakeScripts {
        fn new(warning: Warning) -> Arc<Self> {
            Arc::new(Self {
                warning: Mutex::new(warning),
                remembered: Mutex::new(Vec::new()),
                runs: Mutex::new(Vec::new()),
                result: Mutex::new(Ok(End::Ended)),
            })
        }
    }

    fn entry(path: &str, folder: bool) -> Entry {
        Entry {
            path: PathBuf::from(path),
            label: Path::new(path)
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            folder,
        }
    }

    impl ScriptsBackend for FakeScripts {
        fn warning(&self) -> Warning {
            self.warning.lock().unwrap().clone()
        }

        fn remember(&self, cid: &[u8; CID_LEN]) -> Result<(), String> {
            self.remembered.lock().unwrap().push(*cid);
            *self.warning.lock().unwrap() = Warning::Confirmed;
            Ok(())
        }

        fn top(&self) -> PathBuf {
            PathBuf::from("/media/fat/Scripts")
        }

        fn list(&self, dir: &Path, top: bool) -> Result<Vec<Entry>, String> {
            match dir.to_str().unwrap() {
                "/media/fat/Scripts" if top => Ok(vec![
                    entry("/media/fat/Scripts/mrext", true),
                    entry("/media/fat/Scripts/update_all.sh", false),
                    entry("/media/fat/Scripts/wifi.sh", false),
                ]),
                "/media/fat/Scripts/mrext" if !top => {
                    Ok(vec![entry("/media/fat/Scripts/mrext/lastplayed.sh", false)])
                }
                "/media/fat/Scripts/empty" => Ok(Vec::new()),
                other => Err(format!("no {other}")),
            }
        }

        fn run(&self, script: &Path, label: &str) -> Result<End, Refused> {
            self.runs
                .lock()
                .unwrap()
                .push((script.to_path_buf(), label.to_owned()));
            self.result.lock().unwrap().clone()
        }
    }

    /// The buttons of the top message box.
    fn button_labels() -> Vec<String> {
        let top = window::peek_gui().unwrap();
        let b = top.borrow();
        let m = b.as_any().downcast_ref::<GuiMsgBox>().unwrap();
        m.buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect()
    }

    #[test]
    fn main_s_warning_comes_first_and_no_leaves() {
        let _env = Env::new();
        let fake = FakeScripts::new(Warning::Ask { cid: Some(CARD) });
        open_with(fake.clone());
        pump_until(|| top_message().is_some());
        assert!(top_message().unwrap().contains("DO YOU WANT TO CONTINUE?"));
        assert_eq!(button_labels(), ["NO", "YES", "YES, AND DON'T ASK AGAIN"]);
        press_button("NO");
        assert!(top_message().is_none());
        assert_eq!(top_menu_title(), None);
        assert!(fake.remembered.lock().unwrap().is_empty());
    }

    #[test]
    fn yes_lists_the_scripts_and_a_folder_opens_its_own() {
        let env = Env::new();
        let fake = FakeScripts::new(Warning::Ask { cid: None });
        open_with(fake.clone());
        pump_until(|| top_message().is_some());
        // no CID: "don't ask again" could not be kept
        assert_eq!(button_labels(), ["NO", "YES"]);
        press_button("YES");
        let gui = wait_for_menu("SCRIPTS");
        assert_eq!(labels(&gui), ["mrext", "update_all", "wifi"]);
        select(&env, &gui, "mrext");
        let sub = wait_for_menu("MREXT");
        assert_eq!(labels(&sub), ["lastplayed"]);
        back(&env);
        assert_eq!(top_menu_title().as_deref(), Some("SCRIPTS"));
        assert!(fake.remembered.lock().unwrap().is_empty());
    }

    #[test]
    fn dont_ask_again_is_remembered_and_then_skips_the_warning() {
        let env = Env::new();
        let fake = FakeScripts::new(Warning::Ask { cid: Some(CARD) });
        open_with(fake.clone());
        pump_until(|| top_message().is_some());
        press_button("YES, AND DON'T ASK AGAIN");
        let gui = wait_for_menu("SCRIPTS");
        assert_eq!(*fake.remembered.lock().unwrap(), [CARD]);
        back(&env);
        // the next opening goes straight to the list
        open_with(fake.clone());
        wait_for_menu("SCRIPTS");
        drop(gui);
    }

    #[test]
    fn a_script_asks_then_runs_and_the_list_stays() {
        let env = Env::new();
        let fake = FakeScripts::new(Warning::Confirmed);
        open_with(fake.clone());
        let gui = wait_for_menu("SCRIPTS");

        // NO: nothing runs
        select(&env, &gui, "wifi");
        assert_eq!(top_message().unwrap(), "RUN THIS SCRIPT?\nwifi");
        press_button("NO");
        assert!(fake.runs.lock().unwrap().is_empty());

        // YES: run after the box closed; back on the same row
        select(&env, &gui, "wifi");
        press_button("YES");
        window::flush_deferred();
        assert_eq!(
            *fake.runs.lock().unwrap(),
            [(
                PathBuf::from("/media/fat/Scripts/wifi.sh"),
                "wifi".to_owned()
            )]
        );
        assert_eq!(top_menu_title().as_deref(), Some("SCRIPTS"));
        let list = {
            let b = gui.borrow();
            let s = b.as_any().downcast_ref::<GuiSettings>().unwrap();
            s.menu().borrow().get_cursor_index()
        };
        assert_eq!(list, 2);
    }

    #[test]
    fn what_kept_a_script_from_running_is_said() {
        let env = Env::new();
        let fake = FakeScripts::new(Warning::Confirmed);
        open_with(fake.clone());
        let gui = wait_for_menu("SCRIPTS");
        for (result, text) in [
            (
                Err(Refused::UpdateRunning),
                "AN UPDATE IS RUNNING. TRY AGAIN ONCE IT IS DONE.",
            ),
            (
                Err(Refused::ScriptRunning("update_all".into())),
                "A SCRIPT IS STILL RUNNING: update_all",
            ),
            (
                Ok(End::Failed("No such file or directory".into())),
                "THE SCRIPT COULD NOT RUN:\nNo such file or directory",
            ),
            (
                Ok(End::NotShown),
                "THE SCRIPT'S TERMINAL COULD NOT BE SHOWN.",
            ),
            (
                Ok(End::Abandoned),
                "THE SCRIPT IS STILL RUNNING IN THE BACKGROUND.",
            ),
        ] {
            *fake.result.lock().unwrap() = result;
            select(&env, &gui, "update_all");
            press_button("YES");
            window::flush_deferred();
            assert_eq!(top_message().as_deref(), Some(text));
            press_button("OK");
        }
    }

    #[test]
    fn an_empty_or_unreadable_folder_is_said() {
        let _env = Env::new();
        let backend: Arc<dyn ScriptsBackend> = FakeScripts::new(Warning::Confirmed);
        let empty = Path::new("/media/fat/Scripts/empty");
        show_folder(&backend, empty, "EMPTY", backend.list(empty, false));
        assert_eq!(
            top_message().as_deref(),
            Some("NO SCRIPTS FOUND IN /media/fat/Scripts/empty")
        );
        press_button("OK");
        let gone = Path::new("/media/fat/Scripts/gone");
        show_folder(&backend, gone, "GONE", backend.list(gone, false));
        assert_eq!(
            top_message().as_deref(),
            Some("COULD NOT READ /media/fat/Scripts/gone:\nno /media/fat/Scripts/gone")
        );
        press_button("OK");
    }
}
