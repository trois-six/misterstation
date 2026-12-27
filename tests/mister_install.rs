//! `resources/mister/install_misterstation.sh`: a release installed from
//! Main's Scripts menu, with a stand-in for its `install.sh`.

use std::path::Path;
use std::process::{Command, Stdio};

fn sh(dir: &Path, script: &str) {
    let done = Command::new("bash")
        .args(["-ec", script])
        .current_dir(dir)
        .status()
        .expect("bash");
    assert!(done.success(), "{script}");
}

/// Runs the script on the card in `media`: whether it succeeded, and what
/// it said. `keys` is what the user types.
fn install(media: &Path, keys: &str) -> (bool, String) {
    use std::io::Write;
    let mut child = Command::new("bash")
        .arg("resources/mister/install_misterstation.sh")
        .env("MST_MEDIA", media)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("bash");
    // (a script that does not ask closes the pipe)
    let _ = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(keys.as_bytes());
    let out = child.wait_with_output().expect("bash");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success(), text)
}

/// A card with a release `version` whose `install.sh` says its options.
fn release(media: &Path, folder: &str, version: &str) {
    sh(
        media,
        &format!(
            "mkdir -p fat/Scripts fat/linux {folder} work && cd work
             d=misterstation-mister-{version}; mkdir $d
             echo 'echo \"install {version} [$*]\"' >$d/install.sh
             (cd $d && sha256sum install.sh >SHA256SUMS)
             tar -czf ../{folder}/$d.tar.gz $d; rm -r $d"
        ),
    );
}

#[test]
fn a_release_is_installed_from_the_card() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path();
    let (ok, said) = install(media, "");
    assert!(!ok && said.contains("no misterstation-mister-"), "{said}");

    release(media, "fat", "1");
    let (ok, said) = install(media, "x");
    assert!(ok && said.contains("install 1 []"), "{said}");
    let (ok, said) = install(media, "\n");
    assert!(ok && said.contains("install 1 [--autostart]"), "{said}");
    // the archive stays, the unpacked files do not
    assert!(media.join("fat/misterstation-mister-1.tar.gz").exists());
    assert!(!media.join("fat/.misterstation-install").exists());

    // the newest one, on a drive; already started at boot: not asked
    release(media, "usb0", "2");
    sh(
        media,
        "touch -d '1 hour ago' fat/misterstation-mister-1.tar.gz
         echo '/media/fat/Scripts/misterstation.sh --boot &' >fat/linux/user-startup.sh",
    );
    let (ok, said) = install(media, "\n");
    assert!(ok && said.contains("install 2 []"), "{said}");
}

#[test]
fn a_damaged_release_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path();
    release(media, "fat", "1");
    sh(media, "truncate -s 100 fat/misterstation-mister-1.tar.gz");
    let (ok, said) = install(media, "\n");
    assert!(!ok && said.contains("damaged") && !said.contains("install 1"));

    // a folder unpacked on a computer, with a changed file
    sh(
        media,
        "rm fat/*.tar.gz; d=fat/misterstation-mister-3; mkdir $d
         echo 'echo installed' >$d/install.sh; echo '0  install.sh' >$d/SHA256SUMS",
    );
    let (ok, said) = install(media, "\n");
    assert!(!ok && !said.contains("installed\n"), "{said}");
    sh(
        media,
        "cd fat/misterstation-mister-3; sha256sum install.sh >SHA256SUMS",
    );
    let (ok, said) = install(media, "\n");
    assert!(ok && said.contains("installed\n"), "{said}");
    assert!(media.join("fat/misterstation-mister-3/install.sh").exists());
}

