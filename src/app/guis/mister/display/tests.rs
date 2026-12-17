use std::sync::Mutex;

use super::*;
use crate::app::guis::gui_rotation_preview;
use crate::app::guis::gui_settings::test_util::{Env, KEY_RIGHT};
use crate::app::guis::gui_settings::test_util::{KEY_A, KEY_LEFT};
use crate::app::guis::mister::system_screen::test_util::*;

/// A fake MiSTer: the CRT output kept in memory, calls recorded.
struct FakeDisplay {
    output: Mutex<Result<CrtOutput, String>>,
    sets: Mutex<Vec<CrtOutput>>,
    set_error: Mutex<Option<String>>,
    restarts: Mutex<u32>,
    placements: Mutex<Vec<(Option<i32>, i32, i32)>>,
}

impl FakeDisplay {
    fn new(output: CrtOutput) -> Arc<Self> {
        Arc::new(Self {
            output: Mutex::new(Ok(output)),
            sets: Mutex::new(Vec::new()),
            set_error: Mutex::new(None),
            restarts: Mutex::new(0),
            placements: Mutex::new(Vec::new()),
        })
    }
}

impl DisplayBackend for FakeDisplay {
    fn crt_status(&self) -> Result<CrtOutput, String> {
        self.output.lock().unwrap().clone()
    }

    fn set_crt(&self, output: CrtOutput) -> Result<bool, String> {
        self.sets.lock().unwrap().push(output);
        if let Some(e) = self.set_error.lock().unwrap().clone() {
            return Err(e);
        }
        *self.output.lock().unwrap() = Ok(output);
        Ok(true)
    }

    fn restart_menu(&self) -> Result<(), String> {
        *self.restarts.lock().unwrap() += 1;
        Ok(())
    }

    fn apply_placement(&self, rotate: Option<i32>, offset_x: i32, offset_y: i32) {
        self.placements
            .lock()
            .unwrap()
            .push((rotate, offset_x, offset_y));
    }
}

/// The live and saved screen settings back to 0, the saved rotation to
/// AUTO, the rotation in effect 0 (not AUTO), no preview pending.
fn reset_screen_settings() {
    for key in [
        "ScreenRotate",
        "ScreenOffsetX",
        "ScreenOffsetY",
        settings::SAVED_SCREEN_OFFSET_X,
        settings::SAVED_SCREEN_OFFSET_Y,
    ] {
        settings::set_int(key, 0);
    }
    settings::set_int(settings::SAVED_SCREEN_ROTATE, settings::SCREEN_ROTATE_AUTO);
    crate::app::es_main::set_screen_rotate_auto(false);
    gui_rotation_preview::on_turned(false);
}

#[test]
fn shows_the_screen_rows_and_the_crt_output() {
    let _env = Env::new();
    reset_screen_settings();
    settings::set_int("ScreenOffsetX", 12);
    open_with(FakeDisplay::new(CrtOutput::Khz15));
    let gui = wait_for_menu("DISPLAY");
    assert_eq!(
        labels(&gui),
        [
            "SCREEN ROTATION",
            "SCREEN OFFSET X",
            "SCREEN OFFSET Y",
            "CRT OUTPUT"
        ]
    );
    assert_eq!(value(&gui, "SCREEN ROTATION"), "0 DEGREES");
    window::remove_gui(gui.borrow().id());
    window::flush_deferred();
    // AUTO in effect
    crate::app::es_main::set_screen_rotate_auto(true);
    open_with(FakeDisplay::new(CrtOutput::Khz15));
    let gui = wait_for_menu("DISPLAY");
    assert_eq!(value(&gui, "SCREEN ROTATION"), "AUTO");
    crate::app::es_main::set_screen_rotate_auto(false);
    assert_eq!(
        row(&gui, "CRT OUTPUT"),
        [
            "CRT OUTPUT",
            "THE ANALOG OUTPUT, WITH MISTER'S OFFICIAL MENU CORE",
            "15 KHZ"
        ]
    );
    let x = row_component(&gui, "SCREEN OFFSET X");
    let x = x
        .borrow()
        .as_any()
        .downcast_ref::<SliderComponent>()
        .unwrap()
        .get_value();
    assert!((x - 12.0).abs() < f32::EPSILON);
    reset_screen_settings();
}

