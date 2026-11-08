//! CONTROLLERS on a fake Main_MiSTer tree (mapping files) with fake pads.

use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::*;
use crate::app::guis::gui_settings::test_util::{Env, KEY_A, labels, top_is, with_top};
use crate::core::components::i_list::IListComponent;
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::input_config::{Input, InputType};
use crate::core::input_manager::mister_map::xbox360_caps;

fn update() {
    window::update(16);
}

fn pump_until(done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out");
        update();
        std::thread::sleep(Duration::from_millis(1));
    }
}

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
    assert_eq!(
        files.statuses(std::slice::from_ref(&event))[0]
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
    let status = &files.statuses(std::slice::from_ref(&event))[0];
    assert_eq!(status.id.as_deref(), Some("045e_028e_00000000"));
    assert!(!status.defined());
    let config = main_ini(&Roots::under(f.dir.path())).unwrap();
    assert_eq!(config.uint("bt_reset_before_pair"), Some(1));
    // an unreadable device
    files.identity = None;
    let status = &files.statuses(&[Some("/nonexistent/event9".into())])[0];
    assert!(status.id.is_none() && status.error.is_some());
    assert_eq!(status.label(), "UNKNOWN");
}

#[test]
fn connected_pads_lists_the_input_manager_s_joysticks() {
    let _env = Env::new();
    // the test build has no joystick open
    assert!(connected_pads().is_empty());
}
