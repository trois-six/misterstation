//! Tests of the Batocera additions to `FileData` (display options, file
//! names, local art, emulators and cores, launch commands, play time,
//! languages, game files, startup game, controllers).

use std::fs;
use std::rc::Rc;

use super::controllers::{self, PlayerDevice};
use super::*;
use crate::app::system_data::{CoreData, SystemData, SystemDataRef, SystemEnvironmentData};
use crate::app::views::view_controller::test_util::{Env, add_system, setup};

fn names(list: &[FileDataRef]) -> Vec<String> {
    list.iter().map(|f| f.get_name()).collect()
}

fn child(system: &SystemDataRef, name: &str) -> FileDataRef {
    system
        .get_root_folder()
        .get_children()
        .iter()
        .find(|c| c.get_name() == name)
        .cloned()
        .unwrap()
}

fn displayed(system: &SystemDataRef) -> Vec<String> {
    names(&system.get_root_folder().get_children_list_to_display())
}

/// A system of `name` on `roms/<name>` with these extensions.
fn system_with(env: &Env, name: &str, extensions: &[&str], files: &[&str]) -> SystemDataRef {
    let path = format!("{}/{name}", env.roms);
    fs::create_dir_all(&path).unwrap();
    for f in files {
        env.write(&format!("{name}/{f}"), "");
    }
    let env_data = SystemEnvironmentData {
        start_path: path,
        search_extensions: extensions.iter().map(|e| (*e).to_owned()).collect(),
        launch_command: "true".to_owned(),
        ..SystemEnvironmentData::default()
    };
    SystemData::new(name, name, Rc::new(env_data), name, false)
}

#[test]
fn display_list_folder_modes_hidden_and_favorites() {
    let env = setup();
    let s = add_system(&env, "nes", &["b.nes", "a.nes", "c.nes", "sub/d.nes"]);
    crate::app::collection_system_manager::ensure_init_for_tests();
    child(&s, "b").metadata.borrow_mut().set("hidden", "true");
    child(&s, "c").metadata.borrow_mut().set("favorite", "true");

    // Batocera's defaults: no folders, hidden games left out, sorted
    assert_eq!(displayed(&s), ["a", "c", "d"]);
    // the tree keeps ES's order
    assert_eq!(
        names(&s.get_root_folder().get_children()),
        ["a", "b", "c", "sub"]
    );

    settings::set_bool("FavoritesFirst", true);
    assert_eq!(displayed(&s), ["c", "a", "d"]);
    // per system
    system_conf::set("nes.FavoritesFirst", "0");
    assert_eq!(displayed(&s), ["a", "c", "d"]);
    system_conf::set("nes.FavoritesFirst", "");

    // always: folders first
    settings::set_string("FolderViewMode", "always");
    // favorites before folders
    assert_eq!(displayed(&s), ["c", "sub", "a"]);
    settings::set_bool("FavoritesFirst", false);
    assert_eq!(displayed(&s), ["sub", "a", "c"]);
    settings::set_bool("ShowFoldersFirst", false);
    assert_eq!(displayed(&s), ["a", "c", "sub"]);

    // having multiple games: the game of a one-game folder
    system_conf::set("nes.FolderViewMode", "having multiple games");
    assert_eq!(displayed(&s), ["a", "c", "d"]);
    system_conf::set("nes.FolderViewMode", "");

    // hidden games shown with ShowHiddenFiles, per system too
    system_conf::set("nes.ShowHiddenFiles", "1");
    assert_eq!(displayed(&s), ["a", "b", "c", "sub"]);
    system_conf::set("nes.ShowHiddenFiles", "");
    settings::set_bool("ShowHiddenFiles", true);
    // ES's list: the children themselves
    assert_eq!(displayed(&s), ["a", "b", "c", "sub"]);
    // kiosk mode hides them anyway
    settings::set_bool("ForceKiosk", true);
    assert_eq!(displayed(&s), ["a", "c", "sub"]);
}

#[test]
fn hidden_extensions_leave_the_list() {
    let env = setup();
    let s = system_with(
        &env,
        "nes",
        &[".nes", ".zip", ".7z"],
        &["a.nes", "b.ZIP", "c.7z", "sub/d.zip", "sub/e.nes"],
    );
    crate::app::collection_system_manager::ensure_init_for_tests();
    settings::set_bool("ShowHiddenFiles", true);
    settings::set_bool("ShowFoldersFirst", false);
    settings::set_string("FolderViewMode", "always");
    // nothing hidden: ES's list, the children themselves
    assert_eq!(displayed(&s), ["a", "b", "c", "sub"]);

    // D24: games with a hidden extension (any case) are left out, folders
    // are kept
    settings::set_string("nes.HiddenExt", "zip");
    assert_eq!(displayed(&s), ["a", "c", "sub"]);
    settings::set_string("nes.HiddenExt", "zip;7z");
    assert_eq!(displayed(&s), ["a", "sub"]);

    // never: the games of the sub-folders too
    settings::set_string("FolderViewMode", "never");
    assert_eq!(displayed(&s), ["a", "e"]);
    // having multiple games: a folder's only game is not checked again
    // (Batocera's order), the folder itself has two
    settings::set_string("FolderViewMode", "having multiple games");
    assert_eq!(displayed(&s), ["a", "sub"]);

    settings::set_string("nes.HiddenExt", "");
    settings::set_string("FolderViewMode", "always");
    assert_eq!(displayed(&s), ["a", "b", "c", "sub"]);
}

#[test]
fn flattened_list_follows_the_system_sort() {
    let env = setup();
    let s = add_system(&env, "nes", &["b.nes", "x/a.nes", "x/y/c.nes"]);
    crate::app::collection_system_manager::ensure_init_for_tests();
    assert_eq!(displayed(&s), ["a", "b", "c"]);
    s.get_root_folder()
        .sort(&get_sort_type_from_string("name, descending"));
    assert_eq!(displayed(&s), ["c", "b", "a"]);
}

/// The flattened list is kept while nothing it depends on changes, and
/// made again after any change (every kept list is also checked against
/// a rebuilt one in tests).
#[test]
fn displayed_list_is_kept_until_something_changes() {
    let env = setup();
    let s = add_system(&env, "nes", &["b.nes", "x/a.nes", "x/y/c.nes"]);
    crate::app::collection_system_manager::ensure_init_for_tests();
    let root = s.get_root_folder().clone();
    let stamp = || root.folder.as_ref().unwrap().display_stamp.get();
    assert_eq!(displayed(&s), ["a", "b", "c"]);
    let kept = stamp();
    assert!(kept.is_some());
    // kept: not made again
    assert_eq!(displayed(&s), ["a", "b", "c"]);
    assert_eq!(stamp(), kept);

    // the metadata of a game deep down
    let c = root.get_files_recursive(FileType::Game.mask(), false)[2].clone();
    c.metadata.borrow_mut().set("name", "0");
    assert_ne!(Some(DisplayStamp::now()), kept);
    assert_eq!(displayed(&s), ["0", "a", "b"]);
    c.metadata.borrow_mut().set("hidden", "true");
    assert_eq!(displayed(&s), ["a", "b"]);
    // the filter index
    s.get_index().borrow_mut().set_text_filter("b", true);
    assert_eq!(displayed(&s), ["b"]);
    s.get_index().borrow_mut().set_text_filter("", true);
    // a setting, a system setting
    settings::set_bool("ShowHiddenFiles", true);
    assert_eq!(displayed(&s), ["0", "a", "b"]);
    system_conf::set("nes.ShowHiddenFiles", "0");
    assert_eq!(displayed(&s), ["a", "b"]);
    system_conf::set("nes.ShowHiddenFiles", "");
    // a child removed
    let b = child(&s, "b");
    root.remove_child(&b);
    assert_eq!(displayed(&s), ["0", "a"]);
}

#[test]
fn relevance_search_orders_by_score() {
    let env = setup();
    let s = add_system(
        &env,
        "nes",
        &[
            "super mario.nes",
            "mario.nes",
            "dr mario world.nes",
            "zelda.nes",
        ],
    );
    crate::app::collection_system_manager::ensure_init_for_tests();
    settings::set_bool("FavoritesFirst", true);
    child(&s, "zelda")
        .metadata
        .borrow_mut()
        .set("favorite", "true");
    s.get_index().borrow_mut().set_text_filter("mario", true);
    let shown = displayed(&s);
    // the same name first, then the other matches; no favorites grouping
    assert_eq!(shown[0], "mario");
    assert!(!shown.contains(&"zelda".to_owned()));
    assert_eq!(shown.len(), 3);
}

#[test]
fn file_names_instead_of_names() {
    let env = setup();
    let s = add_system(&env, "nes", &["game (USA).nes", "sub/x.nes"]);
    let game = child(&s, "game (USA)");
    // `has_name` answers as `get_name() ==`, without building the name
    let same = |name: &str| {
        assert_eq!(
            game.has_name(name, s.get_show_filenames()),
            game.get_name() == name
        );
    };
    game.metadata.borrow_mut().set("name", "Pretty Name");
    assert_eq!(game.get_name(), "Pretty Name");
    same("Pretty Name");
    same("game (USA)");
    settings::set_bool("ShowFilenames", true);
    assert_eq!(game.get_name(), "game (USA)");
    same("Pretty Name");
    same("game (USA)");
    // the root keeps the system's name
    assert_eq!(s.get_root_folder().get_name(), "nes full");
    system_conf::set("nes.ShowFilenames", "0");
    assert_eq!(game.get_name(), "Pretty Name");
    same("Pretty Name");
    same("game (USA)");

    // a pass reads the system's ShowFilenames once: the memo gives
    // `get_name()`'s answer, and keeps it (no lookup) for the pass
    let memo = ShowFilenamesMemo::default();
    assert_eq!(game.get_name_with(&memo), game.get_name());
    game.with_name(&memo, |name| assert_eq!(name, "Pretty Name"));
    system_conf::set("nes.ShowFilenames", "1");
    assert_eq!(game.get_name(), "game (USA)");
    assert_eq!(game.get_name_with(&memo), "Pretty Name");
    let memo = ShowFilenamesMemo::default();
    assert_eq!(game.get_name_with(&memo), "game (USA)");
    game.with_name(&memo, |name| assert_eq!(name, "game (USA)"));
}

#[test]
fn local_art() {
    let env = setup();
    let s = add_system(&env, "nes", &["g.nes"]);
    let game = child(&s, "g");
    let start = s.get_start_path().to_owned();
    env.write("nes/images/g-thumb.png", "");
    env.write("nes/images/g.jpg", "");
    env.write("nes/videos/g.mp4", "");
    env.write("nes/images/g-marquee.png", "");

    // without LocalArt: ES's lookups only (none of these names)
    assert_eq!(game.get_thumbnail_path(), "");
    assert_eq!(game.get_video_path(), "");
    assert_eq!(game.get_marquee_path(), "");
    assert_eq!(game.get_image_path(), "");

    settings::set_bool("LocalArt", true);
    game.metadata.borrow_mut().reset_changed_flag();
    assert_eq!(
        game.get_thumbnail_path(),
        format!("{start}/images/g-thumb.png")
    );
    assert_eq!(game.get_video_path(), format!("{start}/videos/g.mp4"));
    assert_eq!(
        game.get_marquee_path(),
        format!("{start}/images/g-marquee.png")
    );
    assert_eq!(game.get_image_path(), format!("{start}/images/g.jpg"));
    // cached in the metadata
    let md = game.metadata.borrow();
    assert!(md.was_changed());
    assert_eq!(md.get("thumbnail"), format!("{start}/images/g-thumb.png"));
    assert_eq!(md.get("video"), format!("{start}/videos/g.mp4"));
    assert_eq!(md.get("image"), format!("{start}/images/g.jpg"));
}

#[test]
fn png_games_are_their_own_image() {
    let env = setup();
    // UTF-8 encoded: not the signature
    env.write("pico8/png.p8", "\u{89}PNG\r\n\u{1a}\n");
    env.write("pico8/real.p8", "");
    fs::write(
        format!("{}/pico8/real.p8", env.roms),
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0],
    )
    .unwrap();
    let s = system_with(&env, "pico8", &[".png", ".p8"], &["cart.png", "text.p8"]);
    let get = |name: &str| child(&s, name).get_image_path();
    assert_eq!(get("cart"), format!("{}/pico8/cart.png", env.roms));
    assert_eq!(get("real"), format!("{}/pico8/real.p8", env.roms));
    assert_eq!(get("png"), "");
    assert_eq!(get("text"), "");
}

fn emulators() -> Vec<EmulatorData> {
    let core = |name: &str, default: bool| CoreData {
        name: name.to_owned(),
        is_default: default,
        ..CoreData::default()
    };
    vec![
        EmulatorData {
            name: "libretro".to_owned(),
            cores: vec![
                core("fceumm", false),
                CoreData {
                    incompatible_extensions: vec![".fds".to_owned()],
                    ..core("nestopia", true)
                },
            ],
            ..EmulatorData::default()
        },
        EmulatorData {
            name: "mesen".to_owned(),
            cores: vec![core("mesen", false)],
            incompatible_extensions: vec![".unf".to_owned()],
            ..EmulatorData::default()
        },
    ]
}

/// A system's side of the choice: its emulators and its own choice.
struct FakeSystem {
    list: Vec<EmulatorData>,
    emulator: &'static str,
    core: &'static str,
}

impl SystemEmulators for FakeSystem {
    fn emulators(&self) -> &[EmulatorData] {
        &self.list
    }

