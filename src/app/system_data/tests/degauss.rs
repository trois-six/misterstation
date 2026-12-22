//! MiSTerStation (Degauss parity): multi-game zips as folders
//! (`mister::zip_library`) and arcade games without ROMs hidden
//! (`mister::arcade_roms`) in the scan, and the library index keeping
//! what they read.

use super::*;
use crate::app::library_index::{self, TestEnable};
use crate::app::mister::game_drives::{Layout, set_test_layout};
use crate::core::utils::zip::test_zip::{Member, build};

/// One MiSTer system in `es_systems.cfg`, from its `<system>` body.
fn mister_systems(env: &Env, body: &str) -> Vec<SystemNode> {
    let cfg = format!("{}/es_systems.cfg", env.home);
    fs::write(
        &cfg,
        format!("<systemList><system>{body}</system></systemList>"),
    )
    .unwrap();
    read_config(&cfg).unwrap()
}

/// A Master System launched through MGLs, listing zips.
fn sms(env: &Env) -> Vec<SystemNode> {
    mister_systems(
        env,
        &format!(
            "<name>mastersystem</name><path>{}</path>\
             <extension>.sms .SMS .gg .GG .zip .ZIP</extension><command>mister</command>\
             <platform>mastersystem</platform>\
             <mister rbf=\"_Console/SMS\" folder=\"SMS\">\
             <slot ext=\".sms\" type=\"f\" index=\"1\" delay=\"1\"/>\
             <slot ext=\".gg\" type=\"f\" index=\"2\" delay=\"1\"/></mister>",
            env.root
        ),
    )
}

