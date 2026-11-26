use super::*;
use crate::core::input_manager::light_guns::{FAMILIES, MainQuirk};
use std::fs;

const GUN: UsbId = (0x16c0, 0x0f39);

/// A gun Main_MiSTer knows.
fn gun(kind: GunKind, ids: UsbId) -> MainGun {
    let quirk = match kind {
        GunKind::GunCon2 => MainQuirk::LightgunCrt,
        GunKind::XGunner | GunKind::RetroShooter => MainQuirk::LightgunMouse,
        _ => MainQuirk::Lightgun,
    };
    let sinden_mode = (kind == GunKind::Sinden).then_some(SindenMode::Joystick);
    MainGun {
        kind,
        quirk,
        ids,
        sinden_mode,
    }
}

fn sinden(ids: UsbId) -> MainGun {
    gun(GunKind::Sinden, ids)
}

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
        set(&menu_map(&SINDEN)),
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
        set(&core_map(psx, &SINDEN)),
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

#[test]
fn the_guncon_2_s_codes_are_its_kernel_driver_s() {
    // hid-guncon2.c: trigger BTN_X, A BTN_A, B BTN_B, Start, Select; its
    // d-pad hat as Main's KEY_EMU keys (0x300 + (code << 1) - 1 + edge):
    // HAT0X left 0x320, right 0x321, HAT0Y up 0x322, down 0x323
    assert_eq!(
        set(&menu_map(&GUNCON2)),
        [
            (0, 0x321),
            (1, 0x320),
            (2, 0x323),
            (3, 0x322),
            (4, 0x133),
            (5, 0x131),
            (6, 0x130),
            (10, 0x13a),
            (11, 0x13b),
        ]
    );
    // the PSX GunCon: O fires, A is Gun A (Start), B is Gun B (X)
    let psx = find("PSX").unwrap();
    let map = entries(&core_map(psx, &GUNCON2));
    assert_eq!((map[5], map[9], map[6]), (0x133, 0x130, 0x131));
}

#[test]
fn the_guncon_3_s_codes_are_its_kernel_driver_s() {
    // hid-guncon3.c: trigger BTN_A, A1 BTN_B, B1 BTN_Y, C1 BTN_SELECT, C2
    // BTN_THUMBL; stick B as BTN_TRIGGER_HAPPY1-4 (right, left, down, up)
    assert_eq!(
        set(&menu_map(&GUNCON3)),
        [
            (0, 0x2c0),
            (1, 0x2c1),
            (2, 0x2c2),
            (3, 0x2c3),
            (4, 0x130),
            (5, 0x134),
            (6, 0x131),
            (10, 0x13a),
            (11, 0x13d),
        ]
    );
}

#[test]
fn mouse_guns_map_their_mouse_buttons() {
    // QUIRK_LIGHTGUN_MOUSE: BTN_LEFT is the trigger (Main's BTN_MOUSE)
    assert_eq!(set(&menu_map(&XGUNNER)), [(4, 0x110), (6, 0x112)]);
    assert_eq!(
        set(&menu_map(&RETRO_SHOOTER)),
        [(4, 0x110), (5, 0x112), (6, 0x111)]
    );
    let snes = find("SNES").unwrap();
    assert_eq!(
        set(&core_map(snes, &RETRO_SHOOTER)),
        [(4, 0x110), (5, 0x111), (6, 0x112)]
    );
}

#[test]
fn only_guns_with_known_codes_get_maps() {
    for kind in [
        GunKind::Sinden,
        GunKind::GunCon2,
        GunKind::GunCon3,
        GunKind::XGunner,
        GunKind::RetroShooter,
    ] {
        assert!(layout(kind).is_some(), "{kind:?}");
    }
    for kind in [
        GunKind::Gun4Ir,
        GunKind::OpenFire,
        GunKind::Blamcon,
        GunKind::GunConAdapter,
    ] {
        assert!(layout(kind).is_none(), "{kind:?}");
    }
    // the guns with maps are known to Main by `<vid>_<pid>` alone (no
    // UNIQ added: input.cpp:5446-5465)
    let main_adds_to_the_id = |vendor: u16, product: u16| match vendor {
        0x2341 => true,
        0x16c0 => product >> 8 == 0x4,
        0x16d0 => matches!(product, 0x127e | 0x1460),
        0x1209 => matches!(product, 0x595a | 0xface | 0xfaca),
        _ => false,
    };
    for family in FAMILIES.iter().filter(|f| layout(f.kind).is_some()) {
        for rule in family.ids {
            for product in rule.products.0..=rule.products.1 {
                assert!(
                    !main_adds_to_the_id(rule.vendor, product),
                    "{:?} {:04x}:{product:04x}",
                    family.kind,
                    rule.vendor
                );
            }
        }
    }
}

