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
        expand_command(t, |k, _| match k {
            "ROM" => Some("/r/a%BASENAME%.nes".to_owned()),
            "BASENAME" => Some("a".to_owned()),
            _ => None,
        })
    };
    // a value is not expanded again
    assert_eq!(expand("emu %ROM% %BASENAME%"), "emu /r/a%BASENAME%.nes a");
    // unknown names and lone '%' are kept
    assert_eq!(expand("%foo%BASENAME% 100% x"), "%fooa 100% x");
    assert_eq!(expand("%%ROM%"), "%/r/a%BASENAME%.nes");
    assert_eq!(expand("plain"), "plain");

    let bare = |name: &str| format_command_line_argument(name, Quoting::Bare);
    assert_eq!(bare("Sonic"), "Sonic");
    assert_eq!(bare("Sonic \"2\" X"), "\"Sonic \\\"2\\\" X\"");
    // unchanged for the plain names
    assert_eq!(bare("Pokémon"), "Pokémon");
    assert_eq!(bare("Sonic 2"), "\"Sonic 2\"");
    assert_eq!(bare(""), "");
    // Batocera bug fixed: shell syntax is quoted
    assert_eq!(bare("a;b"), "\"a;b\"");
    assert_eq!(bare("a $(b)"), "\"a \\$(b)\"");
}

/// The quoting the template puts around each placeholder, as `sh` reads
/// it.
#[test]
fn placeholders_know_their_quoting() {
    let quoting = |t: &str| {
        let mut seen = Vec::new();
        expand_command(t, |k, q| {
            (k == "P").then(|| {
                seen.push(q);
                String::new()
            })
        });
        seen
    };
    use Quoting::{Bare, Double, Single};
    assert_eq!(quoting("emu %P% \"%P%\" '%P%'"), [Bare, Double, Single]);
    assert_eq!(quoting("emu --title=\"x %P% y\" %P%"), [Double, Bare]);
    // quotes of the other kind, escaped quotes
    assert_eq!(quoting("emu \"it's %P%\" 'say \"%P%'"), [Double, Single]);
    assert_eq!(
        quoting("emu \\\"%P% \"a\\\"%P%\" 'a\\'%P%"),
        [Bare, Double, Bare]
    );
    // an unknown placeholder is template text
    assert_eq!(quoting("\"%P%\" %Q\"% %P%"), [Double, Double]);

    // SEC-7: the values inserted change the quoting the shell is in (a raw
    // value's quote, ES's `\'` closing single quotes)
    let quoting_after = |t: &str, raw: &str| {
        let mut seen = Vec::new();
        expand_command(t, |k, q| match k {
            "P" => {
                seen.push(q);
                Some(String::new())
            }
            "RAW" => Some(raw.to_owned()),
            _ => None,
        });
        seen
    };
    assert_eq!(quoting_after("emu %RAW% %P%", "a'b"), [Single]);
    assert_eq!(quoting_after("emu %RAW% %P%", "a\"b"), [Double]);
    assert_eq!(quoting_after("emu '%RAW%' %P%", "it\\'s"), [Single]);
    assert_eq!(quoting_after("emu '%RAW%' '%P%'", "it\\'s"), [Bare]);
    assert_eq!(quoting_after("emu %RAW% %P%", "a\\'b"), [Bare]);
}

/// SEC-7: a value that changes the shell's quoting (a raw placeholder
/// holding a quote, ES's `\'` in `'%ROM%'`) no longer leaves the later
/// placeholders escaped for the wrong quotes: through dash, bash and
/// busybox sh, no name runs a command.
#[test]
fn later_placeholders_follow_the_quoting_values_leave() {
    let dir = tempfile::tempdir().unwrap();
    let canary = format!("{}/ran", dir.path().to_str().unwrap());
    let name = format!("x;touch {canary} #");
    // (a raw value is the configuration's: its quotes, not its commands)
    let raws = ["it's", "a\"b", "a'b'c\"d", "it\\'s"];
    let templates = [
        "emu %RAW% '%GAMENAME%'",
        "emu %RAW% \"%GAMENAME%\"",
        "emu %RAW% %GAMENAME%",
        "emu '%RAW%' '%GAMENAME%'",
        "emu \"%RAW%\" \"%GAMENAME%\" '%BASENAME%' %BASENAME%",
    ];
    for shell in [&["sh"][..], &["dash"], &["bash"], &["busybox", "sh"]] {
        let present = std::process::Command::new(shell[0])
            .args(&shell[1..])
            .args(["-c", "true"])
            .output()
            .is_ok_and(|o| o.status.success());
        if !present {
            continue;
        }
        for template in templates {
            for raw in raws {
                let command = expand_command(template, |k, q| match k {
                    "RAW" => Some(raw.to_owned()),
                    "GAMENAME" => Some(format_command_line_argument(&name, q)),
                    "BASENAME" => Some(escape_basename(&name, q)),
                    _ => None,
                });
                // (`emu` is no program: the shell's error is expected)
                std::process::Command::new(shell[0])
                    .args(&shell[1..])
                    .arg("-c")
                    .arg(&command)
                    .current_dir(dir.path())
                    .output()
                    .unwrap();
                assert!(
                    !std::path::Path::new(&canary).exists(),
                    "{shell:?} {command:?}"
                );
            }
        }
    }
}

