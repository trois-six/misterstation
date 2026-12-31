//! Tests of the light guns: event decoding, drawing geometry, the scan of
//! a fake sysfs / udev tree, and the ES inputs a gun produces.

use std::cell::RefCell;

use super::*;
use crate::core::backend::{Event, EventSource, JoystickId, JoystickInfo};
use crate::core::gui_component::{self, GuiComponentBase};
use crate::core::help_style::HelpStyle;
use crate::core::input_config::InputConfig;
use crate::core::input_manager::sysfs;
use crate::test_support::TempHome;

fn key(code: u16, value: i32) -> RawEvent {
    RawEvent {
        kind: EV_KEY,
        code,
        value,
    }
}

fn abs(code: u16, value: i32) -> RawEvent {
    RawEvent {
        kind: EV_ABS,
        code,
        value,
    }
}

fn gun(index: usize) -> Gun {
    Gun {
        index,
        name: "Sinden".to_owned(),
        color: 0,
        syspath: String::new(),
        devnode: format!("/dev/input/event{index}"),
        need_borders: true,
        data: GunData::default(),
        inputs: vec![GunInput {
            devnode: format!("/dev/input/event{index}"),
            x_range: AxisRange {
                minimum: 0,
                maximum: 1000,
            },
            y_range: AxisRange {
                minimum: -500,
                maximum: 500,
            },
        }],
        joy_held: 0,
        last_tick: None,
        is_calibrating: false,
    }
}

#[test]
fn events_update_buttons_position_and_calibration() {
    let mut g = gun(0);
    let t0 = Instant::now();
    assert!(g.is_last_tick_elapsed(t0));
    let c = g.apply(
        &[
            abs(ABS_X, 250),
            abs(ABS_Y, 0),
            key(BTN_LEFT, 1),
            key(BTN_MIDDLE, 1),
            key(BTN_5, 1),
            key(BTN_1, 1),
            RawEvent {
                kind: 0,
                code: 0,
                value: 0,
            },
        ],
        t0,
    );
    assert_eq!(c, None);
    assert_eq!((g.data.x, g.data.y), (0.25, 0.5));
    assert!(g.data.l_button && g.data.start && g.data.dpad_up && g.data.select);
    assert!(!g.data.r_button && !g.data.dpad_down);
    assert!(!g.is_last_tick_elapsed(t0 + Duration::from_secs(5)));
    assert!(g.is_last_tick_elapsed(t0 + Duration::from_millis(5001)));

    // calibration keeps the crosshair
    assert_eq!(g.apply(&[key(KEY_CONFIG, 1)], t0), Some(Calibration::Start));
    assert!(!g.is_last_tick_elapsed(t0 + Duration::from_secs(60)));
    assert_eq!(g.apply(&[key(KEY_CONFIG, 0)], t0), Some(Calibration::Stop));
    assert!(g.is_last_tick_elapsed(t0 + Duration::from_secs(60)));
}

#[test]
fn sinden_border_geometry() {
    let (rects, margin) = sinden_border_rects(1280, 720, &BorderSettings::default());
    // medium: no outer border, a 2% white inner border
    assert_eq!(margin, (26, 26));
    assert_eq!(rects[4], (0.0, 0.0, 1280.0, 26.0, 0xFFFFFFFF));
    assert_eq!(rects[5], (1254.0, 0.0, 26.0, 720.0, 0xFFFFFFFF));
    assert_eq!(rects[0].2 * rects[0].3, 0.0);

    let big = BorderSettings {
        size: "big".to_owned(),
        color: "red".to_owned(),
        ratio: "4:3".to_owned(),
    };
    let (rects, margin) = sinden_border_rects(1280, 720, &big);
    // 4:3 inside 16:9: 960 wide from x = 160; outer 13 black, inner 26 red
    assert_eq!(margin, (160 + 13 + 26, 39));
    assert_eq!(rects[0], (160.0, 0.0, 960.0, 13.0, 0x000000FF));
    assert_eq!(rects[4], (173.0, 13.0, 934.0, 26.0, 0xFF0000FF));
    let (_, thin) = sinden_border_rects(
        1280,
        720,
        &BorderSettings {
            size: "thin".to_owned(),
            ..BorderSettings::default()
        },
    );
    assert_eq!(thin, (13, 13));
}

#[test]
fn border_modes() {
    assert!(borders_shown(true, ""));
    assert!(borders_shown(true, "normal"));
    assert!(!borders_shown(true, "hidden"));
    assert!(!borders_shown(true, "gameonly"));
    assert!(!borders_shown(false, ""));
    assert!(borders_shown(false, "force"));
}

#[test]
fn crosshair_colors() {
    assert_eq!(aim_color(0, 1, 0, false), 0xFFFF_FFFF);
    assert_eq!(aim_color(1, 2, 0, false), 0xFFFF_00FF);
    assert_eq!(aim_color(7, 2, 0, false), 0xFFFF_00FF);
    // the gun's own color, white all the same when it is alone
    assert_eq!(aim_color(1, 2, 0xFF00_00FF, false), 0xFF00_00FF);
    assert_eq!(aim_color(0, 1, 0xFF00_00FF, false), 0xFFFF_FFFF);
    // pressed: mixed with the color three places further
    assert_ne!(aim_color(0, 2, 0, true), aim_color(0, 2, 0, false));
}

/// An event source without devices.
struct NoDevices;

