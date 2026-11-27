//! Characterization tests of the `GuiInputConfig` port: a fake event
//! source plays SDL's joysticks, inputs go through `window::input` and the
//! result is read back from `es_input.cfg`.

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::core::backend::hat;
use crate::core::backend::keycodes::{SDLK_DOWN, SDLK_RETURN};
use crate::core::backend::{Event, EventSource, JoystickId, JoystickInfo};
use crate::core::components::test_util;
use crate::core::input_config::DEVICE_GUN;
use crate::core::utils::file_system_util::set_home_path;

const XBOX_GUID: &str = "030003f05e0400008e02000014010000";

/// SDL's joystick API with a fixed set of pads.
struct FakeSource(Vec<JoystickInfo>);

impl EventSource for FakeSource {
    fn poll_event(&mut self) -> Option<Event> {
        None
    }
    fn wait_event_timeout(&mut self, _timeout_ms: i32) -> Option<Event> {
        None
    }
    fn num_joysticks(&mut self) -> i32 {
        self.0.len() as i32
    }
    fn open_joystick(&mut self, device_index: i32) -> Option<JoystickInfo> {
        self.0.get(device_index as usize).cloned()
    }
    fn close_joystick(&mut self, _id: JoystickId) {}
    fn joystick_axis(&mut self, _id: JoystickId, _axis: i32) -> i16 {
        0
    }
    fn mod_state(&mut self) -> u16 {
        0
    }
    fn set_text_input(&mut self, _enabled: bool) {}
    fn joystick_device(
        &mut self,
        id: JoystickId,
    ) -> Option<(std::path::PathBuf, crate::core::backend::evdev::DeviceCaps)> {
        // every pad is an Xbox 360 pad on event3 (used in MiSTer mode only)
        self.0.iter().any(|p| p.instance_id == id).then(|| {
            (
                std::path::PathBuf::from("/dev/input/event3"),
                input_manager::mister_map::xbox360_caps(),
            )
        })
    }
}

fn pad(instance_id: JoystickId, name: &str, guid: &str) -> JoystickInfo {
    JoystickInfo {
        instance_id,
        name: name.to_owned(),
        guid: guid.to_owned(),
        num_axes: 6,
        num_buttons: 11,
        num_hats: 1,
        vendor: 0x045e,
        product: 0x028e,
    }
}

fn xbox(instance_id: JoystickId) -> JoystickInfo {
    pad(instance_id, "Xbox 360 Controller", XBOX_GUID)
}

/// A home folder with `es_input.cfg` = `cfg` (if any), and the input
/// manager started with `pads`.
fn setup(cfg: Option<&str>, pads: Vec<JoystickInfo>) -> tempfile::TempDir {
    test_util::screen();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".emulationstation")).unwrap();
    if let Some(cfg) = cfg {
        std::fs::write(dir.path().join(".emulationstation/es_input.cfg"), cfg).unwrap();
    }
    set_home_path(dir.path().to_str().unwrap());
    input_manager::init(Box::new(FakeSource(pads)));
    clear_stack();
    dir
}

fn clear_stack() {
    while let Some(id) = window::peek_gui_id() {
        window::remove_gui(id);
    }
    window::flush_deferred();
}

fn config_file() -> String {
    std::fs::read_to_string(input_manager::get_config_path()).unwrap()
}

type Log = Rc<RefCell<Vec<String>>>;

/// Pushes the GUI; the callback logs the stack size when it runs.
fn push(target: &Rc<InputConfig>, reconfigure_all: bool, log: &Log) -> GuiRef {
    let l = log.clone();
    let gui = gui_component::make(GuiInputConfig::new(
        target.clone(),
        reconfigure_all,
        Some(Rc::new(move || {
            l.borrow_mut()
                .push(format!("ok stack={}", window::get_gui_stack_size()));
        })),
    ));
    window::push_gui(gui.clone());
    window::flush_deferred();
    gui
}

type GuiRef = Rc<RefCell<GuiInputConfig>>;

fn button(id: i32, value: i32) -> Input {
    Input::new(0, InputType::Button, id, value, false)
}

fn axis(id: i32, value: i32) -> Input {
    Input::new(0, InputType::Axis, id, value, false)
}

fn hat_input(value: u8) -> Input {
    Input::new(0, InputType::Hat, 0, i32::from(value), false)
}

/// Press then release.
fn tap(cfg: &InputConfig, input: Input) {
    window::input(cfg, input);
    let mut up = input;
    up.value = 0;
    window::input(cfg, up);
}

fn text(gui: &GuiRef, row: usize) -> String {
    gui.borrow().mappings()[row].borrow().text().to_owned()
}

