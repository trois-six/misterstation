//! Characterization tests of the `InputManager` port: a fake event source
//! plays SDL's role and a recording GUI sits on the window stack.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use super::*;
use crate::core::backend::evdev::DeviceCaps;
use crate::core::backend::hat;
use crate::core::backend::keycodes::{SDLK_BACKSPACE, SDLK_F4, SDLK_KP_ENTER, SDLK_a};
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_style::HelpStyle;
use crate::core::math::Vec2;
use crate::core::utils::file_system_util::{set_home_path, test_home_lock};

const XBOX_GUID: &str = "030003f05e0400008e02000014010000";

/// What the fake source was asked to do.
#[derive(Default, Debug)]
struct SourceLog {
    opened: Vec<i32>,
    closed: Vec<JoystickId>,
    text_input: Vec<bool>,
    shutdown: bool,
}

/// SDL's event queue and joystick API.
struct FakeSource {
    queue: VecDeque<Event>,
    devices: Vec<JoystickInfo>,
    log: Rc<RefCell<SourceLog>>,
    mods: u16,
    /// `SDL_JoystickPathForIndex` by device index (`None`: unknown).
    paths: Vec<Option<String>>,
    /// What the evdev source tells about open joysticks.
    described: Vec<(JoystickId, std::path::PathBuf, DeviceCaps)>,
    /// `SDL_JoystickGetAxis` of every joystick, by axis.
    axes: Vec<i16>,
}

impl FakeSource {
    fn new(devices: Vec<JoystickInfo>, queue: Vec<Event>) -> (Box<Self>, Rc<RefCell<SourceLog>>) {
        let log = Rc::new(RefCell::new(SourceLog::default()));
        let source = Box::new(Self {
            queue: queue.into(),
            devices,
            log: log.clone(),
            mods: 0x0040,
            paths: Vec::new(),
            described: Vec::new(),
            axes: Vec::new(),
        });
        (source, log)
    }
}

impl EventSource for FakeSource {
    fn poll_event(&mut self) -> Option<Event> {
        self.queue.pop_front()
    }
    fn wait_event_timeout(&mut self, _timeout_ms: i32) -> Option<Event> {
        self.queue.pop_front()
    }
    fn num_joysticks(&mut self) -> i32 {
        self.devices.len() as i32
    }
    fn open_joystick(&mut self, device_index: i32) -> Option<JoystickInfo> {
        self.log.borrow_mut().opened.push(device_index);
        self.devices.get(device_index as usize).cloned()
    }
    fn joystick_instance_id(&mut self, device_index: i32) -> Option<JoystickId> {
        let device = self.devices.get(usize::try_from(device_index).ok()?)?;
        Some(device.instance_id)
    }
    fn close_joystick(&mut self, id: JoystickId) {
        self.log.borrow_mut().closed.push(id);
    }
    fn joystick_axis(&mut self, _id: JoystickId, axis: i32) -> i16 {
        self.axes.get(axis as usize).copied().unwrap_or(0)
    }
    fn mod_state(&mut self) -> u16 {
        self.mods
    }
    fn set_text_input(&mut self, enabled: bool) {
        self.log.borrow_mut().text_input.push(enabled);
    }
    fn shutdown(&mut self) {
        self.log.borrow_mut().shutdown = true;
    }
    fn joystick_path(&mut self, device_index: i32) -> Option<String> {
        self.paths.get(device_index as usize).cloned().flatten()
    }
    fn joystick_device(&mut self, id: JoystickId) -> Option<(std::path::PathBuf, DeviceCaps)> {
        self.described
            .iter()
            .find(|(i, _, _)| *i == id)
            .map(|(_, p, c)| (p.clone(), c.clone()))
    }
}

fn xbox(instance_id: JoystickId) -> JoystickInfo {
    JoystickInfo {
        instance_id,
        name: "Xbox 360 Controller".to_owned(),
        guid: XBOX_GUID.to_owned(),
        num_axes: 6,
        num_buttons: 11,
        num_hats: 1,
        vendor: 0x045e,
        product: 0x028e,
    }
}

/// A GUI recording what it receives. It calls back into the input manager
/// from its handlers, which must not be borrowed at that point.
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
        // re-entrancy: Window::input reads SDL_GetModState, GuiDetectDevice
        // counts joysticks
        let _ = (get_mod_state(), get_num_joysticks());
        self.log.borrow_mut().push(format!(
            "{} {} {} {}={}",
            config.get_device_name(),
            input.device,
            input.string(),
            input.value,
            config.get_mapped_to(input).join(",")
        ));
        true
    }
    fn text_input(&mut self, text: &str) {
        self.log.borrow_mut().push(format!("text {text:?}"));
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

fn push_recorder() -> Rc<RefCell<Vec<String>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let gui = gui_component::make(Recorder {
        base: GuiComponentBase::new(),
        log: log.clone(),
    });
    window::push_gui(gui_component::as_ref(&gui));
    log
}

fn take(log: &Rc<RefCell<Vec<String>>>) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

/// A home folder for the test; `cfg` becomes `es_input.cfg`.
fn home(cfg: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".emulationstation")).unwrap();
    if let Some(cfg) = cfg {
        std::fs::write(dir.path().join(".emulationstation/es_input.cfg"), cfg).unwrap();
    }
    set_home_path(dir.path().to_str().unwrap());
    dir
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap()
}

const DEFAULT_KEYBOARD: &str =
    "\t<inputConfig type=\"keyboard\" deviceName=\"Keyboard\" deviceGUID=\"-1\">
\t\t<input name=\"a\" type=\"key\" id=\"13\" value=\"1\" />
\t\t<input name=\"b\" type=\"key\" id=\"27\" value=\"1\" />
\t\t<input name=\"down\" type=\"key\" id=\"1073741905\" value=\"1\" />
\t\t<input name=\"left\" type=\"key\" id=\"1073741904\" value=\"1\" />
\t\t<input name=\"leftshoulder\" type=\"key\" id=\"91\" value=\"1\" />
\t\t<input name=\"right\" type=\"key\" id=\"1073741903\" value=\"1\" />
\t\t<input name=\"rightshoulder\" type=\"key\" id=\"93\" value=\"1\" />
\t\t<input name=\"select\" type=\"key\" id=\"1073741883\" value=\"1\" />
\t\t<input name=\"start\" type=\"key\" id=\"1073741882\" value=\"1\" />
\t\t<input name=\"up\" type=\"key\" id=\"1073741906\" value=\"1\" />
\t</inputConfig>
";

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

/// `es_input.cfg` as ES writes it after configuring the keyboard, then an
/// Xbox 360 pad.
fn es_input_cfg() -> String {
    format!("<?xml version=\"1.0\"?>\n<inputList>\n{DEFAULT_KEYBOARD}{XBOX_360}</inputList>\n")
}

#[test]
fn xml_round_trip_is_byte_compatible() {
    let text = es_input_cfg();
    let doc = Document::parse(&text).unwrap();
    let root = doc.child("inputList").unwrap();

    let mut out = Document::new();
    let out_root = out.append_child("inputList");
    for (i, node) in root.elements_named("inputConfig").enumerate() {
        let config = if i == 0 {
            InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1")
        } else {
            let c = InputConfig::new(0, "Xbox 360 Controller", XBOX_GUID);
            c.set_vendor_id(0x045e);
            c.set_product_id(0x028e);
            c
        };
        config.load_from_xml(node);
        config.write_to_xml(out_root);
    }
    assert_eq!(out.save(), text);
}

