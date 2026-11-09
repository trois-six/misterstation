//! Characterization of Batocera's Bluetooth device list and device
//! options (the scripts through `api_system`'s fake: no command runs).

use super::*;
use crate::app::api_system::runner::{self as fake, take_commands};
use crate::app::guis::gui_bluetooth_pair::tests::entries;
use crate::app::guis::gui_settings::test_util::*;
use crate::app::guis::gui_wifi::tests::pump_loading;
use crate::core::installation;

const LIST: &str = "batocera-bluetooth list";

fn batocera() {
    installation::set_batocera_for_test(true);
    fake::reset();
}

fn open() {
    window::push_gui(gui_component::make(GuiBluetoothDevices::new()));
    window::flush_deferred();
}

fn rows() -> Vec<(String, String)> {
    with_top(|g: &GuiBluetoothDevices| entries(g.menu()))
}

fn buttons(menu: &Rc<RefCell<MenuComponent>>) -> Vec<String> {
    menu.borrow()
        .buttons()
        .iter()
        .map(|b| b.borrow().get_text().to_owned())
        .collect()
}

/// Presses the button `name` of `menu`.
fn press_button(menu: &Rc<RefCell<MenuComponent>>, name: &str) {
    let func = menu
        .borrow()
        .buttons()
        .iter()
        .find(|b| b.borrow().get_text() == name)
        .and_then(|b| b.borrow().get_pressed_func())
        .unwrap_or_else(|| panic!("no button {name}"));
    func();
    window::flush_deferred();
}

#[test]
fn paired_devices_are_listed() {
    let _env = Env::new();
    batocera();
    fake::set_output(
        LIST,
        &[
            r#"<device id="00:11:22:33:44:55" name="8BitDo Pro 2" type="joystick" connected="yes" />"#,
            "",
            r#"<device id="AA:BB:CC:DD:EE:FF" name="Speaker" type="" connected="no" />"#,
            "11:22:33:44:55:66 Old Pad",
        ],
        0,
    );
    open();
    assert_eq!(
        rows(),
        [
            (
                "8BITDO PRO 2 (CONNECTED)".to_owned(),
                "00:11:22:33:44:55".to_owned()
            ),
            ("SPEAKER".to_owned(), "AA:BB:CC:DD:EE:FF".to_owned()),
            ("11:22:33:44:55:66 Old Pad".to_owned(), String::new()),
        ]
    );
    let menu = with_top(|g: &GuiBluetoothDevices| g.menu().clone());
    assert_eq!(buttons(&menu), ["REMOVE ALL", "BACK"]);
    assert_eq!(take_commands(), [LIST]);
    let prompts = top().borrow_mut().get_help_prompts();
    assert!(prompts.contains(&("b".to_owned(), "remove".to_owned())));
}

#[test]
fn no_device_no_remove_all() {
    let _env = Env::new();
    batocera();
    open();
    assert_eq!(
        rows(),
        [("NO BLUETOOTH DEVICES FOUND".to_owned(), String::new())]
    );
    let menu = with_top(|g: &GuiBluetoothDevices| g.menu().clone());
    assert_eq!(buttons(&menu), ["BACK"]);
}

#[test]
fn a_device_is_forgotten_from_its_options() {
    let env = Env::new();
    batocera();
    let line = r#"<device id="00:11:22:33:44:55" name="Pad" type="joystick" connected="no" />"#;
    fake::set_output(LIST, &[line], 0);
    open();
    take_commands();

    // A (south here) on the device: its options
    env.press(KEY_B);
    window::flush_deferred();
    assert!(top_is::<GuiBluetoothDeviceOptions>());
    let options = with_top(|g: &GuiBluetoothDeviceOptions| g.menu().clone());
    assert_eq!(buttons(&options), ["CONNECT", "FORGET", "BACK"]);
    assert_eq!(options.borrow().subtitle().as_deref(), Some("Pad"));

    // FORGET asks first; YES removes it, reloads the list and closes
    fake::set_output(LIST, &[], 0);
    press_button(&options, "FORGET");
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_B);
    window::flush_deferred();
    pump_loading::<bool>();
    assert!(top_is::<GuiBluetoothDevices>());
    assert_eq!(
        take_commands(),
        ["batocera-bluetooth remove '00:11:22:33:44:55'", LIST]
    );
    assert_eq!(
        rows(),
        [("NO BLUETOOTH DEVICES FOUND".to_owned(), String::new())]
    );
}

#[test]
fn a_connected_device_can_be_disconnected() {
    let env = Env::new();
    batocera();
    let line = r#"<device id="00:11:22:33:44:55" name="Pad" type="joystick" connected="yes" />"#;
    fake::set_output(LIST, &[line], 0);
    open();
    env.press(KEY_B);
    window::flush_deferred();
    let options = with_top(|g: &GuiBluetoothDeviceOptions| g.menu().clone());
    assert_eq!(buttons(&options), ["DISCONNECT", "FORGET", "BACK"]);
    take_commands();
    press_button(&options, "DISCONNECT");
    // NO keeps everything
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    window::flush_deferred();
    assert!(top_is::<GuiBluetoothDeviceOptions>());
    assert!(take_commands().is_empty());
    press_button(&options, "DISCONNECT");
    env.press(KEY_B);
    window::flush_deferred();
    pump_loading::<bool>();
    assert!(top_is::<GuiBluetoothDevices>());
    assert_eq!(
        take_commands(),
        ["batocera-bluetooth disconnect '00:11:22:33:44:55'", LIST]
    );
}

#[test]
fn an_old_line_removes_its_device_after_a_question() {
    let env = Env::new();
    batocera();
    fake::set_output(LIST, &["11:22:33:44:55:66 Old Pad"], 0);
    open();
    take_commands();
    env.press(KEY_B);
    window::flush_deferred();
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_B);
    window::flush_deferred();
    pump_loading::<bool>();
    assert_eq!(
        take_commands(),
        ["batocera-bluetooth remove '11:22:33:44:55:66'", LIST]
    );
}

#[test]
fn remove_all_forgets_every_device_and_closes() {
    let env = Env::new();
    batocera();
    let line = r#"<device id="00:11:22:33:44:55" name="Pad" type="joystick" connected="no" />"#;
    fake::set_output(LIST, &[line], 0);
    open();
    take_commands();
    let menu = with_top(|g: &GuiBluetoothDevices| g.menu().clone());
    press_button(&menu, "REMOVE ALL");
    pump_loading::<bool>();
    assert_eq!(take_commands(), ["batocera-config forgetBT"]);
    // the message over the menu below, the list closed
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_B);
    window::flush_deferred();
    assert!(!top_is::<GuiBluetoothDevices>());
}
