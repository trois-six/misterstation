//! Characterization of the main menu's Batocera additions.

use std::rc::Rc;

use super::super::gui_loading::GuiLoading;
use super::super::gui_settings::test_util::*;
use super::tests::*;
use super::*;
use crate::app::system_data::{SystemData, SystemDataRef, SystemEnvironmentData};
use crate::core::backend::keycodes::SDLK_UP as KEY_UP;
use crate::core::components::i_list::IListComponent;

/// A game system scanning `<home>/roms/<name>`, where `files` are
/// created, added to the system list.
fn game_system(env: &Env, name: &str, files: &[&str]) -> SystemDataRef {
    let start = env.home.path().join("roms").join(name);
    std::fs::create_dir_all(&start).unwrap();
    for f in files {
        std::fs::write(start.join(f), "").unwrap();
    }
    let env_data = Rc::new(SystemEnvironmentData {
        start_path: start.to_str().unwrap().to_owned(),
        search_extensions: vec![".nes".to_owned()],
        ..SystemEnvironmentData::default()
    });
    let system = SystemData::new(name, &name.to_uppercase(), env_data, name, false);
    system_data::with_system_vector(|v| v.push(system.clone()));
    system
}

/// The row labelled `label` in the top settings menu.
fn row(label: &str) -> usize {
    top_settings_labels()
        .iter()
        .position(|l| l == label)
        .unwrap_or_else(|| panic!("no row {label}"))
}

/// Moves to the row labelled `label` of the top settings menu.
fn go_to(env: &Env, label: &str) {
    go_to_row(env, row(label));
}

fn cleanup() {
    system_data::with_system_vector(Vec::clear);
    ext::take_log();
    set_defaults();
}

#[test]
fn unlock_entry_needs_the_passkey() {
    let env = Env::new();
    // read by the (per thread) UI mode controller when first used
    settings::set_string("UIMode_passkey", "uuddlrlrba");
    set_defaults();
    settings::set_string("UIMode", "Kid");
    push_menu();
    let entries = main_entries_restricted();
    let unlock = entries
        .iter()
        .position(|e| *e == "UNLOCK USER INTERFACE MODE")
        .unwrap();
    go_to_row(&env, unlock);
    env.press(KEY_A);
    assert!(top_is::<GuiUnlockUiMode>());
    with_top(|g: &GuiUnlockUiMode| {
        assert_eq!(
            g.menu().borrow().title().borrow().text(),
            "UNLOCK USER INTERFACE MODE"
        );
        assert_eq!(labels(g.menu()), ["ENTER THE CODE NOW TO UNLOCK"]);
    });

    // B is part of the passkey: it does not close the box
    env.press(KEY_START); // resets a passkey in progress
    env.press(KEY_B);
    assert!(top_is::<GuiUnlockUiMode>());

    // uuddlrlrba
    for key in [
        KEY_UP, KEY_UP, KEY_DOWN, KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_LEFT, KEY_RIGHT, KEY_B, KEY_A,
    ] {
        env.press(key);
    }
    window::flush_deferred();
    assert_eq!(settings::get_string("UIMode"), "Full");
    assert_eq!(window::get_gui_stack_size(), 1);
    cleanup();
}

#[test]
fn unlock_box_closes_with_its_back_button() {
    let env = Env::new();
    set_defaults();
    settings::set_string("UIMode", "Kid");
    exit_kid_mode();
    assert!(top_is::<GuiUnlockUiMode>());
    env.press(KEY_DOWN);
    env.press(KEY_A);
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), 1);
    assert_eq!(settings::get_string("UIMode"), "Kid");
    cleanup();
}

#[test]
fn fast_shutdown_skips_the_gamelists() {
    let env = Env::new();
    set_defaults();
    take_quit_requests();
    settings::set_bool("IgnoreGamelist", false);
    open_quit_menu();
    go_to(&env, "FAST SHUTDOWN SYSTEM");
    env.press(KEY_A);
    with_top(|m: &GuiMsgBox| {
        assert_eq!(
            m.msg().borrow().text(),
            "REALLY SHUTDOWN WITHOUT SAVING METADATA?"
        );
    });
    env.press(KEY_A);
    assert_eq!(take_quit_requests(), [QuitMode::Shutdown]);
    assert!(settings::get_bool("IgnoreGamelist"));
    settings::set_bool("IgnoreGamelist", false);
    cleanup();
}

