//! The driver, then the camera's modules: downloaded from local copies of
//! sinden-ui (`file://`) and of the modules database (the updater's
//! fixture server), checked, loaded in a fake kernel.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::kernel_modules::{RunningKernel, kernel_id};
use super::update::tests::FixtureServer;
use super::*;

const RELEASE: &str = "6.18.38-MiSTer";
const VERSION: &str = "Linux version 6.18.38-MiSTer (test) #1 SMP Sat Sep 12 20:19:51 CST 2026";
const VERMAGIC: &str = "6.18.38-MiSTer SMP mod_unload ARMv7 p2v8 ";
const DB_PATH: &str = "http://fixture.mister.test/mods/db.json";

/// The kernel under test and its modules; loads are recorded.
#[derive(Default)]
struct FakeSystem {
    uvc: bool,
    loaded: Mutex<Vec<u8>>,
}

impl System for FakeSystem {
    fn running_kernel(&self) -> io::Result<RunningKernel> {
        Ok(RunningKernel {
            release: RELEASE.to_owned(),
            proc_version: VERSION.to_owned(),
        })
    }

    fn has_uvc(&self) -> bool {
        self.uvc
    }

    fn load(&self, image: &[u8]) -> io::Result<()> {
        self.loaded.lock().unwrap().push(image[0]);
        Ok(())
    }

    fn unload(&self, _: &str) -> io::Result<()> {
        Ok(())
    }
}

fn image(byte: u8) -> Vec<u8> {
    let mut v = vec![byte; 100 + usize::from(byte)];
    v.extend_from_slice(b"\0license=GPL\0vermagic=");
    v.extend_from_slice(VERMAGIC.as_bytes());
    v.extend_from_slice(b"\0name=x\0");
    v
}

fn sha_hex(bytes: &[u8]) -> String {
    sinden_driver::sha256_hex(bytes)
}

/// The modules' files of the running kernel: the manifest and each `.ko`.
fn kernel_files() -> Vec<(String, Vec<u8>)> {
    let modules: Vec<(&str, Vec<u8>)> = ["mc.ko", "videodev.ko", "uvcvideo.ko"]
        .into_iter()
        .zip(1u8..)
        .map(|(f, i)| (f, image(i)))
        .collect();
    let list: Vec<String> = modules
        .iter()
        .map(|(f, b)| {
            format!(
                "{{\"file\":\"{f}\",\"size\":{},\"sha256\":\"{}\"}}",
                b.len(),
                sha_hex(b)
            )
        })
        .collect();
    let manifest = format!(
        "{{\"format\":1,\"id\":\"{}\",\"kernel_release\":\"{RELEASE}\",\"proc_version\":\"{VERSION}\",\"vermagic\":\"{VERMAGIC}\",\"modules\":[{}]}}",
        kernel_id(VERSION),
        list.join(",")
    );
    let mut files = vec![("manifest.json".to_owned(), manifest.into_bytes())];
    files.extend(modules.into_iter().map(|(f, b)| (f.to_owned(), b)));
    files
}

/// A copy of the modules database for the running kernel under
/// `<root>/mods` (`db.json` and `files/`); `bad_hash` corrupts one file's
/// MD5 in the database.
fn modules_database(root: &Path, bad_hash: bool) {
    let rel = format!("linux_modules/{RELEASE}/{}", kernel_id(VERSION));
    let mut entries = Vec::new();
    for (i, (name, bytes)) in kernel_files().iter().enumerate() {
        let path = root.join("mods/files").join(&rel).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let md5 = if bad_hash && i == 1 {
            "0".repeat(32)
        } else {
            format!("{:x}", md5::compute(bytes))
        };
        entries.push(format!(
            "\"{rel}/{name}\":{{\"hash\":\"{md5}\",\"size\":{}}}",
            bytes.len()
        ));
    }
    let db = format!(
        "{{\"db_id\":\"misterstation_kernel_modules\",\"v\":1,\"timestamp\":1,\"base_files_url\":\"http://fixture.mister.test/mods/files/\",\"files\":{{{}}},\"folders\":{{\"linux_modules\":{{}},\"linux_modules/{RELEASE}\":{{}},\"{rel}\":{{}}}}}}",
        entries.join(",")
    );
    std::fs::write(root.join("mods/db.json"), db).unwrap();
}

/// A local copy of sinden-ui serving a driver 9.9.9 (a shell script) under
/// `<root>/sinden-ui`; the setup installing it to `program`.
fn driver_setup(root: &Path, program: PathBuf, good: bool) -> DriverSetup {
    let ui = root.join("sinden-ui");
    let rel = ui.join("releases/driver-v9.9.9");
    std::fs::create_dir_all(&rel).unwrap();
    let script = b"#!/bin/sh\necho sinden-driver 9.9.9\n";
    let file = format!("sinden-driver-9.9.9-{}", sinden_driver::TARGET);
    std::fs::write(rel.join(&file), script).unwrap();
    let sha = if good {
        sha_hex(script)
    } else {
        "0".repeat(64)
    };
    std::fs::write(
        ui.join("driver.lock"),
        format!(
            r#"{{"version":"9.9.9","tag":"driver-v9.9.9","assets":{{"{}":{{"file":"{file}","sha256":"{sha}"}}}}}}"#,
            sinden_driver::TARGET
        ),
    )
    .unwrap();
    DriverSetup {
        program,
        lock_url: format!("file://{}", ui.join("driver.lock").display()),
        releases_url: format!("file://{}", ui.join("releases").display()),
    }
}

