use std::panic::{self, AssertUnwindSafe};

use super::*;
use crate::app::mister::launcher::GameChoice;
use crate::app::mister::mgl::PathStyle;
use crate::app::mister::spec::LaunchPlan;
use crate::core::utils::pugixml::XmlDocument;
use crate::core::utils::zip::test_zip::{Member as ZipMember, build};

/// The unpack in place whatever the size: the tests of the unpack use
/// small archives, which the shipped limit would extract in RAM.
fn classify(spec: &MisterSpec, archive: &Path) -> std::result::Result<Scope, UnpackError> {
    classify_with(spec, archive, 0)
}

/// [`super::classify`]: the shipped RAM limit.
fn scope(spec: &MisterSpec, archive: &Path) -> std::result::Result<Scope, UnpackError> {
    super::classify(spec, archive)
}

fn spec(xml: &str) -> MisterSpec {
    let mut doc = XmlDocument::new();
    assert!(doc.load_string(xml).ok());
    MisterSpec::from_system_node(doc.document_element().unwrap())
        .unwrap()
        .unwrap()
}

/// The shipped PSX system.
fn psx() -> MisterSpec {
    spec(
        r#"<system><name>psx</name>
           <mister rbf="_Console/PSX" folder="PSX">
             <slot ext=".cue .chd" type="s" index="1" delay="1"/>
             <slot ext=".exe" type="f" index="1" delay="1"/>
           </mister></system>"#,
    )
}

fn saturn() -> MisterSpec {
    spec(
        r#"<system><name>saturn</name>
           <mister rbf="_Console/Saturn"><slot ext=".cue .chd" type="s" index="0"/></mister>
           </system>"#,
    )
}

fn nes() -> MisterSpec {
    spec(
        r#"<system><name>nes</name>
           <mister rbf="_Console/NES"><slot ext=".nes" type="f" index="1" delay="2"/></mister>
           </system>"#,
    )
}

const CUE: &str = "FILE \"Game (Track 1).bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\nFILE \"Game (Track 2).bin\" BINARY\n  TRACK 02 AUDIO\n    INDEX 01 00:00:00\n";

fn track(n: u8, len: usize) -> Vec<u8> {
    (0..=u8::MAX)
        .cycle()
        .take(len)
        .map(|i| i.wrapping_mul(31) ^ n)
        .collect()
}

/// A games folder holding `Game.zip` with a cue sheet and two tracks.
struct Fixture {
    dir: tempfile::TempDir,
    t1: Vec<u8>,
    t2: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let t1 = track(1, 700_000);
        let t2 = track(2, 300_000);
        let f = Self { dir, t1, t2 };
        f.write_zip(&[
            ZipMember::file("Game.cue", CUE.as_bytes()),
            ZipMember::file("Game (Track 1).bin", &f.t1),
            ZipMember::stored("Game (Track 2).bin", &f.t2),
            ZipMember::file("readme.txt", b"dumped with care"),
        ]);
        f
    }

    fn games(&self) -> &Path {
        self.dir.path()
    }

    fn archive(&self) -> PathBuf {
        self.games().join("Game.zip")
    }

    fn journal(&self) -> PathBuf {
        self.games().join("home/.emulationstation/unpack.journal")
    }

    fn write_zip(&self, members: &[ZipMember<'_>]) {
        fs::write(self.archive(), build(members)).unwrap();
    }

    fn plan(&self) -> Plan {
        match classify(&psx(), &self.archive()).unwrap() {
            Scope::Unpack(plan) => plan,
            other => panic!("{other:?}"),
        }
    }

    /// The archive is still there, nothing else but what `extra` names.
    fn assert_untouched(&self, extra: &[&str]) {
        let mut names: Vec<String> = fs::read_dir(self.games())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n != "home")
            .collect();
        names.sort();
        let mut want: Vec<String> = std::iter::once("Game.zip")
            .chain(extra.iter().copied())
            .map(str::to_owned)
            .collect();
        want.sort();
        assert_eq!(names, want);
        assert!(!self.journal().exists(), "journal left");
    }
}

fn run(plan: &Plan, journal: &Path) -> std::result::Result<PathBuf, UnpackError> {
    unpack(plan, journal, &AtomicBool::new(false), &mut |_, _, _| {})
}

// Scope -----------------------------------------------------------------------