/// `sh <script>`: a program printing its arguments as `[argument]...`, for
/// the templates of the tests (`printf` and a value in one command are
/// refused: SEC-7).
fn argv_program() -> String {
    static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SCRIPT
        .get_or_init(|| {
            let dir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
            let path = dir.path().join("argv");
            fs::write(&path, "for a; do printf '[%s]' \"$a\"; done\n").unwrap();
            format!("sh {}", path.to_str().unwrap())
        })
        .clone()
}

/// What `sh` gives a program for `arg`, as `[argument]...`.
fn shell_arguments(arg: &str) -> String {
    let output = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("printf '[%s]' {arg}"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{arg:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Batocera bugs fixed: `%GAMENAME%` / `%SYSTEMNAME%` and the controller
/// names of `%CONTROLLERSCONFIG%` reach the program as one argument, as
/// is, whatever shell syntax they hold.
#[test]
fn names_reach_the_command_verbatim() {
    let dir = tempfile::tempdir().unwrap();
    let canary = format!("{}/ran", dir.path().to_str().unwrap());
    let names = [
        "Sonic".to_owned(),
        "Sonic \"2\" X".to_owned(),
        "Pokémon: Red & Blue (USA)".to_owned(),
        "Sonic;touch".to_owned(),
        format!("Sonic $(touch {canary})"),
        format!("Sonic `touch {canary}`"),
        format!("a\\\" ; touch {canary} ; \"|x\n'y' * ? ~z #w"),
    ];
    for name in &names {
        assert_eq!(
            shell_arguments(&format_command_line_argument(name, Quoting::Bare)),
            format!("[{name}]")
        );
        // SEC-7: inside the template's own quotes, the same argument
        let template = format!(
            "{} %GAMENAME% \"%GAMENAME%\" '%GAMENAME%' \
             \"--title=%GAMENAME%\" '--title='%GAMENAME%",
            argv_program()
        );
        let command = expand_command(&template, |k, q| {
            (k == "GAMENAME").then(|| format_command_line_argument(name, q))
        });
        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg(&command)
            .output()
            .unwrap();
        assert!(output.status.success(), "{command:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("[{name}][{name}][{name}][--title={name}][--title={name}]"),
        );
        let mut pad = device(0, name, "g1", "/dev/input/event3");
        pad.nb_buttons = 1;
        assert_eq!(
            shell_arguments(&controllers::command_line(&[Some(pad)])),
            format!(
                "[-p1index][0][-p1guid][g1][-p1name][{name}][-p1devicepath]\
                 [/dev/input/event3][-p1nbbuttons][1][-p1nbhats][1][-p1nbaxes][4]"
            )
        );
    }
    assert!(!std::path::Path::new(&canary).exists());
}

/// ES bug fixed (S11, SEC-7): `%BASENAME%` was inserted raw, so a ROM's
/// name could run commands. Inside the template's own double or single
/// quotes the stem reaches the program verbatim; bare, it is still split
/// into words at its spaces as in ES, with no command run.
#[test]
fn basename_cannot_run_commands() {
    let dir = tempfile::tempdir().unwrap();
    let canary = format!("{}/ran", dir.path().to_str().unwrap());
    let stems = [
        "Sonic".to_owned(),
        "Street Fighter II (World 910522)".to_owned(),
        format!("$(touch {canary})"),
        format!("a`touch {canary}`b"),
        "Ca$h \\ \"x\" $HOME".to_owned(),
        format!("a;touch {canary}"),
        format!("a|touch {canary}&touch {canary}"),
        format!("a\ntouch {canary}\n"),
        format!("a\ttab (x) <y> it's \"q\" ' \" ;touch {canary}"),
    ];
    for stem in &stems {
        let double = escape_basename(stem, Quoting::Double);
        assert_eq!(
            shell_arguments(&format!("\"{double}\"")),
            format!("[{stem}]")
        );
        let single = escape_basename(stem, Quoting::Single);
        assert_eq!(shell_arguments(&format!("'{single}'")), format!("[{stem}]"));
        // bare: split at the spaces; an escaped newline is a line
        // continuation
        let words: String = stem
            .replace('\n', "")
            .split(' ')
            .filter(|w| !w.is_empty())
            .map(|w| format!("[{w}]"))
            .collect();
        assert_eq!(
            shell_arguments(&escape_basename(stem, Quoting::Bare)),
            words,
            "{stem:?}"
        );
    }
    assert!(!std::path::Path::new(&canary).exists());
    // plain names are unchanged inside double quotes, the usual form
    assert_eq!(
        escape_basename("Sonic (USA) [!]", Quoting::Double),
        "Sonic (USA) [!]"
    );
    assert_eq!(
        escape_basename("Sonic (USA) [!]", Quoting::Bare),
        "Sonic \\(USA\\) \\[\\!\\]"
    );

    // in a launch command; the game-start event gets the raw stem
    let env = setup();
    let path = format!("{}/nes", env.roms);
    fs::create_dir_all(&path).unwrap();
    env.write("nes/Ca$h `x`.nes", "");
    let env_data = SystemEnvironmentData {
        start_path: path,
        search_extensions: vec![".nes".to_owned()],
        launch_command: "emu \"%BASENAME%\"".to_owned(),
        ..SystemEnvironmentData::default()
    };
    let s = SystemData::new("nes", "Nintendo NES", Rc::new(env_data), "nes", false);
    let lc = child(&s, "Ca$h `x`").launch_command_in(true, dir.path().to_str().unwrap());
    assert_eq!(lc.command, "emu \"Ca\\$h \\`x\\`\"");
    assert_eq!(lc.basename, "Ca$h `x`");
}

/// The POSIX shells found here: `sh` (dash on Debian), `dash`, `bash` and
/// busybox's `ash` (MiSTer's).
fn posix_shells() -> Vec<&'static [&'static str]> {
    [&["sh"][..], &["dash"], &["bash"], &["busybox", "sh"]]
        .into_iter()
        .filter(|shell| {
            std::process::Command::new(shell[0])
                .args(&shell[1..])
                .args(["-c", "true"])
                .output()
                .is_ok_and(|o| o.status.success())
        })
        .collect()
}

/// Runs `command` with `shell` in `dir`.
fn run_in(shell: &[&str], command: &str, dir: &std::path::Path) -> std::process::Output {
    std::process::Command::new(shell[0])
        .args(&shell[1..])
        .arg("-c")
        .arg(command)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// `template` expanded as `launch_command_in` escapes each placeholder, from
/// `v`: the game's name, its stem, `/r/<v>.zip` for its path, a save
/// state `/s/<v>.state1` and an option's value.
fn expand_with(template: &str, v: &str) -> String {
    use crate::app::save_states::state::LaunchArgs;
    let rom = format!("/r/{v}.zip");
    expand_command(template, |k, q| {
        Some(match k {
            "GAMENAME" => format_command_line_argument(v, q),
            "BASENAME" => escape_basename(v, q),
            "ROM" if q == Quoting::Bare => file_system_util::get_escaped_path(&rom),
            "ROM" => file_system_util::get_escaped_path_in(&rom, q),
            "ROM_RAW" => escape_basename(&rom, q),
            "STATE_ARGS" => as_bare(
                LaunchArgs {
                    state_slot: Some(1),
                    state_file: Some(format!("/s/{v}.state1")),
                    ..LaunchArgs::default()
                }
                .to_command_line(),
                q,
            ),
            "OPTION" => as_bare(crate::app::custom_features::shell_quote(v).into_owned(), q),
            _ => return None,
        })
    })
}

/// Expands `template` with `v` and runs it through every shell in a
/// folder of its own: `touch ran` in a value must never run.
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
    ];
    for template in templates {
        for v in values {
            assert_runs_nothing(template, v);
        }
    }
}

/// SEC-7, round 5: the accepted grammar gives the program the value as
/// is, in every context it accepts; a template holding anything else is
/// refused whole (an empty command), wherever the construct is, and a
/// template without placeholders is not read.
#[test]
fn the_accepted_grammar_and_the_refused_forms() {
    let dir = tempfile::tempdir().unwrap();
    let name = "it's \"a\" $b `c` d\\e #f";
    let p = argv_program();
    let accepted = [
        (
            format!("{p} %GAMENAME% '%GAMENAME%' \"%GAMENAME%\""),
            format!("[{name}][{name}][{name}]"),
        ),
        (
            format!(
                "X=1; {p} --x=\"$X-${{X}}-%GAMENAME%\" --t=%GAMENAME% 2>/dev/null && true; true"
            ),
            format!("[--x=1-1-{name}][--t={name}]"),
        ),
        (
            format!("{p} %GAMENAME%\n{p} x . read local"),
            format!("[{name}][x][.][read][local]"),
        ),
        (format!("{p} %STATE_ARGS% >&2 | cat"), String::new()),
    ];
    for shell in posix_shells() {
        for (template, expected) in &accepted {
            let command = expand_with(template, name);
            assert!(!command.is_empty(), "{template:?}");
            let output = run_in(shell, &command, dir.path());
            assert_eq!(
                &String::from_utf8(output.stdout).unwrap(),
                expected,
                "{shell:?} {command:?}"
            );
        }
    }
    // refused: an empty command, nothing launched (before or after the
    // placeholder, on any line)
    for template in [
        // command substitutions, backquotes, subshells, groups
        "emu \"$(dirname %ROM%)\"",
        "emu $(true) %GAMENAME%",
        "emu %GAMENAME% `true`",
        "emu \"`true`\" %GAMENAME%",
        "(emu %GAMENAME%)",
        "{ emu %GAMENAME%; }",
        "emu <(true) %GAMENAME%",
        // $ forms other than $NAME and ${NAME}
        "emu $'x' %GAMENAME%",
        "emu $\"x\" %GAMENAME%",
        "emu \"${X:-default}\" %GAMENAME%",
        "emu ${#X} %GAMENAME%",
        "emu $$ %GAMENAME%",
        "emu $1x $? %GAMENAME%",
        "emu \"$%GAMENAME%\"",
        "emu $X%GAMENAME%",
        "emu --x=$%OPTION%",
        // backslashes, line continuations
        "emu a\\ b %GAMENAME%",
        "emu \\\n%GAMENAME%",
        "emu \"\\%GAMENAME%\"",
        "emu \"a\\\nb\" %GAMENAME%",
        "emu \"\\a\" %GAMENAME%",
        // arithmetic, tests, evaluating commands
        "emu $((1)) %GAMENAME%",
        "[[ -n x ]]; emu %GAMENAME%",
        "[ -f %ROM% ] && emu %ROM%",
        "test -f %ROM% && emu %ROM%",
        "printf %GAMENAME% x",
        "a[%GAMENAME%]=1 emu",
        "a[1]=%GAMENAME% emu",
        "emu %GAMENAME%; let n=1",
        "shopt -s extglob\nemu %GAMENAME%",
        "$EMU %ROM%",
        "\"${EMU}\" %ROM%",
        // comments, here-documents, operators outside the grammar
        "emu x # %GAMENAME%",
        "emu x#%GAMENAME%",
        "emu <<EOF\n%GAMENAME%\nEOF",
        "emu %GAMENAME% <<<x",
        "emu %GAMENAME% &> /dev/null",
        "emu %GAMENAME% |& cat",
        "emu %GAMENAME% >| x",
        "emu !x %GAMENAME%",
        // unterminated quotes
        "emu '%GAMENAME%",
        "emu \"%GAMENAME%",
        // round 5: comments (Batocera's wrapper), name-taking commands and
        // `$` command names wherever the command's name is, code variables
        "emu '%GAMENAME%' # :-))))\nemu2",
        "if test -v %GAMENAME%; then emu; fi",
        "if [ -v %GAMENAME% ]; then emu; fi",
        "while [ %OPTION% %GAMENAME% ]; do emu; done",
        "n=%GAMENAME%; if [ -v \"$n\" ]; then emu; fi",
        "command -p test -v %GAMENAME%",
        "command -- test -v %GAMENAME%",
        "time -p test -v %GAMENAME%",
        "EMULATOR_HOME=/x test -v %GAMENAME%",
        "abcdefghijklm=1 [ -v %GAMENAME% ]",
        "%OPTION% test -v %GAMENAME%",
        "emu >%ROM%&test -v %GAMENAME%",
        "if printf -v %GAMENAME% x; then emu; fi",
        "n=%GAMENAME%; if p[$n]=1; then emu; fi",
        "L=x; if $L n=%GAMENAME%; then emu; fi",
        "PS4=%GAMENAME%; set -x; emu %ROM%",
        "export PS4=%GAMENAME%; emu",
        "BASH_ENV=%GAMENAME% bash x",
        "ENV=%GAMENAME% sh x",
        "PROMPT_COMMAND=x emu %ROM%",
        "set -o xtrace; emu %ROM%",
        "n=%GAMENAME%; emu %STATE_ARGS%# ; eval \"$n\"",
        ". ./x %ROM%",
        "if source x; then emu %ROM%; fi",
        "command read %GAMENAME%",
    ] {
        assert_eq!(expand_with(template, "x"), "", "{template:?}");
    }
    // a `#` after a value holding a blank is mid-word: refused as any `#`
    for template in [
        "emu %BASENAME%#'\nemu %GAMENAME%\n#'",
        "emu %ROM_RAW%#'\nemu %GAMENAME%\n#'",
        "emu %STATE_ARGS%#'\nemu %GAMENAME%\n#'",
    ] {
        assert_eq!(expand_with(template, "a b"), "", "{template:?}");
    }
    // the words evaluating only as a command's name are plain arguments
    // elsewhere
    assert_eq!(
        expand_with("find . -name %BASENAME% -print", "a"),
        "find . -name a -print"
    );
    assert_eq!(
        expand_with("emu read local alias bind fc source . %ROM%", "a"),
        "emu read local alias bind fc source . /r/a.zip"
    );
    // an `%OPTION:<key>%` holding a blank is template text (round 5, 5)
    assert!(!is_option_key("OPTION: \"$(dirname "));
    assert!(!is_option_key("OPTION:"));
    assert!(is_option_key("OPTION:videomode"));
    // without placeholders, ES runs the template as written
    for template in [
        "emu \"$(dirname /r/a)\" `true` ${X:-default}",
        "cat <<EOF\n100%\nEOF",
    ] {
        assert_eq!(expand_with(template, "x"), template);
    }
}

/// The arguments of one controller named `name` (`%CONTROLLERSCONFIG%`).
fn pad_arguments(name: &str) -> String {
    controllers::command_line(&[Some(device(0, name, "g1", "/dev/input/event3"))])
}

/// The review harnesses (`sec7_grid.txt`, 2 869 cases: the third to fifth
/// reviews' targeted cases, 600 templates of the fourth's grammar fuzzer
/// and 500 of the fifth's, a placeholder never a command's name there, by
/// design the template's choice; arithmetic,
/// `${...}`, line continuations, `$$(`, `${ cmd; }`, the startup game's
/// `%CONTROLLERSCONFIG%`, and the earlier rounds' templates x values),
/// each placeholder escaped as `launch_command_in` does, and a startup
/// command's `%CONTROLLERSCONFIG%` as at boot: through every POSIX shell,
/// no value runs a command (a refused command is empty).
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
    let dir = tempfile::tempdir().unwrap();
    let mut cases = 0;
    for line in include_str!("sec7_grid.txt").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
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
        let command = expand_command(&template, |k, q| {
            Some(match k {
                "GAMENAME" | "SYSTEMNAME" => format_command_line_argument(&get(k), q),
                "BASENAME" => escape_basename(&get(k), q),
                "ROM" if q == Quoting::Bare => file_system_util::get_escaped_path(&get("ROM")),
                "ROM" => file_system_util::get_escaped_path_in(&get("ROM"), q),
                "ROM_RAW" => escape_basename(&get("ROM"), q),
                "STATE_ARGS" => as_bare(
                    LaunchArgs {
                        state_slot: Some(1),
                        state_file: Some(get("STATE")),
                        ..LaunchArgs::default()
                    }
                    .to_command_line(),
                    q,
                ),
                "STATE_FILE" => as_bare(file_system_util::get_escaped_path(&get("STATE")), q),
                // (`OPTION:<key>` as `launch_command_in` takes it)
                _ if k == "OPTION" || is_option_key(k) => as_bare(
                    crate::app::custom_features::shell_quote(&get("OPTION")).into_owned(),
                    q,
                ),
                "SYSTEM" | "EMULATOR" | "CORE" => k.to_lowercase(),
                "HOME" => "/home/u".to_owned(),
                // the startup command keeps it for the boot
                "CONTROLLERSCONFIG" if values.contains_key("PAD") => return None,
                "CONTROLLERSCONFIG" => as_bare(pad_arguments("pad"), q),
                _ => return None,
            })
        });
        let command = match values.get("PAD") {
            Some(pad) if !command.is_empty() => {
                expand_startup_command(&command, &pad_arguments(pad))
            }
            _ => command,
        };
        for shell in &shells {
            run_in(shell, &command, dir.path());
            assert!(
                !dir.path().join("ran").exists(),
                "{shell:?}: {template:?} with {values:?} gave {command:?}"
            );
        }
        cases += 1;
    }
    assert_eq!(cases, 2869);
}