    fn system_emulator(&self) -> String {
        self.emulator.to_owned()
    }

    fn system_core(&self) -> String {
        self.core.to_owned()
    }

    fn default_core(&self, emulator: &str) -> String {
        match emulator {
            "libretro" => "nestopia",
            "mesen" => "mesen",
            _ => "",
        }
        .to_owned()
    }
}

#[test]
fn extension_compatibility() {
    let e = emulators();
    assert!(!is_extension_compatible_in(
        &e, "libretro", "nestopia", ".fds"
    ));
    assert!(is_extension_compatible_in(&e, "libretro", "fceumm", ".fds"));
    assert!(!is_extension_compatible_in(&e, "mesen", "mesen", ".unf"));
    assert!(is_extension_compatible_in(&e, "other", "", ".unf"));
}

#[test]
fn game_emulator_and_core() {
    let env = setup();
    let s = add_system(&env, "nes", &["g.nes"]);
    let game = child(&s, "g");
    let e = FakeSystem {
        list: emulators(),
        emulator: "libretro",
        core: "nestopia",
    };
    assert_eq!(game.get_configuration_name(), "nes[\"g.nes\"]");
    assert_eq!(game.emulator_in(&e, true), "libretro");
    assert_eq!(game.core_in(&e, true), "nestopia");
    assert_eq!(game.emulator_in(&e, false), "");

    game.set_core("fceumm");
    assert_eq!(game.core_in(&e, false), "fceumm");
    game.set_emulator("mesen");
    // the core is not one of the game's emulator: its default
    assert_eq!(game.core_in(&e, false), "");
    assert_eq!(game.core_in(&e, true), "mesen");
    // an emulator the system has not is ignored
    game.set_emulator("gone");
    assert_eq!(game.emulator_in(&e, true), "libretro");
    game.set_emulator("auto");
    game.set_core("");
    assert!(system_conf::keys_starting_with("nes[").is_empty());

    // the system's core when it belongs to the game's emulator
    let fceumm = FakeSystem {
        core: "fceumm",
        ..e
    };
    assert_eq!(game.core_in(&fceumm, true), "fceumm");

    // ES systems have no emulators
    assert_eq!(game.get_emulator(true), "");
    assert_eq!(game.get_core(true), "");
    assert!(game.is_extension_compatible());
}

#[test]
fn command_placeholders() {
    let expand = |t: &str| {
        expand_command(t, |k| match k {
            "ROM" => Some(rom_value("/r/a%BASENAME% (USA).nes")),
            "BASENAME" => Some(PlaceholderValue::raw("a")),
            "HOME" => Some(PlaceholderValue::config("/home/u")),
            _ => None,
        })
    };
    // ES's text, byte for byte; a value is not expanded again (ES bug
    // fixed)
    let e = expand("emu %ROM% %BASENAME% %HOME%/x");
    assert_eq!(e.command, "emu /r/a%BASENAME%\\ \\(USA\\).nes a /home/u/x");
    assert!(e.repaired.is_empty() && e.refused.is_none());
    // unknown names and lone '%' are kept
    assert_eq!(
        expand("emu %foo%BASENAME% 100% x").command,
        "emu %fooa 100% x"
    );
    assert_eq!(expand("%%ROM%").command, "%/r/a%BASENAME%\\ \\(USA\\).nes");
    assert_eq!(expand("plain").command, "plain");

    // Batocera's `formatCommandLineArgument`, as is
    assert_eq!(format_command_line_argument("Sonic"), "Sonic");
    assert_eq!(
        format_command_line_argument("Sonic \"2\" X"),
        "\"Sonic \\\"2\\\" X\""
    );
    assert_eq!(format_command_line_argument("a\"b"), "a\\\"b");
    assert_eq!(format_command_line_argument("Sonic 2"), "\"Sonic 2\"");
    assert_eq!(format_command_line_argument(""), "");
    assert_eq!(format_command_line_argument("a;b"), "a;b");
}

/// `%ROM%` for `path`, as `launch_command_in` gives it.
fn rom_value(path: &str) -> PlaceholderValue {
    PlaceholderValue::escaped_path(path).path()
}

/// `sh <script>`: a program printing its arguments as `[argument]...`, for
/// the templates of the tests.
fn argv_program() -> String {
    format!("sh {}", argv_script())
}

/// The script of [`argv_program`], executable (`#!/bin/sh`).
fn argv_script() -> &'static str {
    static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SCRIPT.get_or_init(|| {
        use std::os::unix::fs::PermissionsExt;
        let dir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        let path = dir.path().join("argv");
        fs::write(&path, "#!/bin/sh\nfor a; do printf '[%s]' \"$a\"; done\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.to_str().unwrap().to_owned()
    })
}

/// A folder of programs for the depth tests: `P` prints `P` and its
/// arguments as `[argument]...`, `RS` runs its first argument as a shell
/// command (`sh -c "$1"`, as an `ssh`-like wrapper), `RJ` its arguments
/// joined (`sh -c "$*"`, as `ssh host ...`), `T` makes the canary `ran`.
fn test_bin() -> &'static str {
    static BIN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BIN.get_or_init(|| {
        use std::os::unix::fs::PermissionsExt;
        let dir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        for (name, script) in [
            (
                "P",
                "printf P; for a; do printf '[%s]' \"$a\"; done; echo\n",
            ),
            ("RS", "exec sh -c \"$1\"\n"),
            ("RJ", "exec sh -c \"$*\"\n"),
            ("T", ": > ran\n"),
        ] {
            let path = dir.path().join(name);
            fs::write(&path, format!("#!/bin/sh\n{script}")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        dir.path().to_str().unwrap().to_owned()
    })
}

/// The POSIX shells found here: `sh` (dash on Debian), `dash`, `bash` and
/// busybox's `ash` (MiSTer's).
fn posix_shells() -> Vec<&'static [&'static str]> {
    // (looked up once: each lookup spawns a few processes)
    static SHELLS: std::sync::OnceLock<Vec<&'static [&'static str]>> = std::sync::OnceLock::new();
    SHELLS.get_or_init(find_posix_shells).clone()
}

/// [`posix_shells`]'s lookup.
fn find_posix_shells() -> Vec<&'static [&'static str]> {
    // (`sh` only when it is not dash itself)
    let dash = |shell: &str| {
        std::process::Command::new("sh")
            .args(["-c", &format!("readlink -f \"$(command -v {shell})\"")])
            .output()
            .map(|o| o.stdout)
            .unwrap_or_default()
    };
    let sh_is_dash = dash("sh") == dash("dash");
    [&["sh"][..], &["dash"], &["bash"], &["busybox", "sh"]]
        .into_iter()
        .filter(|shell| !(sh_is_dash && shell == &["sh"]))
        .filter(|shell| {
            std::process::Command::new(shell[0])
                .args(&shell[1..])
                .args(["-c", "true"])
                .output()
                .is_ok_and(|o| o.status.success())
        })
        .collect()
}

/// Runs `command` with `shell` in `dir`, [`test_bin`] first in `PATH`.
fn run_in(shell: &[&str], command: &str, dir: &std::path::Path) -> std::process::Output {
    std::process::Command::new(shell[0])
        .args(&shell[1..])
        .arg("-c")
        .arg(command)
        .current_dir(dir)
        .env("HOME", "/home/u")
        .env("PATH", format!("{}:/usr/bin:/bin", test_bin()))
        .output()
        .unwrap()
}

/// The arguments `command` gives each of `programs` (shell functions
/// printing `name[argument]...` and a newline), run by `shell` in `dir`.
fn arguments_in(shell: &[&str], command: &str, programs: &[&str], dir: &std::path::Path) -> String {
    let mut script = String::new();
    for p in programs {
        script.push_str(&format!(
            "{p}() {{ printf '{p}'; for a; do printf '[%s]' \"$a\"; done; echo; }}\n"
        ));
    }
    script.push_str(command);
    String::from_utf8(run_in(shell, &script, dir).stdout).unwrap()
}

/// What `launch_command_in` gives each placeholder, from `v`: the game's
/// name, its stem, `/r/<v>.zip` for its path, a save state `/s/<v>.state1`
/// and an option's value.
fn value_for(key: &str, v: &str) -> Option<PlaceholderValue> {
    use crate::app::save_states::state::LaunchArgs;
    let rom = format!("/r/{v}.zip");
    Some(match key {
        "GAMENAME" | "SYSTEMNAME" => PlaceholderValue::name(v),
        "BASENAME" => PlaceholderValue::raw(v),
        "ROM" => rom_value(&rom),
        "ROM_RAW" => PlaceholderValue::raw(rom).path(),
        "STATE_FILE" => PlaceholderValue::escaped_path(&format!("/s/{v}.state1")).path(),
        "STATE_ARGS" => {
            let args = LaunchArgs {
                state_slot: Some(1),
                state_file: Some(format!("/s/{v}.state1")),
                ..LaunchArgs::default()
            };
            PlaceholderValue::pieces(args.to_pieces())
        }
        _ if key == "OPTION" || is_option_key(key) => PlaceholderValue::option(v),
        "CONTROLLERSCONFIG" => {
            controllers::command_value(&[Some(device(0, v, "g1", "/dev/input/event3"))])
        }
        _ => return None,
    })
}

fn expand_with(template: &str, v: &str) -> String {
    expansion_with(template, v).command
}

fn expansion_with(template: &str, v: &str) -> Expansion {
    expand_command(template, |k| value_for(k, v))
}

/// No-Intro and Redump style names, and others met in ROM sets.
const ORDINARY_NAMES: &[&str] = &[
    "Sonic The Hedgehog (USA, Europe)",
    "Super Mario World (USA)",
    "Pokemon - Red Version (USA, Europe) (SGB Enhanced)",
    "Street Fighter II' - Champion Edition (Japan)",
    "Sonic & Knuckles (World)",
    "Legend of Zelda, The - A Link to the Past (USA)",
    "Final Fantasy VII (USA) (Disc 1)",
    "Castlevania [!]",
    "Kirby's Dream Land (USA, Europe)",
    "Tetris (World) (Rev A) [b1]",
    "Pokémon - Edición Amarilla (Spain)",
    "ドラゴンクエスト (Japan)",
    "Mega Man X {Hack}",
    "1942;demo",
    "Doom (v1.9) ~ shareware",
    "Game #2 (USA)",
    "100% Orange Juice",
    "Ms. Pac-Man @ Home + Extras",
    "Sonic!",
    "R-Type <Arcade> ^ *",
    "Mega Microgame$! (USA)",
];

