use super::*;
use std::fs;

const GUN: UsbId = (0x16c0, 0x0f39);

/// A Main input map's entries.
fn entries(bytes: &[u8]) -> Vec<u32> {
    assert_eq!(bytes.len(), 128);
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect()
}

/// The non-zero entries of a map.
fn set(bytes: &[u8]) -> Vec<(usize, u32)> {
    entries(bytes)
        .into_iter()
        .enumerate()
        .filter(|&(_, v)| v != 0)
        .collect()
}

#[test]
fn the_menu_map_is_the_one_checked_on_the_board() {
    // right, left, down, up, A (trigger), B (rear left), X (front left),
    // Select (rear right), Start (front right)
    assert_eq!(
        set(&menu_map()),
        [
            (0, 0x129),
            (1, 0x128),
            (2, 0x127),
            (3, 0x126),
            (4, 0x120),
            (5, 0x124),
            (6, 0x122),
            (10, 0x125),
            (11, 0x123),
        ]
    );
}

#[test]
fn the_psx_core_map_is_the_one_checked_on_the_board() {
    let psx = find("PSX").unwrap();
    assert_eq!(
        set(&core_map(psx)),
        [
            (0, 0x129),
            (1, 0x128),
            (2, 0x127),
            (3, 0x126),
            (4, 0x123),
            (5, 0x120 | (0x121 << 16)),
            (6, 0x124),
            (8, 0x125),
            (9, 0x122),
        ]
    );
    // Pad1 O[48:45] and Pad2 O[52:49] = 4 (GunCon)
    let status = status_bytes(psx);
    assert_eq!(status[5], 0x80);
    assert_eq!(status[6], 0x08);
    assert_eq!(status.iter().filter(|&&b| b != 0).count(), 2);
}

/// The `.CFG` bytes expected per core (byte, value), computed by hand from
/// the `CONF_STR` lines cited in the table.
const EXPECTED_STATUS: &[(&str, &[(usize, u8)])] = &[
    // Port1 Input o[41:38] = 3
    ("Atari7800", &[(4, 0xc0)]),
    // Swap O4, Gun Control o[41:40] = 1
    ("Genesis", &[(0, 0x10), (5, 0x01)]),
    ("MegaDrive", &[(0, 0x10), (5, 0x01)]),
    // and Gun Type o[45] = 0 (Justifier)
    ("MegaCD", &[(0, 0x10), (5, 0x01)]),
    // Gun Control O[19:18] = 1
    ("SMS", &[(2, 0x04)]),
    // Zapper Trigger O[21] = 1, Peripheral o[34:32] = 2
    ("NES", &[(2, 0x20), (4, 0x02)]),
    // Super Scope O[26:25] = 1
    ("SNES", &[(3, 0x02)]),
    ("PSX", &[(5, 0x80), (6, 0x08)]),
    ("PSX_DualSDRAM", &[(5, 0x80), (6, 0x08)]),
    // Pad 1 O[18:15] = 1, Pad 2 O[45:42] = 1
    ("Saturn", &[(1, 0x80), (5, 0x04)]),
    ("Saturn_DS", &[(1, 0x80), (5, 0x04)]),
];

/// The joystick bit the gun fires with, per core (from each core's
/// `lightgun.sv` or gun wiring).
const FIRE_BIT: &[(&str, usize)] = &[
    ("Atari7800", 4),
    ("Genesis", 4),
    ("MegaDrive", 4),
    ("MegaCD", 4),
    ("SMS", 4),
    ("NES", 10),
    ("SNES", 4),
    ("PSX", 5),
    ("PSX_DualSDRAM", 5),
    ("Saturn", 4),
    ("Saturn_DS", 4),
];

#[test]
fn every_core_of_the_sinden_database_gets_its_files() {
    assert_eq!(CORES.len(), EXPECTED_STATUS.len());
    for &(name, bytes) in EXPECTED_STATUS {
        let tree = tempfile::tempdir().unwrap();
        let fat = tree.path();
        let set = format!("{name}-Sinden");
        let written = write_missing(fat, &set, &[GUN]);
        let inputs = fat.join("config/inputs");
        let menu = inputs.join("input_16c0_0f39_v3.map");
        let map = inputs.join(format!("{set}_input_16c0_0f39_v3.map"));
        let cfg = fat.join(format!("config/{set}.CFG"));
        assert_eq!(written, [menu.clone(), map.clone(), cfg.clone()], "{name}");

        assert_eq!(fs::read(&menu).unwrap(), menu_map(), "{name}");

        let core = entries(&fs::read(&map).unwrap());
        assert_eq!(core[..4], [0x129, 0x128, 0x127, 0x126], "{name}: the d-pad");
        let fire = FIRE_BIT.iter().find(|f| f.0 == name).unwrap().1;
        assert_eq!(core[fire], button::FIRE, "{name}: the trigger");
        // each side button at most once, Start on the front right
        for code in [FRONT_LEFT, FRONT_RIGHT, REAR_LEFT, REAR_RIGHT] {
            assert!(core.iter().filter(|&&c| c == code).count() <= 1, "{name}");
        }
        assert!(core.contains(&FRONT_RIGHT), "{name}");

        let status = fs::read(&cfg).unwrap();
        let mut expected = [0u8; 16];
        for &(byte, value) in bytes {
            expected[byte] = value;
        }
        assert_eq!(status, expected, "{name}");
    }
}

