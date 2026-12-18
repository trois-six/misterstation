use std::sync::Mutex;

use super::*;
use crate::app::guis::gui_settings::test_util::Env;
use crate::app::guis::mister::system_screen::test_util::*;
use crate::app::mister::system::info::StorageKind;

fn choice(source: Source, revision: Option<u32>, path: &str) -> Choice {
    Choice {
        path: path.into(),
        source,
        revision,
        refused: None,
    }
}

fn header(revision: u32) -> Header {
    Header {
        format: 1,
        revision,
        min_version: "0.1.0".into(),
    }
}

/// The catalogue files on a fake card: `installed`, `previous` (their
/// revisions), the built-in revision 1; the systems loaded with the
/// built-in one.
#[derive(Default)]
struct Files {
    installed: Option<u32>,
    previous: Option<u32>,
}

#[derive(Default)]
struct Fake {
    files: Mutex<Files>,
    calls: Mutex<Vec<String>>,
    /// What CHECK FOR A NEWER CATALOGUE gives.
    check: Mutex<Option<Result<Checked, CatalogueError>>>,
    /// What INSTALL FROM A FILE finds.
    found: Mutex<Vec<CatalogueFile>>,
}

impl Fake {
    fn call(&self, c: &str) {
        self.calls.lock().unwrap().push(c.to_owned());
    }
}

fn candidate(revision: u32) -> Candidate {
    Candidate {
        data: b"x".to_vec(),
        header: header(revision),
        systems: 196,
        added: vec!["pocket".into(), "gnw".into()],
        removed: vec!["gameandwatch".into()],
    }
}

impl CatalogueBackend for Fake {
    fn state(&self) -> State {
        let f = self.files.lock().unwrap();
        let in_use = match f.installed {
            Some(r) if r > 1 => choice(Source::Installed, Some(r), "/i"),
            _ => choice(Source::BuiltIn, Some(1), "/es"),
        };
        State {
            in_use,
            loaded: Some(choice(Source::BuiltIn, None, "/es")),
            builtin: Some(1),
            installed: f.installed.map(|r| Ok(header(r))),
            previous: f.previous.map(|r| Ok(header(r))),
        }
    }
    fn check(&self) -> Result<Checked, CatalogueError> {
        self.call("check");
        self.check.lock().unwrap().take().unwrap()
    }
    fn files(&self) -> Vec<CatalogueFile> {
        self.call("files");
        self.found.lock().unwrap().clone()
    }
    fn read_file(&self, path: &Path) -> Result<Candidate, CatalogueError> {
        self.call(&format!("read {}", path.display()));
        if path.ends_with("mister-catalogue-1.cfg") {
            return Err(CatalogueError::NotNewer {
                revision: 1,
                in_use: 1,
            });
        }
        Ok(candidate(4))
    }
    fn install(&self, c: &Candidate) -> Result<(), CatalogueError> {
        self.call(&format!("install {}", c.header.revision));
        let mut f = self.files.lock().unwrap();
        f.previous = f.installed;
        f.installed = Some(c.header.revision);
        Ok(())
    }
    fn restore_previous(&self) -> Result<Header, CatalogueError> {
        self.call("restore");
        let mut f = self.files.lock().unwrap();
        let p = f.previous.ok_or(CatalogueError::Save("none".into()))?;
        f.previous = f.installed;
        f.installed = Some(p);
        Ok(header(p))
    }
    fn use_builtin(&self) -> Result<(), CatalogueError> {
        self.call("builtin");
        let mut f = self.files.lock().unwrap();
        f.previous = f.installed.take();
        Ok(())
    }
    fn reload(&self) {
        self.call("reload");
    }
}

fn open_fake(f: &Arc<Fake>) -> crate::core::gui_component::ComponentRef {
    open(f.clone());
    wait_for_menu("SYSTEMS CATALOGUE")
}

