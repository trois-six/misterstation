//! Characterization tests of the `InputManager` port: a fake event source
//! plays SDL's role and a recording GUI sits on the window stack.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use super::*;
use crate::core::backend::evdev::{AbsInfo, DeviceCaps, InputId};
use crate::core::backend::hat;
use crate::core::backend::keycodes::{SDLK_BACKSPACE, SDLK_F4, SDLK_a};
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
    fn close_joystick(&mut self, id: JoystickId) {
        self.log.borrow_mut().closed.push(id);
    }
    fn joystick_axis(&mut self, _id: JoystickId, _axis: i32) -> i16 {
        0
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
    // ES quirk: + to - without going through the dead zone is no input
    assert!(!parse_event(&axis(-30000)));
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
    assert!(!parse_event(&Event::TextInput {
        text: "é".to_owned()
    }));
    assert_eq!(take(&rec), ["text \"é\""]);

    // quit is not an input
    assert!(!parse_event(&Event::Quit));
    assert!(take(&rec).is_empty());

    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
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
    // ES quirk: opened a second time, with a fresh config and axis values,
    // so the held axis is reported again
    assert!(parse_event(&Event::JoyDeviceAdded { device_index: 0 }));
    assert_eq!(log.borrow().opened, [0, 0]);
    assert_eq!(get_num_joysticks(), 1);
    assert!(!Rc::ptr_eq(&first, &get_input_config_by_device(0).unwrap()));
    assert!(parse_event(&push));
    assert_eq!(
        take(&rec),
        [
            "Xbox 360 Controller 0 Axis 1- -1=leftanalogup",
            "Xbox 360 Controller 0 Axis 1- -1=leftanalogup",
        ]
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

    // an unreadable file is replaced
    std::fs::write(get_config_path(), "<inputList><broken").unwrap();
    write_device_config(&pad);
    assert!(read(&get_config_path()).starts_with("<?xml version=\"1.0\"?>\n<inputList>\n"));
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
                unsafe { on_key_press(std::ptr::null_mut(), &key) };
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

    // removed joysticks are forgotten
    parse_event(&Event::JoyDeviceRemoved { which: 0 });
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

/// A wired Xbox 360 pad as the `xpad` driver exposes it (SDL numbering of
/// the ES configurations above).
fn xbox360_caps() -> DeviceCaps {
    let absinfo = |minimum, maximum, fuzz, flat| AbsInfo {
        value: 0,
        minimum,
        maximum,
        fuzz,
        flat,
        resolution: 0,
    };
    let stick = absinfo(-32768, 32767, 16, 128);
    let trigger = absinfo(0, 255, 0, 0);
    let mut caps = DeviceCaps::default();
    for b in [
        0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e,
    ] {
        caps = caps.with_key(b);
    }
    caps = caps
        .with_abs(0x00, stick)
        .with_abs(0x01, stick)
        .with_abs(0x02, trigger)
        .with_abs(0x03, stick)
        .with_abs(0x04, stick)
        .with_abs(0x05, trigger)
        .with_abs(0x10, absinfo(-1, 1, 0, 0))
        .with_abs(0x11, absinfo(-1, 1, 0, 0));
    caps.id = InputId {
        bustype: 0x03,
        vendor: 0x045e,
        product: 0x028e,
        version: 0x0114,
    };
    caps
}

/// MiSTer mode on a fake tree: Main's root is `<tree>/media/fat`.
fn mister_tree(map: Option<&MainMap>) -> tempfile::TempDir {
    use crate::app::mister::system::Roots;
    use crate::app::mister::system::input_map::identity::DeviceIdentity;
    let tree = tempfile::tempdir().unwrap();
    let inputs = tree.path().join("media/fat/config/inputs");
    std::fs::create_dir_all(&inputs).unwrap();
    if let Some(map) = map {
        std::fs::write(inputs.join("input_045e_028e_v3.map"), map.to_bytes()).unwrap();
    }
    let identity = DeviceIdentity {
        bustype: 3,
        vendor: 0x045e,
        product: 0x028e,
        version: 0x0114,
        ..DeviceIdentity::default()
    };
    mister_map::set_test_env(Some((Roots::under(tree.path()), identity)));
    tree
}

fn described_xbox(instance_id: JoystickId) -> Box<FakeSource> {
    let (mut source, _log) = FakeSource::new(vec![xbox(instance_id)], vec![]);
    source.described = vec![(
        instance_id,
        std::path::PathBuf::from("/dev/input/event3"),
        xbox360_caps(),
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
    let _tree = mister_tree(Some(&MainMap::main_default()));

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
    let _tree = mister_tree(None);
    init(described_xbox(0));
    assert!(!get_input_config_by_device(0).unwrap().is_configured());
    drop(deinit());

    // a file without "A": ES's screen is still needed
    let mut map = MainMap::main_default();
    map.0[slot::A] = 0;
    let _tree = mister_tree(Some(&map));
    init(described_xbox(0));
    assert!(!get_input_config_by_device(0).unwrap().is_configured());
    assert!(!read(&get_config_path()).contains(XBOX_GUID));
    drop(deinit());

    // not MiSTer mode: never read
    mister_map::set_test_env(None);
    let _tree = mister_tree(Some(&MainMap::main_default()));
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
    let tree = mister_tree(None);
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