fn sinden_in(ids: UsbId, mode: SindenMode) -> MainGun {
    MainGun {
        sinden_mode: Some(mode),
        ..sinden(ids)
    }
}

/// The joystick mode's codes are the gun manager's table
/// (`light_guns::SINDEN_JOYSTICK_BUTTONS`), the mouse mode's Sinden's
/// default `Button*` keys.
#[test]
fn the_sinden_s_codes_in_both_modes() {
    use crate::core::input_manager::light_guns::{SINDEN_JOYSTICK_BUTTONS, SindenButton as B};
    let joy = |b: B| {
        SINDEN_JOYSTICK_BUTTONS
            .iter()
            .find(|(_, x)| *x == b)
            .map(|&(c, _)| u32::from(c))
            .unwrap()
    };
    assert_eq!(
        SINDEN,
        Layout {
            trigger: joy(B::Trigger),
            fire: joy(B::Trigger) | joy(B::TriggerOffscreen) << 16,
            a: joy(B::FrontLeft),
            b: joy(B::RearLeft),
            start: joy(B::FrontRight),
            select: joy(B::RearRight),
            dpad: [joy(B::Right), joy(B::Left), joy(B::Down), joy(B::Up)],
        }
    );
    // left click (right click off screen), right click, key 1, middle
    // click, key 5, the arrows
    assert_eq!(
        SINDEN_MOUSE,
        Layout {
            trigger: 0x110,
            fire: 0x110 | 0x111 << 16,
            a: 0x111,
            b: 2,
            start: 0x112,
            select: 6,
            dpad: [106, 105, 108, 103],
        }
    );
}