impl EventSource for NoDevices {
    fn poll_event(&mut self) -> Option<Event> {
        None
    }
    fn wait_event_timeout(&mut self, _timeout_ms: i32) -> Option<Event> {
        None
    }
    fn num_joysticks(&mut self) -> i32 {
        0
    }
    fn open_joystick(&mut self, _device_index: i32) -> Option<JoystickInfo> {
        None
    }
    fn close_joystick(&mut self, _id: JoystickId) {}
    fn joystick_axis(&mut self, _id: JoystickId, _axis: i32) -> i16 {
        0
    }
    fn mod_state(&mut self) -> u16 {
        0
    }
    fn set_text_input(&mut self, _enabled: bool) {}
}

/// Opens every gun as an idle `eventfd`, X and Y from 0 to 100 at 50.
fn fake_open(devnode: &str) -> Option<OpenedGun> {
    let fd = crate::core::sys::EventFd::new().unwrap();
    let range = AxisRange {
        minimum: 0,
        maximum: 100,
    };
    Some(OpenedGun {
        fd: OwnedFd::from(fd),
        name: format!("Gun {devnode}"),
        x_range: range,
        y_range: range,
        x: 50,
        y: 50,
    })
}

/// A GUI recording the inputs it receives.
struct Recorder {
    base: GuiComponentBase,
    log: Rc<RefCell<Vec<String>>>,
}

impl GuiComponent for Recorder {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.log.borrow_mut().push(format!(
            "{} {}={}",
            input.string(),
            input.value,
            config.get_mapped_to(input).join(",")
        ));
        true
    }
    fn get_help_style(&mut self) -> HelpStyle {
        HelpStyle {
            position: Vec2::new(0.0, 0.0),
            origin: Vec2::new(0.0, 0.0),
            icon_color: 0,
            text_color: 0,
            font: None,
            glow_color: 0,
            glow_size: 0,
            glow_offset: Vec2::new(0.0, 0.0),
            icon_map: Vec::new(),
        }
    }
}

fn toasts() -> Vec<String> {
    window::take_posted()
        .map(|p| p.messages.into_iter().map(|(m, _)| m).collect())
        .unwrap_or_default()
}

#[test]
fn guns_are_found_in_udev_s_database_and_send_inputs() {
    let _home = TempHome::new();
    let tree = tempfile::tempdir().unwrap();
    sysfs::fake::add_event(
        tree.path(),
        2,
        false,
        "usb1/1-1",
        "E:ID_INPUT_JOYSTICK=1\n",
        None,
    );
    sysfs::fake::add_event(
        tree.path(),
        5,
        false,
        "usb1/1-2",
        "E:ID_INPUT_GUN=1\nE:ID_INPUT_GUN_NEED_BORDERS=1\n",
        None,
    );
    sysfs::set_test_root(Some(tree.path().to_path_buf()));
    set_test_opener(Some(fake_open));

    // the guns present at startup: no toast
    input_manager::init(Box::new(NoDevices));
    let _ = toasts();
    let list = guns();
    assert_eq!(list.len(), 1);
    assert_eq!(
        (
            list[0].index,
            list[0].devnode.as_str(),
            list[0].need_borders
        ),
        (0, "/dev/input/event5", true)
    );
    assert_eq!((list[0].data.x, list[0].data.y), (0.5, 0.5));
    assert!(has_sinden());
    assert!(with(|s| s.reader.is_some()));

    // a second gun, seen by the event source: a toast at the next event
    sysfs::fake::add_event(
        tree.path(),
        7,
        false,
        "usb1/1-3",
        "E:ID_INPUT_GUN=1\n",
        None,
    );
    request_rescan();
    assert_eq!(guns().len(), 1);
    input_manager::parse_event(&Event::Other);
    assert_eq!(toasts(), ["\u{F05B} Gun /dev/input/event7 connected"]);
    assert_eq!(guns().len(), 2);

    // its buttons are ES inputs
    let log = Rc::new(RefCell::new(Vec::new()));
    window::push_gui(gui_component::as_ref(&gui_component::make(Recorder {
        base: GuiComponentBase::new(),
        log: log.clone(),
    })));
    on_events(vec![(
        "/dev/input/event7".to_owned(),
        Some(vec![key(BTN_MIDDLE, 1), key(BTN_LEFT, 1), key(BTN_LEFT, 0)]),
    )]);
    assert_eq!(
        *log.borrow(),
        ["Button 274 1=start", "Button 1 1=a", "Button 1 0=a"]
    );

    // unplugged: read error, then the scan agrees
    on_events(vec![("/dev/input/event5".to_owned(), None)]);
    assert_eq!(toasts(), ["\u{F05B} Gun /dev/input/event5 disconnected"]);
    let list = guns();
    assert_eq!(
        (list.len(), list[0].index, list[0].devnode.as_str()),
        (1, 0, "/dev/input/event7")
    );
    assert!(!has_sinden());

    // calibration
    on_events(vec![(
        "/dev/input/event7".to_owned(),
        Some(vec![key(KEY_CONFIG, 1)]),
    )]);
    assert!(is_calibrating());
    set_gun_calibration_state(false);

    // game launch: everything closed
    drop(input_manager::deinit());
    assert!(guns().is_empty());
    assert!(with(|s| s.reader.is_none()));
    // no gun: no thread
    std::fs::remove_file(tree.path().join("run/udev/data/c13:71")).unwrap();
    std::fs::remove_file(tree.path().join("run/udev/data/c13:69")).unwrap();
    input_manager::init(Box::new(NoDevices));
    assert!(guns().is_empty());
    assert!(with(|s| s.reader.is_none()));
    drop(input_manager::deinit());

    set_test_opener(None);
    sysfs::set_test_root(None);
}