/// The third review's classes: each refused (an empty command), or, for
/// the forms the lexer follows, escaped for the shell's real context.
#[test]
fn the_third_review_exploits_are_refused_or_escaped() {
    let refused = [
        // 1: arithmetic
        "emu --scale=$((%OPTION% * 2))",
        "emu \"$((%OPTION% + 1))\"",
        "emu $[%OPTION%]",
        "(( %OPTION% )); emu",
        "[[ %OPTION% -eq 1 ]]; emu",
        "let n=%GAMENAME%; emu",
        "emu ${HOME:%OPTION%}",
        // 2: ${...} with quotes or a placeholder
        "emu \"${X:-\"%OPTION%\"}\"",
        "emu \"${x:-\"'\"}%GAMENAME%\"",
        "emu \"${x#'%OPTION%'}\" %OPTION%",
        "emu \"${x:-$'%OPTION%'}\"",
        "emu ${x:-%GAMENAME%}",
        // 3: line continuations hiding a refused form
        "emu <\\\n<EOF\n%GAMENAME%\nEOF",
        "emu \"$(ca\\\nse x in x) echo %GAMENAME%;; esac)\"",
        "emu \"$(case\\\n x in x) echo %GAMENAME%;; esac)\"",
        "emu $\\\n'\\a' %GAMENAME%",
        // 5: bash's ${ cmd; }
        "emu \"${ echo %GAMENAME%; }\"",
        "emu \"${| echo %GAMENAME%; }\"",
        // bash's $"..."
        "emu $\"%GAMENAME%\"",
        // 4: `$$(`, `$${` (bash reads an expansion there)
        "emu \"$$(%GAMENAME%)\"",
        "emu $${x} %GAMENAME%",
        // bash evaluating a value as a variable name's subscript, or as a
        // command line again
        "printf -v %GAMENAME% x; emu",
        "test -v %GAMENAME%; emu",
        "[ -v %GAMENAME% ]; emu",
        "read %GAMENAME% < /dev/null; emu",
        "a[%GAMENAME%]=1 emu",
        "a[\"%GAMENAME%\"]=1 emu",
        "a[$(echo %GAMENAME%)]=1 emu",
        "eval emu %GAMENAME%",
        "trap \"emu %GAMENAME%\" EXIT",
        // the forms round 4 still followed, outside the round 5 grammar
        "printf '[%s]' \"$(echo ${x:-(}) %GAMENAME%\"",
        "printf '[%s]' \"$$x-%GAMENAME%\" | tr -d 0-9",
        "printf '[%s]' \"$\\\n(printf %s %GAMENAME%)\"",
        "printf '[%s]' \\\n#%GAMENAME%\n",
        "printf '[%s]' %GAMENAME%\\\n%GAMENAME%",
        "printf '[%s]' \"${X:-default}\" %GAMENAME%",
    ];
    for template in refused {
        assert_eq!(expand_with(template, "x"), "", "{template:?}");
    }
    // a game named after a keyword is not one of the template's
    assert_eq!(
        expand_with("emu %GAMENAME% %ROM%", "local"),
        "emu local /r/local.zip"
    );
    // the same words used otherwise are not refused
    assert_eq!(expand_with("emu -v %ROM%", "a"), "emu -v /r/a.zip");
    assert_eq!(expand_with("emu --x[1] %GAMENAME%", "a"), "emu --x[1] a");
}

