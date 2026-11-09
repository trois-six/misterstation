//! Characterization of Batocera's keyboard-to-pads editor (the scripts
//! through `api_system`'s fake: no command runs).

use super::*;
use crate::app::api_system::runner::{self as fake, take_commands};
use crate::app::guis::gui_settings::test_util::*;
use crate::app::guis::gui_wifi::tests::pump_loading;
use crate::core::components::i_list::IListComponent;
use crate::core::installation;

const GET_CONFIG: &str = "keyboardToPads --config 'J.yml' --get-config";

fn ktp() -> Keyboardtopad {
    Keyboardtopad {
        name: "JammASD".to_owned(),
        config: "J.yml".to_owned(),
        device_path: "/dev/input/event4".to_owned(),
    }
}

fn key(name: &str, value: &str) -> KeyboardtopadKey {
    KeyboardtopadKey {
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

fn dev(name: &str, type_: &str, keys: Vec<KeyboardtopadKey>) -> KeyboardtopadDevice {
    KeyboardtopadDevice {
        name: name.to_owned(),
        type_: type_.to_owned(),
        keys,
    }
}

/// An editor of `devices` without a screen.
fn editor(devices: Vec<KeyboardtopadDevice>) -> Rc<Editor> {
    Rc::new(Editor {
        ktp: ktp(),
        devices: RefCell::new(devices),
        need_save: Cell::new(false),
        menu: Weak::new(),
    })
}

#[test]
fn a_key_moves_to_its_new_input() {
    let _env = Env::new();
    let e = editor(vec![
        dev(
            "P1",
            "joystick",
            vec![key("key:a", "btn:south"), key("key:b", "btn:east")],
        ),
        dev("P2", "joystick", vec![key("key:c", "btn:south")]),
    ]);
    // key:c, used by player 2, given to player 1's north: taken from
    // player 2
    set_device_value(&e, 0, "key:c", "btn:north");
    {
        let d = e.devices.borrow();
        assert_eq!(
            d[0].keys,
            [
                key("key:a", "btn:south"),
                key("key:b", "btn:east"),
                key("key:c", "btn:north")
            ]
        );
        assert!(d[1].keys.is_empty());
    }
    // key:a moved from south to west on the same device
    set_device_value(&e, 0, "key:a", "btn:west");
    assert_eq!(
        e.devices.borrow()[0].keys,
        [
            key("key:a", "btn:west"),
            key("key:b", "btn:east"),
            key("key:c", "btn:north")
        ]
    );
    // a new key for east replaces key:b (Batocera kept both)
    set_device_value(&e, 0, "key:z", "btn:east");
    assert_eq!(
        e.devices.borrow()[0].keys,
        [
            key("key:a", "btn:west"),
            key("key:c", "btn:north"),
            key("key:z", "btn:east")
        ]
    );
    // no key: the input is cleared
    set_device_value(&e, 0, "", "btn:north");
    assert_eq!(
        e.devices.borrow()[0].keys,
        [key("key:a", "btn:west"), key("key:z", "btn:east")]
    );
}

#[test]
fn the_editor_shows_the_pads_and_saves_on_close() {
    let env = Env::new();
    installation::set_batocera_for_test(true);
    fake::reset();
    fake::set_output(
        GET_CONFIG,
        &[
            r#"<keyboardtopad name="JammASD" config="J.yml">"#,
            r#"  <device name="P1" type="joystick">"#,
            r#"    <key name="key:a" value="btn:south" />"#,
            r#"    <key name="key:q" value="btn:c" />"#,
            "  </device>",
            "</keyboardtopad>",
        ],
        0,
    );
    open(ktp());
    window::flush_deferred();
    assert_eq!(take_commands(), [GET_CONFIG]);

    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let labels = crate::app::guis::gui_bluetooth_pair::tests::entries(&menu);
    // JOYSTICK NAME, the 17 inputs (their label after the icon), then the
    // key of an input not in the list
    assert_eq!(labels.len(), 1 + GUI_INPUT_CONFIG_LIST.len() + 1);
    assert_eq!(labels[0].0, "JOYSTICK NAME");
    assert_eq!(labels.last().unwrap().0, "BTN:C");
    // SOUTH shows its key
    {
        let m = menu.borrow();
        let list = m.list().borrow();
        let row = &list.ilist().entries[1].data;
        let texts: Vec<String> = row
            .elements
            .iter()
            .filter_map(|e| {
                e.component
                    .borrow()
                    .as_any()
                    .downcast_ref::<TextComponent>()
                    .map(|t| t.text().to_owned())
            })
            .collect();
        assert_eq!(texts, ["SOUTH", "key:a"]);
    }

    // A on SOUTH (south confirms here) waits for a key on the encoder
    let detect =
        "batocera-hotkeys --detect --count 1 --nowait --evformat --device '/dev/input/event4'";
    fake::set_output(
        detect,
        &[
            "<keys>",
            r#"<key event="/dev/input/event4" key="key:s" config="x" count="1" />"#,
            "</keys>",
        ],
        0,
    );
    env.press(KEY_DOWN);
    env.press(KEY_B);
    assert!(top_is::<GuiLoading<String>>());
    pump_loading::<String>();
    assert_eq!(take_commands(), [detect]);

    // closing (back: east here) saves, device by device
    env.press(KEY_A);
    window::flush_deferred();
    assert_eq!(
        take_commands(),
        [
            "keyboardToPads --set --config 'J.yml' --device-number 0 --device-name 'P1' \
             --device-type 'joystick' --set-values 'btn:c=key:q,btn:south=key:s'",
            "keyboardToPads --set --config 'J.yml' --device-type 'joystick' --device-keep 1",
        ]
    );
}

#[test]
fn closing_without_a_change_saves_nothing() {
    let env = Env::new();
    installation::set_batocera_for_test(true);
    fake::reset();
    open(ktp());
    window::flush_deferred();
    take_commands();
    env.press(KEY_A);
    window::flush_deferred();
    assert!(!top_is::<GuiSettings>());
    assert!(take_commands().is_empty());
}

#[test]
fn the_hotkeys_page_lists_the_actions() {
    let _env = Env::new();
    installation::set_batocera_for_test(true);
    fake::reset();
    fake::set_output(
        "batocera-hotkeys --values",
        &[
            "<mapping>",
            r#"<key code="KEY_FRONT" evcode="key:front" name="bezels" />"#,
            r#"<key code="KEY_X" evcode="key:x" name="custom" />"#,
            "</mapping>",
        ],
        0,
    );
    let menu = gui_component::make(MenuComponent::new_tabbed("KEYBOARDTOPADS"));
    let e = Rc::new(Editor {
        ktp: ktp(),
        devices: RefCell::new(vec![dev("", "hotkeys", vec![key("key:f1", "key:front")])]),
        need_save: Cell::new(false),
        menu: Rc::downgrade(&menu),
    });
    load_hotkeys_page(&e, &menu);
    let labels = crate::app::guis::gui_bluetooth_pair::tests::entries(&menu);
    // Batocera's name, else the event code
    assert_eq!(labels[0].0, "OVERLAYS");
    assert_eq!(labels[1].0, "KEY:X");
    assert_eq!(target_label("exit"), Some("EXIT"));
    assert_eq!(action_label("custom"), "custom");
}
