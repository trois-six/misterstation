use std::sync::Mutex;

use super::*;
use crate::app::guis::gui_settings::test_util::{Env, KEY_RIGHT};
use crate::app::guis::mister::system_screen::test_util::*;

/// A fake MiSTer: the placements recorded.
struct FakeDisplay {
    placements: Mutex<Vec<(i32, i32, i32)>>,
}

impl FakeDisplay {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            placements: Mutex::new(Vec::new()),
        })
    }
}

impl DisplayBackend for FakeDisplay {
    fn apply_placement(&self, rotate: i32, offset_x: i32, offset_y: i32) {
        self.placements
            .lock()
            .unwrap()
            .push((rotate, offset_x, offset_y));
    }
}

/// The live and saved screen settings back to 0.
fn reset_screen_settings() {
    for key in [
        "ScreenRotate",
        "ScreenOffsetX",
        "ScreenOffsetY",
        settings::SAVED_SCREEN_ROTATE,
        settings::SAVED_SCREEN_OFFSET_X,
        settings::SAVED_SCREEN_OFFSET_Y,
    ] {
        settings::set_int(key, 0);
    }
}

#[test]
fn shows_the_screen_rows() {
    let _env = Env::new();
    reset_screen_settings();
    settings::set_int("ScreenOffsetX", 12);
    open_with(FakeDisplay::new());
    let gui = wait_for_menu("DISPLAY");
    assert_eq!(
        labels(&gui),
        ["SCREEN ROTATION", "SCREEN OFFSET X", "SCREEN OFFSET Y"]
    );
    assert_eq!(value(&gui, "SCREEN ROTATION"), "0 DEGREES");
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
    let fake = FakeDisplay::new();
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
    assert_eq!(*fake.placements.lock().unwrap(), [(1, 0, 0)]);
    assert_eq!(settings::get_int("ScreenRotate"), 1);
    assert_eq!(settings::get_int(settings::SAVED_SCREEN_ROTATE), 1);
    assert!(
        env.settings_file()
            .contains("<int name=\"SavedScreenRotate\" value=\"1\" />"),
        "{}",
        env.settings_file()
    );
    reset_screen_settings();
}