#[test]
fn quick_access_menu() {
    let env = Env::new();
    set_defaults();
    open_quick_access_menu();
    with_top(|s: &GuiSettings| {
        assert_eq!(s.menu().borrow().title().borrow().text(), "QUICK ACCESS");
        // centered on the screen
        let m = s.menu().borrow();
        let size = m.get_size();
        assert_eq!(m.get_position().y, (720.0 - size.y) / 2.0);
    });
    assert_rows(
        &top_settings_labels(),
        &[],
        &[
            "LAUNCH SCREENSAVER",
            "RESTART MISTERSTATION",
            "QUIT MISTERSTATION",
            "RESTART SYSTEM",
            "SHUTDOWN SYSTEM",
            "FAST SHUTDOWN SYSTEM",
        ],
    );
    go_to(&env, "LAUNCH SCREENSAVER");
    env.press(KEY_A);
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), 1);
    cleanup();
}

/// J6: with a `notice.pdf`, QUICK ACCESS has VIEW USER MANUAL (after
/// LAUNCH SCREENSAVER) in a build with the `pdf` feature, which opens the
/// manual's pages and closes the menu; without the feature, no entry.
#[test]
fn quick_access_view_user_manual() {
    use crate::app::guis::gui_image_viewer::{GuiImageViewer, test_util::one_page_pdf};
    let env = Env::new();
    set_defaults();
    let notice = env.home.path().join(".emulationstation/notice.pdf");
    std::fs::write(&notice, one_page_pdf()).unwrap();
    open_quick_access_menu();
    let labels = top_settings_labels();
    let has_entry = labels.iter().any(|l| l == "VIEW USER MANUAL");
    assert_eq!(has_entry, cfg!(feature = "pdf"), "{labels:?}");
    if has_entry {
        assert_rows(
            &labels,
            &[],
            &[
                "LAUNCH SCREENSAVER",
                "VIEW USER MANUAL",
                "QUIT MISTERSTATION",
            ],
        );
        go_to(&env, "VIEW USER MANUAL");
        env.press(KEY_A);
        window::flush_deferred();
        // the stand-in for the view controller, then the viewer
        assert_eq!(window::get_gui_stack_size(), 2);
        with_top(|v: &GuiImageViewer| assert_eq!(v.count(), 1));
    }
    clear_stack();
    std::fs::remove_file(&notice).unwrap();
    cleanup();
}

#[test]
fn live_volume_slider_is_persisted() {
    let env = Env::new();
    set_defaults();
    ext::take_log();
    open_sound_settings();
    let before = volume_control::get_volume();
    env.press(KEY_RIGHT);
    // applied while the slider moves
    let expected = format!("volume {}", (before + 1).min(100));
    assert_eq!(ext::take_log(), std::slice::from_ref(&expected));
    env.press(KEY_B);
    assert_eq!(ext::take_log(), [expected]);
    assert_eq!(
        system_conf::get(VOLUME_KEY),
        (before + 1).min(100).to_string()
    );
    assert!(env.settings_file().contains("name=\"audio.volume\""));
    cleanup();
}