#[test]
fn init_opens_present_joysticks_and_loads_configs() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));

    let (source, log) = FakeSource::new(vec![xbox(0)], vec![]);
    init(source);
    assert!(initialized());
    assert!(cec_input::is_initialized());
    assert_eq!(log.borrow().opened, [0]);

    assert_eq!(get_num_joysticks(), 1);
    assert_eq!(get_num_configured_devices(), 2);
    let pad = get_input_config_by_device(0).unwrap();
    assert_eq!(pad.get_device_name(), "Xbox 360 Controller");
    assert_eq!(
        (pad.get_vendor_id(), pad.get_product_id()),
        (0x045e, 0x028e)
    );
    assert_eq!(
        pad.get_input_by_name("leftanalogleft"),
        Some(Input::new(0, InputType::Axis, 0, -1, true))
    );
    let kb = get_input_config_by_device(DEVICE_KEYBOARD).unwrap();
    assert_eq!(kb.get_device_guid_string(), "-1");
    assert!(kb.is_configured());
    let cec = get_input_config_by_device(DEVICE_CEC).unwrap();
    assert_eq!(
        (cec.get_device_name(), cec.get_device_guid_string()),
        ("CEC", "-2")
    );
    assert!(!cec.is_configured());
    assert!(get_input_config_by_device(1).is_none());

    assert_eq!(get_device_guid_string(0), XBOX_GUID);
    assert_eq!(get_device_guid_string(DEVICE_KEYBOARD), "-1");
    assert_eq!(get_device_guid_string(DEVICE_CEC), "-2");
    assert_eq!(get_device_guid_string(5), "something went horribly wrong");

    assert_eq!(get_axis_count_by_device(0), 6);
    assert_eq!(get_axis_count_by_device(5), -1);
    assert_eq!(get_button_count_by_device(0), 11);
    assert_eq!(get_button_count_by_device(DEVICE_KEYBOARD), 120);
    assert_eq!(get_button_count_by_device(DEVICE_CEC), 0);
    assert_eq!(get_button_count_by_device(5), -1);

    // init again: deinit first
    let (source2, log2) = FakeSource::new(vec![], vec![]);
    init(source2);
    assert!(log.borrow().shutdown);
    assert_eq!(log.borrow().closed, [0]);
    assert_eq!(get_num_joysticks(), 0);
    assert_eq!(get_num_configured_devices(), 1);

    let returned = deinit();
    assert!(returned.is_some());
    assert!(log2.borrow().shutdown);
    assert!(!initialized());
    assert!(!cec_input::is_initialized());
    assert!(deinit().is_none());
    assert_eq!(get_num_configured_devices(), 0);
}

#[test]
fn guid_takes_precedence_over_name_when_loading() {
    let _home = test_home_lock();
    let cfg = "<inputList>\
        <inputConfig type=\"joystick\" deviceName=\"Xbox 360 Controller\" deviceGUID=\"other\">\
        <input name=\"a\" type=\"button\" id=\"5\" value=\"1\" /></inputConfig>\
        <inputConfig type=\"joystick\" deviceName=\"Renamed\" deviceGUID=\"030003f05e0400008e02000014010000\">\
        <input name=\"a\" type=\"button\" id=\"0\" value=\"1\" /></inputConfig>\
        </inputList>";
    let _dir = home(Some(cfg));
    let mut renamed = xbox(1);
    renamed.guid = "unknown".to_owned();
    let (source, _log) = FakeSource::new(vec![xbox(0), renamed], vec![]);
    init(source);
    // by GUID, although an earlier entry has the same name
    assert_eq!(
        get_input_config_by_device(0)
            .unwrap()
            .get_input_by_name("a")
            .unwrap()
            .id,
        0
    );
    // by name when no GUID matches
    assert_eq!(
        get_input_config_by_device(1)
            .unwrap()
            .get_input_by_name("a")
            .unwrap()
            .id,
        5
    );
    drop(deinit());
}

#[test]
fn guid_without_crc_is_the_last_resort_when_loading() {
    let _home = test_home_lock();
    // written by ES built with SDL 2.0.10 (no CRC), under an older name
    let cfg = "<inputList>\
        <inputConfig type=\"joystick\" deviceName=\"Microsoft X-Box 360 pad\" deviceGUID=\"030000005e0400008e02000014010000\">\
        <input name=\"a\" type=\"button\" id=\"3\" value=\"1\" /></inputConfig>\
        </inputList>";
    let _dir = home(Some(cfg));
    let mut other = xbox(1);
    other.guid = "030003f05e0400008f02000014010000".to_owned();
    other.name = "Other pad".to_owned();
    let (source, _log) = FakeSource::new(vec![xbox(0), other], vec![]);
    init(source);
    // ES bug fixed: ES matched neither the GUID nor the name
    assert_eq!(
        get_input_config_by_device(0)
            .unwrap()
            .get_input_by_name("a")
            .unwrap()
            .id,
        3
    );
    // another product id stays unconfigured
    assert!(
        get_input_config_by_device(1)
            .unwrap()
            .get_input_by_name("a")
            .is_none()
    );
    drop(deinit());

    assert!(guid_eq_ignoring_crc(
        "030003f05e0400008e02000014010000",
        "030000005e0400008e02000014010000"
    ));
    assert!(guid_eq_ignoring_crc(
        "03004ab1020500000913000010010000",
        "03000000020500000913000010010000"
    ));
    assert!(!guid_eq_ignoring_crc(
        "030003f05e0400008e02000014010000",
        "050003f05e0400008e02000014010000"
    ));
    assert!(!guid_eq_ignoring_crc("-1", "-1"));
    assert!(!guid_eq_ignoring_crc("", ""));
}

#[test]
fn parse_event_sequences() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let (source, _log) = FakeSource::new(vec![xbox(0)], vec![]);
    init(source);
    let rec = push_recorder();

    let axis = |value| Event::JoyAxisMotion {
        which: 0,
        axis: 0,
        value,
    };

    // axis: only crossing the dead zone boundary is an input
    assert!(!parse_event(&axis(10000)));
    assert!(parse_event(&axis(30000)));
    assert!(!parse_event(&axis(31000)));
    assert!(parse_event(&axis(0)));
    assert!(!parse_event(&axis(-23000)));
    assert!(parse_event(&axis(-23001)));
    assert!(!parse_event(&axis(-32768)));
    assert!(parse_event(&axis(23000)));
    assert_eq!(
        take(&rec),
        [
            "Xbox 360 Controller 0 Axis 0+ 1=leftanalogright",
            "Xbox 360 Controller 0 Axis 0- 0=leftanalogleft,leftanalogright",
            "Xbox 360 Controller 0 Axis 0- -1=leftanalogleft",
            "Xbox 360 Controller 0 Axis 0- 0=leftanalogleft,leftanalogright",
        ]
    );
    // each axis has its own previous value; axes out of range are ignored
    let other = Event::JoyAxisMotion {
        which: 0,
        axis: 2,
        value: 32767,
    };
    assert!(parse_event(&other));
    assert!(!parse_event(&Event::JoyAxisMotion {
        which: 0,
        axis: 6,
        value: 32767
    }));
    assert_eq!(take(&rec), ["Xbox 360 Controller 0 Axis 2+ 1=lefttrigger"]);

    // hats: every change is an input
    assert!(parse_event(&Event::JoyHatMotion {
        which: 0,
        hat: 0,
        value: hat::UP | hat::LEFT
    }));
    assert!(parse_event(&Event::JoyHatMotion {
        which: 0,
        hat: 0,
        value: hat::CENTERED
    }));
    // buttons
    assert!(parse_event(&Event::JoyButtonDown {
        which: 0,
        button: 7
    }));
    assert!(parse_event(&Event::JoyButtonUp {
        which: 0,
        button: 7
    }));
    assert_eq!(
        take(&rec),
        [
            "Xbox 360 Controller 0 Hat 0 up 9=left,up",
            "Xbox 360 Controller 0 Hat 0 neutral? 0=down,left,right,up",
            "Xbox 360 Controller 0 Button 7 1=start",
            "Xbox 360 Controller 0 Button 7 0=start",
        ]
    );

    // keys: repeats are dropped, releases are inputs
    assert!(parse_event(&Event::KeyDown {
        keycode: 13,
        repeat: false
    }));
    assert!(!parse_event(&Event::KeyDown {
        keycode: 13,
        repeat: true
    }));
    assert!(parse_event(&Event::KeyUp { keycode: 13 }));
    assert!(parse_event(&Event::KeyDown {
        keycode: SDLK_a,
        repeat: false
    }));
    assert_eq!(
        take(&rec),
        [
            "Keyboard -1 Key Return 1=a",
            "Keyboard -1 Key Return 0=a",
            "Keyboard -1 Key A 1=",
        ]
    );

    // text
    assert!(!parse_event(&Event::TextInput { text: "é".into() }));
    assert_eq!(take(&rec), ["text \"é\""]);

    // quit is not an input
    assert!(!parse_event(&Event::Quit));
    assert!(take(&rec).is_empty());

    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
    drop(deinit());
}