#[test]
fn files_already_there_are_never_replaced() {
    let tree = tempfile::tempdir().unwrap();
    let fat = tree.path();
    let inputs = fat.join("config/inputs");
    fs::create_dir_all(&inputs).unwrap();
    // the user's own menu mapping and core settings
    let menu = inputs.join("input_16c0_0f39_v3.map");
    let cfg = fat.join("config/NES-Sinden.CFG");
    fs::write(&menu, b"mine").unwrap();
    fs::write(&cfg, b"my settings").unwrap();
    // and a link the user put there
    let target = fat.join("elsewhere.map");
    let map = inputs.join("NES-Sinden_input_16c0_0f39_v3.map");
    std::os::unix::fs::symlink(&target, &map).unwrap();

    let second = inputs.join("input_16c0_0f38_v3.map");
    let second_core = inputs.join("NES-Sinden_input_16c0_0f38_v3.map");
    let written = write_missing(fat, "NES-Sinden", &[GUN, (0x16c0, 0x0f38)]);
    assert_eq!(written, [second.clone(), second_core.clone()]);
    assert_eq!(fs::read(&menu).unwrap(), b"mine");
    assert_eq!(fs::read(&cfg).unwrap(), b"my settings");
    assert!(!target.exists());
    assert_eq!(fs::read(&second).unwrap(), menu_map());
    assert_eq!(
        fs::read(&second_core).unwrap(),
        core_map(find("NES").unwrap())
    );

    // everything there: nothing written again
    assert!(write_missing(fat, "NES-Sinden", &[GUN, (0x16c0, 0x0f38)]).is_empty());
    // no temporary file left
    let mut names: Vec<_> = fs::read_dir(&inputs)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "NES-Sinden_input_16c0_0f38_v3.map",
            "NES-Sinden_input_16c0_0f39_v3.map",
            "input_16c0_0f38_v3.map",
            "input_16c0_0f39_v3.map",
        ]
    );
}

#[test]
fn a_core_without_gun_data_gets_the_menu_map_only() {
    let tree = tempfile::tempdir().unwrap();
    let fat = tree.path();
    assert_eq!(
        write_missing(fat, "InputTest-Sinden", &[(0x16d0, 0x0f01)]),
        [fat.join("config/inputs/input_16d0_0f01_v3.map")]
    );
    // no gun known: the core's settings only
    let written = write_missing(fat, "SMS-Sinden", &[]);
    assert_eq!(written, [fat.join("config/SMS-Sinden.CFG")]);
}

#[test]
fn settings_names_of_the_sinden_builds() {
    assert_eq!(setname("_LightGun/PSX-Sinden"), Some("PSX-Sinden"));
    assert_eq!(
        setname("_LightGun/PSX_DualSDRAM-Sinden"),
        Some("PSX_DualSDRAM-Sinden")
    );
    assert_eq!(setname("_Console/PSX"), None);
    assert_eq!(setname("_Console/PSX-Sinden"), None);
    assert_eq!(setname("_LightGun/-Sinden"), None);
    assert_eq!(setname("PSX-Sinden"), None);
    assert_eq!(core_of("PSX-Sinden"), "PSX");
    assert_eq!(core_of("PSX"), "PSX");
    // Main's core_name is char[32]
    assert!(CORES.iter().all(|c| c.core.len() + SUFFIX.len() < 32));
}

#[test]
fn the_peripheral_follows_the_game() {
    let names = |core: &str, kind: Option<&str>| -> Vec<(String, String)> {
        mgl_options(find(core).unwrap(), kind)
            .into_iter()
            .map(|o| (o.name, o.value))
            .collect()
    };
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(
        names("PSX", None),
        [pair("Pad1", "GunCon"), pair("Pad2", "GunCon")]
    );
    assert_eq!(
        names("PSX", Some("justifier")),
        [pair("Pad1", "Justifier"), pair("Pad2", "Justifier")]
    );
    assert_eq!(
        names("SNES", Some("macsrifle")),
        [pair("Gun Type", "Super Scope")]
    );
    assert_eq!(
        names("SNES", Some("justifier")),
        [pair("Gun Type", "Justifier")]
    );
    assert_eq!(names("MegaCD", None), [pair("Gun Type", "Justifier")]);
    assert!(names("NES", Some("justifier")).is_empty());
    assert!(names("Genesis", Some("justifier")).is_empty());
}

#[test]
fn the_mgl_gets_the_settings_name_and_the_peripheral() {
    let mut mgl = Mgl::new("_LightGun/PSX-Sinden");
    assert_eq!(
        prepare_mgl(&mut mgl, Some("justifier")).as_deref(),
        Some("PSX-Sinden")
    );
    assert_eq!(
        mgl.to_xml().unwrap(),
        "<mistergamedescription>\n\
         \t<rbf>_LightGun/PSX-Sinden</rbf>\n\
         \t<setname same_dir=\"1\">PSX-Sinden</setname>\n\
         \t<option name=\"Pad1\" value=\"Justifier\"/>\n\
         \t<option name=\"Pad2\" value=\"Justifier\"/>\n\
         </mistergamedescription>\n"
    );
    // an official core: unchanged
    let mut plain = Mgl::new("_Console/PSX");
    assert_eq!(prepare_mgl(&mut plain, None), None);
    assert_eq!(plain, Mgl::new("_Console/PSX"));
    // a Sinden build without gun data: its own settings name only
    let mut test = Mgl::new("_LightGun/InputTest-Sinden");
    prepare_mgl(&mut test, None);
    assert_eq!(test.setname.as_deref(), Some("InputTest-Sinden"));
    assert!(test.options.is_empty());
}