#[test]
fn only_zips_of_disc_systems_are_looked_into() {
    assert!(may_unpack(&psx(), Path::new("/g/PSX/Game.zip")));
    assert!(may_unpack(&psx(), Path::new("/g/PSX/Game.ZIP")));
    assert!(!may_unpack(&psx(), Path::new("/g/PSX/Game.cue")));
    assert!(!may_unpack(&psx(), Path::new("/g/PSX/.zip")));
    // a cartridge system, an arcade system
    assert!(!may_unpack(&nes(), Path::new("/g/NES/Game.zip")));
    let arcade = spec(r#"<system><name>arcade</name><mister mode="direct"/></system>"#);
    assert!(!may_unpack(&arcade, Path::new("/g/mame/pacman.zip")));
    // a floppy system mounts images that are not discs
    let st = spec(
        r#"<system><name>atarist</name>
           <mister rbf="_Computer/AtariST"><slot ext=".st .msa" type="s" index="0"/></mister>
           </system>"#,
    );
    assert!(!may_unpack(&st, Path::new("/g/AtariST/Game.zip")));
}

#[test]
fn a_disc_archive_is_unpacked_into_a_folder_of_its_name() {
    let f = Fixture::new();
    let plan = f.plan();
    assert_eq!(plan.dest, f.games().join("Game"));
    assert_eq!(plan.temp, f.games().join(".unpack-Game"));
    assert_eq!(plan.entry, "Game.cue");
    assert_eq!(plan.entry_path(), f.games().join("Game/Game.cue"));
    assert_eq!(
        plan.total,
        (CUE.len() + f.t1.len() + f.t2.len() + "dumped with care".len()) as u64
    );
    assert!(!plan.resume);
}

#[test]
fn other_archives_are_kept() {
    type Case<'a> = (&'a MisterSpec, &'a [(&'a str, &'a [u8])]);
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("x.zip");
    let cases: [Case<'_>; 6] = [
        // a Neo Geo ROM set in a disc system's folder
        (&psx(), &[("201-p1.p1", b"p"), ("201-c1.c1", b"c")]),
        // a cartridge
        (&psx(), &[("Game.nes", b"n")]),
        // a PSX executable (loaded whole)
        (&psx(), &[("demo.exe", b"e")]),
        // a disc with other files: launched from the zip, never changed
        (
            &psx(),
            &[("Game.cue", b"c"), ("Game.bin", b"b"), ("setup.exe", b"e")],
        ),
        // tracks without an entry point the system mounts
        (&psx(), &[("Game.gdi", b"g"), ("track01.bin", b"b")]),
        // a disc archive of a system that does not mount discs
        (&nes(), &[("Game.cue", b"c"), ("Game.bin", b"b")]),
    ];
    for (spec, members) in cases {
        let members: Vec<_> = members.iter().map(|(n, d)| ZipMember::file(n, d)).collect();
        fs::write(&zip, build(&members)).unwrap();
        assert_eq!(
            classify(spec, &zip).unwrap(),
            Scope::Keep,
            "{} members",
            members.len()
        );
    }
}

#[test]
fn the_shallowest_first_entry_is_launched() {
    let f = Fixture::new();
    f.write_zip(&[
        ZipMember::file("Game (Disc 2)/Game (Disc 2).cue", b"c2"),
        ZipMember::file("Game (Disc 2)/Game (Disc 2).bin", b"b2"),
        ZipMember::file("Game (Disc 1).cue", b"c1"),
        ZipMember::file("Game (Disc 1).bin", b"b1"),
        ZipMember::file("Game (Disc 0).CHD", b"d0"),
    ]);
    assert_eq!(f.plan().entry, "Game (Disc 0).CHD");
    f.write_zip(&[
        ZipMember::file("Game/Disc 2.cue", b"c2"),
        ZipMember::file("Game/Disc 1.cue", b"c1"),
        ZipMember::file("Game/Disc 1.bin", b"b1"),
    ]);
    assert_eq!(f.plan().entry, "Game/Disc 1.cue");
}

// Safety ----------------------------------------------------------------------

#[test]
fn unsafe_members_refuse_the_archive() {
    let f = Fixture::new();
    for name in [
        "../Game.bin",
        "Game/../../Game.bin",
        "/media/fat/Game.bin",
        "\\Game.bin",
        "C:\\Game.bin",
        "Game//Game.bin",
        "./Game.bin",
    ] {
        f.write_zip(&[
            ZipMember::file("Game.cue", b"c"),
            ZipMember::file(name, b"b"),
        ]);
        assert!(
            matches!(classify(&psx(), &f.archive()), Err(UnpackError::Unsafe(_))),
            "{name}"
        );
    }
    // a symbolic link
    f.write_zip(&[
        ZipMember::file("Game.cue", b"c"),
        ZipMember::file("Game.bin", b"/etc/passwd").mode(0o120_777),
    ]);
    assert!(matches!(
        classify(&psx(), &f.archive()),
        Err(UnpackError::Unsafe(_))
    ));
    // names equal on exFAT
    f.write_zip(&[
        ZipMember::file("Game.cue", b"c"),
        ZipMember::file("Game.bin", b"1"),
        ZipMember::file("GAME.BIN", b"2"),
    ]);
    assert!(matches!(
        classify(&psx(), &f.archive()),
        Err(UnpackError::Unsafe(_))
    ));
    // a file holding another member
    for order in [
        ["Game.bin", "Game.bin/x.bin"],
        ["Game.bin/x.bin", "Game.bin"],
    ] {
        f.write_zip(&[
            ZipMember::file("Game.cue", b"c"),
            ZipMember::file(order[0], b"1"),
            ZipMember::file(order[1], b"2"),
        ]);
        assert!(
            matches!(classify(&psx(), &f.archive()), Err(UnpackError::Unsafe(_))),
            "{order:?}"
        );
    }
    // deeper, with folders already known (each folder walked once)
    for order in [
        ["Game/Disc.bin/x.bin", "Game/Other/y.bin", "game/disc.bin"],
        ["Game/Disc.bin", "Game/Other/y.bin", "Game/Disc.bin/x.bin"],
        ["Game.bin/Other/y.bin", "Game.bin", "Game.bin/Disc/x.bin"],
    ] {
        f.write_zip(&[
            ZipMember::file("Game.cue", b"c"),
            ZipMember::file(order[0], b"1"),
            ZipMember::file(order[1], b"2"),
            ZipMember::file(order[2], b"3"),
        ]);
        assert!(
            matches!(classify(&psx(), &f.archive()), Err(UnpackError::Unsafe(_))),
            "{order:?}"
        );
    }
    // a folder entry next to its files is fine
    f.write_zip(&[
        ZipMember::file("Game/", b""),
        ZipMember::file("Game/Game.cue", b"c"),
        ZipMember::file("Game/Game.bin", b"b"),
    ]);
    assert_eq!(f.plan().entry, "Game/Game.cue");
}

#[test]
fn compression_methods_main_cannot_read_are_refused() {
    let f = Fixture::new();
    let mut bytes = build(&[
        ZipMember::stored("Game.cue", b"c"),
        ZipMember::stored("Game.bin", b"b"),
    ]);
    // Deflate64 (9) in the local and central headers
    for sig in [[0x50, 0x4b, 0x03, 0x04], [0x50, 0x4b, 0x01, 0x02]] {
        let at: Vec<usize> = bytes
            .windows(4)
            .enumerate()
            .filter(|(_, w)| *w == sig)
            .map(|(i, _)| i)
            .collect();
        for i in at {
            let off = if sig[2] == 3 { 8 } else { 10 };
            bytes[i + off] = 9;
        }
    }
    fs::write(f.archive(), bytes).unwrap();
    assert!(matches!(
        classify(&psx(), &f.archive()),
        Err(UnpackError::Unsupported(_))
    ));
}

#[test]
fn a_damaged_archive_is_refused() {
    let f = Fixture::new();
    fs::write(f.archive(), b"PK not a zip").unwrap();
    assert!(matches!(
        classify(&psx(), &f.archive()),
        Err(UnpackError::Corrupt(_))
    ));
}

#[test]
fn free_space_is_checked_in_clusters() {
    let f = Fixture::new();
    let plan = f.plan();
    let cluster = 128 * 1024;
    // 4 files rounded up to clusters, plus the folder, plus the margin
    let files: u64 = [CUE.len(), f.t1.len(), f.t2.len(), 16]
        .iter()
        .map(|&n| (n as u64).div_ceil(cluster) * cluster)
        .sum();
    let needed = files + cluster + SPACE_MARGIN;
    assert_eq!(space_needed(&plan, cluster), needed);
    assert!(space_fits(&plan, cluster, needed, 0).is_ok());
    assert!(matches!(
        space_fits(&plan, cluster, needed - 1, 0),
        Err(UnpackError::NoSpace { needed: n, available }) if n == needed && available == needed - 1
    ));
    // the room the gamelist rewrite needs counts
    let reserve = 3 * 1024 * 1024;
    assert!(space_fits(&plan, cluster, needed + reserve, reserve).is_ok());
    assert!(matches!(
        space_fits(&plan, cluster, needed + reserve - 1, reserve),
        Err(UnpackError::NoSpace { needed: n, .. }) if n == needed + reserve
    ));
    // the real file system has room for a megabyte
    assert!(check_space(&plan, 0).is_ok());
}

#[test]
fn main_splits_paths_at_the_first_zip() {
    assert_eq!(main_zip_split("/g/NES/Zelda.zip/Zelda.nes"), Some(16));
    assert_eq!(main_zip_split("/g/NES/Zelda.ZIP"), Some(16));
    assert_eq!(
        main_zip_split("/g/Foo.zip.collection/Zelda.zip/Zelda.nes"),
        Some(10)
    );
    assert_eq!(main_zip_split("/g/.zipper/Zelda.nes"), Some(7));
    assert_eq!(main_zip_split("/g/NES/Zelda.nes"), None);
    let path = "/g/NES/Zelda.zip/Zelda.nes";
    assert!(check_main_path(path, Some(16)).is_ok());
    assert!(check_main_path("/g/NES/Zelda.nes", None).is_ok());
    assert!(matches!(
        check_main_path("/g/.zipper/Zelda.nes", None),
        Err(MisterError::InvalidMgl(_))
    ));
}

#[test]
fn paths_main_would_split_elsewhere_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let rom = |name: &str| build(&[ZipMember::file(name, b"n")]);
    // a folder holding ".zip" before the archive
    let folder = dir.path().join("Foo.zip.collection");
    fs::create_dir(&folder).unwrap();
    let zip = folder.join("Zelda.zip");
    fs::write(&zip, rom("Zelda.nes")).unwrap();
    assert!(matches!(
        launch_path(&nes(), &zip),
        Err(MisterError::InvalidMgl(_))
    ));
    let plain = folder.join("Zelda.nes");
    fs::write(&plain, b"n").unwrap();
    assert!(matches!(
        launch_path(&nes(), &plain),
        Err(MisterError::InvalidMgl(_))
    ));
    // a name holding ".zip" before its extension
    let zip = dir.path().join("My.Zip.Game.zip");
    fs::write(&zip, rom("Game.nes")).unwrap();
    assert!(matches!(
        launch_path(&nes(), &zip),
        Err(MisterError::InvalidMgl(_))
    ));
    // and the plan refuses them too
    assert!(
        crate::app::mister::launcher::plan_with(
            &nes(),
            &zip,
            PathStyle::Absolute,
            &GameChoice::default(),
            None
        )
        .is_err()
    );
    // a disc whose unpacked path Main would read as a zip
    let zip = dir.path().join("My.Zip.Disc.zip");
    fs::write(
        &zip,
        build(&[
            ZipMember::file("Disc.cue", b"c"),
            ZipMember::file("Disc.bin", b"b"),
        ]),
    )
    .unwrap();
    assert!(matches!(
        classify(&psx(), &zip),
        Err(UnpackError::Unsupported(_))
    ));
    let zip = dir.path().join("Disc.zip");
    fs::write(
        &zip,
        build(&[
            ZipMember::file("Disc.zip.cue", b"c"),
            ZipMember::file("Disc.bin", b"b"),
        ]),
    )
    .unwrap();
    assert!(matches!(
        classify(&psx(), &zip),
        Err(UnpackError::Unsupported(_))
    ));
}

#[test]
fn an_empty_folder_is_not_replaced_without_noreplace() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join(".unpack-Game");
    let to = dir.path().join("Game");
    fs::create_dir(&from).unwrap();
    fs::write(from.join("Game.cue"), b"c").unwrap();
    let journal = dir.path().join("journal");
    // the fallback for file systems without RENAME_NOREPLACE
    fs::create_dir(&to).unwrap();
    assert!(matches!(
        move_into_new_folder(&from, &to, &journal, &mut |_| Ok(())),
        Err(UnpackError::Exists(_))
    ));
    assert!(from.join("Game.cue").is_file(), "nothing moved");
    assert_eq!(fs::read_dir(&to).unwrap().count(), 0, "the folder kept");
    assert!(!journal.exists(), "an existing folder is never claimed");
    // and with it
    assert!(matches!(
        rename_no_replace(&from, &to),
        Err(UnpackError::Exists(_))
    ));
    // without a folder there, the files move and the hidden one goes
    fs::remove_dir(&to).unwrap();
    move_into_new_folder(&from, &to, &journal, &mut |_| Ok(())).unwrap();
    assert_eq!(fs::read(to.join("Game.cue")).unwrap(), b"c");
    assert!(!from.exists());
}

/// Runs `f` with `RENAME_NOREPLACE` taken as missing.
fn without_noreplace<T>(f: impl FnOnce() -> T) -> T {
    NO_RENAME_NOREPLACE.with(|n| n.set(true));
    let result = panic::catch_unwind(AssertUnwindSafe(f));
    NO_RENAME_NOREPLACE.with(|n| n.set(false));
    result.unwrap_or_else(|p| panic::resume_unwind(p))
}