#[test]
fn an_axis_flipping_sides_releases_then_presses() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let (source, _log) = FakeSource::new(vec![xbox(0)], vec![]);
    init(source);
    let rec = push_recorder();
    let axis = |value| Event::JoyAxisMotion {
        which: 0,
        axis: 0,
        value,
    };

    // ES bug fixed: + to - (and back) without a read inside the dead zone
    // reports the release of the old direction, then the press of the new
    // one, as if the axis had gone through the dead zone
    assert!(parse_event(&axis(30000)));
    assert!(parse_event(&axis(-30000)));
    assert!(!parse_event(&axis(-31000)));
    assert!(parse_event(&axis(32767)));
    assert!(parse_event(&axis(0)));
    assert_eq!(
        take(&rec),
        [
            "Xbox 360 Controller 0 Axis 0+ 1=leftanalogright",
            "Xbox 360 Controller 0 Axis 0- 0=leftanalogleft,leftanalogright",
            "Xbox 360 Controller 0 Axis 0- -1=leftanalogleft",
            "Xbox 360 Controller 0 Axis 0- 0=leftanalogleft,leftanalogright",
            "Xbox 360 Controller 0 Axis 0+ 1=leftanalogright",
            "Xbox 360 Controller 0 Axis 0- 0=leftanalogleft,leftanalogright",
        ]
    );
    drop(deinit());
}

#[test]
fn backspace_and_text_input() {
    let _home = test_home_lock();
    let _dir = home(None);
    let (source, log) = FakeSource::new(vec![], vec![]);
    init(source);
    let rec = push_recorder();

    // text input starts enabled, like SDL's
    assert!(is_text_input_active());
    assert!(parse_event(&Event::KeyDown {
        keycode: SDLK_BACKSPACE,
        repeat: false
    }));
    // a repeat still types a backspace, but is no input
    assert!(!parse_event(&Event::KeyDown {
        keycode: SDLK_BACKSPACE,
        repeat: true
    }));
    assert_eq!(
        take(&rec),
        [
            "text \"\\u{8}\"",
            "Keyboard -1 Key Backspace 1=",
            "text \"\\u{8}\""
        ]
    );

    stop_text_input();
    assert!(!is_text_input_active());
    assert!(parse_event(&Event::KeyDown {
        keycode: SDLK_BACKSPACE,
        repeat: false
    }));
    assert!(!parse_event(&Event::KeyDown {
        keycode: SDLK_BACKSPACE,
        repeat: true
    }));
    assert_eq!(take(&rec), ["Keyboard -1 Key Backspace 1="]);
    assert_eq!(log.borrow().text_input, [false]);

    // the state survives deinit / init, and the new source is told
    drop(deinit());
    let (source2, log2) = FakeSource::new(vec![], vec![]);
    init(source2);
    assert_eq!(log2.borrow().text_input, [false]);
    start_text_input();
    assert!(is_text_input_active());
    assert_eq!(log2.borrow().text_input, [false, true]);

    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
    drop(deinit());
}

#[test]
fn keypad_enter_acts_as_return_unless_mapped() {
    let _home = test_home_lock();
    let _dir = home(None);
    let (source, _log) = FakeSource::new(vec![], vec![]);
    init(source);
    let rec = push_recorder();

    // Batocera 07e76e75: remotes send keypad Enter for OK
    assert!(parse_event(&Event::KeyDown {
        keycode: SDLK_KP_ENTER,
        repeat: false
    }));
    assert!(parse_event(&Event::KeyUp {
        keycode: SDLK_KP_ENTER
    }));
    assert_eq!(
        take(&rec),
        ["Keyboard -1 Key Return 1=", "Keyboard -1 Key Return 0="]
    );

    // a keyboard config mapping keypad Enter keeps it
    get_input_config_by_device(DEVICE_KEYBOARD)
        .unwrap()
        .map_input(
            "x",
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_KP_ENTER, 1, true),
        );
    assert!(parse_event(&Event::KeyDown {
        keycode: SDLK_KP_ENTER,
        repeat: false
    }));
    let got = take(&rec);
    assert_eq!(got.len(), 1);
    assert!(!got[0].contains("Return"), "{got:?}");

    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
    drop(deinit());
}

#[test]
fn f4_pushes_quit() {
    let _home = test_home_lock();
    let _dir = home(None);
    let queued = Event::KeyUp { keycode: SDLK_F4 };
    let (source, _log) = FakeSource::new(vec![], vec![queued.clone()]);
    init(source);
    let rec = push_recorder();

    // a repeated F4 does nothing
    assert!(!parse_event(&Event::KeyDown {
        keycode: SDLK_F4,
        repeat: true
    }));
    assert!(!parse_event(&Event::KeyDown {
        keycode: SDLK_F4,
        repeat: false
    }));
    assert!(take(&rec).is_empty());
    // the pushed SDL_QUIT comes first, then the queued events
    assert_eq!(poll_event(), Some(Event::Quit));
    assert_eq!(poll_event(), Some(queued.clone()));
    assert_eq!(poll_event(), None);
    // ES quirk: releasing F4 is a keyboard input
    assert!(parse_event(&queued));
    assert_eq!(take(&rec), ["Keyboard -1 Key F4 0="]);

    push_event(Event::Quit);
    assert_eq!(wait_event_timeout(1000), Some(Event::Quit));
    assert_eq!(wait_event_timeout(1000), None);
    assert_eq!(get_mod_state(), 0x0040);

    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
    drop(deinit());
    // without a source: only pushed events
    assert_eq!(poll_event(), None);
    assert_eq!(get_mod_state(), 0);
}

#[test]
fn device_added_and_removed() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    // the pad present at startup also sends "device added", like SDL
    let (source, log) = FakeSource::new(vec![xbox(0)], vec![]);
    init(source);
    let rec = push_recorder();
    let first = get_input_config_by_device(0).unwrap();

    let push = Event::JoyAxisMotion {
        which: 0,
        axis: 1,
        value: -32768,
    };
    assert!(parse_event(&push));
    // ES bug fixed: not opened a second time (ES took a second reference
    // that removal never released); the config and the axis values stay,
    // so the held axis is not reported again; no gun scan either
    let scans = crate::core::gun_manager::scan_count();
    assert!(parse_event(&Event::JoyDeviceAdded { device_index: 0 }));
    assert_eq!(crate::core::gun_manager::scan_count(), scans);
    assert_eq!(log.borrow().opened, [0]);
    assert_eq!(get_num_joysticks(), 1);
    assert!(Rc::ptr_eq(&first, &get_input_config_by_device(0).unwrap()));
    assert!(!parse_event(&push));
    assert_eq!(
        take(&rec),
        ["Xbox 360 Controller 0 Axis 1- -1=leftanalogup"]
    );

    // removal closes the joystick once
    assert!(!parse_event(&Event::JoyDeviceRemoved { which: 0 }));
    assert_eq!(log.borrow().closed, [0]);
    assert_eq!(get_num_joysticks(), 0);
    assert!(get_input_config_by_device(0).is_none());
    assert_eq!(get_num_configured_devices(), 1);
    // events of a removed joystick reach nobody
    assert!(!parse_event(&Event::JoyAxisMotion {
        which: 0,
        axis: 1,
        value: 0
    }));
    assert!(take(&rec).is_empty());

    // an unconfigured pad
    let mut pad = xbox(1);
    pad.name = "Generic USB Joystick".to_owned();
    pad.guid = "03002061790000000600000010010000".to_owned();
    pad.num_axes = 2;
    let (source2, _log2) = FakeSource::new(vec![pad], vec![]);
    drop(deinit());
    init(source2);
    assert_eq!(get_num_joysticks(), 1);
    assert!(!get_input_config_by_device(1).unwrap().is_configured());
    assert!(parse_event(&Event::JoyButtonDown {
        which: 1,
        button: 2
    }));
    assert_eq!(take(&rec), ["Generic USB Joystick 1 Button 2 1="]);

    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
    drop(deinit());
}