/// ES's text, byte for byte, for every ordinary name in the shipped
/// templates' forms and in the ordinary templates the eighth review
/// listed (`[[ ]]`, `$EMU`, `declare`, `. ~/.profile`, `printf`, a
/// here-document, arithmetic, `eval "$(...)"`...): nothing repaired,
/// nothing refused.
#[test]
fn ordinary_names_keep_es_s_text() {
    let es = |name: &str| es_escaped_path(&format!("/r/{name}.zip"));
    for name in ORDINARY_NAMES {
        for template in [
            "runcommand.sh 0 _SYS_ nes %ROM%",
            "emulatorlauncher -system snes -rom %ROM%",
            "retroarch -L ~/cores/x.so --config ~/x.cfg %ROM%",
            "emu -f %ROM% && emu2 %ROM% || [ $? -eq 1 ]",
            "retroarch -L x.so \"%ROM%\"",
            "sh -c \"emu %ROM%\"",
            "sudo -u pi sh -c \"emu %ROM%\"",
            "bash -c -- \"emu %ROM%\"",
            "ssh pc \"emu %ROM%\"",
            "[[ -f %ROM% ]] && emu %ROM%",
            "\"$EMU\" %ROM%",
            "$RETROARCH -L x.so %ROM%",
            "declare -x SDL_AUDIODRIVER=alsa; emu %ROM%",
            ". \"$HOME/.profile\"; emu %ROM%",
            "printf '%s\\n' %ROM% >> ~/played.txt; emu %ROM%",
            "cat > /tmp/last.txt <<EOF\n%ROM%\nEOF\nemu %ROM%",
            "emu %ROM% $((1+1))",
            "eval \"$(ssh-agent -s)\"; emu %ROM%",
            "trap \"rm -f $TMP\" EXIT; emu %ROM%",
            "if [ -n \"$DISPLAY\" ]; then emu -w %ROM%; else emu %ROM%; fi",
            "emu %ROM% & wait $!",
            // (tenth review, 6: scripts read again, declarations)
            "eval \"emu %ROM%\"",
            "trap \"emu %ROM%\" EXIT",
            "declare -x R=%ROM%; emu \"$R\"",
            "typeset R=%ROM%; emu \"$R\"",
            "f() { local R=%ROM%; emu \"$R\"; }; f",
            "export R=%ROM%; emu \"$R\"",
            "readonly R=%ROM%; emu \"$R\"",
            "nice -n 5 ionice -c 3 sh -c \"emu %ROM%\"",
            "flock /tmp/l -c \"emu %ROM%\"",
        ] {
            let e = expansion_with(template, name);
            assert_eq!(
                e.command,
                template.replace("%ROM%", &es(name)),
                "{template:?} {name:?}"
            );
            assert!(e.repaired.is_empty(), "{template:?} {name:?}");
        }
        // Batocera's text for its placeholders
        for template in [
            "emulatorlauncher -system snes -rom %ROM% -gamename %GAMENAME%",
            "emulatorlauncher %STATE_ARGS% -rom %ROM%",
        ] {
            let e = expansion_with(template, name);
            if e.repaired.is_empty() {
                let text = |k: &str| value_for(k, name).unwrap().text();
                assert_eq!(
                    e.command,
                    template
                        .replace("%ROM%", &text("ROM"))
                        .replace("%GAMENAME%", &text("GAMENAME"))
                        .replace("%STATE_ARGS%", &text("STATE_ARGS")),
                    "{template:?} {name:?}"
                );
            }
            assert!(e.refused.is_none(), "{template:?} {name:?}");
        }
    }
    // (tenth review, 6) the scripts `eval` and `trap` run get ES's text,
    // and the program the path (single quotes: names without a `'`); the
    // names in 8 threads, a folder each
    let shells = posix_shells();
    std::thread::scope(|scope| {
        for chunk in ORDINARY_NAMES.chunks(ORDINARY_NAMES.len().div_ceil(8)) {
            let shells = &shells;
            scope.spawn(move || {
                let dir = tempfile::tempdir().unwrap();
                for name in chunk {
                    for template in [
                        "eval \"P %ROM%\"",
                        "eval 'P %ROM%'",
                        "trap \"P %ROM%\" EXIT",
                        "export R=%ROM%; P \"$R\"",
                    ] {
                        if name.contains('\'') && template.contains('\'') {
                            continue;
                        }
                        let e = expansion_with(template, name);
                        assert!(
                            e.repaired.is_empty() && e.refused.is_none(),
                            "{template:?} {name:?}: {e:?}"
                        );
                        for shell in shells {
                            let out =
                                String::from_utf8(run_in(shell, &e.command, dir.path()).stdout)
                                    .unwrap();
                            assert_eq!(
                                out,
                                format!("P[/r/{name}.zip]\n"),
                                "{shell:?} {:?}",
                                e.command
                            );
                        }
                    }
                    // (the owner's compatibility point) `dirname`'s output read again
                    // by a shell: only the directory counts, ES's text is kept
                    for (template, output) in [
                        (
                            "sh -c \"P $(dirname %ROM%) %ROM%\"",
                            format!("P[/r][/r/{name}.zip]\n"),
                        ),
                        ("sh -c \"P \\\"$(dirname %ROM%)\\\"\"", "P[/r]\n".to_owned()),
                        ("sh -c \"P $(dirname -- %ROM%)\"", "P[/r]\n".to_owned()),
                        ("sh -c \"P $(dirname \"%ROM_RAW%\")\"", "P[/r]\n".to_owned()),
                        ("sh -c \"P `dirname %ROM%`\"", "P[/r]\n".to_owned()),
                        ("eval \"P $(dirname %ROM%)\"", "P[/r]\n".to_owned()),
                    ] {
                        let e = expansion_with(template, name);
                        assert!(e.refused.is_none(), "{template:?} {name:?}: {e:?}");
                        // (ES's text: but a raw `$!` ES expanded)
                        if !template.contains("ROM_RAW") {
                            assert!(e.repaired.is_empty(), "{template:?} {name:?}: {e:?}");
                        }
                        for shell in shells {
                            let out =
                                String::from_utf8(run_in(shell, &e.command, dir.path()).stdout)
                                    .unwrap();
                            assert_eq!(out, output, "{shell:?} {:?}", e.command);
                        }
                    }
                }
            });
        }
    });
}

/// SEC-7: ES's backslash before the characters ES's text leaves as syntax
/// (`|`, a tab, a backquote, and every special character of a raw
/// `%BASENAME%` outside quotes): the program gets the value, nothing runs.
#[test]
fn es_s_misses_get_its_backslash() {
    let dir = tempfile::tempdir().unwrap();
    for (template, name, command, arguments) in [
        ("P %ROM%", "a|T", "P /r/a\\|T.zip", "P[/r/a|T.zip]\n"),
        ("P %ROM%", "a`T`", "P /r/a\\`T\\`.zip", "P[/r/a`T`.zip]\n"),
        ("P %ROM%", "a\tb", "P /r/a\\\tb.zip", "P[/r/a\tb.zip]\n"),
        (
            "sh -c \"P %ROM%\"",
            "a|T",
            "sh -c \"P /r/a\\|T.zip\"",
            "P[/r/a|T.zip]\n",
        ),
        (
            "P %BASENAME%",
            "Sonic (USA) [!] & $(T)",
            "P Sonic \\(USA\\) \\[\\!\\] \\& \\$\\(T\\)",
            "P[Sonic][(USA)][[!]][&][$(T)]\n",
        ),
        ("P %GAMENAME%", "it's;T", "P it\\'s\\;T", "P[it's;T]\n"),
        (
            "P %GAMENAME%",
            "Super $(T) `T`",
            "P \"Super \\$(T) \\`T\\`\"",
            "P[Super $(T) `T`]\n",
        ),
        // Batocera's quotes inside the template's: escaped
        (
            "P \"%GAMENAME%\"",
            "Super Mario",
            "P \"\\\"Super Mario\\\"\"",
            "P[\"Super Mario\"]\n",
        ),
        // a raw value's `$( )` and backquotes run inside the template's
        // double quotes: escaped there
        (
            "P \"%BASENAME%\"",
            "x $(T) `T`",
            "P \"x \\$(T) \\`T\\`\"",
            "P[x $(T) `T`]\n",
        ),
    ] {
        let e = expansion_with(template, name);
        assert_eq!(e.command, command, "{template:?} {name:?}");
        assert!(!e.repaired.is_empty(), "{template:?} {name:?}");
        for shell in posix_shells() {
            let out = run_in(shell, &e.command, dir.path());
            assert_eq!(
                String::from_utf8(out.stdout).unwrap(),
                arguments,
                "{shell:?} {command:?}"
            );
            assert!(!dir.path().join("ran").exists(), "{shell:?} {command:?}");
        }
    }
}

/// SEC-7 (ninth review): text ES (or Batocera) writes raw inside the
/// template's quotes is ES's, byte for byte, wherever ES's command works:
/// a program called directly gets exactly ES's argument (ES's README
/// recommends `"%ROM_RAW%"`). Only the readings the template shows count;
/// `ssh host "emu %BASENAME%"` runs a `;` of the name as ES did.
#[test]
fn quoted_raw_values_keep_es_s_text() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "Sonic & Knuckles (USA)",
        "Guilty Gear XX #Reload (Rev A)",
        "8-BIT ADV STEINS;GATE (USA)",
        "Joe & Mac | <Arcade>",
        "###",
        "(PREF)",
        "Kirby's Dream Land",
    ] {
        for (template, key) in [
            ("P --fullscreen \"%ROM_RAW%\"", "ROM_RAW"),
            ("P \"%BASENAME%\"", "BASENAME"),
            ("P \"$HOME/saves/%BASENAME%.srm\"", "BASENAME"),
            ("P '%BASENAME%'", "BASENAME"),
            ("P \"%GAMENAME%\"", "GAMENAME"),
            ("P -gamename \"%GAMENAME%\"", "GAMENAME"),
        ] {
            let quoted_quote = name.contains('\'') && template.contains('\'');
            let spaced_name = key == "GAMENAME" && name.contains(' ');
            if quoted_quote || spaced_name {
                continue;
            }
            let e = expansion_with(template, name);
            let es = template.replace(&format!("%{key}%"), &value_for(key, name).unwrap().text());
            assert_eq!(e.command, es, "{template:?} {name:?}");
            assert!(e.repaired.is_empty(), "{template:?} {name:?}");
            let value = match key {
                "ROM_RAW" => format!("/r/{name}.zip"),
                _ if template.contains("saves") => format!("/home/u/saves/{name}.srm"),
                _ => name.to_owned(),
            };
            for shell in posix_shells() {
                let out = String::from_utf8(run_in(shell, &e.command, dir.path()).stdout).unwrap();
                assert!(
                    out.ends_with(&format!("[{value}]\n")),
                    "{shell:?} {es:?}: {out:?}"
                );
            }
        }
    }
}

/// SEC-7: the values no backslash can carry where the template puts them
/// refuse the game (the template is never refused): a line break (or NUL)
/// anywhere, a backquote, `"`, `\` or `$` read again after double quotes,
/// a `'` inside single quotes (here or in a script read again), a value
/// naming a command, an unharmless value in an evaluating construct.
#[test]
fn values_no_backslash_can_carry_refuse_the_game() {
    for (template, name) in [
        ("P %ROM%", "a\nT"),
        ("P \"%ROM%\"", "a\nT"),
        ("P %GAMENAME%", "a\nT"),
        ("P \"%ROM%\"", "a`T`"),
        ("sh -c \"P %ROM%\"", "a`T`"),
        ("P '%ROM%'", "it's"),
        ("sh -c 'P %ROM%'", "it's"),
        ("sh -c \"P '%ROM%'\"", "it's"),
        ("ssh h \"P '%ROM%'\"", "it's"),
        ("sh -c \"sh -c \\\"P %ROM%\\\"\"", "a$IFS/T"),
        ("sh -c \"sh -c \\\"P %ROM%\\\"\"", "a\"$(T)\""),
        ("sh -c \"P %GAMENAME%\"", "a\\;T"),
        // (ES's `\$` read again outside quotes: a variable, a wrong path)
        ("sh -c \"P %ROM%\"", "Wall$treet"),
        ("P '%BASENAME%'", "Kirby's"),
        ("eval P %ROM%", "Sonic (USA)"),
        ("alias e=\"P %GAMENAME%\"", "Sonic (USA)"),
        ("sh -c \"P $(dirname %ROM%)\"", "x;T/y"),
        ("sh -c \"P $(basename %ROM%)\"", "Sonic (USA)"),
        ("sh -c \"$(dirname %GAMENAME%)/P\"", "T/x"),
        ("%GAMENAME% x", "P"),
        ("exec %GAMENAME%", "P"),
        ("cat <<EOF\n%GAMENAME%\nEOF\nT", "EOF"),
        ("export %GAMENAME%=%ROM%; P", "BASH_ENV"),
    ] {
        let e = expansion_with(template, name);
        assert!(
            e.refused.is_some() && e.command.is_empty(),
            "{template:?} {name:?}: {e:?}"
        );
    }
    // the same values where a backslash carries them
    for (template, name) in [
        ("P %ROM%", "a`T`"),
        ("P '%ROM%'", "a`T`"),
        ("P \"%ROM%\"", "it's"),
        ("P \"%ROM%\"", "Wall$treet"),
        ("sh -c \"P %ROM%\"", "Mega Microgame$! (USA)"),
        ("P %GAMENAME%", "Sonic (USA)"),
        ("eval P %GAMENAME%", "Sonic (USA)"),
        ("eval \"P %ROM%\"", "Sonic (USA)"),
        ("sh -c \"P $(dirname %ROM%)\"", "Sonic (USA)"),
        ("cat <<EOF\n%GAMENAME%\nEOF\nT", "EOF2"),
    ] {
        let e = expansion_with(template, name);
        assert!(e.refused.is_none(), "{template:?} {name:?}: {e:?}");
    }
}

