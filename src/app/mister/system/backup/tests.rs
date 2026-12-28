use super::*;

struct Fake {
    dir: tempfile::TempDir,
}

impl Fake {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }
    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
    fn roots(&self) -> Roots {
        Roots::under(self.dir.path())
    }
    /// Where a file of the tree is in the backup.
    fn copy(&self, folder: &str, rel: &str) -> PathBuf {
        self.path("media/usb0")
            .join(folder)
            .join(relative(&self.path(rel)))
    }
    fn run(&self, sources: Vec<PathBuf>) -> Outcome {
        let drive = self.path("media/usb0");
        std::fs::create_dir_all(&drive).unwrap();
        run(sources, &drive, &AtomicBool::new(false), &|_, _| {}).unwrap()
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn the_user_s_data_and_nothing_else() {
    let f = Fake::new();
    for file in [
        "media/fat/saves/NES/a.sav",
        "media/fat/config/NES.CFG",
        "media/fat/MiSTer.ini",
        "media/fat/MiSTer_alt.ini",
        "media/fat/MiSTer_example.ini",
        "media/fat/downloader.ini",
        "media/fat/other.ini",
        "media/fat/linux/user-startup.sh",
        "media/fat/linux/wpa_supplicant.conf",
        "media/fat/games/NES/game.nes",
        "media/fat/games/NES/gamelist.xml",
        "es/es_settings.cfg",
        "es/es_log.txt",
        "es/es_log.txt.bak",
        "es/collections/custom-a.cfg",
        "es/themes/t/theme.xml",
        "es/downloaded_images/nes/a.png",
        "es/cache/x",
    ] {
        f.write(file, "x");
    }
    let list = sources(
        &f.roots(),
        &f.path("es"),
        vec![
            f.path("media/fat/games/NES/gamelist.xml"),
            f.path("media/fat/games/SNES/gamelist.xml"),
        ],
    );
    let list: Vec<String> = list
        .iter()
        .map(|p| {
            p.strip_prefix(f.dir.path())
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(
        list,
        [
            "media/fat/saves",
            "media/fat/config",
            "media/fat/linux/user-startup.sh",
            "media/fat/MiSTer.ini",
            "media/fat/MiSTer_alt.ini",
            "media/fat/downloader.ini",
            "es/collections",
            "es/es_settings.cfg",
            "media/fat/games/NES/gamelist.xml",
        ]
    );
}

#[test]
fn only_the_changes_are_copied_and_the_replaced_version_is_kept() {
    let f = Fake::new();
    let a = f.write("media/fat/saves/NES/a.sav", "one");
    f.write("media/fat/saves/NES/b.sav", "bbb");
    let saves = vec![f.path("media/fat/saves")];

    let first = f.run(saves.clone());
    assert_eq!((first.copied, first.unchanged), (2, 0));
    assert!(first.failed.is_empty());
    let copy = f.copy(FOLDER, "media/fat/saves/NES/a.sav");
    assert_eq!(read(&copy), "one");
    assert_eq!(
        copy.metadata().unwrap().modified().unwrap(),
        a.metadata().unwrap().modified().unwrap()
    );

    let again = f.run(saves.clone());
    assert_eq!((again.copied, again.unchanged), (0, 2));

    // a save has always the same size
    std::fs::write(&a, "two").unwrap();
    File::options()
        .write(true)
        .open(&a)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    std::fs::remove_file(f.path("media/fat/saves/NES/b.sav")).unwrap();
    let third = f.run(saves);
    assert_eq!((third.copied, third.unchanged), (1, 0));
    assert_eq!(read(&copy), "two");
    let old = Path::new(FOLDER).join(PREVIOUS);
    assert_eq!(
        read(&f.copy(old.to_str().unwrap(), "media/fat/saves/NES/a.sav")),
        "one"
    );
    // deleted on the card, kept in the backup
    assert_eq!(read(&f.copy(FOLDER, "media/fat/saves/NES/b.sav")), "bbb");
}

#[test]
fn dates_of_a_clock_never_set_are_not_trusted() {
    let f = Fake::new();
    let a = f.write("a", "one");
    let b = f.write("b", "two");
    let date = |p: &Path, secs| {
        File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    };
    date(&a, 100);
    date(&b, 100);
    assert!(!same_file(&a, &b).unwrap());
    date(&a, 1_700_000_000);
    date(&b, 1_700_000_001);
    assert!(same_file(&a, &b).unwrap());
    // another date, the same content
    std::fs::write(&b, "one").unwrap();
    date(&b, 1_600_000_000);
    assert!(same_file(&a, &b).unwrap());
    assert!(!same_file(&a, &f.path("none")).unwrap());
}

#[test]
fn links_are_not_followed_and_the_drive_s_own_files_are_skipped() {
    let f = Fake::new();
    f.write("secret", "s");
    f.write("media/fat/saves/a", "a");
    std::os::unix::fs::symlink(f.path("secret"), f.path("media/fat/saves/link")).unwrap();
    let own = f.write("media/usb0/games/NES/gamelist.xml", "g");
    let outcome = f.run(vec![f.path("media/fat/saves"), own]);
    assert_eq!((outcome.copied, outcome.failed.len()), (1, 0));
}

#[test]
fn a_file_that_fails_does_not_stop_the_others() {
    let f = Fake::new();
    f.write("media/fat/saves/a", "a");
    f.write("media/fat/saves/b", "b");
    // a folder where the copy's partial file goes
    let mut blocked = f.copy(FOLDER, "media/fat/saves/a").into_os_string();
    blocked.push(PARTIAL);
    std::fs::create_dir_all(&blocked).unwrap();
    let outcome = f.run(vec![f.path("media/fat/saves")]);
    assert_eq!(outcome.copied, 1);
    assert_eq!(outcome.failed.len(), 1);
    assert_eq!(outcome.failed[0].0, f.path("media/fat/saves/a"));
}

#[test]
fn a_cancelled_backup_stops() {
    let f = Fake::new();
    f.write("media/fat/saves/a", "a");
    let drive = f.path("media/usb0");
    let outcome = run(
        vec![f.path("media/fat/saves")],
        &drive,
        &AtomicBool::new(true),
        &|_, _| {},
    )
    .unwrap();
    assert!(outcome.cancelled);
    assert_eq!(outcome.copied, 0);
}