/// A Sinden's joystick (its joystick mode) is the gun manager's light gun,
/// not a pad: closed at once, no player, no toast, no configuration, and
/// its buttons reach nobody as a pad's; on a hotplug too.
#[test]
fn a_sinden_s_joystick_is_not_a_pad() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let sinden = |instance_id| JoystickInfo {
        instance_id,
        name: "SindenLightgun".to_owned(),
        guid: "03000000c01600003f0f000001010000".to_owned(),
        num_axes: 2,
        num_buttons: 32,
        num_hats: 0,
        vendor: 0x16c0,
        product: 0x0f38,
    };
    let (source, log) = FakeSource::new(vec![sinden(0), xbox(1)], vec![]);
    init(source);
    let rec = push_recorder();
    assert_eq!(log.borrow().opened, [0, 1]);
    assert_eq!(log.borrow().closed, [0]);
    assert_eq!(get_num_joysticks(), 1);
    assert!(get_input_config_by_device(0).is_none());
    parse_event(&Event::JoyButtonDown {
        which: 0,
        button: 0,
    });
    assert!(take(&rec).is_empty());
    // its "device added" event at startup (or plugged later): no toast,
    // and logged once
    let _ = window::take_posted();
    assert!(parse_event(&Event::JoyDeviceAdded { device_index: 0 }));
    assert_eq!(log.borrow().closed, [0, 0]);
    assert_eq!(with(|s| s.gun_joysticks.clone()), [0]);
    assert!(window::take_posted().is_none_or(|p| p.messages.is_empty()));
    assert_eq!(get_num_joysticks(), 1);

    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
    drop(deinit());
}

#[test]
fn default_keyboard_config() {
    let _home = test_home_lock();
    let dir = home(None);
    let (source, _log) = FakeSource::new(vec![], vec![]);
    init(source);
    assert_eq!(get_num_configured_devices(), 0);

    load_default_kb_config();
    let kb = get_input_config_by_device(DEVICE_KEYBOARD).unwrap();
    assert!(kb.is_mapped_to("a", Input::new(-1, InputType::Key, 13, 1, false)));
    assert!(kb.is_mapped_like(
        "rightshoulder",
        Input::new(-1, InputType::Key, 93, 1, false)
    ));
    assert_eq!(get_num_configured_devices(), 1);

    write_device_config(&kb);
    assert_eq!(
        read(&get_config_path()),
        format!("<?xml version=\"1.0\"?>\n<inputList>\n{DEFAULT_KEYBOARD}</inputList>\n")
    );
    assert!(dir.path().join(".emulationstation/es_input.cfg").exists());
    drop(deinit());
}

#[test]
fn write_device_config_merges() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let (source, _log) = FakeSource::new(vec![xbox(0)], vec![]);
    init(source);

    // rewriting the pad's config moves its entry to the end: the file is
    // unchanged
    let pad = get_input_config_by_device(0).unwrap();
    write_device_config(&pad);
    assert_eq!(read(&get_config_path()), es_input_cfg());

    // rewriting the keyboard moves it after the pad
    let kb = get_input_config_by_device(DEVICE_KEYBOARD).unwrap();
    write_device_config(&kb);
    assert_eq!(
        read(&get_config_path()),
        format!("<?xml version=\"1.0\"?>\n<inputList>\n{XBOX_360}{DEFAULT_KEYBOARD}</inputList>\n")
    );

    // the entry with the same GUID and the one with the same name both go;
    // other elements are kept
    std::fs::write(
        get_config_path(),
        "<?xml version=\"1.0\"?>\n<inputList>\n\
         \t<inputConfig type=\"joystick\" deviceName=\"Old name\" deviceGUID=\"030003f05e0400008e02000014010000\" />\n\
         \t<other keep=\"1\" />\n\
         \t<inputConfig type=\"joystick\" deviceName=\"Xbox 360 Controller\" deviceGUID=\"old guid\" />\n\
         </inputList>\n",
    )
    .unwrap();
    pad.clear();
    pad.map_input("a", Input::new(0, InputType::Button, 0, 1, true));
    // an unconfigured input is not written
    pad.map_input("b", Input::new(0, InputType::Button, 1, 1, false));
    write_device_config(&pad);
    assert_eq!(
        read(&get_config_path()),
        "<?xml version=\"1.0\"?>\n<inputList>\n\
         \t<other keep=\"1\" />\n\
         \t<inputConfig type=\"joystick\" deviceName=\"Xbox 360 Controller\" vendorId=\"1118\" productId=\"654\" deviceGUID=\"030003f05e0400008e02000014010000\">\n\
         \t\t<input name=\"a\" type=\"button\" id=\"0\" value=\"1\" />\n\
         \t</inputConfig>\n\
         </inputList>\n"
    );
    // reloaded from the file: the unconfigured input is gone
    assert_eq!(pad.get_input_by_name("b"), None);

    // a file that is not an input list gets one appended
    std::fs::write(get_config_path(), "<somethingElse />").unwrap();
    write_device_config(&pad);
    assert!(
        read(&get_config_path())
            .starts_with("<?xml version=\"1.0\"?>\n<somethingElse />\n<inputList>\n\t<inputConfig")
    );

    // an unreadable file is replaced; ES bug fixed: the user's file is kept
    // in .bak first
    std::fs::write(get_config_path(), "<inputList><broken").unwrap();
    write_device_config(&pad);
    assert!(read(&get_config_path()).starts_with("<?xml version=\"1.0\"?>\n<inputList>\n"));
    assert_eq!(
        read(&format!("{}.bak", get_config_path())),
        "<inputList><broken"
    );
    drop(deinit());
}

#[test]
fn on_finish_commands() {
    let _home = test_home_lock();
    let dir = home(None);
    let base = dir.path().to_str().unwrap().to_owned();
    let cfg = format!(
        "<?xml version=\"1.0\"?>\n<inputList>\n\
         \t<inputAction type=\"onfinish\">\n\
         \t\t<command>echo $((40 + 2)) &gt; '{base}/expanded'</command>\n\
         \t\t<command>exit 3</command>\n\
         \t\t<command>cp '{base}/.emulationstation/es_temporaryinput.cfg' '{base}/copied'</command>\n\
         \t</inputAction>\n\
         \t<inputConfig type=\"keyboard\" deviceName=\"Keyboard\" deviceGUID=\"-1\">\n\
         \t\t<input name=\"a\" type=\"key\" id=\"32\" value=\"1\" />\n\
         \t</inputConfig>\n\
         </inputList>\n"
    );
    std::fs::write(get_config_path(), &cfg).unwrap();
    let (source, _log) = FakeSource::new(vec![], vec![]);
    init(source);
    let kb = get_input_config_by_device(DEVICE_KEYBOARD).unwrap();
    assert_eq!(kb.get_input_by_name("a").unwrap().id, 32);

    load_default_kb_config();
    write_device_config(&kb);

    // es_input.cfg is left alone; the config went alone into the temporary
    // file, which the commands (run through the shell, in order, a failure
    // not stopping the others) saw
    assert_eq!(read(&get_config_path()), cfg);
    let expected_tmp =
        format!("<?xml version=\"1.0\"?>\n<inputList>\n{DEFAULT_KEYBOARD}</inputList>\n");
    assert_eq!(read(&get_temporary_config_path()), expected_tmp);
    assert_eq!(read(&format!("{base}/expanded")), "42\n");
    assert_eq!(read(&format!("{base}/copied")), expected_tmp);
    // the config is reloaded from es_input.cfg
    assert_eq!(kb.get_input_by_name("a").unwrap().id, 32);
    assert_eq!(kb.get_input_by_name("up"), None);

    // do_on_finish alone runs them again
    std::fs::remove_file(format!("{base}/expanded")).unwrap();
    do_on_finish();
    assert_eq!(read(&format!("{base}/expanded")), "42\n");
    drop(deinit());
}