thread_local! {
    static SINDENS_ADDED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn count_sinden() {
    SINDENS_ADDED.with(|c| c.set(c.get() + 1));
}

#[test]
fn a_new_sinden_runs_the_hook_a_plain_gun_does_not() {
    let _home = TempHome::new();
    let tree = tempfile::tempdir().unwrap();
    sysfs::fake::add_event(
        tree.path(),
        3,
        false,
        "usb1/1-1",
        "E:ID_INPUT_GUN=1\n",
        None,
    );
    sysfs::set_test_root(Some(tree.path().to_path_buf()));
    set_test_opener(Some(fake_open));
    set_on_sinden_added(Some(count_sinden));
    SINDENS_ADDED.with(|c| c.set(0));

    // a plain gun at startup: no hook
    input_manager::init(Box::new(NoDevices));
    assert_eq!(guns().len(), 1);
    assert_eq!(SINDENS_ADDED.with(std::cell::Cell::get), 0);

    // a Sinden without udev's gun rules (MiSTer): found by its USB ids
    sysfs::fake::add_event(tree.path(), 4, false, "usb1/1-2", "E:ID_INPUT=1\n", None);
    sysfs::fake::set_input_ids(tree.path(), 4, 0x16c0, 0x0f01);
    sysfs::fake::set_abs_xy(tree.path(), 4, true);
    rescan();
    assert!(has_sinden());
    assert_eq!(SINDENS_ADDED.with(std::cell::Cell::get), 1);
    // still there at the next scan: not new
    rescan();
    assert_eq!(SINDENS_ADDED.with(std::cell::Cell::get), 1);

    // present at startup (return from a game): the hook runs again, the
    // offer itself remembers it was made
    drop(input_manager::deinit());
    input_manager::init(Box::new(NoDevices));
    assert_eq!(SINDENS_ADDED.with(std::cell::Cell::get), 2);
    drop(input_manager::deinit());

    set_on_sinden_added(None);
    set_test_opener(None);
    sysfs::set_test_root(None);
}

/// A raw Sinden's nodes on USB port `port` (no udev gun rules): `(N,
/// absolute X and Y)` for each `eventN`.
fn raw_sinden(root: &std::path::Path, port: &str, ids: (u16, u16), nodes: &[(u32, bool)]) {
    for &(n, abs_xy) in nodes {
        sysfs::fake::add_event(root, n, false, port, "E:ID_INPUT=1\n", None);
        sysfs::fake::set_input_ids(root, n, ids.0, ids.1);
        sysfs::fake::set_abs_xy(root, n, abs_xy);
    }
}

/// The USB ids of the guns Main_MiSTer sets up ([`main_guns`]).
fn main_ids() -> Vec<(u16, u16)> {
    main_guns().into_iter().map(|g| g.ids).collect()
}

/// A raw gun's node `eventN` on USB port `port`: its ids, name and
/// whether it has absolute X and Y axes.
fn raw_node(root: &std::path::Path, port: &str, n: u32, ids: (u16, u16), name: &str, abs: bool) {
    sysfs::fake::add_event(root, n, false, port, "E:ID_INPUT=1\n", None);
    sysfs::fake::set_input_ids(root, n, ids.0, ids.1);
    sysfs::fake::set_name(root, n, name);
    sysfs::fake::set_abs_xy(root, n, abs);
}

/// The guns by sysfs path, then as `global.lightgun1` to `4` name them;
/// their colors and names; the USB ports Main_MiSTer gets.
#[test]
fn guns_are_ordered_by_path_then_by_name() {
    let _home = TempHome::new();
    let tree = tempfile::tempdir().unwrap();
    let root = tree.path();
    // the nodes' numbers do not follow the ports
    raw_sinden(root, "usb1/1-3", (0x16c0, 0x0f02), &[(4, true)]);
    raw_sinden(root, "usb1/1-1", (0x16c0, 0x0f38), &[(9, true)]);
    raw_sinden(root, "usb1/1-2", (0x16c0, 0x0f01), &[(6, true)]);
    // the virtual gun of a device on the last port
    sysfs::fake::add_event(
        root,
        2,
        false,
        "virtual",
        "E:ID_INPUT_GUN=1\nE:ID_INPUT_GUN_COLOR=red\nE:VIRTUAL_SYSPATH=/zzz\n",
        None,
    );
    sysfs::set_test_root(Some(root.to_path_buf()));
    set_test_opener(Some(fake_open));
    input_manager::init(Box::new(NoDevices));
    let order = || {
        let guns = guns();
        assert!(guns.iter().enumerate().all(|(i, g)| g.index == i));
        guns.iter()
            .map(|g| g.devnode["/dev/input/event".len()..].parse().unwrap())
            .collect::<Vec<u32>>()
    };
    assert_eq!(order(), [9, 6, 4, 2]);
    assert_eq!(
        gun_names()[..3],
        [
            "Sinden lightgun BLACK",
            "Sinden lightgun BLUE",
            "Sinden lightgun RED"
        ]
    );
    assert_eq!(
        guns().iter().map(|g| g.color).collect::<Vec<_>>(),
        [0xFF00_0000, 0xFFFF_0000, 0xFF00_00FF, 0xFF00_00FF]
    );
    // no order chosen: Main gives the players
    assert!(ordered_gun_ports().is_empty());

    // red, then a gun not plugged (its place goes to the next), then blue
    system_conf::set(ORDER_KEYS[0], "Sinden lightgun RED");
    system_conf::set(ORDER_KEYS[1], "Sinden lightgun P2");
    system_conf::set(ORDER_KEYS[2], "Sinden lightgun BLUE");
    renumber_guns();
    assert_eq!(order(), [4, 6, 9, 2]);
    assert_eq!(ordered_gun_ports(), ["1-3", "1-2", "1-1"]);

    drop(input_manager::deinit());
    set_test_opener(None);
    sysfs::set_test_root(None);
}

#[test]
fn every_gun_of_batocera_and_main_is_one_gun_without_udev_s_rules() {
    use crate::core::input_manager::light_guns::{GunKind, MainQuirk};
    let _home = TempHome::new();
    let tree = tempfile::tempdir().unwrap();
    let root = tree.path();
    // a GunCon 2: one node (Main's ids)
    raw_node(
        root,
        "usb1/1-1",
        20,
        (0x0b9a, 0x016a),
        "Namco GunCon 2",
        true,
    );
    // an OpenFIRE: its gamepad node (first, with axes) never aims, its
    // mouse does
    let openfire = (0xf143, 0x1998);
    raw_node(root, "usb1/1-2", 5, openfire, "OpenFIRE FIRECon P1", true);
    raw_node(
        root,
        "usb1/1-2",
        6,
        openfire,
        "OpenFIRE FIRECon P1 Mouse",
        true,
    );
    raw_node(
        root,
        "usb1/1-2",
        7,
        openfire,
        "OpenFIRE FIRECon P1 Keyboard",
        false,
    );
    // a Fusion gun by Batocera's name alone (no id Main knows)
    raw_node(
        root,
        "usb1/1-3",
        9,
        (0x1234, 0x5678),
        "Fusion Mini P1 Keyboard",
        false,
    );
    raw_node(
        root,
        "usb1/1-3",
        10,
        (0x1234, 0x5678),
        "Fusion Mini P1 Mouse",
        true,
    );
    // a gun of a known family whose nodes never aim: none
    raw_node(
        root,
        "usb1/1-4",
        12,
        (0x0483, 0x5750),
        "3AGAME 3A-3H Retro Shooter 1",
        true,
    );
    // a pad
    raw_node(root, "usb1/1-5", 1, (0x045e, 0x028e), "Xbox 360 Pad", true);
    sysfs::set_test_root(Some(root.to_path_buf()));
    set_test_opener(Some(fake_open));

    input_manager::init(Box::new(NoDevices));
    let list: Vec<(String, bool)> = guns()
        .into_iter()
        .map(|g| (g.devnode, g.need_borders))
        .collect();
    let gun = |n: u32| (format!("/dev/input/event{n}"), false);
    // in the order of their ports
    assert_eq!(list, [gun(20), gun(6), gun(10)]);
    // none needs the border: no Sinden
    assert!(!has_sinden());
    // what Main_MiSTer sets up: the GunCon 2 and the OpenFIRE, not the
    // Fusion (no quirk in Main)
    let main: Vec<(GunKind, MainQuirk, (u16, u16))> = main_guns()
        .into_iter()
        .map(|g| (g.kind, g.quirk, g.ids))
        .collect();
    assert_eq!(
        main,
        [
            (GunKind::GunCon2, MainQuirk::LightgunCrt, (0x0b9a, 0x016a)),
            (GunKind::OpenFire, MainQuirk::Lightgun, openfire),
        ]
    );

    // a Sinden next to them: the only one needing the border
    raw_sinden(root, "usb1/1-6", (0x16c0, 0x0f38), &[(30, true)]);
    rescan();
    assert!(has_sinden());
    assert_eq!(guns().iter().filter(|g| g.need_borders).count(), 1);
    assert_eq!(main_ids(), [(0x0b9a, 0x016a), openfire, (0x16c0, 0x0f38)]);
    drop(input_manager::deinit());

    set_test_opener(None);
    sysfs::set_test_root(None);
}

#[test]
fn a_raw_sinden_is_one_gun_whatever_its_number_of_nodes() {
    let _home = TempHome::new();
    let tree = tempfile::tempdir().unwrap();
    let root = tree.path();
    // keyboard, mouse and joystick nodes; the first with axes is the gun
    raw_sinden(
        root,
        "usb1/1-1",
        (0x16c0, 0x0f38),
        &[(3, false), (12, true), (4, true)],
    );
    // a pad of another vendor with axes
    sysfs::fake::add_event(root, 1, false, "usb1/1-3", "E:ID_INPUT=1\n", None);
    sysfs::fake::set_input_ids(root, 1, 0x045e, 0x028e);
    sysfs::fake::set_abs_xy(root, 1, true);
    sysfs::set_test_root(Some(root.to_path_buf()));
    set_test_opener(Some(fake_open));

    input_manager::init(Box::new(NoDevices));
    let list = guns();
    assert_eq!(list.len(), 1);
    assert_eq!(
        (list[0].devnode.as_str(), list[0].need_borders),
        ("/dev/input/event4", true)
    );
    assert!(has_sinden());
    // Main_MiSTer's id of the gun, read when asked (a Sinden launch)
    assert_eq!(main_ids(), [(0x16c0, 0x0f38)]);

    // a second Sinden: a second gun
    raw_sinden(root, "usb1/1-2", (0x16d0, 0x0f39), &[(7, true), (8, true)]);
    rescan();
    let list: Vec<String> = guns().into_iter().map(|g| g.devnode).collect();
    assert_eq!(list, ["/dev/input/event4", "/dev/input/event7"]);
    assert_eq!(main_ids(), [(0x16c0, 0x0f38), (0x16d0, 0x0f39)]);

    // a third of the first one's model: still a gun of its own
    raw_sinden(root, "usb1/1-3", (0x16c0, 0x0f38), &[(10, true)]);
    rescan();
    assert_eq!(
        main_ids(),
        [(0x16c0, 0x0f38), (0x16d0, 0x0f39), (0x16c0, 0x0f38)]
    );
    drop(input_manager::deinit());

    set_test_opener(None);
    sysfs::set_test_root(None);
}

/// Opens a raw Sinden's mouse (`event4`, 0 to 32767) and joystick
/// (`event12`, 0 to 65535) nodes, at the screen's center.
fn sinden_open(devnode: &str) -> Option<OpenedGun> {
    let max = if devnode.ends_with("event12") {
        65535
    } else {
        32767
    };
    let range = AxisRange {
        minimum: 0,
        maximum: max,
    };
    // an event node only, as `open_device`
    devnode.starts_with("/dev/input/event").then(|| OpenedGun {
        fd: OwnedFd::from(crate::core::sys::EventFd::new().unwrap()),
        name: "SindenLightgun".to_owned(),
        x_range: range,
        y_range: range,
        x: max / 2,
        y: max / 2,
    })
}

/// A raw Sinden is read from its mouse and joystick nodes, whichever mode
/// the driver set: each node's position on its own range, the joystick
/// mode's buttons as the mouse mode's (trigger and back as mouse buttons
/// 1 and 3, front right Start, rear right Select, the d-pad).
#[test]
fn a_raw_sinden_is_read_from_its_mouse_and_joystick_nodes() {
    let _home = TempHome::new();
    let tree = tempfile::tempdir().unwrap();
    let root = tree.path();
    raw_sinden(
        root,
        "usb1/1-1",
        (0x16c0, 0x0f38),
        &[(3, false), (4, true), (12, true)],
    );
    sysfs::set_test_root(Some(root.to_path_buf()));
    set_test_opener(Some(sinden_open));
    input_manager::init(Box::new(NoDevices));
    let list = guns();
    assert_eq!(list.len(), 1);
    let nodes: Vec<&str> = list[0]
        .inputs()
        .iter()
        .map(|i| i.devnode.as_str())
        .collect();
    assert_eq!(nodes, ["/dev/input/event4", "/dev/input/event12"]);
    // one reader for both nodes
    assert!(with(|s| s.reader.is_some()));

    let log = Rc::new(RefCell::new(Vec::new()));
    window::push_gui(gui_component::as_ref(&gui_component::make(Recorder {
        base: GuiComponentBase::new(),
        log: log.clone(),
    })));
    let pos = || {
        let g = &guns()[0];
        (g.data.x, g.data.y)
    };
    // mouse mode: the mouse node
    on_events(vec![(
        "/dev/input/event4".to_owned(),
        Some(vec![abs(ABS_X, 32767), abs(ABS_Y, 0)]),
    )]);
    assert_eq!(pos(), (1.0, 0.0));
    // joystick mode: the joystick node, on its own range
    on_events(vec![(
        "/dev/input/event12".to_owned(),
        Some(vec![abs(ABS_X, 0), abs(ABS_Y, 65535)]),
    )]);
    assert_eq!(pos(), (0.0, 1.0));
    let _ = std::mem::take(&mut *log.borrow_mut());
    let joy = |code: u16, value: i32| {
        on_events(vec![(
            "/dev/input/event12".to_owned(),
            Some(vec![key(code, value)]),
        )]);
    };
    // trigger: confirm; pump then front left held, released one by one:
    // one back press, released with the last
    joy(0x120, 1);
    joy(0x120, 0);
    joy(0x121, 1);
    joy(0x122, 1);
    joy(0x121, 0);
    assert!(guns()[0].data.joy_back);
    joy(0x122, 0);
    // front right Start, rear right Select, the d-pad
    joy(0x123, 1);
    joy(0x125, 1);
    joy(0x126, 1);
    joy(0x129, 1);
    assert_eq!(
        *log.borrow(),
        [
            "Button 1 1=a",
            "Button 1 0=a",
            "Button 3 1=b",
            "Button 3 0=b",
            "Button 274 1=start",
            "Button 257 1=select",
            "Button 261 1=up",
            "Button 264 1=right",
        ]
    );

    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
    drop(input_manager::deinit());
    set_test_opener(None);
    sysfs::set_test_root(None);
}

/// A joystick button is a Sinden's only: another gun's `BTN_TRIGGER` is
/// not read as one.
#[test]
fn joystick_buttons_are_a_sinden_s_only() {
    let t0 = Instant::now();
    let mut sinden = gun(0);
    sinden.apply(&[key(0x120, 1), key(0x126, 1)], t0);
    assert!(sinden.data.joy_ok && sinden.data.dpad_up);
    let mut other = gun(1);
    other.need_borders = false;
    other.apply(&[key(0x120, 1), key(0x126, 1)], t0);
    assert!(!other.data.joy_ok && !other.data.dpad_up);
}

/// NAVIGATE THE MENUS WITH A LIGHT GUN off: the gun neither moves the
/// pointer nor sends inputs, its state (the crosshair) still follows it;
/// back on, the inputs again.
#[test]
fn the_menu_navigation_setting_stops_the_gun_s_inputs_only() {
    let _home = TempHome::new();
    let tree = tempfile::tempdir().unwrap();
    sysfs::fake::add_event(
        tree.path(),
        5,
        false,
        "usb1/1-2",
        "E:ID_INPUT_GUN=1\nE:ID_INPUT_GUN_NEED_BORDERS=1\n",
        None,
    );
    sysfs::set_test_root(Some(tree.path().to_path_buf()));
    set_test_opener(Some(fake_open));
    assert!(settings::get_bool(MENU_NAVIGATION));
    settings::set_bool(MENU_NAVIGATION, false);
    input_manager::init(Box::new(NoDevices));
    assert!(!menu_navigation());
    let log = Rc::new(RefCell::new(Vec::new()));
    window::push_gui(gui_component::as_ref(&gui_component::make(Recorder {
        base: GuiComponentBase::new(),
        log: log.clone(),
    })));
    let _ = crate::core::mouse::take_queued_motion();
    let press = |value: i32| {
        on_events(vec![(
            "/dev/input/event5".to_owned(),
            Some(vec![
                abs(ABS_X, if value == 1 { 90 } else { 10 }),
                key(BTN_LEFT, value),
                key(BTN_MIDDLE, value),
            ]),
        )]);
    };
    press(1);
    assert!(log.borrow().is_empty());
    assert!(crate::core::mouse::take_queued_motion().is_none());
    let g = &guns()[0];
    assert!(g.data.l_button && g.data.start);
    assert_eq!(g.data.x, 0.9);
    press(0);

    // back on (the menu reloads the settings)
    settings::set_bool(MENU_NAVIGATION, true);
    reload_settings();
    on_events(vec![(
        "/dev/input/event5".to_owned(),
        Some(vec![abs(ABS_X, 90)]),
    )]);
    assert!(crate::core::mouse::take_queued_motion().is_some());
    press(1);
    assert_eq!(*log.borrow(), ["Button 1 1=a", "Button 274 1=start"]);

    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
    drop(input_manager::deinit());
    set_test_opener(None);
    sysfs::set_test_root(None);
}

#[test]
fn a_sinden_node_udev_marks_is_the_sinden_s_gun() {
    let _home = TempHome::new();
    let tree = tempfile::tempdir().unwrap();
    let root = tree.path();
    raw_sinden(root, "usb1/1-1", (0x16c0, 0x0f01), &[(4, true), (5, true)]);
    // udev's gun rules mark the second node
    std::fs::write(
        root.join("run/udev/data/c13:69"),
        "E:ID_INPUT_GUN=1\nE:ID_INPUT_GUN_NEED_BORDERS=1\n",
    )
    .unwrap();
    sysfs::set_test_root(Some(root.to_path_buf()));
    set_test_opener(Some(fake_open));

    input_manager::init(Box::new(NoDevices));
    let list = guns();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].devnode, "/dev/input/event5");
    assert_eq!(main_ids(), [(0x16c0, 0x0f01)]);

    // on Batocera only udev's guns count (its rules merge a Sinden's raw
    // nodes into a virtual gun, which they mark)
    drop(input_manager::deinit());
    crate::core::installation::set_batocera_for_test(true);
    std::fs::remove_file(root.join("run/udev/data/c13:69")).unwrap();
    std::fs::write(root.join("run/udev/data/c13:69"), "E:ID_INPUT=1\n").unwrap();
    input_manager::init(Box::new(NoDevices));
    assert!(guns().is_empty());
    drop(input_manager::deinit());
    crate::core::installation::set_batocera_for_test(false);

    set_test_opener(None);
    sysfs::set_test_root(None);
}

