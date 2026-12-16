//! RETROACHIEVEMENTS SETTINGS and INDEX GAMES.

use std::sync::Arc;

use super::*;
use crate::app::guis::gui_settings::test_util::{labels, options, top_is};
use crate::app::guis::gui_settings::{self, GuiSettings};
use crate::app::platform_id::PlatformId;
use crate::app::retro_achievements::tests::{Env, Fixtures, megadrive, run_loading};
use crate::core::gui_component::{BasicComponent, GuiComponent};

fn setup() -> (Env, Arc<Fixtures>) {
    let env = Env::new();
    let t = Arc::new(Fixtures::default());
    ra::set_test_transport(Some(t.clone()));
    window::push_gui(gui_component::make(BasicComponent::default()));
    window::flush_deferred();
    (env, t)
}

/// Closes the menu on top (its save functions run).
fn close_top() {
    let id = window::peek_gui_id().unwrap();
    gui_settings::delete_gui(id);
    window::flush_deferred();
}

fn rows(s: &GuiSettings) -> Vec<String> {
    labels(s.menu())
}

#[test]
fn rows_in_emulator_and_mister_modes() {
    let _env = setup();
    test_mister::set(Some(false));
    let s = build();
    let labels = rows(&s);
    for label in [
        "RETROACHIEVEMENTS",
        "USERNAME",
        "PASSWORD",
        "WEB API KEY",
        "RICH PRESENCE",
        "INDEX NEW GAMES AT STARTUP",
        "INDEX GAMES",
    ] {
        assert!(labels.iter().any(|l| l == label), "{label} in {labels:?}");
    }
    // the switches with a description: the 8 RetroArch switches but RICH
    // PRESENCE, and the main menu entry
    assert_eq!(labels.iter().filter(|l| l.is_empty()).count(), 8);
    assert_eq!(labels.len(), 15);
    drop(s);

    // MiSTer: no RetroArch options
    test_mister::set(Some(true));
    let s = build();
    let labels = rows(&s);
    assert!(!labels.iter().any(|l| l == "RICH PRESENCE"));
    assert_eq!(labels.len(), 7);
    assert!(labels.iter().any(|l| l == "WEB API KEY"));
    assert!(labels.iter().any(|l| l == "INDEX GAMES"));
    test_mister::set(None);
}

/// Sets the switch of row `row`.
fn set_switch(s: &GuiSettings, row: usize, state: bool) {
    let switch = gui_settings::test_util::row_component(s.menu(), row);
    switch
        .borrow_mut()
        .as_any_mut()
        .downcast_mut::<SwitchComponent>()
        .unwrap()
        .set_state(state);
}

/// The MiSTer menu's rows: RETROACHIEVEMENTS, USERNAME, PASSWORD, WEB API
/// KEY, HARDCORE MODE...
const HARDCORE_ROW: usize = 4;

/// On a MiSTer whose Main_MiSTer earns achievements: the menu shows the
/// account and hardcore switch of Main_MiSTer's configuration, and a
/// close changes in it only what the user changed (review W2-1: a close
/// erased the hand-written account and reset hardcore).
#[test]
fn mister_with_unlocking_edits_main_mister_s_configuration() {
    let (_env, _t) = setup();
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("retroachievements.cfg");
    let written = "# mine\nusername = hand\npassword=good\nhardcore=1\npopup_position=right\n";
    std::fs::write(&cfg, written).unwrap();
    test_mister::set(Some(true));
    // detected: not again when the menu opens
    ra::set_mister_unlock_for_test(ra::MisterDetection::Done(Some(ra::MisterUnlock {
        config_path: cfg.to_str().unwrap().to_owned(),
    })));
    assert!(!ra::is_enabled());

    // opened and closed: the settings show the file's, the file is kept
    open();
    assert!(top_is::<GuiSettings>());
    assert!(ra::is_enabled());
    assert_eq!(ra::user_name(), "hand");
    assert!(system_conf::get_bool(ra::UNLOCK_OPTIONS[0].0, false));
    close_top();
    // (no token yet: the account is checked)
    run_loading::<Result<String, String>>();
    assert_eq!(std::fs::read_to_string(&cfg).unwrap(), written);
    let s = build();
    // one more row than display only: HARDCORE MODE (with its description)
    assert_eq!(rows(&s).len(), 8);
    drop(s);

    // HARDCORE MODE turned off: that line only
    let s = build();
    set_switch(&s, HARDCORE_ROW, false);
    window::push_gui(gui_component::make(s));
    close_top();
    assert_eq!(
        std::fs::read_to_string(&cfg).unwrap(),
        "# mine\nusername = hand\npassword=good\nhardcore=0\npopup_position=right\n"
    );

    // turned off in the menu: the account lines go
    let s = build();
    set_switch(&s, 0, false);
    window::push_gui(gui_component::make(s));
    close_top();
    assert_eq!(
        std::fs::read_to_string(&cfg).unwrap(),
        "# mine\nhardcore=0\npopup_position=right\n"
    );
    // left off: nothing
    window::push_gui(gui_component::make(build()));
    close_top();
    assert_eq!(
        std::fs::read_to_string(&cfg).unwrap(),
        "# mine\nhardcore=0\npopup_position=right\n"
    );

    // turned on with an account: added
    system_conf::set(ra::USERNAME, "xelnia");
    let s = build();
    set_switch(&s, 0, true);
    window::push_gui(gui_component::make(s));
    close_top();
    run_loading::<Result<String, String>>();
    assert_eq!(
        std::fs::read_to_string(&cfg).unwrap(),
        "# mine\nhardcore=0\npopup_position=right\nusername=xelnia\npassword=good\n"
    );

    // without such a Main_MiSTer: display only
    ra::set_mister_unlock_for_test(ra::MisterDetection::Done(None));
    assert_eq!(rows(&build()).len(), 7);
    ra::set_mister_unlock_for_test(ra::MisterDetection::NotYet);
    test_mister::set(None);
}

