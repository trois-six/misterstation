//! CONTROLLERS on a fake Main_MiSTer tree (mapping files) with fake pads.

use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;

use super::*;
use crate::app::guis::gui_settings::test_util::{Env, KEY_A, labels, top_is, with_top};
use crate::core::components::i_list::IListComponent;
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::input_config::{Input, InputType};
use crate::core::input_manager::mister_map::xbox360_caps;
use crate::test_support::pump_until;

fn select(menu: &Rc<RefCell<MenuComponent>>, label: &str) {
    let i = labels(menu)
        .iter()
        .position(|l| l == label)
        .unwrap_or_else(|| panic!("no row {label}: {:?}", labels(menu)));
    let list = menu.borrow().list().clone();
    list.borrow_mut().set_cursor_to_row(i as i32, true);
}

fn value(menu: &Rc<RefCell<MenuComponent>>, label: &str) -> String {
    let i = labels(menu).iter().position(|l| l == label).unwrap();
    let m = menu.borrow();
    let list = m.list().borrow();
    for el in list.ilist().entries[i].data.elements.iter().skip(1) {
        let c = el.component.borrow();
        if let Some(t) = c.as_any().downcast_ref::<TextComponent>() {
            return t.text().to_owned();
        }
    }
    String::new()
}

fn top_menu() -> Rc<RefCell<MenuComponent>> {
    with_top(|m: &LiveMenu<ControllersScreen>| m.settings().menu().clone())
}

/// A configured Xbox 360 pad (evdev), an unconfigured pad the event
/// source cannot describe; Main's tree with the Xbox pad's system mapping
/// and a per-core one.
struct Fixture {
    dir: tempfile::TempDir,
    bluetooth: Rc<Cell<u32>>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let inputs = dir.path().join("media/fat/config/inputs");
        fs::create_dir_all(&inputs).unwrap();
        fs::write(inputs.join("input_045e_028e_v3.map"), [0u8; 128]).unwrap();
        fs::write(inputs.join("SNES_input_045e_028e_v3.map"), [0u8; 128]).unwrap();
        fs::write(inputs.join("input_054c_0ce6_v3.map"), [0u8; 128]).unwrap();
        Self {
            dir,
            bluetooth: Rc::new(Cell::new(0)),
        }
    }

    fn backend(&self) -> Backend {
        let mut files = MainFiles::new(Roots::under(self.dir.path()));
        files.identity = Some(DeviceIdentity {
            bustype: 3,
            vendor: 0x045e,
            product: 0x028e,
            version: 0x0114,
            ..DeviceIdentity::default()
        });
        let bluetooth = self.bluetooth.clone();
        Backend {
            pads: Box::new(|| {
                let xbox =
                    InputConfig::new(0, "Xbox 360 Controller", "030000005e0400008e02000014010000");
                xbox.map_input("a", Input::new(0, InputType::Button, 0, 1, true));
                let other = InputConfig::new(
                    1,
                    "Generic USB Joystick",
                    "03000000790000000600000010010000",
                );
                vec![
                    Pad {
                        config: Rc::new(xbox),
                        event: Some(("/dev/input/event3".into(), xbox360_caps())),
                    },
                    Pad {
                        config: Rc::new(other),
                        event: None,
                    },
                ]
            }),
            files,
            open_bluetooth: Rc::new(move || bluetooth.set(bluetooth.get() + 1)),
            es_input: None,
            keyboards: false,
        }
    }

    fn inputs(&self) -> std::path::PathBuf {
        self.dir.path().join("media/fat/config/inputs")
    }
}