mod sinden {
    use super::*;
    use crate::core::sinden as driver;
    use crate::test_support::{WAIT, wait_until};

    #[test]
    fn a_sinden_is_recognised_by_its_usb_ids_and_driven_while_plugged() {
        let _home = TempHome::new();
        driver::reset();
        let tree = tempfile::tempdir().unwrap();
        let root = tree.path();
        // the gun's keyboard, mouse and joystick nodes, and a pad
        raw_sinden(
            root,
            "usb1/1-1/1-1.1",
            (0x16c0, 0x0f38),
            &[(3, false), (4, true), (12, true)],
        );
        raw_sinden(root, "usb1/1-2", (0x045e, 0x028e), &[(1, true)]);
        let gun = root.join("sys/devices/platform/usb1/1-1/1-1.1");
        let usb = std::fs::canonicalize(&gun).unwrap();
        sysfs::set_test_root(Some(root.to_path_buf()));
        set_test_opener(Some(fake_open));
        // the fake driver reports the gun's USB device
        let run = tempfile::tempdir().unwrap();
        driver::fake::scenario(run.path(), &format!("guns=1:{}:mouse\n", usb.display()));
        driver::set_test_plan(Some(driver::fake::plan(run.path())));

        input_manager::init(Box::new(NoDevices));
        let _ = toasts();
        let list = guns();
        assert_eq!(list.len(), 1);
        assert_eq!(
            (list[0].devnode.as_str(), list[0].need_borders),
            ("/dev/input/event4", true)
        );
        assert_eq!(driver::starts(), 1);
        // driven in joystick mode, whatever its file says
        assert!(
            wait_until(WAIT, || driver::guns().iter().any(|g| {
                g.device.as_deref() == Some(usb.as_path()) && g.mode.as_deref() == Some("joystick")
            })),
            "the driver's status"
        );
        // the gun Main_MiSTer sets up
        assert_eq!(
            main_guns().iter().map(|g| g.kind).collect::<Vec<_>>(),
            [light_guns::GunKind::Sinden]
        );

        // unplugged: the driver stops at the next scan
        std::fs::remove_file(root.join("sys/class/input/event3")).unwrap();
        std::fs::remove_file(root.join("sys/class/input/event4")).unwrap();
        std::fs::remove_file(root.join("sys/class/input/event12")).unwrap();
        rescan();
        assert!(guns().is_empty());
        assert!(
            wait_until(WAIT, || driver::phase() == driver::Phase::Idle),
            "the driver's stop"
        );
        assert!(driver::guns().is_empty());

        input_manager::deinit();
        driver::reset();
        set_test_opener(None);
        sysfs::set_test_root(None);
    }