#[test]
fn without_noreplace_a_disc_is_unpacked_into_a_claimed_folder() {
    let f = Fixture::new();
    let plan = f.plan();
    let game = without_noreplace(|| run(&plan, &f.journal())).unwrap();
    assert_eq!(fs::read(&game).unwrap(), CUE.as_bytes());
    assert_eq!(
        fs::read(f.games().join("Game/Game (Track 1).bin")).unwrap(),
        f.t1
    );
    f.assert_untouched(&["Game"]);
    // a memory card too
    let old = f.games().join("old.sav");
    let new = f.games().join("new.sav");
    fs::write(&old, b"card").unwrap();
    fs::write(&new, b"mine").unwrap();
    assert!(matches!(
        without_noreplace(|| rename_no_replace(&old, &new)),
        Err(UnpackError::Exists(_))
    ));
    assert_eq!(fs::read(&new).unwrap(), b"mine");
    fs::remove_file(&new).unwrap();
    without_noreplace(|| rename_no_replace(&old, &new)).unwrap();
    assert_eq!(fs::read(&new).unwrap(), b"card");
    assert!(!old.exists());
}

#[test]
fn without_noreplace_a_failed_move_leaves_only_the_archive() {
    let f = Fixture::new();
    let plan = f.plan();
    // an error after part of the files moved: the claimed folder and the
    // hidden one are removed
    let result = without_noreplace(|| {
        unpack_with(
            &plan,
            &f.journal(),
            &AtomicBool::new(false),
            &mut |_, _, _| {},
            &mut |s| {
                if s == Step::Moved(1) {
                    Err(UnpackError::io("injected", io::Error::other("injected")))
                } else {
                    Ok(())
                }
            },
        )
    });
    assert!(matches!(result, Err(UnpackError::Io { .. })));
    f.assert_untouched(&[]);

    // a power loss there: the journal names both, the next start removes
    // them
    let crashed = panic::catch_unwind(AssertUnwindSafe(|| {
        without_noreplace(|| {
            let _ = unpack_with(
                &plan,
                &f.journal(),
                &AtomicBool::new(false),
                &mut |_, _, _| {},
                &mut |s| {
                    assert_ne!(s, Step::Moved(1), "power loss");
                    Ok(())
                },
            );
        });
    }));
    assert!(crashed.is_err());
    assert!(plan.dest.is_dir() && plan.temp.is_dir());
    let journal = fs::read_to_string(f.journal()).unwrap();
    assert!(
        journal.contains(&format!("claimed\t{}", plan.dest.display())),
        "{journal}"
    );
    cleanup_after_crash(&f.journal());
    f.assert_untouched(&[]);
    // and the next launch unpacks it
    let game = run(&f.plan(), &f.journal()).unwrap();
    assert_eq!(fs::read(&game).unwrap(), CUE.as_bytes());
}

// Unpacking -------------------------------------------------------------------

#[test]
fn a_cue_and_its_tracks_are_unpacked_checked_and_replace_the_zip() {
    let f = Fixture::new();
    let plan = f.plan();
    let mut seen = Vec::new();
    let game = unpack(
        &plan,
        &f.journal(),
        &AtomicBool::new(false),
        &mut |phase, done, total| {
            assert_eq!(total, plan.total);
            seen.push((phase, done));
        },
    )
    .unwrap();
    assert_eq!(game, f.games().join("Game/Game.cue"));
    assert_eq!(fs::read(&game).unwrap(), CUE.as_bytes());
    assert_eq!(
        fs::read(f.games().join("Game/Game (Track 1).bin")).unwrap(),
        f.t1
    );
    assert_eq!(
        fs::read(f.games().join("Game/Game (Track 2).bin")).unwrap(),
        f.t2
    );
    // both phases ran to the end, in order
    let last = |p| seen.iter().filter(|(q, _)| *q == p).map(|(_, d)| *d).max();
    assert_eq!(last(Phase::Extracting), Some(plan.total));
    assert_eq!(last(Phase::Verifying), Some(plan.total));
    let first_verify = seen
        .iter()
        .position(|(p, _)| *p == Phase::Verifying)
        .unwrap();
    assert!(
        seen[first_verify..]
            .iter()
            .all(|(p, _)| *p == Phase::Verifying)
    );
    // the zip stays until the caller moved the game's data
    f.assert_untouched(&["Game"]);
    remove_archive(&plan).unwrap();
    assert!(!f.archive().exists());
}

#[test]
fn a_crc_mismatch_leaves_the_archive_alone() {
    let f = Fixture::new();
    f.write_zip(&[
        ZipMember::file("Game.cue", CUE.as_bytes()),
        ZipMember::file("Game (Track 1).bin", &f.t1).crc(0x1234_5678),
    ]);
    let plan = f.plan();
    assert!(matches!(
        run(&plan, &f.journal()),
        Err(UnpackError::Corrupt(_))
    ));
    f.assert_untouched(&[]);
}