#[test]
fn pads_are_listed_with_main_s_mapping_state() {
    let env = Env::new();
    let f = Fixture::new();
    open_with(f.backend());
    pump_until(top_is::<LiveMenu<ControllersScreen>>);
    let menu = top_menu();
    assert_eq!(
        labels(&menu),
        [
            "Xbox 360 Controller",
            "Generic USB Joystick",
            "BLUETOOTH SETTINGS"
        ]
    );
    assert_eq!(value(&menu, "Xbox 360 Controller"), "DEFINED");
    assert_eq!(value(&menu, "Generic USB Joystick"), "NOT CONFIGURED");

    select(&menu, "BLUETOOTH SETTINGS");
    env.press(KEY_A);
    assert_eq!(f.bluetooth.get(), 1);

    // the pad's menu
    select(&menu, "Xbox 360 Controller");
    env.press(KEY_A);
    assert!(top_is::<GuiSettings>());
    let pad_menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(
        labels(&pad_menu),
        [
            "MISTERSTATION CONFIGURATION",
            "MISTER MAPPING",
            "PER-CORE MAPPINGS",
            "ARCADE GAME BUTTONS",
            "BUTTON/KEY REMAP",
            "DEFINE BUTTONS",
            "RESET MISTER MAPPINGS"
        ]
    );
    assert_eq!(
        value(&pad_menu, "MISTERSTATION CONFIGURATION"),
        "CONFIGURED"
    );
    assert_eq!(value(&pad_menu, "MISTER MAPPING"), "DEFINED");
    assert_eq!(value(&pad_menu, "PER-CORE MAPPINGS"), "1");

    // RESET: both files go, the list follows
    select(&pad_menu, "RESET MISTER MAPPINGS");
    env.press(KEY_A);
    assert_eq!(
        with_top(|b: &GuiMsgBox| b.msg().borrow().text().to_owned()),
        "DELETE THE 2 MISTER MAPPING FILES OF 'Xbox 360 Controller'?\nMAIN_MISTER WILL USE ITS DEFAULT MAPPING."
    );
    env.press(KEY_A);
    pump_until(|| {
        top_is::<LiveMenu<ControllersScreen>>()
            && value(&top_menu(), "Xbox 360 Controller") == "NOT DEFINED"
    });
    assert_eq!(live::take_test_toasts(), ["MISTER MAPPINGS RESET"]);
    assert!(!f.inputs().join("input_045e_028e_v3.map").exists());
    assert!(!f.inputs().join("SNES_input_045e_028e_v3.map").exists());
    // another device's file is kept
    assert!(f.inputs().join("input_054c_0ce6_v3.map").exists());

    // without files there is nothing to reset
    select(&menu, "Xbox 360 Controller");
    env.press(KEY_A);
    let pad_menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(
        labels(&pad_menu),
        [
            "MISTERSTATION CONFIGURATION",
            "MISTER MAPPING",
            "PER-CORE MAPPINGS",
            "ARCADE GAME BUTTONS",
            "BUTTON/KEY REMAP",
            "DEFINE BUTTONS"
        ]
    );
    assert_eq!(value(&pad_menu, "MISTER MAPPING"), "MAIN'S DEFAULT");

    // DEFINE BUTTONS: ES's input configuration screen for the pad
    select(&pad_menu, "DEFINE BUTTONS");
    env.press(KEY_A);
    window::flush_deferred();
    assert!(top_is::<GuiInputConfig>());
}

#[test]
fn a_pad_the_event_source_cannot_describe_is_unknown() {
    let env = Env::new();
    let f = Fixture::new();
    open_with(f.backend());
    pump_until(top_is::<LiveMenu<ControllersScreen>>);
    let menu = top_menu();
    select(&menu, "Generic USB Joystick");
    env.press(KEY_A);
    let pad_menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(
        labels(&pad_menu),
        [
            "MISTERSTATION CONFIGURATION",
            "MISTER MAPPING",
            "DEFINE BUTTONS"
        ]
    );
    assert_eq!(
        value(&pad_menu, "MISTERSTATION CONFIGURATION"),
        "NOT CONFIGURED"
    );
    assert_eq!(
        value(&pad_menu, "MISTER MAPPING"),
        "NOT A MISTER INPUT DEVICE"
    );
}

#[test]
fn no_pads() {
    let _env = Env::new();
    let f = Fixture::new();
    let mut backend = f.backend();
    backend.pads = Box::new(Vec::new);
    open_with(backend);
    pump_until(top_is::<LiveMenu<ControllersScreen>>);
    assert_eq!(
        labels(&top_menu()),
        ["NO CONTROLLERS DETECTED", "BLUETOOTH SETTINGS"]
    );
}

#[test]
fn statuses_use_the_unique_mapping_of_main_s_ini() {
    let f = Fixture::new();
    let mut files = f.backend().files;
    let event = Some(std::path::PathBuf::from("/dev/input/event3"));
    let statuses = |files: &MainFiles, events: &[Option<std::path::PathBuf>]| {
        files.survey(events, None, false).pads
    };
    assert_eq!(
        statuses(&files, std::slice::from_ref(&event))[0]
            .id
            .as_deref(),
        Some("045e_028e")
    );
    // controller_unique_mapping=1: the id gets the device's hash
    fs::write(
        f.dir.path().join("media/fat/MiSTer.ini"),
        "[MiSTer]\ncontroller_unique_mapping=1\nbt_reset_before_pair=1\n",
    )
    .unwrap();
    let status = &statuses(&files, std::slice::from_ref(&event))[0];
    assert_eq!(status.id.as_deref(), Some("045e_028e_00000000"));
    assert!(!status.defined());
    let config = main_ini(&Roots::under(f.dir.path())).unwrap();
    assert_eq!(config.uint("bt_reset_before_pair"), Some(1));
    // an unreadable device
    files.identity = None;
    let status = &statuses(&files, &[Some("/nonexistent/event9".into())])[0];
    assert!(status.id.is_none() && status.error.is_some());
    assert_eq!(status.label(), "UNKNOWN");
}

