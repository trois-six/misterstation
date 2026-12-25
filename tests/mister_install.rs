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