/// `mister/setup.sh` on the MiSTerStation folder `ms`: what it said.
fn setup(ms: &Path) -> String {
    let out = Command::new("bash")
        .arg("resources/mister/setup.sh")
        .arg(ms)
        .output()
        .expect("bash");
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn the_systems_of_a_copied_release_are_put_in_place_once() {
    let dir = tempfile::tempdir().unwrap();
    let ms = dir.path();
    let release = |content: &str| {
        std::fs::create_dir_all(ms.join("mister")).unwrap();
        std::fs::write(ms.join("mister/es_systems.cfg"), content).unwrap();
    };
    let cfg = ms.join(".emulationstation/es_systems.cfg");
    let new = ms.join(".emulationstation/es_systems.cfg.new");
    assert_eq!(setup(ms), "", "no release");
    assert!(!cfg.exists());

    release("one");
    setup(ms);
    assert_eq!(read(&cfg), "one");
    // not edited: replaced by the next release
    release("two");
    setup(ms);
    assert_eq!(read(&cfg), "two");
    assert!(!new.exists());
    // edited: kept, the release's beside it, once
    std::fs::write(&cfg, "mine").unwrap();
    assert_eq!(setup(ms), "", "the same release");
    release("three");
    assert!(setup(ms).contains("Kept"));
    assert_eq!(
        (read(&cfg).as_str(), read(&new).as_str()),
        ("mine", "three")
    );
    std::fs::remove_file(&new).unwrap();
    setup(ms);
    assert!(!new.exists());
}

#[test]
fn a_newer_release_replaces_the_installed_catalogue() {
    let dir = tempfile::tempdir().unwrap();
    let ms = dir.path();
    let catalogue = |revision: u32| format!("<systemList catalogue-revision=\"{revision}\">\n");
    let installed = ms.join(".emulationstation/mister-catalogue/es_systems.cfg");
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    std::fs::create_dir_all(ms.join("mister")).unwrap();
    std::fs::write(&installed, catalogue(5)).unwrap();
    std::fs::write(ms.join("mister/es_systems.cfg"), catalogue(4)).unwrap();
    setup(ms);
    assert_eq!(read(&installed), catalogue(5));
    std::fs::write(ms.join("mister/es_systems.cfg"), catalogue(6)).unwrap();
    setup(ms);
    assert_eq!(read(&installed), catalogue(6));
    let previous = installed.with_file_name("es_systems.cfg.previous");
    assert_eq!(read(&previous), catalogue(5));
}

/// The launcher on a card where Downloader only copied files.
#[test]
fn the_first_start_sets_up_a_copied_release() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    sh(
        base,
        &format!(
            "mkdir -p ms/mister run; cp '{0}/resources/mister/setup.sh' ms/mister/
             echo systems >ms/mister/es_systems.cfg
             printf '#!/bin/sh\\necho started \"$@\"\\n' >ms/misterstation; chmod +x ms/misterstation",
            env!("CARGO_MANIFEST_DIR")
        ),
    );
    let launch = |keys: &str| {
        use std::io::Write;
        let mut child = Command::new("bash")
            .arg("resources/mister/misterstation.sh")
            .env("MS_DIR", base.join("ms"))
            .env("MS_RUN", base.join("run"))
            .env("MS_STARTUP", base.join("user-startup.sh"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("bash");
        let _ = child
            .stdin
            .take()
            .expect("stdin")
            .write_all(keys.as_bytes());
        let out = child.wait_with_output().expect("bash");
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let said = launch("\n");
    assert!(said.contains("turned on?"), "{said}");
    assert!(said.contains("MiSTerStation started"), "{said}");
    assert!(read(&base.join("user-startup.sh")).contains("misterstation.sh --boot &"));
    assert_eq!(
        read(&base.join("ms/.emulationstation/es_systems.cfg")),
        "systems\n"
    );
    // asked once, even when the answer was no
    std::fs::remove_file(base.join("user-startup.sh")).unwrap();
    let said = launch("\n");
    assert!(!said.contains("turned on?"), "{said}");
    assert!(!base.join("user-startup.sh").exists());
}

/// Downloader and MiSTerStation's own updates replace the program by a
/// rename while it runs.
#[test]
fn the_launcher_finds_a_program_that_an_update_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let launcher = |option: &str| {
        let out = Command::new("bash")
            .args(["resources/mister/misterstation.sh", option])
            .env("MS_DIR", base)
            .env("MS_RUN", base)
            .env("MS_STARTUP", base.join("user-startup.sh"))
            .stdin(Stdio::null())
            .output()
            .expect("bash");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    for (option, said) in [("--stop", "stopped"), ("", "is running")] {
        sh(
            base,
            "cp \"$(readlink -f \"$(command -v sleep)\")\" misterstation",
        );
        let bin = base.join("misterstation");
        let mut running = Command::new(&bin).arg("60").spawn().expect("sleep");
        let bin = bin.canonicalize().unwrap();
        std::fs::write(
            base.join("misterstation.pid"),
            format!("{}\n{}\n", running.id(), bin.display()),
        )
        .unwrap();
        sh(base, "echo new >new; chmod +x new; mv new misterstation");
        let out = launcher(option);
        // (both signals end `sleep`)
        let _ = running.kill();
        running.wait().unwrap();
        assert!(out.contains(said), "{option}: {out}");
    }
}
