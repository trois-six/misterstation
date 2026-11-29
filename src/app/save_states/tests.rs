//! Tests of Batocera's save states: layouts, repository, launch arguments,
//! the game list service and the menu rows.

use std::fs;

use super::config::{Pattern, SaveStateConfig, SaveStateConfigFile};
use super::repository::SaveStateRepository;
use super::state::{LaunchArgs, SLOT_AUTO, SLOT_NEW_GAME, SLOT_NONE, SaveState, SetupContext};
use super::*;
use crate::app::system_data::{CoreData, EmulatorData, SystemDataRef};
use crate::app::views::view_controller::test_util::{Env, load_systems, setup, unload_systems};
use crate::core::utils::pugixml::XmlDocument;

/// A layout from an `<emulator>` element.
fn layout(xml: &str) -> SaveStateConfig {
    let mut doc = XmlDocument::new();
    assert!(
        doc.load_string(&format!("<savestates>{xml}</savestates>"))
            .ok()
    );
    let file = SaveStateConfigFile::parse(&doc);
    let emulators = [EmulatorData {
        name: "libretro".to_owned(),
        ..EmulatorData::default()
    }];
    let configs = file.configs_for("snes", &emulators, "libretro", "");
    (*configs[0]).clone()
}

#[test]
fn patterns_match_like_batocera_regexes() {
    let p = Pattern::default();
    assert_eq!(p.captures(""), Some(vec![]));

    let c = layout(r#"<emulator name="libretro" file="{{romfilename}}.state{{slot}}"/>"#);
    assert_eq!(
        c.match_slot_file("Game.state"),
        Some(("Game".to_owned(), 0))
    );
    assert_eq!(
        c.match_slot_file("Game.state12"),
        Some(("Game".to_owned(), 12))
    );
    assert_eq!(
        c.match_slot_file("My.Game.state3"),
        Some(("My.Game".to_owned(), 3))
    );
    assert_eq!(c.match_slot_file("Game.state.auto"), None);
    assert_eq!(c.match_slot_file("Game.state1.png"), None);
    assert_eq!(c.match_slot_file(".state1"), None);

    // two-digit slots; other characters are literal (Batocera bug fixed)
    let c = layout(r#"<emulator name="libretro" file="{{romfilename}} (1).s{{slot2d}}"/>"#);
    assert_eq!(
        c.match_slot_file("Game (1).s05"),
        Some(("Game".to_owned(), 5))
    );
    assert_eq!(c.match_slot_file("Game 1.s05"), None);

    // groups in another order
    let c = layout(
        r#"<emulator name="libretro" file="{{slot0}}-{{romfilename}}.sav" romGroup="2" slotGroup="1"/>"#,
    );
    assert_eq!(
        c.match_slot_file("3-Game.sav"),
        Some(("Game".to_owned(), 3))
    );

    // the auto save
    let c = layout(
        r#"<emulator name="libretro" file="{{romfilename}}.state{{slot}}" autosave="true" autosave_file="{{romfilename}}.state.auto"/>"#,
    );
    assert_eq!(
        c.match_auto_file("Game.state.auto"),
        Some("Game".to_owned())
    );
    assert_eq!(c.match_auto_file("Game.state"), None);
    let c = layout(r#"<emulator name="libretro" autosave_file="{{romfilename}}.state.auto"/>"#);
    assert_eq!(c.match_auto_file("Game.state.auto"), None, "autosave off");
}

#[test]
fn config_file_layouts_per_emulator_and_core() {
    let mut doc = XmlDocument::new();
    assert!(
        doc.load_string(
            r#"<savestates>
                <emulator name="libretro" directory="{{system}}/{{core}}" file="{{romfilename}}.state{{slot}}"
                          incremental="true" defaultCoreDirectory="{{system}}">
                    <core name="snes9x" system="snes" directory="/abs/snes9x"/>
                    <core name="snes9x" directory="/abs/other"/>
                    <core name="bsnes" enabled="false"/>
                    <core name="nodir"/>
                </emulator>
                <emulator name="dolphin"><directory>/saves/dolphin</directory><file>{{romfilename}}.s{{slot2d}}</file>
                    <firstslot>1</firstslot></emulator>
                <emulator name="off" enabled="false" file="x"/>
                <emulator file="nameless"/>
            </savestates>"#
        )
        .ok()
    );
    let file = SaveStateConfigFile::parse(&doc);
    assert!(file.is_enabled());

    let core = |name: &str| CoreData {
        name: name.to_owned(),
        ..CoreData::default()
    };
    let emulators = [
        EmulatorData {
            name: "libretro".to_owned(),
            cores: vec![core("snes9x"), core("bsnes"), core("mesen"), core("nodir")],
            ..EmulatorData::default()
        },
        EmulatorData {
            name: "dolphin".to_owned(),
            ..EmulatorData::default()
        },
        EmulatorData {
            name: "off".to_owned(),
            ..EmulatorData::default()
        },
        EmulatorData {
            name: "unknown".to_owned(),
            ..EmulatorData::default()
        },
    ];

    let configs = file.configs_for("snes", &emulators, "libretro", "mesen");
    let summary: Vec<(String, String, String)> = configs
        .iter()
        .map(|c| (c.emulator.clone(), c.core.clone(), c.directory.clone()))
        .collect();
    assert_eq!(
        summary,
        [
            // the system's own core entry wins
            ("libretro".into(), "snes9x".into(), "/abs/snes9x".into()),
            // bsnes disabled; the default core gets defaultCoreDirectory
            ("libretro".into(), "mesen".into(), "{{system}}".into()),
            // a core entry without directory is ignored
            (
                "libretro".into(),
                "nodir".into(),
                "{{system}}/{{core}}".into()
            ),
            ("dolphin".into(), "".into(), "/saves/dolphin".into()),
        ]
    );
    assert!(configs[0].incremental);
    assert_eq!(configs[3].firstslot, 1);
    assert_eq!(configs[3].file, "{{romfilename}}.s{{slot2d}}");

    // another system: the first entry of the core, whatever its system
    // (Batocera's lookup)
    let configs = file.configs_for("sfc", &emulators[..1], "libretro", "snes9x");
    assert_eq!(configs[0].directory, "/abs/snes9x");
    assert_eq!(configs[1].directory, "{{system}}/{{core}}");

    // no file, no layout (never Batocera's built-in RetroArch layout)
    let none = SaveStateConfigFile::default();
    assert!(!none.is_enabled());
    assert!(
        none.configs_for("snes", &emulators, "libretro", "")
            .is_empty()
    );

    // no <savestates>
    let mut doc = XmlDocument::new();
    assert!(doc.load_string("<other/>").ok());
    assert!(!SaveStateConfigFile::parse(&doc).is_enabled());
}

#[test]
fn directories_resolve_under_the_saves_folder() {
    let _env = setup();
    let home = crate::core::utils::file_system_util::get_home_path();
    let root = crate::core::utils::file_system_util::get_parent(&home);

    let mut c =
        layout(r#"<emulator name="libretro" directory="{{system}}/{{emulator}}-{{core}}"/>"#);
    assert_eq!(
        c.get_directory("snes"),
        format!("{root}/saves/snes/libretro-libretro")
    );
    c.core = "snes9x".to_owned();
    assert_eq!(
        c.get_directory("snes"),
        format!("{root}/saves/snes/libretro-snes9x")
    );
    let c = layout(r#"<emulator name="libretro" directory="/abs/{{system}}"/>"#);
    assert_eq!(c.get_directory("nes"), "/abs/nes");

    let m = SaveStateConfig::mister("/media/fat/savestates", "SNES");
    assert_eq!(m.get_directory("snes"), "/media/fat/savestates/SNES");
}

#[test]
fn state_file_names_copy_and_remove() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_str().unwrap();
    fs::write(format!("{d}/Game.state1"), "one").unwrap();
    fs::write(format!("{d}/Game.state1.png"), "png").unwrap();

    let mut s = SaveState::pseudo(1);
    s.file_name = format!("{d}/Game.state1");
    s.screenshot = format!("{d}/Game.state1.png");
    s.file_generator = "Game.state{{slot}}".to_owned();
    s.image_generator = "Game.state{{slot}}.png".to_owned();

    assert_eq!(s.make_state_filename(0, false, false), "Game.state");
    assert_eq!(
        s.make_state_filename(7, true, false),
        format!("{d}/Game.state7")
    );
    assert_eq!(
        s.make_state_filename(-1, false, true),
        "Game.state.auto.png"
    );
    assert_eq!(
        state::expand_slot("x{{slot0}}-{{slot00}}-{{slot2d}}", 3),
        "x3-03-03"
    );

    assert!(s.copy_to_slot(4, false));
    assert_eq!(
        fs::read_to_string(format!("{d}/Game.state4")).unwrap(),
        "one"
    );
    assert_eq!(
        fs::read_to_string(format!("{d}/Game.state4.png")).unwrap(),
        "png"
    );
    assert!(!s.copy_to_slot(-1, false));

    s.remove();
    assert!(!std::path::Path::new(&format!("{d}/Game.state1")).exists());
    assert!(!std::path::Path::new(&format!("{d}/Game.state1.png")).exists());
    assert!(!s.copy_to_slot(5, false), "the source is gone");

    // pseudo states remove nothing
    SaveState::pseudo(SLOT_NONE).remove();
}

#[test]
fn launch_arguments_follow_batocera() {
    let config = Rc::new(layout(
        r#"<emulator name="libretro" file="{{romfilename}}.state{{slot}}"/>"#,
    ));
    let ctx = SetupContext {
        other_emulator: false,
        supports_incremental: true,
        next_slot: 3,
        incremental_setting: true,
        use_current_slot: false,
    };
    let state = |slot: i32, file: &str| {
        let mut s = SaveState::pseudo(slot);
        s.file_name = file.to_owned();
        s.config = Some(config.clone());
        s
    };

    // a plain launch with saved games starts on the next free slot
    let args = SaveState::pseudo(SLOT_NONE).setup_save_state(&ctx);
    assert_eq!(args.to_command_line(), "-state_slot 3");
    let args = SaveState::pseudo(SLOT_NONE).setup_save_state(&SetupContext {
        use_current_slot: true,
        ..ctx
    });
    assert_eq!(args, LaunchArgs::default());
    let args = SaveState::pseudo(SLOT_NONE).setup_save_state(&SetupContext {
        next_slot: 0,
        ..ctx
    });
    assert_eq!(args.to_command_line(), "");

    // the auto save
    assert_eq!(
        SaveState::pseudo(SLOT_AUTO)
            .setup_save_state(&ctx)
            .to_command_line(),
        "-autosave 1 -state_slot 3"
    );
    assert_eq!(
        state(SLOT_AUTO, "/s/G.state.auto")
            .setup_save_state(&ctx)
            .to_command_line(),
        "-state_slot 3 -state_file \"/s/G.state.auto\""
    );
    // a new game without the auto save
    assert_eq!(
        SaveState::pseudo(SLOT_NEW_GAME)
            .setup_save_state(&ctx)
            .to_command_line(),
        "-autosave 0 -state_slot 3"
    );
    // incremental: the next slot, the state loaded
    let args = state(1, "/s/G.state1").setup_save_state(&ctx);
    assert_eq!(args.state_slot, Some(3));
    assert_eq!(args.state_file.as_deref(), Some("/s/G.state1"));
    // not incremental: its own slot
    let args = state(1, "/s/G.state1").setup_save_state(&SetupContext {
        incremental_setting: false,
        ..ctx
    });
    assert_eq!(
        args.to_command_line(),
        "-state_slot 1 -state_file \"/s/G.state1\""
    );
    assert_eq!(args.emulator_core, None);
    // another emulator's state
    let args = state(1, "/s/G.state1").setup_save_state(&SetupContext {
        other_emulator: true,
        ..ctx
    });
    assert_eq!(
        args.emulator_core,
        Some(("libretro".to_owned(), String::new()))
    );
}

/// Writes empty files in `dir`.
fn touch(dir: &str, names: &[&str]) {
    fs::create_dir_all(dir).unwrap();
    for n in names {
        fs::write(format!("{dir}/{n}"), n).unwrap();
    }
}

#[test]
fn repository_lists_renumbers_and_finds_free_slots() {
    let _env = setup();
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_str().unwrap();
    touch(
        d,
        &[
            "Game.state",
            "Game.state2",
            "Game.state2.png",
            "Game.state.auto",
            "Game.state.auto.png",
            "Other.state5",
            "Game.txt",
            ".Game.state3",
        ],
    );
    let config = Rc::new(layout(&format!(
        r#"<emulator name="libretro" directory="{d}" file="{{{{romfilename}}}}.state{{{{slot}}}}"
             image="{{{{romfilename}}}}.state{{{{slot}}}}.png" autosave="true"
             autosave_file="{{{{romfilename}}}}.state.auto" autosave_image="{{{{romfilename}}}}.state.auto.png"
             incremental="true"/>"#
    )));
    let mut repo = SaveStateRepository::new("snes", vec![config.clone()]);
    assert!(repo.supports_auto_save());
    assert!(repo.supports_incremental_save_states());

    let game = "/roms/snes/Game.sfc";
    assert!(repo.has_save_states(game));
    assert!(repo.has_save_states("/roms/snes/Other.zip"));
    assert!(!repo.has_save_states("/roms/snes/None.sfc"));

    let mut states = repo.get_save_states(game, None);
    states.sort_by_key(|s| s.slot);
    let summary: Vec<(i32, String)> = states
        .iter()
        .map(|s| (s.slot, s.screenshot.rsplit('/').next().unwrap().to_owned()))
        .collect();
    assert_eq!(
        summary,
        [
            (SLOT_AUTO, "Game.state.auto.png".to_owned()),
            (0, String::new()),
            (2, "Game.state2.png".to_owned()),
        ]
    );
    assert!(states.iter().all(|s| s.creation_date > 0));
    assert_eq!(states[2].file_generator, "Game.state{{slot}}");

    assert_eq!(repo.get_next_free_slot(game, Some(&config)), 3);
    assert_eq!(repo.get_next_free_slot("/roms/None.sfc", Some(&config)), 0);

    let auto = repo.get_game_auto_save(game, "libretro", "");
    assert_eq!(auto.slot, SLOT_AUTO);
    assert!(auto.file_name.ends_with("Game.state.auto"));
    assert!(
        repo.get_game_auto_save("/r/None.sfc", "x", "")
            .file_name
            .is_empty()
    );

    // a deleted slot: the others move down
    states[1].remove();
    repo.renumber_slots(game, Some(&config));
    repo.refresh();
    let slots: Vec<i32> = repo
        .get_save_states(game, None)
        .iter()
        .map(|s| s.slot)
        .collect();
    assert!(slots.contains(&0) && !slots.contains(&2), "{slots:?}");
    assert!(std::path::Path::new(&format!("{d}/Game.state.png")).exists());

    // only an auto save: the first slot is free (Batocera bug fixed)
    let dir2 = tempfile::tempdir().unwrap();
    let d2 = dir2.path().to_str().unwrap();
    touch(d2, &["Game.state.auto"]);
    let mut c2 = (*config).clone();
    c2.directory = d2.to_owned();
    c2.firstslot = 1;
    let c2 = Rc::new(c2);
    let repo2 = SaveStateRepository::new("snes", vec![c2.clone()]);
    assert_eq!(repo2.get_next_free_slot(game, Some(&c2)), 1);
}

#[test]
fn mister_layout_has_four_fixed_slots() {
    let _env = setup();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let d = format!("{root}/SNES");
    touch(
        &d,
        &[
            "Game_1.ss",
            "Game_3.ss",
            "Game.ss",
            "Game_5.ss",
            "Other.ss",
            "Full_1.ss",
            "Full_2.ss",
            "Full_3.ss",
            "Full_4.ss",
        ],
    );
    let config = Rc::new(SaveStateConfig::mister(root, "SNES"));
    let repo = SaveStateRepository::new("snes", vec![config.clone()]);

    let slots = |rom: &str| {
        let mut s: Vec<i32> = repo
            .get_save_states(rom, None)
            .iter()
            .map(|s| s.slot)
            .collect();
        s.sort_unstable();
        s
    };
    // `Game.ss` is not slot 1 when `Game_1.ss` exists; slot 5 is not Main's
    assert_eq!(slots("/g/Game.sfc"), [1, 3]);
    // `Other.ss` is its slot 1
    assert_eq!(slots("/g/Other.sfc"), [1]);
    assert_eq!(repo.get_next_free_slot("/g/Game.sfc", Some(&config)), 4);
    assert_eq!(
        repo.get_next_free_slot("/g/Full.sfc", Some(&config)),
        SLOT_NONE
    );
    assert_eq!(repo.get_next_free_slot("/g/None.sfc", Some(&config)), 1);
    // archived games: a 7z's stem, a gzip's member's (Main names the
    // states after the extracted file)
    assert_eq!(slots("/g/Game.7z"), [1, 3]);
    assert_eq!(slots("/g/Game.sfc.gz"), [1, 3]);
    assert!(repo.has_save_states("/g/Game.SFC.GZ"));
    assert_eq!(repo.get_next_free_slot("/g/Game.sfc.gz", Some(&config)), 4);

    // the legacy slot 1 copies to a numbered file
    let other = &repo.get_save_states("/g/Other.sfc", None)[0];
    assert_eq!(other.make_state_filename(2, false, false), "Other_2.ss");
    assert!(other.copy_to_slot(2, false));
    assert!(std::path::Path::new(&format!("{d}/Other_2.ss")).exists());

    // a gap below the last slot
    touch(&d, &["Gap_1.ss", "Gap_2.ss", "Gap_4.ss"]);
    let mut repo = SaveStateRepository::new("snes", vec![config.clone()]);
    assert_eq!(repo.get_next_free_slot("/g/Gap.sfc", Some(&config)), 3);
    // fixed slots are not renumbered
    fs::remove_file(format!("{d}/Gap_1.ss")).unwrap();
    repo.renumber_slots("/g/Gap.sfc", Some(&config));
    assert!(std::path::Path::new(&format!("{d}/Gap_4.ss")).exists());
}

#[test]
fn incremental_settings() {
    let _env = setup();
    for (value, incremental, current) in [
        ("", true, false),
        ("1", true, false),
        ("0", false, false),
        ("2", false, true),
    ] {
        crate::core::system_conf::set("global.incrementalsavestates", value);
        assert_eq!(incremental_setting(), incremental, "{value:?}");
        assert_eq!(use_current_slot_setting(), current, "{value:?}");
    }
    crate::core::system_conf::set("global.incrementalsavestates", "");
}

/// Loads a `snes` system with a libretro emulator and its states folder
/// `<home>/../saves/snes`, writes `es_savestates.cfg`.
fn emulator_system(env: &Env, files: &[&str]) -> (SystemDataRef, String) {
    emulator_system_with(env, files, "")
}

/// [`emulator_system`] whose emulator has its own `command` (none when
/// empty).
fn emulator_system_with(env: &Env, files: &[&str], command: &str) -> (SystemDataRef, String) {
    reset();
    for f in files {
        env.write(&format!("snes/{f}"), "");
    }
    let home = crate::core::utils::file_system_util::get_home_path();
    fs::write(
        format!("{home}/.emulationstation/es_savestates.cfg"),
        r#"<savestates><emulator name="libretro" directory="{{system}}" file="{{romfilename}}.state{{slot}}"
           image="{{romfilename}}.state{{slot}}.png" autosave="true" autosave_file="{{romfilename}}.state.auto"
           incremental="true"/></savestates>"#,
    )
    .unwrap();
    let systems = load_systems(
        env,
        &[(
            "snes",
            &format!(
                "<emulators><emulator name=\"libretro\"{}><cores><core default=\"true\">snes9x</core></cores></emulator></emulators>",
                if command.is_empty() {
                    String::new()
                } else {
                    format!(" command=\"{command}\"")
                }
            ),
        )],
    );
    let saves = format!(
        "{}/saves/snes",
        crate::core::utils::file_system_util::get_parent(&home)
    );
    (systems[0].clone(), saves)
}

/// The game called `name` of `system`.
fn game(system: &SystemDataRef, name: &str) -> FileDataRef {
    system
        .get_root_folder()
        .get_children()
        .iter()
        .find(|g| g.get_name() == name)
        .unwrap_or_else(|| panic!("no game {name}"))
        .clone()
}

#[test]
fn emulator_games_get_states_and_placeholders() {
    let env = setup();
    let (system, saves) = emulator_system(&env, &["Mario.nes", "Zelda.nes"]);
    touch(
        &saves,
        &["Mario.state1", "Mario.state1.png", "Mario.state.auto"],
    );

    let mario = game(&system, "Mario");
    let zelda = game(&system, "Zelda");
    assert!(is_enabled(&mario));
    assert!(has_save_states(&mario));
    assert!(!has_save_states(&zelda));
    assert_eq!(get_save_states(&mario).len(), 2);

    let states = game_states(&mario);
    assert!(states.supports_auto_save && states.supports_incremental);
    assert_eq!(states.emulator, "libretro");
    assert_eq!(states.core, "snes9x");

    // a plain launch: the next free slot
    let source = mario.get_source_file_data();
    let p = LaunchPlaceholders::new(&source);
    assert_eq!(p.expand("STATE_SLOT").as_deref(), Some("2"));
    assert_eq!(p.expand("STATE_FILE").as_deref(), Some(""));
    assert_eq!(p.expand("AUTOSAVE").as_deref(), Some(""));
    assert_eq!(p.expand("STATE_ARGS").as_deref(), Some("-state_slot 2"));
    assert_eq!(p.expand("ROM"), None);
    assert_eq!(p.emulator_core(), None);

    // AUTO SAVE/LOAD on: the auto save
    crate::core::system_conf::set("global.autosave", "1");
    let p = LaunchPlaceholders::new(&source);
    assert_eq!(
        p.expand("STATE_ARGS").unwrap(),
        format!("-state_slot 2 -state_file \"{saves}/Mario.state.auto\"")
    );
    crate::core::system_conf::set("global.autosave", "");

    // a state chosen in the picker
    let slot1 = get_save_states(&mario)
        .into_iter()
        .find(|s| s.slot == 1)
        .unwrap();
    launch_from(&mario, (*slot1).clone());
    assert_eq!(take_launched_for_tests(), [mario.get_path().to_owned()]);
    assert_eq!(pending_for_tests().unwrap().1.slot, 1);
    let p = LaunchPlaceholders::new(&source);
    assert_eq!(
        p.expand("STATE_FILE").unwrap(),
        crate::core::utils::file_system_util::get_escaped_path(&format!("{saves}/Mario.state1"))
    );
    assert_eq!(p.emulator_core(), None, "the game's own emulator");
    // another game's launch does not use it
    let z = zelda.get_source_file_data();
    assert_eq!(
        LaunchPlaceholders::new(&z).expand("STATE_SLOT").as_deref(),
        Some("")
    );

    // the end of the game: the incremental slots are renumbered, the
    // chosen state forgotten
    on_game_ended(&mario);
    assert!(pending_for_tests().is_none());
    let mut slots: Vec<i32> = get_save_states(&mario).iter().map(|s| s.slot).collect();
    slots.sort_unstable();
    assert_eq!(slots, [SLOT_AUTO, 0]);

    // the picker's copy and delete
    let s0 = get_save_states(&mario)
        .into_iter()
        .find(|s| s.slot == 0)
        .unwrap();
    assert!(copy_state_to_free_slot(&mario, &s0));
    assert_eq!(get_save_states(&mario).len(), 3);
    delete_state(&mario, &s0);
    let mut slots: Vec<i32> = get_save_states(&mario).iter().map(|s| s.slot).collect();
    slots.sort_unstable();
    assert_eq!(slots, [SLOT_AUTO, 0], "slot 1 moved down");

    reset();
    unload_systems();
}

#[test]
fn no_config_file_means_no_save_states() {
    let env = setup();
    reset();
    env.write("snes/Mario.nes", "");
    let systems = load_systems(
        &env,
        &[(
            "snes",
            "<emulators><emulator name=\"libretro\"/></emulators>",
        )],
    );
    let mario = game(&systems[0], "Mario");
    assert!(!is_enabled(&mario));
    assert!(!has_save_states(&mario));
    let source = mario.get_source_file_data();
    assert_eq!(
        LaunchPlaceholders::new(&source)
            .expand("STATE_ARGS")
            .as_deref(),
        Some("")
    );
    on_game_ended(&mario);
    reset();
    unload_systems();
}

#[test]
fn mister_games_list_main_states() {
    let env = setup();
    reset();
    let root = tempfile::tempdir().unwrap();
    let root_s = root.path().to_str().unwrap();
    set_mister_for_tests(Some(root_s));
    touch(&format!("{root_s}/SNES"), &["Mario_2.ss"]);
    env.write("snes/Mario.nes", "");
    env.write("direct/pacman.nes", "");
    let systems = load_systems(
        &env,
        &[
            (
                "snes",
                r#"<mister rbf="_Console/SNES" type="f" index="0"/>"#,
            ),
            ("direct", r#"<mister mode="direct"/>"#),
        ],
    );
    let snes = systems.iter().find(|s| s.get_name() == "snes").unwrap();
    let mario = game(snes, "Mario");
    assert!(is_enabled(&mario));
    assert!(has_save_states(&mario));
    let states = game_states(&mario);
    assert_eq!(states.emulator, "mister");
    assert_eq!(states.core, "SNES");
    assert_eq!(states.states.len(), 1);
    assert_eq!(states.states[0].slot, 2);
    assert!(!states.supports_auto_save && !states.supports_incremental);

    // launching from slot 2 asks the launcher to load it
    launch_from(&mario, (*states.states[0]).clone());
    assert_eq!(take_launched_for_tests().len(), 1);
    // no `<command>` placeholders on a MiSTer
    let source = mario.get_source_file_data();
    assert_eq!(
        LaunchPlaceholders::new(&source)
            .expand("STATE_SLOT")
            .as_deref(),
        Some("")
    );
    on_game_ended(&mario);
    mister::launcher::set_pending_state_load(None);

    // a game loaded directly: no core known before it runs
    let arcade = systems.iter().find(|s| s.get_name() == "direct").unwrap();
    let pacman = game(arcade, "pacman");
    assert!(!is_enabled(&pacman));
    assert!(!has_save_states(&pacman));

    set_mister_for_tests(None);
    reset();
    unload_systems();
}

/// The core of a MiSTer game is planned once per core choice: later
/// questions (each list populate, cursor stop, help prompt) reuse it.
#[test]
fn mister_cores_are_planned_once_per_game_and_core_choice() {
    let env = setup();
    reset();
    let root = tempfile::tempdir().unwrap();
    let root_s = root.path().to_str().unwrap();
    set_mister_for_tests(Some(root_s));
    touch(&format!("{root_s}/SNES"), &["Mario_2.ss"]);
    env.write("snes/Mario.nes", "");
    let systems = load_systems(
        &env,
        &[(
            "snes",
            r#"<mister rbf="_Console/SNES" type="f" index="0"/>"#,
        )],
    );
    let mario = game(&systems[0], "Mario");
    let source = mario.get_source_file_data();
    assert_eq!(mister_core(&source).as_deref(), Some("SNES"));
    let cached = |f: &dyn Fn(&mut MisterCore)| {
        MISTER_CORES.with(|c| f(c.borrow_mut().get_mut(source.get_path()).unwrap()));
    };
    // the answer kept is the one given (the plan is not made again)
    cached(&|e| e.core = Some("Kept".to_owned()));
    assert_eq!(mister_core(&source).as_deref(), Some("Kept"));
    assert!(!has_save_states(&mario));
    // another core choice (or system) plans again
    cached(&|e| e.choice = "other".to_owned());
    assert_eq!(mister_core(&source).as_deref(), Some("SNES"));
    assert!(has_save_states(&mario));
    cached(&|e| e.system = "other".to_owned());
    assert_eq!(mister_core(&source).as_deref(), Some("SNES"));

    set_mister_for_tests(None);
    reset();
    unload_systems();
}

#[test]
fn service_shows_the_picker_before_a_launch() {
    let env = setup();
    let (system, saves) = emulator_system(&env, &["Mario.nes", "Zelda.nes"]);
    touch(&saves, &["Mario.state1"]);
    let mario = game(&system, "Mario");
    let zelda = game(&system, "Zelda");
    let service = Service;
    use crate::app::views::gamelist::hooks::SaveStates as _;

    assert!(service.is_enabled(&mario));
    assert!(!service.is_enabled(&system.get_root_folder().clone()));
    assert!(!service.launch(&mario), "SHOW SAVESTATE MANAGER off");

    crate::core::system_conf::set("global.savestates", "2");
    assert!(!service.launch(&zelda), "no states");
    let before = crate::core::window::get_gui_stack_size();
    assert!(service.launch(&mario));
    assert_eq!(crate::core::window::get_gui_stack_size(), before + 1);

    crate::core::system_conf::set("global.savestates", "1");
    assert!(service.launch(&zelda));
    crate::core::system_conf::set("global.savestates", "");

    while crate::core::window::get_gui_stack_size() > before {
        let id = crate::core::window::peek_gui_id().unwrap();
        crate::core::window::remove_gui(id);
    }
    reset();
    unload_systems();
}

#[test]
fn menu_rows_need_save_states() {
    use crate::app::guis::gui_settings::test_util as gs;

    let env = setup();
    reset();
    let mut s = GuiSettings::new("OTHER SETTINGS");
    add_menu_rows(&mut s);
    assert!(gs::labels(s.menu()).is_empty(), "no es_savestates.cfg");

    let _ = emulator_system(&env, &["Mario.nes"]);
    let mut s = GuiSettings::new("OTHER SETTINGS");
    add_menu_rows(&mut s);
    // AUTO SAVE/LOAD and SHOW SAVESTATE MANAGER have descriptions
    let labels = gs::labels(s.menu());
    assert_eq!(labels.len(), 3, "{labels:?}");
    assert_eq!(labels[1], "INCREMENTAL SAVESTATES");
    s.save();
    // the defaults store nothing
    assert_eq!(crate::core::system_conf::get("global.autosave"), "");
    assert_eq!(
        crate::core::system_conf::get("global.incrementalsavestates"),
        ""
    );
    assert_eq!(crate::core::system_conf::get("global.savestates"), "");
    reset();
    unload_systems();
}

#[test]
fn batocera_installations_append_the_state_arguments() {
    let env = setup();
    let (system, saves) = emulator_system_with(
        &env,
        &["Mario.nes", "Zelda.nes"],
        "emulatorlauncher -system %SYSTEM% -rom %ROM%",
    );
    touch(&saves, &["Mario.state1", "Mario.state.auto"]);
    let mario = game(&system, "Mario");
    // (the layouts read before the installation changes the folders)
    assert!(is_enabled(&mario));
    crate::core::installation::set_batocera_for_test(true);
    let rom = crate::core::utils::file_system_util::get_escaped_path(mario.get_path());
    let base = format!("emulatorlauncher -system snes -rom {rom}");

    // a plain launch: the next free slot (incremental layout)
    assert_eq!(
        mario.launch_command().command,
        format!("{base} -state_slot 2")
    );
    // a game without states: nothing
    let zelda = game(&system, "Zelda");
    let zelda_rom = crate::core::utils::file_system_util::get_escaped_path(zelda.get_path());
    assert_eq!(
        zelda.launch_command().command,
        format!("emulatorlauncher -system snes -rom {zelda_rom}")
    );

    // AUTO SAVE/LOAD on: the auto save
    crate::core::system_conf::set("global.autosave", "1");
    assert_eq!(
        mario.launch_command().command,
        format!("{base} -state_slot 2 -state_file \"{saves}/Mario.state.auto\"")
    );
    crate::core::system_conf::set("global.autosave", "");

    // START NEW GAME
    launch_from(&mario, SaveState::pseudo(SLOT_NEW_GAME));
    take_launched_for_tests();
    assert_eq!(
        mario.launch_command().command,
        format!("{base} -autosave 0 -state_slot 2")
    );

    // a state chosen in the picker, not incremental: its own slot
    crate::core::system_conf::set("global.incrementalsavestates", "0");
    let slot1 = get_save_states(&mario)
        .into_iter()
        .find(|s| s.slot == 1)
        .unwrap();
    launch_from(&mario, (*slot1).clone());
    take_launched_for_tests();
    assert_eq!(
        mario.launch_command().command,
        format!("{base} -state_slot 1 -state_file \"{saves}/Mario.state1\"")
    );
    crate::core::system_conf::set("global.incrementalsavestates", "");

    // a template placing the arguments itself: nothing appended
    crate::core::installation::set_batocera_for_test(false);
    let (system, _) = emulator_system_with(
        &env,
        &["Mario.nes"],
        "emulatorlauncher -system %SYSTEM% %STATE_ARGS% -rom %ROM%",
    );
    let mario = game(&system, "Mario");
    assert!(is_enabled(&mario));
    crate::core::installation::set_batocera_for_test(true);
    assert_eq!(
        mario.launch_command().command,
        format!("emulatorlauncher -system snes -state_slot 2 -rom {rom}")
    );

    // not a Batocera installation: ES's command (E7)
    crate::core::installation::set_batocera_for_test(false);
    let (system, _) = emulator_system_with(
        &env,
        &["Mario.nes"],
        "emulatorlauncher -system %SYSTEM% -rom %ROM%",
    );
    let mario = game(&system, "Mario");
    assert_eq!(mario.launch_command().command, base);

    reset();
    unload_systems();
}

#[test]
fn a_state_file_appended_is_escaped_as_the_placeholder() {
    let env = setup();
    let (system, saves) = emulator_system_with(
        &env,
        &["M$x.nes"],
        "emulatorlauncher -system %SYSTEM% -rom %ROM%",
    );
    touch(&saves, &["M$x.state1"]);
    let m = game(&system, "M$x");
    assert!(is_enabled(&m));
    crate::core::installation::set_batocera_for_test(true);
    let rom = crate::core::utils::file_system_util::get_escaped_path(m.get_path());
    crate::core::system_conf::set("global.incrementalsavestates", "0");
    let slot1 = get_save_states(&m)
        .into_iter()
        .find(|s| s.slot == 1)
        .unwrap();
    launch_from(&m, (*slot1).clone());
    take_launched_for_tests();
    // Batocera's `"<path>"`, its `$` given a backslash (SEC-7)
    assert_eq!(
        m.launch_command().command,
        format!(
            "emulatorlauncher -system snes -rom {rom} -state_slot 1 -state_file \"{saves}/M\\$x.state1\""
        )
    );
    crate::core::system_conf::set("global.incrementalsavestates", "");
    reset();
    unload_systems();
}

#[test]
fn a_monitor_given_comes_before_the_state_arguments() {
    let env = setup();
    let (system, _) = emulator_system_with(
        &env,
        &["Mario.nes"],
        "emulatorlauncher -system %SYSTEM% -rom %ROM%",
    );
    let saves = format!(
        "{}/saves/snes",
        crate::core::utils::file_system_util::get_parent(
            &crate::core::utils::file_system_util::get_home_path()
        )
    );
    touch(&saves, &["Mario.state1"]);
    let mario = game(&system, "Mario");
    let rom = crate::core::utils::file_system_util::get_escaped_path(mario.get_path());
    let base = format!("emulatorlauncher -system snes -rom {rom}");
    assert!(is_enabled(&mario));

    // no --monitor (Batocera's -1): nothing
    assert_eq!(mario.launch_command().command, base);

    // --monitor 1: ` -monitor 1` on every installation (L18)
    crate::app::file_data::set_launch_monitor(1);
    assert_eq!(mario.launch_command().command, format!("{base} -monitor 1"));
    // Batocera's order: the monitor, then the save-state arguments
    crate::core::installation::set_batocera_for_test(true);
    assert_eq!(
        mario.launch_command().command,
        format!("{base} -monitor 1 -state_slot 2")
    );
    crate::core::installation::set_batocera_for_test(false);

    // a command without ` -system `: nothing
    let (system, _) = emulator_system_with(&env, &["Mario.nes"], "emu %ROM% -system");
    let mario = game(&system, "Mario");
    assert_eq!(mario.launch_command().command, format!("emu {rom} -system"));
    crate::app::file_data::set_launch_monitor(-1);

    reset();
    unload_systems();
}

#[test]
fn retroarch_layout_arguments() {
    let config = Rc::new(SaveStateConfig::retroarch());
    assert!(config.racommands && config.incremental && config.autosave);
    let ctx = SetupContext {
        other_emulator: true,
        supports_incremental: true,
        next_slot: 3,
        incremental_setting: true,
        use_current_slot: false,
    };
    let state = |slot: i32, file: &str| {
        let mut s = SaveState::pseudo(slot);
        s.file_name = file.to_owned();
        s.config = Some(config.clone());
        s
    };
    // RetroArch loads its auto state: `-autosave 1`, never `-state_file`,
    // no emulator switch
    let args = state(SLOT_AUTO, "/s/G.state.auto").setup_save_state(&ctx);
    assert_eq!(args.to_command_line(), "-autosave 1 -state_slot 3");
    assert_eq!(args.emulator_core, None);
    assert_eq!(
        state(1, "/s/G.state1")
            .setup_save_state(&ctx)
            .to_command_line(),
        "-state_slot 3 -autosave 1"
    );
    let not_incremental = SetupContext {
        incremental_setting: false,
        ..ctx
    };
    assert_eq!(
        state(1, "/s/G.state1")
            .setup_save_state(&not_incremental)
            .to_command_line(),
        "-state_slot 1 -autosave 1"
    );
    assert_eq!(
        state(1, "")
            .setup_save_state(&not_incremental)
            .to_command_line(),
        "-state_slot 1"
    );
    // no file side for pseudo states, the auto save or another layout
    assert_eq!(
        state(SLOT_AUTO, "/s/G.state.auto").setup_retroarch_files(&ctx),
        None
    );
    assert_eq!(
        SaveState::pseudo(SLOT_NEW_GAME).setup_retroarch_files(&ctx),
        None
    );
    let mut other = state(1, "/s/G.state1");
    other.config = Some(Rc::new(layout(
        r#"<emulator name="libretro" file="{{romfilename}}.state{{slot}}"/>"#,
    )));
    assert_eq!(other.setup_retroarch_files(&ctx), None);
}

/// The text of a file, `None` when it does not exist.
fn read(path: &str) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// A Batocera installation without `es_savestates.cfg` (Batocera's
/// RetroArch layout): `snes` with `Mario` and its states (slots 0 and 1,
/// the auto save, screenshots, each file holding its own name); the game,
/// the folder and the command without arguments. Plain ES mode first:
/// nothing.
fn retroarch_layout_game(env: &Env) -> (FileDataRef, String, String) {
    reset();
    env.write("snes/Mario.nes", "");
    let systems = load_systems(
        env,
        &[(
            "snes",
            "<emulators><emulator name=\"libretro\" command=\"emulatorlauncher -system %SYSTEM% -rom %ROM%\">\
             <cores><core default=\"true\">snes9x</core></cores></emulator></emulators>",
        )],
    );
    let mario = game(&systems[0], "Mario");
    let rom = crate::core::utils::file_system_util::get_escaped_path(mario.get_path());

    // plain ES mode without es_savestates.cfg: no save states, nothing done
    assert!(!is_enabled(&mario));
    prepare_launch(&mario);

    crate::core::installation::set_batocera_for_test(true);
    reset();
    let saves = SaveStateConfig::retroarch().get_directory("snes");
    touch(
        &saves,
        &[
            "Mario.state",
            "Mario.state1",
            "Mario.state1.png",
            "Mario.state.auto",
            "Mario.state.auto.png",
        ],
    );
    assert!(is_enabled(&mario));
    assert_eq!(get_save_states(&mario).len(), 3);
    (
        mario,
        saves,
        format!("emulatorlauncher -system snes -rom {rom}"),
    )
}

/// The state of `game` in `slot`, chosen in the picker.
fn pick_slot(game: &FileDataRef, slot: i32) {
    let state = (*get_save_states(game)
        .into_iter()
        .find(|s| s.slot == slot)
        .unwrap())
    .clone();
    launch_from(game, state);
    take_launched_for_tests();
}

#[test]
fn batocera_retroarch_layout_copies_states_around_a_launch() {
    let env = setup();
    let (mario, saves, base) = retroarch_layout_game(&env);
    let file = |name: &str| format!("{saves}/{name}");

    // slot 0, incremental: RetroArch loads the auto state and saves into
    // the next free slot
    pick_slot(&mario, 0);
    assert_eq!(
        mario.launch_command().command,
        format!("{base} -state_slot 2 -autosave 1")
    );
    prepare_launch(&mario);
    assert_eq!(
        read(&file("Mario.state.auto")).as_deref(),
        Some("Mario.state")
    );
    assert_eq!(
        read(&file("Mario.state.auto.bak")).as_deref(),
        Some("Mario.state.auto")
    );
    assert_eq!(read(&file("Mario.state.auto.png")), None);
    assert_eq!(
        read(&file("Mario.state.auto.png.bak")).as_deref(),
        Some("Mario.state.auto.png")
    );
    assert_eq!(read(&file("Mario.state2")).as_deref(), Some("Mario.state"));
    // the game ends without saving: the copy in slot 2 goes, the auto
    // state and its screenshot come back
    fs::write(file("Mario.state.auto"), "written by RetroArch").unwrap();
    on_game_ended(&mario);
    assert_eq!(read(&file("Mario.state2")), None);
    assert_eq!(
        read(&file("Mario.state.auto")).as_deref(),
        Some("Mario.state.auto")
    );
    assert_eq!(
        read(&file("Mario.state.auto.png")).as_deref(),
        Some("Mario.state.auto.png")
    );
    assert_eq!(read(&file("Mario.state.auto.bak")), None);
    assert_eq!(read(&file("Mario.state.auto.png.bak")), None);

    // the game saved into slot 2: kept
    pick_slot(&mario, 0);
    prepare_launch(&mario);
    fs::write(file("Mario.state2"), "saved in the game").unwrap();
    on_game_ended(&mario);
    assert_eq!(
        read(&file("Mario.state2")).as_deref(),
        Some("saved in the game")
    );

    crate::core::installation::set_batocera_for_test(false);
    reset();
    unload_systems();
}

/// SEC-14: a game interrupted (a crash, a power cut) left its backups
/// behind; the next launch put them back instead of losing the user's
/// own auto state.
#[test]
fn batocera_retroarch_layout_puts_back_what_an_interrupted_game_left() {
    let env = setup();
    let (mario, saves, _) = retroarch_layout_game(&env);
    let file = |name: &str| format!("{saves}/{name}");

    // a launch from slot 0, interrupted: the frontend never came back, so
    // the auto state holds the copy of slot 0 and its `.bak` the user's own
    pick_slot(&mario, 0);
    prepare_launch(&mario);
    assert_eq!(
        read(&file("Mario.state.auto")).as_deref(),
        Some("Mario.state")
    );
    assert_eq!(
        read(&file("Mario.state.auto.bak")).as_deref(),
        Some("Mario.state.auto")
    );

    // the next run, launching from slot 1: the backup is put back first,
    // so the user's own auto state is the one backed up again
    reset();
    pick_slot(&mario, 1);
    prepare_launch(&mario);
    assert_eq!(
        read(&file("Mario.state.auto.bak")).as_deref(),
        Some("Mario.state.auto"),
        "the user's own auto state, not the copy of a state"
    );
    assert_eq!(
        read(&file("Mario.state.auto.png.bak")).as_deref(),
        Some("Mario.state.auto.png")
    );
    assert_eq!(
        read(&file("Mario.state.auto")).as_deref(),
        Some("Mario.state1")
    );
    on_game_ended(&mario);
    assert_eq!(
        read(&file("Mario.state.auto")).as_deref(),
        Some("Mario.state.auto")
    );
    assert_eq!(read(&file("Mario.state.auto.bak")), None);

    // interrupted again, then a plain launch (no state chosen): the game's
    // auto state says where the backups are, and they are put back
    pick_slot(&mario, 1);
    prepare_launch(&mario);
    assert_eq!(
        read(&file("Mario.state.auto")).as_deref(),
        Some("Mario.state1")
    );
    reset();
    prepare_launch(&mario);
    assert_eq!(
        read(&file("Mario.state.auto")).as_deref(),
        Some("Mario.state.auto")
    );
    assert_eq!(read(&file("Mario.state.auto.bak")), None);
    assert_eq!(read(&file("Mario.state.auto.png.bak")), None);
    on_game_ended(&mario);
    assert_eq!(
        read(&file("Mario.state.auto")).as_deref(),
        Some("Mario.state.auto")
    );

    crate::core::installation::set_batocera_for_test(false);
    reset();
    unload_systems();
}

/// SEC-14: a copy that cannot be made loses neither file, and the auto
/// state a launch created (there was none before) is removed after the
/// game, as Batocera does.
#[test]
fn batocera_retroarch_layout_copies_lose_nothing() {
    let _env = setup();
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_str().unwrap();
    let (src, dst) = (format!("{d}/from"), format!("{d}/to"));

    // the source cannot be read: the destination keeps its own bytes and
    // no temporary file is left behind
    fs::write(&dst, "the user's save").unwrap();
    assert!(!state::copy_over(&format!("{d}/missing"), &dst));
    assert_eq!(read(&dst).as_deref(), Some("the user's save"));
    assert_eq!(read(&format!("{dst}.tmp")), None);
    // a folder in the way of the temporary file: the destination again
    fs::create_dir(format!("{dst}.tmp")).unwrap();
    fs::write(&src, "the new save").unwrap();
    assert!(!state::copy_over(&src, &dst));
    assert_eq!(read(&dst).as_deref(), Some("the user's save"));
    fs::remove_dir(format!("{dst}.tmp")).unwrap();
    // it can be made: all of the new bytes, nothing left behind
    assert!(state::copy_over(&src, &dst));
    assert_eq!(read(&dst).as_deref(), Some("the new save"));
    assert_eq!(read(&format!("{dst}.tmp")), None);
}

#[test]
fn batocera_retroarch_layout_without_an_auto_state() {
    let env = setup();
    let (mario, saves, _) = retroarch_layout_game(&env);
    let file = |name: &str| format!("{saves}/{name}");

    // no auto state before the launch: its copy is removed afterwards
    // (Batocera's own behavior), nothing is left to put back
    for name in ["Mario.state.auto", "Mario.state.auto.png"] {
        fs::remove_file(file(name)).unwrap();
    }
    reset();
    pick_slot(&mario, 1);
    prepare_launch(&mario);
    assert_eq!(
        read(&file("Mario.state.auto")).as_deref(),
        Some("Mario.state1")
    );
    assert_eq!(read(&file("Mario.state.auto.bak")), None);
    on_game_ended(&mario);
    assert_eq!(read(&file("Mario.state.auto")), None);
    assert_eq!(read(&file("Mario.state1")).as_deref(), Some("Mario.state1"));

    // the state file disappeared between the choice and the launch: the
    // auto state is not replaced by a truncated copy, the slot's own file
    // is left alone
    pick_slot(&mario, 1);
    fs::remove_file(file("Mario.state1")).unwrap();
    prepare_launch(&mario);
    assert_eq!(read(&file("Mario.state.auto")), None);
    on_game_ended(&mario);

    crate::core::installation::set_batocera_for_test(false);
    reset();
    unload_systems();
}

#[test]
fn batocera_retroarch_layout_other_launches() {
    let env = setup();
    let (mario, saves, base) = retroarch_layout_game(&env);
    let file = |name: &str| format!("{saves}/{name}");

    // not incremental: the state's own slot, no copy to a new slot
    crate::core::system_conf::set("global.incrementalsavestates", "0");
    pick_slot(&mario, 1);
    assert_eq!(
        mario.launch_command().command,
        format!("{base} -state_slot 1 -autosave 1")
    );
    prepare_launch(&mario);
    assert_eq!(
        read(&file("Mario.state.auto")).as_deref(),
        Some("Mario.state1")
    );
    assert_eq!(read(&file("Mario.state3")), None);
    on_game_ended(&mario);
    assert_eq!(
        read(&file("Mario.state.auto")).as_deref(),
        Some("Mario.state.auto")
    );
    crate::core::system_conf::set("global.incrementalsavestates", "");

    // a plain launch: nothing copied
    prepare_launch(&mario);
    assert_eq!(read(&file("Mario.state.auto.bak")), None);
    on_game_ended(&mario);

    // with es_savestates.cfg (Batocera 43.1 installs one): its layouts,
    // `-state_file`, no copies
    let user_es = crate::core::paths::get().user_emulation_station.clone();
    fs::create_dir_all(&user_es).unwrap();
    fs::write(
        format!("{user_es}/es_savestates.cfg"),
        r#"<savestates><emulator name="libretro" directory="{{system}}" file="{{romfilename}}.state{{slot}}"
           autosave="true" autosave_file="{{romfilename}}.state.auto" incremental="true"/></savestates>"#,
    )
    .unwrap();
    reset();
    pick_slot(&mario, 0);
    assert!(mario.launch_command().command.contains(" -state_file "));
    prepare_launch(&mario);
    assert_eq!(read(&file("Mario.state.auto.bak")), None);
    on_game_ended(&mario);

    crate::core::installation::set_batocera_for_test(false);
    reset();
    unload_systems();
}
