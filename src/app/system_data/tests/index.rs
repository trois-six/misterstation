//! The library index against the scan (`app::library_index`): on the same
//! library, a loading from a valid index gives what the scan gives (every
//! system, every file's type, path, metadata, changed flag and scan flag,
//! in order, and the log), and a change to any input the scan read makes
//! the index stale; a damaged index is never trusted.

use super::*;
use crate::app::library_index::{self, TestEnable};

/// What a loading gave, completely: each system, its root, then every
/// file of its tree in order with its whole metadata (changed flag
/// included) and whether the scan listed it.
fn full_state() -> Vec<String> {
    fn walk(folder: &FileData, out: &mut Vec<String>) {
        for child in folder.get_children().iter() {
            out.push(format!(
                "  {:?} {} listed={} {:?}",
                child.get_type(),
                child.get_path(),
                child.is_listed(),
                child.metadata.borrow()
            ));
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    for system in system_vector() {
        let root = system.get_root_folder();
        out.push(format!(
            "{} ({}) {:?} {}",
            system.get_name(),
            system.get_full_name(),
            root.metadata.borrow(),
            root.get_sort_description()
        ));
        walk(root, &mut out);
    }
    out
}

/// The log lines written since `before` (without their time), the lines
/// of the arcade databases' reading left out: read once per process, the
/// index does not read them (a deliberate difference), the index's own
/// debug lines, and what a Wi-Fi scan another test left running logs from
/// its thread.
fn log_since(before: usize) -> Vec<String> {
    crate::core::log::flush();
    let text = fs::read_to_string(crate::core::log::get_log_path()).unwrap();
    text.lines()
        .skip(before)
        .map(|l| l.get(16..).unwrap_or(l).to_owned())
        .filter(|l| {
            ![
                "mamenames",
                "mamebioses",
                "mamedevices",
                "arcaderoms",
                "gamesdb",
                "Library index: ",
                "MiSTer: Wi-Fi scan failed",
            ]
            .iter()
            .any(|db| l.contains(db))
        })
        .collect()
}

fn log_len() -> usize {
    crate::core::log::flush();
    fs::read_to_string(crate::core::log::get_log_path()).map_or(0, |t| t.lines().count())
}

/// Loads `systems` as `loadConfig` does (the loader pool with `workers`,
/// then the index's bookkeeping), as a new process would (ES's `exists`
/// cache and the arcade names empty): the state and the log, the systems
/// then deleted.
fn load(systems: &[SystemNode], workers: usize) -> (Vec<String>, Vec<String>) {
    crate::core::utils::file_system_util::reset_exists_cache();
    crate::core::mame_names::deinit();
    crate::app::gamelist::forget_recovery_state();
    let before = log_len();
    ThreadedLoader::start(systems.to_vec(), ThreadPool::with_threads(workers)).finish(false);
    library_index::after_load(systems);
    let state = full_state();
    let log = log_since(before);
    SystemData::delete_systems();
    (state, log)
}

/// Loads `systems` by their scan (the index off) and from the index as it
/// is: both must give the same; returns the systems the second loading
/// queued (scanned: their index missing or stale), sorted.
fn same_as_scan(systems: &[SystemNode], workers: usize) -> Vec<String> {
    settings::set_bool("LibraryIndex", false);
    let (scan_state, scan_log) = load(systems, workers);
    settings::set_bool("LibraryIndex", true);
    let (state, log) = load(systems, workers);
    // (the first difference, not the whole state)
    let differ = |a: &[String], b: &[String]| {
        let i = a
            .iter()
            .zip(b)
            .position(|(x, y)| x != y)
            .unwrap_or(a.len().min(b.len()));
        format!(
            "{workers} workers, at {i} of {}/{}:\n index {:?}\n scan  {:?}",
            a.len(),
            b.len(),
            a.get(i),
            b.get(i)
        )
    };
    assert!(state == scan_state, "{}", differ(&state, &scan_state));
    assert!(log == scan_log, "{}", differ(&log, &scan_log));
    let mut queued = library_index::queued();
    queued.sort();
    queued
}

/// `names`, sorted, owned.
fn sorted(names: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
    names.sort();
    names
}

/// A library exercising the scan's rules: games and folders, a gamelist
/// with ES's and Batocera's keys, entries for missing files and dot-files,
/// a broken gamelist, an empty system, an arcade system (names from the
/// databases), multi-disc sheets and recovery entries.
fn library(env: &Env) -> Vec<SystemNode> {
    let mut systems = Vec::new();

    let mut entries = String::new();
    for g in 0..30 {
        env.touch(&format!("nes/game {g}.nes"));
        if g % 3 == 0 {
            let _ = write!(
                entries,
                "<game id=\"{g}\"><path>./game {g}.nes</path><name>Game {g}</name>\
                 <desc>Text {g}</desc><rating>0.{}</rating><favorite>true</favorite>\
                 <md5>abc{g}</md5><scrap name=\"ScreenScraper\" date=\"20240101T101010\"/>\
                 <unknown>kept</unknown></game>",
                g % 10
            );
        }
    }
    env.touch("nes/sub/deep/inner.nes");
    env.touch("nes/.hidden.nes");
    env.touch("nes/notes.txt");
    env.mkdir("nes/images");
    env.touch("nes/images/game 0.png");
    entries += "<game><path>./missing.nes</path><name>Missing</name></game>\
                <game><path>./.hidden.nes</path><name>Hidden</name></game>\
                <game><path>./game 3.nes</path><playcount>4</playcount></game>\
                <folder><path>./sub</path><name>Sub</name><desc>A folder</desc></folder>\
                <folder><path>./gone</path><name>Gone</name></folder>";
    env.write(
        "nes/gamelist.xml",
        &format!("<?xml version=\"1.0\"?>\n<gameList>{entries}</gameList>\n"),
    );
    systems.push(node("nes", &env.path("nes"), ".nes"));

    env.touch("broken/a.nes");
    env.write("broken/gamelist.xml", "<gameList><game>");
    systems.push(node("broken", &env.path("broken"), ".nes"));
    systems.push(node("empty", &env.path("none"), ".nes"));

    env.touch("mame/sf2.zip");
    env.touch("mame/pacman.zip");
    env.touch("mame/neogeo.zip");
    let mut arcade = node("mame", &env.path("mame"), ".zip");
    arcade.platform = "arcade".to_owned();
    systems.push(arcade);

    env.write("psx/Game (Disc 1).cue", "FILE \"g1.bin\" BINARY\n");
    env.write("psx/Game (Disc 2).cue", "FILE \"g2.bin\" BINARY\n");
    env.write("psx/Game.m3u", "Game (Disc 1).cue\nGame (Disc 2).cue\n");
    env.touch("psx/Other.cue");
    systems.push(node("psx", &env.path("psx"), ".cue .m3u"));

    env.touch("gb/tetris.gb");
    env.touch("gb/zelda.gb");
    env.write(
        "gb/gamelist.xml",
        "<gameList><game><path>./tetris.gb</path><name>Tetris</name></game></gameList>",
    );
    systems.push(node("gb", &env.path("gb"), ".gb"));
    systems
}

fn index_files() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(library_index::folder())
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// The owner's decision of 2026-12-14: the index gives what the scan
/// gives, with one worker (ES's on two cores, sequential) or several.
#[test]
fn the_index_gives_what_the_scan_gives() {
    let env = setup();
    let _on = TestEnable::new();
    settings::set_string("SaveGamelistsMode", "never");
    crate::core::log::open();
    let systems = library(&env);
    // the systems with a gamelist (the others have no index: nothing to
    // save but a parse they do not have)
    let names = ["nes", "broken", "gb"];

    for workers in [1, 4] {
        // no index: every system scanned and queued
        let queued = same_as_scan(&systems, workers);
        assert_eq!(queued, sorted(&names), "{workers} workers");
        library_index::run_queued_now();
        assert!(library_index::queued().is_empty());
        assert_eq!(index_files(), ["broken.idx", "gb.idx", "nes.idx"]);
        // the index used for every system, the same result
        assert!(
            same_as_scan(&systems, workers).is_empty(),
            "{workers} workers"
        );
        fs::remove_dir_all(library_index::folder()).unwrap();
    }

    // the state is what the scan gives (a few checks on its content)
    let _ = load(&systems, 4);
    library_index::run_queued_now();
    let (state, log) = load(&systems, 4);
    assert!(library_index::queued().is_empty());
    assert!(state.iter().any(|l| l.contains("Game 9")), "{state:?}");
    assert!(state.iter().any(|l| l.contains("inner.nes")), "{state:?}");
    assert!(
        !state.iter().any(|l| l.contains("Game (Disc 1).cue listed")),
        "{state:?}"
    );
    assert!(log.iter().any(|l| l.contains("missing.nes")), "{log:?}");
    assert!(log.iter().any(|l| l.contains("broken")), "{log:?}");
    crate::core::log::close();
    with_system_vector(Vec::clear);
}

/// Each kind of input the scan reads makes the index stale when it
/// changes: the system is scanned (what it gives is the scan's), queued,
/// rebuilt, then used again.
#[test]
fn a_changed_input_makes_the_index_stale() {
    let env = setup();
    let _on = TestEnable::new();
    settings::set_string("SaveGamelistsMode", "never");
    crate::core::log::open();
    let mut systems = library(&env);
    same_as_scan(&systems, 2);
    library_index::run_queued_now();
    assert!(same_as_scan(&systems, 2).is_empty());

    // (`stale`: the systems whose index the change makes stale; `None`
    // for a global change, which some systems never read)
    let check = |systems: &[SystemNode], change: &str, stale: Option<&[&str]>| {
        let queued = same_as_scan(systems, 2);
        match stale {
            Some(stale) => assert_eq!(queued, sorted(stale), "{change}"),
            None => assert!(!queued.is_empty(), "{change}"),
        }
        library_index::run_queued_now();
        assert!(same_as_scan(systems, 2).is_empty(), "{change}: used again");
    };
    // (the systems with a gamelist, `psx` once it has one)
    let all = ["nes", "broken", "psx", "gb"];

    // a game added deep in a folder, a game removed
    env.touch("nes/sub/deep/new.nes");
    check(&systems, "file added", Some(&["nes"]));
    fs::remove_file(env.path("gb/zelda.gb")).unwrap();
    check(&systems, "file removed", Some(&["gb"]));
    // a folder replaced by a file of the same name
    fs::remove_dir_all(env.path("nes/sub/deep")).unwrap();
    env.touch("nes/sub/deep");
    check(&systems, "folder now a file", Some(&["nes"]));

    // a gamelist rewritten with the same size (only its time changes)
    let gamelist = fs::read_to_string(env.path("gb/gamelist.xml")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    env.write("gb/gamelist.xml", &gamelist.replace("Tetris", "Tetrix"));
    check(&systems, "gamelist edited", Some(&["gb"]));
    // a gamelist created
    env.write(
        "psx/gamelist.xml",
        "<gameList><game><path>./Other.cue</path><name>O</name></game></gameList>",
    );
    check(&systems, "gamelist created", Some(&["psx"]));

    // a multi-disc sheet's content
    env.write("psx/Game.m3u", "Game (Disc 1).cue\n");
    check(&systems, "sheet edited", Some(&["psx"]));

    // a setting the scan reads, globally and for one system
    settings::set_bool("ShowHiddenFiles", true);
    check(&systems, "ShowHiddenFiles", None);
    settings::set_string("nes.ShowHiddenFiles", "0");
    check(&systems, "nes.ShowHiddenFiles", Some(&["nes"]));

    // the system's es_systems.cfg entry
    systems[5].extension = ".gb .gbc".to_owned();
    check(&systems, "extensions", Some(&["gb"]));

    // gamelist recovery entries (journaled changes not saved yet)
    let recovery = format!("{}/.emulationstation/recovery/gb", env.home);
    fs::create_dir_all(&recovery).unwrap();
    fs::write(
        format!("{recovery}/tetris.xml"),
        format!(
            "<gameList parentHash=\"{}\"><game><path>./tetris.gb</path><name>Recovered</name>\
             </game></gameList>",
            fs::metadata(env.path("gb/gamelist.xml")).unwrap().len()
        ),
    )
    .unwrap();
    check(&systems, "recovery entry", Some(&["gb"]));
    let (state, _) = load(&systems, 2);
    assert!(state.iter().any(|l| l.contains("Recovered")), "{state:?}");

    // the reporting level (the debug lines kept)
    crate::core::log::set_reporting_level(crate::core::log::LogLevel::Debug);
    check(&systems, "log level", Some(&all));
    crate::core::log::set_reporting_level(crate::core::log::LogLevel::Info);
    check(&systems, "log level back", Some(&all));

    crate::core::log::close();
    with_system_vector(Vec::clear);
}

/// A damaged, truncated or foreign index file is never trusted and never
/// crashes: the system is scanned (the scan's result) and rebuilt.
#[test]
fn a_damaged_index_is_ignored() {
    let env = setup();
    let _on = TestEnable::new();
    settings::set_string("SaveGamelistsMode", "never");
    crate::core::log::open();
    let systems = library(&env);
    same_as_scan(&systems, 1);
    library_index::run_queued_now();
    let path = library_index::path_of("nes");
    let good = fs::read(&path).unwrap();

    let damaged: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"MSLIBIX".to_vec(),
        vec![0xAB; 4096],
        good[..good.len() / 2].to_vec(),
        good[..good.len() - 1].to_vec(),
    ];
    let flipped = [0, 9, 13, 20, good.len() / 3, good.len() - 1]
        .into_iter()
        .map(|at| {
            let mut d = good.clone();
            d[at] ^= 0x41;
            d
        });
    for (i, bytes) in damaged.into_iter().chain(flipped).enumerate() {
        fs::write(&path, &bytes).unwrap();
        // scanned, and rebuilt
        assert_eq!(same_as_scan(&systems, 1), ["nes"], "file {i}");
        library_index::run_queued_now();
        assert!(same_as_scan(&systems, 1).is_empty(), "file {i}: rebuilt");
    }

    // a payload changed with its CRC made right again (a file made to
    // pass the check): the reading refuses it or reads what it holds,
    // never panics
    for at in (16..good.len()).step_by(61) {
        let mut d = good.clone();
        d[at] ^= 0x41;
        let crc = crc32fast::hash(&d[16..]).to_le_bytes();
        d[12..16].copy_from_slice(&crc);
        fs::write(&path, &d).unwrap();
        let _ = load(&systems, 1);
    }
    // (the refused ones queued a build)
    library_index::run_queued_now();
    assert!(same_as_scan(&systems, 1).is_empty());

    // a folder in place of the file
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(same_as_scan(&systems, 1), ["nes"]);
    crate::core::log::close();
    with_system_vector(Vec::clear);
}

/// A gamelist saved by MiSTerStation queues its system: the next start
/// uses an index again, with the saved metadata; the index files of
/// systems no longer configured are removed.
#[test]
fn saves_rebuild_and_unused_files_go() {
    let env = setup();
    let _on = TestEnable::new();
    settings::set_string("SaveGamelistsMode", "never");
    crate::core::log::open();
    let systems = library(&env);
    same_as_scan(&systems, 1);
    library_index::run_queued_now();
    fs::write(format!("{}/old.idx", library_index::folder()), "x").unwrap();

    ThreadedLoader::start(systems.clone(), ThreadPool::with_threads(1)).finish(false);
    library_index::after_load(&systems);
    let gb = system_vector()
        .into_iter()
        .find(|s| s.get_name() == "gb")
        .unwrap();
    let tetris = gb.get_root_folder().get_children()[0].clone();
    tetris.metadata.borrow_mut().set("favorite", "true");
    update_gamelist(&gb);
    assert_eq!(library_index::queued(), ["gb"]);
    SystemData::delete_systems();
    library_index::run_queued_now();
    assert!(!index_files().contains(&"old.idx".to_owned()));

    assert!(same_as_scan(&systems, 1).is_empty());
    ThreadedLoader::start(systems.clone(), ThreadPool::with_threads(1)).finish(false);
    library_index::after_load(&systems);
    assert!(library_index::queued().is_empty());
    assert!(
        loaded_state()
            .iter()
            .any(|l| l.contains("tetris.gb") && l.contains("favorite=true"))
    );
    SystemData::delete_systems();
    crate::core::log::close();
    with_system_vector(Vec::clear);
}