#[test]
fn connected_pads_lists_the_input_manager_s_joysticks() {
    let _env = Env::new();
    // the test build has no joystick open
    assert!(connected_pads().is_empty());
}

/// `es_input.cfg` with the connected Xbox pad, a DualSense, an
/// Arduino-based adapter (Main names it from its device), a pad without
/// vendor and product, and the keyboard.
const ES_INPUT: &str = r#"<?xml version="1.0"?>
<inputList>
	<inputConfig type="keyboard" deviceName="Keyboard" deviceGUID="-1">
		<input name="a" type="key" id="13" value="1" />
	</inputConfig>
	<inputConfig type="joystick" deviceName="Xbox 360 Controller" deviceGUID="030000005e0400008e02000014010000">
		<input name="a" type="button" id="0" value="1" />
	</inputConfig>
	<inputConfig type="joystick" deviceName="DualSense Wireless Controller" deviceGUID="030000004c050000e60c000011810000">
		<input name="a" type="button" id="0" value="1" />
	</inputConfig>
	<inputConfig type="joystick" deviceName="Arduino Pad" deviceGUID="03000000412300003680000001010000">
		<input name="a" type="button" id="0" value="1" />
	</inputConfig>
	<inputConfig type="joystick" deviceName="Virtual Pad" deviceGUID="05000000536f6e7920436f6e74726f00">
		<input name="a" type="button" id="0" value="1" />
	</inputConfig>
</inputList>
"#;

#[test]
fn es_input_pads_not_plugged_in_are_listed() {
    let env = Env::new();
    let f = Fixture::new();
    let es_input = f.dir.path().join("es_input.cfg");
    fs::write(&es_input, ES_INPUT).unwrap();
    let mut backend = f.backend();
    backend.es_input = Some(es_input);
    open_with(backend);
    pump_until(top_is::<LiveMenu<ControllersScreen>>);
    let menu = top_menu();
    // the connected Xbox pad is not listed twice; the virtual pad names no
    // file
    assert_eq!(
        labels(&menu),
        [
            "Xbox 360 Controller",
            "Generic USB Joystick",
            "DualSense Wireless Controller",
            "Arduino Pad",
            "BLUETOOTH SETTINGS"
        ]
    );
    assert_eq!(value(&menu, "DualSense Wireless Controller"), "DEFINED");
    assert_eq!(value(&menu, "Arduino Pad"), "UNKNOWN");

    // its menu: no DEFINE BUTTONS without the pad, its files can go
    select(&menu, "DualSense Wireless Controller");
    env.press(KEY_A);
    let pad_menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(
        labels(&pad_menu),
        [
            "MISTERSTATION CONFIGURATION",
            "CONTROLLER",
            "MISTER MAPPING",
            "PER-CORE MAPPINGS",
            "ARCADE GAME BUTTONS",
            "BUTTON/KEY REMAP",
            "RESET MISTER MAPPINGS"
        ]
    );
    assert_eq!(value(&pad_menu, "CONTROLLER"), "NOT CONNECTED");
    select(&pad_menu, "RESET MISTER MAPPINGS");
    env.press(KEY_A);
    env.press(KEY_A);
    pump_until(|| {
        top_is::<LiveMenu<ControllersScreen>>()
            && value(&top_menu(), "DualSense Wireless Controller") == "NOT DEFINED"
    });
    assert!(!f.inputs().join("input_054c_0ce6_v3.map").exists());
    assert!(f.inputs().join("input_045e_028e_v3.map").exists());

    // a pad Main names from the device offers nothing until plugged in
    select(&top_menu(), "Arduino Pad");
    env.press(KEY_A);
    let pad_menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(
        labels(&pad_menu),
        [
            "MISTERSTATION CONFIGURATION",
            "CONTROLLER",
            "MISTER MAPPING",
            "CONNECT THE CONTROLLER TO SEE ITS MISTER FILES"
        ]
    );
    assert_eq!(value(&pad_menu, "MISTER MAPPING"), "UNKNOWN");
}