#[test]
fn screen_reader_switch_in_other_settings() {
    use crate::core::text_to_speech::{self as tts, test_support};
    let env = Env::new();
    set_defaults();
    test_support::finish();
    open_other_settings();
    go_to(&env, "SCREEN READER (TEXT TO SPEECH)");
    env.press(KEY_A);
    env.press(KEY_B);
    assert!(tts::is_enabled());
    assert!(settings::get_bool("TTS"));
    assert!(env.settings_file().contains("name=\"TTS\""));
    assert_eq!(test_support::take_texts(), ["SCREEN READER ENABLED"]);

    // the switch shows the reader's state; off again
    open_other_settings();
    go_to(&env, "SCREEN READER (TEXT TO SPEECH)");
    test_support::take_texts();
    env.press(KEY_A);
    env.press(KEY_B);
    assert!(!tts::is_enabled());
    assert!(!settings::get_bool("TTS"));

    // without espeak: a message says what to install, TTS stays off
    test_support::uninstall();
    open_other_settings();
    go_to(&env, "SCREEN READER (TEXT TO SPEECH)");
    env.press(KEY_A);
    env.press(KEY_B);
    assert!(!tts::is_enabled());
    assert!(!settings::get_bool("TTS"));
    let top = window::peek_gui().expect("message box");
    assert!(
        top.borrow()
            .as_any()
            .is::<crate::core::guis::gui_msg_box::GuiMsgBox>()
    );
    window::remove_gui(top.borrow().id());
    window::flush_deferred();
    test_support::finish();
    cleanup();
}

#[test]
fn reboot_and_reload_flags_act_when_the_menu_closes() {
    let env = Env::new();
    set_defaults();
    let vsync = settings::get_bool("VSync");
    settings::set_int("IndexDirectoryDepth", 0);
    ext::take_log();

    open_other_settings();
    go_to(&env, "VSYNC");
    env.press(KEY_A);
    env.press(KEY_B);
    assert_eq!(settings::get_bool("VSync"), !vsync);
    // kept for the next start under a key ES's file can hold
    assert_eq!(settings::get_bool(settings::SAVED_VSYNC), !vsync);
    assert_eq!(
        env.settings_file().contains("name=\"SavedVSync\""),
        vsync,
        "saved only when off"
    );
    assert!(!env.settings_file().contains("name=\"VSync\""));
    assert_eq!(ext::take_log(), ["reboot required false"]);
    settings::set_bool("VSync", vsync);
    settings::set_bool(settings::SAVED_VSYNC, vsync);

    open_other_settings();
    go_to(&env, "DIRECTORY DEPTH TO INDEX");
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(settings::get_int("IndexDirectoryDepth"), 1);
    assert_eq!(ext::take_log(), ["reload games false"]);

    // nothing changed: nothing done
    open_other_settings();
    env.press(KEY_B);
    assert!(ext::take_log().is_empty());

    settings::set_int("IndexDirectoryDepth", 0);
    cleanup();
}

#[test]
fn log_level_is_applied() {
    let env = Env::new();
    set_defaults();
    settings::set_string("LogLevel", "");
    open_other_settings();
    go_to(&env, "LOG LEVEL");
    for _ in 0..4 {
        env.press(KEY_RIGHT);
    }
    env.press(KEY_B);
    assert_eq!(settings::get_string("LogLevel"), "debug");
    assert_eq!(es_log::get_reporting_level(), LogLevel::Debug);

    open_other_settings();
    go_to(&env, "LOG LEVEL");
    env.press(KEY_LEFT);
    env.press(KEY_B);
    assert_eq!(es_log::get_reporting_level(), LogLevel::Error);

    // default: ES's level, nothing stored
    open_other_settings();
    go_to(&env, "LOG LEVEL");
    for _ in 0..3 {
        env.press(KEY_LEFT);
    }
    env.press(KEY_B);
    assert_eq!(es_log::get_reporting_level(), LogLevel::Info);
    assert!(!env.settings_file().contains("LogLevel"));
    cleanup();
}

#[test]
fn update_gamelists_asks_first() {
    let env = Env::new();
    set_defaults();
    ext::take_log();
    open_other_settings();
    go_to(&env, "UPDATE GAMELISTS");
    env.press(KEY_A);
    with_top(|m: &GuiMsgBox| {
        assert_eq!(m.msg().borrow().text(), "REALLY UPDATE GAMELISTS?");
    });
    // NO
    env.press(KEY_RIGHT);
    env.press(KEY_A);
    assert!(ext::take_log().is_empty());
    // YES
    env.press(KEY_A);
    env.press(KEY_A);
    assert_eq!(ext::take_log(), ["reload games true with triggers"]);
    update_game_lists(false);
    assert_eq!(ext::take_log(), ["reload games false with triggers"]);
    cleanup();
}