fn cursor(gui: &GuiRef) -> i32 {
    gui.borrow().list().borrow().get_cursor_id()
}

fn subtitle_opacity(gui: &GuiRef) -> u8 {
    gui.borrow().subtitle2().borrow().get_opacity()
}

/// The Xbox 360 pad of the input manager tests, as the configuration
/// screen maps it: d-pad on the hat, triggers and sticks on axes.
fn map_xbox(cfg: &InputConfig, gui: &GuiRef) {
    let inputs = [
        hat_input(hat::UP),
        hat_input(hat::DOWN),
        hat_input(hat::LEFT),
        hat_input(hat::RIGHT),
        button(7, 1), // start
        button(6, 1), // select
        button(0, 1), // a
        button(1, 1), // b
        button(2, 1), // x
        button(3, 1), // y
        button(4, 1), // left shoulder
        button(5, 1), // right shoulder
        axis(2, 1),   // left trigger
        axis(5, 1),   // right trigger
        button(9, 1),
        button(10, 1),
        axis(1, -1),
        axis(1, 1),
        axis(0, -1),
        axis(0, 1),
        axis(4, -1),
        axis(4, 1),
        axis(3, -1),
        axis(3, 1),
        button(8, 1), // hotkey enable
    ];
    for (row, input) in inputs.into_iter().enumerate() {
        assert_eq!(cursor(gui), row as i32);
        assert_eq!(text(gui, row), "PRESS ANYTHING");
        tap(cfg, input);
        assert_eq!(text(gui, row), string_util::to_upper(&input.string()));
    }
}

const XBOX_360: &str = "\t<inputConfig type=\"joystick\" deviceName=\"Xbox 360 Controller\" vendorId=\"1118\" productId=\"654\" deviceGUID=\"030003f05e0400008e02000014010000\">
\t\t<input name=\"a\" type=\"button\" id=\"0\" value=\"1\" />
\t\t<input name=\"b\" type=\"button\" id=\"1\" value=\"1\" />
\t\t<input name=\"down\" type=\"hat\" id=\"0\" value=\"4\" />
\t\t<input name=\"hotkeyenable\" type=\"button\" id=\"8\" value=\"1\" />
\t\t<input name=\"left\" type=\"hat\" id=\"0\" value=\"8\" />
\t\t<input name=\"leftanalogdown\" type=\"axis\" id=\"1\" value=\"1\" />
\t\t<input name=\"leftanalogleft\" type=\"axis\" id=\"0\" value=\"-1\" />
\t\t<input name=\"leftanalogright\" type=\"axis\" id=\"0\" value=\"1\" />
\t\t<input name=\"leftanalogup\" type=\"axis\" id=\"1\" value=\"-1\" />
\t\t<input name=\"leftshoulder\" type=\"button\" id=\"4\" value=\"1\" />
\t\t<input name=\"leftthumb\" type=\"button\" id=\"9\" value=\"1\" />
\t\t<input name=\"lefttrigger\" type=\"axis\" id=\"2\" value=\"1\" />
\t\t<input name=\"right\" type=\"hat\" id=\"0\" value=\"2\" />
\t\t<input name=\"rightanalogdown\" type=\"axis\" id=\"4\" value=\"1\" />
\t\t<input name=\"rightanalogleft\" type=\"axis\" id=\"3\" value=\"-1\" />
\t\t<input name=\"rightanalogright\" type=\"axis\" id=\"3\" value=\"1\" />
\t\t<input name=\"rightanalogup\" type=\"axis\" id=\"4\" value=\"-1\" />
\t\t<input name=\"rightshoulder\" type=\"button\" id=\"5\" value=\"1\" />
\t\t<input name=\"rightthumb\" type=\"button\" id=\"10\" value=\"1\" />
\t\t<input name=\"righttrigger\" type=\"axis\" id=\"5\" value=\"1\" />
\t\t<input name=\"select\" type=\"button\" id=\"6\" value=\"1\" />
\t\t<input name=\"start\" type=\"button\" id=\"7\" value=\"1\" />
\t\t<input name=\"up\" type=\"hat\" id=\"0\" value=\"1\" />
\t\t<input name=\"x\" type=\"button\" id=\"2\" value=\"1\" />
\t\t<input name=\"y\" type=\"button\" id=\"3\" value=\"1\" />
\t</inputConfig>
";

/// `es_input.cfg` holding only `entry`.
fn file_with(entry: &str) -> String {
    format!("<?xml version=\"1.0\"?>\n<inputList>\n{entry}</inputList>\n")
}