/// SEC-7 (fifth review, regression): the startup game's stored command,
/// checked when it was stored, holds ES's backslashes in a bare `%ROM%`;
/// at boot it is only read for its quotes, not refused, and Batocera's
/// `emulatorlauncher` line gets its arguments for a ROM holding spaces and
/// parentheses.
#[test]
fn the_startup_command_of_a_rom_with_spaces_launches_at_boot() {
    let rom = "/r/Super Mario World (USA).zip";
    // as `startup_command` stores it (no controllers yet)
    let template = format!(
        "{} %CONTROLLERSCONFIG% -system snes -rom %ROM% -systemname %SYSTEMNAME%",
        argv_program()
    );
    let stored = expand_command(&template, |k, q| match k {
        "ROM" => Some(file_system_util::get_escaped_path(rom)),
        "SYSTEMNAME" => Some(format_command_line_argument("Super Nintendo", q)),
        _ => None,
    });
    assert!(stored.contains("%CONTROLLERSCONFIG%"), "{stored:?}");
    let command = expand_startup_command(&stored, &pad_arguments("Pad"));
    assert!(!command.is_empty());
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
}

/// SEC-7 (third review, 7): the startup game's `%CONTROLLERSCONFIG%` is
/// expanded at boot for the quotes it is in, and a copy of it inside a
/// game's name too: a pad's name never runs a command.
#[test]
fn the_startup_controllers_are_escaped_for_their_context() {
    let dir = tempfile::tempdir().unwrap();
    for (template, name, pad) in [
        ("emu \"%CONTROLLERSCONFIG%\" %ROM%", "a", "x\";touch ran;#"),
        ("emu '%CONTROLLERSCONFIG%' %ROM%", "a", "x';touch ran;'"),
        (
            "emu \"%GAMENAME%\" %CONTROLLERSCONFIG%",
            "x%CONTROLLERSCONFIG%",
            "x;touch ran;#",
        ),
    ] {
        // the stored command keeps the placeholder
        let stored = expand_command(template, |k, q| match k {
            "GAMENAME" => Some(format_command_line_argument(name, q)),
            "ROM" => Some(file_system_util::get_escaped_path("/r/a.zip")),
            _ => None,
        });
        let command = expand_startup_command(&stored, &pad_arguments(pad));
        assert!(command.contains("-p1name"), "{command:?}");
        for shell in posix_shells() {
            run_in(shell, &command, dir.path());
            assert!(!dir.path().join("ran").exists(), "{shell:?} {command:?}");
        }
    }
    // the arguments as before, bare
    assert_eq!(
        expand_startup_command("emu %CONTROLLERSCONFIG% /r/a.zip", "-p1index 0"),
        "emu -p1index 0 /r/a.zip"
    );
}

