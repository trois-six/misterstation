//! Characterization tests of Main_MiSTer's advanced button maps. The
//! fixtures were written by a C program using Main's `advancedButtonMap`
//! layout and the logic of its `input_advanced_save_entry`,
//! `input_advanced_delete` and `input_advanced_find_match` (see
//! `docs/porting/mister-system-input.md`, "Advanced button maps").

use std::path::Path;

use super::*;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/mister-system/input"
);

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

fn entry(inputs: &[u16], outputs: &[u16], mask: u32, autofire: i32) -> AdvancedEntry {
    let mut e = AdvancedEntry {
        button_mask: mask,
        autofire_idx: autofire,
        ..AdvancedEntry::default()
    };
    e.set_inputs(inputs);
    e.set_outputs(outputs);
    e
}

/// The four entries the fixture generator saved, in order.
fn fixture_entries() -> [AdvancedEntry; 4] {
    [
        // A (BTN_SOUTH) -> KEY_A
        entry(&[0x130], &[30], 0, 0),
        // L + R -> KEY_LEFTCTRL + KEY_F1
        entry(&[0x136, 0x137], &[29, 59], 0, 0),
        // B -> the core's first two buttons, autofire rate 2
        entry(&[0x131], &[], (1 << 4) | (1 << 5), 2),
        // hat right -> the pad's 0x133 button
        entry(&[0x321], &[0x133], 0, 0),
    ]
}

/// The map the generator built through Main's `input_advanced_save_entry`.
fn built_map() -> AdvancedMap {
    let mut map = AdvancedMap::default();
    for (i, e) in fixture_entries().into_iter().enumerate() {
        assert_eq!(map.save_entry(None, e), SaveOutcome::Stored(i));
    }
    map
}

#[test]
fn layout_is_main_struct() {
    assert_eq!(ENTRY_BYTES, 24);
    assert_eq!(ADVANCED_MAP_BYTES, 768);
    let mut map = AdvancedMap::default();
    map.0[1] = AdvancedEntry {
        button_mask: 0x0403_0201,
        output_codes: [0x0605, 0x0807, 0x0a09, 0x0c0b],
        input_codes: [0x0e0d, 0x100f, 0x1211, 0x1413],
        autofire_idx: -2,
    };
    let bytes = map.to_bytes();
    assert!(bytes[..24].iter().all(|&b| b == 0));
    assert_eq!(
        &bytes[24..48],
        &[
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 0xfe, 0xff,
            0xff, 0xff
        ]
    );
}

#[test]
fn reads_main_file() {
    let map = AdvancedMap::from_bytes(&fixture("SNES_advanced_input_045e_028e_v1.map")).unwrap();
    assert_eq!(map.entries(), &fixture_entries());
    assert!(!map.is_full());
}

#[test]
fn writes_main_file_byte_for_byte() {
    let bytes = fixture("SNES_advanced_input_045e_028e_v1.map");
    assert_eq!(built_map().to_bytes().as_slice(), bytes.as_slice());
    let map = AdvancedMap::from_bytes(&bytes).unwrap();
    assert_eq!(map.to_bytes().as_slice(), bytes.as_slice());
}

#[test]
fn same_inputs_replace_an_entry() {
    let mut map = built_map();
    // R + L (any order) is the L + R entry
    let e = entry(&[0x137, 0x136], &[57], 0, 0);
    assert_eq!(map.find_match(&e), Some(1));
    assert_eq!(map.save_entry(None, e), SaveOutcome::Stored(1));
    assert_eq!(
        map.to_bytes().as_slice(),
        fixture("SNES_advanced_input_045e_028e_v1.replaced.map").as_slice()
    );
    // a subset is not the same chord
    assert_eq!(map.find_match(&entry(&[0x137], &[1], 0, 0)), None);
}

#[test]
fn delete_moves_the_next_entries_up() {
    let mut map =
        AdvancedMap::from_bytes(&fixture("SNES_advanced_input_045e_028e_v1.replaced.map")).unwrap();
    map.delete(1);
    let expected = fixture("SNES_advanced_input_045e_028e_v1.deleted.map");
    assert_eq!(map.to_bytes().as_slice(), expected.as_slice());
    // an incomplete new entry is not stored
    assert_eq!(
        map.save_entry(None, entry(&[0x13a], &[], 0, 0)),
        SaveOutcome::Removed
    );
    assert_eq!(map.to_bytes().as_slice(), expected.as_slice());
    assert_eq!(map.entries().len(), 3);
}