/// A login that fails when the menu closes (no network, say) leaves
/// Main_MiSTer's configuration alone.
#[test]
fn mister_failed_login_keeps_main_mister_s_account() {
    let (_env, _t) = setup();
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("retroachievements.cfg");
    let written = "username=hand\r\npassword=bad\r\n";
    std::fs::write(&cfg, written).unwrap();
    test_mister::set(Some(true));
    ra::set_mister_unlock_for_test(ra::MisterDetection::Done(Some(ra::MisterUnlock {
        config_path: cfg.to_str().unwrap().to_owned(),
    })));
    window::push_gui(gui_component::make(build()));
    close_top();
    run_loading::<Result<String, String>>();
    assert!(top_is::<GuiMsgBox>());
    assert!(!ra::is_enabled());
    assert_eq!(std::fs::read_to_string(&cfg).unwrap(), written);
    crate::app::guis::test_util::clear_stack();
    ra::set_mister_unlock_for_test(ra::MisterDetection::NotYet);
    test_mister::set(None);
}

#[test]
fn enabling_checks_the_account() {
    let (_env, t) = setup();
    test_mister::set(Some(false));
    system_conf::set(ra::USERNAME, "xelnia");
    system_conf::set(ra::PASSWORD, "good");
    let mut s = build();
    // the switch is the first row after the group
    let switch = gui_settings::test_util::row_component(s.menu(), 0);
    switch
        .borrow_mut()
        .as_any_mut()
        .downcast_mut::<SwitchComponent>()
        .unwrap()
        .set_state(true);
    s.set_size(1280.0, 720.0);
    window::push_gui(gui_component::make(s));
    close_top();
    assert!(top_is::<GuiLoading<Result<String, String>>>());
    run_loading::<Result<String, String>>();
    assert_eq!(system_conf::get(ra::TOKEN), "6r7dKNcsI8M2LW0U");
    assert!(ra::is_enabled());
    assert_eq!(system_conf::get("global.retroarch.cheevos_enable"), "true");
    assert!(t.take_log()[0].contains("r=login2&u=xelnia&p=good"));

    // closing again without change: no login
    window::push_gui(gui_component::make(build()));
    close_top();
    assert!(!top_is::<GuiLoading<Result<String, String>>>());
    assert!(t.take_log().iter().all(|l| !l.contains("login2")));

    // turned off: the token is dropped
    let s = build();
    let switch = gui_settings::test_util::row_component(s.menu(), 0);
    switch
        .borrow_mut()
        .as_any_mut()
        .downcast_mut::<SwitchComponent>()
        .unwrap()
        .set_state(false);
    window::push_gui(gui_component::make(s));
    close_top();
    assert!(!ra::is_enabled());
    assert_eq!(system_conf::get(ra::TOKEN), "");
    assert_eq!(system_conf::get("global.retroarch.cheevos_enable"), "false");
    test_mister::set(None);
}

#[test]
fn a_failed_login_turns_it_off() {
    let (_env, _t) = setup();
    system_conf::set(ra::USERNAME, "xelnia");
    system_conf::set(ra::PASSWORD, "bad");
    let s = build();
    let switch = gui_settings::test_util::row_component(s.menu(), 0);
    switch
        .borrow_mut()
        .as_any_mut()
        .downcast_mut::<SwitchComponent>()
        .unwrap()
        .set_state(true);
    window::push_gui(gui_component::make(s));
    close_top();
    run_loading::<Result<String, String>>();
    assert!(top_is::<GuiMsgBox>());
    assert!(!ra::is_enabled());
    assert_eq!(system_conf::get(ra::TOKEN), "");
}

#[test]
fn index_games_menu() {
    let (env, _t) = setup();
    megadrive(&env.f, &[("sonic.nes", b"rom")]);
    let other = env.f.system(
        "nes",
        &[PlatformId::NintendoEntertainmentSystem],
        &["a.nes"],
    );
    system_data::with_system_vector(|v| v.push(other));
    let s = build_index_games();
    assert_eq!(rows(&s), ["GAMES TO INDEX", "SYSTEMS INCLUDED"]);
    let (names, selected) = options::<bool>(s.menu(), 0);
    assert_eq!(names, ["ALL", "ONLY MISSING"]);
    assert_eq!(selected, [false]);
    let (names, selected) = options::<String>(s.menu(), 1);
    assert_eq!(names, ["MEGADRIVE", "NES"]);
    assert_eq!(selected, ["megadrive", "nes"]);
}