#[test]
fn per_core_mappings_are_deleted_one_by_one_or_all() {
    use crate::app::guis::mister::system_screen::test_util::press_button;

    let env = Env::new();
    let f = Fixture::new();
    fs::write(
        f.inputs().join("Genesis_input_045e_028e_v3.map"),
        [0u8; 128],
    )
    .unwrap();
    fs::write(
        f.inputs().join("Genesis_input_045e_028e_m_v3.map"),
        [0u8; 128],
    )
    .unwrap();
    open_with(f.backend());
    pump_until(top_is::<LiveMenu<ControllersScreen>>);
    select(&top_menu(), "Xbox 360 Controller");
    env.press(KEY_A);
    let pad_menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(value(&pad_menu, "PER-CORE MAPPINGS"), "3");
    select(&pad_menu, "PER-CORE MAPPINGS");
    env.press(KEY_A);
    let cores = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(
        cores.borrow().subtitle().as_deref(),
        Some("Xbox 360 Controller")
    );
    assert_eq!(
        labels(&cores),
        ["Genesis", "SNES", "DELETE ALL PER-CORE MAPPINGS"]
    );

    // one core: both of its files go, the rest stays
    let generation = || with_top(|m: &LiveMenu<ControllersScreen>| m.screen().ctx.generation.get());
    let before = {
        let stack = window::gui_stack();
        let b = stack[stack.len() - 3].borrow();
        b.as_any()
            .downcast_ref::<LiveMenu<ControllersScreen>>()
            .unwrap()
            .screen()
            .ctx
            .generation
            .get()
    };
    select(&cores, "Genesis");
    env.press(KEY_A);
    assert_eq!(
        with_top(|b: &GuiMsgBox| b.msg().borrow().text().to_owned()),
        "DELETE THE Genesis MAPPING OF 'Xbox 360 Controller'?\nTHE CORE WILL FOLLOW THE MISTER MAPPING AGAIN."
    );
    press_button("YES");
    pump_until(|| top_is::<LiveMenu<ControllersScreen>>() && !live::test_toasts().is_empty());
    assert_eq!(live::take_test_toasts(), ["Genesis MAPPING DELETED"]);
    assert!(!f.inputs().join("Genesis_input_045e_028e_v3.map").exists());
    assert!(!f.inputs().join("Genesis_input_045e_028e_m_v3.map").exists());
    assert!(f.inputs().join("SNES_input_045e_028e_v3.map").exists());
    assert!(f.inputs().join("input_045e_028e_v3.map").exists());

    // all of them, once the pads are read again (one left)
    let rebuilt = || with_top(|m: &LiveMenu<ControllersScreen>| m.screen().seen);
    pump_until(|| {
        top_is::<LiveMenu<ControllersScreen>>()
            && generation() > before
            && rebuilt() == generation()
    });
    select(&top_menu(), "Xbox 360 Controller");
    env.press(KEY_A);
    let pad_menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(value(&pad_menu, "PER-CORE MAPPINGS"), "1");
    select(&pad_menu, "PER-CORE MAPPINGS");
    env.press(KEY_A);
    let cores = with_top(|s: &GuiSettings| s.menu().clone());
    select(&cores, "DELETE ALL PER-CORE MAPPINGS");
    env.press(KEY_A);
    assert_eq!(
        with_top(|b: &GuiMsgBox| b.msg().borrow().text().to_owned()),
        "DELETE THE MAPPING OF 1 CORE FOR 'Xbox 360 Controller'?"
    );
    press_button("YES");
    pump_until(|| !f.inputs().join("SNES_input_045e_028e_v3.map").exists());
    assert!(f.inputs().join("input_045e_028e_v3.map").exists());
}

/// `/proc/bus/input/devices` with a keyboard on `event2`.
const PROC_DEVICES: &str = "I: Bus=0003 Vendor=046d Product=c31c Version=0110
N: Name=\"Logitech USB Keyboard\"
P: Phys=usb-ff540000.usb-1.2/input0
H: Handlers=sysrq kbd leds event2
B: EV=120013
B: KEY=7 ff800000 7ff febeffdf f3cfffff ffffffff fffffffe

";

