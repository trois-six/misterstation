//! Characterization of the Bluetooth, hotkey and keyboard-to-pads entries
//! of CONTROLLER & BLUETOOTH SETTINGS on a Batocera installation (the
//! scripts through `api_system`'s fake: no command runs).

use super::*;
use crate::app::api_system::runner::{self as fake, take_commands};
use crate::app::guis::gui_menu::tests::top_settings_labels;
use crate::app::guis::gui_settings::test_util::*;
use crate::app::guis::gui_wifi::tests::pump_loading;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::installation;
use crate::core::system_conf;

/// A Batocera installation with `batocera.conf` in the test home.
fn batocera(env: &Env, executables: &[&str]) {
    installation::set_batocera_for_test(true);
    system_conf::reset_conf();
    std::fs::write(env.home.path().join("batocera.conf"), "").unwrap();
    fake::reset();
    fake::set_executables(executables);
}

fn cleanup() {
    fake::reset();
    system_conf::reset_conf();
}

fn has(labels: &[String], label: &str) -> bool {
    labels.iter().any(|l| l == label)
}

const JOYSTICKS_HOTKEYS: &[&str] = &[
    "<hotkeys>",
    r#"  <hotkey button="start" action="exit" default="exit" />"#,
    r#"  <hotkey button="select" action="" default="" />"#,
    r#"  <hotkey button="x" action="menu" default="restore_state" />"#,
    r#"  <hotkey button="l3" action="" default="next_disk" />"#,
    "</hotkeys>",
];

#[test]
fn bluetooth_entries_need_bluetooth_on() {
    let env = Env::new();
    batocera(&env, &["batocera-bluetooth"]);
    crate::app::guis::gui_controllers_settings::open();
    let labels = top_settings_labels();
    assert!(has(&labels, "ENABLE BLUETOOTH"));
    assert!(!has(&labels, "PAIR BLUETOOTH PADS AUTOMATICALLY"));
    assert!(!has(&labels, "BLUETOOTH DEVICE LIST"));
    clear_stack();

    system_conf::set_bool("controllers.bluetooth.enabled", true);
    crate::app::guis::gui_controllers_settings::open();
    let labels = top_settings_labels();
    let pos = |l: &str| labels.iter().position(|x| x == l).unwrap();
    assert!(pos("ENABLE BLUETOOTH") < pos("PAIR BLUETOOTH PADS AUTOMATICALLY"));
    assert!(pos("PAIR BLUETOOTH PADS AUTOMATICALLY") < pos("PAIR A BLUETOOTH DEVICE MANUALLY"));
    assert!(pos("PAIR A BLUETOOTH DEVICE MANUALLY") < pos("BLUETOOTH DEVICE LIST"));
    // BEHAVIOR: Batocera's order
    assert!(pos("JOYSTICKS HOTKEYS") < pos("RESTRICT JOYSTICKS HOTKEYS TO EXIT"));
    assert!(pos("RESTRICT JOYSTICKS HOTKEYS TO EXIT") < pos("GLOBAL HOTKEYS"));
    assert!(pos("GLOBAL HOTKEYS") < pos("KEYBOARDTOPADS"));
    // no script ran to build the menu
    assert!(take_commands().is_empty());
    // the switch is still the first Bluetooth row
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let c = row_component(&menu, pos("ENABLE BLUETOOTH"));
    assert!(c.borrow().as_any().is::<SwitchComponent>());
    clear_stack();
    cleanup();
}