#[test]
fn full_mapping_flow_writes_es_input_cfg() {
    let _lock = test_util::settings_lock();
    let _dir = setup(None, vec![xbox(0)]);
    let target = input_manager::get_input_config_by_device(0).unwrap();
    // reconfiguring everything starts from scratch
    target.map_input("a", Input::new(0, InputType::Button, 3, 1, true));
    let log = Log::default();
    let gui = push(&target, true, &log);
    assert!(!target.is_configured());

    // the first row waits for an input; "hold to skip" is hidden on the
    // d-pad rows
    assert_eq!(text(&gui, 0), "PRESS ANYTHING");
    assert_eq!(text(&gui, 1), "-NOT DEFINED-");
    assert_eq!(subtitle_opacity(&gui), 0);

    // an input already mapped to another row is refused
    tap(&target, hat_input(hat::UP));
    assert_eq!(cursor(&gui), 1);
    tap(&target, hat_input(hat::UP));
    assert_eq!(text(&gui, 1), "ALREADY TAKEN");
    assert_eq!(cursor(&gui), 1);
    // a release without a press, or of another input, does nothing
    window::input(&target, button(3, 0));
    assert_eq!(text(&gui, 1), "ALREADY TAKEN");
    window::input(&target, button(3, 1));
    window::input(&target, button(2, 0));
    window::input(&target, button(2, 1)); // ignored: already holding
    window::input(&target, button(3, 0));
    assert_eq!(text(&gui, 1), "BUTTON 3");
    assert_eq!(cursor(&gui), 2);
    // start over: the hat is free again once "down" is remapped below
    target.clear();

    // inputs from other devices are ignored
    let keyboard = input_manager::get_input_config_by_device(DEVICE_KEYBOARD).unwrap();
    tap(
        &keyboard,
        Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_RETURN, 1, false),
    );
    assert_eq!(cursor(&gui), 2);
    drop(gui);
    clear_stack();

    let gui = push(&target, true, &log);
    map_xbox(&target, &gui);
    // "hold to skip" shows on skippable rows
    assert_eq!(subtitle_opacity(&gui), 255);

    // past the last row: configuration is over, the OK button is selected
    assert_eq!(cursor(&gui), 24);
    assert_eq!(gui.borrow().grid().borrow().cursor(), Vec2i::new(0, 6));
    assert!(log.borrow().is_empty());

    // OK: saved, then the callback, then `delete this`
    tap(&target, button(0, 1));
    assert_eq!(*log.borrow(), ["ok stack=1"]);
    assert_eq!(window::get_gui_stack_size(), 0);
    assert_eq!(config_file(), file_with(XBOX_360));

    drop(input_manager::deinit());
}

#[test]
fn hold_to_skip() {
    let _lock = test_util::settings_lock();
    let _dir = setup(None, vec![xbox(0)]);
    let target = input_manager::get_input_config_by_device(0).unwrap();
    let log = Log::default();
    let gui = push(&target, true, &log);

    // a d-pad row can't be skipped: holding maps the input on release
    window::input(&target, hat_input(hat::UP));
    window::update(5000);
    assert_eq!(text(&gui, 0), "PRESS ANYTHING");
    window::input(&target, hat_input(0));
    assert_eq!(text(&gui, 0), "HAT 0 UP");
    for v in [hat::DOWN, hat::LEFT, hat::RIGHT] {
        tap(&target, hat_input(v));
    }

    // "Start" is skippable: one second of holding skips it
    assert_eq!(cursor(&gui), 4);
    target.map_input("start", Input::new(0, InputType::Button, 7, 1, true));
    window::input(&target, button(7, 1));
    window::update(500);
    // ES quirk: the "HOLD FOR nS TO SKIP" countdown never shows
    assert_eq!(text(&gui, 4), "PRESS ANYTHING");
    window::update(499);
    assert_eq!(cursor(&gui), 4);
    window::update(1);
    assert_eq!(text(&gui, 4), "-NOT DEFINED-");
    assert_eq!(cursor(&gui), 5);
    assert_eq!(text(&gui, 5), "PRESS ANYTHING");
    // the skipped row is unmapped
    assert_eq!(target.get_input_by_name("start"), None);
    // releasing the skipping button does nothing more
    window::input(&target, button(7, 0));
    assert_eq!(text(&gui, 5), "PRESS ANYTHING");

    clear_stack();
    drop(input_manager::deinit());
}