    /// Runs what other threads posted (the scans the driver asks for) and
    /// returns the toasts shown meanwhile.
    fn run_posted() -> Vec<String> {
        let Some(mut posted) = window::take_posted() else {
            return Vec::new();
        };
        window::process_posted_functions(&mut posted);
        posted.messages.into_iter().map(|(m, _)| m).collect()
    }

    /// A Sinden on USB port `usb1/1-1/1-1.1` (a mouse and a joystick
    /// node), its sysfs root set; the gun's USB device.
    fn plugged_sinden(root: &std::path::Path) -> std::path::PathBuf {
        raw_sinden(
            root,
            "usb1/1-1/1-1.1",
            (0x16c0, 0x0f38),
            &[(3, false), (4, true), (12, true)],
        );
        sysfs::set_test_root(Some(root.to_path_buf()));
        set_test_opener(Some(fake_open));
        std::fs::canonicalize(root.join("sys/devices/platform/usb1/1-1/1-1.1")).unwrap()
    }

    /// With no driver the Sinden is as if it were not plugged: not a gun
    /// (no border, no crosshair, no navigation, no Main_MiSTer gun for a
    /// launch, no toast), while its databases are still offered.
    #[test]
    fn a_sinden_without_its_driver_is_not_a_gun_but_is_still_offered_its_databases() {
        let _lock = crate::core::test_lock::lock();
        let _home = TempHome::new();
        driver::reset();
        let tree = tempfile::tempdir().unwrap();
        let usb = plugged_sinden(tree.path());
        let run = tempfile::tempdir().unwrap();
        let mut plan = driver::fake::plan(run.path());
        let program = run.path().join("bin/sinden-driver");
        plan.program = Some(program.clone());
        driver::set_test_plan(Some(plan));
        set_on_sinden_added(Some(count_sinden));
        SINDENS_ADDED.with(|c| c.set(0));

        input_manager::init(Box::new(NoDevices));
        let _ = run_posted();
        assert!(guns().is_empty());
        assert!(!has_sinden());
        assert_eq!(gun_count(), 0);
        assert!(main_guns().is_empty());
        assert!(!driver::serves(&usb));
        // the offers still come
        assert_eq!(SINDENS_ADDED.with(std::cell::Cell::get), 1);
        // later scans: no gun, no toast, no second offer, no second try
        rescan();
        rescan();
        assert!(run_posted().is_empty());
        assert!(guns().is_empty());
        assert_eq!(SINDENS_ADDED.with(std::cell::Cell::get), 1);
        assert_eq!(driver::starts(), 1);

        // the program arrives (the updater): the gun is listed, no restart
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(driver::fake::program(), &program).unwrap();
        driver::restart();
        let _ = run_posted();
        assert_eq!(guns().len(), 1);
        assert!(has_sinden());
        assert!(driver::serves(&usb));

        input_manager::deinit();
        driver::reset();
        set_on_sinden_added(None);
        set_test_opener(None);
        sysfs::set_test_root(None);
    }