const CEC_CONFIG: &str = "\t<inputConfig type=\"cec\" deviceName=\"CEC\" deviceGUID=\"-2\">
\t\t<input name=\"a\" type=\"cec-button\" id=\"0\" value=\"1\" />
\t\t<input name=\"up\" type=\"cec-button\" id=\"1\" value=\"1\" />
\t</inputConfig>
";

#[test]
fn cec_button_events() {
    let _home = test_home_lock();
    let _dir = home(Some(&format!(
        "<?xml version=\"1.0\"?>\n<inputList>\n{CEC_CONFIG}</inputList>\n"
    )));
    let queued = Event::KeyDown {
        keycode: 13,
        repeat: false,
    };
    let (source, _log) = FakeSource::new(vec![], vec![queued.clone()]);
    init(source);
    let rec = push_recorder();

    let cec = get_input_config_by_device(DEVICE_CEC).unwrap();
    assert!(cec.is_configured());
    assert_eq!(get_num_configured_devices(), 1);
    // ES quirk: HAVE_CECLIB is never defined
    assert_eq!(get_button_count_by_device(DEVICE_CEC), 0);

    // libCEC pushes from its own thread; pushed events come before the
    // source's
    let down = Event::CecButtonDown { code: 0x01 };
    let up = Event::CecButtonUp { code: 0x01 };
    let pushed = [down.clone(), up.clone()];
    std::thread::spawn(move || {
        for ev in pushed {
            push_event_from_any_thread(ev);
        }
    })
    .join()
    .unwrap();
    assert_eq!(poll_event(), Some(down.clone()));
    assert_eq!(wait_event_timeout(-1), Some(up.clone()));
    assert_eq!(poll_event(), Some(queued));
    assert_eq!(poll_event(), None);

    // DEVICE_CEC, TYPE_CEC_BUTTON, user.code, pressed for BUTTONDOWN
    assert!(parse_event(&down));
    assert!(parse_event(&up));
    assert!(parse_event(&Event::CecButtonDown { code: 0x00 }));
    // an unmapped key, and a code libCEC does not name
    assert!(parse_event(&Event::CecButtonDown { code: 0x44 }));
    assert!(parse_event(&Event::CecButtonUp { code: 0x0E }));
    assert_eq!(
        take(&rec),
        [
            "CEC -2 CEC-Button Up 1=up",
            "CEC -2 CEC-Button Up 0=up",
            "CEC -2 CEC-Button Select 1=a",
            "CEC -2 CEC-Button Play 1=",
            "CEC -2 CEC-Button Unknown 0=",
        ]
    );

    // the libCEC callback: a duration of 0 is a press, anything else a
    // release
    #[cfg(feature = "cec")]
    {
        use crate::core::cec_input::{libcec::cec_keypress, on_key_press};

        std::thread::spawn(|| {
            for (keycode, duration) in [(0x00, 0), (0x00, 500)] {
                let key = cec_keypress { keycode, duration };
                // SAFETY: a valid key press, as libCEC passes it.
                unsafe { on_key_press(std::ptr::null_mut(), &raw const key) };
            }
        })
        .join()
        .unwrap();
        let down = poll_event().unwrap();
        let up = poll_event().unwrap();
        assert_eq!(
            (&down, &up),
            (
                &Event::CecButtonDown { code: 0x00 },
                &Event::CecButtonUp { code: 0x00 }
            )
        );
        assert!(parse_event(&down));
        assert!(parse_event(&up));
        assert_eq!(
            take(&rec),
            [
                "CEC -2 CEC-Button Select 1=a",
                "CEC -2 CEC-Button Select 0=a"
            ]
        );
    }

    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
    drop(deinit());
    // without the input manager, a CEC event reaches nobody
    assert!(parse_event(&down));
}

#[test]
fn config_paths() {
    let _home = test_home_lock();
    set_home_path("/home/pi");
    assert_eq!(get_config_path(), "/home/pi/.emulationstation/es_input.cfg");
    assert_eq!(
        get_temporary_config_path(),
        "/home/pi/.emulationstation/es_temporaryinput.cfg"
    );
}

// Additions --------------------------------------------------------------------

#[test]
fn configured_joysticks_feed_the_players_controllers() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));

    let mut other = xbox(1);
    other.name = "Other pad".to_owned();
    other.guid = "03000000aaaa0000bbbb000000000000".to_owned();
    other.num_hats = 0;
    let (mut source, _log) = FakeSource::new(vec![xbox(0), other, xbox(2)], vec![]);
    source.paths = vec![None, Some("/dev/input/event7".to_owned()), None];
    init(source);

    // only configured joysticks: the Xbox pads (the other has no entry)
    let devices = configured_joysticks();
    let summary: Vec<_> = devices
        .iter()
        .map(|d| {
            (
                d.index,
                d.path.as_str(),
                d.name.as_str(),
                d.guid.as_str(),
                (d.nb_buttons, d.nb_hats, d.nb_axes),
                d.config.as_ref().map(|c| c.get_device_id()),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (
                0,
                "0000@030003f05e0400008e02000014010000",
                "Xbox 360 Controller",
                XBOX_GUID,
                (11, 1, 6),
                Some(0)
            ),
            (
                2,
                "0002@030003f05e0400008e02000014010000",
                "Xbox 360 Controller",
                XBOX_GUID,
                (11, 1, 6),
                Some(2)
            ),
        ]
    );

    // what the players' assignment receives
    let players = crate::app::file_data::controllers::assign_players(devices, |_| String::new());
    assert_eq!(players.iter().flatten().count(), 2);

    assert_eq!(joystick_ids(), [0, 1, 2]);

    // removed joysticks are forgotten
    parse_event(&Event::JoyDeviceRemoved { which: 0 });
    assert_eq!(joystick_ids(), [1, 2]);
    let left: Vec<_> = configured_joysticks().iter().map(|d| d.index).collect();
    assert_eq!(left, vec![2]);
    drop(deinit());
    assert!(configured_joysticks().is_empty());
}

#[test]
fn source_paths_are_the_device_paths() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let (mut source, _log) = FakeSource::new(vec![xbox(4)], vec![]);
    source.paths = vec![Some("/dev/input/event3".to_owned())];
    init(source);
    let devices = configured_joysticks();
    assert_eq!(devices.len(), 1);
    assert_eq!(
        (devices[0].index, devices[0].path.as_str()),
        (0, "/dev/input/event3")
    );
    drop(deinit());
}

fn described_xbox(instance_id: JoystickId) -> Box<FakeSource> {
    let (mut source, _log) = FakeSource::new(vec![xbox(instance_id)], vec![]);
    source.described = vec![(
        instance_id,
        std::path::PathBuf::from("/dev/input/event3"),
        mister_map::xbox360_caps(),
    )];
    source
}

fn keyboard_only() -> String {
    format!("<?xml version=\"1.0\"?>\n<inputList>\n{DEFAULT_KEYBOARD}</inputList>\n")
}

use crate::app::mister::system::input_map::MainMap;