#[test]
fn remaps_of_keyboards_not_plugged_in_are_listed_and_edited() {
    use crate::app::guis::mister::system_screen::test_util::{
        back, labels as rows, press_button, select as choose, wait_for_menu,
    };

    let env = Env::new();
    let f = Fixture::new();
    // one keyboard plugged in (no remap), one remap of another keyboard
    let proc_dir = f.dir.path().join("proc/bus/input");
    fs::create_dir_all(&proc_dir).unwrap();
    fs::write(proc_dir.join("devices"), PROC_DEVICES).unwrap();
    let config = f.dir.path().join("media/fat/config");
    let mut remap = [0u8; 256];
    remap[58] = 29;
    remap[1] = 41;
    fs::write(config.join("kbd_04d9_0006.map"), remap).unwrap();
    let mut backend = f.backend();
    backend.keyboards = true;
    backend.files.identities = vec![(
        "event2".to_owned(),
        DeviceIdentity {
            bustype: 3,
            vendor: 0x046d,
            product: 0xc31c,
            ..DeviceIdentity::default()
        },
    )];
    open_with(backend);
    pump_until(top_is::<LiveMenu<ControllersScreen>>);
    let menu = top_menu();
    assert_eq!(
        labels(&menu)[2..],
        [
            "Logitech USB Keyboard",
            "KEYBOARD 04D9_0006 (NOT CONNECTED)",
            "BLUETOOTH SETTINGS"
        ]
    );
    assert_eq!(value(&menu, "Logitech USB Keyboard"), "NOT REMAPPED");
    assert_eq!(
        value(&menu, "KEYBOARD 04D9_0006 (NOT CONNECTED)"),
        "2 KEYS REMAPPED"
    );

    // its remap is edited like a connected keyboard's: cleared, the file goes
    select(&menu, "KEYBOARD 04D9_0006 (NOT CONNECTED)");
    env.press(KEY_A);
    let gui = wait_for_menu("KEYBOARD REMAP");
    assert_eq!(
        rows(&gui),
        ["ESCAPE", "CAPSLOCK", "REMAP A KEY", "CLEAR ALL REMAPS"]
    );
    choose(&env, &gui, "CLEAR ALL REMAPS");
    press_button("YES");
    back(&env);
    pump_until(|| !config.join("kbd_04d9_0006.map").exists());
    pump_until(|| {
        top_is::<LiveMenu<ControllersScreen>>()
            && !labels(&top_menu()).contains(&"KEYBOARD 04D9_0006 (NOT CONNECTED)".to_owned())
    });

    // without any device, the remaps are still listed
    fs::write(config.join("kbd_04d9_0006.map"), remap).unwrap();
    let files = MainFiles::new(Roots::under(f.dir.path()));
    fs::remove_file(proc_dir.join("devices")).unwrap();
    let survey = files.survey(&[], None, true);
    assert_eq!(survey.keyboards.len(), 1);
    assert!(!survey.keyboards[0].connected);
    assert_eq!(survey.keyboards[0].id.as_deref(), Some("04d9_0006"));
    assert!(files.survey(&[], None, false).keyboards.is_empty());
}