    /// A gun whose driver stopped (its camera cannot be opened) goes as it
    /// came back: unlisted without a "disconnected" toast, listed again
    /// when the driver starts it again.
    #[test]
    fn a_gun_whose_driver_stopped_is_unlisted_quietly_and_listed_again() {
        let _lock = crate::core::test_lock::lock();
        let _home = TempHome::new();
        driver::reset();
        let tree = tempfile::tempdir().unwrap();
        let usb = plugged_sinden(tree.path());
        let run = tempfile::tempdir().unwrap();
        driver::fake::scenario(run.path(), &format!("guns=1:{}:joystick\n", usb.display()));
        driver::set_test_plan(Some(driver::fake::plan(run.path())));
        input_manager::init(Box::new(NoDevices));
        assert_eq!(guns().len(), 1);
        assert!(wait_until(WAIT, || !driver::guns().is_empty()));
        let _ = run_posted();
        let socket = run.path().join("run/sinden-driver.sock");
        let state = |json: &str| {
            driver::protocol_call(&socket, json);
        };

        state(r#"{"player":1,"state":"stopped","error":"cannot open the camera"}"#);
        let mut toasts = Vec::new();
        assert!(
            wait_until(WAIT, || {
                toasts.extend(run_posted());
                guns().is_empty()
            }),
            "the gun is unlisted"
        );
        assert!(!has_sinden());
        assert!(
            !toasts.iter().any(|t| t.contains("disconnected")),
            "{toasts:?}"
        );

        state(r#"{"player":1,"state":"starting"}"#);
        assert!(
            wait_until(WAIT, || {
                let _ = run_posted();
                has_sinden()
            }),
            "the gun is listed again"
        );

        input_manager::deinit();
        driver::reset();
        set_test_opener(None);
        sysfs::set_test_root(None);
    }

    #[test]
    fn other_devices_of_the_same_vendor_are_not_guns() {
        let _home = TempHome::new();
        driver::reset();
        let tree = tempfile::tempdir().unwrap();
        let root = tree.path();
        raw_sinden(root, "usb1/1-1", (0x16c0, 0x05e1), &[(2, true)]);
        sysfs::set_test_root(Some(root.to_path_buf()));
        set_test_opener(Some(fake_open));
        input_manager::init(Box::new(NoDevices));
        assert!(guns().is_empty());
        assert_eq!(driver::starts(), 0);
        input_manager::deinit();
        driver::reset();
        set_test_opener(None);
        sysfs::set_test_root(None);
    }
}

/// The border is told to the renderer as a frame (so that a display
/// showing half-size motion frames shows it itself, at the full size) when
/// its rectangles are exactly that frame: no outer black border, the full
/// width.
#[test]
#[allow(clippy::cast_precision_loss)]
fn the_border_is_a_frame_without_an_outer_border() {
    let frame = |size: &str, color: &str, ratio: &str, w: i32, h: i32| {
        let settings = BorderSettings {
            size: size.to_owned(),
            color: color.to_owned(),
            ratio: ratio.to_owned(),
        };
        sinden_frame_border(w, h, &settings)
    };
    let f = |n: i32, color: u32| renderer::FrameBorder {
        left: n,
        top: n,
        right: n,
        bottom: n,
        color,
    };
    // 2% of 1920 wide (38.4, rounded up) on the four sides, white
    assert_eq!(frame("", "", "", 1920, 1080), Some(f(39, 0xFF_FFFF)));
    assert_eq!(
        frame("medium", "red", "", 1920, 1080),
        Some(f(39, 0xFF_0000))
    );
    assert_eq!(
        frame("thin", "green", "", 1920, 1080),
        Some(f(20, 0x00_FF00))
    );
    assert_eq!(frame("", "blue", "", 1280, 720), Some(f(26, 0x00_00FF)));
    // an outer black border, or a 4:3 frame: the pixels stay in the frame
    assert_eq!(frame("big", "", "", 1920, 1080), None);
    assert_eq!(frame("", "", "4:3", 1920, 1080), None);
    // and the rectangles drawn are that frame
    for (w, h) in [(1920, 1080), (1280, 720), (640, 480)] {
        let (rects, _) = sinden_border_rects(w, h, &BorderSettings::default());
        let n = frame("", "", "", w, h).unwrap().left as f32;
        let (w, h) = (w as f32, h as f32);
        let white = 0xFFFF_FFFF;
        assert_eq!(rects[4], (0.0, 0.0, w, n, white));
        assert_eq!(rects[5], (w - n, 0.0, n, h, white));
        assert_eq!(rects[6], (0.0, h - n, w, n, white));
        assert_eq!(rects[7], (0.0, 0.0, n, h, white));
        // (the four outer rectangles have no size)
        for r in &rects[..4] {
            assert_eq!(r.2 * r.3, 0.0);
        }
    }
}

/// The margin the UI is shrunk by: Batocera's `outer + inner` (plus the
/// 4:3 frame's offset across), for borders of odd and even widths; none
/// without a border, under the screensaver, or with a border mode hiding
/// it.
#[test]
fn the_ui_margin_is_the_border_s_inside() {
    let _home = TempHome::new();
    crate::core::components::test_util::screen();
    let margin = |size: &str, ratio: &str, mode: &str, screensaver: bool| {
        system_conf::set(BORDER_SIZE, size);
        system_conf::set(BORDER_RATIO, ratio);
        system_conf::set("controllers.guns.bordersmode", mode);
        reload_settings();
        border_margin(screensaver)
    };
    // 1280x720: thin 1 % (12.8, rounded up: 13, odd), medium 2 % (26),
    // big 1 % black + 2 % colored (39, odd)
    assert_eq!(margin("thin", "", "force", false), Some((13, 13)));
    assert_eq!(margin("", "", "force", false), Some((26, 26)));
    assert_eq!(margin("medium", "", "force", false), Some((26, 26)));
    assert_eq!(margin("big", "", "force", false), Some((39, 39)));
    // 4:3: the frame is 960 wide from 160
    assert_eq!(margin("", "4:3", "force", false), Some((186, 26)));
    assert_eq!(margin("thin", "4:3", "force", false), Some((173, 13)));
    // none under the screensaver, nor without a gun needing it
    assert_eq!(margin("", "", "force", true), None);
    assert_eq!(margin("", "", "", false), None);
    assert_eq!(margin("", "", "gameonly", false), None);
    // 1920x1080: 20, 39 and 59 (the half-size frames' 921x501 inside)
    renderer::set_screen_size(1920, 1080);
    assert_eq!(margin("thin", "", "force", false), Some((20, 20)));
    assert_eq!(margin("", "", "force", false), Some((39, 39)));
    assert_eq!(margin("big", "", "force", false), Some((59, 59)));
    margin("", "", "", false);
    crate::core::components::test_util::screen();
}