/// The templates RetroPie, Batocera and MiSTer ship (and ES's own
/// examples) expand as before, nothing refused.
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
            "emulatorlauncher %CONTROLLERSCONFIG% -system %SYSTEM% -rom /r/Sonic\\ \\(USA\\).zip \
             -gameinfoxml %GAMEINFOXML% -systemname %SYSTEMNAME%",
        ),
        (
            "mednafen -video.fs 1 %ROM%",
            "mednafen -video.fs 1 /r/Sonic\\ \\(USA\\).zip",
        ),
        (
            "retroarch -L /usr/lib/libretro/snes9x_libretro.so --appendconfig %RETROARCHCONFIG% %ROM%",
            "retroarch -L /usr/lib/libretro/snes9x_libretro.so --appendconfig %RETROARCHCONFIG% \
             /r/Sonic\\ \\(USA\\).zip",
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
            "emu --dir=\"${HOME}/x\" -h=$HOME %ROM% \"%BASENAME%\"",
            "emu --dir=\"${HOME}/x\" -h=$HOME /r/Sonic\\ \\(USA\\).zip \"Sonic (USA)\"",
        ),
    ] {
        assert_eq!(
            expand_with(template, "Sonic (USA)"),
            expected,
            "{template:?}"
        );
    }
    // ES's own example (SYSTEMS.md, steam) puts `%ROM%` in a `$( )`:
    // outside the round 5 grammar, refused (a wrapper script takes the
    // path instead)
    assert_eq!(
        expand_with("steam steam://rungameid/$(tail %ROM%)", "a"),
        ""
    );
}