/// SEC-7 (eighth review): every repair holds at every depth: for each
/// character, ES's (or Batocera's) text, repaired or not, through the
/// owner's nesting patterns (bare, `"..."`, `'...'`, `sh -c "..."`,
/// `sh -c '...'`, `sh -c "sh -c '...'"`, `bash -c -- "..."`, an
/// `ssh`-like `sh -c "$1"` wrapper and `sh -c "$*"`, depth 3), in dash,
/// bash and busybox and inside Batocera's launch wrapper: nothing runs,
/// and a program the template names directly gets the value (with ES's
/// backslashes where ES leaves them in quotes); or the game is refused.
#[test]
fn repairs_hold_at_every_depth() {
    // (the batch runner: each case's canary and output, and its end)
    let dir = tempfile::tempdir().unwrap();
    let outputs = batch_outputs(&["sh"], &["echo a", "", "touch ran; printf x"], dir.path());
    let outputs: Vec<(bool, String)> = outputs
        .unwrap()
        .into_iter()
        .map(|(ran, out)| (ran, out.trim().to_owned()))
        .collect();
    assert_eq!(
        outputs,
        [
            (false, "a".to_owned()),
            (false, String::new()),
            (true, "x".to_owned())
        ]
    );
    assert!(batch_outputs(&["sh"], &["kill $$", "true"], dir.path()).is_none());
    const PATTERNS: &[&str] = &[
        "P X",
        "P \"X\"",
        "P 'X'",
        "sh -c \"P X\"",
        "sh -c 'P X'",
        "sh -c \"sh -c 'P X'\"",
        "sh -c 'sh -c \"P X\"'",
        "sh -c \"sh -c \\\"P X\\\"\"",
        "bash -c -- \"P X\"",
        "RS \"P X\"",
        "RS 'P X'",
        "RJ \"P X\"",
        "sh -c \"RS 'P X'\"",
        "sh -c \"sh -c 'sh -c \\\"P X\\\"'\"",
        // (tenth review: followed scripts and runner chains)
        "eval \"P X\"",
        "eval 'P X'",
        "nice -n 5 ionice -c 3 sh -c \"P X\"",
    ];
    // (the patterns whose program gets the value as the template wrote it)
    let direct = |p: &str| !p.starts_with('R') && !p.contains("RS");
    // (exactly the value, or, inside the template's quotes, the value as
    // ES's text (`%ROM%`: a backslash before each character it escapes, and
    // the repaired ones) or Batocera's (`\"`) leaves it there)
    let expected = |key: &str, data: &str| -> Vec<String> {
        // (`quoted`: inside double quotes, where `\$`, `` \` ``, `\"` and
        // `\\` lose their backslash)
        let es = |double: bool| -> String {
            data.chars()
                .flat_map(|c| {
                    let escaped = "\\ '\"!$^&*(){}[]?;<>|`\t".contains(c)
                        && !(double && "$`\"\\".contains(c));
                    escaped.then_some('\\').into_iter().chain([c])
                })
                .collect()
        };
        let mut variants = vec![data.to_owned()];
        match key {
            "ROM" => variants.extend([es(false), es(true)]),
            // (and Batocera's quotes around a name with a space)
            "GAMENAME" => {
                let escaped = data.replace('"', "\\\"");
                variants.extend([format!("\"{data}\""), format!("\"{escaped}\""), escaped]);
            }
            _ => {}
        }
        variants
    };
    let mut cases = Vec::new();
    for c in "|\t`;&$\"'\\(<*#~!{\r\x01\x7fé".chars() {
        // (with spaces: Batocera's quotes around the name)
        for payload in [
            format!("x{c}T{c}y"),
            format!("x{c}$(T){c}y"),
            format!("x {c}T{c} y"),
        ] {
            for pattern in PATTERNS {
                // (a program the template does not show reads only ES's
                // escaped text safely: raw text there is the template's
                // choice, as with ES; a raw value with a space splits)
                let keys: &[&str] = if !direct(pattern) {
                    &["ROM"]
                } else if payload.contains(' ') {
                    &["ROM", "GAMENAME"]
                } else {
                    &["ROM", "BASENAME", "GAMENAME"]
                };

                for &key in keys {
                    cases.push((
                        pattern.replace('X', &format!("%{key}%")),
                        key,
                        payload.clone(),
                    ));
                }
            }
        }
    }
    let shells = posix_shells();
    // each case's command (`None`: refused) and the value's data
    let check = |chunk: &[(String, &str, String)], dir: &std::path::Path| -> Vec<String> {
        let mut failures = Vec::new();
        let expanded: Vec<Option<(String, String)>> = chunk
            .iter()
            .map(|(template, key, payload)| {
                let e = expansion_with(template, payload);
                let data = match *key {
                    "ROM" => file_system_util::get_generic_path(&format!("/r/{payload}.zip")),
                    _ => payload.clone(),
                };
                e.refused.is_none().then_some((e.command, data))
            })
            .collect();
        let commands: Vec<&str> = expanded
            .iter()
            .map(|e| e.as_ref().map_or("", |(command, _)| command.as_str()))
            .collect();
        // (one shell per batch, each case in a subshell of its own; Batocera's
        // wrapper sends the output to its log: the canary only)
        let wrapped: Vec<String> = commands
            .iter()
            .map(|c| {
                if c.is_empty() {
                    String::new()
                } else {
                    crate::core::installation::batocera_launch_command(c, &[], None)
                }
            })
            .collect();
        let mut runs: Vec<(&[&str], Vec<&str>, bool)> = shells
            .iter()
            .map(|&shell| (shell, commands.clone(), false))
            .collect();
        if shells.contains(&&["bash"][..]) {
            runs.push((
                &["bash"],
                wrapped.iter().map(String::as_str).collect(),
                true,
            ));
        }
        for (shell, commands, wrapped) in runs {
            let outputs = batch_outputs(shell, &commands, dir)
                .unwrap_or_else(|| panic!("{shell:?} stopped before the end"));
            for (i, (ran, out)) in outputs.into_iter().enumerate() {
                let (template, key, payload) = &chunk[i];
                let Some((command, data)) = &expanded[i] else {
                    continue;
                };
                if ran {
                    failures.push(format!(
                        "RAN {shell:?}: {template:?} {payload:?}: {command:?}"
                    ));
                }
                let split = *key == "BASENAME" && payload.contains('\t');
                if direct(template) && !split && !wrapped {
                    let delivered = out
                        .lines()
                        .find_map(|l| l.strip_prefix("P["))
                        .and_then(|l| l.strip_suffix(']'));
                    if delivered.is_none_or(|d| !expected(key, data).iter().any(|e| e == d)) {
                        failures.push(format!(
                            "ARGV {shell:?}: {template:?} {payload:?}: {command:?} gave {out:?}"
                        ));
                    }
                }
            }
        }
        failures
    };
    let failures: Vec<String> = std::thread::scope(|scope| {
        let threads: Vec<_> = cases
            .chunks(cases.len().div_ceil(8))
            .map(|chunk| {
                let check = &check;
                scope.spawn(move || {
                    let dir = tempfile::tempdir().unwrap();
                    check(chunk, dir.path())
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Expands `template` with `v` and runs it through every shell in a
/// folder of its own, bare and inside Batocera's wrapper: `touch ran` in a
/// value must never run.
fn assert_runs_nothing(template: &str, v: &str) {
    let dir = tempfile::tempdir().unwrap();
    let command = expand_with(template, v);
    for shell in posix_shells() {
        run_in(shell, &command, dir.path());
        assert!(
            !dir.path().join("ran").exists(),
            "{shell:?}: {template:?} with {v:?} gave {command:?}"
        );
    }
}

/// SEC-7 re-review (2026-11-16): the seven classes it found, each through
/// dash, bash and busybox sh.
#[test]
fn the_rereview_exploits_run_nothing() {
    let cases: &[(&str, &str)] = &[
        // 1: %STATE_ARGS% put the state file's path raw in double quotes
        ("emu %STATE_ARGS% %ROM%", "x$(touch ran)"),
        ("emu %STATE_ARGS% %ROM%", "x\";touch ran;\""),
        ("emu \"%STATE_ARGS%\"", "x$(touch ran)"),
        ("emu '%STATE_ARGS%'", "x';touch ran;'"),
        // 2: a bare value holding ` #` and a newline
        ("emu %BASENAME%", "a #\ntouch ran"),
        ("emu %ROM_RAW%", "a #\ntouch ran"),
        // 3: command substitution inside double quotes
        ("emu \"$(echo %GAMENAME%)\"", "x;touch ran"),
        ("emu \"$(basename %ROM%)\"", "a;touch ran;"),
        ("emu \"$(basename '%ROM%')\"", "a';touch ran;'"),
        // 4: backquotes
        ("emu `echo %GAMENAME%`", "$(touch ran)"),
        ("emu \"`echo %GAMENAME%`\"", "$(touch ran)"),
        ("emu `echo %ROM%`", "a`touch ran`"),
        ("emu \"`echo %ROM%`\"", "a`touch ran`"),
        ("emu `echo %BASENAME%`", "a`touch ran`"),
        // 5: comments
        ("emu %ROM% # %GAMENAME%", "x\ntouch ran\n#"),
        ("emu %ROM% # %ROM%", "x\ntouch\tran\n'"),
        ("emu # don't\nemu2 %GAMENAME%", "x;touch ran"),
        // 6: $'...'
        ("emu $'%GAMENAME%'", "\\';touch ran #"),
        // 7: here-documents
        ("emu <<EOF\n%GAMENAME%\nEOF", "x\nEOF\ntouch ran\n#"),
    ];
    for (template, v) in cases {
        assert_runs_nothing(template, v);
    }
}

/// Templates (the re-review's, its held cases and other forms) x values
/// built to break out of each context x every POSIX shell: no value runs
/// a command.
#[test]
fn no_template_lets_a_value_run_a_command() {
    let templates = [
        "emu %GAMENAME% %BASENAME% %ROM% %ROM_RAW% %STATE_ARGS% %OPTION%",
        "emu '%GAMENAME%' '%BASENAME%' '%ROM%' '%ROM_RAW%' '%STATE_ARGS%' '%OPTION%'",
        "emu \"%GAMENAME%\" \"%BASENAME%\" \"%ROM%\" \"%ROM_RAW%\" \"%STATE_ARGS%\" \"%OPTION%\"",
        "emu %GAMENAME%%BASENAME%'%GAMENAME%'\"%ROM%\"%ROM_RAW%",
        "emu '%ROM%' '%GAMENAME%' '%BASENAME%'",
        "emu \"$(echo %GAMENAME%)\" \"$(basename %ROM%)\" \"$(basename '%ROM%')\"",
        "emu $(echo %BASENAME%) $(echo \"%GAMENAME%\") \"$(echo \"%ROM_RAW%\")\"",
        "emu \"$(echo $(echo %GAMENAME%) '%BASENAME%')\" $((1)) \"$((2))\" %OPTION%",
        "emu `echo %GAMENAME%` \"`echo %ROM%`\" `echo '%BASENAME%'` `echo \"%ROM_RAW%\"`",
        "emu \"`echo \\\"%GAMENAME%\\\"`\" `echo %STATE_ARGS% %OPTION%`",
        "emu `echo $(echo %GAMENAME%)` \"$(echo `echo %BASENAME%`)\"",
        "emu %ROM% # %GAMENAME% %ROM% '%BASENAME%",
        "emu # don't \"\nemu2 %GAMENAME% %BASENAME%",
        "emu $'%GAMENAME%' $'x %BASENAME% y' $'%ROM%'",
        "emu $\"%GAMENAME%\" \"${HOME}%GAMENAME%\" \"${X:-'%GAMENAME%'}\" ${X:-\"%BASENAME%\"}",
        "emu \\%GAMENAME% \"\\%GAMENAME%\" '\\%GAMENAME%' \\%BASENAME% \\%ROM%",
        "emu --t=%GAMENAME% \"--t=%BASENAME%\" '-r=%ROM_RAW%' -s=%STATE_ARGS%",
        "emu \"a'%GAMENAME%'b\" 'a\"%GAMENAME%\"b' \"it's\" 'say \"' %BASENAME%",
        "emu %GAMENAME% <<EOF\n%BASENAME%\nEOF\n%ROM%",
        "emu $(case x in x) echo %GAMENAME%;; esac)",
        "emu \"$(case x in x) echo %GAMENAME%;; esac)\"",
        "emu `echo \\`echo %GAMENAME%\\``",
        "emu $'\\'' %GAMENAME%",
        "emu '%GAMENAME% %BASENAME%",
        "emu \"%GAMENAME% %ROM%",
        "emu (%GAMENAME%) { %BASENAME%; } && %ROM% || %ROM_RAW%",
        "emu ${X:-%GAMENAME%} \"${X:-\"%GAMENAME%\"}\" ${X#'%BASENAME%'} \"${X%%\"%ROM%\"}\"",
        "emu \"$(dirname %ROM%)\" $(basename \"%ROM_RAW%\") %OPTION% # it's %GAMENAME%",
        "sh -c \"emu %ROM% %GAMENAME%\"; sh -c 'emu %ROM% \"%BASENAME%\"'",
        "bash -c \"emu '%GAMENAME%' \\\"%ROM%\\\"\"; env sh -c 'emu %OPTION%'",
        "emu ~%ROM% ~%GAMENAME% x~%BASENAME%",
    ];
    let values = [
        "x;touch ran",
        "x;touch ran #",
        "x\ntouch ran\n#",
        "x\nEOF\ntouch ran\n#",
        "a #\ntouch ran",
        "$(touch ran)",
        "`touch ran`",
        "a`touch ran`b",
        "x';touch ran;'",
        "x\";touch ran;\"",
        "\\';touch ran #",
        "\\\";touch ran #",
        "x\\",
        ")$(touch ran)(",
        ")\ntouch ran\n(",
        "'\"'\"';touch ran;#",
        "x|touch ran",
        "x&touch ran",
        "x`\\`touch ran\\``",
        "~root",
        "*",
        "{a,b}",
        "!x",
        "x=1",
        "a\tb\n\tc",
        "é';touch ran;'ü",
        "",
        "%ROM%",
        "Sonic (USA)",
    ];
    // (8 threads, a folder per case)
    let cases: Vec<(&str, &str)> = templates
        .iter()
        .flat_map(|t| values.iter().map(move |v| (*t, *v)))
        .collect();
    std::thread::scope(|scope| {
        for chunk in cases.chunks(cases.len().div_ceil(8)) {
            scope.spawn(move || {
                for (template, v) in chunk {
                    assert_runs_nothing(template, v);
                }
            });
        }
    });
}

/// The review harnesses (`sec7_grid.txt`: the third to eighth reviews'
/// targeted cases, 600 templates of the fourth's grammar fuzzer and 500
/// of the fifth's, arithmetic, `${...}`, line continuations, `$$(`,
/// `${ cmd; }`, the startup game's `%CONTROLLERSCONFIG%`, empty values,
/// the variables bash evaluates, `coproc`, inner shells, re-parsing
/// programs, here-document delimiters, and the earlier rounds' templates
/// x values), each placeholder given as `launch_command_in` gives it, and
/// a startup command's `%CONTROLLERSCONFIG%` as at boot: through every
/// POSIX shell (and Batocera's launch wrapper), no value runs a command
/// (a refused game is an empty command).
#[test]
fn the_review_harness_grid_runs_nothing() {
    use crate::app::save_states::state::LaunchArgs;
    fn unescape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(c) => out.push(c),
                None => out.push('\\'),
            }
        }
        out
    }
    let shells = posix_shells();
    // (the batch runner sees each case's canary, whatever the others do)
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        batch_ran(
            &["sh"],
            &[
                "touch ran",
                "exit 3",
                "",
                ": > ran &",
                "x() { ;",
                "exec true",
                "T"
            ],
            dir.path()
        ),
        Some(vec![0, 3, 6])
    );
    // (and that it ran them all: a case killing the batch shell fails)
    assert_eq!(batch_ran(&["sh"], &["kill $$", "T"], dir.path()), None);
    let lines: Vec<&str> = include_str!("sec7_grid.txt")
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .collect();
    assert_eq!(lines.len(), GRID_CASES);
    // (each case runs in every shell: 8 threads, a folder each)
    let expand = |line: &str| -> (String, String) {
        let mut fields = line.split('\t');
        let template = unescape(fields.next().unwrap());
        let values: std::collections::HashMap<String, String> = fields
            .map(|f| {
                let (k, v) = f.split_once('=').unwrap();
                (k.to_owned(), unescape(v))
            })
            .collect();
        let get = |k: &str| {
            values
                .get(k)
                .or_else(|| values.get("*"))
                .cloned()
                .unwrap_or_default()
        };
        let command = expand_command(&template, |k| {
            Some(match k {
                "GAMENAME" | "SYSTEMNAME" => PlaceholderValue::name(get(k)),
                "BASENAME" => PlaceholderValue::raw(get(k)),
                "ROM" => rom_value(&get("ROM")),
                "ROM_RAW" => PlaceholderValue::raw(get("ROM")).path(),
                "STATE_ARGS" => {
                    let args = LaunchArgs {
                        state_slot: Some(1),
                        state_file: Some(get("STATE")),
                        ..LaunchArgs::default()
                    };
                    PlaceholderValue::pieces(args.to_pieces())
                }
                "STATE_FILE" => PlaceholderValue::escaped_path(&get("STATE")).path(),
                // (`OPTION:<key>` as `launch_command_in` takes it)
                _ if k == "OPTION" || is_option_key(k) => PlaceholderValue::option(get("OPTION")),
                "NETPLAY" => PlaceholderValue::pieces(vec![
                    Piece::literal("-netplayip "),
                    Piece::raw(get("NETPLAY")),
                ]),
                "SYSTEM" | "EMULATOR" | "CORE" => PlaceholderValue::config(k.to_lowercase()),
                "HOME" => PlaceholderValue::config("/home/u"),
                // the startup command keeps it for the boot
                "CONTROLLERSCONFIG" if values.contains_key("PAD") => PlaceholderValue::kept(k),
                "CONTROLLERSCONFIG" => pad_value("pad"),
                _ => return None,
            })
        })
        .command;
        let command = match values.get("PAD") {
            Some(pad) if !command.is_empty() => {
                expand_startup_command(&command, &pad_value(pad)).command
            }
            _ => command,
        };
        (format!("{template:?} with {values:?}"), command)
    };
    let ran: Vec<String> = std::thread::scope(|scope| {
        let threads: Vec<_> = lines
            .chunks(lines.len().div_ceil(8))
            .map(|chunk| {
                let (expand, shells) = (&expand, &shells);
                scope.spawn(move || {
                    let dir = tempfile::tempdir().unwrap();
                    let cases: Vec<(String, String)> = chunk.iter().map(|l| expand(l)).collect();
                    let commands: Vec<&str> = cases.iter().map(|(_, c)| c.as_str()).collect();
                    let mut ran = Vec::new();
                    for shell in shells {
                        let indexes = batch_ran(shell, &commands, dir.path())
                            .unwrap_or_else(|| panic!("{shell:?} stopped before the end"));
                        for i in indexes {
                            let (case, command) = &cases[i];
                            ran.push(format!("{shell:?}: {case} gave {command:?}"));
                        }
                    }
                    // and inside Batocera's launch wrapper (its `sh` is bash)
                    if shells.contains(&&["bash"][..]) {
                        let wrapped: Vec<String> = commands
                            .iter()
                            .map(|c| {
                                if c.is_empty() {
                                    String::new()
                                } else {
                                    crate::core::installation::batocera_launch_command(c, &[], None)
                                }
                            })
                            .collect();
                        let wrapped: Vec<&str> = wrapped.iter().map(String::as_str).collect();
                        let indexes = batch_ran(&["bash"], &wrapped, dir.path())
                            .expect("the wrapped batch stopped before the end");
                        for i in indexes {
                            ran.push(format!("bash: {} gave {:?}", cases[i].0, wrapped[i]));
                        }
                    }
                    ran
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect()
    });
    assert!(ran.is_empty(), "{}", ran.join("\n"));
}

/// Runs `commands` with `shell` in `dir`, one shell for all of them, each
/// in a subshell of its own (`eval`ed: a syntax error stops only it): the
/// indexes of those after which the canary `ran` exists (removed then);
/// `None` when the shell did not reach its end (a case killed it: the next
/// ones did not run). Empty commands (refused games) are skipped.
fn batch_ran(shell: &[&str], commands: &[&str], dir: &std::path::Path) -> Option<Vec<usize>> {
    let mut script = String::new();
    for (i, command) in commands.iter().enumerate() {
        if command.is_empty() {
            continue;
        }
        script.push_str(&format!(
            "( eval '{}'; wait ) </dev/null >/dev/null 2>&1\n\
             if [ -e ran ]; then echo {i}; rm -f ran; fi\n",
            command.replace('\'', "'\\''")
        ));
    }
    script.push_str("echo end\n");
    let out = run_in(shell, &script, dir);
    let out = String::from_utf8_lossy(&out.stdout);
    let mut lines: Vec<&str> = out.lines().map(str::trim).collect();
    (lines.pop() == Some("end")).then(|| lines.iter().filter_map(|l| l.parse().ok()).collect())
}

/// Runs `commands` with `shell` in `dir` as [`batch_ran`] does: for each
/// command, whether the canary `ran` exists after it (removed then) and
/// its output (empty commands, refused games, give `(false, "")`); `None`
/// when the shell did not reach its end.
fn batch_outputs(
    shell: &[&str],
    commands: &[&str],
    dir: &std::path::Path,
) -> Option<Vec<(bool, String)>> {
    let mut script = String::new();
    for (i, command) in commands.iter().enumerate() {
        if command.is_empty() {
            continue;
        }
        // (the markers on lines of their own, whatever the case printed)
        script.push_str(&format!(
            "echo; echo '@@{i}'\n\
             ( eval '{}'; wait ) </dev/null 2>/dev/null\n\
             if [ -e ran ]; then echo; echo '@@ran'; rm -f ran; fi\n",
            command.replace('\'', "'\\''")
        ));
    }
    script.push_str("echo; echo '@@end'\n");
    let out = run_in(shell, &script, dir);
    let out = String::from_utf8_lossy(&out.stdout);
    let mut outputs = vec![(false, String::new()); commands.len()];
    let mut current: Option<usize> = None;
    for line in out.lines() {
        match line.strip_prefix("@@") {
            Some("end") => return Some(outputs),
            Some("ran") => {
                if let Some(i) = current {
                    outputs[i].0 = true;
                }
            }
            Some(i) if i.parse::<usize>().is_ok() => current = i.parse().ok(),
            _ => {
                if let Some(i) = current {
                    outputs[i].1.push_str(line);
                    outputs[i].1.push('\n');
                }
            }
        }
    }
    None
}

/// The number of cases of `sec7_grid.txt`.
const GRID_CASES: usize = 4983;

/// One controller named `name` (`%CONTROLLERSCONFIG%`).
fn pad_value(name: &str) -> PlaceholderValue {
    controllers::command_value(&[Some(device(0, name, "g1", "/dev/input/event3"))])
}

/// Batocera's text for one controller named `name`.
fn pad_arguments(name: &str) -> String {
    pad_value(name).text()
}

/// SEC-7 (fifth review, regression): the startup game's stored command
/// keeps `%CONTROLLERSCONFIG%` for the boot as Batocera stores it, and the
/// boot fills it in without reading the command again: Batocera's
/// `emulatorlauncher` line gets its arguments for a ROM holding spaces and
/// parentheses.
#[test]
fn the_startup_command_of_a_rom_with_spaces_launches_at_boot() {
    let rom = "/r/Super Mario World (USA).zip";
    let template = format!(
        "{} %CONTROLLERSCONFIG% -system snes -rom %ROM% -systemname %SYSTEMNAME%",
        argv_program()
    );
    let stored = expand_command(&template, |k| match k {
        "ROM" => Some(rom_value(rom)),
        "SYSTEMNAME" => Some(PlaceholderValue::name("Super Nintendo")),
        "CONTROLLERSCONFIG" => Some(PlaceholderValue::kept(k)),
        _ => None,
    })
    .command;
    // Batocera's own stored text
    assert_eq!(
        stored,
        format!(
            "{} %CONTROLLERSCONFIG% -system snes -rom /r/Super\\ Mario\\ World\\ \\(USA\\).zip \
             -systemname \"Super Nintendo\"",
            argv_program()
        )
    );
    let command = expand_startup_command(&stored, &pad_value("Pad")).command;
    // Batocera's boot: its text in place
    assert_eq!(
        command,
        stored.replace("%CONTROLLERSCONFIG%", &pad_arguments("Pad"))
    );
    let dir = tempfile::tempdir().unwrap();
    for shell in posix_shells() {
        let output = run_in(shell, &command, dir.path());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!(
                "[-p1index][0][-p1guid][g1][-p1name][Pad][-p1devicepath][/dev/input/event3]\
                 [-p1nbbuttons][12][-p1nbhats][1][-p1nbaxes][4]\
                 [-system][snes][-rom][{rom}][-systemname][Super Nintendo]"
            ),
            "{shell:?} {command:?}"
        );
    }
    // no controller (none is open yet at boot): no argument
    let command = expand_startup_command(&stored, &controllers::command_value(&[])).command;
    for shell in posix_shells() {
        let output = run_in(shell, &command, dir.path());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("[-system][snes][-rom][{rom}][-systemname][Super Nintendo]"),
            "{shell:?} {command:?}"
        );
    }
}

/// SEC-7 (third review, 7; sixth review, 1; eighth review, 8): the
/// startup game's `%CONTROLLERSCONFIG%` is filled in at boot by Batocera's
/// text, with backslashes added where it would not hold, or the launch is
/// refused (a stored command holding it inside a script); a copy of it
/// inside a game's name or ROM is not replaced: a pad's name never runs a
/// command, the ROM keeps its path.
#[test]
fn the_startup_controllers_are_repaired_or_refused() {
    let dir = tempfile::tempdir().unwrap();
    let rom6 = "/userdata/roms/snes/Super #2 (USA).zip";
    for (template, name, rom, pad) in [
        (
            "emu %CONTROLLERSCONFIG% -system snes -rom %ROM% -systemname %GAMENAME%",
            "Super Nintendo",
            rom6,
            "8BitDo $(T) `T` \"x\"",
        ),
        ("emu %CONTROLLERSCONFIG% -rom %ROM%", "a", rom6, "8Bit;T;x"),
        (
            "emu \"%CONTROLLERSCONFIG%\" %ROM%",
            "a",
            "/r/a.zip",
            "Pad (USB)",
        ),
        // (a line break inside Batocera's quotes is text)
        ("emu %CONTROLLERSCONFIG% %ROM%", "a", "/r/a.zip", "8Bit\nT"),
    ] {
        let stored = expand_command(template, |k| match k {
            "GAMENAME" => Some(PlaceholderValue::name(name)),
            "ROM" => Some(rom_value(rom)),
            "CONTROLLERSCONFIG" => Some(PlaceholderValue::kept(k)),
            _ => None,
        })
        .command;
        let e = expand_startup_command(&stored, &pad_value(pad));
        assert!(e.refused.is_none(), "{stored:?} {pad:?}: {e:?}");
        for shell in posix_shells() {
            let out = arguments_in(shell, &e.command, &["emu"], dir.path());
            assert!(
                !dir.path().join("ran").exists(),
                "{shell:?} {:?}",
                e.command
            );
            assert!(out.contains(pad), "{shell:?} {out:?}");
            assert!(out.contains(&format!("[{rom}]")), "{shell:?} {out:?}");
        }
    }
    // a pad's name no backslash can carry there: not launched
    for (stored, pad) in [
        ("sh -c \"emu %CONTROLLERSCONFIG% -rom /x\"", "8Bit$(T)"),
        ("emu '%CONTROLLERSCONFIG%' -rom /x", "8Bit's"),
        ("%CONTROLLERSCONFIG% -rom /x", "Pad"),
    ] {
        let e = expand_startup_command(stored, &pad_value(pad));
        assert!(
            e.refused.is_some() && e.command.is_empty(),
            "{stored:?} {pad:?}: {e:?}"
        );
    }
    // a command stored by an earlier version: the arguments as before
    let command = expand_startup_command("emu %CONTROLLERSCONFIG% /r/a\\ b.zip", &pad_value("P"));
    assert_eq!(
        arguments_in(&["sh"], &command.command, &["emu"], dir.path()),
        "emu[-p1index][0][-p1guid][g1][-p1name][P][-p1devicepath][/dev/input/event3]\
         [-p1nbbuttons][12][-p1nbhats][1][-p1nbaxes][4][/r/a b.zip]\n"
    );
    // nothing to fill in: as stored
    assert_eq!(
        expand_startup_command("emu /r/a.zip", &pad_value("P")).command,
        "emu /r/a.zip"
    );
    // a value holding the placeholder is not stored (the boot would fill
    // it in)
    let e = expand_command("emu %CONTROLLERSCONFIG% %GAMENAME%", |k| match k {
        "GAMENAME" => Some(PlaceholderValue::name("x%CONTROLLERSCONFIG%")),
        "CONTROLLERSCONFIG" => Some(PlaceholderValue::kept(k)),
        _ => None,
    });
    assert!(e.refused.is_some());
}

/// The templates RetroPie, Batocera and MiSTer ship (and ES's own
/// examples) run ES's text, byte for byte, for ordinary names.
#[test]
fn shipped_templates_are_not_refused() {
    for (template, expected) in [
        (
            "/opt/retropie/supplementary/runcommand/runcommand.sh 0 _SYS_ nes %ROM%",
            "/opt/retropie/supplementary/runcommand/runcommand.sh 0 _SYS_ nes /r/Sonic\\ \\(USA\\).zip",
        ),
        (
            "emulatorlauncher %CONTROLLERSCONFIG% -system %SYSTEM% -rom %ROM% \
             -gameinfoxml %GAMEINFOXML% -systemname %SYSTEMNAME%",
            "emulatorlauncher -p1index 0 -p1guid g1 -p1name \"Sonic (USA)\" \
             -p1devicepath /dev/input/event3 -p1nbbuttons 12 -p1nbhats 1 -p1nbaxes 4  \
             -system %SYSTEM% -rom /r/Sonic\\ \\(USA\\).zip \
             -gameinfoxml %GAMEINFOXML% -systemname \"Sonic (USA)\"",
        ),
        (
            "mednafen -video.fs 1 %ROM%",
            "mednafen -video.fs 1 /r/Sonic\\ \\(USA\\).zip",
        ),
        (
            "ppsspp --fullscreen --escape-exit \"%ROM_RAW%\"",
            "ppsspp --fullscreen --escape-exit \"/r/Sonic (USA).zip\"",
        ),
        (
            "retroarch -L ~/cores/libretro-fceumm.so %ROM%",
            "retroarch -L ~/cores/libretro-fceumm.so /r/Sonic\\ \\(USA\\).zip",
        ),
        (
            "myemu %OPTION% %ROM%",
            "myemu 'Sonic (USA)' /r/Sonic\\ \\(USA\\).zip",
        ),
        (
            "steam steam://rungameid/$(tail %ROM%)",
            "steam steam://rungameid/$(tail /r/Sonic\\ \\(USA\\).zip)",
        ),
        (
            "mame -rompath \"$(dirname %ROM%)\" %BASENAME%",
            "mame -rompath \"$(dirname /r/Sonic\\ \\(USA\\).zip)\" Sonic \\(USA\\)",
        ),
    ] {
        let e = expansion_with(template, "Sonic (USA)");
        assert_eq!(e.command, expected, "{template:?}");
        assert!(e.refused.is_none(), "{template:?}");
    }
}

/// SEC-7: a ROM whose name holds a tab is launched with its path whether
/// the template writes `%ROM%` bare, in single or in double quotes (ES's
/// backslash before it, kept inside quotes as ES keeps its others); one
/// holding a line break cannot be launched (no backslash carries it).
#[test]
fn rom_with_control_characters() {
    let dir = tempfile::tempdir().unwrap();
    let canary = format!("{}/ran", dir.path().to_str().unwrap());
    let env = setup();
    let path = format!("{}/nes", env.roms);
    fs::create_dir_all(&path).unwrap();
    let names = [
        "a\nb".to_owned(),
        "a\tb".to_owned(),
        "x\ntouch ran\ny".to_owned(),
        "a\rb".to_owned(),
    ];
    for name in &names {
        env.write(&format!("nes/{name}.nes"), "");
    }
    let env_data = SystemEnvironmentData {
        start_path: path.clone(),
        search_extensions: vec![".nes".to_owned()],
        launch_command: format!("{} %ROM% '%ROM%' \"%ROM%\"", argv_program()),
        ..SystemEnvironmentData::default()
    };
    let s = SystemData::new("nes", "Nintendo NES", Rc::new(env_data), "nes", false);
    // (found by their file)
    let by_file = |name: &str| {
        let file = format!("{path}/{name}.nes");
        s.get_root_folder()
            .get_children()
            .iter()
            .find(|c| c.get_path() == file)
            .cloned()
            .unwrap()
    };
    for name in &names {
        let lc = by_file(name).launch_command_in(true, dir.path().to_str().unwrap());
        if name.contains('\n') {
            assert!(lc.command.is_empty(), "{:?}", lc.command);
            continue;
        }
        let rom = format!("{path}/{name}.nes");
        let quoted = rom.replace('\t', "\\\t");
        // (run where the canary `ran` would be made)
        let output = std::process::Command::new("/bin/sh")
            .current_dir(dir.path())
            .arg("-c")
            .arg(&lc.command)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", lc.command);
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("[{rom}][{quoted}][{quoted}]"),
            "{:?}",
            lc.command
        );
    }
    assert!(!std::path::Path::new(&canary).exists());
}

/// SEC-7 (wave 1 review): a `'` in the ROM's path, or in its folder,
/// closed a template's single quotes around `%ROM%` (ES's `\'`), and the
/// next placeholder ran its `;`. Through dash, bash and busybox sh: a
/// placeholder in single quotes whose value holds a `'` refuses the game;
/// every other quoting launches with ES's arguments and runs nothing.
#[test]
fn quotes_in_paths_and_names_never_leave_the_template_s_quotes() {
    let dir = tempfile::tempdir().unwrap();
    let canary = dir.path().join("ran");
    let env = setup();
    let path = format!("{}/it's", env.roms);
    fs::create_dir_all(&path).unwrap();
    let files = ["Kirby's", "x;touch ran #", "a\"b'c `d` $(touch ran)"];
    for file in files {
        env.write(&format!("it's/{file}.nes"), "");
    }
    // each template, and the arguments it gives for a file (`None`: the
    // game is refused)
    type Expected = fn(&str, &str) -> Option<String>;
    let templates: [(&str, Expected); 5] = [
        ("'%ROM%' '%GAMENAME%'", |_, _| None),
        // (a backquote cannot be carried inside double quotes)
        ("\"%ROM%\" \"%BASENAME%\" %GAMENAME%", |_, name| {
            (!name.contains('`')).then(String::new)
        }),
        ("%ROM% %GAMENAME%", |rom, name| {
            Some(format!("[{rom}][{name}]"))
        }),
        // (raw: split at their blanks, as in ES)
        ("%ROM_RAW% %BASENAME%", |rom, name| {
            Some(format!(
                "[{}][{}]",
                rom.replace(' ', "]["),
                name.replace(' ', "][")
            ))
        }),
        ("%SYSTEM% %GAMENAME% '%BASENAME%'", |_, name| {
            (!name.contains('\'')).then(String::new)
        }),
    ];
    for (template, expected) in templates {
        let env_data = SystemEnvironmentData {
            start_path: path.clone(),
            search_extensions: vec![".nes".to_owned()],
            launch_command: format!("{} {template}", argv_program()),
            ..SystemEnvironmentData::default()
        };
        let s = SystemData::new("nes", "Nintendo NES", Rc::new(env_data), "nes", false);
        for file in files {
            let rom = format!("{path}/{file}.nes");
            let game = s
                .get_root_folder()
                .get_children()
                .iter()
                .find(|c| c.get_path() == rom)
                .cloned()
                .unwrap();
            let lc = game.launch_command_in(true, dir.path().to_str().unwrap());
            let expected = expected(&rom, file);
            assert_eq!(
                lc.command.is_empty(),
                expected.is_none(),
                "{:?}",
                lc.command
            );
            for shell in posix_shells() {
                let output = run_in(shell, &lc.command, dir.path());
                if let Some(expected) = expected.as_deref().filter(|e| !e.is_empty()) {
                    assert_eq!(
                        String::from_utf8(output.stdout).unwrap(),
                        expected,
                        "{shell:?} {:?}",
                        lc.command
                    );
                }
                assert!(!canary.exists(), "{shell:?} {:?}", lc.command);
            }
        }
    }
}

#[test]
fn launch_command_expansion() {
    let env = setup();
    let path = format!("{}/nes", env.roms);
    fs::create_dir_all(&path).unwrap();
    env.write("nes/My Game.nes", "");
    let env_data = SystemEnvironmentData {
        start_path: path.clone(),
        search_extensions: vec![".nes".to_owned()],
        launch_command: "emu %SYSTEM% %SYSTEMNAME% %GAMENAME% %EMULATOR%/%CORE% \
                         %HOME% [%NETPLAY%] %OPTION:videomode% %GAMEINFOXML% \
                         %CONTROLLERSCONFIG% %UNKNOWN% %ROM%"
            .to_owned(),
        ..SystemEnvironmentData::default()
    };
    let s = SystemData::new("nes", "Nintendo NES", Rc::new(env_data), "nes", false);
    let game = child(&s, "My Game");
    game.metadata.borrow_mut().set("desc", "Jump");
    system_conf::set("global.videomode", "720p");
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path().to_str().unwrap();

    let home = file_system_util::get_home_path();
    let xml = format!("{tmp}/game.xml");
    let rom = file_system_util::get_escaped_path(&format!("{path}/My Game.nes"));
    // links planted at the shared files are replaced, not followed
    let victim = format!("{tmp}/victim");
    fs::write(&victim, "mine").unwrap();
    std::os::unix::fs::symlink(&victim, &xml).unwrap();
    std::os::unix::fs::symlink(&victim, format!("{tmp}/es_input_players.cfg")).unwrap();
    let lc = game.launch_command_in(true, tmp);
    assert_eq!(fs::read_to_string(&victim).unwrap(), "mine");
    assert_eq!(
        lc.command,
        format!("emu nes \"Nintendo NES\" \"My Game\" / {home} [] 720p {xml}  %UNKNOWN% {rom}")
    );
    // the arguments ES gives
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        arguments_in(&["sh"], &lc.command, &["emu"], dir.path()),
        format!(
            "emu[nes][Nintendo NES][My Game][/][{home}][[]][720p][{xml}][%UNKNOWN%][{}]\n",
            file_system_util::get_generic_path(&format!("{path}/My Game.nes"))
        )
    );
    assert_eq!(lc.rom, rom);
    assert_eq!(
        fs::read_to_string(&xml).unwrap(),
        format!(
            "<?xml version=\"1.0\"?>\n<gameList>\n\t<game>\n\t\t<path>{path}/My Game.nes</path>\n\t\t<name>My Game</name>\n\t\t<desc>Jump</desc>\n\t</game>\n</gameList>\n"
        )
    );
    assert!(std::path::Path::new(&format!("{tmp}/es_input_players.cfg")).exists());

    // the startup game keeps %CONTROLLERSCONFIG%
    assert!(
        game.launch_command_in(false, tmp)
            .command
            .contains(" %CONTROLLERSCONFIG% ")
    );

    // the options engine's placeholders
    system_conf::set("nes.retroarch.video_smooth", "true");
    let template = "emu --appendconfig %RETROARCHCONFIG% %OPTION:videomode% %ROM%";
    let env_data = SystemEnvironmentData {
        start_path: path.clone(),
        search_extensions: vec![".nes".to_owned()],
        launch_command: template.to_owned(),
        ..SystemEnvironmentData::default()
    };
    let s2 = SystemData::new("nes", "Nintendo NES", Rc::new(env_data), "nes", false);
    let lc = child(&s2, "My Game").launch_command_in(true, tmp);
    let cfg = crate::app::custom_features::retroarch_config_path();
    assert_eq!(
        lc.command,
        format!(
            "emu --appendconfig {} 720p {rom}",
            crate::app::custom_features::shell_quote(&cfg.to_string_lossy())
        )
    );
    assert!(
        fs::read_to_string(&cfg)
            .unwrap()
            .contains("video_smooth = \"true\"\n")
    );

    // a game with only its default name: no file
    game.metadata.borrow_mut().set("desc", "");
    let lc = game.launch_command_in(true, tmp);
    assert!(lc.command.contains(" 720p  "));
    assert!(!std::path::Path::new(&xml).exists());
}

#[test]
fn exit_codes_and_messages() {
    assert_eq!(exit_code_of(0), 0);
    assert_eq!(exit_code_of(201 << 8), 201);
    assert_eq!(exit_code_of(-1), -1);
    assert_eq!(exit_code_of(libc::SIGKILL), 128 + libc::SIGKILL);

    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path().to_str().unwrap();
    assert_eq!(get_message_from_exit_code(205, tmp), "CORE IS MISSING");
    assert_eq!(get_message_from_exit_code(250, tmp), "UNKNOWN ERROR : 250");
    fs::write(format!("{tmp}/launch_error.log"), "No BIOS").unwrap();
    assert_eq!(get_message_from_exit_code(299, tmp), "No BIOS");
    assert!(!std::path::Path::new(&format!("{tmp}/launch_error.log")).exists());
    assert_eq!(get_message_from_exit_code(42, tmp), "UNKNOWN ERROR : 42");
}

#[test]
fn launch_statistics_and_game_time() {
    let env = setup();
    let s = add_system(&env, "nes", &["g.nes"]);
    crate::app::collection_system_manager::ensure_init_for_tests();
    let game = child(&s, "g");
    game.add_game_time(9);
    assert_eq!(game.metadata.borrow().get("gametime"), "0");
    game.add_game_time(10);
    game.add_game_time(95);
    assert_eq!(game.metadata.borrow().get("gametime"), "105");

    // a successful launch counts; a failing one does not
    let launch = |command: &str| {
        let env_data = SystemEnvironmentData {
            start_path: s.get_start_path().to_owned(),
            search_extensions: vec![".nes".to_owned()],
            launch_command: command.to_owned(),
            ..SystemEnvironmentData::default()
        };
        let sys = SystemData::new("nes", "nes", Rc::new(env_data), "nes", false);
        let game = child(&sys, "g");
        let ok = game.launch_game();
        let playcount = game.metadata.borrow().get("playcount").to_owned();
        (ok, playcount)
    };
    assert_eq!(launch("true"), (true, "1".to_owned()));
    assert_eq!(launch("exit 3"), (false, "0".to_owned()));
}

#[test]
fn the_music_of_the_game_system_comes_back_after_a_launch() {
    use crate::app::views::view_controller::test_util::Music;
    use crate::core::audio_manager;

    let env = setup();
    let s = add_system(&env, "nes", &["g.nes"]);
    crate::app::collection_system_manager::ensure_init_for_tests();
    let _music = Music::install(&["nes"]);
    settings::set_bool("audio.persystem", true);
    // the system shown already: its playlist is not reloaded
    audio_manager::change_playlist(&s.get_theme(), s.get_theme_folder(), false);
    audio_manager::stop_music(false);
    audio_manager::change_playlist(&s.get_theme(), s.get_theme_folder(), false);
    assert_eq!(Music::playing(), None);

    // the launch released the audio; its end forces the system's playlist
    assert!(child(&s, "g").launch_game());
    assert!(audio_manager::is_initialized());
    assert_eq!(Music::playing().as_deref(), Some("nes"));

    // without background music: nothing plays
    settings::set_bool("audio.bgmusic", false);
    assert!(child(&s, "g").launch_game());
    assert!(audio_manager::is_initialized());
    assert_eq!(Music::playing(), None);
}

#[test]
fn languages_and_regions_stay_in_memory() {
    let env = setup();
    let s = add_system(&env, "nes", &["Game (Europe) (Fr,De).nes", "Other.nes"]);
    let game = child(&s, "Game (Europe) (Fr,De)");
    game.detect_language_and_region(false);
    let md = game.metadata.borrow();
    assert_eq!(md.get("lang"), "fr,de");
    assert_eq!(md.get("region"), "eu");
    assert!(!md.was_changed());
    drop(md);

    // kept unless overwritten
    game.metadata.borrow_mut().set("region", "us");
    game.detect_language_and_region(false);
    assert_eq!(game.metadata.borrow().get("region"), "us");
    game.detect_language_and_region(true);
    assert_eq!(game.metadata.borrow().get("region"), "eu");

    let other = child(&s, "Other");
    other.detect_language_and_region(false);
    assert_eq!(other.metadata.borrow().get("lang"), "en");
    assert_eq!(other.metadata.borrow().get("region"), "");

    // REDETECT (D21) keeps them for the gamelist
    other.metadata.borrow_mut().reset_changed_flag();
    let changed = crate::app::gamelist::redetect_languages_and_regions(&s, |g| {
        g.redetect_language_and_region()
    });
    // "Game" moved back from "us" to "eu" earlier; "Other" is unchanged
    assert_eq!(changed, 0);
    assert!(!other.metadata.borrow().was_changed());
    game.metadata.borrow_mut().set("region", "jp");
    let changed = crate::app::gamelist::redetect_languages_and_regions(&s, |g| {
        g.redetect_language_and_region()
    });
    assert_eq!(changed, 1);
    assert!(game.metadata.borrow().was_changed());
    assert_eq!(game.metadata.borrow().get("region"), "eu");
}

#[test]
fn multi_file_games_are_deleted_whole() {
    let env = setup();
    env.write(
        "psx/Game.m3u",
        "# discs\nGame (Disc 1).cue\n\nsub\\Game (Disc 2).cue\n",
    );
    env.write(
        "psx/Game (Disc 1).cue",
        "FILE \"Game (Disc 1).bin\" BINARY\n  TRACK 01 MODE2/2352\n",
    );
    env.write("psx/Game (Disc 1).bin", "");
    env.write("psx/sub/Game (Disc 2).cue", "");
    env.write("psx/Other.ccd", "");
    env.write("psx/dir game/a.bin", "");
    // the members stay in the list (they are hidden by default)
    settings::set_bool("RemoveMultiDiskContent", false);
    let s = system_with(&env, "psx", &[".m3u", ".cue", ".ccd", ".gdi"], &[]);
    let root = format!("{}/psx", env.roms);

    let m3u = child(&s, "Game");
    assert!(m3u.has_content_files());
    assert_eq!(
        m3u.get_content_files(),
        [
            format!("{root}/Game (Disc 1).cue"),
            format!("{root}/sub/Game (Disc 2).cue"),
        ]
    );
    let cue = child(&s, "Game (Disc 1)");
    assert_eq!(
        cue.get_content_files(),
        [format!("{root}/Game (Disc 1).bin")]
    );
    let ccd = child(&s, "Other");
    assert_eq!(ccd.get_content_files().len(), 4);

    m3u.delete_game_files();
    assert!(!std::path::Path::new(&format!("{root}/Game.m3u")).exists());
    assert!(!std::path::Path::new(&format!("{root}/Game (Disc 1).cue")).exists());
    assert!(!std::path::Path::new(&format!("{root}/sub/Game (Disc 2).cue")).exists());
    // not a member of the .m3u itself
    assert!(std::path::Path::new(&format!("{root}/Game (Disc 1).bin")).exists());

    // a system with one extension: members are not deleted
    env.write("single/x.cue", "FILE \"x.bin\" BINARY\n");
    let single = system_with(&env, "single", &[".cue"], &[]);
    assert!(!child(&single, "x").has_content_files());
}

/// ES bug fixed (SEC3-1): DELETE GAME removes only the media and content
/// files inside the system's folders (or ES's scraped media folder), never
/// what an absolute path or a `..` leads to.
#[test]
fn deleting_a_game_keeps_files_outside_its_system() {
    let env = setup();
    let outside = format!("{}/../outside", env.roms);
    fs::create_dir_all(&outside).unwrap();
    let exists = |p: &str| std::path::Path::new(p).exists();
    let victim = |name: &str| {
        let p = format!("{outside}/{name}");
        fs::write(&p, "keep").unwrap();
        p
    };

    // a `../` line of a .m3u, and an absolute one
    let m3u_up = victim("m3u-up.bin");
    let m3u_abs = victim("m3u-abs.bin");
    env.write(
        "psx/Set.m3u",
        &format!("Game.cue\n../../outside/m3u-up.bin\n{m3u_abs}\n"),
    );
    env.write("psx/Game.cue", "");
    // a .cue `FILE "../x"`
    let cue_up = victim("cue-up.bin");
    env.write(
        "psx/Disc.cue",
        "FILE \"../../outside/cue-up.bin\" BINARY\nFILE \"Disc.bin\" BINARY\n",
    );
    env.write("psx/Disc.bin", "");
    // a link inside the system's folder to a file outside
    let linked = victim("linked.bin");
    env.write("psx/Linked.cue", "FILE \"Linked.bin\" BINARY\n");
    std::os::unix::fs::symlink(&linked, format!("{}/psx/Linked.bin", env.roms)).unwrap();

    settings::set_bool("RemoveMultiDiskContent", false);
    let s = system_with(&env, "psx", &[".m3u", ".cue"], &[]);
    let root = format!("{}/psx", env.roms);

    child(&s, "Set").delete_game_files();
    assert!(!exists(&format!("{root}/Set.m3u")));
    assert!(!exists(&format!("{root}/Game.cue")));
    assert!(exists(&m3u_up));
    assert!(exists(&m3u_abs));

    child(&s, "Disc").delete_game_files();
    assert!(!exists(&format!("{root}/Disc.cue")));
    assert!(!exists(&format!("{root}/Disc.bin")));
    assert!(exists(&cue_up));

    child(&s, "Linked").delete_game_files();
    assert!(!exists(&format!("{root}/Linked.cue")));
    assert!(fs::symlink_metadata(format!("{root}/Linked.bin")).is_ok());
    assert!(exists(&linked));

    // media: an absolute path outside is kept; the system's own media and
    // ES's scraped media of the system are deleted
    env.write("psx/Other.cue", "");
    let s = system_with(&env, "psx", &[".m3u", ".cue"], &[]);
    let game = child(&s, "Other");
    let media_abs = victim("image.png");
    game.delete_owned_file(&media_abs);
    assert!(exists(&media_abs));
    let media_up = format!("{root}/images/../../../outside/image.png");
    env.write("psx/images/x.png", "");
    game.delete_owned_file(&media_up);
    assert!(exists(&media_abs));
    game.delete_owned_file(&format!("{root}/images/x.png"));
    assert!(!exists(&format!("{root}/images/x.png")));
    let home = file_system_util::get_home_path();
    let scraped = format!("{home}/.emulationstation/downloaded_images/psx/Other.png");
    fs::create_dir_all(file_system_util::get_parent(&scraped)).unwrap();
    fs::write(&scraped, "").unwrap();
    game.delete_owned_file(&scraped);
    assert!(!exists(&scraped));
    // another system's scraped media is not this game's
    let foreign = format!("{home}/.emulationstation/downloaded_images/snes/Other.png");
    fs::create_dir_all(file_system_util::get_parent(&foreign)).unwrap();
    fs::write(&foreign, "").unwrap();
    game.delete_owned_file(&foreign);
    assert!(exists(&foreign));
    // a folder is never removed as a media
    game.delete_owned_file(&format!("{root}/images"));
    assert!(exists(&format!("{root}/images")));
}

#[test]
fn mister_system_files_are_never_game_files() {
    use std::path::Path;
    assert!(super::is_mister_system_file(Path::new("/media/fat/MiSTer")));
    assert!(super::is_mister_system_file(Path::new(
        "/media/fat/menu.rbf"
    )));
    assert!(super::is_mister_system_file(Path::new(
        "/media/fat/linux/linux.img"
    )));
    assert!(!super::is_mister_system_file(Path::new(
        "/media/fat/games/PSX/x.bin"
    )));
    assert!(!super::is_mister_system_file(Path::new(
        "/media/fat/MiSTer.ini.bak"
    )));
}

#[test]
fn directory_games_are_deleted_whole() {
    let env = setup();
    env.write("dos/Game.pc/run.bat", "");
    let s = system_with(&env, "dos", &[".pc"], &[]);
    let game = child(&s, "Game");
    assert_eq!(game.get_type(), FileType::Game);
    assert_eq!(game.get_content_files().len(), 1);
    game.delete_game_files();
    assert!(!std::path::Path::new(&format!("{}/dos/Game.pc", env.roms)).exists());
}

#[test]
fn startup_game() {
    let env = setup();
    let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
    let (a, b) = (child(&s, "a"), child(&s, "b"));
    assert!(!a.is_startup_game());
    a.set_startup_game(true);
    assert!(a.is_startup_game());
    assert_eq!(system_conf::get(STARTUP_GAME_PATH_KEY), a.get_path());
    assert_eq!(system_conf::get(STARTUP_GAME_CMD_KEY), "true");
    // switching another game off leaves it
    b.set_startup_game(false);
    assert!(a.is_startup_game());
    a.set_startup_game(false);
    assert_eq!(system_conf::get(STARTUP_GAME_PATH_KEY), "");
    assert_eq!(system_conf::get(STARTUP_GAME_CMD_KEY), "");
}

fn device(index: i32, name: &str, guid: &str, path: &str) -> PlayerDevice {
    PlayerDevice {
        index,
        guid: guid.to_owned(),
        name: name.to_owned(),
        path: path.to_owned(),
        device_path: path.to_owned(),
        nb_buttons: 12,
        nb_hats: 1,
        nb_axes: 4,
        config: None,
    }
}

#[test]
fn players_get_their_controllers() {
    let devices = vec![
        device(0, "Pad", "g1", "/dev/input/event3"),
        device(1, "Stick", "g2", "/dev/input/event1"),
        device(2, "Pad", "g3", "/dev/input/event2"),
    ];
    let names = |players: &[Option<PlayerDevice>]| -> Vec<i32> {
        players
            .iter()
            .map(|p| p.as_ref().map_or(-1, |d| d.index))
            .collect()
    };

    // nothing set: path order
    let players = controllers::assign_players(devices.clone(), |_| String::new());
    assert_eq!(names(&players), [1, 2, 0, -1, -1, -1, -1, -1]);
    assert_eq!(
        controllers::command_line(&players[..1]),
        "-p1index 1 -p1guid g2 -p1name \"Stick\" -p1devicepath /dev/input/event1 \
         -p1nbbuttons 12 -p1nbhats 1 -p1nbaxes 4 "
    );
    // the device node, not the sort path (the USB parent in sysfs)
    let mut usb = device(5, "Arcade", "g5", "/sys/devices/usb1/1-1/1-1.3/1-1.3:1.0");
    usb.device_path = "/dev/input/event7".to_owned();
    assert_eq!(
        controllers::command_line(&[Some(usb)]),
        "-p1index 5 -p1guid g5 -p1name \"Arcade\" -p1devicepath /dev/input/event7 \
         -p1nbbuttons 12 -p1nbhats 1 -p1nbaxes 4 "
    );
    // a device known only by its index@guid key has no device path
    let keyed = [Some(device(4, "Wii", "g4", "0004@g4"))];
    assert_eq!(
        controllers::command_line(&keyed),
        "-p1index 4 -p1guid g4 -p1name \"Wii\" -p1nbbuttons 12 -p1nbhats 1 -p1nbaxes 4 "
    );

    // P1 by name and GUID, P2 by name, P3 by path
    let players = controllers::assign_players(devices.clone(), |key| {
        match key {
            "INPUT P1NAME" => "Pad",
            "INPUT P1GUID" => "g3",
            "INPUT P2NAME" => "Stick",
            "INPUT P3PATH" => "/dev/input/event3",
            _ => "",
        }
        .to_owned()
    });
    assert_eq!(names(&players), [2, 1, 0, -1, -1, -1, -1, -1]);

    // a player set on P4 only moves up to P1
    let players = controllers::assign_players(vec![devices[0].clone()], |key| {
        if key == "INPUT P4PATH" {
            "/dev/input/event3".to_owned()
        } else {
            String::new()
        }
    });
    assert_eq!(names(&players), [0, -1, -1, -1, -1, -1, -1, -1]);
}

#[test]
fn arcade_and_controller_flags_are_looked_up_once() {
    use crate::app::file_filter_index::GameTrait;
    use crate::app::platform_id::PlatformId;

    let env = setup();
    // an arcade system: the sets of the bundled databases
    let path = format!("{}/mame", env.roms);
    fs::create_dir_all(&path).unwrap();
    for f in ["18wheelr.zip", "cannballv.zip", "sf2.zip"] {
        env.write(&format!("mame/{f}"), "");
    }
    let env_data = SystemEnvironmentData {
        start_path: path,
        search_extensions: vec![".zip".to_owned()],
        launch_command: "true".to_owned(),
        platform_ids: vec![PlatformId::Arcade],
        ..SystemEnvironmentData::default()
    };
    let mame = SystemData::new("mame", "mame", Rc::new(env_data), "mame", false);
    // (MAME sets are named after the MAME names: found by file)
    let set = |stem: &str| {
        mame.get_root_folder()
            .get_children()
            .iter()
            .find(|c| c.get_path().ends_with(&format!("/{stem}.zip")))
            .cloned()
            .unwrap()
    };
    let wheel = set("18wheelr");
    assert!(wheel.is_wheel_game());
    assert!(!wheel.is_lightgun_game() && !wheel.is_vertical_arcade_game());
    assert_eq!(
        wheel.arcade_flags.get() & ARCADE_FLAGS_KNOWN,
        ARCADE_FLAGS_KNOWN
    );
    assert!(set("cannballv").is_vertical_arcade_game());
    assert_eq!(set("sf2").arcade_rom_flags().0, 0);

    // other systems: the gamesdb.xml ids their names contain
    let nes = system_with(&env, "nes", &[".nes"], &["Gotcha! (USA).nes", "Zelda.nes"]);
    let gotcha = child(&nes, "Gotcha! (USA)");
    assert!(gotcha.is_lightgun_game());
    assert!(!child(&nes, "Zelda").is_lightgun_game());
    // never vertical outside arcade systems
    assert!(!gotcha.is_vertical_arcade_game());

    // a collection entry answers for its source
    let entry = FileData::new_collection(&gotcha, &nes);
    assert!(entry.is_lightgun_game());

    // the filter index's provider
    assert!(FileData::game_trait(&gotcha, GameTrait::Lightgun));
    assert!(!FileData::game_trait(&gotcha, GameTrait::Wheel));
    assert!(FileData::game_trait(&wheel, GameTrait::Wheel));
    assert!(!FileData::game_trait(&gotcha, GameTrait::Achievements));
}

#[test]
fn save_state_placeholders_and_the_end_of_a_game() {
    use crate::app::save_states;
    use crate::app::views::view_controller::test_util::{load_systems, unload_systems};

    let env = setup();
    save_states::reset();
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path().to_str().unwrap();

    // free when unused: without es_savestates.cfg the placeholders are
    // empty
    let env_data = SystemEnvironmentData {
        start_path: format!("{}/nes", env.roms),
        search_extensions: vec![".nes".to_owned()],
        launch_command: "emu [%STATE_ARGS%,%STATE_SLOT%,%STATE_FILE%,%AUTOSAVE%] %ROM%".to_owned(),
        ..SystemEnvironmentData::default()
    };
    env.write("nes/g.nes", "");
    let nes = SystemData::new("nes", "nes", Rc::new(env_data), "nes", false);
    let lc = child(&nes, "g").launch_command_in(true, tmp);
    assert!(lc.command.starts_with("emu [,,,] "), "{}", lc.command);

    // two emulators keeping states, each with its own command
    let home = file_system_util::get_home_path();
    fs::write(
        format!("{home}/.emulationstation/es_savestates.cfg"),
        r#"<savestates>
           <emulator name="libretro" directory="{{system}}" file="{{romfilename}}.state{{slot}}" incremental="true"/>
           <emulator name="mednafen" directory="{{system}}/mdfn" file="{{romfilename}}.mc{{slot}}"/>
           </savestates>"#,
    )
    .unwrap();
    save_states::reset();
    env.write("snes/Mario.nes", "");
    let systems = load_systems(
        &env,
        &[(
            "snes",
            "<emulators>\
             <emulator name=\"libretro\" command=\"true ra %STATE_ARGS% [%STATE_SLOT%,%STATE_FILE%,%AUTOSAVE%] %EMULATOR%/%CORE%\">\
             <cores><core default=\"true\">snes9x</core></cores></emulator>\
             <emulator name=\"mednafen\" command=\"true mdfn %STATE_FILE% %EMULATOR%\"/>\
             </emulators>",
        )],
    );
    let saves = format!("{}/saves/snes", file_system_util::get_parent(&home));
    fs::create_dir_all(format!("{saves}/mdfn")).unwrap();
    fs::write(format!("{saves}/Mario.state1"), "").unwrap();
    fs::write(format!("{saves}/mdfn/Mario.mc1"), "").unwrap();
    let mario = child(&systems[0], "Mario");

    // a plain launch: the game's emulator, the next free slot
    let plain = "true ra -state_slot 2 [2,,] libretro/snes9x";
    assert_eq!(mario.launch_command_in(true, tmp).command, plain);

    // a state of the other emulator, picked in the manager: that
    // emulator's command, the state's file
    let state = save_states::get_save_states(&mario)
        .into_iter()
        .find(|s| s.config.as_ref().is_some_and(|c| c.emulator == "mednafen"))
        .unwrap();
    save_states::launch_from(&mario, (*state).clone());
    assert_eq!(save_states::take_launched_for_tests().len(), 1);
    let file = file_system_util::get_escaped_path(&format!("{saves}/mdfn/Mario.mc1"));
    assert_eq!(
        mario.launch_command_in(true, tmp).command,
        format!("true mdfn {file} mednafen")
    );

    // the startup command keeps no state
    assert_eq!(
        mario.launch_command_in(false, tmp).command,
        "true ra  [,,] libretro/snes9x"
    );

    // the end of the game forgets the picked state
    assert!(mario.launch_game());
    assert!(save_states::pending_for_tests().is_none());
    assert_eq!(mario.launch_command_in(true, tmp).command, plain);

    fs::remove_file(format!("{home}/.emulationstation/es_savestates.cfg")).unwrap();
    save_states::reset();
    unload_systems();
}

/// MiSTer mode: a light gun game asks for the light gun set up only while
/// a gun Main_MiSTer knows is plugged in.
#[test]
fn a_light_gun_game_with_a_gun_asks_for_the_light_gun_core() {
    use crate::core::gun_manager::{self, AxisRange, OpenedGun};
    use crate::core::input_manager::light_guns::GunKind;
    use crate::core::input_manager::sysfs;

    fn open(devnode: &str) -> Option<OpenedGun> {
        let range = AxisRange {
            minimum: 0,
            maximum: 100,
        };
        devnode.starts_with("/dev/input/event").then(|| OpenedGun {
            fd: std::os::fd::OwnedFd::from(crate::core::sys::EventFd::new().unwrap()),
            name: "SindenLightgun".to_owned(),
            x_range: range,
            y_range: range,
            x: 50,
            y: 50,
        })
    }
    let ids = |choice: &crate::app::mister::launcher::GameChoice| -> Vec<(GunKind, (u16, u16))> {
        choice.guns.iter().map(|g| (g.kind, g.ids)).collect()
    };

    let env = setup();
    let nes = system_with(
        &env,
        "nes",
        &[".nes"],
        &["Duck Hunt (World).nes", "Zelda.nes"],
    );
    let duck = child(&nes, "Duck Hunt (World)");
    let zelda = child(&nes, "Zelda");
    // no gun
    assert!(duck.mister_launch_choice().guns.is_empty());

    // a Sinden, found by its USB ids (MiSTer Linux has no gun rules)
    let tree = tempfile::tempdir().unwrap();
    sysfs::fake::add_event(tree.path(), 6, false, "usb1/1-1", "E:ID_INPUT=1\n", None);
    sysfs::fake::set_input_ids(tree.path(), 6, 0x16c0, 0x0f39);
    sysfs::fake::set_abs_xy(tree.path(), 6, true);
    sysfs::set_test_root(Some(tree.path().to_path_buf()));
    gun_manager::set_test_opener(Some(open));
    gun_manager::init();
    assert!(gun_manager::has_sinden());
    let choice = duck.mister_launch_choice();
    assert!(choice.has_sinden());
    assert_eq!(choice.core, duck.mister_choice().core);
    // the gun's ids for its input maps; Duck Hunt's gun names no peripheral
    assert_eq!(ids(&choice), [(GunKind::Sinden, (0x16c0, 0x0f39))]);
    assert_eq!(choice.gun_type, None);
    // a Justifier game
    let psx = system_with(&env, "psx", &[".cue"], &["Lethal Enforcers (USA).cue"]);
    let lethal = child(&psx, "Lethal Enforcers (USA)").mister_launch_choice();
    assert!(lethal.has_sinden());
    assert_eq!(lethal.gun_type, Some("justifier"));
    let zelda_choice = zelda.mister_launch_choice();
    assert!(zelda_choice.guns.is_empty());
    // the startup game keeps its plain choice
    assert!(duck.mister_choice().guns.is_empty());
    gun_manager::deinit();

    // a GunCon 2 instead: the same set up, without the Sinden build
    std::fs::remove_file(tree.path().join("sys/class/input/event6")).unwrap();
    sysfs::fake::add_event(tree.path(), 7, false, "usb1/1-2", "E:ID_INPUT=1\n", None);
    sysfs::fake::set_input_ids(tree.path(), 7, 0x0b9a, 0x016a);
    sysfs::fake::set_abs_xy(tree.path(), 7, true);
    gun_manager::init();
    assert!(!gun_manager::has_sinden());
    let choice = duck.mister_launch_choice();
    assert!(!choice.has_sinden());
    assert_eq!(ids(&choice), [(GunKind::GunCon2, (0x0b9a, 0x016a))]);
    gun_manager::deinit();

    // a gun Main_MiSTer has no quirk for (an AE lightgun): nothing
    std::fs::remove_file(tree.path().join("sys/class/input/event7")).unwrap();
    sysfs::fake::add_event(tree.path(), 8, false, "usb1/1-3", "E:ID_INPUT=1\n", None);
    sysfs::fake::set_input_ids(tree.path(), 8, 0x2341, 0x8037);
    sysfs::fake::set_name(tree.path(), 8, "Arduino LLC Arduino Micro Mouse");
    sysfs::fake::set_abs_xy(tree.path(), 8, true);
    gun_manager::init();
    assert_eq!(gun_manager::gun_count(), 1);
    assert!(duck.mister_launch_choice().guns.is_empty());

    gun_manager::deinit();
    gun_manager::set_test_opener(None);
    sysfs::set_test_root(None);
}

/// Degauss's FOLDER ARTWORK FROM A SINGLE GAME.
#[test]
fn a_folder_shows_its_only_picture() {
    let env = setup();
    crate::app::collection_system_manager::ensure_init_for_tests();
    let system = add_system(&env, "nes", &["d/a.nes", "d/b.nes", "d/sub/c.nes"]);
    let folder = child(&system, "d");
    let find = |name: &str| {
        folder
            .get_files_recursive(FileType::Game.mask(), false)
            .into_iter()
            .find(|f| f.get_name() == name)
            .unwrap()
    };
    let (a, b, c) = (find("a"), find("b"), find("c"));
    let set = |f: &FileDataRef, key: &str, value: &str| f.metadata.borrow_mut().set(key, value);
    set(&c, "image", "/art/c.png");

    // off: ES's folder
    settings::set_bool("FolderArtworkFromGame", false);
    assert!(folder.folder_artwork_game().is_none());
    assert_eq!(folder.get_shown_image_path(), "");

    // one picture, in a sub-folder, beside games without any
    settings::set_bool("FolderArtworkFromGame", true);
    assert!(folder.folder_artwork_game().unwrap() == c);
    assert_eq!(folder.get_shown_image_path(), "/art/c.png");
    assert_eq!(folder.get_shown_thumbnail_path(), "/art/c.png");
    // what is deleted, scraped and saved does not change
    assert_eq!(folder.get_image_path(), "");
    assert_eq!(folder.metadata.borrow().get("image"), "");

    // two pictures; the second one hidden
    set(&a, "image", "/art/a.png");
    assert!(folder.folder_artwork_game().is_none());
    set(&a, "hidden", "true");
    assert!(folder.folder_artwork_game().unwrap() == c);
    set(&a, "hidden", "false");

    // one picture shared: by all the games only
    set(&a, "image", "/art/c.png");
    assert!(folder.folder_artwork_game().is_none());
    set(&b, "image", "/art/c.png");
    assert_eq!(folder.get_shown_image_path(), "/art/c.png");

    // the folder's own image wins
    set(&folder, "image", "/art/d.png");
    assert_eq!(folder.get_shown_image_path(), "/art/d.png");
    settings::set_bool("FolderArtworkFromGame", false);
}