/// A fake MiSTer under `<root>/card`: the card (`/media/fat`, writable by
/// all like the real one, so that the modes of the modules mean nothing),
/// no other process.
fn card(root: &Path) -> Setup {
    let mut setup = Setup::for_roots(Roots::under(&root.join("card")));
    setup.skip_free_space_checks = true;
    std::fs::create_dir_all(&setup.roots.media_fat).unwrap();
    std::fs::set_permissions(
        &setup.roots.media_fat,
        std::fs::Permissions::from_mode(0o777),
    )
    .unwrap();
    std::fs::create_dir_all(&setup.roots.proc_dir).unwrap();
    std::fs::write(
        &setup.ini,
        "[MiSTer]\nbase_path = /media/fat\nbase_system_path = /media/fat\nstorage_priority = off\n",
    )
    .unwrap();
    setup
}

/// Puts a runnable program at `program`.
fn put_program(program: &Path) {
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(program, b"#!/bin/sh\necho sinden-driver 1.0.0\n").unwrap();
    std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Installed modules (what the database leaves), without the network.
fn install_modules_by_hand(setup: &Setup) {
    let dir = kernel_modules::modules_dir(
        &setup.roots.media_fat,
        &RunningKernel {
            release: RELEASE.to_owned(),
            proc_version: VERSION.to_owned(),
        },
    );
    std::fs::create_dir_all(&dir).unwrap();
    for (name, bytes) in kernel_files() {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
}

fn run(
    program: &Path,
    driver: &DriverSetup,
    server: &FixtureServer,
    db_url: &str,
    system: &FakeSystem,
    setup: &Setup,
) -> (Result<Provided, Failed>, Vec<String>) {
    let fetcher = NetFetcher::new(60, &server.proxy()).unwrap();
    provision(&Parts {
        program,
        driver,
        fetcher: &fetcher,
        version_of: &sinden_driver::run_version,
        setup,
        db_url,
        system,
    })
}

#[test]
fn both_there_the_modules_are_loaded_and_nothing_is_downloaded() {
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path());
    let program = t.path().join("fat/misterstation/sinden-driver");
    put_program(&program);
    install_modules_by_hand(&setup);
    // sources that would fail: nothing may be asked
    let server = FixtureServer::start_at(t.path().join("server"));
    let driver = DriverSetup {
        program: program.clone(),
        lock_url: "http://127.0.0.1:9/driver.lock".to_owned(),
        releases_url: "http://127.0.0.1:9/r".to_owned(),
    };
    let system = FakeSystem::default();
    let (result, loaded) = run(
        &program,
        &driver,
        &server,
        "http://127.0.0.1:9/db",
        &system,
        &setup,
    );
    assert_eq!(
        result,
        Ok(Provided {
            driver_installed: false,
            modules_loaded: true
        })
    );
    assert_eq!(loaded, ["mc", "videodev", "uvcvideo"]);
    assert_eq!(*system.loaded.lock().unwrap(), [1, 2, 3]);
}

#[test]
fn a_kernel_with_uvc_needs_no_module() {
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path());
    let program = t.path().join("fat/misterstation/sinden-driver");
    put_program(&program);
    let server = FixtureServer::start_at(t.path().join("server"));
    let driver = driver_setup(t.path(), program.clone(), true);
    let system = FakeSystem {
        uvc: true,
        ..FakeSystem::default()
    };
    let (result, loaded) = run(&program, &driver, &server, DB_PATH, &system, &setup);
    assert_eq!(result, Ok(Provided::default()));
    assert!(loaded.is_empty() && system.loaded.lock().unwrap().is_empty());
}

#[test]
fn missing_modules_are_downloaded_checked_and_loaded() {
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path());
    let program = t.path().join("fat/misterstation/sinden-driver");
    put_program(&program);
    modules_database(&t.path().join("server"), false);
    let server = FixtureServer::start_at(t.path().join("server"));
    let driver = driver_setup(t.path(), program.clone(), true);
    let system = FakeSystem::default();
    assert!(!setup.roots.media_fat.join("linux_modules").exists());

    let (result, loaded) = run(&program, &driver, &server, DB_PATH, &system, &setup);

    assert_eq!(
        result,
        Ok(Provided {
            driver_installed: false,
            modules_loaded: true
        })
    );
    assert_eq!(loaded, ["mc", "videodev", "uvcvideo"]);
    assert_eq!(*system.loaded.lock().unwrap(), [1, 2, 3]);
    // installed under the card, whether or not downloader.ini lists the
    // database
    let dir =
        kernel_modules::modules_dir(&setup.roots.media_fat, &system.running_kernel().unwrap());
    assert!(dir.join("manifest.json").is_file());
    assert!(
        !std::fs::read_to_string(&setup.ini)
            .unwrap()
            .contains("kernel_modules")
    );
}