#[test]
fn hotkey_labels_and_choices() {
    let _env = Env::new();
    assert_eq!(hotkey_label("b"), "HOTKEY + SOUTH");
    assert_eq!(hotkey_label("pageup"), "HOTKEY + LEFT SHOULDER");
    assert_eq!(hotkey_label("weird"), "HOTKEY + weird");

    let values = vec!["exit".to_owned(), "menu".to_owned(), "custom".to_owned()];
    let hk = |action: &str, default: &str| Hotkey {
        button: "x".to_owned(),
        action: action.to_owned(),
        default_action: default.to_owned(),
    };
    let selected = |c: Vec<(String, String, bool)>| {
        c.into_iter()
            .filter(|c| c.2)
            .map(|c| c.1)
            .collect::<Vec<_>>()
    };
    let choices = joystick_hotkey_choices(&hk("exit", "exit"), &values);
    assert_eq!(choices[0].0, "DEFAULT (EXIT)");
    assert_eq!(choices[1].0, "NONE");
    assert_eq!(choices[4].0, "custom");
    assert_eq!(selected(choices), ["default"]);
    assert_eq!(
        selected(joystick_hotkey_choices(&hk("menu", "exit"), &values)),
        ["menu"]
    );
    assert_eq!(
        selected(joystick_hotkey_choices(&hk("", "exit"), &values)),
        ["none"]
    );
    // no default and no action: DEFAULT (NONE)
    let choices = joystick_hotkey_choices(&hk("", ""), &values);
    assert_eq!(choices[0].0, "DEFAULT (NONE)");
    assert_eq!(selected(choices), ["default"]);

    let g = GlobalHotkey {
        action: "".to_owned(),
        ..GlobalHotkey::default()
    };
    assert_eq!(selected(global_hotkey_choices(&g, &values)), ["none"]);
    let g = GlobalHotkey {
        action: "menu".to_owned(),
        ..GlobalHotkey::default()
    };
    assert_eq!(selected(global_hotkey_choices(&g, &values)), ["menu"]);
}

#[test]
fn joysticks_hotkeys_are_written_only_when_changed() {
    let env = Env::new();
    batocera(&env, &[]);
    fake::set_output("batocera-joysticks-hotkeys", JOYSTICKS_HOTKEYS, 0);
    fake::set_output(
        "batocera-joysticks-hotkeys --values",
        &[
            "controlcenter",
            "exit",
            "menu",
            "next_disk",
            "restore_state",
        ],
        0,
    );
    open_controllers_hotkeys();
    assert_eq!(
        top_settings_labels(),
        [
            "HOTKEY + START",
            "HOTKEY + SELECT",
            "HOTKEY + NORTH",
            "HOTKEY + LEFT STICK PRESS"
        ]
    );
    assert_eq!(
        take_commands(),
        [
            "batocera-joysticks-hotkeys",
            "batocera-joysticks-hotkeys --values"
        ]
    );
    // closed without a change: nothing written
    clear_stack();
    assert!(take_commands().is_empty());

    // HOTKEY + START to the control center
    open_controllers_hotkeys();
    take_commands();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let selected = || {
        let c = row_component(&menu, 0);
        let c = c.borrow();
        c.as_any()
            .downcast_ref::<OptionListComponent<String>>()
            .unwrap()
            .get_selected()
    };
    for _ in 0..10 {
        if selected() == "controlcenter" {
            break;
        }
        env.press(KEY_RIGHT);
    }
    assert_eq!(selected(), "controlcenter");
    clear_stack();
    assert_eq!(
        take_commands(),
        [
            "batocera-joysticks-hotkeys  --start 'controlcenter' --select 'default' \
          --x 'menu' --l3 'none'"
        ]
    );
    assert_eq!(settings::get_string(HOTKEY_CONTROLCENTER), "start");
    cleanup();
}

#[test]
fn global_hotkeys_are_listed_declared_and_saved() {
    let env = Env::new();
    batocera(&env, &[]);
    fake::set_output(
        "batocera-hotkeys",
        &[
            "<hotkeys>",
            r#"  <device fancy_name="Steam Deck" config="SD-28de-1205.mapping">"#,
            r#"    <hotkey key="BTN_MODE" action="menu" />"#,
            r#"    <hotkey key="KEY_F1" action="" />"#,
            "  </device>",
            "</hotkeys>",
        ],
        0,
    );
    fake::set_output(
        "batocera-hotkeys --values",
        &[
            "<mapping>",
            r#"<key code="KEY_MENU" evcode="key:menu" name="menu" />"#,
            r#"<key code="KEY_EXIT" evcode="key:exit" name="exit" />"#,
            "</mapping>",
        ],
        0,
    );
    open_global_hotkeys();
    assert_eq!(
        top_settings_labels(),
        ["DECLARE A NEW GLOBAL HOTKEY", "BTN_MODE", "KEY_F1"]
    );
    take_commands();

    // declaring: one key found, added with no action, the menu rebuilt
    // (the current choices saved first)
    fake::set_output(
        "batocera-hotkeys --detect",
        &[
            "<keys>",
            r#"<key event="/dev/input/event3" key="KEY_F2" config="SD-28de-1205.mapping" count="2" />"#,
            "</keys>",
        ],
        0,
    );
    env.press(KEY_B);
    pump_loading::<usize>();
    assert_eq!(
        take_commands(),
        [
            "batocera-hotkeys --detect",
            "batocera-hotkeys --set --config 'SD-28de-1205.mapping' --key 'KEY_F2' --action 'none'",
            // the save of the step before: KEY_F1 is NONE
            "batocera-hotkeys --remove --config 'SD-28de-1205.mapping' --key 'KEY_F1'",
            "batocera-hotkeys",
            "batocera-hotkeys --values",
        ]
    );

    // nothing found: a message
    fake::set_output("batocera-hotkeys --detect", &["<keys>", "</keys>"], 0);
    env.press(KEY_B);
    pump_loading::<usize>();
    assert!(top_is::<GuiMsgBox>());
    clear_stack();
    cleanup();
}