#[test]
fn a_cancel_leaves_the_archive_alone() {
    let f = Fixture::new();
    let plan = f.plan();
    // before anything, while extracting, while verifying
    for phase in [None, Some(Phase::Extracting), Some(Phase::Verifying)] {
        let cancel = AtomicBool::new(phase.is_none());
        let result = unpack(&plan, &f.journal(), &cancel, &mut |p, _, _| {
            if Some(p) == phase {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        assert!(matches!(result, Err(UnpackError::Cancelled)), "{phase:?}");
        f.assert_untouched(&[]);
    }
}

#[test]
fn an_error_at_any_step_leaves_the_archive_alone() {
    let f = Fixture::new();
    let plan = f.plan();
    let steps = [
        Step::TempCreated,
        Step::Written(0),
        Step::Written(2),
        Step::Verified,
    ];
    for step in steps {
        let result = unpack_with(
            &plan,
            &f.journal(),
            &AtomicBool::new(false),
            &mut |_, _, _| {},
            &mut |s| {
                if s == step {
                    Err(UnpackError::io("injected", io::Error::other("injected")))
                } else {
                    Ok(())
                }
            },
        );
        assert!(matches!(result, Err(UnpackError::Io { .. })), "{step:?}");
        f.assert_untouched(&[]);
    }
}

#[test]
fn a_power_loss_while_unpacking_is_cleaned_up_at_the_next_start() {
    let f = Fixture::new();
    let plan = f.plan();
    for step in [Step::TempCreated, Step::Written(1), Step::Verified] {
        let crashed = panic::catch_unwind(AssertUnwindSafe(|| {
            let _ = unpack_with(
                &plan,
                &f.journal(),
                &AtomicBool::new(false),
                &mut |_, _, _| {},
                &mut |s| {
                    assert_ne!(s, step, "power loss");
                    Ok(())
                },
            );
        }));
        assert!(crashed.is_err());
        // the hidden folder is still there, named by the journal
        assert!(plan.temp.is_dir(), "{step:?}");
        assert!(f.journal().is_file());
        cleanup_after_crash(&f.journal());
        f.assert_untouched(&[]);
    }
    // nothing to clean: nothing happens
    cleanup_after_crash(&f.journal());
}

#[test]
fn a_power_loss_after_the_rename_is_finished_by_the_next_launch() {
    let f = Fixture::new();
    let plan = f.plan();
    let crashed = panic::catch_unwind(AssertUnwindSafe(|| {
        let _ = unpack_with(
            &plan,
            &f.journal(),
            &AtomicBool::new(false),
            &mut |_, _, _| {},
            &mut |s| {
                assert_ne!(s, Step::Renamed, "power loss");
                Ok(())
            },
        );
    }));
    assert!(crashed.is_err());
    cleanup_after_crash(&f.journal());
    // the folder and the zip: the next launch checks the folder
    let again = f.plan();
    assert!(again.resume);
    let mut verified = 0;
    let game = unpack(
        &again,
        &f.journal(),
        &AtomicBool::new(false),
        &mut |p, d, _| {
            assert_eq!(p, Phase::Verifying);
            verified = d;
        },
    )
    .unwrap();
    assert_eq!(verified, again.total);
    assert_eq!(game, f.games().join("Game/Game.cue"));
    f.assert_untouched(&["Game"]);
}

#[test]
fn an_existing_folder_is_never_replaced() {
    let f = Fixture::new();
    // a folder of the game's name with other files
    fs::create_dir(f.games().join("Game")).unwrap();
    fs::write(f.games().join("Game/Game.cue"), b"mine").unwrap();
    assert!(matches!(
        classify(&psx(), &f.archive()),
        Err(UnpackError::Exists(_))
    ));
    // the same names and sizes, another content
    fs::remove_dir_all(f.games().join("Game")).unwrap();
    let plan = f.plan();
    run(&plan, &f.journal()).unwrap();
    let t2 = f.games().join("Game/Game (Track 2).bin");
    let mut data = fs::read(&t2).unwrap();
    data[10] ^= 0xff;
    fs::write(&t2, &data).unwrap();
    let again = f.plan();
    assert!(again.resume);
    assert!(matches!(
        run(&again, &f.journal()),
        Err(UnpackError::Exists(_))
    ));
    assert_eq!(fs::read(&t2).unwrap(), data, "never written");
    // a file of the game's name
    fs::remove_dir_all(f.games().join("Game")).unwrap();
    fs::write(f.games().join("Game"), b"x").unwrap();
    assert!(matches!(
        classify(&psx(), &f.archive()),
        Err(UnpackError::Exists(_))
    ));
    // a folder created while unpacking (NOREPLACE)
    fs::remove_file(f.games().join("Game")).unwrap();
    let plan = f.plan();
    let result = unpack_with(
        &plan,
        &f.journal(),
        &AtomicBool::new(false),
        &mut |_, _, _| {},
        &mut |s| {
            if s == Step::Verified {
                fs::create_dir(f.games().join("Game")).unwrap();
                fs::write(f.games().join("Game/other"), b"o").unwrap();
            }
            Ok(())
        },
    );
    assert!(matches!(result, Err(UnpackError::Exists(_))));
    assert_eq!(fs::read(f.games().join("Game/other")).unwrap(), b"o");
    assert!(!plan.temp.exists());
}

#[test]
fn a_stale_hidden_folder_is_replaced() {
    let f = Fixture::new();
    let plan = f.plan();
    fs::create_dir(&plan.temp).unwrap();
    fs::write(plan.temp.join("Game.cue"), b"half").unwrap();
    run(&plan, &f.journal()).unwrap();
    assert_eq!(
        fs::read(f.games().join("Game/Game.cue")).unwrap(),
        CUE.as_bytes()
    );
    f.assert_untouched(&["Game"]);
}

#[test]
fn the_journal_only_removes_our_folders() {
    let f = Fixture::new();
    let other = f.games().join("Keep");
    fs::create_dir(&other).unwrap();
    fs::create_dir_all(f.journal().parent().unwrap()).unwrap();
    fs::write(f.journal(), format!("{}\n", other.display())).unwrap();
    cleanup_after_crash(&f.journal());
    assert!(other.is_dir());
    assert!(!f.journal().exists());
}

#[test]
fn long_names_keep_the_hidden_folder_short() {
    let stem = "é".repeat(150);
    let temp = temp_dir_for(Path::new("/g"), &stem);
    let name = temp.file_name().unwrap().to_str().unwrap();
    assert!(name.len() <= TEMP_PREFIX.len() + TEMP_NAME_MAX);
    assert!(name.starts_with(TEMP_PREFIX));
}

// Saves -----------------------------------------------------------------------

#[test]
fn the_psx_memory_card_of_the_zip_follows_the_game() {
    let f = Fixture::new();
    let plan = f.plan();
    let saves = f.games().join("saves");
    fs::create_dir_all(saves.join("PSX")).unwrap();
    fs::write(saves.join("PSX/Game.zip.sav"), b"card").unwrap();
    assert_eq!(
        migrate_saves(&psx(), &plan, &saves),
        Some(saves.join("PSX/Game.sav"))
    );
    assert_eq!(fs::read(saves.join("PSX/Game.sav")).unwrap(), b"card");
    assert!(!saves.join("PSX/Game.zip.sav").exists());
    // an existing card is kept
    fs::write(saves.join("PSX/Game.zip.sav"), b"old").unwrap();
    assert_eq!(migrate_saves(&psx(), &plan, &saves), None);
    assert_eq!(fs::read(saves.join("PSX/Game.sav")).unwrap(), b"card");
    assert_eq!(fs::read(saves.join("PSX/Game.zip.sav")).unwrap(), b"old");
    // the Saturn names its saves after the cue: nothing to do
    fs::create_dir_all(saves.join("Saturn")).unwrap();
    fs::write(saves.join("Saturn/Game.zip.sav"), b"s").unwrap();
    let Scope::Unpack(sat) = classify(&saturn(), &f.archive()).unwrap() else {
        panic!("kept");
    };
    assert_eq!(migrate_saves(&saturn(), &sat, &saves), None);
    // an entry below a folder of the archive keeps its folder's name
    f.write_zip(&[
        ZipMember::file("Game/Game.cue", b"c"),
        ZipMember::file("Game/Game.bin", b"b"),
    ]);
    fs::write(saves.join("PSX/Game.zip.sav"), b"x").unwrap();
    assert_eq!(migrate_saves(&psx(), &f.plan(), &saves), None);
}

// Zipped cartridges -----------------------------------------------------------

#[test]
fn a_zipped_cartridge_is_launched_through_its_member() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("Zelda (USA).zip");
    fs::write(
        &zip,
        build(&[
            ZipMember::file("readme.txt", b"r"),
            ZipMember::file("roms/", b""),
            ZipMember::file("roms/Zelda (USA).nes", b"deep"),
            ZipMember::file("Zelda (USA).NES", b"n"),
        ]),
    )
    .unwrap();
    let path = launch_path(&nes(), &zip).unwrap();
    assert_eq!(path, zip.join("Zelda (USA).NES"));
    // the MGL names the member through the zip, Main's `FileIsZipped` form
    let LaunchPlan::Mgl(mgl) = nes().plan(&path, PathStyle::Absolute).unwrap() else {
        panic!("direct");
    };
    assert!(mgl.to_xml().unwrap().contains(&format!(
        "path=\"{}/Zelda (USA).zip/Zelda (USA).NES\"",
        dir.path().display()
    )));
    let plan = crate::app::mister::launcher::plan_with(
        &nes(),
        &zip,
        PathStyle::Absolute,
        &GameChoice::default(),
        None,
    )
    .unwrap();
    assert_eq!(nes().plan(&path, PathStyle::Absolute).unwrap(), plan);

    // nothing the system loads
    fs::write(&zip, build(&[ZipMember::file("readme.txt", b"r")])).unwrap();
    assert!(matches!(
        launch_path(&nes(), &zip),
        Err(MisterError::NoSlot { .. })
    ));
    // a default slot takes the first file
    let any =
        spec(r#"<system><name>x</name><mister rbf="_Console/X" type="f" index="0"/></system>"#);
    assert_eq!(launch_path(&any, &zip).unwrap(), zip.join("readme.txt"));
    // not a zip, a direct system: unchanged
    let rom = dir.path().join("Zelda.nes");
    assert_eq!(launch_path(&nes(), &rom).unwrap(), rom);
    let arcade = spec(r#"<system><name>arcade</name><mister mode="direct"/></system>"#);
    assert_eq!(launch_path(&arcade, &zip).unwrap(), zip);
}

// 7z ---------------------------------------------------------------------------

#[cfg(feature = "mister-linux-update")]
mod seven_zip {
    use std::process::{Command, Stdio};

    use super::*;

    /// `7z a <archive>` of the files of `src` (stored by name), with
    /// `args`; `false` (and a skip) without 7z.
    pub(super) fn seven_zip(src: &Path, archive: &Path, args: &[&str]) -> bool {
        let Ok(status) = Command::new("7z")
            .current_dir(src)
            .args(["a", "-bd", "-y"])
            .args(args)
            .arg(archive)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        else {
            crate::test_support::skip("7z", "7z not installed (Debian package 7zip)");
            return false;
        };
        assert!(status.success(), "7z a: {status}");
        true
    }

    fn disc(dir: &Path) -> (PathBuf, Vec<u8>) {
        let src = dir.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("Game.cue"), CUE).unwrap();
        let t1 = track(1, 600_000);
        fs::write(src.join("Game (Track 1).bin"), &t1).unwrap();
        fs::write(src.join("Game (Track 2).bin"), b"").unwrap();
        (src, t1)
    }

    #[test]
    fn a_7z_disc_is_unpacked_like_a_zip() {
        let dir = tempfile::tempdir().unwrap();
        let (src, t1) = disc(dir.path());
        let archive = dir.path().join("Game.7z");
        if !seven_zip(&src, &archive, &[]) {
            return;
        }
        assert!(may_unpack(&psx(), &archive));
        let Scope::Unpack(plan) = classify(&psx(), &archive).unwrap() else {
            panic!("kept");
        };
        assert_eq!(plan.kind, ArchiveKind::SevenZip);
        assert_eq!(plan.dest, dir.path().join("Game"));
        assert_eq!(plan.entry, "Game.cue");
        let game = run(&plan, &dir.path().join("journal")).unwrap();
        assert_eq!(fs::read(&game).unwrap(), CUE.as_bytes());
        assert_eq!(
            fs::read(dir.path().join("Game/Game (Track 1).bin")).unwrap(),
            t1
        );
        assert_eq!(
            fs::read(dir.path().join("Game/Game (Track 2).bin")).unwrap(),
            b""
        );
        assert!(!plan.temp.exists());
        remove_archive(&plan).unwrap();
        assert!(!archive.exists());
    }

    #[test]
    fn a_damaged_7z_leaves_the_archive_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (src, _) = disc(dir.path());
        let archive = dir.path().join("Game.7z");
        // stored, so a flipped byte reaches the data and its CRC-32
        if !seven_zip(&src, &archive, &["-mx0"]) {
            return;
        }
        let mut bytes = fs::read(&archive).unwrap();
        bytes[32 + 100_000] ^= 0xff;
        fs::write(&archive, &bytes).unwrap();
        let Scope::Unpack(plan) = classify(&psx(), &archive).unwrap() else {
            panic!("kept");
        };
        assert!(matches!(
            run(&plan, &dir.path().join("journal")),
            Err(UnpackError::Corrupt(_))
        ));
        assert!(!plan.temp.exists());
        assert!(!plan.dest.exists());
        assert_eq!(fs::read(&archive).unwrap(), bytes);
    }

    #[test]
    fn a_7z_link_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (src, _) = disc(dir.path());
        std::os::unix::fs::symlink("/etc/passwd", src.join("Game.sub")).unwrap();
        let archive = dir.path().join("Game.7z");
        if !seven_zip(&src, &archive, &["-snl"]) {
            return;
        }
        assert!(matches!(
            classify(&psx(), &archive),
            Err(UnpackError::Unsafe(_))
        ));
    }

    /// The methods this build does not decode (`sevenz-rust2` without its
    /// optional features) are refused from the headers, before any write.
    #[test]
    fn methods_this_build_cannot_decode_are_refused_before_writing() {
        for (args, what) in [
            (&["-m0=BZip2"][..], "BZip2"),
            (&["-m0=PPMd"][..], "PPMd"),
            (&["-m0=Deflate"][..], "Deflate"),
            (&["-psecret", "-mhe=off"][..], "encrypted"),
            (&["-psecret", "-mhe=on"][..], "encrypted"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (src, _) = disc(dir.path());
            let archive = dir.path().join("Game.7z");
            if !seven_zip(&src, &archive, args) {
                return;
            }
            match classify(&psx(), &archive) {
                Err(UnpackError::Unsupported(why)) => assert!(why.contains(what), "{why}"),
                other => panic!("{args:?}: {other:?}"),
            }
            let names: Vec<_> = fs::read_dir(dir.path())
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            assert_eq!(names.len(), 2, "{args:?}: {names:?}");
        }
    }

    /// What `sevenz-rust2` allocates from the headers is checked before it
    /// reads them: the stored header's size, and an encoded header's
    /// dictionary and decoded size.
    #[test]
    fn crafted_7z_headers_are_refused_before_decoding() {
        use super::super::sevenz::{
            HeaderError, MAX_HEADER, check_next_header, check_start_header,
        };
        let start = |size: u64| {
            let mut s = [0u8; 32];
            s[..6].copy_from_slice(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]);
            s[12..20].copy_from_slice(&5u64.to_le_bytes());
            s[20..28].copy_from_slice(&size.to_le_bytes());
            s
        };
        assert_eq!(check_start_header(&start(100)), Ok((5, 100)));
        assert_eq!(
            check_start_header(&start(MAX_HEADER + 1)),
            Err(HeaderError::TooLarge("header", MAX_HEADER + 1))
        );
        let mut zip = start(1);
        zip[..2].copy_from_slice(b"PK");
        assert!(matches!(
            check_start_header(&zip),
            Err(HeaderError::Corrupt(_))
        ));

        // an encoded header: one packed stream, one LZMA2 folder
        let encoded = |dict: u8, unpack: &[u8]| {
            let mut h = vec![
                0x17, 0x06, 0x00, 0x01, 0x09, 0x10, 0x00, 0x07, 0x0B, 0x01, 0x00, 0x01, 0x21, 0x21,
                0x01, dict, 0x0C,
            ];
            h.extend_from_slice(unpack);
            h.extend_from_slice(&[0x00, 0x00]);
            h
        };
        // a 1 MiB dictionary, 0x50 bytes decoded
        assert_eq!(check_next_header(&encoded(16, &[0x50])), Ok(()));
        // a 4 GiB dictionary
        assert_eq!(
            check_next_header(&encoded(40, &[0x50])),
            Err(HeaderError::TooLarge("dictionary", u64::from(u32::MAX)))
        );
        // 1 GiB decoded
        assert_eq!(
            check_next_header(&encoded(16, &[0xF0, 0, 0, 0, 0x40])),
            Err(HeaderError::TooLarge("header", 1 << 30))
        );
        // truncated, and counts past the end
        assert!(matches!(
            check_next_header(&encoded(16, &[0x50])[..12]),
            Err(HeaderError::Corrupt(_))
        ));
        assert!(matches!(
            check_next_header(&[0x17, 0x06, 0x00, 0xFF, 0xFF, 0xFF]),
            Err(HeaderError::Corrupt(_))
        ));
        // a plain header is left to sevenz-rust2 (bounded by its size)
        assert_eq!(check_next_header(&[0x01, 0x04]), Ok(()));

        // through classify: a header larger than the limit is refused
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("Game.7z");
        fs::write(&archive, start(1 << 30)).unwrap();
        match classify(&psx(), &archive) {
            Err(UnpackError::Unsupported(why)) => assert!(why.contains("1024 MB header"), "{why}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn large_dictionaries_are_read_from_the_headers() {
        use super::super::sevenz::{MAX_DICTIONARY, dictionary};
        // LZMA2: 24 is 16 MiB, 27 is 48 MiB, 40 is 4 GiB - 1
        assert_eq!(dictionary(&[0x21], &[24]), Some(16 << 20));
        assert_eq!(dictionary(&[0x21], &[27]), Some(48 << 20));
        assert_eq!(dictionary(&[0x21], &[40]), Some(u64::from(u32::MAX)));
        // LZMA: the size after the first byte
        assert_eq!(
            dictionary(&[3, 1, 1], &[0x5d, 0, 0, 0, 0x10]),
            Some(256 << 20)
        );
        assert_eq!(dictionary(&[0], &[]), None);
        assert!(dictionary(&[0x21], &[31]).unwrap() > MAX_DICTIONARY);
    }
}

// Archived cartridges --------------------------------------------------------

/// The name Main gives a game's save (`FileGenerateSavePath`, extension
/// replaced) and its save states (`FileGenerateSavestatePath`): the
/// loaded path's part after its last `/`, without its extension.
fn main_save_names(loaded: &Path) -> (String, String) {
    let text = loaded.to_string_lossy();
    let name = text.rsplit('/').next().unwrap();
    let stem = name.rfind('.').map_or(name, |i| &name[..i]);
    (format!("{stem}.sav"), format!("{stem}_1.ss"))
}

/// The file the MGL of `spec`'s launch of `rom` loads.
fn mgl_file(spec: &MisterSpec, rom: &Path) -> String {
    let LaunchPlan::Mgl(mgl) = crate::app::mister::launcher::plan_with(
        spec,
        rom,
        PathStyle::Absolute,
        &GameChoice::default(),
        None,
    )
    .unwrap() else {
        panic!("direct");
    };
    let xml = mgl.to_xml().unwrap();
    let start = xml.find("path=\"").unwrap() + 6;
    xml[start..start + xml[start..].find('"').unwrap()].to_owned()
}

/// MSX2: ROM cartridges loaded, hard disk images mounted (written to).
fn msx2() -> MisterSpec {
    spec(
        r#"<system><name>msx2</name>
           <mister rbf="_Computer/MSX" folder="MSX">
             <slot ext=".vhd" type="s" index="1" delay="1"/>
             <slot ext=".rom .mx2" type="f" index="3" delay="1"/>
           </mister></system>"#,
    )
}

#[test]
fn a_mounted_image_main_would_read_from_a_zip_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("Disk.zip");
    fs::write(&zip, build(&[ZipMember::file("Disk.vhd", b"v")])).unwrap();
    assert!(matches!(
        launch_path(&msx2(), &zip),
        Err(MisterError::InvalidMgl(why)) if why.contains("unzip")
    ));
    // a ROM of the same system: through the zip
    fs::write(&zip, build(&[ZipMember::file("Game.rom", b"r")])).unwrap();
    assert_eq!(launch_path(&msx2(), &zip).unwrap(), zip.join("Game.rom"));
}

/// A game of a multi-game zip (`zip_library`): the MGL names its path
/// through the zip, once the member is found as Main finds it; a member
/// gone, one Main cannot open or a mounted image is refused before Main is
/// asked; a folder named like a zip is still refused as before.
#[test]
fn a_game_of_a_multi_game_zip_goes_through_the_zip() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("Pack.zip");
    let mut bytes = build(&[
        ZipMember::file("Hand/Mario.nes", b"m"),
        ZipMember::file("Zelda.nes", b"z"),
        ZipMember::file("Disk.vhd", b"v"),
        ZipMember::file("Secret.nes", b"s"),
    ]);
    // the central record of Secret.nes: encrypted
    let at = (0..bytes.len() - 56)
        .rev()
        .find(|&i| {
            bytes[i..].starts_with(&[0x50, 0x4b, 0x01, 0x02])
                && bytes[i + 46..].starts_with(b"Secret")
        })
        .unwrap();
    bytes[at + 8] |= 1;
    fs::write(&zip, bytes).unwrap();
    let game = zip.join("Hand/Mario.nes");
    assert_eq!(launch_path(&nes(), &game).unwrap(), game);
    assert_eq!(mgl_file(&nes(), &game), game.to_string_lossy());
    // Main ignores ASCII case: so does the check
    let upper = zip.join("ZELDA.NES");
    assert_eq!(launch_path(&nes(), &upper).unwrap(), upper);
    let refused = |rom: &Path, what: &str| {
        assert!(
            matches!(
                launch_path(&nes(), rom),
                Err(MisterError::InvalidMgl(why)) if why.contains(what)
            ),
            "{}",
            rom.display()
        );
    };
    refused(&zip.join("Gone.nes"), "not in the archive");
    refused(&zip.join("Secret.nes"), "encrypted");
    assert!(matches!(
        launch_path(&msx2(), &zip.join("Disk.vhd")),
        Err(MisterError::InvalidMgl(why)) if why.contains("unzip")
    ));
    // a folder whose name holds ".zip": Main would split there
    fs::create_dir(dir.path().join("Old.zip")).unwrap();
    let file = dir.path().join("Old.zip/Game.nes");
    fs::write(&file, b"g").unwrap();
    assert!(matches!(
        launch_path(&nes(), &file),
        Err(MisterError::InvalidMgl(why)) if why.contains("rename")
    ));
}

#[cfg(feature = "mister-linux-update")]
mod seven_zip_cartridges {
    use super::seven_zip::seven_zip;
    use super::*;

    /// `<dir>/<name>` made by 7z of `files` (with `args`); `None` (and a
    /// skip) without 7z.
    fn make_7z(dir: &Path, name: &str, files: &[(&str, &[u8])], args: &[&str]) -> Option<PathBuf> {
        let src = dir.join(format!("src-{name}"));
        for (path, data) in files {
            let path = src.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        let archive = dir.join(name);
        seven_zip(&src, &archive, args).then_some(archive)
    }

    fn zelda(dir: &Path) -> Option<(PathBuf, Vec<u8>)> {
        let rom = track(7, 40_000);
        let archive = make_7z(
            dir,
            "Zelda (USA).7z",
            &[
                ("readme.txt", b"r"),
                ("roms/Zelda (USA).nes", b"deep"),
                ("Zelda (USA).NES", &rom),
            ],
            &[],
        )?;
        Some((archive, rom))
    }

    #[test]
    fn a_7z_cartridge_is_looked_into_at_launch() {
        // no I/O: a 7z of any system launched through an MGL
        assert!(may_unpack(&nes(), Path::new("/g/NES/Game.7z")));
        assert!(may_unpack(&nes(), Path::new("/g/NES/Game.7Z")));
        assert!(!may_unpack(&nes(), Path::new("/g/NES/Game.zip")));
        let arcade = spec(r#"<system><name>arcade</name><mister mode="direct"/></system>"#);
        assert!(!may_unpack(&arcade, Path::new("/g/mame/pacman.7z")));
    }

    /// The member as a zip's: the shallowest a slot lists, first by name;
    /// only it is extracted, under its own file name.
    #[test]
    fn the_member_is_chosen_as_in_a_zip() {
        let dir = tempfile::tempdir().unwrap();
        let Some((archive, rom)) = zelda(dir.path()) else {
            return;
        };
        let Scope::Ram(plan) = scope(&nes(), &archive).unwrap() else {
            panic!("not in RAM");
        };
        assert_eq!(plan.kind, ArchiveKind::SevenZip);
        assert_eq!(plan.entry, "Zelda (USA).NES");
        assert_eq!(plan.members.len(), 1);
        assert_eq!(plan.members[0].source, "Zelda (USA).NES");
        assert_eq!(plan.total, rom.len() as u64);
        // the same member a zip of the same files gives
        let zip = dir.path().join("Zelda (USA).zip");
        fs::write(
            &zip,
            build(&[
                ZipMember::file("readme.txt", b"r"),
                ZipMember::file("roms/Zelda (USA).nes", b"deep"),
                ZipMember::file("Zelda (USA).NES", &rom),
            ]),
        )
        .unwrap();
        assert_eq!(
            launch_path(&nes(), &zip).unwrap(),
            zip.join(&plan.entry),
            "zip"
        );
        // planned without extracting (the core, its save states)
        assert_eq!(
            planning_path(&nes(), &archive),
            archive.join("Zelda (USA).NES")
        );
        assert_eq!(planning_path(&nes(), &zip), zip);
        // nothing the system loads
        let none = make_7z(dir.path(), "Notes.7z", &[("readme.txt", b"r")], &[]).unwrap();
        assert!(matches!(
            scope(&nes(), &none),
            Err(UnpackError::Unsupported(_))
        ));
    }

    /// Extracted to a per-launch folder, the MGL names the extracted file;
    /// removed once the game is over, and by a start's clean-up.
    #[test]
    fn a_7z_cartridge_is_extracted_to_tmp_and_cleaned_up() {
        let dir = tempfile::tempdir().unwrap();
        let Some((archive, rom)) = zelda(dir.path()) else {
            return;
        };
        let Scope::Ram(plan) = scope(&nes(), &archive).unwrap() else {
            panic!("not in RAM");
        };
        // not extracted: the archive cannot be launched as it is
        assert!(matches!(
            launch_path(&nes(), &archive),
            Err(MisterError::InvalidMgl(_))
        ));
        let root = dir.path().join("tmp/misterstation-archives");
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        ram::check_space(&plan, &root).unwrap();
        let launch = ram::launch_dir(&root);
        let mut seen = 0;
        let game = ram::extract_to(&plan, &launch, &AtomicBool::new(false), &mut |p, d, t| {
            assert_eq!(p, Phase::Extracting);
            assert!(d <= t);
            seen += 1;
        })
        .unwrap();
        assert!(seen > 0);
        assert_eq!(game, launch.join("Zelda (USA).NES"));
        assert_eq!(fs::read(&game).unwrap(), rom);
        // only the member
        assert_eq!(fs::read_dir(&launch).unwrap().count(), 1);
        ram::register(&archive, &launch, &game);
        assert_eq!(launch_path(&nes(), &archive).unwrap(), game);
        assert_eq!(mgl_file(&nes(), &archive), game.to_string_lossy());
        // another archive is not this launch's
        assert!(ram::entry_for(&dir.path().join("Other.7z")).is_none());
        // the archive is untouched
        assert!(archive.exists());

        // the game is over: removed, the archive refused again
        ram::release();
        assert!(!launch.exists());
        assert!(launch_path(&nes(), &archive).is_err());

        // what a crash left is removed at start
        let stale = ram::launch_dir(&root);
        ram::extract_to(&plan, &stale, &AtomicBool::new(false), &mut |_, _, _| {}).unwrap();
        ram::register(&archive, &stale, &stale.join("Zelda (USA).NES"));
        ram::clean(&root);
        assert!(!root.exists());
        assert!(ram::entry_for(&archive).is_none());
        // a cancel leaves nothing
        let cancelled = ram::launch_dir(&root);
        assert!(matches!(
            ram::extract_to(&plan, &cancelled, &AtomicBool::new(true), &mut |_, _, _| {}),
            Err(UnpackError::Cancelled)
        ));
        assert!(!cancelled.exists());
        // the per-launch folders never go through a link
        ram::clean(&root);
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &root).unwrap();
        assert!(matches!(
            ram::extract_to(
                &plan,
                &ram::launch_dir(&root),
                &AtomicBool::new(false),
                &mut |_, _, _| {}
            ),
            Err(UnpackError::Unsafe(_))
        ));
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
        ram::clean(&root);
        assert!(fs::symlink_metadata(&root).is_err());
        assert!(elsewhere.exists(), "the link removed, not followed");

        // the root is private (0700); one others can write to is made again
        use std::os::unix::fs::PermissionsExt;
        let launch = ram::launch_dir(&root);
        ram::extract_to(&plan, &launch, &AtomicBool::new(false), &mut |_, _, _| {}).unwrap();
        assert_eq!(
            fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o700
        );
        fs::set_permissions(&root, fs::Permissions::from_mode(0o777)).unwrap();
        let planted = root.join("planted");
        fs::write(&planted, "").unwrap();
        let launch = ram::launch_dir(&root);
        ram::extract_to(&plan, &launch, &AtomicBool::new(false), &mut |_, _, _| {}).unwrap();
        assert_eq!(
            fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert!(!planted.exists(), "the folder was made again");
        assert!(launch.join("Zelda (USA).NES").exists());
        ram::clean(&root);
    }

    /// Main names saves and states after the loaded file's name: the
    /// extracted cartridge gives the names of the same game zipped (Main's
    /// zip path), as a plain file, and unpacked in place.
    #[test]
    fn saves_keep_the_names_of_the_zip_and_the_plain_file() {
        let dir = tempfile::tempdir().unwrap();
        let Some((archive, rom)) = zelda(dir.path()) else {
            return;
        };
        let zip = dir.path().join("Zelda (USA).zip");
        fs::write(&zip, build(&[ZipMember::file("Zelda (USA).NES", &rom)])).unwrap();
        let from_zip = main_save_names(Path::new(&mgl_file(&nes(), &zip)));
        let plain = dir.path().join("Zelda (USA).NES");
        let from_plain = main_save_names(Path::new(&mgl_file(&nes(), &plain)));
        assert_eq!(
            from_zip,
            ("Zelda (USA).sav".to_owned(), "Zelda (USA)_1.ss".to_owned())
        );
        assert_eq!(from_plain, from_zip);

        let Scope::Ram(plan) = scope(&nes(), &archive).unwrap() else {
            panic!("not in RAM");
        };
        let root = dir.path().join("tmp/misterstation-archives");
        let launch = ram::launch_dir(&root);
        let game =
            ram::extract_to(&plan, &launch, &AtomicBool::new(false), &mut |_, _, _| {}).unwrap();
        ram::register(&archive, &launch, &game);
        assert_eq!(
            main_save_names(Path::new(&mgl_file(&nes(), &archive))),
            from_zip
        );
        ram::release();

        // over the limit: unpacked in place, then a plain cartridge file
        let Scope::Unpack(plan) = classify_with(&nes(), &archive, 0).unwrap() else {
            panic!("not unpacked");
        };
        let game = run(&plan, &dir.path().join("journal")).unwrap();
        assert_eq!(game, dir.path().join("Zelda (USA)/Zelda (USA).NES"));
        assert_eq!(launch_path(&nes(), &game).unwrap(), game);
        assert_eq!(
            main_save_names(Path::new(&mgl_file(&nes(), &game))),
            from_zip
        );
    }

    /// At most the limit: in RAM, the archive kept; one byte more: the
    /// whole archive unpacked in place, checked, then the archive removed.
    #[test]
    fn the_limit_decides_between_ram_and_an_unpack_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let Some((archive, rom)) = zelda(dir.path()) else {
            return;
        };
        let size = rom.len() as u64;
        assert!(matches!(
            classify_with(&nes(), &archive, size).unwrap(),
            Scope::Ram(_)
        ));
        let Scope::Unpack(plan) = classify_with(&nes(), &archive, size - 1).unwrap() else {
            panic!("not unpacked");
        };
        assert_eq!(plan.dest, dir.path().join("Zelda (USA)"));
        assert_eq!(plan.entry, "Zelda (USA).NES");
        // every file of the archive, in its layout
        assert_eq!(plan.members.iter().filter(|m| !m.dir).count(), 3);
        let game = run(&plan, &dir.path().join("journal")).unwrap();
        assert_eq!(fs::read(&game).unwrap(), rom);
        assert_eq!(
            fs::read(dir.path().join("Zelda (USA)/roms/Zelda (USA).nes")).unwrap(),
            b"deep"
        );
        remove_archive(&plan).unwrap();
        assert!(!archive.exists());
        // the shipped limit holds the largest cartridges (N64: 64 MiB)
        assert_eq!(ram::LIMIT, 64 * 1024 * 1024);
    }

    /// A disk image the core mounts and writes to is unpacked in place
    /// whatever its size: its changes must last.
    #[test]
    fn a_written_image_is_unpacked_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let Some(archive) = make_7z(dir.path(), "Disk.7z", &[("Disk.vhd", b"v")], &[]) else {
            return;
        };
        let Scope::Unpack(plan) = scope(&msx2(), &archive).unwrap() else {
            panic!("not unpacked");
        };
        assert_eq!(plan.entry, "Disk.vhd");
        // a cartridge of the same system: in RAM
        let rom = archive_rom(dir.path());
        assert!(matches!(scope(&msx2(), &rom).unwrap(), Scope::Ram(_)));
    }

    fn archive_rom(dir: &Path) -> PathBuf {
        make_7z(dir, "Game.7z", &[("Game.rom", b"r")], &[]).unwrap()
    }

    /// The 7z safety rules hold for cartridges: refused codecs, links,
    /// a damaged member.
    #[test]
    fn cartridges_follow_the_7z_rules() {
        for (args, what) in [
            (&["-m0=BZip2"][..], "BZip2"),
            (&["-m0=PPMd"][..], "PPMd"),
            (&["-psecret", "-mhe=on"][..], "encrypted"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let Some(archive) = make_7z(dir.path(), "Game.7z", &[("Game.nes", b"nes")], args)
            else {
                return;
            };
            match scope(&nes(), &archive) {
                Err(UnpackError::Unsupported(why)) => assert!(why.contains(what), "{why}"),
                other => panic!("{args:?}: {other:?}"),
            }
        }
        // a damaged member (stored, a flipped byte): refused, nothing left
        let dir = tempfile::tempdir().unwrap();
        let rom = track(3, 50_000);
        let Some(archive) = make_7z(dir.path(), "Game.7z", &[("Game.nes", &rom)], &["-mx0"]) else {
            return;
        };
        let mut bytes = fs::read(&archive).unwrap();
        bytes[32 + 10_000] ^= 0xff;
        fs::write(&archive, &bytes).unwrap();
        let Scope::Ram(plan) = scope(&nes(), &archive).unwrap() else {
            panic!("not in RAM");
        };
        let launch = ram::launch_dir(&dir.path().join("ram"));
        assert!(matches!(
            ram::extract_to(&plan, &launch, &AtomicBool::new(false), &mut |_, _, _| {}),
            Err(UnpackError::Corrupt(_))
        ));
        assert!(!launch.exists());
        assert_eq!(fs::read(&archive).unwrap(), bytes);
    }
}

// Discs in RAM ----------------------------------------------------------------

/// A small zipped disc: every file of the image extracted in RAM below a
/// folder of the archive's name, the zip untouched (Main reads a zipped
/// image, but re-inflates it from its start on every backward seek).
#[test]
fn a_small_disc_is_extracted_in_ram_with_every_file() {
    let f = Fixture::new();
    assert!(may_unpack(&psx(), &f.archive()));
    let Scope::Ram(plan) = scope(&psx(), &f.archive()).unwrap() else {
        panic!("not in RAM");
    };
    assert_eq!(plan.dest, Path::new("Game"));
    assert_eq!(plan.entry, "Game.cue");
    assert_eq!(plan.members.iter().filter(|m| !m.dir).count(), 4);
    let launch = ram::launch_dir(&f.games().join("ram"));
    let game = ram::extract_to(&plan, &launch, &AtomicBool::new(false), &mut |_, _, _| {}).unwrap();
    assert_eq!(game, launch.join("Game/Game.cue"));
    assert_eq!(fs::read(&game).unwrap(), CUE.as_bytes());
    assert_eq!(
        fs::read(launch.join("Game/Game (Track 1).bin")).unwrap(),
        f.t1
    );
    assert_eq!(
        fs::read(launch.join("Game/Game (Track 2).bin")).unwrap(),
        f.t2
    );
    ram::register(&f.archive(), &launch, &game);
    assert_eq!(launch_path(&psx(), &f.archive()).unwrap(), game);
    ram::release();
    f.assert_untouched(&["ram"]);
}

/// A multi-disc archive: its total counts against the limit, and every
/// disc lands in the one folder.
#[test]
fn a_multi_disc_set_counts_as_a_whole() {
    let f = Fixture::new();
    let d1 = track(1, 30_000);
    let d2 = track(2, 30_000);
    f.write_zip(&[
        ZipMember::file("Game.m3u", b"Game (Disc 1).cue\nGame (Disc 2).cue\n"),
        ZipMember::file("Game (Disc 1).cue", b"c1"),
        ZipMember::file("Game (Disc 1).bin", &d1),
        ZipMember::file("Game (Disc 2).cue", b"c2"),
        ZipMember::file("Game (Disc 2).bin", &d2),
    ]);
    let total = 2 * 30_000 + 4 + "Game (Disc 1).cue\nGame (Disc 2).cue\n".len() as u64;
    let Scope::Ram(plan) = classify_with(&psx(), &f.archive(), total).unwrap() else {
        panic!("not in RAM");
    };
    assert_eq!(plan.total, total);
    assert_eq!(plan.entry, "Game (Disc 1).cue");
    let launch = ram::launch_dir(&f.games().join("ram"));
    ram::extract_to(&plan, &launch, &AtomicBool::new(false), &mut |_, _, _| {}).unwrap();
    let mut names: Vec<_> = fs::read_dir(launch.join("Game"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Game (Disc 1).bin",
            "Game (Disc 1).cue",
            "Game (Disc 2).bin",
            "Game (Disc 2).cue",
            "Game.m3u"
        ]
    );
    // one byte more than the limit: the whole set unpacked in place
    let Scope::Unpack(plan) = classify_with(&psx(), &f.archive(), total - 1).unwrap() else {
        panic!("not unpacked");
    };
    assert_eq!(plan.dest, f.games().join("Game"));
}

/// The PSX memory card a launch through the zip made follows the disc in
/// RAM as it does an unpack: the folder is the archive's name in both.
#[test]
fn the_memory_card_is_the_same_in_ram_and_unpacked() {
    let f = Fixture::new();
    let saves = f.games().join("saves");
    fs::create_dir_all(saves.join("PSX")).unwrap();
    fs::write(saves.join("PSX/Game.zip.sav"), b"card").unwrap();
    let Scope::Ram(plan) = scope(&psx(), &f.archive()).unwrap() else {
        panic!("not in RAM");
    };
    let launch = ram::launch_dir(&f.games().join("ram"));
    let game = ram::extract_to(&plan, &launch, &AtomicBool::new(false), &mut |_, _, _| {}).unwrap();
    let placed = ram::place(&plan, &launch);
    assert_eq!(
        migrate_saves(&psx(), &placed, &saves),
        Some(saves.join("PSX/Game.sav"))
    );
    // Main names the card after the cue's folder: `Game`, as unpacked
    assert_eq!(
        game.parent().unwrap().file_name().unwrap(),
        f.plan().dest.file_name().unwrap()
    );
}

/// An unpack in place a power loss cut after its rename is finished in
/// place, even for a small disc.
#[test]
fn an_unpacked_folder_is_finished_in_place_whatever_its_size() {
    let f = Fixture::new();
    let plan = f.plan();
    let journal = f.journal();
    run(&plan, &journal).unwrap();
    let Scope::Unpack(again) = scope(&psx(), &f.archive()).unwrap() else {
        panic!("not finished in place");
    };
    assert!(again.resume);
}

/// A small 7z disc: in RAM too, its tracks with it.
#[cfg(feature = "mister-linux-update")]
#[test]
fn a_small_7z_disc_is_extracted_in_ram() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("Game.cue"), CUE).unwrap();
    let t1 = track(1, 60_000);
    fs::write(src.join("Game (Track 1).bin"), &t1).unwrap();
    fs::write(src.join("Game (Track 2).bin"), b"").unwrap();
    let archive = dir.path().join("Game.7z");
    if !seven_zip::seven_zip(&src, &archive, &[]) {
        return;
    }
    let Scope::Ram(plan) = scope(&psx(), &archive).unwrap() else {
        panic!("not in RAM");
    };
    let launch = ram::launch_dir(&dir.path().join("ram"));
    let game = ram::extract_to(&plan, &launch, &AtomicBool::new(false), &mut |_, _, _| {}).unwrap();
    assert_eq!(game, launch.join("Game/Game.cue"));
    assert_eq!(
        fs::read(launch.join("Game/Game (Track 1).bin")).unwrap(),
        t1
    );
    assert_eq!(
        fs::read(launch.join("Game/Game (Track 2).bin")).unwrap(),
        b""
    );
    assert!(archive.exists());
}