#[test]
fn a_missing_driver_and_missing_modules_are_both_downloaded_in_one_job() {
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path());
    let program = t.path().join("fat/misterstation/sinden-driver");
    modules_database(&t.path().join("server"), false);
    let server = FixtureServer::start_at(t.path().join("server"));
    let driver = driver_setup(t.path(), program.clone(), true);
    let system = FakeSystem::default();

    let (result, _) = run(&program, &driver, &server, DB_PATH, &system, &setup);

    assert_eq!(
        result,
        Ok(Provided {
            driver_installed: true,
            modules_loaded: true
        })
    );
    assert_eq!(
        sinden_driver::run_version(&program).as_deref(),
        Some("9.9.9")
    );
    assert_eq!(system.loaded.lock().unwrap().len(), 3);
}

#[test]
fn a_modules_download_that_fails_disables_and_loads_nothing() {
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path());
    let program = t.path().join("fat/misterstation/sinden-driver");
    put_program(&program);
    let driver = driver_setup(t.path(), program.clone(), true);

    // no network: nothing listens
    let system = FakeSystem::default();
    let server = FixtureServer::start_at(t.path().join("server"));
    let start = std::time::Instant::now();
    let (result, loaded) = run(
        &program,
        &driver,
        &server,
        "http://127.0.0.1:9/db.json",
        &FakeSystem::default(),
        &setup,
    );
    let Err(Failed::Camera(why)) = result else {
        panic!("{result:?}");
    };
    assert!(
        why.starts_with(&format!(
            "no camera modules for kernel {RELEASE}, and their download failed: "
        )),
        "{why}"
    );
    assert!(loaded.is_empty());
    assert!(start.elapsed() < std::time::Duration::from_secs(10));

    // a file whose hash is wrong
    modules_database(&t.path().join("server"), true);
    let (result, loaded) = run(&program, &driver, &server, DB_PATH, &system, &setup);
    assert!(matches!(result, Err(Failed::Camera(_))), "{result:?}");
    assert!(loaded.is_empty());
    assert!(system.loaded.lock().unwrap().is_empty());
}

#[test]
fn a_driver_that_cannot_be_had_loads_no_module_and_downloads_none() {
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path());
    let program = t.path().join("fat/misterstation/sinden-driver");
    modules_database(&t.path().join("server"), false);
    let server = FixtureServer::start_at(t.path().join("server"));
    let system = FakeSystem::default();

    // no network
    let offline = DriverSetup {
        program: program.clone(),
        lock_url: "http://127.0.0.1:9/driver.lock".to_owned(),
        releases_url: "http://127.0.0.1:9/r".to_owned(),
    };
    let (result, loaded) = run(&program, &offline, &server, DB_PATH, &system, &setup);
    assert!(matches!(result, Err(Failed::Driver(_))), "{result:?}");
    // a bad hash
    let bad = driver_setup(t.path(), program.clone(), false);
    let (result, _) = run(&program, &bad, &server, DB_PATH, &system, &setup);
    let Err(Failed::Driver(why)) = result else {
        panic!("{result:?}");
    };
    assert!(why.contains("Bad hash"), "{why}");

    // the driver first: no module was loaded, none downloaded
    assert!(loaded.is_empty());
    assert!(system.loaded.lock().unwrap().is_empty());
    assert!(!setup.roots.media_fat.join("linux_modules").exists());
    assert!(!program.exists());
}

#[test]
fn a_program_of_the_user_s_own_is_never_downloaded() {
    let t = tempfile::tempdir().unwrap();
    let setup = card(t.path());
    let mine = t.path().join("opt/sinden-driver");
    let driver = driver_setup(
        t.path(),
        t.path().join("fat/misterstation/sinden-driver"),
        true,
    );
    let server = FixtureServer::start_at(t.path().join("server"));
    let system = FakeSystem::default();
    let (result, _) = run(&mine, &driver, &server, DB_PATH, &system, &setup);
    assert!(matches!(result, Err(Failed::Driver(_))), "{result:?}");
    assert!(!mine.exists() && !driver.program.exists());
}

#[test]
fn the_camera_is_ready_when_uvc_is_there() {
    let t = tempfile::tempdir().unwrap();
    let sys = Roots::under(t.path()).sys;
    let system = LinuxSystem {
        roots: Roots::under(t.path()),
    };
    assert!(!system.has_uvc());
    std::fs::create_dir_all(sys.join("module/uvcvideo")).unwrap();
    assert!(system.has_uvc());
    // built in: no `initstate`; loaded: one
    assert!(system.uvc_builtin());
    std::fs::write(sys.join("module/uvcvideo/initstate"), "live\n").unwrap();
    assert!(!system.uvc_builtin());
}