/// SEC-7: a ROM whose name holds a newline or a tab is launched with its
/// path whether the template writes `%ROM%` bare, in single or in double
/// quotes (`/bin/sh` here is dash on Debian), and no part of it runs.
#[test]
fn rom_with_control_characters_launches_in_every_quoting() {
    let dir = tempfile::tempdir().unwrap();
    let canary = format!("{}/ran", dir.path().to_str().unwrap());
    let env = setup();
    let path = format!("{}/nes", env.roms);
    fs::create_dir_all(&path).unwrap();
    let names = [
        "a\nb".to_owned(),
        "a\tb".to_owned(),
        "x\ntouch ran\ny".to_owned(),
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
        let rom = format!("{path}/{name}.nes");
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
            format!("[{rom}][{rom}][{rom}]"),
            "{:?}",
            lc.command
        );
    }
    assert!(!std::path::Path::new(&canary).exists());
}

/// SEC-7 (wave 1 review): a `'` in the ROM's path, or in its folder,
/// closed a template's single quotes around `%ROM%` (ES's `\'`), and the
/// next placeholder, escaped for single quotes, ran its `;`. Through dash,
/// bash and busybox sh, every quoting of `%ROM%`, `%ROM_RAW%`,
/// `%BASENAME%`, `%GAMENAME%` and a system name holding a quote launches
/// with the right arguments and runs nothing.
#[test]
fn quotes_in_paths_and_names_keep_every_placeholder_in_its_quotes() {
    let dir = tempfile::tempdir().unwrap();
    let canary = dir.path().join("ran");
    let env = setup();
    let path = format!("{}/it's", env.roms);
    fs::create_dir_all(&path).unwrap();
    let files = ["Kirby's", "x;touch ran #", "a\"b'c `d` $(touch ran)"];
    for file in files {
        env.write(&format!("it's/{file}.nes"), "");
    }
    // each template, and the arguments it gives for a file
    type Expected = fn(&str, &str) -> String;
    let templates: [(&str, Expected); 6] = [
        ("'%ROM%' '%GAMENAME%'", |rom, name| {
            format!("[{rom}][{name}]")
        }),
        ("'%ROM%' '%BASENAME%'", |rom, name| {
            format!("[{rom}][{name}]")
        }),
        ("\"%ROM%\" \"%BASENAME%\" %GAMENAME%", |rom, name| {
            format!("[{rom}][{name}][{name}]")
        }),
        ("'%ROM_RAW%' '%GAMENAME%' \"%ROM_RAW%\"", |rom, name| {
            format!("[{rom}][{name}][{rom}]")
        }),
        // the raw quote of `n'es` breaks the template's own quotes (a
        // syntax error, or wrong arguments): nothing runs
        ("%ROM% '%SYSTEM%' '%GAMENAME%'", |_, _| String::new()),
        ("%SYSTEM% %GAMENAME% '%BASENAME%'", |_, name| {
            format!("[nes][{name}][{name}]")
        }),
    ];
    let shells: Vec<&[&str]> = [&["sh"][..], &["dash"], &["bash"], &["busybox", "sh"]]
        .into_iter()
        .filter(|shell| {
            std::process::Command::new(shell[0])
                .args(&shell[1..])
                .args(["-c", "true"])
                .output()
                .is_ok_and(|o| o.status.success())
        })
        .collect();
    for (template, expected) in templates {
        let env_data = SystemEnvironmentData {
            start_path: path.clone(),
            search_extensions: vec![".nes".to_owned()],
            launch_command: format!("{} {template}", argv_program()),
            ..SystemEnvironmentData::default()
        };
        // (a raw `%SYSTEM%` with a quote: the configuration's own text,
        // inserted as is; the template's last one has none)
        let system = if template.starts_with("%SYSTEM%") {
            "nes"
        } else {
            "n'es"
        };
        let s = SystemData::new(system, "Nintendo NES", Rc::new(env_data), "nes", false);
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
            for shell in &shells {
                let output = std::process::Command::new(shell[0])
                    .args(&shell[1..])
                    .arg("-c")
                    .arg(&lc.command)
                    .current_dir(dir.path())
                    .output()
                    .unwrap();
                let expected = expected(&rom, file);
                if !expected.is_empty() {
                    assert!(output.status.success(), "{shell:?} {:?}", lc.command);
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
        launch_command: "emu [%STATE_ARGS%|%STATE_SLOT%|%STATE_FILE%|%AUTOSAVE%] %ROM%".to_owned(),
        ..SystemEnvironmentData::default()
    };
    env.write("nes/g.nes", "");
    let nes = SystemData::new("nes", "nes", Rc::new(env_data), "nes", false);
    let lc = child(&nes, "g").launch_command_in(true, tmp);
    assert!(lc.command.starts_with("emu [|||] "), "{}", lc.command);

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
             <emulator name=\"libretro\" command=\"true ra %STATE_ARGS% [%STATE_SLOT%|%STATE_FILE%|%AUTOSAVE%] %EMULATOR%/%CORE%\">\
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
    let plain = "true ra -state_slot 2 [2||] libretro/snes9x";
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
        "true ra  [||] libretro/snes9x"
    );

    // the end of the game forgets the picked state
    assert!(mario.launch_game());
    assert!(save_states::pending_for_tests().is_none());
    assert_eq!(mario.launch_command_in(true, tmp).command, plain);

    fs::remove_file(format!("{home}/.emulationstation/es_savestates.cfg")).unwrap();
    save_states::reset();
    unload_systems();
}