#[test]
fn trackballs_and_spinners_are_listed_declared_and_removed() {
    let env = Env::new();
    batocera(&env, &[]);
    // the entry, after KEYBOARDTOPADS, with no script run
    crate::app::guis::gui_controllers_settings::open();
    let labels = top_settings_labels();
    let pos = |l: &str| labels.iter().position(|x| x == l).unwrap();
    assert!(pos("KEYBOARDTOPADS") < pos("TRACKBALLS AND SPINNERS"));
    assert!(take_commands().is_empty());
    clear_stack();

    // upstream aa9c7d8b
    fake::set_output(
        "batocera-trackballs-spinners --list --xml",
        &[
            "<trackballspinners>",
            r#"  <trackballspinner name="Ultimarc U-Trak" type="trackball" source="system" key="a" />"#,
            r#"  <trackballspinner name="SpinTrak" type="spinner" source="user" key="b c" />"#,
            "</trackballspinners>",
        ],
        0,
    );
    open_trackball_spinners();
    assert_eq!(
        top_settings_labels(),
        [
            "DECLARE A NEW TRACKBALL",
            "DECLARE A NEW SPINNER",
            "Ultimarc U-Trak",
            "SpinTrak - USER DEFINED",
        ]
    );
    assert_eq!(
        take_commands(),
        ["batocera-trackballs-spinners --list --xml"]
    );

    // declaring: the detection, then the list read again
    env.press(KEY_B);
    pump_loading::<bool>();
    assert_eq!(
        take_commands(),
        [
            "batocera-trackballs-spinners --detect-trackball --save-detection",
            "batocera-trackballs-spinners --list --xml",
        ]
    );

    // a user-defined device: removed after YES
    for _ in 0..3 {
        env.press(KEY_DOWN);
    }
    env.press(KEY_B);
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    window::flush_deferred();
    assert_eq!(
        take_commands(),
        [
            "batocera-trackballs-spinners --unregister 'b c'",
            "batocera-trackballs-spinners --list --xml",
        ]
    );
    clear_stack();
    cleanup();
}

#[test]
fn keyboardtopads_lists_the_encoders() {
    let env = Env::new();
    batocera(&env, &[]);
    fake::set_output(
        "keyboardToPads --search",
        &["<keyboardtopads>", "</keyboardtopads>"],
        0,
    );
    open_keyboardtopads();
    assert_eq!(
        top_settings_labels(),
        ["NO DEVICE FOUND (JAMMASD, IPAC, ...)"]
    );
    clear_stack();
    fake::set_output(
        "keyboardToPads --search",
        &[
            "<keyboardtopads>",
            r#"  <device name="JammASD" config="J.yml" device="/dev/input/event4" />"#,
            "</keyboardtopads>",
        ],
        0,
    );
    open_keyboardtopads();
    assert_eq!(top_settings_labels(), ["JammASD"]);
    take_commands();
    env.press(KEY_B);
    window::flush_deferred();
    assert_eq!(
        take_commands(),
        ["keyboardToPads --config 'J.yml' --get-config"]
    );
    clear_stack();
    cleanup();
}

#[test]
fn control_center_ignores_other_events() {
    let _env = Env::new();
    fake::reset();
    assert!(!control_center_event(
        &crate::core::backend::Event::KeyDown {
            keycode: 0,
            repeat: false
        }
    ));
    // a pad nobody configured
    assert!(!control_center_event(
        &crate::core::backend::Event::JoyButtonDown {
            which: 99,
            button: 0
        }
    ));
    assert!(take_commands().is_empty());
}
