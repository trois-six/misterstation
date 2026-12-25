use std::sync::atomic::AtomicBool;

use super::*;
use crate::core::utils::zip::test_zip::{Member, build};

fn md5_of(data: &[u8]) -> &'static str {
    Box::leak(format!("{:x}", md5::compute(data)).into_boxed_str())
}

const MAIN: &[u8] = b"\x7fELF fake RetroAchievements Main rcheevos/12.5";
/// The Main of a release this installer pinned before.
const OLD_MAIN: &[u8] = b"\x7fELF the previous release's Main";
const CORE_NES: &[u8] = b"fake NES core";
const CORE_SNES: &[u8] = b"fake SNES core";

/// A fake release (its zip and two cores) in an offline folder's
/// `retroachievements/`, and the pins of its files.
fn release(folder: &Path) -> Pins<'static> {
    let zip = build(&[
        Member::file("Main_Mister-vX/MiSTer", MAIN),
        Member::file("Main_Mister-vX/achievement.wav", b"RIFF"),
        Member::file(
            "Main_Mister-vX/retroachievements.cfg",
            b"username=\npassword=\n",
        ),
    ]);
    let dir = folder.join(LOCAL_FOLDER);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Main_Mister-vX.zip"), &zip).unwrap();
    std::fs::write(dir.join("NES.rbf"), CORE_NES).unwrap();
    std::fs::write(dir.join("SNES.rbf"), CORE_SNES).unwrap();
    let cores: &'static [Core] = Box::leak(Box::new([
        core(
            "NES",
            "https://github.com/odelot/NES_MiSTer/releases/download/v1/NES.rbf",
            CORE_NES.len() as u64,
            md5_of(CORE_NES),
        ),
        core(
            "SNES",
            "https://github.com/odelot/SNES_MiSTer/releases/download/v1/SNES.rbf",
            CORE_SNES.len() as u64,
            md5_of(CORE_SNES),
        ),
    ]));
    Pins {
        zip: Pinned {
            url: "https://github.com/odelot/Main_MiSTer/releases/download/vX/Main_Mister-vX.zip",
            size: zip.len() as u64,
            md5: md5_of(&zip),
        },
        folder: "Main_Mister-vX",
        main_size: MAIN.len() as u64,
        main_md5: md5_of(MAIN),
        cores,
        earlier: Box::leak(Box::new([(OLD_MAIN.len() as u64, md5_of(OLD_MAIN))])),
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn the_pinned_files_are_the_release_s() {
    assert!(PINS.zip.url.ends_with("/v1.19.0/Main_Mister-v1.19.0.zip"));
    assert!(PINS.zip.url.contains(MAIN_TAG) && PINS.folder.ends_with(MAIN_TAG));
    assert_eq!(PINS.zip.file_name(), "Main_Mister-v1.19.0.zip");
    assert!(PINS.earlier.iter().all(|(_, md5)| *md5 != PINS.main_md5));
    assert_eq!(CORES.len(), 15);
    for c in &CORES {
        assert!(
            c.file.url.starts_with("https://github.com/odelot/"),
            "{}",
            c.name
        );
        assert!(
            c.file.url.ends_with(&format!("/{}.rbf", c.name)),
            "{}",
            c.name
        );
        assert_eq!(c.file.md5.len(), 32);
    }
}

/// `prepare_offline_update.py --retroachievements` fetches these files.
#[test]
fn the_offline_tool_mirrors_the_pinned_files() {
    let py = include_str!("../../../../../../tools/offline-update/prepare_offline_update.py");
    for p in std::iter::once(PINS.zip).chain(CORES.iter().map(|c| c.file)) {
        assert!(py.contains(&format!("(\"{}\",", p.url)), "{}", p.url);
        assert!(
            py.contains(&format!("{}, \"{}\")", p.size, p.md5)),
            "{}",
            p.url
        );
    }
}

#[test]
fn installs_from_files_on_the_card_then_rolls_back() {
    let t = tempfile::tempdir().unwrap();
    let fat = t.path().join("fat");
    let folder = t.path().join("misterstation-offline-update");
    std::fs::create_dir_all(&fat).unwrap();
    let pins = release(&folder);
    std::fs::write(fat.join("MiSTer.ini"), "[MiSTer]\nvideo_mode=8\n").unwrap();
    std::fs::write(
        fat.join("retroachievements.cfg"),
        "username=me\npassword=pw\n",
    )
    .unwrap();
    assert_eq!(status(&fat), Status::default());

    let fetcher = FolderFetcher::new(&folder);
    let cancel = AtomicBool::new(false);
    let mut steps = Vec::new();
    let done = install(&fat, &fetcher, &pins, &cancel, &mut |s| {
        steps.push(s.to_owned());
    })
    .unwrap();
    assert_eq!(
        done,
        Installed {
            cores: 2,
            previous_kept: false,
            ini_changed: true
        }
    );
    assert_eq!(steps, ["Main_MiSTer", "NES", "SNES"]);
    assert_eq!(std::fs::read(fat.join(MAIN_FILE)).unwrap(), MAIN);
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(fat.join(MAIN_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
    }
    assert_eq!(
        std::fs::read(fat.join("_RA_Cores/Cores/NES.rbf")).unwrap(),
        CORE_NES
    );
    assert_eq!(
        read(&fat.join("_RA_Cores/NES.mgl")),
        "<mistergamedescription>\n    <rbf>_RA_Cores/Cores/NES</rbf>\n    \
         <setname same_dir=\"1\">RA_NES</setname>\n</mistergamedescription>\n"
    );
    // the account is never replaced
    assert_eq!(
        read(&fat.join("retroachievements.cfg")),
        "username=me\npassword=pw\n"
    );
    assert_eq!(read(&fat.join("achievement.wav")), "RIFF");
    assert_eq!(
        read(&fat.join("MiSTer.ini")),
        "[MiSTer]\nvideo_mode=8\n\n[RA_*]\nmain=MiSTer_RA\n"
    );
    let s = status(&fat);
    assert!(s.main && s.can_roll_back && !s.previous);
    assert_eq!(s.version.as_deref(), Some(MAIN_TAG));
    assert_eq!(s.ini_main.as_deref(), Some("MiSTer_RA"));

    // again: nothing to write but Main, no previous kept (the same file)
    let again = install(&fat, &fetcher, &pins, &cancel, &mut |_| {}).unwrap();
    assert_eq!(
        (again.cores, again.previous_kept, again.ini_changed),
        (0, false, false)
    );

    // a first install rolled back: no MiSTer_RA, no line
    rollback(&fat).unwrap();
    assert!(!fat.join(MAIN_FILE).exists());
    assert_eq!(read(&fat.join("MiSTer.ini")), "[MiSTer]\nvideo_mode=8\n");
    assert!(!status(&fat).can_roll_back);
    assert!(rollback(&fat).is_err());
}

#[test]
fn another_main_is_kept_and_put_back() {
    let t = tempfile::tempdir().unwrap();
    let fat = t.path().join("fat");
    let folder = t.path().join("offline");
    std::fs::create_dir_all(fat.join("degauss")).unwrap();
    let pins = release(&folder);
    std::fs::write(fat.join(MAIN_FILE), b"an older RA Main").unwrap();
    std::fs::write(fat.join("degauss/MiSTer_RA_Degauss"), b"x").unwrap();
    let ini = "[MiSTer]\n\n[RA_*]\nmain=degauss/MiSTer_RA_Degauss\n";
    std::fs::write(fat.join("MiSTer.ini"), ini).unwrap();
    let cancel = AtomicBool::new(false);
    let done = install(
        &fat,
        &FolderFetcher::new(&folder),
        &pins,
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert!(done.previous_kept);
    assert_eq!(
        std::fs::read(fat.join(PREVIOUS_FILE)).unwrap(),
        b"an older RA Main"
    );
    assert!(read(&fat.join("MiSTer.ini")).contains("main=MiSTer_RA\n"));
    assert!(status(&fat).previous);
    rollback(&fat).unwrap();
    assert_eq!(
        std::fs::read(fat.join(MAIN_FILE)).unwrap(),
        b"an older RA Main"
    );
    assert!(!fat.join(PREVIOUS_FILE).exists());
    assert_eq!(read(&fat.join("MiSTer.ini")), ini);
}

/// An upgrade over the release this installer put there: the rollback
/// still gives what the first install found, another Main or none.
#[test]
fn an_upgrade_keeps_what_the_first_install_found() {
    for foreign in [Some(b"another RA Main".as_slice()), None] {
        let t = tempfile::tempdir().unwrap();
        let fat = t.path().join("fat");
        let folder = t.path().join("offline");
        std::fs::create_dir_all(fat.join("misterstation")).unwrap();
        let pins = release(&folder);
        // the earlier install
        std::fs::write(fat.join(MAIN_FILE), OLD_MAIN).unwrap();
        if let Some(main) = foreign {
            std::fs::write(fat.join(PREVIOUS_FILE), main).unwrap();
        }
        std::fs::write(fat.join("MiSTer.ini"), "[RA_*]\nmain=MiSTer_RA\n").unwrap();
        let state = State {
            version: "v0".into(),
            previous_ini_main: String::new(),
            had_main: foreign.is_some(),
        };
        std::fs::write(fat.join(STATE_FILE), state.text()).unwrap();
        let cancel = AtomicBool::new(false);
        let fetcher = FolderFetcher::new(&folder);
        let done = install(&fat, &fetcher, &pins, &cancel, &mut |_| {}).unwrap();
        assert!(!done.previous_kept);
        assert_eq!(std::fs::read(fat.join(MAIN_FILE)).unwrap(), MAIN);
        assert_eq!(status(&fat).version.as_deref(), Some(MAIN_TAG));
        assert_eq!(
            std::fs::read(fat.join(PREVIOUS_FILE)).ok().as_deref(),
            foreign
        );
        rollback(&fat).unwrap();
        assert_eq!(std::fs::read(fat.join(MAIN_FILE)).ok().as_deref(), foreign);
    }
}

/// The same earlier release found by the first install (Update_All's, no
/// state) is another Main: kept, and put back.
#[test]
fn an_earlier_release_found_by_the_first_install_is_kept() {
    let t = tempfile::tempdir().unwrap();
    let fat = t.path().join("fat");
    let folder = t.path().join("offline");
    std::fs::create_dir_all(&fat).unwrap();
    let pins = release(&folder);
    std::fs::write(fat.join(MAIN_FILE), OLD_MAIN).unwrap();
    let cancel = AtomicBool::new(false);
    let fetcher = FolderFetcher::new(&folder);
    let done = install(&fat, &fetcher, &pins, &cancel, &mut |_| {}).unwrap();
    assert!(done.previous_kept);
    rollback(&fat).unwrap();
    assert_eq!(std::fs::read(fat.join(MAIN_FILE)).unwrap(), OLD_MAIN);
}

/// Update_All's database installed the same Main and line: a rollback
/// leaves them.
#[test]
fn update_all_s_identical_install_survives_a_rollback() {
    let t = tempfile::tempdir().unwrap();
    let fat = t.path().join("fat");
    let folder = t.path().join("offline");
    std::fs::create_dir_all(&fat).unwrap();
    let pins = release(&folder);
    write_executable(&fat.join(MAIN_FILE), MAIN).unwrap();
    let ini = "[MiSTer]\n\n[RA_*]\nmain=MiSTer_RA\n";
    std::fs::write(fat.join("MiSTer.ini"), ini).unwrap();
    let cancel = AtomicBool::new(false);
    let done = install(
        &fat,
        &FolderFetcher::new(&folder),
        &pins,
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert!(!done.previous_kept && !done.ini_changed);
    rollback(&fat).unwrap();
    assert_eq!(std::fs::read(fat.join(MAIN_FILE)).unwrap(), MAIN);
    assert_eq!(read(&fat.join("MiSTer.ini")), ini);
}

#[test]
fn a_missing_or_different_file_installs_nothing() {
    let t = tempfile::tempdir().unwrap();
    let fat = t.path().join("fat");
    let folder = t.path().join("offline");
    std::fs::create_dir_all(&fat).unwrap();
    let pins = release(&folder);
    let cancel = AtomicBool::new(false);
    std::fs::write(folder.join(LOCAL_FOLDER).join("SNES.rbf"), b"another SNES").unwrap();
    let e = install(
        &fat,
        &FolderFetcher::new(&folder),
        &pins,
        &cancel,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e, InstallError::Fetch(_)), "{e}");
    std::fs::remove_file(folder.join(LOCAL_FOLDER).join("SNES.rbf")).unwrap();
    let e = install(
        &fat,
        &FolderFetcher::new(&folder),
        &pins,
        &cancel,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        e.to_string()
            .contains("SNES.rbf: not in the offline update folder"),
        "{e}"
    );
    // nothing in place, no temporary file left
    assert!(!fat.join(MAIN_FILE).exists());
    assert!(!fat.join("MiSTer.ini").exists());
    let left: Vec<_> = std::fs::read_dir(fat.join(CORES_DIR)).unwrap().collect();
    assert!(left.is_empty());
    // cancelled
    let cancel = AtomicBool::new(true);
    assert!(matches!(
        install(
            &fat,
            &FolderFetcher::new(&folder),
            &pins,
            &cancel,
            &mut |_| {}
        ),
        Err(InstallError::Cancelled)
    ));
}

#[test]
fn the_mirror_is_read_before_the_plain_folder() {
    let t = tempfile::tempdir().unwrap();
    let url = "https://github.com/odelot/NES_MiSTer/releases/download/v1.6/NES.rbf";
    let mirrored = t
        .path()
        .join("mirror/github.com/odelot/NES_MiSTer/releases/download/v1.6/NES.rbf");
    std::fs::create_dir_all(mirrored.parent().unwrap()).unwrap();
    std::fs::create_dir_all(t.path().join(LOCAL_FOLDER)).unwrap();
    let f = FolderFetcher::new(t.path());
    assert_eq!(f.file_of(url), None);
    std::fs::write(t.path().join(LOCAL_FOLDER).join("NES.rbf"), b"").unwrap();
    assert_eq!(
        f.file_of(url),
        Some(t.path().join(LOCAL_FOLDER).join("NES.rbf"))
    );
    std::fs::write(&mirrored, b"").unwrap();
    assert_eq!(f.file_of(url), Some(mirrored));
}