#[test]
fn the_catalogue_in_use_is_named() {
    let c = |source, revision| choice_text(&choice(source, revision, ""));
    assert_eq!(c(Source::Installed, Some(3)), "REVISION 3 (INSTALLED)");
    assert_eq!(c(Source::BuiltIn, Some(1)), "REVISION 1 (BUILT IN)");
    assert_eq!(c(Source::BuiltIn, None), "YOUR ES_SYSTEMS.CFG");
    assert_eq!(c(Source::Custom, None), "ES_SYSTEMS_CUSTOM.CFG");
}

#[test]
fn a_newer_catalogue_is_checked_for_then_installed_and_reloaded() {
    let env = Env::new();
    let f = Arc::new(Fake::default());
    let gui = open_fake(&f);
    assert_eq!(
        labels(&gui),
        [
            "IN USE",
            "BUILT-IN CATALOGUE",
            "CHECK FOR A NEWER CATALOGUE",
            "INSTALL FROM A FILE"
        ]
    );
    assert_eq!(value(&gui, "IN USE"), "REVISION 1 (BUILT IN)");
    // nothing asked before the user does
    assert!(f.calls.lock().unwrap().is_empty());

    // offline: fails at once, the catalogue kept
    *f.check.lock().unwrap() = Some(Err(CatalogueError::NoNetwork));
    select(&env, &gui, "CHECK FOR A NEWER CATALOGUE");
    pump_until(|| top_message().is_some());
    assert!(top_message().unwrap().starts_with(
        "COULD NOT CHECK FOR A NEWER CATALOGUE: THE CATALOGUE IN USE IS KEPT.\nNO NETWORK"
    ));
    press_button("OK");

    *f.check.lock().unwrap() = Some(Ok(Checked::Available(Box::new(candidate(2)))));
    select(&env, &gui, "CHECK FOR A NEWER CATALOGUE");
    pump_until(|| top_message().is_some());
    assert_eq!(
        top_message().unwrap(),
        "SYSTEMS CATALOGUE REVISION 2 (196 SYSTEMS) IS READY.\nNEW: POCKET, GNW\nNO LONGER LISTED: GAMEANDWATCH\nINSTALL IT?"
    );
    press_button("INSTALL");
    pump_until(|| top_message().is_some_and(|m| m.contains("RELOAD")));
    assert_eq!(
        top_message().unwrap(),
        "IN USE: REVISION 2 (INSTALLED).\nRELOAD THE SYSTEMS NOW? OTHERWISE AT THE NEXT START."
    );
    press_button("RELOAD");
    assert_eq!(
        *f.calls.lock().unwrap(),
        ["check", "check", "install 2", "reload"]
    );
    // the rows of the new state: the rollbacks
    pump_until(|| labels(&gui).contains(&"USE THE BUILT-IN CATALOGUE".to_owned()));
    assert_eq!(value(&gui, "IN USE"), "REVISION 2 (INSTALLED)");
}

#[test]
fn an_up_to_date_catalogue_installs_nothing() {
    let env = Env::new();
    let f = Arc::new(Fake::default());
    let gui = open_fake(&f);
    *f.check.lock().unwrap() = Some(Ok(Checked::UpToDate(1)));
    let _ = crate::app::guis::mister::live::take_test_toasts();
    select(&env, &gui, "CHECK FOR A NEWER CATALOGUE");
    pump_until(|| !crate::app::guis::mister::live::test_toasts().is_empty());
    assert_eq!(
        crate::app::guis::mister::live::take_test_toasts(),
        ["THE SYSTEMS CATALOGUE IS UP TO DATE"]
    );
    assert_eq!(top_message(), None);
    assert_eq!(*f.calls.lock().unwrap(), ["check"]);
}