#[test]
fn keyboard_remaps_are_edited_and_written_on_close() {
    use crate::app::guis::mister::system_screen::test_util::{
        back, labels as rows, press_button, select as choose, value as row_value, wait_for_menu,
    };

    let env = Env::new();
    let f = Fixture::new();
    let proc_dir = f.dir.path().join("proc/bus/input");
    fs::create_dir_all(&proc_dir).unwrap();
    fs::write(proc_dir.join("devices"), PROC_DEVICES).unwrap();
    // Caps Lock types Left Ctrl
    let config = f.dir.path().join("media/fat/config");
    let mut remap = [0u8; 256];
    remap[58] = 29;
    fs::write(config.join("kbd_046d_c31c.map"), remap).unwrap();
    let mut backend = f.backend();
    backend.keyboards = true;
    backend.files.identities = vec![(
        "event2".to_owned(),
        DeviceIdentity {
            bustype: 3,
            vendor: 0x046d,
            product: 0xc31c,
            ..DeviceIdentity::default()
        },
    )];
    open_with(backend);
    pump_until(top_is::<LiveMenu<ControllersScreen>>);
    let menu = top_menu();
    assert_eq!(value(&menu, "Logitech USB Keyboard"), "1 KEY REMAPPED");

    select(&menu, "Logitech USB Keyboard");
    env.press(KEY_A);
    let gui = wait_for_menu("KEYBOARD REMAP");
    assert_eq!(rows(&gui), ["CAPSLOCK", "REMAP A KEY", "CLEAR ALL REMAPS"]);
    assert_eq!(row_value(&gui, "CAPSLOCK"), "LEFT CTRL");

    // Escape types Grave
    choose(&env, &gui, "REMAP A KEY");
    let keys = wait_for_menu("KEY TO CHANGE");
    choose(&env, &keys, "ESCAPE");
    let targets = wait_for_menu("ESCAPE TYPES");
    assert_eq!(rows(&targets)[0], "NOT REMAPPED");
    assert!(!rows(&targets).contains(&"ESCAPE".to_owned()));
    choose(&env, &targets, "`");
    assert_eq!(
        rows(&gui),
        ["ESCAPE", "CAPSLOCK", "REMAP A KEY", "CLEAR ALL REMAPS"]
    );
    assert_eq!(row_value(&gui, "ESCAPE"), "`");
    // Caps Lock no longer remapped
    choose(&env, &gui, "CAPSLOCK");
    let targets = wait_for_menu("CAPSLOCK TYPES");
    choose(&env, &targets, "NOT REMAPPED");
    assert_eq!(rows(&gui), ["ESCAPE", "REMAP A KEY", "CLEAR ALL REMAPS"]);
    // nothing written before the menu closes
    assert_eq!(fs::read(config.join("kbd_046d_c31c.map")).unwrap(), remap);

    back(&env);
    let written = || fs::read(config.join("kbd_046d_c31c.map")).ok();
    pump_until(|| written().is_some_and(|d| d[1] == 41));
    let d = written().unwrap();
    assert_eq!(d.len(), 256);
    assert_eq!(d[58], 0);
    pump_until(|| {
        top_is::<LiveMenu<ControllersScreen>>()
            && value(&top_menu(), "Logitech USB Keyboard") == "1 KEY REMAPPED"
    });

    // CLEAR ALL: the file goes (Main's "Clear")
    select(&top_menu(), "Logitech USB Keyboard");
    env.press(KEY_A);
    let gui = wait_for_menu("KEYBOARD REMAP");
    choose(&env, &gui, "CLEAR ALL REMAPS");
    press_button("YES");
    assert_eq!(rows(&gui), ["NO KEY REMAPPED", "REMAP A KEY"]);
    back(&env);
    pump_until(|| written().is_none());
    pump_until(|| {
        top_is::<LiveMenu<ControllersScreen>>()
            && value(&top_menu(), "Logitech USB Keyboard") == "NOT REMAPPED"
    });
}

#[test]
fn es_input_joysticks_are_read_once_each() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("es_input.cfg");
    fs::write(&path, ES_INPUT).unwrap();
    let pads = es_joysticks(&path);
    assert_eq!(pads.len(), 4);
    assert_eq!(pads[1].0, "DualSense Wireless Controller");
    assert!(es_joysticks(&dir.path().join("missing.cfg")).is_empty());
    fs::write(&path, "<inputList").unwrap();
    assert!(es_joysticks(&path).is_empty());
}

#[test]
fn key_names_are_the_keyboard_s() {
    assert_eq!(key_name(1), "ESCAPE");
    assert_eq!(key_name(30), "A");
    assert_eq!(key_name(42), "LEFT SHIFT");
    assert_eq!(key_name(0xF0), "0xF0");
}

#[test]
fn arcade_game_buttons_follow_main_s_default_names() {
    use crate::app::guis::mister::system_screen::test_util::{
        labels as rows, select as choose, value as row_value, wait_for_menu,
    };

    let env = Env::new();
    let f = Fixture::new();
    let arcade = f.dir.path().join("media/fat/_Arcade");
    fs::create_dir_all(arcade.join("_Organized")).unwrap();
    fs::write(
        arcade.join("Street Fighter II.mra"),
        r#"<misterromdescription><name>Street Fighter II</name>
<buttons names="Jab,Strong,Fierce,Short,Coin,Start" default="Y,X,R,B,Select,Start"/>
</misterromdescription>"#,
    )
    .unwrap();
    fs::write(
        arcade.join("Pac-Man.mra"),
        "<misterromdescription><name>Pac-Man</name></misterromdescription>",
    )
    .unwrap();
    fs::write(arcade.join("readme.txt"), "").unwrap();
    open_with(f.backend());
    pump_until(top_is::<LiveMenu<ControllersScreen>>);
    select(&top_menu(), "Xbox 360 Controller");
    env.press(KEY_A);
    let pad_menu = with_top(|s: &GuiSettings| s.menu().clone());
    select(&pad_menu, "ARCADE GAME BUTTONS");
    env.press(KEY_A);
    let games = wait_for_menu("ARCADE GAME BUTTONS");
    assert_eq!(rows(&games), ["Pac-Man", "Street Fighter II"]);
    choose(&env, &games, "Street Fighter II");
    let subtitle = || {
        window::peek_gui().and_then(|g| {
            g.borrow()
                .as_any()
                .downcast_ref::<GuiSettings>()
                .and_then(|s| s.menu().borrow().subtitle())
        })
    };
    pump_until(|| subtitle().as_deref() == Some("Street Fighter II"));
    let buttons = window::peek_gui().unwrap();
    assert_eq!(
        rows(&buttons),
        ["JAB", "STRONG", "FIERCE", "SHORT", "COIN", "START"]
    );
    assert_eq!(row_value(&buttons, "JAB"), "Y");
    assert_eq!(row_value(&buttons, "STRONG"), "X");
    assert_eq!(row_value(&buttons, "FIERCE"), "R");
    assert_eq!(row_value(&buttons, "SHORT"), "B");
    assert_eq!(row_value(&buttons, "COIN"), "SELECT");
    assert_eq!(row_value(&buttons, "START"), "START");
}