/// A pad already mapped except for the hotkey.
const XBOX_NO_HOTKEY: &str = "\t<inputConfig type=\"joystick\" deviceName=\"Xbox 360 Controller\" deviceGUID=\"030003f05e0400008e02000014010000\">
\t\t<input name=\"a\" type=\"button\" id=\"0\" value=\"1\" />
\t\t<input name=\"b\" type=\"button\" id=\"1\" value=\"1\" />
\t\t<input name=\"down\" type=\"hat\" id=\"0\" value=\"4\" />
\t\t<input name=\"select\" type=\"button\" id=\"6\" value=\"1\" />
\t\t<input name=\"up\" type=\"hat\" id=\"0\" value=\"1\" />
\t</inputConfig>
";

/// Scrolls past the last row to the OK button and presses it.
fn press_ok(target: &InputConfig, gui: &GuiRef) {
    for _ in 0..25 {
        tap(target, hat_input(hat::DOWN));
    }
    assert_eq!(cursor(gui), 24);
    assert_eq!(gui.borrow().grid().borrow().cursor(), Vec2i::new(0, 6));
    tap(target, button(0, 1));
}

#[test]
fn missing_hotkey_asks_to_use_select() {
    let _lock = test_util::settings_lock();
    let _dir = setup(Some(&file_with(XBOX_NO_HOTKEY)), vec![xbox(0)]);
    let target = input_manager::get_input_config_by_device(0).unwrap();
    let log = Log::default();

    // YES: the hotkey is Select
    let gui = push(&target, false, &log);
    // not reconfiguring: the rows don't show the current mapping
    assert_eq!(text(&gui, 0), "-NOT DEFINED-");
    press_ok(&target, &gui);
    assert_eq!(window::get_gui_stack_size(), 2);
    assert!(log.borrow().is_empty());
    // the message box's YES is selected
    tap(&target, button(0, 1));
    assert_eq!(*log.borrow(), ["ok stack=1"]);
    assert_eq!(window::get_gui_stack_size(), 0);
    let file = config_file();
    assert!(
        file.contains("<input name=\"hotkeyenable\" type=\"button\" id=\"6\" value=\"1\" />"),
        "{file}"
    );

    // NO (B is the message box's accelerator): a keyboard key 0
    std::fs::write(input_manager::get_config_path(), file_with(XBOX_NO_HOTKEY)).unwrap();
    target.unmap_input("hotkeyenable");
    log.borrow_mut().clear();
    let gui = push(&target, false, &log);
    press_ok(&target, &gui);
    tap(&target, button(1, 1));
    assert_eq!(*log.borrow(), ["ok stack=1"]);
    let file = config_file();
    assert!(
        file.contains("<input name=\"hotkeyenable\" type=\"key\" id=\"0\" value=\"1\" />"),
        "{file}"
    );

    // ES quirk: YES without a Select mapping maps an invalid input, which
    // is not saved
    target.unmap_input("hotkeyenable");
    target.unmap_input("select");
    let gui = push(&target, false, &log);
    press_ok(&target, &gui);
    tap(&target, button(0, 1));
    assert!(!config_file().contains("hotkeyenable"));
    assert_eq!(target.get_input_by_name("hotkeyenable"), None);

    // a hotkey already set: OK saves at once
    target.map_input("hotkeyenable", Input::new(0, InputType::Button, 8, 1, true));
    log.borrow_mut().clear();
    let gui = push(&target, false, &log);
    press_ok(&target, &gui);
    assert_eq!(*log.borrow(), ["ok stack=1"]);
    assert_eq!(window::get_gui_stack_size(), 0);

    drop(input_manager::deinit());
}

#[test]
fn single_row_reconfiguration() {
    let _lock = test_util::settings_lock();
    let _dir = setup(Some(&file_with(XBOX_NO_HOTKEY)), vec![xbox(0)]);
    let target = input_manager::get_input_config_by_device(0).unwrap();
    let log = Log::default();
    let gui = push(&target, false, &log);

    // not configuring: only A starts; other inputs scroll the list
    tap(&target, button(1, 1));
    assert_eq!(text(&gui, 0), "-NOT DEFINED-");
    tap(&target, button(0, 1));
    assert_eq!(text(&gui, 0), "PRESS ANYTHING");
    // the input mapped to this row is accepted again
    tap(&target, hat_input(hat::UP));
    assert_eq!(text(&gui, 0), "HAT 0 UP");
    // one row only: the cursor stays, configuration stops
    assert_eq!(cursor(&gui), 0);
    tap(&target, hat_input(hat::DOWN));
    assert_eq!(cursor(&gui), 1);
    assert_eq!(text(&gui, 1), "-NOT DEFINED-");

    // an input mapped to another row is refused, until a free one
    tap(&target, button(0, 1));
    tap(&target, button(1, 1));
    assert_eq!(text(&gui, 1), "ALREADY TAKEN");
    tap(&target, button(9, 1));
    assert_eq!(text(&gui, 1), "BUTTON 9");
    assert_eq!(
        target.get_input_by_name("down"),
        Some(Input::new(0, InputType::Button, 9, 1, true))
    );

    // the hotkey row accepts an input mapped elsewhere ("down" is now
    // button 9)
    for _ in 0..23 {
        tap(&target, button(9, 1));
    }
    assert_eq!(cursor(&gui), 24);
    tap(&target, button(0, 1));
    tap(&target, button(6, 1));
    assert_eq!(text(&gui, 24), "BUTTON 6");
    assert_eq!(
        target.get_input_by_name("hotkeyenable"),
        Some(Input::new(0, InputType::Button, 6, 1, true))
    );

    clear_stack();
    drop(input_manager::deinit());
}