fn write_zip(env: &Env, rel: &str, members: &[Member<'_>]) {
    let p = env.path(rel);
    fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap();
    fs::write(p, build(members)).unwrap();
}

/// The tree under `folder`: `type path` lines, children in order.
fn tree(folder: &FileData) -> Vec<String> {
    fn walk(folder: &FileData, root: &str, out: &mut Vec<String>) {
        let mut children = folder.get_children().to_vec();
        children.sort_by(|a, b| a.get_path().cmp(b.get_path()));
        for child in children {
            out.push(format!(
                "{:?} {}",
                child.get_type(),
                &child.get_path()[root.len() + 1..]
            ));
            walk(&child, root, out);
        }
    }
    let mut out = Vec::new();
    walk(folder, folder.get_path(), &mut out);
    out
}

fn sms_library(env: &Env) {
    write_zip(
        env,
        "Pack.zip",
        &[
            Member::file("Alex Kidd.sms", b"a"),
            Member::file("readme.txt", b"r"),
            Member::file("Hand/Columns.gg", b"c"),
            Member::file("Hand/Columns.GG", b"d"),
            Member::file("Hand/Sonic.gg", b"s"),
        ],
    );
    write_zip(
        env,
        "Single.zip",
        &[
            Member::file("Wonder Boy.sms", b"w"),
            Member::file("x.txt", b"x"),
        ],
    );
    env.write("Broken.zip", "not a zip");
    env.touch("Plain.sms");
}

/// The owner's decisions of 2026-12-14 and 2026-12-22 (Degauss): with
/// SHOW MULTI-GAME ZIPS AS FOLDERS on, a zip holding several games is a
/// folder of them, a zip holding one is listed as that game (by its path
/// in the zip), and one that cannot be read stays a game (ES's rule for a
/// listed extension); off, nothing is opened.
#[test]
fn multi_game_zips_are_folders() {
    let env = setup();
    sms_library(&env);
    env.write(
        "gamelist.xml",
        "<gameList>\
         <game><path>./Pack.zip/Alex Kidd.sms</path><name>Alex from the gamelist</name></game>\
         <game><path>./Pack.zip/Gone.sms</path><name>Not in the zip</name></game>\
         <folder><path>./Pack.zip</path><name>My pack</name></folder>\
         </gameList>",
    );
    let systems = sms(&env);

    settings::set_bool("MiSTerZipFolders", false);
    let sys = SystemData::load_system(&systems[0]).unwrap();
    assert_eq!(
        tree(sys.get_root_folder()),
        [
            "Game Broken.zip",
            "Game Pack.zip",
            "Game Plain.sms",
            "Game Single.zip"
        ]
    );
    with_system_vector(Vec::clear);

    settings::set_bool("MiSTerZipFolders", true);
    let sys = SystemData::load_system(&systems[0]).unwrap();
    let root = sys.get_root_folder();
    assert_eq!(
        tree(root),
        [
            "Game Broken.zip",
            "Folder Pack.zip",
            "Game Pack.zip/Alex Kidd.sms",
            "Folder Pack.zip/Hand",
            "Game Pack.zip/Hand/Sonic.gg",
            "Game Plain.sms",
            "Game Single.zip/Wonder Boy.sms"
        ]
    );
    let pack = root.get_children_by_filename()["Pack.zip"].clone();
    assert!(pack.is_listed());
    assert_eq!(pack.metadata.borrow().get("name"), "My pack");
    let alex = pack.get_children_by_filename()["Alex Kidd.sms"].clone();
    assert!(alex.is_listed());
    assert_eq!(alex.metadata.borrow().get("name"), "Alex from the gamelist");
    assert_eq!(sys.get_game_count(), 5);
    settings::set_bool("MiSTerZipFolders", false);
    with_system_vector(Vec::clear);
}

/// The owner's decision of 2026-12-22 (Degauss): the game of a zip
/// holding one is listed in the zip's folder, keyed by its path in it (two
/// zips holding a member of the same name are two games); the zip's
/// gamelist entry is its own while it has none (in memory: the entry
/// stays the zip's, nothing is written), its own entry wins, and a
/// change is written to its own entry. Off, the zips are listed again
/// with their entries.
#[test]
fn a_one_game_zip_lists_its_game() {
    let env = setup();
    write_zip(&env, "A.zip", &[Member::file("game.sms", b"a")]);
    write_zip(
        &env,
        "B.zip",
        &[
            Member::file("game.sms", b"b"),
            Member::file("readme.txt", b"r"),
        ],
    );
    write_zip(&env, "Sub/C.zip", &[Member::file("In/game.sms", b"c")]);
    let gamelist = "<gameList>\
         <game><path>./A.zip</path><name>A from the zip</name><favorite>true</favorite></game>\
         <game><path>./B.zip</path><name>B from the zip</name></game>\
         <game><path>./B.zip/game.sms</path><name>B of its own</name></game>\
         <game><path>./Sub/C.zip/In/game.sms</path><name>C of its own</name></game>\
         </gameList>";
    env.write("gamelist.xml", gamelist);
    let systems = sms(&env);

    settings::set_bool("MiSTerZipFolders", true);
    let sys = SystemData::load_system(&systems[0]).unwrap();
    let root = sys.get_root_folder();
    assert_eq!(
        tree(root),
        [
            "Game A.zip/game.sms",
            "Game B.zip/game.sms",
            "Folder Sub",
            "Game Sub/C.zip/In/game.sms"
        ]
    );
    let a = root.get_children_by_filename()["A.zip/game.sms"].clone();
    assert!(a.is_listed());
    assert_eq!(a.lone_zip_archive(), Some(env.path("A.zip").as_str()));
    assert_eq!(a.metadata.borrow().get("name"), "A from the zip");
    assert_eq!(a.metadata.borrow().get("favorite"), "true");
    assert!(!a.metadata.borrow().was_changed());
    let b = crate::app::gamelist::find_file(&sys, &env.path("B.zip/game.sms")).unwrap();
    assert_eq!(b.metadata.borrow().get("name"), "B of its own");
    let c = crate::app::gamelist::find_file(&sys, &env.path("Sub/C.zip/In/game.sms")).unwrap();
    assert_eq!(c.metadata.borrow().get("name"), "C of its own");
    assert!(crate::app::gamelist::find_file(&sys, &env.path("A.zip")).is_none());

    // nothing changed: nothing written; a change goes to the game's own
    // entry, the zip's stays
    update_gamelist(&sys);
    wait_for_gamelist_writes();
    assert_eq!(
        fs::read_to_string(env.path("gamelist.xml")).unwrap(),
        gamelist
    );
    a.metadata.borrow_mut().set("playcount", "1");
    update_gamelist(&sys);
    wait_for_gamelist_writes();
    let written = fs::read_to_string(env.path("gamelist.xml")).unwrap();
    assert!(written.contains("<path>./A.zip</path>"), "{written}");
    assert!(
        written.contains("<path>./A.zip/game.sms</path>"),
        "{written}"
    );
    assert_eq!(written.matches("A from the zip").count(), 2, "{written}");
    with_system_vector(Vec::clear);

    // the game's own entry now: the same metadata
    let sys = SystemData::load_system(&systems[0]).unwrap();
    let a = sys.get_root_folder().get_children_by_filename()["A.zip/game.sms"].clone();
    assert_eq!(a.metadata.borrow().get("playcount"), "1");
    with_system_vector(Vec::clear);

    // off: the zips with their entries
    settings::set_bool("MiSTerZipFolders", false);
    let sys = SystemData::load_system(&systems[0]).unwrap();
    let root = sys.get_root_folder();
    assert_eq!(
        tree(root),
        ["Game A.zip", "Game B.zip", "Folder Sub", "Game Sub/C.zip"]
    );
    let a = root.get_children_by_filename()["A.zip"].clone();
    assert_eq!(a.metadata.borrow().get("name"), "A from the zip");
    assert_ne!(a.metadata.borrow().get("playcount"), "1");
    let b = root.get_children_by_filename()["B.zip"].clone();
    assert_eq!(b.metadata.borrow().get("name"), "B from the zip");
    with_system_vector(Vec::clear);
}

/// UPDATE GAMELISTS' packing keeps the entries of games inside a zip that
/// exists (no `stat` finds them); cleaning the gamelist keeps the entry of
/// a zip listed as its game, and those of a zip's games while it is
/// listed whole.
#[test]
fn gamelist_tools_keep_the_entries_of_zips() {
    let env = setup();
    write_zip(&env, "A.zip", &[Member::file("game.sms", b"a")]);
    env.write(
        "gamelist.xml",
        "<gameList>\
         <game><path>./A.zip</path><name>A from the zip</name></game>\
         <game><path>./A.zip/game.sms</path><name>A of its own</name></game>\
         <game><path>./Gone.zip/game.sms</path><name>Gone</name></game>\
         </gameList>",
    );
    let systems = sms(&env);
    for on in [true, false] {
        settings::set_bool("MiSTerZipFolders", on);
        let sys = SystemData::load_system(&systems[0]).unwrap();
        crate::app::gamelist::pack_gamelist(&sys);
        crate::app::gamelist::cleanup_gamelist(&sys);
        let written = fs::read_to_string(env.path("gamelist.xml")).unwrap();
        assert!(written.contains("<path>./A.zip</path>"), "{on}: {written}");
        assert!(
            written.contains("<path>./A.zip/game.sms</path>"),
            "{on}: {written}"
        );
        assert!(!written.contains("Gone"), "{on}: {written}");
        with_system_vector(Vec::clear);
    }
    settings::set_bool("MiSTerZipFolders", false);
}

/// ES's folder depth limit applies inside a zip: the games past it are
/// left out (a zip left with one is listed as that game).
#[test]
fn zips_follow_the_scan_depth() {
    let env = setup();
    write_zip(
        &env,
        "Sub/Pack.zip",
        &[Member::file("A.sms", b"a"), Member::file("In/B.sms", b"b")],
    );
    let systems = sms(&env);
    settings::set_bool("MiSTerZipFolders", true);
    settings::set_int("IndexDirectoryDepth", 2);
    let sys = SystemData::load_system(&systems[0]).unwrap();
    // `Sub` at depth 1, the zip at 2: its folder `In` is past the limit,
    // `A.sms` is its one game
    assert_eq!(
        tree(sys.get_root_folder()),
        ["Folder Sub", "Game Sub/Pack.zip/A.sms"]
    );
    with_system_vector(Vec::clear);
    settings::set_int("IndexDirectoryDepth", 3);
    let sys = SystemData::load_system(&systems[0]).unwrap();
    assert_eq!(
        tree(sys.get_root_folder()),
        [
            "Folder Sub",
            "Folder Sub/Pack.zip",
            "Game Sub/Pack.zip/A.sms",
            "Folder Sub/Pack.zip/In",
            "Game Sub/Pack.zip/In/B.sms"
        ]
    );
    settings::set_int("IndexDirectoryDepth", 0);
    settings::set_bool("MiSTerZipFolders", false);
    with_system_vector(Vec::clear);
}

/// The Neo Geo: a zip its catalogue names is a ROM set, never opened; one
/// it does not name holding `.neo` games is a folder of them, or the one
/// game by its path in the zip; one holding none is not listed.
#[test]
fn neogeo_zips_the_catalogue_does_not_name() {
    let env = setup();
    env.write(
        "romsets.xml",
        r#"<romsets><romset name="mslug" altname="Metal Slug"/></romsets>"#,
    );
    env.write("mslug.zip", "a set, not read");
    write_zip(
        &env,
        "Homebrew.zip",
        &[Member::file("One.neo", b"1"), Member::file("Two.neo", b"2")],
    );
    write_zip(&env, "Lone.zip", &[Member::file("Only.neo", b"1")]);
    write_zip(&env, "Bios.zip", &[Member::file("sp-s2.sp1", b"1")]);
    let systems = neogeo_romsets_system(&env);
    settings::set_bool("MiSTerZipFolders", true);
    let sys = SystemData::load_system(&systems[0]).unwrap();
    assert_eq!(
        tree(sys.get_root_folder()),
        [
            "Folder Homebrew.zip",
            "Game Homebrew.zip/One.neo",
            "Game Homebrew.zip/Two.neo",
            "Game Lone.zip/Only.neo",
            "Game mslug.zip"
        ]
    );
    settings::set_bool("MiSTerZipFolders", false);
    with_system_vector(Vec::clear);
}

/// Degauss's Hide Arcade Games with Missing ROMs: with HIDE ARCADE GAMES
/// WITHOUT ROMS on, an MRA at the top whose ROM zip is in none of Main's
/// places is left out; the sub-folders' MRAs and the MRAs holding their
/// ROMs stay.
#[test]
fn arcade_games_without_roms_are_hidden() {
    let env = setup();
    let card = tempfile::tempdir().unwrap();
    let layout = Layout::under(card.path());
    fs::create_dir_all(layout.fat.join("games/mame")).unwrap();
    fs::write(layout.fat.join("games/mame/present.zip"), "").unwrap();
    set_test_layout(Some(layout));
    let mra = |zip: &str| {
        format!(
            r#"<misterromdescription><rom index="0" zip="{zip}"><part name="a"/></rom></misterromdescription>"#
        )
    };
    env.write("Present.mra", &mra("present.zip"));
    env.write("Missing.mra", &mra("missing.zip"));
    env.write(
        "Embedded.mra",
        "<misterromdescription><rom index=\"0\"><part>00</part></rom></misterromdescription>",
    );
    env.write("_Alternatives/Missing (alt).mra", &mra("missing.zip"));
    let systems = mister_systems(
        &env,
        &format!(
            "<name>arcade</name><path>{}</path><extension>.mra .MRA .mgl .MGL</extension>\
             <command>mister</command><platform>arcade</platform>\
             <mister mode=\"direct\" folder=\"_Arcade\"/>",
            env.root
        ),
    );
    let all = [
        "Game Embedded.mra",
        "Game Missing.mra",
        "Game Present.mra",
        "Folder _Alternatives",
        "Game _Alternatives/Missing (alt).mra",
    ];
    settings::set_bool("MiSTerHideArcadeWithoutRoms", false);
    let sys = SystemData::load_system(&systems[0]).unwrap();
    assert_eq!(tree(sys.get_root_folder()), all);
    with_system_vector(Vec::clear);

    settings::set_bool("MiSTerHideArcadeWithoutRoms", true);
    let sys = SystemData::load_system(&systems[0]).unwrap();
    let shown: Vec<&str> = all
        .iter()
        .copied()
        .filter(|l| *l != "Game Missing.mra")
        .collect();
    assert_eq!(tree(sys.get_root_folder()), shown);
    settings::set_bool("MiSTerHideArcadeWithoutRoms", false);
    set_test_layout(None);
    with_system_vector(Vec::clear);
}

/// A system whose scan read zips gets an index without a gamelist (the
/// zips are not opened again while it is valid); a zip added makes it
/// stale, and so does the setting; the index gives what the scan gives.
#[test]
fn the_index_keeps_what_the_zips_gave() {
    let env = setup();
    let _on = TestEnable::new();
    settings::set_string("SaveGamelistsMode", "never");
    sms_library(&env);
    let systems = sms(&env);
    let load = |systems: &[SystemNode]| {
        crate::core::utils::file_system_util::reset_exists_cache();
        ThreadedLoader::start(systems.to_vec(), ThreadPool::with_threads(1)).finish(false);
        library_index::after_load(systems);
        let state = tree(system_vector()[0].get_root_folder());
        SystemData::delete_systems();
        let mut queued = library_index::queued();
        queued.sort();
        (state, queued)
    };

    // off: no zip read, no index (no gamelist)
    settings::set_bool("MiSTerZipFolders", false);
    let (_, queued) = load(&systems);
    assert!(queued.is_empty());

    settings::set_bool("MiSTerZipFolders", true);
    let (scanned, queued) = load(&systems);
    assert_eq!(queued, ["mastersystem"]);
    library_index::run_queued_now();
    // from the index: the same, even with a zip's content changed (a
    // rebuild reads it again, as in Degauss)
    write_zip(
        &env,
        "Single.zip",
        &[Member::file("A.sms", b"a"), Member::file("B.sms", b"b")],
    );
    let (indexed, queued) = load(&systems);
    assert!(queued.is_empty());
    assert_eq!(indexed, scanned);

    // a zip added: scanned again (the new content of Single.zip too)
    write_zip(
        &env,
        "New.zip",
        &[Member::file("C.sms", b"c"), Member::file("D.sms", b"d")],
    );
    let (rescanned, queued) = load(&systems);
    assert_eq!(queued, ["mastersystem"]);
    assert!(rescanned.contains(&"Folder New.zip".to_owned()));
    assert!(rescanned.contains(&"Folder Single.zip".to_owned()));
    library_index::run_queued_now();
    assert_eq!(load(&systems), (rescanned, Vec::new()));

    // the setting changed: stale
    settings::set_bool("MiSTerZipFolders", false);
    let (_, queued) = load(&systems);
    assert_eq!(queued, ["mastersystem"]);
    with_system_vector(Vec::clear);
}