// Gzip ------------------------------------------------------------------------

/// `data` gzipped (`level` 0: stored, so a flipped byte reaches the
/// CRC-32).
fn gzip(data: &[u8], level: u32) -> Vec<u8> {
    use flate2::write::GzEncoder;
    let mut enc = GzEncoder::new(Vec::new(), flate2::Compression::new(level));
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

/// A cartridge `Game.nes.gz`: its member named like the archive without
/// `.gz`, extracted under that name; saves and states as the zip's.
#[test]
fn a_gzip_cartridge_is_extracted_under_its_members_name() {
    let dir = tempfile::tempdir().unwrap();
    let rom = track(5, 90_000);
    let archive = dir.path().join("Zelda (USA).nes.gz");
    fs::write(&archive, gzip(&rom, 6)).unwrap();
    assert!(may_unpack(&nes(), &archive));
    assert!(may_unpack(&nes(), Path::new("/g/NES/Zelda.NES.GZ")));
    let Scope::Ram(plan) = scope(&nes(), &archive).unwrap() else {
        panic!("not in RAM");
    };
    assert_eq!(plan.kind, ArchiveKind::Gzip);
    assert_eq!(plan.entry, "Zelda (USA).nes");
    assert_eq!(plan.total, rom.len() as u64);
    assert_eq!(
        planning_path(&nes(), &archive),
        archive.join("Zelda (USA).nes")
    );
    let launch = ram::launch_dir(&dir.path().join("ram"));
    let game = ram::extract_to(&plan, &launch, &AtomicBool::new(false), &mut |_, _, _| {}).unwrap();
    assert_eq!(game, launch.join("Zelda (USA).nes"));
    assert_eq!(fs::read(&game).unwrap(), rom);
    ram::register(&archive, &launch, &game);
    let names = main_save_names(Path::new(&mgl_file(&nes(), &archive)));
    let zip = dir.path().join("Zelda (USA).zip");
    fs::write(&zip, build(&[ZipMember::file("Zelda (USA).nes", &rom)])).unwrap();
    assert_eq!(names, main_save_names(Path::new(&mgl_file(&nes(), &zip))));
    assert_eq!(names.0, "Zelda (USA).sav");
    ram::release();
    assert!(!launch.exists());
    assert!(archive.exists());
}

/// Over the limit: unpacked in place into a folder of the game's name,
/// then a plain cartridge file.
#[test]
fn a_large_gzip_is_unpacked_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let rom = track(6, 70_000);
    let archive = dir.path().join("Zelda (USA).nes.gz");
    fs::write(&archive, gzip(&rom, 9)).unwrap();
    let Scope::Unpack(plan) = classify(&nes(), &archive).unwrap() else {
        panic!("not unpacked");
    };
    assert_eq!(plan.dest, dir.path().join("Zelda (USA)"));
    let game = run(&plan, &dir.path().join("journal")).unwrap();
    assert_eq!(game, dir.path().join("Zelda (USA)/Zelda (USA).nes"));
    assert_eq!(fs::read(&game).unwrap(), rom);
    assert_eq!(launch_path(&nes(), &game).unwrap(), game);
    remove_archive(&plan).unwrap();
    assert!(!archive.exists());
}