/// The maps follow each Sinden's mode: the joystick mode's, none for the
/// mouse mode (Main gives it no player: [`SINDEN_MOUSE_MAPPED`]), the
/// joystick mode when the mode is not known; the `.CFG` in every case.
#[test]
fn a_sinden_s_maps_follow_its_mode() {
    let fat = Path::new("/media/fat");
    let names = |guns: &[MainGun]| -> Vec<String> {
        files(fat, "PSX-Sinden", guns)
            .into_iter()
            .map(|(p, _)| p.strip_prefix(fat).unwrap().display().to_string())
            .collect()
    };
    let (p1, p2) = ((0x16c0, 0x0f38), (0x16c0, 0x0f39));
    assert_eq!(
        gun_layout(&sinden_in(p1, SindenMode::Joystick)),
        Some(&SINDEN)
    );
    assert_eq!(gun_layout(&sinden_in(p1, SindenMode::MouseKeyboard)), None);
    let unknown = MainGun {
        sinden_mode: None,
        ..sinden(p1)
    };
    assert_eq!(gun_layout(&unknown), Some(&SINDEN));

    // mouse mode alone: the core's options only
    assert_eq!(
        names(&[sinden_in(p1, SindenMode::MouseKeyboard)]),
        ["config/PSX-Sinden.CFG"]
    );
    // player 1 in joystick mode, player 2 in mouse mode
    assert_eq!(
        names(&[
            sinden_in(p1, SindenMode::Joystick),
            sinden_in(p2, SindenMode::MouseKeyboard)
        ]),
        [
            "config/inputs/input_16c0_0f38_v3.map",
            "config/inputs/PSX-Sinden_input_16c0_0f38_v3.map",
            "config/PSX-Sinden.CFG"
        ]
    );
    // the same ids in both modes: the joystick mode's maps, once
    let both = files(
        fat,
        "PSX-Sinden",
        &[
            sinden_in(p1, SindenMode::MouseKeyboard),
            sinden_in(p1, SindenMode::Joystick),
        ],
    );
    assert_eq!(both.len(), 3);
    assert_eq!(both[0].1, menu_map(&SINDEN));

    // nor is a mouse-mode Sinden's existing map given an OSD combo
    let tree = tempfile::tempdir().unwrap();
    let map = tree.path().join("config/inputs/input_16c0_0f38_v3.map");
    fs::create_dir_all(map.parent().unwrap()).unwrap();
    fs::write(&map, menu_map(&SINDEN)).unwrap();
    assert!(fill_osd(tree.path(), &[sinden_in(p1, SindenMode::MouseKeyboard)]).is_empty());
    assert_eq!(
        fill_osd(tree.path(), &[sinden_in(p1, SindenMode::Joystick)]),
        [map]
    );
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
fn every_gun_core_gets_its_files() {
    use button::{FIRE, FRONT_LEFT, FRONT_RIGHT, REAR_LEFT, REAR_RIGHT};
    assert_eq!(CORES.len(), EXPECTED_STATUS.len());
    for suffix in [SUFFIX, GUN_SUFFIX] {
        for &(name, bytes) in EXPECTED_STATUS {
            let tree = tempfile::tempdir().unwrap();
            let fat = tree.path();
            let set = format!("{name}{suffix}");
            let written = write_missing(fat, &set, &[sinden(GUN)]);
            let inputs = fat.join("config/inputs");
            let menu = inputs.join("input_16c0_0f39_v3.map");
            let map = inputs.join(format!("{set}_input_16c0_0f39_v3.map"));
            let cfg = fat.join(format!("config/{set}.CFG"));
            assert_eq!(written, [menu.clone(), map.clone(), cfg.clone()], "{name}");

            assert_eq!(fs::read(&menu).unwrap(), menu_map(&SINDEN), "{name}");

            let core = entries(&fs::read(&map).unwrap());
            assert_eq!(core[..4], [0x129, 0x128, 0x127, 0x126], "{name}: the d-pad");
            let fire = FIRE_BIT.iter().find(|f| f.0 == name).unwrap().1;
            assert_eq!(core[fire], FIRE, "{name}: the trigger");
            // each side button at most once, Start on the front right
            for code in [FRONT_LEFT, FRONT_RIGHT, REAR_LEFT, REAR_RIGHT] {
                assert!(core.iter().filter(|&&c| c == code).count() <= 1, "{name}");
            }
            assert!(core.contains(&FRONT_RIGHT), "{name}");

            // every gun fires on the same bit
            let guncon = entries(&core_map(find(name).unwrap(), &GUNCON2));
            assert_eq!(guncon[fire], 0x133, "{name}");

            let status = fs::read(&cfg).unwrap();
            let mut expected = [0u8; 16];
            for &(byte, value) in bytes {
                expected[byte] = value;
            }
            assert_eq!(status, expected, "{name}");
        }
    }
}

#[test]
fn several_kinds_of_guns_share_the_setname() {
    let tree = tempfile::tempdir().unwrap();
    let fat = tree.path();
    let guncon = (0x0b9a, 0x016a);
    let gun4ir = (0x2341, 0x8042);
    let written = write_missing(
        fat,
        "SNES-Gun",
        &[
            gun(GunKind::GunCon2, guncon),
            gun(GunKind::Gun4Ir, gun4ir),
            sinden(GUN),
        ],
    );
    let inputs = fat.join("config/inputs");
    // the GUN4IR's codes are unknown: no map for it, the options all the same
    assert_eq!(
        written,
        [
            inputs.join("input_0b9a_016a_v3.map"),
            inputs.join("input_16c0_0f39_v3.map"),
            inputs.join("SNES-Gun_input_0b9a_016a_v3.map"),
            inputs.join("SNES-Gun_input_16c0_0f39_v3.map"),
            fat.join("config/SNES-Gun.CFG"),
        ]
    );
    let snes = find("SNES").unwrap();
    assert_eq!(
        fs::read(inputs.join("SNES-Gun_input_0b9a_016a_v3.map")).unwrap(),
        core_map(snes, &GUNCON2)
    );
    // a GUN4IR alone: the options only
    let tree = tempfile::tempdir().unwrap();
    let written = write_missing(tree.path(), "NES-Gun", &[gun(GunKind::Gun4Ir, gun4ir)]);
    assert_eq!(written, [tree.path().join("config/NES-Gun.CFG")]);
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

    let guns = [sinden(GUN), sinden((0x16c0, 0x0f38))];
    let second = inputs.join("input_16c0_0f38_v3.map");
    let second_core = inputs.join("NES-Sinden_input_16c0_0f38_v3.map");
    let written = write_missing(fat, "NES-Sinden", &guns);
    assert_eq!(written, [second.clone(), second_core.clone()]);
    assert_eq!(fs::read(&menu).unwrap(), b"mine");
    assert_eq!(fs::read(&cfg).unwrap(), b"my settings");
    assert!(!target.exists());
    assert_eq!(fs::read(&second).unwrap(), menu_map(&SINDEN));
    assert_eq!(
        fs::read(&second_core).unwrap(),
        core_map(find("NES").unwrap(), &SINDEN)
    );

    // everything there: nothing written again
    assert!(write_missing(fat, "NES-Sinden", &guns).is_empty());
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
        write_missing(fat, "InputTest-Sinden", &[sinden((0x16d0, 0x0f01))]),
        [fat.join("config/inputs/input_16d0_0f01_v3.map")]
    );
    // no gun known: the core's settings only
    let written = write_missing(fat, "SMS-Sinden", &[]);
    assert_eq!(written, [fat.join("config/SMS-Sinden.CFG")]);
}