#[test]
fn an_unknown_pad_takes_main_s_mapping_in_mister_mode() {
    let _home = test_home_lock();
    let _dir = home(Some(&keyboard_only()));
    let _tree = mister_map::test_tree(Some(&MainMap::main_default()));

    // at startup: read while opening, saved once `init` is done
    init(described_xbox(0));
    let pad = get_input_config_by_device(0).unwrap();
    assert!(pad.is_configured());
    assert_eq!(
        pad.get_input_by_name("a"),
        Some(Input::new(0, InputType::Button, 1, 1, true))
    );
    assert_eq!(
        pad.get_input_by_name("up"),
        Some(Input::new(0, InputType::Hat, 0, 1, true))
    );
    assert_eq!(pad.get_input_by_name("lefttrigger"), None);
    let file = read(&get_config_path());
    assert!(
        file.contains(&format!("deviceGUID=\"{XBOX_GUID}\"")),
        "{file}"
    );
    assert!(file.contains("<input name=\"hotkeyenable\" type=\"button\" id=\"8\" value=\"1\" />"));
    drop(deinit());

    // plugged in later: written right away
    std::fs::write(get_config_path(), keyboard_only()).unwrap();
    let (source, _log) = FakeSource::new(vec![], vec![]);
    init(source);
    with(|s| s.events = Some(described_xbox(5)));
    parse_event(&Event::JoyDeviceAdded { device_index: 0 });
    assert!(get_input_config_by_device(5).unwrap().is_configured());
    assert!(read(&get_config_path()).contains(XBOX_GUID));
    drop(deinit());
    mister_map::set_test_env(None);
}

#[test]
fn incomplete_or_missing_main_mappings_leave_the_pad_unconfigured() {
    use crate::app::mister::system::input_map::slot;
    let _home = test_home_lock();

    // no file: Main would use gamecontrollerdb or its default, not read
    let _dir = home(Some(&keyboard_only()));
    let _tree = mister_map::test_tree(None);
    init(described_xbox(0));
    assert!(!get_input_config_by_device(0).unwrap().is_configured());
    drop(deinit());

    // a file without "A": ES's screen is still needed
    let mut map = MainMap::main_default();
    map.0[slot::A] = 0;
    let _tree = mister_map::test_tree(Some(&map));
    init(described_xbox(0));
    assert!(!get_input_config_by_device(0).unwrap().is_configured());
    assert!(!read(&get_config_path()).contains(XBOX_GUID));
    drop(deinit());

    // not MiSTer mode: never read
    mister_map::set_test_env(None);
    let _tree = mister_map::test_tree(Some(&MainMap::main_default()));
    mister_map::set_test_env(None);
    init(described_xbox(0));
    assert!(!get_input_config_by_device(0).unwrap().is_configured());
    drop(deinit());
}

#[test]
fn saving_writes_main_s_mapping_for_the_device() {
    use crate::app::mister::system::input_map::convert::OsdChoice;
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let tree = mister_map::test_tree(None);
    init(described_xbox(0));

    // the RetroPie configuration of `es_input_cfg` (A on the south button)
    let pad = get_input_config_by_device(0).unwrap();
    let saved = mister_map::save_main_mapping(&pad).unwrap().unwrap();
    let file = tree
        .path()
        .join("media/fat/config/inputs/input_045e_028e_v3.map");
    assert_eq!(saved.path, file);
    let written = MainMap::from_bytes(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(written, saved.conversion.map);
    // RetroPie's hotkey is the guide button (8 = BTN_MODE), alone
    assert_eq!(saved.conversion.osd, OsdChoice::Hotkey);
    assert_eq!(saved.osd_label(), "HOTKEY ENABLE");

    // keyboards are not converted
    let kb = get_input_config_by_device(DEVICE_KEYBOARD).unwrap();
    assert!(mister_map::save_main_mapping(&kb).is_none());

    // a joystick the source cannot describe
    let other = InputConfig::new(9, "pad", "guid");
    assert!(mister_map::save_main_mapping(&other).is_none());

    // outside MiSTer mode nothing is written
    mister_map::set_test_env(None);
    std::fs::remove_file(&file).unwrap();
    assert!(mister_map::save_main_mapping(&pad).is_none());
    assert!(!file.exists());
    drop(deinit());
}

// Batocera input features -------------------------------------------------------

/// A pad named `name` with GUID `guid`.
fn pad(instance_id: JoystickId, name: &str, guid: &str) -> JoystickInfo {
    JoystickInfo {
        name: name.to_owned(),
        guid: guid.to_owned(),
        ..xbox(instance_id)
    }
}

fn entry(name: &str, guid: &str, button: i32) -> String {
    format!(
        "<inputConfig type=\"joystick\" deviceName=\"{name}\" deviceGUID=\"{guid}\">\
         <input name=\"a\" type=\"button\" id=\"{button}\" value=\"1\" /></inputConfig>"
    )
}

fn a_button(device: i32) -> Option<i32> {
    get_input_config_by_device(device)
        .and_then(|c| c.get_input_by_name("a"))
        .map(|i| i.id)
}

#[test]
fn batocera_lookup_prefers_guid_and_name() {
    let _home = test_home_lock();
    // two cheap pads sharing a GUID; the second entry is this pad's
    let cfg = format!(
        "<inputList>{}{}{}</inputList>",
        entry("Generic USB Joystick", XBOX_GUID, 1),
        entry("Xbox 360 Controller", XBOX_GUID, 2),
        entry("Old SDL pad", "030000005e0400008e02000014010000", 3),
    );
    let _dir = home(Some(&cfg));
    let renamed = pad(1, "Other name", XBOX_GUID);
    // SDL 2.26 GUID of the pad an older SDL wrote with name "Old SDL pad"
    let crc = pad(2, "Old SDL pad", "0300abcd5e0400008e02000014010000");
    let by_name = pad(3, "Xbox 360 Controller", "unknown");
    let (source, _log) = FakeSource::new(vec![xbox(0), renamed, crc, by_name], vec![]);
    init(source);
    // GUID + name first (ES took the first GUID match)
    assert_eq!(a_button(0), Some(2));
    // then the GUID alone, the first entry
    assert_eq!(a_button(1), Some(1));
    // then the GUID without the name CRC, with the name
    assert_eq!(a_button(2), Some(3));
    // then the name
    assert_eq!(a_button(3), Some(2));
    drop(deinit());
}

#[test]
fn system_es_input_cfg_next_to_the_binary_is_read_after_the_users() {
    let _home = test_home_lock();
    let user = format!("<inputList>{}</inputList>", entry("Generic", "g1", 1));
    let _dir = home(Some(&user));
    let exe = tempfile::tempdir().unwrap();
    let system = format!(
        "<inputList>{}{}</inputList>",
        entry("Xbox 360 Controller", XBOX_GUID, 5),
        entry("Generic", "g2", 6),
    );
    std::fs::write(exe.path().join("es_input.cfg"), system).unwrap();
    let (home_path, _) = file_system_util::test_state();
    file_system_util::restore_test_state((home_path, exe.path().to_str().unwrap().to_owned()));
    assert_eq!(
        get_system_config_path(),
        format!("{}/es_input.cfg", exe.path().display())
    );

    let (source, _log) = FakeSource::new(
        vec![xbox(0), pad(1, "Generic", "g2"), pad(2, "Generic", "g3")],
        vec![],
    );
    init(source);
    // only in the system file
    assert_eq!(a_button(0), Some(5));
    // the system file's exact entry beats the user's approximate one
    assert_eq!(a_button(1), Some(6));
    // the user's approximate entry (same name) beats the system's
    assert_eq!(a_button(2), Some(1));
    drop(deinit());
}

#[test]
fn trigger_axes_are_relative_to_their_resting_value() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let (mut source, _log) = FakeSource::new(vec![xbox(0)], vec![]);
    // the triggers (axes 2 and 5) rest at their minimum
    source.axes = vec![0, 0, -32768, 0, 0, -32768];
    init(source);
    let rec = push_recorder();
    let trigger = |value| Event::JoyAxisMotion {
        which: 0,
        axis: 2,
        value,
    };
    // resting: no input (ES saw -32768 as a "left" press)
    assert!(!parse_event(&trigger(-32768)));
    assert!(!parse_event(&trigger(-20000)));
    // half pressed
    assert!(parse_event(&trigger(0)));
    assert!(parse_event(&trigger(-32768)));
    assert_eq!(
        take(&rec),
        [
            "Xbox 360 Controller 0 Axis 2+ 1=lefttrigger",
            "Xbox 360 Controller 0 Axis 2- 0=lefttrigger",
        ]
    );
    drop(deinit());
}

