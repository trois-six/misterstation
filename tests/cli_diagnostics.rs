//! The command line diagnostics (`src/app/diagnostics.rs`), run as the
//! user runs them: the program with a home folder of its own. They print
//! and exit, open no display and write nothing.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

const SECRET: &str = "not-to-be-printed";

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_misterstation"))
        .arg("--home")
        .arg(home)
        .args(args)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("SDL_VIDEODRIVER", "dummy")
        .env("HOME", home)
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// Every file under `dir` with its content, folders included.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.to_string_lossy().into_owned();
            if path.is_dir() {
                found.insert(name, Vec::new());
                folders.push(path);
            } else {
                found.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    found
}

fn home(base: &Path) {
    let es = base.join(".emulationstation");
    std::fs::create_dir_all(es.join("themes/mine")).unwrap();
    let roms = base.join("roms");
    std::fs::create_dir_all(roms.join("nes")).unwrap();
    std::fs::create_dir_all(roms.join("empty")).unwrap();
    std::fs::write(roms.join("nes/Zelda.nes"), "").unwrap();
    std::fs::write(roms.join("nes/Mario.nes"), "").unwrap();
    std::fs::write(
        roms.join("nes/gamelist.xml"),
        "<gameList><game><path>./Mario.nes</path><name>Mario</name>\
         <image>./m.png</image></game></gameList>",
    )
    .unwrap();
    let system = |name: &str, path: &Path| {
        format!(
            "<system><name>{name}</name><fullname>The {name}</fullname>\
             <path>{}</path><extension>.nes</extension>\
             <command>play %ROM%</command><platform>nes</platform></system>",
            path.display()
        )
    };
    std::fs::write(
        es.join("es_systems.cfg"),
        format!(
            "<systemList>{}{}{}</systemList>",
            system("nes", &roms.join("nes")),
            system("empty", &roms.join("empty")),
            system("absent", &roms.join("absent"))
        ),
    )
    .unwrap();
    std::fs::write(
        es.join("es_settings.cfg"),
        format!(
            "<?xml version=\"1.0\"?>\n<string name=\"ThemeSet\" value=\"mine\" />\n\
             <string name=\"ScreenScraperPass\" value=\"{SECRET}\" />\n\
             <string name=\"SaveGamelistsMode\" value=\"on exit\" />\n"
        ),
    )
    .unwrap();
}

#[test]
fn the_diagnostics_print_and_write_nothing() {
    let t = tempfile::tempdir().unwrap();
    home(t.path());
    let before = tree(t.path());

    let version = run(t.path(), &["--version"]);
    assert!(version.status.success());
    assert!(text(&version).starts_with("MiSTerStation "));

    let list = text(&run(t.path(), &["--list-systems"]));
    assert!(
        list.contains("2 systems with a folder, 1 without"),
        "{list}"
    );

    let audit = run(t.path(), &["--audit"]);
    let shown = text(&audit);
    assert_eq!(audit.status.code(), Some(1), "{shown}");
    assert!(shown.contains("     2 games      1 images"), "{shown}");
    assert!(shown.contains("  empty: no games"), "{shown}");

    let report = run(t.path(), &["--report", "--system", "NES"]);
    let shown = text(&report);
    assert!(report.status.success(), "{shown}");
    assert!(shown.contains("games:      2, 1 with an image"), "{shown}");

    let dry = text(&run(
        t.path(),
        &["--dry-run-launch", "--system", "nes", "--game", "zelda"],
    ));
    assert!(dry.contains("roms/nes/Zelda.nes"), "{dry}");
    assert!(dry.contains("command: play %ROM%"), "{dry}");

    let check = run(t.path(), &["--check-install"]);
    let shown = text(&check);
    assert!(shown.contains("theme: mine (1 installed)"), "{shown}");
    assert!(!shown.contains(SECRET), "{shown}");

    assert_eq!(tree(t.path()), before);
}

/// Broken files are reported, not copied aside or written over.
#[test]
fn broken_files_are_reported_and_left_alone() {
    let t = tempfile::tempdir().unwrap();
    home(t.path());
    let settings = t.path().join(".emulationstation/es_settings.cfg");
    std::fs::write(&settings, "<string name=").unwrap();
    std::fs::write(t.path().join("roms/nes/gamelist.xml"), "<gameList><game").unwrap();
    let before = tree(t.path());
    let check = run(t.path(), &["--check-install"]);
    assert_eq!(check.status.code(), Some(1));
    assert!(text(&check).contains("WRONG"), "{}", text(&check));
    run(t.path(), &["--audit"]);
    assert_eq!(tree(t.path()), before);
}

#[test]
fn a_wrong_command_line_says_so() {
    let t = tempfile::tempdir().unwrap();
    let report = run(t.path(), &["--report"]);
    assert_eq!(report.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&report.stderr).contains("--system"));
    let unknown = run(t.path(), &["--report", "--system", "x"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(tree(t.path()).is_empty());
}
