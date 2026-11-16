//! The updater's top-level runs ([`run_check`], [`run_update`]) on a whole
//! fake system ([`Roots::under`]): the run lock and the other updaters,
//! the configuration read from the card, the restart flag, its markers and
//! advice, and the Linux release offer, with the fixture databases of
//! [`super::tests`] served by its in-process proxy.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::check::DbState;
use super::fetch::NetFetcher;
use super::importer::NoProgress;
use super::tests::{FixtureServer, STEPS};
use super::*;

/// A fake system under `base`: the card holds `downloader.ini` (`ini`),
/// `/proc` exists (no other process), the free space reservation is off as
/// in the other end-to-end tests.
fn system(base: &Path, ini: &str) -> Setup {
    let mut setup = Setup::for_roots(Roots::under(base));
    setup.skip_free_space_checks = true;
    std::fs::create_dir_all(&setup.roots.media_fat).unwrap();
    std::fs::create_dir_all(&setup.roots.proc_dir).unwrap();
    std::fs::write(&setup.ini, ini).unwrap();
    setup
}

/// `[MiSTer]` settings, then the first step's databases. The card's paths
/// are given as on the real system (`base_path`): `prepare` maps them into
/// the roots.
fn ini(mister: &str) -> String {
    format!(
        "[MiSTer]\nbase_path = /media/fat\nbase_system_path = /media/fat\nstorage_priority = off\n{mister}\n{}",
        STEPS[0]
    )
}

/// The run lock is free again: retried for a while, since a child process
/// forked by a parallel test shares the lock's descriptor until its `exec`
/// (`docs/development.md`, "Tests and global state").
fn wait_for_the_lock(setup: &Setup) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match acquire_lock(setup) {
            Ok(_) => return,
            Err(UpdateError::Busy(who)) if who == "Another update" => {
                assert!(Instant::now() < deadline, "the run lock was not released");
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) => panic!("{e}"),
        }
    }
}

/// Without `base_path` in the INI, the default (the card) is mapped into
/// the roots once, as a `base_path` setting is.
#[test]
fn the_default_base_path_is_the_card_of_the_roots() {
    let t = tempfile::tempdir().unwrap();
    let setup = system(t.path(), &format!("[MiSTer]\n{}", STEPS[0]));
    let (config, _, _) = prepare(&setup).unwrap();
    let card = setup.roots.media_fat.to_string_lossy().into_owned();
    assert_eq!(config.base_path, card);
    assert_eq!(config.base_system_path, card);
    let set = system(t.path(), &ini(""));
    let (config, _, _) = prepare(&set).unwrap();
    assert_eq!(config.base_path, card);
}

#[test]
fn an_update_installs_flags_the_restart_and_offers_linux() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let setup = system(t.path(), &ini("allow_reboot = 0"));
    std::fs::write(t.path().join("MiSTer.version"), "260912").unwrap();
    let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();

    let outcome = run_update(&setup, Some(&fetcher), &NoProgress, &AtomicBool::new(false)).unwrap();

    // the databases' files, under the card of the roots (base_path mapped)
    let fat = &setup.roots.media_fat;
    assert!(fat.join("MiSTer").is_file());
    assert!(fat.join("menu.rbf").is_file());
    assert!(outcome.report.store_saved);
    assert!(outcome.report.failed_dbs.is_empty(), "{:?}", outcome.report);
    // MiSTer and menu.rbf replaced: the restart is flagged for this process
    // and a later one, and advised as allow_reboot = 0 says (Downloader's
    // marker written)
    assert!(outcome.report.needs_reboot);
    assert!(reboot_marked(&setup.tmp));
    assert!(REBOOT_PENDING.load(Ordering::Relaxed));
    assert!(matches!(
        outcome.reboot,
        RebootAdvice::Recommended { linux: false }
    ));
    assert!(setup.tmp.join("MiSTer_downloader_needs_reboot").is_file());
    // Distribution's newer Linux release is offered, against /MiSTer.version
    assert_eq!(
        outcome.linux,
        Some(("260912".to_owned(), "261011".to_owned()))
    );
    // and the run lock is released
    wait_for_the_lock(&setup);
}

