//! The updater's top-level runs ([`run_check`], [`run_update`]) on a whole
//! fake system ([`Roots::under`]): the run lock and the other updaters,
//! the configuration read from the card, the restart flag, its markers and
//! advice, and the Linux release offer, with the fixture databases of
//! [`super::tests`] served by its in-process proxy.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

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

/// The run lock is free again, at once: a child process forked by a
/// parallel test may share the lock's open file until its `exec`, but the
/// release unlocks it before the close.
fn assert_the_lock_is_free(setup: &Setup) {
    if let Err(e) = acquire_lock(setup) {
        panic!("the run lock was not released: {e}");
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
    assert_the_lock_is_free(&setup);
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

/// The Sinden driver's step: after the databases, when the setup asks for
/// it (a Sinden was plugged), from a local copy of sinden-ui;
/// left out otherwise.
#[test]
fn an_update_installs_the_sinden_driver_when_asked() {
    let server = FixtureServer::start();
    let t = tempfile::tempdir().unwrap();
    let mut setup = system(t.path(), &ini(""));
    let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
    let outcome = run_update(&setup, Some(&fetcher), &NoProgress, &AtomicBool::new(false)).unwrap();
    assert_eq!(outcome.sinden_driver, None);

    let ui = t.path().join("sinden-ui");
    let file = format!("sinden-driver-1.0.0-{}", sinden_driver::TARGET);
    std::fs::create_dir_all(ui.join("driver-v1.0.0")).unwrap();
    let program = b"#!/bin/sh\necho sinden-driver 1.0.0\n";
    std::fs::write(ui.join("driver-v1.0.0").join(&file), program).unwrap();
    let sha = sinden_driver::sha256_hex(program);
    std::fs::write(
        ui.join("driver.lock"),
        format!(
            r#"{{"version":"1.0.0","tag":"driver-v1.0.0","assets":{{"{}":{{"file":"{file}","sha256":"{sha}"}}}}}}"#,
            sinden_driver::TARGET
        ),
    )
    .unwrap();
    let installed = setup.roots.media_fat.join("misterstation/sinden-driver");
    setup.sinden_driver = Some(sinden_driver::DriverSetup {
        program: installed.clone(),
        lock_url: format!("file://{}", ui.join("driver.lock").display()),
        releases_url: ui.display().to_string(),
    });
    let outcome = run_update(&setup, Some(&fetcher), &NoProgress, &AtomicBool::new(false)).unwrap();
    assert_eq!(
        outcome.sinden_driver,
        Some(Ok(sinden_driver::DriverUpdate::Installed {
            version: "1.0.0".into(),
            previous: None
        }))
    );
    assert_eq!(
        sinden_driver::run_version(&installed).as_deref(),
        Some("1.0.0")
    );
    assert_the_lock_is_free(&setup);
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
    assert_the_lock_is_free(&setup);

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
    assert_the_lock_is_free(&setup);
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
    assert_the_lock_is_free(&setup);
}

// ---------------------------------------------------------------------
// START LOCAL MEDIA UPDATE
// ---------------------------------------------------------------------

/// Copies the folder `from` to `to`.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

/// An offline update folder on a USB drive of `base`, its mirror holding
/// what the fixture server serves; the drive mounted in `/proc/self/mounts`.
fn offline_folder(base: &Path) -> PathBuf {
    let folder = base.join("media/usb0").join(local::FOLDER);
    copy_tree(
        &super::tests::fixture_dir().join("server"),
        &folder.join(local::MIRROR).join("fixture.mister.test"),
    );
    std::fs::create_dir_all(base.join("proc/self")).unwrap();
    std::fs::write(
        base.join("proc/self/mounts"),
        "/dev/mmcblk0p1 /media/fat exfat rw 0 0\n/dev/sda1 /media/usb0 vfat rw 0 0\n",
    )
    .unwrap();
    folder
}

/// The card's files (relative path and content), the updater's own store
/// files left out, and the times of the installed cores' list: two updates
/// compared may run in different seconds.
fn card_files(fat: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                if !rel.starts_with("Scripts/.config/downloader") {
                    let mut content = std::fs::read(&p).unwrap();
                    if rel == super::core_news::INSTALLED_FILE {
                        content = String::from_utf8(content)
                            .unwrap()
                            .lines()
                            .map(|l| {
                                let (time, core) = l.split_once('\t').unwrap();
                                assert!(time.parse::<u64>().is_ok(), "{l}");
                                format!("{core}\n")
                            })
                            .collect::<String>()
                            .into_bytes();
                    }
                    out.push((rel, content));
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(fat, fat, &mut out);
    out.sort();
    out
}

/// The same files as START UPDATE installs, read from the folder, with no
/// network at all (no fetcher given, no proxy: a run that opened a socket
/// would fail on `fixture.mister.test`) and the clock not consulted (the
/// fake system has no clock: an online update would wait for it).
#[test]
fn a_local_update_installs_what_the_network_would() {
    let server = FixtureServer::start();
    let online = tempfile::tempdir().unwrap();
    let setup = system(online.path(), &ini("allow_reboot = 0"));
    std::fs::write(online.path().join("MiSTer.version"), "260912").unwrap();
    let fetcher = NetFetcher::new(180, &server.proxy()).unwrap();
    let net = run_update(&setup, Some(&fetcher), &NoProgress, &AtomicBool::new(false)).unwrap();

    let t = tempfile::tempdir().unwrap();
    let folder = offline_folder(t.path());
    let setup = system(t.path(), &ini("allow_reboot = 0")).with_local(folder.clone());
    std::fs::write(t.path().join("MiSTer.version"), "260912").unwrap();
    let outcome = run_update(&setup, None, &NoProgress, &AtomicBool::new(false)).unwrap();

    assert!(outcome.report.failed_dbs.is_empty(), "{:?}", outcome.report);
    assert!(
        outcome.report.failed_files.is_empty(),
        "{:?}",
        outcome.report
    );
    assert!(outcome.report.store_saved);
    assert_eq!(outcome.local.as_deref(), Some(folder.as_path()));
    assert_eq!(outcome.not_in_folder, Vec::<String>::new());
    assert_eq!(outcome.misterstation, None);
    assert_eq!(
        card_files(&setup.roots.media_fat),
        card_files(&online.path().join("media/fat"))
    );
    assert_eq!(
        outcome.report.installed_files.len(),
        net.report.installed_files.len()
    );
    // Downloader's store, as the online update wrote it
    let store = |base: &Path| {
        std::fs::read_to_string(base.join("media/fat/Scripts/.config/downloader/downloader.json"))
            .unwrap()
            .replace(base.to_string_lossy().as_ref(), "<BASE>")
    };
    assert_eq!(store(t.path()), store(online.path()));
    // the restart and the Linux release, as online
    assert!(outcome.report.needs_reboot);
    assert_eq!(outcome.linux, net.linux);
    assert_the_lock_is_free(&setup);
}

#[test]
fn a_local_update_fails_fast_or_names_what_is_missing() {
    let t = tempfile::tempdir().unwrap();
    let folder = offline_folder(t.path());
    let cancel = AtomicBool::new(false);

    // the folder is gone (the drive removed): nothing written
    let gone = t.path().join("media/usb1").join(local::FOLDER);
    let setup = system(t.path(), &ini("")).with_local(gone.clone());
    match run_update(&setup, None, &NoProgress, &cancel) {
        Err(UpdateError::Local(local::LocalError::NoFolder(p))) => assert_eq!(p, gone),
        r => panic!("{:?}", r.map(|o| o.report)),
    }
    // a folder with nothing for this MiSTer
    std::fs::create_dir_all(&gone).unwrap();
    assert!(matches!(
        run_update(&setup, None, &NoProgress, &cancel),
        Err(UpdateError::Local(local::LocalError::Nothing(_)))
    ));
    // only downloader.ini on the card
    assert_eq!(card_files(&setup.roots.media_fat).len(), 1);
    assert_the_lock_is_free(&setup);

    // a database not in the folder is left alone and named; a missing file
    // and a corrupt one fail as failed downloads do, the others install
    let mirror = folder.join(local::MIRROR).join("fixture.mister.test");
    std::fs::remove_file(mirror.join("other/db.json")).unwrap();
    std::fs::remove_file(mirror.join("files/v1/_Arcade/Galaga.mra")).unwrap();
    std::fs::write(
        mirror.join("files/v1/_Console/NES_20250101.rbf"),
        b"corrupt",
    )
    .unwrap();
    let setup = system(t.path(), &ini("")).with_local(folder);
    let outcome = run_update(&setup, None, &NoProgress, &cancel).unwrap();
    assert_eq!(outcome.not_in_folder, ["other_db"]);
    let failed = &outcome.report.failed_files;
    assert!(
        failed.iter().any(|f| f.contains("Galaga.mra")),
        "{failed:?}"
    );
    assert!(
        failed.iter().any(|f| f.contains("NES_20250101.rbf")),
        "{failed:?}"
    );
    let fat = &setup.roots.media_fat;
    assert!(fat.join("MiSTer").is_file());
    assert!(!fat.join("_Arcade/Galaga.mra").exists());
    assert!(!fat.join("_Console/NES_20250101.rbf").exists());
}

#[test]
fn a_cancelled_local_update_installs_nothing() {
    let t = tempfile::tempdir().unwrap();
    let folder = offline_folder(t.path());
    let setup = system(t.path(), &ini("")).with_local(folder);
    let outcome = run_update(&setup, None, &NoProgress, &AtomicBool::new(true));
    if let Ok(o) = &outcome {
        assert!(o.report.cancelled, "{:?}", o.report);
    }
    assert!(!setup.roots.media_fat.join("MiSTer").exists());
    assert_the_lock_is_free(&setup);
}

/// A folder with a MiSTerStation release only: the release is installed,
/// the databases and their store are not touched.
#[test]
fn a_local_update_installs_a_misterstation_release() {
    let t = tempfile::tempdir().unwrap();
    let folder = t.path().join("media/fat").join(local::FOLDER);
    std::fs::create_dir_all(&folder).unwrap();
    release::tests::write_release(
        &folder,
        "misterstation-v9-mister",
        &release::tests::release_files(),
    );
    let setup = system(t.path(), &ini("")).with_local(folder);
    let outcome = run_update(&setup, None, &NoProgress, &AtomicBool::new(false)).unwrap();
    let installed = outcome.misterstation.unwrap().unwrap();
    assert_eq!(installed.name, "misterstation-v9-mister");
    let fat = &setup.roots.media_fat;
    assert_eq!(
        std::fs::read(fat.join("misterstation/misterstation")).unwrap(),
        release::tests::ARM_PROGRAM
    );
    assert!(fat.join("Scripts/misterstation.sh").is_file());
    assert!(!fat.join("Scripts/.config/downloader").exists());
    assert_eq!(outcome.not_in_folder, ["distribution_mister", "other_db"]);
    assert!(!outcome.report.needs_reboot);
}

/// The menu's scan: the SD card's and the mounted drives' folders, with
/// the databases of `downloader.ini` each holds and its release.
#[test]
fn the_folders_are_found_on_the_card_and_the_drives() {
    let t = tempfile::tempdir().unwrap();
    let roots = Roots::under(t.path());
    assert_eq!(local::find_sources(&roots, None), []);
    offline_folder(t.path());
    let setup = system(t.path(), &ini(""));
    let sd = setup.roots.media_fat.join(local::FOLDER);
    std::fs::create_dir_all(&sd).unwrap();
    std::fs::write(sd.join("misterstation-v1.tar.gz"), b"").unwrap();
    // a drive not mounted is not looked at
    std::fs::create_dir_all(t.path().join("media/usb3").join(local::FOLDER)).unwrap();
    let base = setup.roots.media_fat.to_string_lossy().into_owned();
    let config = config::read(&setup.ini, &base).unwrap();

    let found = local::find_sources(&setup.roots, Some(&config));
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].drive, "/media/fat");
    assert_eq!(found[0].databases, Vec::<String>::new());
    assert_eq!(found[0].release.as_deref(), Some("misterstation-v1.tar.gz"));
    assert_eq!(found[1].drive, "/media/usb0");
    assert_eq!(
        found[1].kind,
        crate::app::mister::system::info::StorageKind::Usb
    );
    assert_eq!(found[1].databases, ["distribution_mister", "other_db"]);
    assert_eq!(found[1].release, None);
}