#[test]
fn reset_file_extensions_forgets_hidden_extensions() {
    let env = Env::new();
    set_defaults();
    game_system(&env, "nes", &[]);
    settings::set_string("nes.HiddenExt", "zip");
    ext::take_log();
    open_other_settings();
    go_to(&env, "RESET FILE EXTENSIONS");
    env.press(KEY_A);
    assert!(settings::string_keys_starting_with("nes.HiddenExt").is_empty());
    assert!(!env.settings_file().contains("nes.HiddenExt"));
    assert_eq!(ext::take_log(), ["reload games false"]);
    cleanup();
}

#[test]
fn clean_and_reset_usage_show_their_progress() {
    let env = Env::new();
    set_defaults();
    let nes = game_system(&env, "nes", &["a.nes"]);
    let game = nes.get_root_folder().get_children()[0].clone();
    game.metadata.borrow_mut().set("playcount", "3");
    ext::take_log();

    open_other_settings();
    go_to(&env, "CLEAN GAMELISTS & REMOVE UNUSED MEDIA");
    env.press(KEY_A);
    with_top(|m: &GuiMsgBox| assert_eq!(m.msg().borrow().text(), "ARE YOU SURE?"));
    env.press(KEY_A);
    assert_eq!(
        ext::take_log(),
        ["progress Cleaning: NES 0", "close progress"]
    );

    // RESET GAMELISTS USAGE DATA is the next row
    env.press(KEY_DOWN);
    env.press(KEY_A);
    env.press(KEY_A);
    assert_eq!(
        ext::take_log(),
        [
            "progress Cleaning: NES 0",
            "close progress",
            "reload games false"
        ]
    );
    assert_eq!(game.metadata.borrow().get("playcount"), "0");
    take_without_saving();
    cleanup();
}

#[test]
fn redetection_runs_in_a_loading_popup() {
    let env = Env::new();
    set_defaults();
    let nes = game_system(&env, "nes", &["Game (France).nes"]);
    let game = nes.get_root_folder().get_children()[0].clone();
    game.metadata.borrow_mut().set("region", "");
    game.metadata.borrow_mut().set("lang", "");

    open_other_settings();
    go_to(&env, "REDETECT ALL GAMES' LANG/REGION");
    env.press(KEY_A);
    assert!(top_is::<GuiLoading<usize>>());
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            if !top_is::<GuiLoading<usize>>() {
                return true;
            }
            window::update(16);
            window::flush_deferred();
            false
        }),
        "redetection hangs"
    );
    assert!(top_is::<GuiSettings>());
    let md = game.metadata.borrow();
    assert!(!md.get("region").is_empty() || !md.get("lang").is_empty());
    drop(md);
    take_without_saving();
    cleanup();
}

#[test]
fn clear_caches_empties_the_temporary_folders() {
    let env = Env::new();
    set_defaults();
    let root = env.home.path().join(".emulationstation");
    std::fs::create_dir_all(root.join("tmp/sub")).unwrap();
    std::fs::write(root.join("tmp/a.txt"), "a").unwrap();
    std::fs::write(root.join("tmp/sub/b.txt"), "b").unwrap();
    std::fs::create_dir_all(root.join("pdftmp")).unwrap();
    std::fs::write(root.join("pdftmp/c.png"), "c").unwrap();
    ext::take_log();

    open_other_settings();
    go_to(&env, "CLEAR CACHES");
    env.press(KEY_A);
    for dir in ["tmp", "pdftmp"] {
        assert_eq!(std::fs::read_dir(root.join(dir)).unwrap().count(), 0);
    }
    assert_eq!(ext::take_log(), ["reload games false"]);
    take_without_saving();
    cleanup();
}