#[test]
fn editing_an_entry_in_place_or_emptying_it() {
    let mut map = built_map();
    let mut e = map.entries()[2];
    e.autofire_idx = 1;
    assert_eq!(map.save_entry(Some(2), e), SaveOutcome::Stored(2));
    assert_eq!(map.entries()[2].autofire_idx, 1);
    // no output nor core button left: Main deletes it
    e.button_mask = 0;
    assert_eq!(map.save_entry(Some(2), e), SaveOutcome::Removed);
    assert_eq!(map.entries().len(), 3);
    assert_eq!(map.entries()[2], fixture_entries()[3]);
}

#[test]
fn full_map() {
    let mut map = AdvancedMap::default();
    for (i, code) in (0..ADVANCED_MAP_MAX).zip(0x130u16..) {
        let outcome = map.save_entry(None, entry(&[code], &[30], 0, 0));
        assert_eq!(outcome, SaveOutcome::Stored(i));
    }
    assert!(map.is_full());
    assert_eq!(
        map.save_entry(None, entry(&[0x200], &[30], 0, 0)),
        SaveOutcome::Full
    );
    // same inputs still replace
    assert_eq!(
        map.save_entry(None, entry(&[0x131], &[31], 0, 0)),
        SaveOutcome::Stored(1)
    );
    // Main bug fixed: the last slot is cleared, not left twice
    map.delete(0);
    assert_eq!(map.entries().len(), ADVANCED_MAP_MAX - 1);
    assert_eq!(map.0[ADVANCED_MAP_MAX - 1], AdvancedEntry::default());
}

#[test]
fn short_and_empty_files() {
    assert_eq!(AdvancedMap::from_bytes(&[]), None);
    let bytes = fixture("SNES_advanced_input_045e_028e_v1.map");
    let map = AdvancedMap::from_bytes(&bytes[..30]).unwrap();
    assert_eq!(map.entries(), &fixture_entries()[..1]);
    // zeros: a map without entries (it stops the jk conversion)
    assert!(AdvancedMap::from_bytes(&[0; 768]).unwrap().is_empty());
}

#[test]
fn converts_the_joystick_to_keyboard_map() {
    let map = AdvancedMap::from_jk_map(&fixture("MENU_input_045e_028e_jk.map")).unwrap();
    assert_eq!(
        map.entries(),
        &[entry(&[0x13a], &[1], 0, 0), entry(&[0x13b], &[28], 0, 0)]
    );
    assert_eq!(AdvancedMap::from_jk_map(&[]), None);
    // Main bug avoided: more than 32 codes keep the first 32
    let mut jk = vec![0u8; 2048];
    for code in 0..40usize {
        jk[(0x130 + code) * 2] = 30;
    }
    let map = AdvancedMap::from_jk_map(&jk).unwrap();
    assert_eq!(map.entries().len(), ADVANCED_MAP_MAX);
    assert_eq!(map.entries()[31].input_codes[0], 0x130 + 31);
}

#[test]
fn capture_keeps_four_codes() {
    let e = entry(&[1, 2, 0, 3, 4, 5], &[], 0, 0);
    assert_eq!(e.input_codes, [1, 2, 3, 5]);
    assert_eq!(codes(&e.input_codes).collect::<Vec<_>>(), [1, 2, 3, 5]);
    assert!(entry(&[30], &[], 0, 0).is_keyboard_input());
    assert!(entry(&[256], &[], 0, 0).is_keyboard_input());
    assert!(!entry(&[0x130], &[], 0, 0).is_keyboard_input());
    let e = entry(&[0x130], &[], (1 << 4) | (1 << 31), 0);
    assert_eq!(e.core_buttons().collect::<Vec<_>>(), [4, 31]);
}

#[test]
fn file_names() {
    assert_eq!(
        MapFiles::advanced_map_name(None, "045e_028e", false),
        "advanced_input_045e_028e_v1.map"
    );
    assert_eq!(
        MapFiles::advanced_map_name(Some("SNES"), "045e_028e", true),
        "SNES_advanced_input_045e_028e_m_v1.map"
    );
    assert_eq!(
        MapFiles::jk_map_name(None, "045e_028e"),
        "MENU_input_045e_028e_jk.map"
    );
    assert_eq!(
        MapFiles::jk_map_name(Some("SNES"), "045e_028e"),
        "SNES_input_045e_028e_jk.map"
    );
    assert_eq!(
        core_of_file_name("SNES_advanced_input_045e_028e_v1.map"),
        Some("SNES")
    );
    assert_eq!(
        core_of_file_name("TGFX16_input_045e_028e_v3.map"),
        Some("TGFX16")
    );
    assert_eq!(
        core_of_file_name("MENU_input_045e_028e_jk.map"),
        Some("MENU")
    );
    assert_eq!(core_of_file_name("advanced_input_045e_028e_v1.map"), None);
    assert_eq!(core_of_file_name("input_045e_028e_v3.map"), None);
    assert_eq!(core_of_file_name("kbd_045e_028e.map"), None);
    assert_eq!(core_of_file_name("SNES.CFG"), None);
}