#[test]
fn holding_a_direction_scrolls_the_list() {
    let _lock = test_util::settings_lock();
    let _dir = setup(Some(&file_with(XBOX_NO_HOTKEY)), vec![xbox(0)]);
    let target = input_manager::get_input_config_by_device(0).unwrap();
    let log = Log::default();
    let gui = push(&target, false, &log);

    // ES bug fixed: the list scrolls while a direction is held
    window::input(&target, hat_input(hat::DOWN));
    assert_eq!(cursor(&gui), 1);
    for _ in 0..10 {
        window::update(100);
    }
    let held = cursor(&gui);
    assert!(held > 2, "cursor {held}");
    window::input(&target, hat_input(hat::CENTERED));
    window::update(1000);
    assert_eq!(cursor(&gui), held);

    // a row starting to configure stops the scrolling
    window::input(&target, hat_input(hat::DOWN));
    let start = cursor(&gui);
    tap(&target, button(0, 1));
    window::update(1000);
    assert_eq!(cursor(&gui), start);
    assert_eq!(text(&gui, start as usize), "PRESS ANYTHING");

    clear_stack();
    drop(input_manager::deinit());
}

#[cfg(target_os = "linux")]
#[test]
fn trigger_filters() {
    let _lock = test_util::settings_lock();
    let _dir = setup(
        None,
        vec![pad(0, "Sony PLAYSTATION(R)3 Controller", "ps3"), xbox(1)],
    );
    let ps3 = input_manager::get_input_config_by_device(0).unwrap();
    let log = Log::default();
    let gui = push(&ps3, true, &log);

    // a PlayStation pad with 6 axes: its digital triggers (buttons 6 and
    // 7) are dropped, and drop a held input
    window::input(&ps3, button(0, 1));
    tap(&ps3, button(6, 1));
    window::input(&ps3, button(0, 0));
    assert_eq!(text(&gui, 0), "PRESS ANYTHING");
    for v in [hat::UP, hat::DOWN, hat::LEFT, hat::RIGHT] {
        tap(&ps3, hat_input(v));
    }
    for b in [9, 8, 0, 1, 2, 3, 4, 5] {
        tap(&ps3, Input::new(0, InputType::Button, b, 1, false));
    }
    assert_eq!(cursor(&gui), 12);

    // trigger rows ignore the negative pole of axes 2 and 5
    tap(&ps3, axis(2, -1));
    assert_eq!(text(&gui, 12), "PRESS ANYTHING");
    tap(&ps3, axis(2, 1));
    assert_eq!(text(&gui, 12), "AXIS 2+");
    tap(&ps3, axis(5, 1));
    assert_eq!(text(&gui, 13), "AXIS 5+");
    tap(&ps3, button(10, 1));
    tap(&ps3, button(11, 1));

    // after a trigger, the next axis 2 / 5 event of another row is dropped
    // once
    assert_eq!(cursor(&gui), 16);
    window::input(&ps3, axis(5, -1));
    window::input(&ps3, axis(5, 0));
    assert_eq!(text(&gui, 16), "PRESS ANYTHING");
    tap(&ps3, axis(1, -1));
    assert_eq!(text(&gui, 16), "AXIS 1-");
    clear_stack();

    // another pad keeps its digital triggers
    let xbox = input_manager::get_input_config_by_device(1).unwrap();
    let gui = push(&xbox, true, &log);
    tap(&xbox, Input::new(1, InputType::Button, 6, 1, false));
    assert_eq!(text(&gui, 0), "BUTTON 6");

    clear_stack();
    drop(input_manager::deinit());
}