/// A gzipped disc image: in RAM below a folder of the game's name.
#[test]
fn a_gzip_disc_image_is_extracted_in_a_folder_of_its_name() {
    let three_do = spec(
        r#"<system><name>3do</name>
           <mister rbf="_Console/3DO"><slot ext=".iso .cue .chd" type="s" index="0"/></mister>
           </system>"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("Game.iso.gz");
    fs::write(&archive, gzip(&track(1, 20_000), 6)).unwrap();
    let Scope::Ram(plan) = scope(&three_do, &archive).unwrap() else {
        panic!("not in RAM");
    };
    assert_eq!(plan.dest, Path::new("Game"));
    assert_eq!(plan.entry, "Game.iso");
}

/// The trailer's CRC-32 and size are checked, nothing larger than the
/// trailer says is written, one member only.
#[test]
fn damaged_gzips_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("Game.nes.gz");
    let rom = track(2, 30_000);
    let extract = |bytes: &[u8]| {
        fs::write(&archive, bytes).unwrap();
        let plan = match scope(&nes(), &archive)? {
            Scope::Ram(plan) => plan,
            other => panic!("{other:?}"),
        };
        let launch = ram::launch_dir(&dir.path().join("ram"));
        let result = ram::extract_to(&plan, &launch, &AtomicBool::new(false), &mut |_, _, _| {});
        if result.is_err() {
            assert!(!launch.exists(), "the launch folder is removed");
        }
        result
    };
    let good = gzip(&rom, 0);
    assert!(extract(&good).is_ok());
    // a flipped byte of the data: the CRC-32
    let mut bad = good.clone();
    bad[100] ^= 0xff;
    assert!(matches!(extract(&bad), Err(UnpackError::Corrupt(_))));
    // a trailer saying less: never more written (a member larger than the
    // copy buffer, so the size check comes before the decoder's own)
    let mut short = gzip(&track(4, 3 * 1024 * 1024), 1);
    let n = short.len();
    short[n - 4..].copy_from_slice(&1000u32.to_le_bytes());
    assert!(matches!(extract(&short), Err(UnpackError::Corrupt(why)) if why.contains("larger")));
    // two members, the last trailer giving the first one's CRC-32 and size
    let mut two = good.clone();
    two.extend_from_slice(&gzip(b"more", 6));
    let m = two.len();
    two[m - 8..].copy_from_slice(&good[good.len() - 8..]);
    assert!(matches!(
        extract(&two),
        Err(UnpackError::Unsupported(why)) if why.contains("several")
    ));
    // not a gzip; flags this reader does not know
    assert!(matches!(
        extract(b"PK\x03\x04 not a gzip at all"),
        Err(UnpackError::Corrupt(_))
    ));
    let mut flags = good;
    flags[3] |= 0x80;
    assert!(matches!(extract(&flags), Err(UnpackError::Unsupported(_))));
}

/// Names whose last characters are not ASCII (found by the gamelist fuzz
/// target: a folder of a gamelist's path stopped the start-up).
#[test]
fn names_ending_in_any_character_are_not_archives() {
    for name in ["ゼルダの伝説", "Pokémon é", "a\u{fffd}end"] {
        assert_eq!(archive_kind(Path::new(name)), None, "{name}");
        assert!(!is_zip(Path::new(name)), "{name}");
    }
    assert!(is_zip(Path::new("ゼルダ.zip")));
}