#[test]
fn arcade_buttons_without_names_or_games() {
    let dir = tempfile::tempdir().unwrap();
    assert!(arcade_games(dir.path()).is_empty());
    let mra = dir.path().join("x.mra");
    fs::write(&mra, "<misterromdescription/>").unwrap();
    assert!(mra_buttons(&mra).is_none());
    fs::write(
        &mra,
        r#"<misterromdescription><buttons names="Fire 1,Fire 2,Button 3,-,Unknown,Start"/></misterromdescription>"#,
    )
    .unwrap();
    let sources = arcade_button_sources(&mra_buttons(&mra).unwrap());
    assert_eq!(
        sources,
        [
            ("Fire 1".to_owned(), Some("A")),
            ("Fire 2".to_owned(), Some("B")),
            ("Button 3".to_owned(), Some("X")),
            ("Unknown".to_owned(), None),
            // Main's quirk: after a "-", the names are taken one behind
            ("Start".to_owned(), None),
        ]
    );
}

/// In the open remap `list`: a new remap, SELECT + START pressed on the
/// Xbox pad sending F12, stored by going back to the list.
fn add_select_start_remap(env: &Env, list: &crate::core::gui_component::ComponentRef) {
    use crate::app::guis::mister::system_screen::test_util::{
        back, labels as rows, select as choose, value as row_value, wait_for_menu,
    };

    choose(env, list, "NEW REMAP");
    let entry = wait_for_menu("NEW REMAP");
    assert_eq!(
        rows(&entry),
        ["INPUTS", "SENDS", "CORE BUTTONS", "AUTOFIRE"]
    );
    choose(env, &entry, "INPUTS");
    assert!(top_is::<remap::GuiCapture>());
    let pad = InputConfig::new(0, "Xbox 360 Controller", "030000005e0400008e02000014010000");
    let button = |id, value| Input::new(0, InputType::Button, id, value, false);
    window::input(&pad, button(6, 1));
    window::input(&pad, button(7, 1));
    window::input(&pad, button(6, 0));
    window::flush_deferred();
    assert!(!top_is::<remap::GuiCapture>());
    window::input(&pad, button(7, 0));
    assert_eq!(row_value(&entry, "INPUTS"), "SELECT + START");
    choose(env, &entry, "SENDS");
    let sends = wait_for_menu("SENDS");
    choose(env, &sends, "ADD A KEYBOARD KEY");
    let keys = wait_for_menu("KEY");
    choose(env, &keys, "F12");
    assert_eq!(row_value(&entry, "SENDS"), "F12");
    back(env);
}