#[test]
fn a_new_rotation_is_saved_and_applied_when_the_menu_closes() {
    let env = Env::new();
    reset_screen_settings();
    let fake = FakeDisplay::new(CrtOutput::Off);
    open_with(fake.clone());
    let gui = wait_for_menu("DISPLAY");

    // closed unchanged: nothing applied
    back(&env);
    assert!(fake.placements.lock().unwrap().is_empty());

    open_with(fake.clone());
    let gui2 = wait_for_menu("DISPLAY");
    drop(gui);
    // SCREEN ROTATION one step right: 90 degrees
    let list = gui2
        .borrow()
        .as_any()
        .downcast_ref::<GuiSettings>()
        .unwrap()
        .menu()
        .borrow()
        .list()
        .clone();
    list.borrow_mut().set_cursor_to_row(0, true);
    env.press(KEY_RIGHT);
    assert_eq!(value(&gui2, "SCREEN ROTATION"), "90 DEGREES");
    back(&env);
    assert_eq!(*fake.placements.lock().unwrap(), [(Some(1), 0, 0)]);
    assert_eq!(settings::get_int("ScreenRotate"), 1);
    // previewed: saved only when kept
    assert_eq!(
        settings::get_int(settings::SAVED_SCREEN_ROTATE),
        settings::SCREEN_ROTATE_AUTO
    );
    assert!(gui_rotation_preview::is_pending());
    gui_rotation_preview::on_turned(true);
    gui_rotation_preview::show_ready();
    window::flush_deferred();
    env.press(KEY_A);
    window::flush_deferred();
    assert!(!gui_rotation_preview::is_pending());
    assert_eq!(settings::get_int(settings::SAVED_SCREEN_ROTATE), 1);
    assert!(
        env.settings_file()
            .contains("<int name=\"SavedScreenRotate\" value=\"1\" />"),
        "{}",
        env.settings_file()
    );
    reset_screen_settings();
}

/// AUTO chosen, then reverted (back on the question): the previous
/// rotation asked for again, nothing saved.
#[test]
fn a_rotation_reverted_comes_back_unsaved() {
    let env = Env::new();
    reset_screen_settings();
    settings::set_int("ScreenRotate", 1);
    settings::set_int(settings::SAVED_SCREEN_ROTATE, 1);
    let fake = FakeDisplay::new(CrtOutput::Off);
    open_with(fake.clone());
    let gui = wait_for_menu("DISPLAY");
    assert_eq!(value(&gui, "SCREEN ROTATION"), "90 DEGREES");
    let list = gui
        .borrow()
        .as_any()
        .downcast_ref::<GuiSettings>()
        .unwrap()
        .menu()
        .borrow()
        .list()
        .clone();
    list.borrow_mut().set_cursor_to_row(0, true);
    env.press(KEY_LEFT);
    env.press(KEY_LEFT);
    assert_eq!(value(&gui, "SCREEN ROTATION"), "AUTO");
    back(&env);
    assert_eq!(*fake.placements.lock().unwrap(), [(None, 0, 0)]);
    gui_rotation_preview::on_turned(true);
    gui_rotation_preview::show_ready();
    window::flush_deferred();
    back(&env);
    assert_eq!(
        *fake.placements.lock().unwrap(),
        [(None, 0, 0), (Some(1), 0, 0)]
    );
    assert_eq!(settings::get_int("ScreenRotate"), 1);
    assert_eq!(settings::get_int(settings::SAVED_SCREEN_ROTATE), 1);
    assert!(!gui_rotation_preview::is_pending());

    // an offset alone: applied and saved at once, no question
    open_with(fake.clone());
    let gui = wait_for_menu("DISPLAY");
    let list = gui
        .borrow()
        .as_any()
        .downcast_ref::<GuiSettings>()
        .unwrap()
        .menu()
        .borrow()
        .list()
        .clone();
    list.borrow_mut().set_cursor_to_row(1, true);
    env.press(KEY_RIGHT);
    back(&env);
    assert_eq!(
        fake.placements.lock().unwrap().last(),
        Some(&(Some(1), 1, 0))
    );
    assert_eq!(settings::get_int(settings::SAVED_SCREEN_OFFSET_X), 1);
    assert!(!gui_rotation_preview::is_pending());
    reset_screen_settings();
}