#[test]
fn startup_game_entries() {
    let env = Env::new();
    set_defaults();
    let nes = game_system(&env, "nes", &["Mario.nes"]);
    let game = nes.get_root_folder().get_children()[0].clone();

    // LAUNCH THIS GAME AT STARTUP
    let mut s = GuiSettings::new("GAME");
    add_startup_game_switch(&mut s, &game);
    window::push_gui(gui_component::make(s));
    assert_eq!(top_settings_labels(), ["LAUNCH THIS GAME AT STARTUP"]);
    env.press(KEY_A);
    env.press(KEY_B);
    assert!(game.is_startup_game());
    assert!(env.settings_file().contains("global.bootgame.path"));

    // STOP LAUNCHING THIS GAME AT STARTUP: "<game> [<folder>]"
    open_other_settings();
    with_top(|s: &GuiSettings| {
        use crate::core::components::multi_line_menu_entry::MultiLineMenuEntry;
        let i = all_labels(s.menu())
            .iter()
            .position(|l| l == "STOP LAUNCHING THIS GAME AT STARTUP")
            .unwrap();
        let m = s.menu().borrow();
        let list = m.list().borrow();
        let c = list.ilist().entries[i].data.elements[0].component.clone();
        let c = c.borrow();
        let entry = c.as_any().downcast_ref::<MultiLineMenuEntry>().unwrap();
        assert_eq!(entry.get_description(), "Mario [nes]");
    });
    go_to(&env, "STOP LAUNCHING THIS GAME AT STARTUP");
    env.press(KEY_A);
    window::flush_deferred();
    assert!(!game.is_startup_game());
    assert!(system_conf::get(file_data::STARTUP_GAME_PATH_KEY).is_empty());
    assert!(!env.settings_file().contains("global.bootgame.path"));
    assert_eq!(window::get_gui_stack_size(), 1);
    cleanup();
}

#[test]
fn system_settings_list_the_filled_entries() {
    let _env = Env::new();
    set_defaults();
    use crate::app::mister::framebuffer;
    // off a MiSTer there is no SYSTEM SETTINGS
    framebuffer::set_test_is_mister(Some(false));
    assert!(!has_system_settings());

    // in MiSTer mode it is there by default, with no setting to turn on
    framebuffer::set_test_is_mister(Some(true));
    assert!(has_system_settings());
    open_system_settings();
    let mut expected = Vec::new();
    if menu_stubs::system_information().is_some() {
        expected.push("INFORMATION");
    }
    for (label, hook) in menu_stubs::MISTER_SYSTEM_ENTRIES {
        if hook().is_some() {
            expected.push(*label);
        }
    }
    expected.push("ENABLE ROMM INTEGRATION");
    assert_eq!(expected.first(), Some(&"INFORMATION"));
    assert_eq!(top_settings_labels(), expected);
    framebuffer::set_test_is_mister(None);
    cleanup();
}

#[test]
fn files_sorted_message_is_a_toast() {
    let env = Env::new();
    set_defaults();
    push_menu();
    go_to_row(&env, row_of("UI SETTINGS"));
    env.press(KEY_A);
    go_to(&env, "IGNORE ARTICLES (NAME SORT ONLY)");
    env.press(KEY_A);
    env.press(KEY_B);
    assert!(settings::get_bool("IgnoreLeadingArticles"));
    // no info popup: the message goes to the notification queue
    assert!(top_is::<GuiMenu>());
    settings::set_bool("IgnoreLeadingArticles", false);
    cleanup();
}