#[test]
fn hotplug_toasts_name_the_new_and_removed_pads() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let (source, _log) = FakeSource::new(vec![xbox(0), pad(1, "  New pad ", "g")], vec![]);
    init(source);
    let _ = crate::core::window::take_posted();
    // a pad present at startup: its second "added" event is no news
    parse_event(&Event::JoyDeviceAdded { device_index: 0 });
    // a new one
    parse_event(&Event::JoyDeviceRemoved { which: 1 });
    parse_event(&Event::JoyDeviceAdded { device_index: 1 });
    let messages: Vec<String> = crate::core::window::take_posted()
        .map(|p| p.messages.into_iter().map(|(m, _)| m).collect())
        .unwrap_or_default();
    assert_eq!(
        messages,
        [
            "\u{F11B} New pad disconnected",
            "\u{F11B} New pad connected"
        ]
    );

    settings::set_bool("ShowControllerNotifications", false);
    parse_event(&Event::JoyDeviceRemoved { which: 1 });
    assert!(crate::core::window::take_posted().is_none());
    drop(deinit());
}

#[test]
fn first_joystick_only_ignores_the_other_players() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let (source, _log) = FakeSource::new(vec![xbox(0), xbox(1)], vec![]);
    init(source);
    let rec = push_recorder();
    let press = |which| Event::JoyButtonDown { which, button: 0 };

    parse_event(&press(0));
    parse_event(&press(1));
    assert_eq!(take(&rec).len(), 2);

    settings::set_bool("FirstJoystickOnly", true);
    parse_event(&press(0));
    parse_event(&press(1));
    assert_eq!(take(&rec), ["Xbox 360 Controller 0 Button 0 1=a"]);

    // player 1 is given the second pad
    settings::set_string("INPUT P1PATH", "0001@030003f05e0400008e02000014010000");
    compute_last_known_players_device_indexes();
    assert_eq!(
        last_known_players_device_indexes()[0],
        Some(PlayerDeviceInfo {
            index: 1,
            device_id: 1,
            is_wheel: false
        })
    );
    parse_event(&press(0));
    parse_event(&press(1));
    assert_eq!(take(&rec), ["Xbox 360 Controller 1 Button 0 1=a"]);
    // the keyboard is not a joystick
    parse_event(&Event::KeyDown {
        keycode: 13,
        repeat: false,
    });
    assert_eq!(take(&rec).len(), 1);
    drop(deinit());
}

#[test]
fn unknown_pads_are_configured_from_a_gamecontrollerdb_file() {
    let _home = test_home_lock();
    let dir = home(None);
    let guid = "03000000aaaa0000bbbb000000000000";
    std::fs::write(
        dir.path().join(".emulationstation/gamecontrollerdb.txt"),
        format!(
            "# comment\n{guid},Pad,a:b9,platform:Windows,\n\
             {guid},Pad,a:b0,b:b1,x:b2,y:b3,back:b6,start:b7,leftshoulder:b4,\
             dpup:h0.1,dpdown:h0.4,leftx:a0,lefty:a1,lefttrigger:a2,guide:b8,platform:Linux,\n"
        ),
    )
    .unwrap();
    let (source, _log) = FakeSource::new(vec![pad(0, "Pad", guid)], vec![]);
    init(source);
    let config = get_input_config_by_device(0).unwrap();
    let get = |name| {
        config
            .get_input_by_name(name)
            .map(|i| (i.r#type, i.id, i.value))
    };
    // SDL's south button is ES's "b"
    assert_eq!(get("b"), Some((InputType::Button, 0, 1)));
    assert_eq!(get("a"), Some((InputType::Button, 1, 1)));
    assert_eq!(get("y"), Some((InputType::Button, 2, 1)));
    assert_eq!(get("x"), Some((InputType::Button, 3, 1)));
    assert_eq!(get("up"), Some((InputType::Hat, 0, 1)));
    assert_eq!(get("leftanalogleft"), Some((InputType::Axis, 0, -1)));
    assert_eq!(get("leftanalogright"), Some((InputType::Axis, 0, 1)));
    assert_eq!(get("leftanalogup"), Some((InputType::Axis, 1, -1)));
    assert_eq!(get("lefttrigger"), Some((InputType::Axis, 2, 1)));
    // select is the hotkey
    assert_eq!(get("hotkeyenable"), Some((InputType::Button, 6, 1)));
    // saved like a configuration made in ES's screen
    let saved = read(&get_config_path());
    assert!(saved.contains("deviceGUID=\"03000000aaaa0000bbbb000000000000\""));
    assert!(
        saved.contains("<input name=\"leftanalogright\" type=\"axis\" id=\"0\" value=\"1\" />")
    );
    drop(deinit());
}

#[test]
fn players_are_sorted_by_their_usb_parent_and_wheels_known() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let tree = tempfile::tempdir().unwrap();
    sysfs::fake::add_event(
        tree.path(),
        3,
        false,
        "usb1/1-2",
        "E:ID_INPUT_WHEEL=1\n",
        Some("40"),
    );
    sysfs::fake::add_event(tree.path(), 4, false, "usb1/1-1", "E:ID_INPUT=1\n", None);
    sysfs::set_test_root(Some(tree.path().to_path_buf()));
    let (mut source, _log) = FakeSource::new(vec![xbox(0), xbox(1)], vec![]);
    source.paths = vec![
        Some("/dev/input/event3".to_owned()),
        Some("/dev/input/event4".to_owned()),
    ];
    init(source);

    let list = joysticks();
    assert_eq!(list[0].sort_path, "/sys/devices/platform/usb1/1-2");
    assert!(list[0].is_wheel && !list[1].is_wheel);
    assert_eq!(joystick_battery_level(0), Some(40));
    assert_eq!(joystick_battery_level(1), None);
    // player 1 is the pad on the first USB port
    let players = last_known_players_device_indexes();
    assert_eq!(players[0].as_ref().map(|p| p.device_id), Some(1));
    assert_eq!(
        players[1].as_ref().map(|p| (p.device_id, p.is_wheel)),
        Some((0, true))
    );
    assert_eq!(
        player_input_configs()
            .iter()
            .map(|c| c.get_device_id())
            .collect::<Vec<_>>(),
        [1, 0]
    );
    // the players' controllers use the same path
    assert_eq!(
        configured_joysticks()[0].path,
        "/sys/devices/platform/usb1/1-2"
    );
    sysfs::set_test_root(None);
    drop(deinit());
}

#[test]
fn guns_and_mouse_have_fixed_configurations() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let (source, _log) = FakeSource::new(vec![], vec![]);
    init(source);
    let gun = get_input_config_by_device(DEVICE_GUN).unwrap();
    assert_eq!(
        gun.get_input_by_name("start"),
        Some(Input::new(DEVICE_GUN, InputType::Button, 0x112, 1, true))
    );
    assert_eq!(gun.get_input_by_name("up").map(|i| i.id), Some(0x105));
    let mouse = get_input_config_by_device(DEVICE_MOUSE).unwrap();
    assert_eq!(mouse.get_input_by_name("a").map(|i| i.id), Some(1));
    assert_eq!(mouse.get_input_by_name("b").map(|i| i.id), Some(3));
    // neither counts as a configured device
    assert_eq!(get_num_configured_devices(), 1);
    assert_eq!(get_hat_count_by_device(0), -1);
    drop(deinit());
    assert!(get_input_config_by_device(DEVICE_GUN).is_none());
}