#[test]
fn turning_the_crt_output_on_asks_writes_and_restarts_the_menu_core() {
    let env = Env::new();
    reset_screen_settings();
    let fake = FakeDisplay::new(CrtOutput::Off);
    open_with(fake.clone());
    let gui = wait_for_menu("DISPLAY");

    select(&env, &gui, "CRT OUTPUT");
    let picker = wait_for_menu("CRT OUTPUT");
    assert_eq!(labels(&picker), ["OFF", "15 KHZ", "31 KHZ"]);
    // the same choice: nothing
    select(&env, &picker, "OFF");
    assert!(top_message().is_none());

    select(&env, &gui, "CRT OUTPUT");
    let picker = wait_for_menu("CRT OUTPUT");
    select(&env, &picker, "15 KHZ");
    let text = top_message().unwrap();
    assert!(text.contains("ANALOG OUTPUT AT 15 KHZ"), "{text}");
    press_button("NO");
    assert!(fake.sets.lock().unwrap().is_empty());

    select(&env, &gui, "CRT OUTPUT");
    let picker = wait_for_menu("CRT OUTPUT");
    select(&env, &picker, "15 KHZ");
    press_button("YES");
    pump_until(|| *fake.restarts.lock().unwrap() == 1);
    assert_eq!(*fake.sets.lock().unwrap(), [CrtOutput::Khz15]);
    pump_until(|| value(&gui, "CRT OUTPUT") == "15 KHZ");

    // and off again, with its own question
    select(&env, &gui, "CRT OUTPUT");
    let picker = wait_for_menu("CRT OUTPUT");
    select(&env, &picker, "OFF");
    assert!(top_message().unwrap().contains("PUT BACK AS IT WAS"));
    press_button("YES");
    pump_until(|| *fake.restarts.lock().unwrap() == 2);
    assert_eq!(
        *fake.sets.lock().unwrap(),
        [CrtOutput::Khz15, CrtOutput::Off]
    );
}

#[test]
fn a_failed_change_is_reported_and_restarts_nothing() {
    let env = Env::new();
    let fake = FakeDisplay::new(CrtOutput::Off);
    *fake.set_error.lock().unwrap() = Some("MiSTer.ini: read-only file system".into());
    open_with(fake.clone());
    let gui = wait_for_menu("DISPLAY");
    select(&env, &gui, "CRT OUTPUT");
    let picker = wait_for_menu("CRT OUTPUT");
    select(&env, &picker, "31 KHZ");
    press_button("YES");
    pump_until(|| top_message().is_some_and(|m| m.starts_with("COULD NOT CHANGE THE CRT OUTPUT")));
    assert_eq!(
        top_message().unwrap(),
        "COULD NOT CHANGE THE CRT OUTPUT:\nMiSTer.ini: read-only file system"
    );
    assert_eq!(*fake.restarts.lock().unwrap(), 0);
}

#[test]
fn an_unreadable_ini_shows_why() {
    let _env = Env::new();
    let fake = FakeDisplay::new(CrtOutput::Off);
    *fake.output.lock().unwrap() = Err("the alternative INI is gone".into());
    open_with(fake);
    let gui = wait_for_menu("DISPLAY");
    assert_eq!(
        row(&gui, "CRT OUTPUT")[..2],
        ["CRT OUTPUT", "the alternative INI is gone"]
    );
}

#[test]
fn choice_values_round_trip() {
    for o in [CrtOutput::Off, CrtOutput::Khz15, CrtOutput::Khz31] {
        assert_eq!(output_of_value(output_value(o)), o);
    }
}
