//! Characterization tests: expected values are what SDL 2.26.5 computes for
//! the same kernel data (see `docs/porting/backend-native.md`).

use super::*;
use crate::core::backend::keycodes::*;

const BTN_SOUTH: usize = 0x130;
const BTN_EAST: usize = 0x131;
const BTN_NORTH: usize = 0x133;
const BTN_WEST: usize = 0x134;
const BTN_TL: usize = 0x136;
const BTN_TR: usize = 0x137;
const BTN_SELECT: usize = 0x13a;
const BTN_START: usize = 0x13b;
const BTN_MODE: usize = 0x13c;
const BTN_THUMBL: usize = 0x13d;
const BTN_THUMBR: usize = 0x13e;
const ABS_HAT0Y: usize = 0x11;
const ABS_HAT1X: usize = 0x12;
const ABS_HAT1Y: usize = 0x13;
const ABS_PRESSURE: usize = 0x18;
const ABS_MISC: usize = 0x28;

fn absinfo(minimum: i32, maximum: i32, fuzz: i32, flat: i32) -> AbsInfo {
    AbsInfo {
        value: 0,
        minimum,
        maximum,
        fuzz,
        flat,
        resolution: 0,
    }
}

/// A wired Xbox 360 pad as the `xpad` driver exposes it.
fn xbox360() -> DeviceCaps {
    let stick = absinfo(-32768, 32767, 16, 128);
    let trigger = absinfo(0, 255, 0, 0);
    let mut caps = DeviceCaps::default();
    for b in [
        BTN_SOUTH, BTN_EAST, BTN_NORTH, BTN_WEST, BTN_TL, BTN_TR, BTN_SELECT, BTN_START, BTN_MODE,
        BTN_THUMBL, BTN_THUMBR,
    ] {
        caps = caps.with_key(b);
    }
    caps = caps
        .with_abs(ABS_X, stick)
        .with_abs(ABS_Y, stick)
        .with_abs(ABS_Z, trigger)
        .with_abs(ABS_RX, stick)
        .with_abs(ABS_RY, stick)
        .with_abs(ABS_RZ, trigger)
        .with_abs(ABS_HAT0X, absinfo(-1, 1, 0, 0))
        .with_abs(ABS_HAT0Y, absinfo(-1, 1, 0, 0));
    caps.id = InputId {
        bustype: 0x03,
        vendor: 0x045e,
        product: 0x028e,
        version: 0x0114,
    };
    caps.name = b"Microsoft X-Box 360 pad".to_vec();
    caps
}

/// The ubiquitous DragonRise "Generic USB Joystick" (0079:0006).
fn dragonrise() -> DeviceCaps {
    let axis = absinfo(0, 255, 0, 15);
    let mut caps = DeviceCaps::default();
    for b in 0x120..0x12c {
        caps = caps.with_key(b);
    }
    caps = caps
        .with_abs(ABS_X, axis)
        .with_abs(ABS_Y, axis)
        .with_abs(ABS_Z, axis)
        .with_abs(ABS_RX, axis)
        .with_abs(ABS_RZ, axis)
        .with_abs(ABS_HAT0X, absinfo(-1, 1, 0, 0))
        .with_abs(ABS_HAT0Y, absinfo(-1, 1, 0, 0));
    caps.id = InputId {
        bustype: 0x03,
        vendor: 0x0079,
        product: 0x0006,
        version: 0x0110,
    };
    caps.name = b"DragonRise Inc.   Generic   USB  Joystick  ".to_vec();
    caps
}

fn open(caps: &DeviceCaps) -> Joystick {
    let (name, guid) = identify_joystick(caps).expect("joystick");
    Joystick::new(7, String::from_utf8(name).unwrap(), guid, caps)
}

#[test]
fn crc16_matches_sdl() {
    assert_eq!(crc16(0, b""), 0);
    assert_eq!(crc16(0, b"Xbox 360 Controller"), 0xf003);
}

#[test]
fn xbox360_identity_matches_sdl_2_26() {
    let caps = xbox360();
    let (name, guid) = identify_joystick(&caps).unwrap();
    // GuessControllerName replaces the kernel name.
    assert_eq!(name, b"Xbox 360 Controller");
    assert_eq!(guid_to_string(&guid), "030003f05e0400008e02000014010000");
    let j = open(&caps);
    let info = j.info();
    assert_eq!((info.num_buttons, info.num_axes, info.num_hats), (11, 6, 1));
    assert_eq!((info.vendor, info.product), (0x045e, 0x028e));
}