#[test]
fn an_unknown_pad_takes_main_s_gamecontrollerdb_entry_in_mister_mode() {
    use crate::app::mister::system::input_map::gcdb::{GCDB_DIR, GCDB_FILE, gcdb_guid};
    let _home = test_home_lock();
    let _dir = home(Some(&keyboard_only()));
    // no mapping file, but Main's gamecontrollerdb knows the pad
    let tree = mister_map::test_tree(None);
    let dir = tree.path().join("media/fat").join(GCDB_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(GCDB_FILE),
        format!(
            "{},Xbox 360 Controller,a:b0,b:b1,x:b2,y:b3,back:b6,guide:b8,start:b7,\
             leftshoulder:b4,rightshoulder:b5,dpup:h0.1,dpdown:h0.4,dpleft:h0.8,\
             dpright:h0.2,leftx:a0,lefty:a1,rightx:a3,righty:a4,lefttrigger:a2,\
             righttrigger:a5,platform:Linux,\n",
            gcdb_guid(3, 0x045e, 0x028e, 0x0114)
        ),
    )
    .unwrap();
    init(described_xbox(0));
    let pad = get_input_config_by_device(0).unwrap();
    assert!(pad.is_configured());
    // MiSTer's A is the east button, ES's "a"
    assert_eq!(
        pad.get_input_by_name("a"),
        Some(Input::new(0, InputType::Button, 1, 1, true))
    );
    assert!(read(&get_config_path()).contains(XBOX_GUID));
    drop(deinit());
    mister_map::set_test_env(None);
}

// Wave 6 (H): es_input.cfg parsed once ----------------------------------------

#[test]
fn es_input_cfg_is_parsed_once_for_every_device() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    // the pad present at start-up also sends "device added" (not opened
    // again), and an unknown pad is looked up four times
    let unknown = pad(1, "Unknown pad", "ffff0000000000000000000000000000");
    let (source, _log) = FakeSource::new(
        vec![xbox(0), unknown],
        vec![Event::JoyDeviceAdded { device_index: 0 }],
    );
    let before = input_files::parses();
    init(source);
    while let Some(ev) = poll_event() {
        parse_event(&ev);
    }
    // keyboard, CEC (exact, then approximate), the pad, the unknown
    // pad (exact and approximate): one parse of the user's file (the
    // system-wide one does not exist)
    assert_eq!(input_files::parses() - before, 1);
    assert_eq!(input_files::kept(), 1);
    assert_eq!(a_button(0), Some(0));
    assert_eq!(a_button(1), None);
    assert!(
        get_input_config_by_device(DEVICE_KEYBOARD)
            .unwrap()
            .is_configured()
    );
    drop(deinit());
}

#[test]
fn a_changed_es_input_cfg_is_read_again() {
    let _home = test_home_lock();
    let first = format!("<inputList>{}</inputList>", entry("Pad", "g1", 1));
    let _dir = home(Some(&first));
    let (source, _log) = FakeSource::new(vec![pad(0, "Pad", "g1"), pad(1, "Pad", "g1")], vec![]);
    init(source);
    assert_eq!(a_button(0), Some(1));
    // another program rewrites the file: the next lookup sees it
    std::fs::write(
        get_config_path(),
        format!("<inputList>{}</inputList>", entry("Pad", "g1", 12)),
    )
    .unwrap();
    let before = input_files::parses();
    // (plugged again: an open pad's "device added" is not read again)
    let replug = || {
        parse_event(&Event::JoyDeviceRemoved { which: 1 });
        parse_event(&Event::JoyDeviceAdded { device_index: 1 });
    };
    replug();
    assert_eq!(input_files::parses() - before, 1);
    assert_eq!(a_button(1), Some(12));
    // unchanged: no parse
    replug();
    assert_eq!(input_files::parses() - before, 1);
    // writing a configuration forgets the kept file
    let config = get_input_config_by_device(1).unwrap();
    config.map_input("b", Input::new(1, InputType::Button, 4, 1, true));
    write_device_config(&config);
    assert_eq!(input_files::kept(), 1);
    assert_eq!(input_files::parses() - before, 2);
    assert_eq!(config.get_input_by_name("b").map(|i| i.id), Some(4));
    drop(deinit());
}

#[test]
fn a_large_es_input_cfg_is_not_kept() {
    let _home = test_home_lock();
    let padding = " ".repeat(input_files::MAX_KEPT_BYTES as usize);
    let cfg = format!("<inputList>{padding}{}</inputList>", entry("Pad", "g1", 7));
    let _dir = home(Some(&cfg));
    let (source, _log) = FakeSource::new(vec![pad(0, "Pad", "g1")], vec![]);
    let before = input_files::parses();
    init(source);
    assert_eq!(a_button(0), Some(7));
    // parsed for each lookup, as before: the pad, then the keyboard and
    // CEC (not in the file) exactly and approximately
    assert_eq!(input_files::parses() - before, 5);
    assert_eq!(input_files::kept(), 0);
    drop(deinit());
}

/// The original lookup: the document parsed and searched in place.
fn entries_in_document(text: &str) -> Result<Vec<Element>, &'static str> {
    let mut doc = Document::new();
    let res = doc.load_string(text);
    if !res.ok() {
        return Err(res.description());
    }
    Ok(doc.child("inputList").map_or_else(Vec::new, |root| {
        root.elements_named("inputConfig").cloned().collect()
    }))
}

#[test]
fn kept_entries_are_the_ones_the_document_gives() {
    let texts = [
        es_input_cfg(),
        format!(
            "<?xml version=\"1.0\"?>\n<other/>\n<inputList>\n<inputAction type=\"onfinish\"><command>x</command></inputAction>\n{}\n<!-- c -->\n<keep/>{}\n</inputList>\n<inputList>{}</inputList>",
            entry("A", "g1", 1),
            entry("B", "g2", 2),
            entry("C", "g3", 3)
        ),
        // text, CDATA and nested elements inside an entry are copied too
        "<inputList><inputConfig deviceGUID=\"g\" deviceName=\"n\">t<![CDATA[c]]>\
         <input name=\"a\" type=\"button\" id=\"1\" value=\"1\"><x y=\"z\"/></input>\
         </inputConfig></inputList>"
            .to_owned(),
        "<somethingElse />".to_owned(),
        "<inputList></inputList>".to_owned(),
        "<inputList><broken".to_owned(),
        String::new(),
    ];
    for text in &texts {
        let mut dom = XmlDocument::new();
        let res = dom.load_string(text);
        assert_eq!(
            input_config_entries(&dom, &res),
            entries_in_document(text),
            "{text}"
        );
    }
}

#[test]
fn axis_resting_values_are_kept_per_guid() {
    let _home = test_home_lock();
    let _dir = home(Some(&es_input_cfg()));
    let guid = "axes0000000000000000000000000000";
    let mut two = pad(0, "Two axes", guid);
    two.num_axes = 2;
    let mut six = pad(1, "Six axes", guid);
    six.num_axes = 6;
    let (mut source, _log) = FakeSource::new(vec![two], vec![]);
    source.axes = vec![1, 2, 3, 4, 5, 6];
    init(source);
    assert_eq!(
        with(|s| s.axis_initial_values.get(guid).cloned()),
        Some(vec![1, 2])
    );
    drop(deinit());
    // a pad of the same GUID with more axes adds the missing ones only
    let (mut source, _log) = FakeSource::new(vec![six], vec![]);
    source.axes = vec![-1, -2, -3, -4, -5, -6];
    init(source);
    assert_eq!(
        with(|s| s.axis_initial_values.get(guid).cloned()),
        Some(vec![1, 2, -3, -4, -5, -6])
    );
    drop(deinit());
}