#[test]
fn game_and_emulator_settings_follow_the_catalog_and_the_choices() {
    use super::super::gui_emulator_settings::GuiSystemEmulatorSettings;
    use super::super::gui_system_options::tests::{load, unload};

    // no catalog, no choice: GAME SETTINGS (tools and accounts), no
    // EMULATOR SETTINGS
    let env = Env::new();
    set_defaults();
    let labels_now = || labels(GuiMenu::new().menu());
    assert!(labels_now().iter().any(|l| l == "GAME SETTINGS"));
    assert!(!labels_now().iter().any(|l| l == "EMULATOR SETTINGS"));

    // a system with several emulators: EMULATOR SETTINGS, no catalog yet
    load(&env, false);
    let entries = labels_now();
    assert_eq!(entries, main_entries_full());
    assert!(entries.iter().any(|l| l == "GAME SETTINGS"));
    let emulators = row_of("EMULATOR SETTINGS");
    assert_eq!(emulators, row_of("GAME COLLECTION SETTINGS") + 1);
    push_menu();
    go_to_row(&env, emulators);
    env.press(KEY_A);
    assert_eq!(top_settings_labels(), ["Super Nintendo"]);
    env.press(KEY_A);
    assert!(top_is::<GuiSystemEmulatorSettings>());
    unload();

    // with the catalog: GAME SETTINGS, with its global options
    load(&env, true);
    assert_eq!(labels_now(), main_entries_full());
    push_menu();
    go_to_row(&env, row_of("GAME SETTINGS"));
    env.press(KEY_A);
    with_top(|s: &GuiSettings| {
        assert_eq!(s.menu().borrow().title().borrow().text(), "GAME SETTINGS");
    });
    let rows = top_settings_labels();
    assert_eq!(rows[0], "UPDATE GAMELISTS");
    assert!(
        rows.iter()
            .any(|l| l == "PER SYSTEM ADVANCED CONFIGURATION")
    );
    unload();
    cleanup();
}

#[test]
fn start_on_the_last_system_or_its_game_list() {
    let env = Env::new();
    set_defaults();
    settings::set_string("StartupSystem", "lastsystem");
    settings::set_string("LastSystem", "snes");
    push_menu();
    go_to_row(&env, row_of("UI SETTINGS"));
    env.press(KEY_A);
    let labels = top_settings_labels();
    let start = row("START ON SYSTEM");
    assert_eq!(labels[start + 1], "START ON GAMELIST");

    // closing keeps the choice and the last system
    env.press(KEY_B);
    assert_eq!(settings::get_string("StartupSystem"), "lastsystem");
    assert_eq!(settings::get_string("LastSystem"), "snes");

    // RESTORE LAST SELECTED -> NONE forgets it; the switch is stored
    env.press(KEY_A);
    go_to(&env, "START ON SYSTEM");
    env.press(KEY_LEFT);
    env.press(KEY_DOWN); // START ON GAMELIST
    env.press(KEY_A);
    env.press(KEY_B);
    assert_eq!(settings::get_string("StartupSystem"), "");
    assert_eq!(settings::get_string("LastSystem"), "");
    assert!(settings::get_bool("StartupOnGameList"));
    settings::set_bool("StartupOnGameList", false);
    settings::set_string("StartupSystem", "lastsystem");
    cleanup();
}

#[test]
fn language_switch_loads_the_catalog_and_rebuilds_the_main_menu() {
    use crate::core::locale;

    let env = Env::new();
    set_defaults();
    system_conf::set(LANGUAGE_KEY, "en_US");
    locale::set_language("en_US");
    ext::take_log();
    let stack = window::get_gui_stack_size();
    push_menu();
    open_ui_settings();
    go_to(&env, "LANGUAGE (REGION)");
    // the entry before ENGLISH (US): Greek
    env.press(KEY_LEFT);
    env.press(KEY_B);
    window::flush_deferred();

    assert_eq!(system_conf::get(LANGUAGE_KEY), "el_GR");
    assert_eq!(locale::current_language(), Some("el_GR"));
    assert_eq!(ext::take_log(), ["reload all false"]);
    // the main menu was rebuilt in Greek
    let title = with_top(|m: &GuiMenu| m.menu.borrow().title().borrow().text().to_owned());
    assert_eq!(title, locale::tr("MAIN MENU"));
    assert_ne!(title, "MAIN MENU");
    // UI SETTINGS closed, the old main menu replaced
    assert_eq!(window::get_gui_stack_size(), stack + 1);

    take_without_saving();
    system_conf::set(LANGUAGE_KEY, "en_US");
    locale::set_language("en_US");
    cleanup();
}

