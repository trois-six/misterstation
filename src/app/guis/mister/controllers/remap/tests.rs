//! The capture popup and the names of the BUTTON/KEY REMAP rows.

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::core::backend::keycodes::{SDLK_ESCAPE, SDLK_a};
use crate::core::input_manager::mister_map::xbox360_caps;

fn pad() -> PadDevice {
    let config = InputConfig::new(0, "Xbox 360 Controller", "030000005e0400008e02000014010000");
    config.map_input("a", Input::new(0, InputType::Button, 0, 1, true));
    PadDevice {
        config: Rc::new(config),
        caps: xbox360_caps(),
    }
}

type Result = Rc<RefCell<Option<Option<Vec<u16>>>>>;

fn capture(keys: bool) -> (GuiCapture, Result) {
    let result: Result = Rc::new(RefCell::new(None));
    let r = result.clone();
    let gui = GuiCapture::new(
        &pad(),
        keys,
        "Xbox",
        Box::new(move |codes| *r.borrow_mut() = Some(codes)),
    );
    (gui, result)
}

fn keyboard() -> InputConfig {
    InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1")
}

fn key(id: i32, value: i32) -> Input {
    Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, false)
}

#[test]
fn capture_takes_the_chord_on_the_first_release() {
    let _lock = crate::core::test_lock::lock();
    let (mut gui, result) = capture(false);
    let pad = pad();
    let button = |id, value| Input::new(0, InputType::Button, id, value, false);
    gui.handle(&pad.config, button(4, 1));
    // a hat direction is an axis direction for Main
    gui.handle(&pad.config, Input::new(0, InputType::Hat, 0, 2, false));
    gui.handle(&pad.config, button(5, 1));
    gui.handle(&pad.config, button(0, 1));
    // a fifth code replaces the fourth (Main's capture)
    gui.handle(&pad.config, button(1, 1));
    assert!(result.borrow().is_none());
    gui.handle(&pad.config, button(4, 0));
    assert_eq!(
        *result.borrow(),
        Some(Some(vec![0x136, 0x321, 0x137, 0x131]))
    );
}

#[test]
fn capture_escape_clears_and_others_cancel() {
    let _lock = crate::core::test_lock::lock();
    // keys are taken only for the outputs
    let (mut gui, result) = capture(true);
    gui.handle(&keyboard(), key(SDLK_a, 1));
    gui.handle(&keyboard(), key(SDLK_a, 0));
    assert_eq!(*result.borrow(), Some(Some(vec![30])));

    let (mut gui, result) = capture(false);
    gui.handle(&keyboard(), key(SDLK_a, 1));
    assert_eq!(*result.borrow(), Some(None));

    let (mut gui, result) = capture(false);
    gui.handle(&keyboard(), key(SDLK_ESCAPE, 1));
    assert!(result.borrow().is_none());
    gui.handle(&keyboard(), key(SDLK_ESCAPE, 0));
    assert_eq!(*result.borrow(), Some(Some(Vec::new())));

    let (mut gui, result) = capture(false);
    let other = InputConfig::new(1, "Other", "0300");
    gui.handle(&other, Input::new(1, InputType::Button, 0, 1, false));
    assert_eq!(*result.borrow(), Some(None));

    // ten seconds without a press
    let (mut gui, result) = capture(false);
    gui.update(9_999);
    assert!(result.borrow().is_none());
    gui.update(1);
    assert_eq!(*result.borrow(), Some(None));
}

#[test]
fn codes_are_named() {
    let _lock = crate::core::test_lock::lock();
    let pad = pad();
    let names = Names::new(Some(&pad));
    // configured in ES: its ES name
    assert_eq!(names.code(0x130), "A");
    assert_eq!(names.code(0x131), "EAST");
    assert_eq!(names.code(30), "A");
    assert_eq!(names.code(88), "F12");
    assert_eq!(names.list(&[0x13a, 0x13b, 0, 0]), "SELECT + START");
    let offline = Names::new(None);
    assert_eq!(offline.code(0x130), "SOUTH");
    assert_eq!(offline.code(0x320), "HAT0 LEFT");
    assert_eq!(offline.code(0x323), "HAT0 DOWN");
    assert_eq!(offline.code(0x300), "AXIS 0-");
    assert_eq!(offline.code(0x309), "AXIS 4+");
    assert_eq!(offline.code(0x2c0), "BTN 0x2C0");
    assert_eq!(offline.code(0x101), "BUTTON 1");
    assert_eq!(es_input_name("leftshoulder"), "L1");
    assert_eq!(es_input_name("hotkeyenable"), "HOTKEY");
}

#[test]
fn row_texts() {
    let mut e = AdvancedEntry::default();
    e.set_inputs(&[0x130]);
    e.set_outputs(&[29, 59]);
    e.button_mask = 0b1_0001;
    e.autofire_idx = 1;
    let rates = advanced::autofire_rate_names(None);
    assert_eq!(
        Names::new(None).sends(&e, &rates),
        "-> LEFT CTRL + F1, CORE: RIGHT, BUTTON 1, AUTOFIRE 10.0HZ"
    );
    assert_eq!(autofire_name(&rates, 7), "disabled");
    assert_eq!(core_button_name(31), "BUTTON 28");
    assert_eq!(
        evdev_key(crate::core::backend::keycodes::SDLK_ESCAPE),
        Some(1)
    );
}