#[test]
fn an_update_follows_the_reboot_and_linux_settings() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let setup = system(t.path(), &ini("allow_reboot = 1\nupdate_linux = false"));
    let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();

    let outcome = run_update(&setup, Some(&fetcher), &NoProgress, &AtomicBool::new(false)).unwrap();

    assert!(outcome.report.needs_reboot);
    // allowed to restart: no "needs reboot" marker for the user
    assert!(matches!(
        outcome.reboot,
        RebootAdvice::Reboot { linux: false }
    ));
    assert!(!setup.tmp.join("MiSTer_downloader_needs_reboot").exists());
    // update_linux = false: no offer
    assert_eq!(outcome.linux, None);
}

#[test]
fn an_update_waits_for_no_other_updater() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let setup = system(t.path(), &ini(""));
    let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
    let cancel = AtomicBool::new(false);

    // another update of ours holds the lock: nothing is read or written
    let held = acquire_lock(&setup).unwrap();
    match run_update(&setup, Some(&fetcher), &NoProgress, &cancel) {
        Err(UpdateError::Busy(who)) => assert_eq!(who, "Another update"),
        r => panic!("{:?}", r.map(|o| o.report)),
    }
    drop(held);
    wait_for_the_lock(&setup);

    // Update_All runs
    let pid = setup.roots.proc_dir.join("4242");
    std::fs::create_dir_all(&pid).unwrap();
    std::fs::write(
        pid.join("cmdline"),
        b"python3\0/media/fat/Scripts/.config/update_all/update_all.pyz\0",
    )
    .unwrap();
    match run_update(&setup, Some(&fetcher), &NoProgress, &cancel) {
        Err(UpdateError::Busy(who)) => assert_eq!(who, "Update_All"),
        r => panic!("{:?}", r.map(|o| o.report)),
    }
    assert!(!setup.roots.media_fat.join("MiSTer").exists());
    // the refused run released its lock
    std::fs::remove_dir_all(&pid).unwrap();
    wait_for_the_lock(&setup);
}

#[test]
fn a_check_reports_without_writing_then_sees_the_update() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let setup = system(t.path(), &ini("allow_reboot = 0"));
    let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
    let cancel = AtomicBool::new(false);
    let card = |fat: &Path| {
        let mut names: Vec<_> = std::fs::read_dir(fat)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };

    let report = run_check(&setup, Some(&fetcher), &NoProgress, &cancel).unwrap();
    assert_eq!(report.status(), "UPDATE_AVAILABLE");
    assert_eq!(report.dbs[0].0, "distribution_mister");
    assert!(
        matches!(report.dbs[0].1, DbState::UpdateAvailable { changed_files } if changed_files > 0),
        "{report:?}"
    );
    // read-only: the card still holds only its INI, no restart is flagged
    assert_eq!(card(&setup.roots.media_fat), ["downloader.ini"]);
    assert!(!reboot_marked(&setup.tmp));

    run_update(&setup, Some(&fetcher), &NoProgress, &cancel).unwrap();
    let report = run_check(&setup, Some(&fetcher), &NoProgress, &cancel).unwrap();
    assert_eq!(report.status(), "UP_TO_DATE", "{report:?}");
}

#[test]
fn a_broken_configuration_stops_before_anything_runs() {
    let t = tempfile::tempdir().unwrap();
    let setup = system(
        t.path(),
        &format!(
            "[MiSTer]\nallow_reboot = 0\n[MiSTer]\nallow_reboot = 1\n{}",
            STEPS[0]
        ),
    );
    let cancel = AtomicBool::new(false);
    // no fetcher is given: a run that went on would try the network
    assert!(matches!(
        run_check(&setup, None, &NoProgress, &cancel),
        Err(UpdateError::Config(_))
    ));
    assert!(matches!(
        run_update(&setup, None, &NoProgress, &cancel),
        Err(UpdateError::Config(_))
    ));
    // the lock taken by the update is released with the error
    wait_for_the_lock(&setup);
}