#[cfg(target_os = "linux")]
#[test]
fn trigger_filters_ignore_the_guid_crc() {
    let _lock = test_util::settings_lock();
    // ES bug fixed: the GUIDs of ES's list, as SDL 2.26 (BigBen, with a
    // name CRC) and SDL 2.0 (Anbernic, without) report them
    let _dir = setup(
        None,
        vec![
            pad(
                0,
                "Bigben Interactive Bigben Game Pad",
                "0300a1b26b1400000209000011010000",
            ),
            pad(1, "Gamepad", "03000000020500000913000010010000"),
        ],
    );
    let log = Log::default();
    let bigben = input_manager::get_input_config_by_device(0).unwrap();
    let gui = push(&bigben, true, &log);
    tap(&bigben, button(6, 1));
    assert_eq!(text(&gui, 0), "PRESS ANYTHING");
    clear_stack();

    let anbernic = input_manager::get_input_config_by_device(1).unwrap();
    let gui = push(&anbernic, true, &log);
    tap(&anbernic, Input::new(1, InputType::Button, 8, 1, false));
    assert_eq!(text(&gui, 0), "PRESS ANYTHING");
    tap(&anbernic, Input::new(1, InputType::Button, 6, 1, false));
    assert_eq!(text(&gui, 0), "BUTTON 6");

    clear_stack();
    drop(input_manager::deinit());
}

#[test]
fn layout_and_titles() {
    let _lock = test_util::settings_lock();
    let _dir = setup(None, vec![xbox(0), xbox(3)]);
    let log = Log::default();

    let titles = [
        (DEVICE_KEYBOARD, "KEYBOARD"),
        (DEVICE_CEC, "CEC"),
        (0, "GAMEPAD 1"),
        (3, "GAMEPAD 4"),
    ];
    for (device, title) in titles {
        let target = input_manager::get_input_config_by_device(device).unwrap();
        let gui = GuiInputConfig::new(target, false, None);
        assert_eq!(gui.subtitle1.borrow().text(), title);
    }

    let target = input_manager::get_input_config_by_device(0).unwrap();
    let gui = push(&target, false, &log);
    let g = gui.borrow();
    assert_eq!(g.get_size(), Vec2::new(768.0, 540.0));
    assert_eq!(g.get_position(), Vec3::new(256.0, 90.0, 0.0));
    assert_eq!(g.list().borrow().size(), 25);
    let row_h = g.list().borrow().get_row_height(0);
    let grid = g.grid().borrow();
    assert!((grid.get_row_height(5) - (row_h * 5.0 + 2.0)).abs() < 1e-3);
    assert!((grid.get_row_height(1) - font_height(&g.title) * 0.75).abs() < 1e-3);
    assert!((grid.get_row_height(6) - g.button_grid.borrow().get_size().y).abs() < 1e-3);
    // the list has the focus; no help prompts of its own
    assert_eq!(grid.cursor(), Vec2i::new(0, 5));
    drop(grid);
    drop(g);
    assert!(gui.borrow_mut().get_help_prompts().is_empty());
    // the busy animation is sized but never drawn
    assert_eq!(gui.borrow().busy_anim.get_size(), Vec2::new(768.0, 540.0));
    assert_eq!(gui.borrow().base().get_child_count(), 2);

    // keyboard: arrows move the list when not configuring
    let keyboard = input_manager::get_input_config_by_device(DEVICE_KEYBOARD).unwrap();
    keyboard.map_input(
        "down",
        Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_DOWN, 1, true),
    );
    clear_stack();
    let gui = push(&keyboard, false, &log);
    tap(
        &keyboard,
        Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_DOWN, 1, false),
    );
    assert_eq!(cursor(&gui), 1);

    clear_stack();
    drop(input_manager::deinit());
}