#[test]
fn button_key_remaps_are_edited_and_saved_in_main_s_format() {
    use crate::app::guis::mister::system_screen::test_util::{
        back, labels as rows, press_button, select as choose, value as row_value, wait_for_menu,
    };
    use crate::app::mister::system::input_map::advanced::{AdvancedEntry, AdvancedMap};

    let env = Env::new();
    let f = Fixture::new();
    // the SNES remaps of the Xbox pad, made in Main's OSD
    let fixture = fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/mister-system/input/SNES_advanced_input_045e_028e_v1.map"
    ))
    .unwrap();
    let file = f.inputs().join("SNES_advanced_input_045e_028e_v1.map");
    fs::write(&file, &fixture).unwrap();

    open_with(f.backend());
    pump_until(top_is::<LiveMenu<ControllersScreen>>);
    select(&top_menu(), "Xbox 360 Controller");
    env.press(KEY_A);
    let pad_menu = with_top(|s: &GuiSettings| s.menu().clone());
    select(&pad_menu, "BUTTON/KEY REMAP");
    env.press(KEY_A);

    // the cores Main named in its files, the menu core, another one
    let cores = wait_for_menu("CORE");
    assert_eq!(rows(&cores), ["MAIN MENU", "SNES", "OTHER CORE..."]);
    choose(&env, &cores, "SNES");
    let list = wait_for_menu("BUTTON/KEY REMAP");
    // ES's name of a configured input, else the evdev name
    assert_eq!(
        rows(&list),
        [
            "A",
            "TL + TR",
            "EAST",
            "HAT0 RIGHT",
            "NEW REMAP",
            "CLEAR ALL REMAPS"
        ]
    );

    // B: the core's first two buttons with autofire 2; deleted
    choose(&env, &list, "EAST");
    let entry = wait_for_menu("EDIT REMAP");
    assert_eq!(
        rows(&entry),
        ["INPUTS", "SENDS", "CORE BUTTONS", "AUTOFIRE", "DELETE"]
    );
    assert_eq!(row_value(&entry, "INPUTS"), "EAST");
    assert_eq!(row_value(&entry, "SENDS"), "NONE");
    assert_eq!(row_value(&entry, "CORE BUTTONS"), "BUTTON 1, BUTTON 2");
    assert_eq!(row_value(&entry, "AUTOFIRE"), "15.0HZ");
    choose(&env, &entry, "DELETE");
    pump_until(|| rows(&list).len() == 5);
    assert_eq!(rows(&list)[2], "HAT0 RIGHT");

    add_select_start_remap(&env, &list);
    pump_until(|| rows(&list).len() == 6);
    assert_eq!(rows(&list)[3], "SELECT + START");
    // nothing written before the list closes
    assert_eq!(fs::read(&file).unwrap(), fixture);

    // leaving asks; yes writes Main's file
    back(&env);
    press_button("YES");
    let mut expected = AdvancedMap::from_bytes(&fixture).unwrap();
    expected.delete(2);
    let mut new = AdvancedEntry::default();
    new.set_inputs(&[0x13a, 0x13b]);
    new.set_outputs(&[88]);
    expected.save_entry(None, new);
    let expected = expected.to_bytes().to_vec();
    pump_until(|| fs::read(&file).is_ok_and(|d| d == expected));

    // the menu core's remaps: cleared, then left without saving
    pump_until(top_is::<GuiSettings>);
    let pad_menu = with_top(|s: &GuiSettings| s.menu().clone());
    select(&pad_menu, "BUTTON/KEY REMAP");
    env.press(KEY_A);
    let cores = wait_for_menu("CORE");
    choose(&env, &cores, "MAIN MENU");
    let list = wait_for_menu("BUTTON/KEY REMAP");
    assert_eq!(rows(&list), ["NO REMAP", "NEW REMAP"]);
    back(&env);
    assert!(!f.inputs().join("advanced_input_045e_028e_v1.map").exists());

    // SNES cleared: Main's "Clear" removes the file
    select(&pad_menu, "BUTTON/KEY REMAP");
    env.press(KEY_A);
    let cores = wait_for_menu("CORE");
    choose(&env, &cores, "SNES");
    let list = wait_for_menu("BUTTON/KEY REMAP");
    choose(&env, &list, "CLEAR ALL REMAPS");
    press_button("YES");
    assert_eq!(rows(&list), ["NO REMAP", "NEW REMAP"]);
    back(&env);
    press_button("YES");
    pump_until(|| !file.exists());
}

#[test]
fn button_key_remap_of_another_core_by_name() {
    use crate::app::guis::mister::system_screen::test_util::{
        labels as rows, select as choose, type_next, wait_for_menu,
    };

    let env = Env::new();
    let f = Fixture::new();
    open_with(f.backend());
    pump_until(top_is::<LiveMenu<ControllersScreen>>);
    select(&top_menu(), "Xbox 360 Controller");
    env.press(KEY_A);
    let pad_menu = with_top(|s: &GuiSettings| s.menu().clone());
    select(&pad_menu, "BUTTON/KEY REMAP");
    env.press(KEY_A);
    let cores = wait_for_menu("CORE");
    type_next("TGFX16");
    choose(&env, &cores, "OTHER CORE...");
    let list = wait_for_menu("BUTTON/KEY REMAP");
    assert_eq!(rows(&list), ["NO REMAP", "NEW REMAP"]);
    assert!(remap::valid_core_name("TGFX16"));
    assert!(!remap::valid_core_name("../x"));
    assert!(!remap::valid_core_name("MENU"));
    assert!(!remap::valid_core_name(""));
}