/// Q-11: an alias (`fr`) selects its language and, unchanged, is kept as
/// is when UI SETTINGS closes (Batocera's `language_choice->changed()`):
/// no rewrite, no reload, no main menu rebuilt.
#[test]
fn an_alias_language_is_kept_while_its_entry_stays_selected() {
    use crate::core::locale;

    let env = Env::new();
    set_defaults();
    system_conf::set(LANGUAGE_KEY, "fr");
    ext::take_log();
    let stack = window::get_gui_stack_size();
    push_menu();
    open_ui_settings();
    go_to(&env, "LANGUAGE (REGION)");
    env.press(KEY_B);
    window::flush_deferred();
    assert_eq!(system_conf::get(LANGUAGE_KEY), "fr");
    assert!(ext::take_log().is_empty());
    // UI SETTINGS closed, the main menu kept
    assert_eq!(window::get_gui_stack_size(), stack + 1);

    take_without_saving();
    system_conf::set(LANGUAGE_KEY, "en_US");
    locale::set_language("en_US");
    cleanup();
}

#[test]
fn option_values_are_shown_translated_and_stored_as_es_values() {
    use crate::core::locale;

    let env = Env::new();
    set_defaults();
    locale::set_language("fr");
    open_other_settings();
    let power = row(locale::tr("POWER SAVER MODES"));
    let save = row(locale::tr("SAVE METADATA"));
    with_top(|s: &GuiSettings| {
        let (names, selected) = options::<String>(s.menu(), power);
        assert_eq!(
            names,
            ["disabled", "default", "enhanced", "instant"].map(|m| locale::tr(m).to_owned())
        );
        assert_eq!(names[2], "AMÉLIORÉ");
        assert_eq!(selected, ["disabled"]);
        let (names, selected) = options::<String>(s.menu(), save);
        assert_eq!(
            names,
            ["on exit", "always", "never"].map(|m| locale::tr(m).to_owned())
        );
        assert_eq!(names[1], "toujours");
        assert_eq!(selected, ["on exit"]);
    });
    // es_settings.cfg keeps ES's values
    go_to(&env, locale::tr("SAVE METADATA"));
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(settings::get_string("SaveGamelistsMode"), "always");
    locale::set_language("en_US");
    cleanup();
}

#[test]
fn menus_open_with_batocera_s_animations_with_a_batocera_theme() {
    use crate::core::components::test_util::use_blur_menu_theme;
    use crate::core::math::Vec3;

    let _env = Env::new();
    set_defaults();

    // ES's menu (a RetroPie theme): at its place at once
    use_blur_menu_theme(false);
    let menu = GuiMenu::new();
    assert!(!menu.is_opening());
    assert_eq!((menu.get_scale(), menu.get_opacity()), (1.0, 255));

    // a `batocera` theme: zoomed from nothing and faded in, around its place
    use_blur_menu_theme(true);
    let mut menu = GuiMenu::new();
    let rest = menu_position(menu.get_size());
    assert!(menu.is_opening());
    assert_eq!((menu.get_scale(), menu.get_opacity()), (0.0, 0));
    menu.update(180);
    let scale = menu.get_scale();
    assert!(scale > 0.8 && scale < 1.0, "{scale}");
    assert!(menu.get_position().x > rest.x);
    // the menu inside fades with it
    assert_eq!(menu.menu().borrow().get_opacity(), menu.get_opacity());
    menu.update(200);
    assert!(!menu.is_opening());
    assert_eq!((menu.get_scale(), menu.get_opacity()), (1.0, 255));
    assert_eq!(menu.get_position(), Vec3::new(rest.x, rest.y, 0.0));

    // rebuilt in another language: no animation
    assert!(!GuiMenu::with_animation(false).is_opening());

    // the quick access menu
    open_quick_access_menu();
    with_top(|s: &GuiSettings| assert!(s.menu().borrow().is_opening()));
    take_without_saving();

    // TransitionStyle "instant": none
    settings::set_string("TransitionStyle", "instant");
    let menu = GuiMenu::new();
    assert!(!menu.is_opening());
    assert_eq!(menu.get_position(), Vec3::new(rest.x, rest.y, 0.0));
    settings::set_string("TransitionStyle", "auto");

    use_blur_menu_theme(false);
    cleanup();
}