#[test]
fn xbox360_numbering_matches_es_configs() {
    let j = open(&xbox360());
    let c = &j.config;
    // a b x y lb rb back start guide l3 r3
    let buttons: Vec<u8> = [
        BTN_SOUTH, BTN_EAST, BTN_NORTH, BTN_WEST, BTN_TL, BTN_TR, BTN_SELECT, BTN_START, BTN_MODE,
        BTN_THUMBL, BTN_THUMBR,
    ]
    .iter()
    .map(|&b| c.button_of(b).unwrap())
    .collect();
    assert_eq!(buttons, (0..11).collect::<Vec<u8>>());
    let axes: Vec<Option<u8>> = [ABS_X, ABS_Y, ABS_Z, ABS_RX, ABS_RY, ABS_RZ, ABS_HAT0X]
        .iter()
        .map(|&a| c.axis_of(a))
        .collect();
    assert_eq!(
        axes,
        vec![Some(0), Some(1), Some(2), Some(3), Some(4), Some(5), None]
    );
    assert_eq!(c.hat_of(0), Some(0));
}

#[test]
fn generic_usb_pad_identity() {
    let caps = dragonrise();
    assert_eq!(
        guess_device_class(&caps) & devclass::JOYSTICK,
        devclass::JOYSTICK
    );
    let (name, guid) = identify_joystick(&caps).unwrap();
    assert_eq!(name, b"DragonRise Inc. Generic USB Joystick");
    assert_eq!(guid_to_string(&guid), "03002061790000000600000010010000");
    let j = open(&caps);
    assert_eq!(
        (j.config.nbuttons, j.config.naxes, j.config.nhats),
        (12, 5, 1)
    );
    // BTN_TRIGGER (0x120) is button 0, BTN_BASE6 (0x12b) button 11.
    assert_eq!(j.config.button_of(0x120), Some(0));
    assert_eq!(j.config.button_of(0x12b), Some(11));
    assert_eq!(j.config.axis_of(ABS_RZ), Some(4));
}

#[test]
fn buttons_below_btn_joystick_come_last() {
    let caps = DeviceCaps::default()
        .with_key(0x110) // BTN_LEFT
        .with_key(0x2c0) // BTN_TRIGGER_HAPPY1
        .with_key(BTN_SOUTH)
        .with_abs(ABS_X, absinfo(-1, 1, 0, 0));
    let c = JoyConfig::new(&caps);
    assert_eq!(c.button_of(BTN_SOUTH), Some(0));
    assert_eq!(c.button_of(0x2c0), Some(1));
    assert_eq!(c.button_of(0x110), Some(2));
}

#[test]
fn names_follow_sdl_create_joystick_name() {
    assert_eq!(
        create_joystick_name(0x1532, 0x1000, b"Razer Razer Raiju"),
        b"Razer Raiju"
    );
    assert_eq!(
        create_joystick_name(0x0f0d, 0x1000, b"HORI CO.,LTD. HORIPAD S"),
        b"HORIPAD S"
    );
    assert_eq!(
        create_joystick_name(0x0738, 0x1000, b"Mad Catz Inc. Fight Pad"),
        b"Mad Catz Fight Pad"
    );
    assert_eq!(
        create_joystick_name(0x1234, 0x1000, b"  Pad  X  "),
        b"Pad X"
    );
    assert_eq!(create_joystick_name(0x054c, 0x0268, b""), b"PS3 Controller");
    assert_eq!(create_joystick_name(0x1234, 0x5678, b""), b"0x1234/0x5678");
    assert_eq!(create_joystick_name(0, 0, b""), b"Controller");
    assert_eq!(
        create_joystick_name(0x045e, 0x02ea, b"Microsoft X-Box One S pad"),
        b"Xbox One S Controller"
    );
}

#[test]
fn guid_without_vendor_embeds_the_name() {
    let guid = create_joystick_guid(0x19, 0, 0, 0, b"Some Pad Name Long", 0, 0);
    let crc = crc16(0, b"Some Pad Name Long").to_le_bytes();
    assert_eq!(&guid[..4], &[0x19, 0, crc[0], crc[1]]);
    assert_eq!(&guid[4..15], b"Some Pad Na");
    assert_eq!(guid[15], 0);
    assert_eq!(joystick_guid_info(&guid).0, 0);
}

#[test]
fn ignored_devices() {
    let mut caps = xbox360();
    caps.name = b"Sony Interactive Entertainment Wireless Controller Motion Sensors".to_vec();
    caps.id.vendor = 0x054c;
    caps.id.product = 0x09cc;
    assert!(identify_joystick(&caps).is_none());
    // Blacklisted Microsoft keyboard transceiver.
    let mut caps = xbox360();
    caps.id.vendor = 0x045e;
    caps.id.product = 0x0745;
    assert!(identify_joystick(&caps).is_none());
}

#[test]
fn device_classes() {
    let mut kbd = DeviceCaps::default();
    for k in 1..=88 {
        kbd = kbd.with_key(k);
    }
    assert_eq!(guess_device_class(&kbd), devclass::KEYBOARD);
    assert!(is_keyboard(&kbd));
    assert!(identify_joystick(&kbd).is_none());

    let mouse = DeviceCaps::default()
        .with_key(0x110)
        .with_rel(REL_X)
        .with_rel(REL_Y);
    assert_eq!(guess_device_class(&mouse), devclass::MOUSE);

    let accel = DeviceCaps::default()
        .with_abs(ABS_X, absinfo(-100, 100, 0, 0))
        .with_abs(ABS_Y, absinfo(-100, 100, 0, 0))
        .with_abs(ABS_Z, absinfo(-100, 100, 0, 0));
    assert_eq!(guess_device_class(&accel), devclass::ACCELEROMETER);

    // A pad that also has keyboard keys is a joystick, not a keyboard.
    let pad = xbox360().with_key(30);
    assert!(!is_keyboard(&pad));
    assert!(identify_joystick(&pad).is_some());
}

