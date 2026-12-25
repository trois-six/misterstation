//! Characterization tests of the Main_MiSTer mapping files: expected
//! values are what Main computes for the same devices and files (see
//! `docs/porting/mister-system-input.md`).

use std::path::Path;

use super::convert::{self, OsdChoice, SkipReason};
use super::core_map::{CoreButtons, default_core_map};
use super::gcdb::{self, LookupDevice, MapSource};
use super::identity::{self, DeviceIdentity};
use super::*;
use crate::core::backend::evdev::{AbsInfo, DeviceCaps, InputId};
use crate::core::input_config::{Input, InputConfig, InputType};
use crate::core::utils::xml_writer::Document;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/mister-system/input"
);

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(FIXTURES).join(name)
}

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

/// A wired Xbox 360 pad as the `xpad` driver exposes it. SDL numbering:
/// buttons 0x130 0x131 0x133 0x134 0x136 0x137 0x13a 0x13b 0x13c 0x13d
/// 0x13e = 0..10, axes X Y Z RX RY RZ = 0..5, hat 0.
fn xbox360() -> DeviceCaps {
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
    caps.name = b"Microsoft X-Box 360 pad".to_vec();
    caps
}

/// The DragonRise "Generic USB Joystick" (0079:0006): d-pad on ABS_X /
/// ABS_Y (0..255), buttons 0x120-0x12b = 0..11.
fn dragonrise() -> DeviceCaps {
    let axis = absinfo(0, 255, 0, 15);
    let mut caps = DeviceCaps::default();
    for b in 0x120..0x12c {
        caps = caps.with_key(b);
    }
    caps = caps
        .with_abs(0x00, axis)
        .with_abs(0x01, axis)
        .with_abs(0x02, axis)
        .with_abs(0x03, axis)
        .with_abs(0x05, axis)
        .with_abs(0x10, absinfo(-1, 1, 0, 0))
        .with_abs(0x11, absinfo(-1, 1, 0, 0));
    caps.id = InputId {
        bustype: 0x03,
        vendor: 0x0079,
        product: 0x0006,
        version: 0x0110,
    };
    caps
}