#[test]
fn a_catalogue_is_installed_from_a_file_found() {
    let env = Env::new();
    let f = Arc::new(Fake::default());
    let gui = open_fake(&f);
    select(&env, &gui, "INSTALL FROM A FILE");
    pump_until(|| top_message().is_some());
    assert!(
        top_message()
            .unwrap()
            .starts_with("NO SYSTEMS CATALOGUE FOUND.")
    );
    press_button("OK");
    let file = |drive: &str, kind, revision| CatalogueFile {
        path: format!("{drive}/misterstation-offline-update/mister-catalogue-{revision}.cfg")
            .into(),
        revision,
        drive: drive.into(),
        kind,
    };
    *f.found.lock().unwrap() = vec![
        file("/media/fat", StorageKind::Sd, 1),
        file("/media/usb0", StorageKind::Usb, 4),
    ];
    select(&env, &gui, "INSTALL FROM A FILE");
    let picker = wait_for_menu("INSTALL FROM A FILE");
    assert_eq!(
        labels(&picker),
        ["REVISION 1 ON SD CARD", "REVISION 4 ON USB DRIVE USB0"]
    );
    // an older file: refused, nothing written
    select(&env, &picker, "REVISION 1 ON SD CARD");
    pump_until(|| top_message().is_some());
    assert_eq!(
        top_message().unwrap(),
        "THIS CATALOGUE CANNOT BE INSTALLED: THE CATALOGUE IN USE IS KEPT.\nREVISION 1 IS NOT NEWER THAN THE CATALOGUE IN USE (REVISION 1)."
    );
    press_button("OK");
    // a single file is read at once
    *f.found.lock().unwrap() = vec![file("/media/usb0", StorageKind::Usb, 4)];
    select(&env, &gui, "INSTALL FROM A FILE");
    pump_until(|| top_message().is_some_and(|m| m.ends_with("INSTALL IT?")));
    press_button("NO");
    assert_eq!(
        *f.calls.lock().unwrap(),
        [
            "files",
            "files",
            "read /media/fat/misterstation-offline-update/mister-catalogue-1.cfg",
            "files",
            "read /media/usb0/misterstation-offline-update/mister-catalogue-4.cfg"
        ]
    );
}

#[test]
fn the_previous_and_built_in_catalogues_are_restored() {
    let env = Env::new();
    let f = Arc::new(Fake::default());
    *f.files.lock().unwrap() = Files {
        installed: Some(3),
        previous: Some(2),
    };
    let gui = open_fake(&f);
    assert_eq!(value(&gui, "RESTORE THE PREVIOUS CATALOGUE"), "REVISION 2");
    select(&env, &gui, "RESTORE THE PREVIOUS CATALOGUE");
    pump_until(|| top_message().is_some());
    press_button("RESTORE");
    pump_until(|| top_message().is_some_and(|m| m.contains("RELOAD")));
    assert!(
        top_message()
            .unwrap()
            .starts_with("IN USE: REVISION 2 (INSTALLED).")
    );
    press_button("LATER");
    pump_until(|| value(&gui, "RESTORE THE PREVIOUS CATALOGUE") == "REVISION 3");
    select(&env, &gui, "USE THE BUILT-IN CATALOGUE");
    pump_until(|| top_message().is_some());
    press_button("YES");
    // the systems were loaded from the built-in one: nothing to reload
    pump_until(|| top_message().is_some_and(|m| m.starts_with("IN USE:")));
    assert_eq!(top_message().unwrap(), "IN USE: REVISION 1 (BUILT IN).");
    press_button("OK");
    pump_until(|| !labels(&gui).contains(&"USE THE BUILT-IN CATALOGUE".to_owned()));
    assert_eq!(*f.calls.lock().unwrap(), ["restore", "builtin"]);
}

#[test]
fn errors_say_what_to_do() {
    assert!(error_text(&CatalogueError::Clock).contains("INSTALL THE CATALOGUE FROM A FILE"));
    assert_eq!(
        error_text(&CatalogueError::Unusable(Unusable::Version("0.3.0".into()))),
        "THIS CATALOGUE NEEDS MISTERSTATION 0.3.0 OR LATER: UPDATE MISTERSTATION FIRST."
    );
    assert_eq!(
        error_text(&CatalogueError::NotInRelease("v0.2.0".into())),
        "MISTERSTATION V0.2.0 HAS NO SYSTEMS CATALOGUE."
    );
    assert_eq!(
        error_text(&CatalogueError::Checksum("the file is corrupt".into())),
        "THE FILE IS CORRUPT"
    );
}