#[test]
fn load_save_and_clear() {
    let t = tempfile::tempdir().unwrap();
    let files = MapFiles::new(t.path());
    let (map, source) = files.load_advanced(Some("SNES"), "045e_028e").unwrap();
    assert!(map.is_empty());
    assert_eq!(source, AdvancedSource::None);

    // the menu core's old joystick-to-keyboard map, in the legacy place
    std::fs::create_dir_all(t.path().join("config")).unwrap();
    let jk = t.path().join("config/MENU_input_045e_028e_jk.map");
    std::fs::write(&jk, fixture("MENU_input_045e_028e_jk.map")).unwrap();
    let (map, source) = files.load_advanced(None, "045e_028e").unwrap();
    assert_eq!(map.entries().len(), 2);
    assert_eq!(source, AdvancedSource::JoyKey(jk.clone()));

    // saved: the advanced file wins, the jk map is left alone
    let path = files
        .save_advanced(None, "045e_028e", &built_map())
        .unwrap();
    assert_eq!(
        path,
        t.path()
            .join("config/inputs/advanced_input_045e_028e_v1.map")
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        fixture("SNES_advanced_input_045e_028e_v1.map")
    );
    assert!(jk.is_file());
    let (map, source) = files.load_advanced(None, "045e_028e").unwrap();
    assert_eq!(map, built_map());
    assert_eq!(source, AdvancedSource::File(path.clone()));

    // emptied: zeros are written, the jk map stays unused
    files
        .save_advanced(None, "045e_028e", &AdvancedMap::default())
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), vec![0u8; 768]);
    let (map, source) = files.load_advanced(None, "045e_028e").unwrap();
    assert!(map.is_empty());
    assert_eq!(source, AdvancedSource::File(path.clone()));

    // cleared: the file goes, the jk map is converted again
    assert!(files.delete_advanced(None, "045e_028e").unwrap());
    assert!(!files.delete_advanced(None, "045e_028e").unwrap());
    let (_, source) = files.load_advanced(None, "045e_028e").unwrap();
    assert_eq!(source, AdvancedSource::JoyKey(jk));
}

#[test]
fn mapped_cores_lists_main_names() {
    let t = tempfile::tempdir().unwrap();
    let files = MapFiles::new(t.path());
    assert!(files.mapped_cores().unwrap().is_empty());
    let inputs = t.path().join("config/inputs");
    std::fs::create_dir_all(&inputs).unwrap();
    for name in [
        "SNES_input_045e_028e_v3.map",
        "TGFX16_advanced_input_054c_05c4_v1.map",
        "input_045e_028e_v3.map",
        "advanced_input_045e_028e_v1.map",
        "MENU_input_045e_028e_jk.map",
    ] {
        std::fs::write(inputs.join(name), [0u8; 4]).unwrap();
    }
    std::fs::write(t.path().join("config/Genesis_input_045e_028e_v3.map"), [1]).unwrap();
    std::fs::write(t.path().join("config/snes_input_054c_05c4_v3.map"), [1]).unwrap();
    std::fs::write(t.path().join("config/kbd_046d_c31c.map"), [1]).unwrap();
    assert_eq!(files.mapped_cores().unwrap(), ["Genesis", "SNES", "TGFX16"]);
}

#[test]
fn autofire_names() {
    assert_eq!(
        autofire_rate_names(None),
        ["disabled", "10.0hz", "15.0hz", "30.0hz"]
    );
    assert_eq!(
        autofire_rate_names(Some("5.0,0b1100,garegga,,40,abc, 12")),
        [
            "disabled",
            "5.0hz",
            "custom (15.0hz)",
            "GAREGGA (8.6hz)",
            "12.0hz"
        ]
    );
    // nothing valid: Main's defaults
    assert_eq!(autofire_rate_names(Some("0,99")).len(), 4);
    // 7 Hz: a 9-frame cycle (ceil(60 / 7))
    assert_eq!(autofire_rate_names(Some("7"))[1], "6.7hz");
}