#[test]
fn ok_in_mister_mode_also_writes_main_s_mapping() {
    use crate::app::guis::gui_loading::GuiLoading;
    use crate::app::mister::system::input_map::MainMap;
    use crate::app::mister::system::input_map::convert::system_map_from_es;
    use crate::core::input_manager::mister_map;
    type Loading = GuiLoading<std::io::Result<mister_map::Saved>>;
    let _lock = test_util::settings_lock();
    let _dir = setup(Some(&file_with(XBOX_360)), vec![xbox(0)]);
    let tree = mister_map::test_tree(None);
    let target = input_manager::get_input_config_by_device(0).unwrap();
    let log = Log::default();

    let gui = push(&target, false, &log);
    press_ok(&target, &gui);
    window::flush_deferred();
    // ES's file is saved at once; Main's mapping behind the busy popup
    assert_eq!(config_file(), file_with(XBOX_360));
    let top_is_loading =
        || window::peek_gui().is_some_and(|top| top.borrow().as_any().is::<Loading>());
    assert!(top_is_loading());
    assert!(log.borrow().is_empty());
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            if !top_is_loading() {
                return true;
            }
            window::update(16);
            window::flush_deferred();
            false
        }),
        "saving hangs"
    );
    // written, the callback ran, then the message box replaced the screen
    assert_eq!(*log.borrow(), ["ok stack=1"]);
    assert_eq!(window::get_gui_stack_size(), 1);
    let file = tree
        .path()
        .join("media/fat/config/inputs/input_045e_028e_v3.map");
    let written = MainMap::from_bytes(&std::fs::read(&file).unwrap()).unwrap();
    let expected = system_map_from_es(&target, &mister_map::xbox360_caps(), None);
    assert_eq!(written, expected.map);
    clear_stack();
    mister_map::set_test_env(None);

    // outside MiSTer mode: ES's behavior
    std::fs::remove_file(&file).unwrap();
    log.borrow_mut().clear();
    let gui = push(&target, false, &log);
    press_ok(&target, &gui);
    assert_eq!(*log.borrow(), ["ok stack=1"]);
    assert_eq!(window::get_gui_stack_size(), 0);
    assert!(!file.exists());

    drop(input_manager::deinit());
}

#[test]
fn main_mapping_message_lists_the_osd_button_and_ignored_inputs() {
    use crate::app::mister::system::input_map::convert::{
        Conversion, OsdChoice, SkipReason, Skipped,
    };
    use crate::app::mister::system::input_map::{MainMap, slot};
    use crate::core::input_manager::mister_map::Saved;

    let saved = |osd, skipped: Vec<Skipped>, map: &MainMap| Saved {
        path: "/media/fat/config/inputs/input_045e_028e_v3.map".into(),
        conversion: Conversion {
            map: *map,
            skipped,
            osd,
        },
    };
    let skip = |name, reason| Skipped { name, reason };
    let mut map = MainMap::main_default();
    assert_eq!(
        main_mapping_saved_text(&saved(
            OsdChoice::Hotkey,
            vec![
                skip("lefttrigger", SkipReason::NoSlot),
                skip("righttrigger", SkipReason::NoSlot),
                skip("x", SkipReason::AlreadyMapped),
                // ES's "no hotkey" marker is not reported
                skip("hotkeyenable", SkipReason::NotJoystick),
            ],
            &map
        )),
        "CONTROLLER MAPPING ALSO SAVED FOR MISTER CORES.\n\
         OSD MENU: HOTKEY ENABLE\n\
         IGNORED (NOT IN MISTER'S MAPPING): LEFT TRIGGER, RIGHT TRIGGER\n\
         IGNORED (SAME INPUT AS ANOTHER BUTTON): BUTTON X / NORTH"
    );

    // the combo is with Start, or Select when the hotkey is Start
    map.0[slot::OSD_COMBO] = map.0[slot::START];
    let text = main_mapping_saved_text(&saved(OsdChoice::HotkeyCombo, vec![], &map));
    assert!(text.ends_with("OSD MENU: HOTKEY ENABLE + START"), "{text}");
    map.0[slot::OSD_COMBO] = map.0[slot::SELECT];
    let text = main_mapping_saved_text(&saved(OsdChoice::HotkeyCombo, vec![], &map));
    assert!(text.ends_with("OSD MENU: HOTKEY ENABLE + SELECT"), "{text}");
    for (osd, label) in [
        (OsdChoice::Kept, "UNCHANGED"),
        (OsdChoice::Guide, "GUIDE BUTTON"),
        (OsdChoice::SelectStart, "SELECT + START"),
    ] {
        let text = main_mapping_saved_text(&saved(osd, vec![], &map));
        assert!(text.ends_with(label), "{text}");
    }
}