#[test]
fn settings_names_of_the_light_gun_cores() {
    assert_eq!(setname("_LightGun/PSX-Sinden"), Some("PSX-Sinden"));
    assert_eq!(
        setname("_LightGun/PSX_DualSDRAM-Sinden"),
        Some("PSX_DualSDRAM-Sinden")
    );
    assert_eq!(setname("_Console/PSX"), None);
    assert_eq!(setname("_Console/PSX-Sinden"), None);
    assert_eq!(setname("_LightGun/-Sinden"), None);
    assert_eq!(setname("PSX-Sinden"), None);
    // a Sinden build's, else the official core's of a gun core
    assert_eq!(
        gun_setname("_LightGun/PSX-Sinden").as_deref(),
        Some("PSX-Sinden")
    );
    assert_eq!(gun_setname("_Console/PSX").as_deref(), Some("PSX-Gun"));
    assert_eq!(
        gun_setname("_Console/PSX_20240101").as_deref(),
        Some("PSX-Gun")
    );
    assert_eq!(gun_setname("_Console/snes").as_deref(), Some("SNES-Gun"));
    assert_eq!(gun_setname("_Console/Gameboy"), None);
    assert_eq!(
        gun_setname("_LightGun/InputTest-Sinden").as_deref(),
        Some("InputTest-Sinden")
    );
    assert_eq!(core_of("PSX-Sinden"), "PSX");
    assert_eq!(core_of("PSX-Gun"), "PSX");
    assert_eq!(core_of("PSX"), "PSX");
    // Main's core_name is char[32]
    assert!(
        CORES
            .iter()
            .all(|c| c.core.len() + SUFFIX.len().max(GUN_SUFFIX.len()) < 32)
    );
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
    // an official gun core: its `-Gun` settings
    let mut official = Mgl::new("_Console/PSX");
    assert_eq!(prepare_mgl(&mut official, None).as_deref(), Some("PSX-Gun"));
    assert_eq!(official.setname.as_deref(), Some("PSX-Gun"));
    assert!(official.setname_same_dir);
    assert_eq!(official.options.len(), 2);
    // a core without a gun option: unchanged
    let mut plain = Mgl::new("_Console/Gameboy");
    assert_eq!(prepare_mgl(&mut plain, None), None);
    assert_eq!(plain, Mgl::new("_Console/Gameboy"));
    // a Sinden build without gun data: its own settings name only
    let mut test = Mgl::new("_LightGun/InputTest-Sinden");
    prepare_mgl(&mut test, None);
    assert_eq!(test.setname.as_deref(), Some("InputTest-Sinden"));
    assert!(test.options.is_empty());
}

// ---- the OSD combo of an existing menu map ------------------------------

/// A menu map with `entries` set (index, code) and the rest 0.
fn map_with(entries: &[(usize, u32)]) -> Vec<u8> {
    map_bytes(entries.iter().copied())
}

/// The board's Sinden map, as it was before the OSD entries.
fn board_map() -> Vec<u8> {
    menu_map(&SINDEN)
}

fn menu_path(fat: &Path) -> PathBuf {
    fat.join("config/inputs/input_16c0_0f39_v3.map")
}