#[test]
fn axis_correction_scales_like_sdl() {
    let stick = AxisCorrect::new(&absinfo(-32768, 32767, 0, 0));
    assert_eq!(stick.apply(-32768), -32768);
    assert_eq!(stick.apply(0), 0);
    assert_eq!(stick.apply(32767), 32767);
    let trigger = AxisCorrect::new(&absinfo(0, 255, 0, 0));
    assert_eq!(trigger.apply(0), -32768);
    assert_eq!(trigger.apply(128), 128);
    assert_eq!(trigger.apply(255), 32767);
    assert_eq!(trigger.apply(300), 32767);
    let small = AxisCorrect::new(&absinfo(0, 1023, 0, 0));
    assert_eq!(small.apply(512), 32);
    // min == max: the raw value, clamped.
    let flat = AxisCorrect::new(&absinfo(5, 5, 0, 0));
    assert_eq!(flat.apply(100_000), 32767);
    assert_eq!(flat.apply(-7), -7);
}

#[test]
fn digital_hat_positions() {
    let mut j = open(&xbox360());
    let mut out = VecDeque::new();
    j.handle_event(EV_ABS, ABS_HAT0X as u16, -1, &mut out);
    j.handle_event(EV_ABS, ABS_HAT0Y as u16, 1, &mut out);
    j.handle_event(EV_ABS, ABS_HAT0X as u16, 0, &mut out);
    j.handle_event(EV_ABS, ABS_HAT0X as u16, 0, &mut out);
    j.handle_event(EV_ABS, ABS_HAT0Y as u16, 0, &mut out);
    let values: Vec<u8> = out
        .iter()
        .map(|e| match e {
            Event::JoyHatMotion {
                which: 7,
                hat: 0,
                value,
            } => *value,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        values,
        vec![hat::LEFT, hat::LEFT | hat::DOWN, hat::DOWN, hat::CENTERED]
    );
}

#[test]
fn analog_looking_hat_uses_dead_zones() {
    // No fuzz/flat/resolution: SDL guesses "digital" and applies the 1/3
    // dead zone to the reported range.
    let caps = DeviceCaps::default()
        .with_key(BTN_SOUTH)
        .with_abs(ABS_X, absinfo(0, 255, 0, 0))
        .with_abs(ABS_Y, absinfo(0, 255, 0, 0))
        .with_abs(ABS_HAT0X, absinfo(-127, 127, 0, 0))
        .with_abs(ABS_HAT0Y, absinfo(-127, 127, 0, 0));
    let mut j = Joystick::new(1, "x".into(), [0; 16], &caps);
    assert_eq!(j.config.nhats, 1);
    let mut out = VecDeque::new();
    j.handle_event(EV_ABS, ABS_HAT0X as u16, 30, &mut out);
    assert!(out.is_empty());
    j.handle_event(EV_ABS, ABS_HAT0X as u16, 50, &mut out);
    assert_eq!(
        out.pop_front(),
        Some(Event::JoyHatMotion {
            which: 1,
            hat: 0,
            value: hat::RIGHT
        })
    );
    // With fuzz the hat axes are analog: they become axes 2 and 3.
    let caps = caps
        .with_abs(ABS_HAT0X, absinfo(-127, 127, 4, 0))
        .with_abs(ABS_HAT0Y, absinfo(-127, 127, 4, 0));
    let c = JoyConfig::new(&caps);
    assert_eq!((c.nhats, c.naxes), (0, 4));
    assert_eq!(c.axis_of(ABS_HAT0Y), Some(3));
}

#[test]
fn sdl_2_26_out_of_bounds_hat_lookup_is_reproduced() {
    // Hat 0 digital: has_hat[4] aliases hat_correct[0].use_deadzones, so
    // ABS_PRESSURE (0x18) is skipped; ABS_MISC (0x28) reads a field of the
    // (absent) hat 1 and survives.
    let caps = DeviceCaps::default()
        .with_key(BTN_SOUTH)
        .with_abs(ABS_X, absinfo(0, 255, 0, 0))
        .with_abs(ABS_Y, absinfo(0, 255, 0, 0))
        .with_abs(ABS_HAT0X, absinfo(-1, 1, 0, 0))
        .with_abs(ABS_HAT0Y, absinfo(-1, 1, 0, 0))
        .with_abs(ABS_PRESSURE, absinfo(0, 255, 0, 0))
        .with_abs(ABS_MISC, absinfo(0, 255, 0, 0));
    let c = JoyConfig::new(&caps);
    assert_eq!(c.naxes, 3);
    assert_eq!(c.axis_of(ABS_PRESSURE), None);
    assert_eq!(c.axis_of(ABS_MISC), Some(2));

    // Two digital hats: hats_indices[1] == 1 hides ABS_GAS and ABS_BRAKE.
    let caps = DeviceCaps::default()
        .with_key(BTN_SOUTH)
        .with_abs(ABS_X, absinfo(0, 255, 0, 0))
        .with_abs(ABS_Y, absinfo(0, 255, 0, 0))
        .with_abs(ABS_GAS, absinfo(0, 255, 0, 0))
        .with_abs(ABS_BRAKE, absinfo(0, 255, 0, 0))
        .with_abs(ABS_HAT0X, absinfo(-1, 1, 0, 0))
        .with_abs(ABS_HAT0Y, absinfo(-1, 1, 0, 0))
        .with_abs(ABS_HAT1X, absinfo(-1, 1, 0, 0))
        .with_abs(ABS_HAT1Y, absinfo(-1, 1, 0, 0));
    let c = JoyConfig::new(&caps);
    assert_eq!((c.naxes, c.nhats), (2, 2));
    assert_eq!(c.axis_of(ABS_GAS), None);
    // With a single hat they are there.
    let caps = DeviceCaps::default()
        .with_key(BTN_SOUTH)
        .with_abs(ABS_X, absinfo(0, 255, 0, 0))
        .with_abs(ABS_Y, absinfo(0, 255, 0, 0))
        .with_abs(ABS_GAS, absinfo(0, 255, 0, 0))
        .with_abs(ABS_HAT0X, absinfo(-1, 1, 0, 0))
        .with_abs(ABS_HAT0Y, absinfo(-1, 1, 0, 0));
    assert_eq!(JoyConfig::new(&caps).axis_of(ABS_GAS), Some(2));
}

#[test]
fn buttons_drop_repeats_and_duplicates() {
    let mut j = open(&xbox360());
    let mut out = VecDeque::new();
    j.handle_event(EV_KEY, BTN_EAST as u16, 1, &mut out);
    j.handle_event(EV_KEY, BTN_EAST as u16, 2, &mut out);
    j.handle_event(EV_KEY, BTN_EAST as u16, 1, &mut out);
    j.handle_event(EV_KEY, BTN_EAST as u16, 0, &mut out);
    j.handle_event(EV_KEY, 0x2c5, 1, &mut out); // not a button of this pad
    assert_eq!(
        Vec::from(out),
        vec![
            Event::JoyButtonDown {
                which: 7,
                button: 1
            },
            Event::JoyButtonUp {
                which: 7,
                button: 1
            },
        ]
    );
}

#[test]
fn axis_motion_waits_for_real_activity() {
    let mut j = open(&xbox360());
    let mut out = VecDeque::new();
    let mut state = DeviceState::default();
    state.abs[ABS_X] = Some(0);
    state.abs[ABS_Z] = Some(0);
    state.keys = Some([0; KEY_BYTES]);
    j.poll_all_values(&state, &mut out);
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(j.axis(2), -32768);
    // Jitter below SDL_JOYSTICK_AXIS_MAX / 80 is swallowed.
    j.handle_event(EV_ABS, ABS_X as u16, 300, &mut out);
    assert!(out.is_empty());
    // Real motion: the initial value is sent first.
    j.handle_event(EV_ABS, ABS_X as u16, 5000, &mut out);
    assert_eq!(
        Vec::from(out.split_off(0)),
        vec![
            Event::JoyAxisMotion {
                which: 7,
                axis: 0,
                value: 0
            },
            Event::JoyAxisMotion {
                which: 7,
                axis: 0,
                value: 5000
            },
        ]
    );
    j.handle_event(EV_ABS, ABS_X as u16, 5000, &mut out);
    assert!(out.is_empty());
    assert_eq!(j.axis(0), 5000);
    assert_eq!(j.axis(42), 0);
}

#[test]
fn trigger_resting_at_minimum_is_recentered() {
    // An axis first seen at -32768 that then reports a small value is
    // re-initialized (SDL's "initial_value <= -32767" rule).
    let mut j = open(&xbox360());
    let mut out = VecDeque::new();
    j.handle_event(EV_ABS, ABS_RX as u16, -32768, &mut out);
    j.handle_event(EV_ABS, ABS_RX as u16, 10, &mut out);
    assert!(out.is_empty());
    j.handle_event(EV_ABS, ABS_RX as u16, 20000, &mut out);
    assert_eq!(
        Vec::from(out),
        vec![
            Event::JoyAxisMotion {
                which: 7,
                axis: 3,
                value: 10
            },
            Event::JoyAxisMotion {
                which: 7,
                axis: 3,
                value: 20000
            },
        ]
    );
}

#[test]
fn two_axis_pads_are_centered_at_zero() {
    let caps = DeviceCaps::default()
        .with_key(BTN_SOUTH)
        .with_abs(ABS_X, absinfo(-1, 1, 0, 0))
        .with_abs(ABS_Y, absinfo(0, 255, 0, 0));
    let mut j = Joystick::new(3, "pad".into(), [0; 16], &caps);
    let mut out = VecDeque::new();
    // has_initial_value is preset to 0: a held direction at open is
    // reported (initial 0 first).
    let mut state = DeviceState::default();
    state.abs[ABS_X] = Some(-1);
    j.poll_all_values(&state, &mut out);
    assert_eq!(
        Vec::from(out),
        vec![
            Event::JoyAxisMotion {
                which: 3,
                axis: 0,
                value: 0
            },
            Event::JoyAxisMotion {
                which: 3,
                axis: 0,
                value: -32768
            },
        ]
    );
}

#[test]
fn the_state_at_open_is_the_rest_state() {
    // ES bug fixed: START held (or a GPIO input stuck "pressed") and a
    // d-pad held when the pad is opened are not presses, as with SDL
    let (_dir, mut src) = empty_source();
    let mut j = open(&xbox360());
    let mut state = DeviceState::default();
    let mut keys = [0u8; KEY_BYTES];
    keys[BTN_START / 8] |= 1 << (BTN_START % 8);
    state.keys = Some(keys);
    state.abs[ABS_HAT0Y] = Some(-1);
    j.absorb_state_at_open(&state);
    src.joysticks.push(j);
    assert!(src.queue.is_empty(), "{:?}", src.queue);
    // the releases are the first input
    let start = src.joysticks[0].config.button_of(BTN_START).unwrap();
    let mut out = VecDeque::new();
    src.joysticks[0].handle_event(EV_KEY, BTN_START as u16, 0, &mut out);
    src.joysticks[0].handle_event(EV_ABS, ABS_HAT0Y as u16, 0, &mut out);
    assert_eq!(
        Vec::from(out),
        vec![
            Event::JoyButtonUp {
                which: 7,
                button: start
            },
            Event::JoyHatMotion {
                which: 7,
                hat: 0,
                value: hat::CENTERED
            },
        ]
    );
}

#[test]
fn syn_dropped_skips_until_report_then_resyncs() {
    let mut j = open(&xbox360());
    let mut out = VecDeque::new();
    assert!(!j.handle_event(EV_SYN, SYN_DROPPED, 0, &mut out));
    assert!(!j.handle_event(EV_KEY, BTN_SOUTH as u16, 1, &mut out));
    assert!(out.is_empty());
    assert!(j.handle_event(EV_SYN, SYN_REPORT, 0, &mut out));
    j.handle_event(EV_KEY, BTN_SOUTH as u16, 1, &mut out);
    assert_eq!(out.len(), 1);
}

fn empty_source() -> (tempfile::TempDir, EvdevEventSource) {
    let dir = tempfile::tempdir().unwrap();
    let opts = EvdevOptions {
        input_dir: dir.path().to_path_buf(),
        sys_class_input: dir.path().join("sys"),
        keyboards: true,
        pointer_area: Some((640, 480)),
        ignored_names: Vec::new(),
        console: None,
    };
    let src = EvdevEventSource::new(opts);
    (dir, src)
}

/// Asserts that no input comes within `ms` milliseconds. A wake-up that
/// is not input ends the wait early with `Event::Other`, so the wait is
/// only timed when none came (the process-wide refresh wake-up is not
/// one: it belongs to the test holding the test lock, see
/// `power_saver::take_refresh_event`).
fn assert_no_input_within(src: &mut EvdevEventSource, ms: i32) {
    let t = Instant::now();
    match src.wait_event_timeout(ms) {
        None => assert!(t.elapsed() >= Duration::from_millis(ms as u64)),
        Some(Event::Other) => {}
        Some(e) => panic!("unexpected input {e:?}"),
    }
}

#[test]
fn empty_source_has_no_events() {
    let (_dir, mut src) = empty_source();
    assert!(src.inotify.is_some());
    assert_eq!(src.num_joysticks(), 0);
    assert!(matches!(src.poll_event(), None | Some(Event::Other)));
    assert_no_input_within(&mut src, 20);
    assert_eq!(src.open_joystick(0), None);
    assert_eq!(src.joystick_axis(0, 0), 0);
}

/// `SDL_EVDEV_Init`: the console's keymap is chosen (and the console
/// muted) when the source starts with keyboards, before any key event.
#[test]
fn the_console_is_opened_when_the_source_starts() {
    let (_dir, src) = empty_source();
    assert!(matches!(src.text_keymap, TextKeymap::Us));
    let dir = tempfile::tempdir().unwrap();
    let src = EvdevEventSource::new(EvdevOptions {
        input_dir: dir.path().to_path_buf(),
        sys_class_input: dir.path().join("sys"),
        keyboards: false,
        pointer_area: None,
        ignored_names: Vec::new(),
        console: None,
    });
    assert!(matches!(src.text_keymap, TextKeymap::NotOpened));
}

#[test]
fn non_input_files_are_ignored_on_hotplug() {
    let (dir, mut src) = empty_source();
    std::fs::write(dir.path().join("event3"), b"").unwrap();
    std::fs::write(dir.path().join("mouse0"), b"").unwrap();
    assert_no_input_within(&mut src, 20);
    assert_eq!(src.num_joysticks(), 0);
}

#[test]
fn keyboard_events_match_sdl() {
    let (_dir, mut src) = empty_source();
    const KEY_A: u32 = 30;
    const KEY_1: u32 = 2;
    const KEY_LEFTSHIFT: u32 = 42;
    const KEY_CAPSLOCK: u32 = 58;
    src.handle_key(KEY_A, 1);
    src.handle_key(KEY_A, 2);
    src.handle_key(KEY_A, 0);
    src.handle_key(KEY_A, 0);
    src.handle_key(KEY_LEFTSHIFT, 1);
    src.handle_key(KEY_1, 1);
    src.handle_key(KEY_LEFTSHIFT, 0);
    src.handle_key(KEY_CAPSLOCK, 1);
    src.handle_key(KEY_CAPSLOCK, 0);
    src.handle_key(KEY_A, 1);
    let down = |keycode, repeat| Event::KeyDown { keycode, repeat };
    let up = |keycode| Event::KeyUp { keycode };
    let text = |t: &str| Event::TextInput { text: t.into() };
    assert_eq!(
        Vec::from(src.queue.split_off(0)),
        vec![
            down(SDLK_a, false),
            text("a"),
            down(SDLK_a, true),
            text("a"),
            up(SDLK_a),
            down(SDLK_LSHIFT, false),
            down(SDLK_1, false),
            text("!"),
            up(SDLK_LSHIFT),
            down(SDLK_CAPSLOCK, false),
            up(SDLK_CAPSLOCK),
            down(SDLK_a, false),
            text("A"),
        ]
    );
    assert_eq!(src.mod_state(), kmod::CAPS);
    src.set_text_input(false);
    src.handle_key(KEY_A, 0);
    src.handle_key(KEY_A, 1);
    assert_eq!(
        Vec::from(src.queue.split_off(0)),
        vec![up(SDLK_a), down(SDLK_a, false)]
    );
}

fn fake_item(src: &mut EvdevEventSource, instance_id: i32, path: &str) {
    src.joylist.push(JoyItem {
        instance_id,
        path: PathBuf::from(path),
        name: "pad".into(),
        guid: [0; 16],
        devnum: instance_id as u64,
        caps: xbox360(),
    });
}

/// With a console, the text follows its keymap (every key event goes
/// through it, text input on or off); the key codes stay SDL's default
/// keymap's.
#[test]
fn text_follows_the_console_keymap() {
    let (_dir, mut src) = empty_source();
    let (kbd, _) = crate::core::backend::evdev_kbd::tests::french();
    src.text_keymap = TextKeymap::Console(Box::new(kbd));
    const KEY_Q: u32 = 16;
    const KEY_E: u32 = 18;
    const KEY_LEFTCTRL: u32 = 29;
    const KEY_LEFTSHIFT: u32 = 42;
    let text = |t: &str| Event::TextInput { text: t.into() };
    src.handle_key(KEY_Q, 1);
    src.handle_key(KEY_Q, 0);
    // a control character is not text
    src.handle_key(KEY_LEFTCTRL, 1);
    src.handle_key(KEY_E, 1);
    src.handle_key(KEY_E, 0);
    src.handle_key(KEY_LEFTCTRL, 0);
    assert_eq!(
        Vec::from(src.queue.split_off(0)),
        vec![
            Event::KeyDown {
                keycode: SDLK_q,
                repeat: false
            },
            text("a"),
            Event::KeyUp { keycode: SDLK_q },
            Event::KeyDown {
                keycode: SDLK_LCTRL,
                repeat: false
            },
            Event::KeyDown {
                keycode: SDLK_e,
                repeat: false
            },
            Event::KeyUp { keycode: SDLK_e },
            Event::KeyUp {
                keycode: SDLK_LCTRL
            },
        ]
    );
    // Shift pressed while text input is off still counts
    src.set_text_input(false);
    src.handle_key(KEY_LEFTSHIFT, 1);
    src.set_text_input(true);
    src.queue.clear();
    src.handle_key(KEY_Q, 1);
    assert_eq!(src.queue.back(), Some(&text("A")));
}

/// Without a console (the tests' options), the kernel's US keymap.
#[test]
fn text_without_a_console_is_us() {
    let (_dir, mut src) = empty_source();
    src.handle_key(16, 1);
    assert!(matches!(src.text_keymap, TextKeymap::Us));
    assert_eq!(
        src.queue.back(),
        Some(&Event::TextInput { text: "q".into() })
    );
}

/// `SDL_JoystickGetDeviceInstanceID`: the input manager knows a
/// joystick is open without opening it again.
#[test]
fn device_indexes_report_their_instance_ids() {
    let (_dir, mut src) = empty_source();
    fake_item(&mut src, 100, "/x/event1");
    fake_item(&mut src, 101, "/x/event2");
    assert_eq!(src.joystick_instance_id(0), Some(100));
    assert_eq!(src.joystick_instance_id(1), Some(101));
    assert_eq!(src.joystick_instance_id(2), None);
    assert_eq!(src.joystick_instance_id(-1), None);
}

#[test]
fn removal_fixes_up_queued_add_events() {
    let (_dir, mut src) = empty_source();
    fake_item(&mut src, 100, "/x/event1");
    fake_item(&mut src, 101, "/x/event2");
    src.queue
        .push_back(Event::JoyDeviceAdded { device_index: 0 });
    src.queue
        .push_back(Event::JoyDeviceAdded { device_index: 1 });
    src.maybe_remove_device(Path::new("/x/event1"));
    assert_eq!(src.num_joysticks(), 1);
    assert_eq!(
        Vec::from(src.queue.split_off(0)),
        vec![
            Event::JoyDeviceAdded { device_index: 0 },
            Event::JoyDeviceRemoved { which: 100 },
        ]
    );
}

#[test]
fn removing_an_open_joystick_recenters_it_first() {
    let (_dir, mut src) = empty_source();
    fake_item(&mut src, 5, "/x/event1");
    let mut j = Joystick::new(5, "pad".into(), [0; 16], &xbox360());
    j.path = Some(PathBuf::from("/x/event1"));
    let mut out = VecDeque::new();
    j.handle_event(EV_KEY, BTN_SOUTH as u16, 1, &mut out);
    j.handle_event(EV_ABS, ABS_HAT0Y as u16, -1, &mut out);
    src.joysticks.push(j);
    // ES opens it twice (init + JOYDEVICEADDED) like SDL's ref count.
    src.joysticks[0].ref_count = 2;
    src.maybe_remove_device(Path::new("/x/event1"));
    assert_eq!(
        Vec::from(src.queue.split_off(0)),
        vec![
            Event::JoyButtonUp {
                which: 5,
                button: 0
            },
            Event::JoyHatMotion {
                which: 5,
                hat: 0,
                value: hat::CENTERED
            },
            Event::JoyDeviceRemoved { which: 5 },
        ]
    );
    src.close_joystick(5);
    assert_eq!(src.joysticks.len(), 1);
    src.close_joystick(5);
    assert!(src.joysticks.is_empty());
}

#[test]
fn device_order_prefers_js_numbers() {
    let mut v = vec![(5, -1), (3, 1), (2, -1), (9, 0)];
    v.sort_by(|a, b| sort_entries(*a, *b));
    assert_eq!(v, vec![(9, 0), (3, 1), (2, -1), (5, -1)]);
    assert_eq!(atoi(b"12x"), 12);
    assert!(EvdevEventSource::is_event_node(b"event12"));
    assert!(!EvdevEventSource::is_event_node(b"event"));
    assert!(!EvdevEventSource::is_event_node(b"event1a"));
}

#[test]
fn input_event_has_the_kernel_layout() {
    let words = std::mem::size_of::<libc::c_ulong>();
    assert_eq!(std::mem::size_of::<InputEvent>(), 2 * words + 8);
    // the request numbers are checked in core::sys::input
}

#[test]
fn open_joysticks_expose_their_node_and_capabilities() {
    let (_dir, mut src) = empty_source();
    fake_item(&mut src, 7, "/x/event4");
    fake_item(&mut src, 8, "/x/event5");
    // SDL_JoystickPathForIndex
    assert_eq!(src.joystick_path(0).as_deref(), Some("/x/event4"));
    assert_eq!(src.joystick_path(1).as_deref(), Some("/x/event5"));
    assert_eq!(src.joystick_path(2), None);
    assert_eq!(src.joystick_path(-1), None);

    // only open joysticks are described
    assert!(src.joystick_device(7).is_none());
    src.joysticks
        .push(Joystick::new(7, "pad".into(), [0; 16], &xbox360()));
    let (path, caps) = src.joystick_device(7).unwrap();
    assert_eq!(path, PathBuf::from("/x/event4"));
    assert_eq!(caps.id.vendor, xbox360().id.vendor);
    assert!(caps.has_key(BTN_SOUTH));
    assert!(src.joystick_device(8).is_none());

    // gone from the device list: nothing to describe any more
    src.maybe_remove_device(Path::new("/x/event4"));
    assert!(src.joystick_device(7).is_none());
}

#[test]
fn a_device_can_be_a_keyboard_and_a_mouse() {
    let (_dir, mut src) = empty_source();
    let caps = DeviceCaps::default()
        .with_rel(REL_X)
        .with_rel(REL_Y)
        .with_key(BTN_MOUSE)
        .with_key(30);
    src.devices.push(InputDev {
        path: PathBuf::from("/dev/input/event9"),
        fd: std::fs::File::open("/dev/null").unwrap().into(),
        keyboard: is_keyboard(&caps),
        pointer: pointer::Pointer::from_caps(&caps),
        repeats: RepeatFilter::default(),
    });
    let ev = |kind, code, value| InputEvent {
        kind,
        code,
        value,
        ..InputEvent::default()
    };
    // a mouse button is no key, a key no button
    src.handle_device_event(0, &ev(EV_KEY, BTN_MOUSE as u16, 1));
    src.handle_device_event(0, &ev(EV_KEY, 30, 1));
    src.handle_device_event(0, &ev(EV_REL, REL_X as u16, 7));
    src.handle_device_event(0, &ev(EV_SYN, SYN_REPORT, 0));
    let events = Vec::from(src.queue.split_off(0));
    assert_eq!(
        events[0],
        Event::MouseButton {
            button: 1,
            down: true,
            x: 0,
            y: 0
        }
    );
    assert_eq!(
        events[1],
        Event::KeyDown {
            keycode: SDLK_a,
            repeat: false
        }
    );
    assert_eq!(
        events.last(),
        Some(&Event::MouseMotion {
            x: 7,
            y: 0,
            touch: false
        })
    );
}

#[test]
fn pointers_are_not_read_without_a_window() {
    // `reads_as` asks `sysfs::gun` whether a pointer is a light gun, which
    // reads the installation (`installation::is_batocera`)
    let _lock = crate::core::test_lock::lock();
    let dir = tempfile::tempdir().unwrap();
    let src = EvdevEventSource::new(EvdevOptions {
        input_dir: dir.path().to_path_buf(),
        sys_class_input: dir.path().join("sys"),
        console: None,
        ..EvdevOptions::default()
    });
    assert_eq!(src.opts.pointer_area, None);
    assert_eq!(src.cursor, pointer::Cursor::default());

    // a mouse is then neither a keyboard nor a pointer: no descriptor is
    // kept for it (review W2-11); with a window it is a pointer
    let mouse = DeviceCaps::default()
        .with_rel(REL_X)
        .with_rel(REL_Y)
        .with_key(BTN_MOUSE);
    let node = Path::new("/dev/input/event9");
    let (keyboard, ptr) = src.reads_as(&mouse, node);
    assert!(!keyboard && ptr.is_none());
    let (_dir2, with_window) = empty_source();
    let (keyboard, ptr) = with_window.reads_as(&mouse, node);
    assert!(!keyboard && ptr.is_some());
    // a keyboard stays one without a window
    let (keyboard, ptr) = src.reads_as(&DeviceCaps::default().with_key(30), node);
    assert!(keyboard && ptr.is_none());
}

/// Degauss's duplicate presses: buttons, keys and hats filtered by the
/// kernel's time, axes never; everything passes while off.
#[test]
fn duplicate_presses_are_filtered_by_the_kernel_time() {
    let mut f = RepeatFilter::default();
    let ev = |kind, code: usize, value, ms: u32| InputEvent {
        sec: (10 + ms / 1000).into(),
        usec: (ms % 1000 * 1000).into(),
        kind,
        code: u16::try_from(code).unwrap(),
        value,
    };
    let pair = |f: &mut RepeatFilter, kind, code, value, ms| {
        (
            keeps_press(f, &ev(kind, code, value, ms)),
            keeps_press(f, &ev(kind, code, 0, ms + 8)),
        )
    };
    assert_eq!(pair(&mut f, EV_KEY, 0x130, 1, 0), (true, true));
    assert_eq!(pair(&mut f, EV_KEY, 0x130, 1, 20), (true, true));

    crate::core::backend::debounce::set_enabled(true);
    // (across a second's end)
    assert_eq!(pair(&mut f, EV_KEY, 0x130, 1, 980), (true, true));
    assert_eq!(pair(&mut f, EV_KEY, 0x130, 1, 1000), (false, false));
    assert_eq!(pair(&mut f, EV_KEY, 0x130, 1, 1100), (true, true));
    assert_eq!(pair(&mut f, EV_ABS, ABS_HAT0X, -1, 1100), (true, true));
    assert_eq!(pair(&mut f, EV_ABS, ABS_HAT0X, -1, 1120), (false, false));
    // an analog axis
    assert_eq!(pair(&mut f, EV_ABS, 0, 100, 1120), (true, true));
    assert_eq!(pair(&mut f, EV_ABS, 0, 100, 1130), (true, true));
    // a keyboard's repeats of a dropped press
    assert!(keeps_press(&mut f, &ev(EV_KEY, 30, 1, 2000)));
    assert!(keeps_press(&mut f, &ev(EV_KEY, 30, 2, 2010)));
    assert!(keeps_press(&mut f, &ev(EV_KEY, 30, 0, 2011)));
    assert!(!keeps_press(&mut f, &ev(EV_KEY, 30, 1, 2020)));
    assert!(!keeps_press(&mut f, &ev(EV_KEY, 30, 2, 2300)));
    assert!(!keeps_press(&mut f, &ev(EV_KEY, 30, 0, 2400)));
    crate::core::backend::debounce::set_enabled(false);
}