#[test]
fn rows_a_device_lacks_may_be_skipped() {
    let _lock = crate::core::test_lock::lock();
    // ES's list for keyboards
    assert_eq!(
        skippable_rows(DEVICE_KEYBOARD, 120, 0, 0),
        GUI_INPUT_CONFIG_LIST.each_ref().map(|e| e.skippable)
    );
    // a pad with a hat: ES's list
    let xbox = skippable_rows(0, 11, 1, 6);
    assert_eq!(xbox, GUI_INPUT_CONFIG_LIST.each_ref().map(|e| e.skippable));
    // no hat: the d-pad may be skipped (directions on the stick)
    let no_hat = skippable_rows(0, 11, 0, 2);
    assert!(no_hat[..4].iter().all(|&s| s) && !no_hat[ROW_A]);
    // one button, or five buttons and nothing else: A may be skipped
    assert!(skippable_rows(0, 1, 1, 2)[ROW_A]);
    assert!(skippable_rows(0, 5, 0, 0)[ROW_A]);
    assert!(!skippable_rows(0, 5, 1, 0)[ROW_A]);
    assert_eq!(GUI_INPUT_CONFIG_LIST[ROW_A].name, "A");

    // Batocera installation: B (south, its confirm button) first, never
    // skipped; the rule is A's
    crate::core::installation::set_batocera_for_test(true);
    assert_eq!((entry(ROW_A).name, entry(ROW_A + 1).name), ("B", "A"));
    assert_eq!(entry(ROW_A + 2).name, "X");
    let rows = skippable_rows(0, 11, 1, 6);
    assert!(!rows[ROW_A] && !rows[ROW_A + 1]);
    let one_button = skippable_rows(0, 1, 1, 2);
    assert!(!one_button[ROW_A] && one_button[ROW_A + 1]);
    assert!(!skippable_rows(DEVICE_KEYBOARD, 120, 0, 0)[ROW_A]);
}

#[test]
fn a_pad_without_hat_skips_the_d_pad_and_triggers_map_to_their_axis() {
    let _lock = test_util::settings_lock();
    let mut no_hat = pad(0, "Stick only", "0300000011110000222200000000000");
    no_hat.num_hats = 0;
    let _dir = setup(None, vec![no_hat]);
    let target = input_manager::get_input_config_by_device(0).unwrap();
    let log = Log::default();
    let gui = push(&target, true, &log);

    // the d-pad: holding skips it
    assert_eq!(subtitle_opacity(&gui), 255);
    for row in 0..4 {
        window::input(&target, button(9, 1));
        window::update(1000);
        assert_eq!(text(&gui, row), "-NOT DEFINED-");
        window::input(&target, button(9, 0));
    }
    assert_eq!(cursor(&gui), 4);

    // Start: a trigger reporting a button and an axis takes the axis
    window::input(&target, button(8, 1));
    window::input(&target, axis(2, 1));
    window::input(&target, axis(2, 0));
    window::input(&target, button(8, 0));
    assert_eq!(text(&gui, 4), "AXIS 2+");
    assert_eq!(
        target.get_input_by_name("start").map(|i| (i.r#type, i.id)),
        Some((InputType::Axis, 2))
    );

    // Select: a single axis event with the button keeps the button
    window::input(&target, button(6, 1));
    window::input(&target, axis(3, 1));
    window::input(&target, button(6, 0));
    assert_eq!(
        target.get_input_by_name("select").map(|i| (i.r#type, i.id)),
        Some((InputType::Button, 6))
    );

    clear_stack();
    drop(input_manager::deinit());
}

/// MiSTerStation: the mouse's cancel button (a gun's second button) leaves
/// the screen without saving and gives back the mappings that
/// reconfiguring everything cleared, so a user left with only a gun is not
/// trapped; the gun's own buttons configure nothing.
#[test]
fn the_mouse_cancel_button_leaves_and_restores_the_mappings() {
    let _lock = test_util::settings_lock();
    let _dir = setup(Some(&file_with(XBOX_360)), vec![xbox(0)]);
    let target = input_manager::get_input_config_by_device(0).unwrap();
    assert!(target.is_configured());
    let before = target.snapshot();

    let _gui = push(&target, true, &Log::default());
    // reconfiguring everything cleared the mappings
    assert!(!target.is_configured());

    // the gun's Start, Select and d-pad go nowhere
    let gun = input_manager::get_input_config_by_device(DEVICE_GUN).unwrap();
    let gun_button = |id, value| Input::new(DEVICE_GUN, InputType::Button, id, value, true);
    window::input(&gun, gun_button(0x112, 1));
    window::input(&gun, gun_button(0x112, 0));
    assert_eq!(window::get_gui_stack_size(), 1);
    assert!(!target.is_configured());

    // the mouse's left button (the gun's trigger) does not leave
    let mouse = input_manager::get_input_config_by_device(DEVICE_MOUSE).unwrap();
    let mouse_button = |id, value| Input::new(DEVICE_MOUSE, InputType::Button, id, value, false);
    window::input(&mouse, mouse_button(1, 1));
    window::input(&mouse, mouse_button(1, 0));
    assert_eq!(window::get_gui_stack_size(), 1);

    // the cancel button (right button, the gun's second button) does
    window::input(&mouse, mouse_button(3, 1));
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), 0);
    assert_eq!(target.snapshot(), before);
    // nothing was written
    assert_eq!(config_file(), file_with(XBOX_360));

    drop(input_manager::deinit());
}