fn es_config(device: i32, inputs: &[(&str, InputType, i32, i32)]) -> InputConfig {
    let config = InputConfig::new(device, "pad", "guid");
    for &(name, r#type, id, value) in inputs {
        config.map_input(name, Input::new(device, r#type, id, value, true));
    }
    config
}

/// The joystick entry of the `es_input.cfg` fixture.
fn fixture_xbox_config() -> InputConfig {
    let text = std::fs::read_to_string(fixture("es_input.cfg")).unwrap();
    let doc = Document::parse(&text).unwrap();
    let list = doc.child("inputList").unwrap();
    let node = list
        .elements_named("inputConfig")
        .find(|e| e.attribute("type") == Some("joystick"))
        .unwrap();
    let config = InputConfig::new(0, node.attribute("deviceName").unwrap(), "");
    config.load_from_xml(node);
    config
}

use InputType::{Axis, Button, Hat};

// ---------------------------------------------------------------------------
// Format and files
// ---------------------------------------------------------------------------

#[test]
fn main_codes_encode_axis_directions_after_key_max() {
    assert_eq!(MainCode::Key(0x130).encode(), 0x130);
    assert_eq!(MainCode::AxisMin(0).encode(), 0x300);
    assert_eq!(MainCode::AxisMax(0).encode(), 0x301);
    // hat 0: left / right on ABS_HAT0X, up / down on ABS_HAT0Y
    assert_eq!(MainCode::AxisMin(0x10).encode(), 0x320);
    assert_eq!(MainCode::AxisMax(0x11).encode(), 0x323);
    assert_eq!(MainCode::decode(0x323), Some(MainCode::AxisMax(0x11)));
    assert_eq!(MainCode::decode(0x13c), Some(MainCode::Key(0x13c)));
    assert_eq!(MainCode::decode(0), None);
    assert_eq!(MainCode::decode(0x300 + 0x40 * 2), None);
}

#[test]
fn map_files_are_32_little_endian_words() {
    let bytes = std::fs::read(fixture("input_045e_028e_v3.map")).unwrap();
    assert_eq!(bytes.len(), MAP_BYTES);
    let map = MainMap::from_bytes(&bytes).unwrap();
    assert_eq!(map, MainMap::main_default());
    assert_eq!(map.to_bytes().as_slice(), bytes.as_slice());
    assert_eq!(&bytes[..4], &[0x21, 0x03, 0, 0]);
    assert_eq!(map.code(slot::MENU_FUNC), 0x131);
    assert_eq!(map.alt_code(slot::MENU_FUNC), 0x130);
}

#[test]
fn short_long_and_empty_files_load_like_file_load() {
    assert_eq!(MainMap::from_bytes(&[]), None);
    let short = MainMap::from_bytes(&[0x30, 0x01]).unwrap();
    assert_eq!(short.0[0], 0x130);
    assert!(short.0[1..].iter().all(|&e| e == 0));
    let mut long = MainMap::main_default().to_bytes().to_vec();
    long.extend_from_slice(&[0xFF; 16]);
    assert_eq!(MainMap::from_bytes(&long), Some(MainMap::main_default()));
    assert_eq!(KbdRemap::from_bytes(&[]), None);
    assert_eq!(KbdRemap::from_bytes(&[0, 5]).unwrap().0[1], 5);
}

#[test]
fn file_names_follow_main() {
    assert_eq!(
        MapFiles::system_map_name("045e_028e", false),
        "input_045e_028e_v3.map"
    );
    assert_eq!(
        MapFiles::system_map_name("3250_1001", true),
        "input_3250_1001_m_v3.map"
    );
    assert_eq!(
        MapFiles::core_map_name("SNES", "045e_028e_1a2b3c4d", false),
        "SNES_input_045e_028e_1a2b3c4d_v3.map"
    );
    assert_eq!(MapFiles::kbd_map_name("046d_c31c"), "kbd_046d_c31c.map");
}

#[test]
fn save_writes_inputs_and_removes_the_legacy_file() {
    let t = tempfile::tempdir().unwrap();
    let files = MapFiles::new(t.path());
    let name = MapFiles::system_map_name("045e_028e", false);
    std::fs::create_dir_all(files.config_dir()).unwrap();
    let mut legacy = MainMap::default();
    legacy.0[0] = 0x123;
    std::fs::write(files.legacy_map_path(&name), legacy.to_bytes()).unwrap();

    // only the legacy file: it is read
    let (map, path) = files.load_map(&name).unwrap().unwrap();
    assert_eq!(map, legacy);
    assert_eq!(path, files.legacy_map_path(&name));

    // an empty file in inputs/ falls back to the legacy one
    std::fs::create_dir_all(t.path().join("config/inputs")).unwrap();
    std::fs::write(files.map_path(&name), b"").unwrap();
    assert_eq!(files.load_map(&name).unwrap().unwrap().0, legacy);

    let path = files.save_map(&name, &MainMap::main_default()).unwrap();
    assert_eq!(path, t.path().join("config/inputs/input_045e_028e_v3.map"));
    assert!(!files.legacy_map_path(&name).exists());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        MainMap::main_default().to_bytes()
    );
    assert_eq!(
        files.load_map(&name).unwrap(),
        Some((MainMap::main_default(), path))
    );
    // no temporary file left
    assert_eq!(
        std::fs::read_dir(t.path().join("config/inputs"))
            .unwrap()
            .count(),
        1
    );

    assert!(files.delete_map(&name).unwrap());
    assert!(!files.delete_map(&name).unwrap());
    assert_eq!(files.load_map(&name).unwrap(), None);
}

#[test]
fn save_creates_the_inputs_directory() {
    let t = tempfile::tempdir().unwrap();
    let files = MapFiles::new(t.path());
    files
        .save_map("input_x_v3.map", &MainMap::default())
        .unwrap();
    assert!(t.path().join("config/inputs/input_x_v3.map").is_file());
}

#[test]
fn keyboard_remaps_live_in_config() {
    let t = tempfile::tempdir().unwrap();
    let files = MapFiles::new(t.path());
    assert_eq!(files.load_kbd_remap("046d_c31c").unwrap(), None);
    let mut remap = KbdRemap::default();
    remap.0[58] = 29; // Caps Lock -> Left Ctrl
    let path = files.save_kbd_remap("046d_c31c", &remap).unwrap();
    assert_eq!(path, t.path().join("config/kbd_046d_c31c.map"));
    assert_eq!(std::fs::read(&path).unwrap().len(), KBD_MAP_BYTES);
    assert_eq!(files.load_kbd_remap("046d_c31c").unwrap(), Some(remap));
    assert!(files.delete_kbd_remap("046d_c31c").unwrap());
}

#[test]
fn device_files_lists_every_kind() {
    let t = tempfile::tempdir().unwrap();
    let files = MapFiles::new(t.path());
    let inputs = t.path().join("config/inputs");
    std::fs::create_dir_all(&inputs).unwrap();
    let id = "045e_028e";
    for name in [
        "input_045e_028e_v3.map",
        "input_045e_028e_m_v3.map",
        "SNES_input_045e_028e_v3.map",
        "Genesis_input_045e_028e_m_v3.map",
        "NES_input_045e_028e_jk.map",
        "advanced_input_045e_028e_v1.map",
        "SNES_advanced_input_045e_028e_v1.map",
        // other devices and files
        "input_054c_09cc_v3.map",
        "SNES_input_045e_028e_12345678_v3.map",
        "input_045e_028e_v2.map",
    ] {
        std::fs::write(inputs.join(name), b"x").unwrap();
    }
    std::fs::write(t.path().join("config/kbd_045e_028e.map"), b"x").unwrap();
    std::fs::write(t.path().join("config/NES_input_045e_028e_v3.map"), b"x").unwrap();
    let mut kinds: Vec<_> = files
        .device_files(id)
        .unwrap()
        .into_iter()
        .map(|f| f.kind)
        .collect();
    kinds.sort_by_key(|k| format!("{k:?}"));
    let s = |c: &str| c.to_owned();
    let mut expected = vec![
        DeviceFileKind::System { modded: false },
        DeviceFileKind::System { modded: true },
        DeviceFileKind::Core {
            core: s("SNES"),
            modded: false,
        },
        DeviceFileKind::Core {
            core: s("Genesis"),
            modded: true,
        },
        DeviceFileKind::Core {
            core: s("NES"),
            modded: false,
        },
        DeviceFileKind::JoyKey { core: s("NES") },
        DeviceFileKind::AdvancedSystem { modded: false },
        DeviceFileKind::AdvancedCore {
            core: s("SNES"),
            modded: false,
        },
        DeviceFileKind::Keyboard,
    ];
    expected.sort_by_key(|k| format!("{k:?}"));
    assert_eq!(kinds, expected);
    // no config directory at all
    let empty = tempfile::tempdir().unwrap();
    assert!(
        MapFiles::new(empty.path())
            .device_files(id)
            .unwrap()
            .is_empty()
    );
}

// ---------------------------------------------------------------------------
// Device identity
// ---------------------------------------------------------------------------

fn identity(vendor: u16, product: u16) -> DeviceIdentity {
    DeviceIdentity {
        bustype: 3,
        vendor,
        product,
        version: 0x100,
        ..DeviceIdentity::default()
    }
}

#[test]
fn str_hash_is_djb2_on_unsigned_bytes() {
    assert_eq!(identity::str_hash(b"", identity::STR_HASH_INIT), 5381);
    assert_eq!(
        identity::str_hash(b"abc", identity::STR_HASH_INIT),
        193_485_963
    );
    // bytes above 0x7f count as unsigned (ARM's char)
    assert_eq!(identity::str_hash(&[0xE9], 0), 0xE9);
}

#[test]
fn idstr_is_vid_pid_with_main_special_cases() {
    assert_eq!(identity(0x045e, 0x028e).idstr(), "045e_028e");
    // Arduino with a uniq: '/', ' ', '*' and ':' become '_'
    let mut arduino = identity(0x2341, 0x8036);
    arduino.uniq = b"RZordPsGun 1:A/b*c".to_vec();
    assert_eq!(arduino.idstr(), "2341_8036_RZordPsGun_1_A_b_c");
    // ... but plain vid_pid without one
    arduino.uniq.clear();
    assert_eq!(arduino.idstr(), "2341_8036");
    // Teensy range 16c0:04xx, Reflex Adapt, RetroZord
    let mut teensy = identity(0x16c0, 0x0487);
    teensy.uniq = b"x".to_vec();
    assert_eq!(teensy.idstr(), "16c0_0487_x");
    let mut other = identity(0x16c0, 0x0587);
    other.uniq = b"x".to_vec();
    assert_eq!(other.idstr(), "16c0_0587");
    // ControllaBLE: the sum of the name's bytes
    let mut ble = identity(0x1209, 0xface);
    ble.name = b"AB".to_vec();
    assert_eq!(ble.idstr(), "1209_face_131");
}

#[test]
fn proc_devices_give_the_unique_hash() {
    let text = std::fs::read(fixture("proc-bus-input-devices")).unwrap();
    let entries = identity::parse_proc_devices(&text);
    assert_eq!(entries.len(), 7);
    let mut pad = identity(0x045e, 0x028e);
    pad.set_proc(&entries, "event2");
    assert!(pad.in_proc);
    assert_eq!(pad.phys, b"usb-ffb40000.usb-1.2/input0");
    assert!(pad.proc_uniq.is_empty());
    // id = phys (no uniq), then the empty uniq
    assert_eq!(
        pad.unique_hash(),
        identity::str_hash(b"usb-ffb40000.usb-1.2/input0", 5381)
    );
    // "event2 " does not match "event20"; js nodes are not event nodes
    let mut none = identity(0x045e, 0x028e);
    none.set_proc(&entries, "event20");
    assert!(!none.in_proc);
    assert_eq!(none.unique_hash(), 0);

    // phys and uniq: id = "phys/uniq", hash continued over uniq
    let mut ds4 = identity(0x054c, 0x09cc);
    ds4.set_proc(&entries, "event3");
    let id = b"usb-ffb40000.usb-1.3/input3/a4:ae:12:34:56:78";
    let expected = identity::str_hash(b"a4:ae:12:34:56:78", identity::str_hash(id, 5381));
    assert_eq!(ds4.unique_hash(), expected);
    // the three nodes of the pad share it
    let mut touchpad = identity(0x054c, 0x09cc);
    touchpad.set_proc(&entries, "event5");
    assert_eq!(touchpad.unique_hash(), expected);

    assert_eq!(ds4.mapping_id(&[]), "054c_09cc");
    assert_eq!(ds4.mapping_id(&[1]), format!("054c_09cc_{expected:08x}"));
    assert_eq!(
        ds4.mapping_id(&[0x045e_028e, 0x054c_09cc]),
        format!("054c_09cc_{expected:08x}")
    );
    assert_eq!(ds4.mapping_id(&[0x045e_028e]), "054c_09cc");
    // the list ends at the first 0
    assert_eq!(ds4.mapping_id(&[0, 1]), "054c_09cc");
    assert_eq!(ds4.unique_id(), format!("054c_09cc_{expected:08x}"));
}

#[test]
fn long_phys_and_uniq_are_cut_like_main() {
    let long = "p".repeat(100);
    let text = format!("P: Phys={long}\nU: Uniq={long}\nH: Handlers=event9 \n");
    let entries = identity::parse_proc_devices(text.as_bytes());
    assert_eq!(entries[0].phys.len(), 63);
    let mut dev = identity(1, 2);
    dev.set_proc(&entries, "event9");
    // id[64] = "phys/uniq" cut to 63, then uniq (63)
    let id = format!("{}/", "p".repeat(63));
    let expected = identity::str_hash(
        "p".repeat(63).as_bytes(),
        identity::str_hash(&id.as_bytes()[..63], 5381),
    );
    assert_eq!(dev.unique_hash(), expected);
}

#[test]
fn offline_ids_come_from_the_es_guid() {
    let id = identity::offline_id_from_guid("030000005e0400008e02000014010000", &[]).unwrap();
    assert_eq!(id.idstr, "045e_028e");
    assert!(!id.needs_device);
    // with SDL 2.26's name CRC in the GUID
    let id = identity::offline_id_from_guid("0300c6845e0400008e02000014010000", &[]).unwrap();
    assert_eq!(id.idstr, "045e_028e");
    let arduino = identity::offline_id_from_guid("03000000412300003680000001010000", &[]).unwrap();
    assert_eq!(arduino.idstr, "2341_8036");
    assert!(arduino.needs_device);
    let unique = identity::offline_id_from_guid("030000005e0400008e02000014010000", &[1]).unwrap();
    assert!(unique.needs_device);
    assert_eq!(identity::offline_id_from_guid("-1", &[]), None);
    assert_eq!(
        identity::offline_id_from_guid("05000000536f6e7920436f6e74726f00", &[]),
        None
    );
}

#[test]
fn unique_mapping_comes_from_the_ini() {
    let ini = b"[MiSTer]\ncontroller_unique_mapping=0x045e028e\n";
    let parsed = crate::app::mister::system::ini::parse(
        Some(ini),
        &crate::app::mister::system::ini::ParseContext::menu(None),
    );
    assert_eq!(
        identity::unique_mapping_values(&parsed.config),
        vec![0x045e_028e]
    );
}

// ---------------------------------------------------------------------------
// ES <-> Main
// ---------------------------------------------------------------------------

#[test]
fn es_sdl_numbers_become_evdev_codes() {
    let caps = xbox360();
    let dev = convert::Device::new(&caps);
    let input = |t, id, v| Input::new(0, t, id, v, true);
    assert_eq!(
        dev.main_code(&input(Button, 1, 1)),
        Ok(MainCode::Key(0x131))
    );
    assert_eq!(
        dev.main_code(&input(Button, 8, 1)),
        Ok(MainCode::Key(0x13c))
    );
    assert_eq!(
        dev.main_code(&input(Button, 11, 1)),
        Err(SkipReason::NotOnDevice)
    );
    assert_eq!(
        dev.main_code(&input(Axis, 3, -1)),
        Ok(MainCode::AxisMin(0x03))
    );
    assert_eq!(
        dev.main_code(&input(Axis, 5, 1)),
        Ok(MainCode::AxisMax(0x05))
    );
    assert_eq!(
        dev.main_code(&input(Hat, 0, 1)),
        Ok(MainCode::AxisMin(0x11))
    );
    assert_eq!(
        dev.main_code(&input(Hat, 0, 2)),
        Ok(MainCode::AxisMax(0x10))
    );
    assert_eq!(dev.main_code(&input(Hat, 0, 3)), Err(SkipReason::Diagonal));
    assert_eq!(
        dev.main_code(&input(InputType::Key, 13, 1)),
        Err(SkipReason::NotJoystick)
    );
    // and back
    assert_eq!(
        dev.es_input(MainCode::AxisMax(0x11), 3),
        Some(Input::new(3, Hat, 0, 4, true))
    );
    assert_eq!(
        dev.es_input(MainCode::AxisMin(0x04), 3),
        Some(Input::new(3, Axis, 4, -1, true))
    );
    assert_eq!(
        dev.es_input(MainCode::Key(0x13e), 3),
        Some(Input::new(3, Button, 10, 1, true))
    );
    assert_eq!(dev.es_input(MainCode::Key(0x120), 3), None);
}

#[test]
fn an_xbox_es_config_gives_main_s_default_mapping() {
    let config = fixture_xbox_config();
    let conv = convert::system_map_from_es(&config, &xbox360(), None);
    assert_eq!(conv.map, MainMap::main_default());
    assert_eq!(conv.osd, OsdChoice::Hotkey);
    let mut skipped: Vec<_> = conv.skipped.iter().map(|s| (s.name, s.reason)).collect();
    skipped.sort();
    assert_eq!(
        skipped,
        vec![
            ("leftthumb", SkipReason::NoSlot),
            ("lefttrigger", SkipReason::NoSlot),
            ("rightthumb", SkipReason::NoSlot),
            ("righttrigger", SkipReason::NoSlot),
        ]
    );
}

#[test]
fn reading_main_s_mapping_back_gives_the_es_config() {
    let back = convert::es_inputs_from_system_map(&MainMap::main_default(), &xbox360(), 0);
    assert!(back.is_complete());
    let names: Vec<_> = back.inputs.iter().map(|(n, _)| *n).collect();
    assert_eq!(
        names,
        vec![
            "up",
            "down",
            "left",
            "right",
            "start",
            "select",
            "a",
            "b",
            "x",
            "y",
            "leftshoulder",
            "rightshoulder",
            "leftanalogup",
            "leftanalogdown",
            "leftanalogleft",
            "leftanalogright",
            "rightanalogup",
            "rightanalogdown",
            "rightanalogleft",
            "rightanalogright",
            "hotkeyenable",
        ]
    );
    let es = fixture_xbox_config();
    for (name, input) in &back.inputs {
        assert_eq!(
            es.get_input_by_name(name),
            Some(*input),
            "{name} differs from the ES configuration"
        );
    }
    // and into a configuration, written back the same
    let config = InputConfig::new(0, "pad", "guid");
    back.apply_to(&config);
    let again = convert::system_map_from_es(&config, &xbox360(), None);
    assert_eq!(again.map, MainMap::main_default());
    assert!(again.skipped.is_empty());
}

#[test]
fn an_analog_d_pad_takes_the_first_stick_axes() {
    // DragonRise: d-pad on ABS_X / ABS_Y (0..255), no stick
    let config = es_config(
        0,
        &[
            ("up", Axis, 1, -1),
            ("down", Axis, 1, 1),
            ("left", Axis, 0, -1),
            ("right", Axis, 0, 1),
            ("a", Button, 1, 1),
            ("b", Button, 2, 1),
            ("x", Button, 0, 1),
            ("y", Button, 3, 1),
            ("leftshoulder", Button, 4, 1),
            ("rightshoulder", Button, 5, 1),
            ("select", Button, 8, 1),
            ("start", Button, 9, 1),
        ],
    );
    let conv = convert::system_map_from_es(&config, &dragonrise(), None);
    let m = conv.map.0;
    assert_eq!(m[slot::AXIS1_X], 0x20000);
    assert_eq!(m[slot::AXIS1_Y], 0x20001);
    assert_eq!(m[slot::AXIS2_X], 0);
    // both directions fire because the axes are stick axes
    assert_eq!(&m[..4], &[0x301, 0x300, 0x303, 0x302], "right left down up");
    assert_eq!(m[slot::A], 0x121);
    assert_eq!(m[slot::START], 0x129);
    // no hotkey, no guide button: Select + Start
    assert_eq!(conv.osd, OsdChoice::SelectStart);
    assert_eq!((m[slot::OSD], m[slot::OSD_COMBO]), (0x128, 0x129));
    assert_eq!(m[slot::MENU_FUNC], 0x0122_0121);
    // no stick: the core stick falls back to the d-pad axes at load time
    assert_eq!(m[slot::AXIS_X], 0);
    assert!(conv.skipped.is_empty());

    // read back: the stick reading of the d-pad axes is "already taken"
    let back = convert::es_inputs_from_system_map(&conv.map, &dragonrise(), 0);
    assert!(back.is_complete());
    assert!(back.inputs.iter().all(|(n, _)| !n.contains("analog")));
    assert_eq!(
        back.inputs
            .iter()
            .find(|(n, _)| *n == "hotkeyenable")
            .unwrap()
            .1,
        Input::new(0, Button, 8, 1, true)
    );
}

#[test]
fn main_s_define_rules_apply() {
    let caps = xbox360();
    let config = es_config(
        0,
        &[
            ("up", Hat, 0, 1),
            ("down", Hat, 0, 4),
            ("left", Hat, 0, 8),
            ("right", Hat, 0, 2),
            ("a", Button, 1, 1),
            // the same button twice: Main refuses the second
            ("b", Button, 1, 1),
            // the minimum of a trigger never fires
            ("x", Axis, 2, -1),
            // its maximum does
            ("y", Axis, 5, 1),
            ("select", Button, 6, 1),
            ("start", Button, 7, 1),
            // hotkey shared with Select: OSD = Select + Start
            ("hotkeyenable", Button, 6, 1),
            // a diagonal
            ("leftshoulder", Hat, 0, 3),
        ],
    );
    let conv = convert::system_map_from_es(&config, &caps, None);
    let m = conv.map.0;
    assert_eq!(m[slot::A], 0x131);
    assert_eq!(m[slot::B], 0);
    assert_eq!(m[slot::X], 0);
    assert_eq!(m[slot::Y], 0x30b);
    assert_eq!(conv.osd, OsdChoice::HotkeyCombo);
    assert_eq!((m[slot::OSD], m[slot::OSD_COMBO]), (0x13a, 0x13b));
    // Menu: Back is still ES's b
    assert_eq!(m[slot::MENU_FUNC], 0x0131_0131);
    // no stick in the ES configuration
    assert_eq!(&m[slot::AXIS1_X..=slot::AXIS_Y], &[0; 6]);
    let mut skipped: Vec<_> = conv.skipped.iter().map(|s| (s.name, s.reason)).collect();
    skipped.sort();
    assert_eq!(
        skipped,
        vec![
            ("b", SkipReason::AlreadyMapped),
            ("leftshoulder", SkipReason::Diagonal),
            ("x", SkipReason::NeverFires),
        ]
    );
}

#[test]
fn keyboard_codes_on_a_pad_are_skipped() {
    // a pad reporting KEY_BACK (158) for its Select button
    let mut caps = xbox360();
    caps = caps.with_key(158);
    // SDL numbers keys below BTN_JOYSTICK after the others: 158 is button 11
    let config = es_config(0, &[("right", Hat, 0, 2), ("select", Button, 11, 1)]);
    let conv = convert::system_map_from_es(&config, &caps, None);
    assert_eq!(conv.map.0[slot::SELECT], 0);
    assert_eq!(conv.skipped[0].name, "select");
    assert_eq!(conv.skipped[0].reason, SkipReason::KeyboardCode);
}

#[test]
fn mouse_emulation_and_osd_are_kept_from_the_existing_file() {
    let caps = xbox360();
    let mut existing = MainMap::main_default();
    existing.0[slot::MS_BTN_L] = 0x13d;
    existing.0[slot::MS_BTN_EMU] = 0x13e;
    existing.0[slot::AXIS_MX] = 0x20003;
    existing.0[slot::OSD] = 0x13b;
    existing.0[slot::OSD_COMBO] = 0x13a;
    let mut config_inputs = vec![
        ("right", Hat, 0, 2),
        ("a", Button, 1, 1),
        ("select", Button, 6, 1),
        ("start", Button, 7, 1),
    ];
    let conv = convert::system_map_from_es(&es_config(0, &config_inputs), &caps, Some(&existing));
    let m = conv.map.0;
    assert_eq!(m[slot::MS_BTN_L], 0x13d);
    assert_eq!(m[slot::MS_BTN_EMU], 0x13e);
    assert_eq!(m[slot::AXIS_MX], 0x20003);
    // no hotkey: the existing combo is kept
    assert_eq!(conv.osd, OsdChoice::Kept);
    assert_eq!((m[slot::OSD], m[slot::OSD_COMBO]), (0x13b, 0x13a));

    // a hotkey on the existing OSD button keeps its combo
    config_inputs.push(("hotkeyenable", Button, 7, 1));
    let conv = convert::system_map_from_es(&es_config(0, &config_inputs), &caps, Some(&existing));
    assert_eq!(conv.osd, OsdChoice::Kept);
    assert_eq!(
        (conv.map.0[slot::OSD], conv.map.0[slot::OSD_COMBO]),
        (0x13b, 0x13a)
    );

    // without a file nor a hotkey, the guide button
    config_inputs.pop();
    let conv = convert::system_map_from_es(&es_config(0, &config_inputs), &caps, None);
    assert_eq!(conv.osd, OsdChoice::Guide);
    assert_eq!(conv.map.0[slot::OSD], 0x13c);
    // with no Select either: nothing
    let conv =
        convert::system_map_from_es(&es_config(0, &[("right", Hat, 0, 2)]), &dragonrise(), None);
    assert_eq!(conv.osd, OsdChoice::None);
    assert_eq!(conv.map.0[slot::OSD], 0);
}

#[test]
fn only_four_stick_axes_fit() {
    // d-pad on two analog axes + left stick: the right stick has no room
    let caps = xbox360();
    let config = es_config(
        0,
        &[
            ("right", Axis, 3, 1),
            ("left", Axis, 3, -1),
            ("down", Axis, 4, 1),
            ("up", Axis, 4, -1),
            ("leftanalogright", Axis, 0, 1),
            ("leftanalogdown", Axis, 1, 1),
            ("rightanalogright", Axis, 2, 1),
            ("rightanalogdown", Axis, 5, 1),
        ],
    );
    let conv = convert::system_map_from_es(&config, &caps, None);
    let m = conv.map.0;
    assert_eq!(
        &m[slot::AXIS1_X..=slot::AXIS_Y],
        &[0x20003, 0x20004, 0x20000, 0x20001, 0x20000, 0x20001]
    );
    let names: Vec<_> = conv.skipped.iter().map(|s| (s.name, s.reason)).collect();
    assert_eq!(
        names,
        vec![
            ("rightanalogright", SkipReason::NoSlot),
            ("rightanalogdown", SkipReason::NoSlot),
        ]
    );
    // Main's sticks: left = AXIS_X/Y (second pair), right = the first pair
    let (left, right) = convert::sticks(&conv.map);
    assert_eq!(left, [Some(0), Some(1)]);
    assert_eq!(right, [Some(3), Some(4)]);
}

#[test]
fn an_inverted_stick_is_not_accepted_by_the_tilt_tests() {
    let caps = xbox360();
    // "tilt right" gives the minimum of axis 0: Main waits for a maximum
    let config = es_config(
        0,
        &[
            ("right", Hat, 0, 2),
            ("leftanalogright", Axis, 0, -1),
            ("leftanalogdown", Axis, 1, 1),
        ],
    );
    let conv = convert::system_map_from_es(&config, &caps, None);
    assert_eq!(conv.map.0[slot::AXIS1_X], 0);
    assert_eq!(conv.map.0[slot::AXIS1_Y], 0);
    // only "Stick 1: Tilt DOWN" is accepted
    assert_eq!(conv.map.0[slot::AXIS_X], 0);
    assert_eq!(conv.map.0[slot::AXIS_Y], 0x20001);
    // only "leftanalogleft" mapped: tilting right is its other direction
    let config = es_config(0, &[("right", Hat, 0, 2), ("leftanalogleft", Axis, 0, -1)]);
    let conv = convert::system_map_from_es(&config, &caps, None);
    assert_eq!(conv.map.0[slot::AXIS1_X], 0x20000);
    assert_eq!(conv.map.0[slot::AXIS1_Y], 0);
}

#[test]
fn incomplete_mappings_are_reported() {
    let mut map = MainMap::default();
    map.0[slot::UP] = 0x322;
    let back = convert::es_inputs_from_system_map(&map, &xbox360(), 0);
    assert!(!back.is_complete());
    assert_eq!(back.missing, vec!["down", "left", "right", "a"]);
}

// ---------------------------------------------------------------------------
// Per-core mappings
// ---------------------------------------------------------------------------

#[test]
fn core_defaults_follow_the_button_names() {
    let system = MainMap::main_default();
    let snes = CoreButtons::new("A,B,X,Y,L,R,Select,Start", None, None);
    let m = default_core_map(&system, &snes, false, false).0;
    // d-pad: the system d-pad, plus the core stick's directions
    assert_eq!(m[slot::RIGHT], 0x0301_0321);
    assert_eq!(m[slot::LEFT], 0x0300_0320);
    assert_eq!(m[slot::DOWN], 0x0303_0323);
    assert_eq!(m[slot::UP], 0x0302_0322);
    assert_eq!(&m[4..12], &system.0[slot::A..=slot::START]);
    assert!(m[12..].iter().all(|&e| e == 0));
    // PSX: no stick on the d-pad
    let m = default_core_map(&system, &snes, false, true).0;
    assert_eq!(m[slot::RIGHT], 0x321);

    // Genesis: C is X, Mode is Select, Z has no default
    let genesis = CoreButtons::new("A,B,C,Start,Mode,X,Y,Z", None, None);
    let m = default_core_map(&system, &genesis, false, false).0;
    assert_eq!(
        &m[4..12],
        &[0x131, 0x130, 0x133, 0x13b, 0x13a, 0x133, 0x134, 0]
    );
}

#[test]
fn arcade_names_and_fire_buttons() {
    let system = MainMap::main_default();
    let mra = CoreButtons::from_mra(
        "Fire 1,Fire 2 (Bomb),Jump,Coin,Start 1P,Start 2P",
        None,
        None,
    );
    assert_eq!(mra.count(), 6);
    let m = default_core_map(&system, &mra, false, false).0;
    assert_eq!(&m[4..10], &[0x131, 0x130, 0x131, 0x137, 0x13b, 0x13a]);
    // default="..." overrides the names used for the defaults
    let mra = CoreButtons::from_mra("Shot,Bomb,Start,Coin", Some("B,A,Start,Select"), None);
    let m = default_core_map(&system, &mra, false, false).0;
    assert_eq!(&m[4..8], &[0x130, 0x131, 0x13b, 0x13a]);
    // an empty name stops the list
    assert_eq!(CoreButtons::new("A,,B", None, None).count(), 1);
    assert_eq!(CoreButtons::new("A,(x),B", None, None).count(), 1);
}

#[test]
fn positional_defaults_and_the_dash_quirk() {
    let system = MainMap::main_default();
    let core = CoreButtons::new("A,B,X,Y", Some("A,B,X,Y"), Some("B,A,Y,X"));
    let named = default_core_map(&system, &core, false, false).0;
    assert_eq!(&named[4..8], &[0x131, 0x130, 0x133, 0x134]);
    let positional = default_core_map(&system, &core, true, false).0;
    assert_eq!(&positional[4..8], &[0x130, 0x131, 0x134, 0x133]);
    // gamepad_defaults without a jp list: names
    let core = CoreButtons::new("A,B,X,Y", None, None);
    assert_eq!(
        default_core_map(&system, &core, true, false),
        default_core_map(&system, &core, false, false)
    );
    // Main quirk: after a "-", names are taken one position behind
    let core = CoreButtons::new("A,-,B", None, None);
    let m = default_core_map(&system, &core, false, false).0;
    assert_eq!(&m[4..7], &[0x131, 0, 0]);
    // the paddle marker "|P" is cut
    let core = CoreButtons::new("Fire", Some("A|P"), None);
    assert_eq!(default_core_map(&system, &core, false, false).0[4], 0x131);
}

// ---------------------------------------------------------------------------
// gamecontrollerdb and the effective mapping
// ---------------------------------------------------------------------------

#[test]
fn gcdb_guid_is_byte_swapped_without_crc() {
    assert_eq!(
        gcdb::gcdb_guid(3, 0x045e, 0x028e, 0x0114),
        "030000005e0400008e02000014010000"
    );
}

#[test]
fn gcdb_entries_parse_like_main() {
    let text = std::fs::read_to_string(fixture("gamecontrollerdb.txt")).unwrap();
    let line = text
        .lines()
        .find(|l| l.contains("Xbox") && l.contains("Linux"))
        .unwrap();
    let mapping = &line[line.find(",a:").unwrap() + 1..line.find("platform:").unwrap()];
    let map = gcdb::parse_mapping(mapping, &xbox360(), &MainMap::default()).unwrap();
    // SDL's x (west, 0x133) is MiSTer's Y: X and Y are swapped compared
    // with the built-in default
    let mut expected = MainMap::main_default();
    expected.0.swap(slot::X, slot::Y);
    assert_eq!(map, expected);

    // signed axes for the d-pad: the axes become the first stick axes
    let map = gcdb::parse_mapping(
        "a:b2,b:b1,dpdown:+a1,dpleft:-a0,dpright:+a0,dpup:-a1,",
        &dragonrise(),
        &MainMap::default(),
    )
    .unwrap();
    assert_eq!(&map.0[..4], &[0x301, 0x300, 0x303, 0x302]);
    assert_eq!(map.0[slot::AXIS1_X], 0x20000);
    assert_eq!(map.0[slot::AXIS1_Y], 0x20001);
    assert_eq!(map.0[slot::AXIS_X], 0x20000);
    assert_eq!(map.0[slot::MENU_FUNC], 0x0122_0121);
    // nothing understood
    assert_eq!(
        gcdb::parse_mapping("foo:b0,", &xbox360(), &MainMap::default()),
        None
    );
    // the last pair needs a ','
    assert_eq!(
        gcdb::parse_mapping("a:b0", &xbox360(), &MainMap::default()),
        None
    );
}

#[test]
fn gcdb_names_and_codes_are_cut_at_a_character_boundary() {
    // a character crossing byte 20 (a user's gamecontrollerdb_user.txt, or
    // U+FFFD from an invalid byte) must not panic on the slice
    let long = format!("{}\u{FFFD}", "x".repeat(19));
    assert_eq!(long.len(), 22);
    assert_eq!(
        gcdb::parse_mapping(&format!("{long}:b0,"), &xbox360(), &MainMap::default()),
        None
    );
    // a code still reads its leading number before the cut, as Main's
    // `strtol` stops at the cut character's first byte
    for (code, plain) in [
        (format!("b{}\u{e9}", "0".repeat(18)), "b0"),
        (format!("b1{}\u{e9}", " ".repeat(17)), "b1"),
    ] {
        let map = gcdb::parse_mapping(&format!("a:{code},"), &xbox360(), &MainMap::default());
        let expected = gcdb::parse_mapping(&format!("a:{plain},"), &xbox360(), &MainMap::default());
        assert!(map.is_some());
        assert_eq!(map, expected, "{code}");
    }
}

#[test]
fn the_effective_mapping_is_file_then_gcdb_then_built_in() {
    let t = tempfile::tempdir().unwrap();
    let media_fat = t.path();
    let files = MapFiles::new(media_fat);
    let caps = xbox360();
    let device = LookupDevice {
        id: "045e_028e",
        bustype: 3,
        vendor: 0x045e,
        product: 0x028e,
        version: 0x0114,
        caps: &caps,
    };
    // nothing: built-in
    let (map, source) = gcdb::effective_system_map(&files, media_fat, &device).unwrap();
    assert_eq!((map, source), (MainMap::main_default(), MapSource::BuiltIn));

    // the distributed gamecontrollerdb
    let dir = media_fat.join(gcdb::GCDB_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(fixture("gamecontrollerdb.txt"), dir.join(gcdb::GCDB_FILE)).unwrap();
    let (map, source) = gcdb::effective_system_map(&files, media_fat, &device).unwrap();
    assert_eq!(source, MapSource::GameControllerDb);
    assert_eq!(map.0[slot::X], 0x134);

    // the user's file comes first
    std::fs::write(
        dir.join(gcdb::GCDB_USER_FILE),
        "030000005e0400008e02000014010000,Mine,a:b3,b:b2,platform:Linux,\n",
    )
    .unwrap();
    let (map, _) = gcdb::effective_system_map(&files, media_fat, &device).unwrap();
    assert_eq!(map.0[slot::A], 0x133);

    // a mapping file wins
    let path = files
        .save_map(
            &MapFiles::system_map_name("045e_028e", false),
            &MainMap::default(),
        )
        .unwrap();
    let (map, source) = gcdb::effective_system_map(&files, media_fat, &device).unwrap();
    assert_eq!((map, source), (MainMap::default(), MapSource::File(path)));
}

#[test]
fn gcdb_platform_and_core_filters() {
    let caps = xbox360();
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join(gcdb::GCDB_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    let files = MapFiles::new(t.path());
    let device = LookupDevice {
        id: "045e_028e",
        bustype: 3,
        vendor: 0x045e,
        product: 0x028e,
        version: 0x0114,
        caps: &caps,
    };
    let guid = "030000005e0400008e02000014010000";
    let a_of = |line: &str| {
        std::fs::write(dir.join(gcdb::GCDB_FILE), format!("{line}\n")).unwrap();
        let (map, source) = gcdb::effective_system_map(&files, t.path(), &device).unwrap();
        (source == MapSource::GameControllerDb).then_some(map.0[slot::A])
    };
    assert_eq!(a_of(&format!("{guid},n,b:b0,platform:Mac OS X,")), None);
    assert_eq!(
        a_of(&format!("{guid},n,b:b0,platform:MiSTer,")),
        Some(0x130)
    );
    // the menu core is "MENU"
    assert_eq!(
        a_of(&format!("{guid},n,b:b0,mistercore:SNES,platform:MiSTer,")),
        None
    );
    assert_eq!(
        a_of(&format!("{guid},n,b:b0,mistercore:ME*,platform:MiSTer,")),
        Some(0x130)
    );
    assert_eq!(
        a_of(&format!(
            "{guid},n,b:b0,mistercore:SNES,mistercore:menu,platform:MiSTer,"
        )),
        Some(0x130)
    );
    // Main quirk: a shorter GUID field matches as a prefix
    assert_eq!(a_of("0300,n,b:b1,platform:Linux,"), Some(0x131));
    // comments are skipped
    assert_eq!(a_of(&format!("#{guid},n,b:b0,platform:Linux,")), None);
}

#[test]
fn a_conversion_snapshot_converts_like_the_configuration() {
    let config = fixture_xbox_config();
    config.map_input("lefttrigger", Input::new(3, Axis, 2, 1, true));
    let copy = convert::conversion_snapshot(&config);
    assert_eq!(copy.get_device_id(), config.get_device_id());
    assert_eq!(copy.get_device_name(), config.get_device_name());
    assert_eq!(
        convert::system_map_from_es(&copy, &xbox360(), None),
        convert::system_map_from_es(&config, &xbox360(), None)
    );
}

#[test]
fn a_lookup_reads_main_s_root_and_ini_once() {
    let t = tempfile::tempdir().unwrap();
    let roots = super::super::Roots::under(t.path());
    std::fs::create_dir_all(&roots.media_fat).unwrap();
    let pad = identity(0x045e, 0x028e);
    // no INI: plain ids
    let lookup = MainLookup::read(&roots);
    assert_eq!(lookup.root, roots.media_fat);
    assert!(lookup.unique.is_empty());
    assert_eq!(lookup.system_map_name(&pad), "input_045e_028e_v3.map");
    // controller_unique_mapping=1: the device's hash
    std::fs::write(
        roots.media_fat.join("MiSTer.ini"),
        "[MiSTer]\ncontroller_unique_mapping=1\n",
    )
    .unwrap();
    let lookup = MainLookup::read(&roots);
    assert_eq!(lookup.unique, [1]);
    assert_eq!(lookup.mapping_id(&pad), pad.mapping_id(&[1]));
    assert!(super::super::ini::main_config(&roots, &roots.media_fat).is_some());
    // the INI cannot be read
    std::fs::remove_file(roots.media_fat.join("MiSTer.ini")).unwrap();
    assert!(super::super::ini::main_config(&roots, &roots.media_fat).is_none());
}

#[test]
fn deleting_files_counts_the_ones_removed() {
    let t = tempfile::tempdir().unwrap();
    let (a, b) = (t.path().join("a.map"), t.path().join("b.map"));
    std::fs::write(&a, [0u8; 4]).unwrap();
    assert_eq!(delete_files(&[a.clone(), b]).unwrap(), 1);
    assert!(!a.exists());
    // a directory cannot be removed as a file: the error is reported
    assert!(delete_files(&[t.path().to_path_buf()]).is_err());
}

#[test]
fn keyboards_are_found_in_proc_devices() {
    // a USB keyboard (two nodes: the keys, and its media keys without
    // KEY_A), the power button, a pad and a mouse; x86's 64-bit words
    let text = b"I: Bus=0019 Vendor=0000 Product=0001 Version=0000\n\
N: Name=\"Power Button\"\n\
P: Phys=LNXPWRBN/button/input0\n\
H: Handlers=kbd event0 \n\
B: EV=3\n\
B: KEY=10000000000000 0\n\
\n\
I: Bus=0003 Vendor=046d Product=c31c Version=0110\n\
N: Name=\"Logitech USB Keyboard\"\n\
P: Phys=usb-ff540000.usb-1.2/input0\n\
H: Handlers=sysrq kbd leds event2 \n\
B: EV=120013\n\
B: KEY=1000000000007 ff800000000007ff febeffdff3cfffff fffffffffffffffe\n\
\n\
I: Bus=0003 Vendor=046d Product=c31c Version=0110\n\
N: Name=\"Logitech USB Keyboard Consumer Control\"\n\
H: Handlers=kbd event3 \n\
B: EV=13\n\
B: KEY=1 0 0 0\n\
\n\
I: Bus=0003 Vendor=045e Product=028e Version=0114\n\
N: Name=\"Microsoft X-Box 360 pad\"\n\
H: Handlers=event4 js0 \n\
B: EV=20000b\n\
B: KEY=7cdb000000000000 0 0 0 0\n\
\n\
I: Bus=0003 Vendor=413c Product=301a Version=0111\n\
N: Name=\"Dell Mouse\"\n\
H: Handlers=mouse0 event5 \n\
B: EV=17\n\
B: KEY=70000 0 0 0 0\n";
    assert_eq!(
        identity::proc_keyboards(text),
        [identity::ProcKeyboard {
            name: "Logitech USB Keyboard".into(),
            event: "event2".into(),
        }]
    );
    // 32-bit words (the DE10-Nano's longs): KEY_A is in the last word too
    let arm = b"N: Name=\"Keyboard\"\nH: Handlers=kbd event1 \nB: EV=120013\n\
B: KEY=7 ff800000 7ff febeffdf f3cfffff ffffffff fffffffe\n";
    assert_eq!(identity::proc_keyboards(arm)[0].event, "event1");
    assert!(identity::proc_keyboards(b"").is_empty());
}

#[test]
fn keyboard_remaps_list_their_keys() {
    let mut remap = KbdRemap::default();
    assert!(remap.is_empty());
    remap.0[58] = 29; // Caps Lock -> Left Ctrl
    remap.0[1] = 41; // Esc -> `
    assert!(!remap.is_empty());
    assert_eq!(remap.remapped().collect::<Vec<_>>(), [(1, 41), (58, 29)]);
}

#[test]
fn files_of_several_devices_are_listed_once() {
    let dir = tempfile::tempdir().unwrap();
    let files = MapFiles::new(dir.path());
    let inputs = dir.path().join("config/inputs");
    std::fs::create_dir_all(&inputs).unwrap();
    for name in [
        "input_045e_028e_v3.map",
        "SNES_input_045e_028e_v3.map",
        "input_054c_0ce6_v3.map",
    ] {
        std::fs::write(inputs.join(name), [0u8; 128]).unwrap();
    }
    std::fs::write(dir.path().join("config/kbd_046d_c31c.map"), [0u8; 256]).unwrap();
    let lists = files
        .devices_files(&["045e_028e", "054c_0ce6", "046d_c31c", "1234_5678"])
        .unwrap();
    let names: Vec<Vec<String>> = lists
        .iter()
        .map(|l| {
            l.iter()
                .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        })
        .collect();
    assert_eq!(
        names,
        [
            vec!["SNES_input_045e_028e_v3.map", "input_045e_028e_v3.map"],
            vec!["input_054c_0ce6_v3.map"],
            vec!["kbd_046d_c31c.map"],
            vec![],
        ]
    );
    assert_eq!(
        files.device_files("045e_028e").unwrap().len(),
        lists[0].len()
    );
    assert!(files.devices_files(&[]).unwrap().is_empty());
    // the keyboards with a remap
    std::fs::write(
        dir.path().join("config/kbd_1234_5678_0000abcd.map"),
        [0u8; 256],
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("config/kbd_dir.map")).unwrap();
    std::fs::write(dir.path().join("config/kbd_.map"), [0u8; 256]).unwrap();
    assert_eq!(
        files.kbd_remap_ids().unwrap(),
        ["046d_c31c", "1234_5678_0000abcd"]
    );
    assert!(
        MapFiles::new(&dir.path().join("none"))
            .kbd_remap_ids()
            .unwrap()
            .is_empty()
    );
}