fn put(fat: &Path, bytes: &[u8]) -> PathBuf {
    let path = menu_path(fat);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn a_map_without_osd_entries_gets_select_and_start() {
    let tree = tempfile::tempdir().unwrap();
    let path = put(tree.path(), &board_map());
    let filled = fill_osd(tree.path(), &[sinden(GUN)]);
    assert_eq!(filled, std::slice::from_ref(&path));
    let after = fs::read(&path).unwrap();
    let e = entries(&after);
    // the Sinden's rear right (Select) and front right (Start)
    assert_eq!((e[21], e[22]), (0x125, 0x123));
    assert_eq!((e[10], e[11]), (0x125, 0x123));
    // nothing else changed: byte for byte, but the two entries
    let before = board_map();
    for (i, (a, b)) in before.iter().zip(&after).enumerate() {
        if !(84..92).contains(&i) {
            assert_eq!(a, b, "byte {i}");
        }
    }
    let mut expected = entries(&before);
    expected[21] = 0x125;
    expected[22] = 0x123;
    assert_eq!(
        after,
        expected
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<u8>>()
    );
    // nothing is left beside the map (the write is a rename)
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    // a second launch has nothing to do
    assert!(fill_osd(tree.path(), &[sinden(GUN)]).is_empty());
    assert_eq!(fs::read(&path).unwrap(), after);
}

#[test]
fn the_conversions_rule_picks_the_combo() {
    let fill = osd_fill(&board_map()).unwrap();
    assert_eq!(fill.osd, (0x125, 0x123));
    assert_eq!(fill.choice, OsdChoice::SelectStart);
    assert_eq!(
        no_hotkey_osd(0x125, 0x123, false),
        (0x125, 0x123, OsdChoice::SelectStart)
    );
}

#[test]
fn osd_entries_the_user_set_are_never_touched() {
    for set in [
        // the OSD button alone (one code in both, as Main writes it)
        [(21, 0x13c), (22, 0x13c)],
        // a combo of the user's
        [(21, 0x122), (22, 0x124)],
        // a hold OSD (Main's `OSD_HOLD_MARKER`)
        [(21, 0xFFFF), (22, 0x124)],
        // only one of the two
        [(21, 0), (22, 0x124)],
        [(21, 0x124), (22, 0)],
    ] {
        let tree = tempfile::tempdir().unwrap();
        let mut entries = vec![(10, 0x125), (11, 0x123)];
        entries.extend(set);
        let bytes = map_with(&entries);
        let path = put(tree.path(), &bytes);
        assert!(fill_osd(tree.path(), &[sinden(GUN)]).is_empty(), "{set:?}");
        assert_eq!(fs::read(&path).unwrap(), bytes, "{set:?}");
    }
}

#[test]
fn a_map_without_select_or_start_is_left_alone() {
    for entries in [
        vec![(4, 0x120)],
        vec![(4, 0x120), (10, 0x125)],
        vec![(4, 0x120), (11, 0x123)],
        // both on one button: no combo
        vec![(10, 0x123), (11, 0x123)],
        // a second code in an entry: Main would never match it
        vec![(10, 0x125 | (0x124 << 16)), (11, 0x123)],
    ] {
        let tree = tempfile::tempdir().unwrap();
        let bytes = map_with(&entries);
        let path = put(tree.path(), &bytes);
        assert!(
            fill_osd(tree.path(), &[sinden(GUN)]).is_empty(),
            "{entries:?}"
        );
        assert_eq!(fs::read(&path).unwrap(), bytes, "{entries:?}");
    }
}

#[test]
fn only_a_regular_whole_map_is_filled() {
    let tree = tempfile::tempdir().unwrap();
    let fat = tree.path();
    // no file: nothing is written (write_missing's job)
    assert!(fill_osd(fat, &[sinden(GUN)]).is_empty());
    assert!(!menu_path(fat).exists());
    // a short or a long file
    for bytes in [
        board_map()[..100].to_vec(),
        [board_map(), vec![0; 4]].concat(),
    ] {
        let path = put(fat, &bytes);
        assert!(fill_osd(fat, &[sinden(GUN)]).is_empty());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    // a link is the user's, whatever it points to
    let path = menu_path(fat);
    fs::remove_file(&path).unwrap();
    let target = fat.join("elsewhere.map");
    fs::write(&target, board_map()).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(fill_osd(fat, &[sinden(GUN)]).is_empty());
    assert_eq!(fs::read(&target).unwrap(), board_map());
}

#[test]
fn each_gun_of_a_known_layout_is_filled_once() {
    let tree = tempfile::tempdir().unwrap();
    let fat = tree.path();
    let first = put(fat, &board_map());
    let second = fat.join("config/inputs/input_16c0_0f38_v3.map");
    fs::write(&second, menu_map(&SINDEN)).unwrap();
    // a gun twice is one write
    let guns = [sinden(GUN), sinden(GUN), sinden((0x16c0, 0x0f38))];
    assert_eq!(fill_osd(fat, &guns), [first, second]);
    // a GunCon 2's Select and Start are BTN_SELECT / BTN_START
    let guncon = fat.join("config/inputs/input_0b9a_0800_v3.map");
    fs::write(&guncon, menu_map(&GUNCON2)).unwrap();
    let guncon2 = gun(GunKind::GunCon2, (0x0b9a, 0x0800));
    assert_eq!(fill_osd(fat, &[guncon2]), std::slice::from_ref(&guncon));
    let e = entries(&fs::read(&guncon).unwrap());
    assert_eq!((e[21], e[22]), (0x13a, 0x13b));
    // X-Gunner: Start and Select are keyboard keys, no combo
    let xg = fat.join("config/inputs/input_1111_2222_v3.map");
    fs::write(&xg, menu_map(&XGUNNER)).unwrap();
    let xgunner = gun(GunKind::XGunner, (0x1111, 0x2222));
    assert!(fill_osd(fat, &[xgunner]).is_empty());
}
