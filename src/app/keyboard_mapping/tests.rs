use super::*;
use crate::app::guis::test_util::{Fixture, child};
use crate::core::installation::set_batocera_for_test;

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn write(dir: &tempfile::TempDir, name: &str, text: &str) -> String {
    let path = dir.path().join(name);
    std::fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_owned()
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// The JSON of `text` as a comparable value.
fn json(text: &str) -> Value {
    let doc = Document::parse(text.as_bytes());
    assert!(!doc.has_parse_error(), "{text}");
    doc.root().clone()
}

/// The owner's `any.keys` (hotkeys of player 1 extended to the others):
/// list triggers, keys the editor does not know.
const ANY_KEYS: &str = r#"{
  "actions_player2": [
    {
      "trigger": ["hotkey", "start"],
      "type": "key",
      "target": ["KEY_EXIT"],
      "description": "Exit emulator"
    },
    {
      "trigger": ["hotkey", "b"],
      "type": "key",
      "target": ["KEY_MENU"],
      "description": "Menu"
    }
  ],
  "actions_player3": [
    {
      "trigger": ["hotkey", "start"],
      "type": "key",
      "target": ["KEY_EXIT"],
      "description": "Exit emulator"
    }
  ]
}"#;

/// A ROM's `.keys` file like the owner's apple2 one.
const ROM_KEYS: &str = r#"{
  "actions_player1": [
    { "trigger": "y", "type": "key", "target": "KEY_ENTER", "description": "Return" },
    { "trigger": "x", "type": "key", "target": "KEY_SPACE", "description": "Space" },
    { "trigger": "l2", "type": "key", "target": "KEY_1", "description": "1" }
  ],
  "actions_player2": [
    { "trigger": "y", "type": "key", "target": "KEY_ENTER", "description": "Return" }
  ]
}"#;

#[test]
fn key_names_and_p2k_names() {
    assert!(check_trigger_exists("hotkey", "key"));
    assert!(!check_trigger_exists("joystick1", "key"));
    assert!(check_trigger_exists("joystick1", "mouse"));
    assert!(!check_trigger_exists("a", "mouse"));
    assert!(check_target_exists("KEY_ENTER"));
    assert!(check_target_exists("BTN_LEFT"));
    assert!(!check_target_exists("KEY_EXIT"));

    assert_eq!(get_target_from_p2k("a"), "KEY_A");
    assert_eq!(get_target_from_p2k("s02"), "KEY_MINUS");
    assert_eq!(get_target_from_p2k("-"), "KEY_MINUS");
    assert_eq!(get_target_from_p2k("enter"), "KEY_ENTER");
    // the first key of that name (BTN_LEFT's is "left" too)
    assert_eq!(get_target_from_p2k("left"), "KEY_LEFT");
    assert_eq!(get_target_from_p2k("nope"), "");
    assert_eq!(get_trigger_from_p2k("l1"), "pageup");
    assert_eq!(get_trigger_from_p2k("j1up"), "joystick1up");
    assert_eq!(get_trigger_from_p2k("start"), "start");
}

#[test]
fn load_reads_the_four_players() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(&dir, "nes.keys", ROM_KEYS);
    let map = KeyMappingFile::load(&path);
    assert_eq!(map.path, path);
    assert_eq!(map.players.len(), 4);
    assert!(map.is_valid());
    let p1 = map.get_player_mappings(0);
    assert_eq!(p1.len(), 3);
    assert_eq!(p1[0].triggers, set(&["y"]));
    assert_eq!(p1[0].targets, set(&["KEY_ENTER"]));
    assert_eq!(p1[0].kind, "key");
    assert_eq!(p1[0].description, "Return");
    assert_eq!(map.get_player_mappings(1).len(), 1);
    assert!(map.get_player_mappings(2).is_empty());
    assert_eq!(map.get_mapping_description(0, "x"), "Space");
    assert_eq!(map.get_key_mapping(0, "l2").to_target_string(), "1");
    assert!(map.get_key_mapping(0, "a").targets.is_empty());
}

#[test]
fn missing_and_broken_files() {
    let dir = tempfile::tempdir().unwrap();
    let missing = KeyMappingFile::load(&format!("{}/none.keys", dir.path().display()));
    assert!(missing.players.is_empty());
    assert!(!missing.is_valid());
    let broken = KeyMappingFile::load(&write(&dir, "b.keys", "{ nope"));
    assert!(broken.players.is_empty());
}

#[test]
fn unknown_actions_are_not_shown() {
    let dir = tempfile::tempdir().unwrap();
    let map = KeyMappingFile::load(&write(&dir, "any.keys", ANY_KEYS));
    // KEY_EXIT is no key of the editor: not shown (Batocera drops it too)
    let p2: Vec<_> = map.get_player_mappings(1).to_vec();
    assert_eq!(p2.len(), 1);
    assert_eq!(p2[0].triggers, set(&["b", "hotkey"]));
    assert!(p2[0].trigger_equals("hotkey + b"));
    assert!(map.get_player_mappings(2).is_empty());
}

#[test]
fn saving_keeps_what_the_editor_does_not_show() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(&dir, "any.keys", ANY_KEYS);
    let mut map = KeyMappingFile::load(&path);
    // a change elsewhere in the file
    assert!(map.update_mapping(0, "a", &set(&["KEY_A"])));
    map.save("");

    let saved = json(&read(&path));
    let p2 = saved.get("actions_player2");
    assert_eq!(p2.size(), 2);
    // as read: list triggers in their order, list targets, KEY_EXIT
    assert_eq!(p2.at(0), json(ANY_KEYS).get("actions_player2").at(0));
    assert_eq!(p2.at(1), json(ANY_KEYS).get("actions_player2").at(1));
    assert_eq!(
        saved.get("actions_player3"),
        json(ANY_KEYS).get("actions_player3")
    );
    // the new player comes before the others
    let names: Vec<_> = saved.members().map(|(n, _)| n.to_vec()).collect();
    assert_eq!(
        names,
        [
            b"actions_player1".to_vec(),
            b"actions_player2".to_vec(),
            b"actions_player3".to_vec()
        ]
    );
    assert_eq!(
        saved.get("actions_player1").at(0),
        &json(r#"{"trigger": "a", "type": "key", "target": "KEY_A"}"#)
    );
}

#[test]
fn round_trip_of_a_rom_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(&dir, "game.dsk.keys", ROM_KEYS);
    let map = KeyMappingFile::load(&path);
    map.save("");
    assert_eq!(json(&read(&path)), json(ROM_KEYS));

    // a changed action takes Batocera's form, the others stay
    let mut map = KeyMappingFile::load(&path);
    assert!(map.update_mapping(0, "y", &set(&["KEY_LEFTSHIFT", "KEY_A"])));
    assert!(map.update_mapping_description(0, "x", "Jump"));
    map.save("");
    let saved = json(&read(&path));
    let p1 = saved.get("actions_player1");
    assert_eq!(
        p1.at(0),
        &json(
            r#"{"trigger": "y", "type": "key", "target": ["KEY_LEFTSHIFT", "KEY_A"],
                "description": "Return"}"#
        )
    );
    assert_eq!(p1.at(1).get("description").get_string(), "Jump");
    assert_eq!(p1.at(2), json(ROM_KEYS).get("actions_player1").at(2));
    assert_eq!(
        saved.get("actions_player2"),
        json(ROM_KEYS).get("actions_player2")
    );
}

#[test]
fn other_members_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let text = r#"{
        "comment": "mine",
        "actions_player1": [
            { "trigger": "a", "type": "key", "target": "KEY_A", "hold": 0.5, "x-tool": [1, 2] },
            { "trigger": ["hotkey", "start"], "type": "exec", "target": "batocera-es-swissknife --emukill" },
            "not an action"
        ],
        "actions_gun1": [ { "trigger": "trigger", "type": "key", "target": "KEY_SPACE" } ],
        "actions_player5": []
    }"#;
    let path = write(&dir, "x.keys", text);
    let mut map = KeyMappingFile::load(&path);
    // the exec action is shown (Batocera keeps non-key targets)
    assert_eq!(map.get_player_mappings(0).len(), 2);
    assert!(map.update_mapping(0, "a", &set(&["KEY_B"])));
    assert!(map.update_mapping(0, "b", &set(&["KEY_C"])));
    map.save("");
    let saved = json(&read(&path));
    let names: Vec<_> = saved.members().map(|(n, _)| n.to_vec()).collect();
    assert_eq!(
        names,
        [
            b"comment".to_vec(),
            b"actions_player1".to_vec(),
            b"actions_gun1".to_vec(),
            b"actions_player5".to_vec()
        ]
    );
    let p1 = saved.get("actions_player1");
    assert_eq!(p1.size(), 4);
    assert_eq!(
        p1.at(0),
        &json(
            r#"{"trigger": "a", "type": "key", "target": "KEY_B", "hold": 0.5, "x-tool": [1, 2]}"#
        )
    );
    assert_eq!(p1.at(1), json(text).get("actions_player1").at(1));
    // the action not shown stays at its place
    assert_eq!(p1.at(2), &Value::String(b"not an action".to_vec()));
    assert_eq!(p1.at(3).get("trigger").get_string(), "b");
    assert_eq!(saved.get("actions_gun1"), json(text).get("actions_gun1"));
}

#[test]
fn a_redefined_action_replaces_the_hidden_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(&dir, "any.keys", ANY_KEYS);
    let mut map = KeyMappingFile::load(&path);
    assert!(map.update_mapping(1, "hotkey + start", &set(&["KEY_ESC"])));
    map.save("");
    let saved = json(&read(&path));
    let p2 = saved.get("actions_player2");
    assert_eq!(p2.size(), 2);
    assert_eq!(p2.at(0), json(ANY_KEYS).get("actions_player2").at(1));
    assert_eq!(
        p2.at(1),
        &json(r#"{"trigger": ["hotkey", "start"], "type": "key", "target": "KEY_ESC"}"#)
    );
}

#[test]
fn empty_players_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(&dir, "g.keys", ROM_KEYS);
    let mut map = KeyMappingFile::load(&path);
    assert!(map.remove_mapping(1, "y"));
    assert!(!map.remove_mapping(1, "y"));
    map.save("");
    let saved = json(&read(&path));
    assert!(!saved.has_member("actions_player2"));
}

#[test]
fn pretty_writer_form() {
    let mut map = KeyMappingFile::default();
    map.update_mapping(0, "start", &set(&["KEY_ENTER"]));
    map.update_mapping(0, "hotkey + a", &set(&["KEY_C", "KEY_LEFTCTRL"]));
    map.update_mapping(2, "b", &set(&["KEY_\"Q\\"]));
    let text = String::from_utf8(map.to_json()).unwrap();
    assert_eq!(
        text,
        "{\n    \"actions_player1\": [\n        {\n            \"trigger\": \"start\",\n            \
         \"type\": \"key\",\n            \"target\": \"KEY_ENTER\"\n        },\n        {\n            \
         \"trigger\": [\n                \"a\",\n                \"hotkey\"\n            ],\n            \
         \"type\": \"key\",\n            \"target\": [\n                \"KEY_LEFTCTRL\",\n                \
         \"KEY_C\"\n            ]\n        }\n    ],\n    \"actions_player3\": [\n        {\n            \
         \"trigger\": \"b\",\n            \"type\": \"key\",\n            \"target\": \"KEY_\\\"Q\\\\\"\n        \
         }\n    ]\n}"
    );
    assert_eq!(
        String::from_utf8(KeyMappingFile::default().to_json()).unwrap(),
        "{}"
    );
}

#[test]
fn update_and_remove() {
    let mut map = KeyMappingFile::default();
    assert!(!map.update_mapping(0, "", &set(&["KEY_A"])));
    assert!(!map.update_mapping(0, "a", &BTreeSet::new()));
    assert!(map.update_mapping(0, "a", &set(&["KEY_A"])));
    assert!(!map.update_mapping(0, "a", &set(&["KEY_A"])));
    assert!(map.update_mapping(0, "a", &set(&["KEY_B"])));
    assert!(map.update_mapping(0, "a", &BTreeSet::new()));
    assert!(map.get_player_mappings(0).is_empty());
    assert!(map.update_mapping(3, "hotkey+x", &set(&["KEY_F1"])));
    assert_eq!(map.players.len(), 4);
    assert!(
        map.get_key_mapping(3, "x + hotkey")
            .trigger_equals("hotkey x")
    );
    assert!(!map.get_key_mapping(3, "x").trigger_equals("x"));
    assert!(map.update_mapping_description(3, "hotkey + x", "Help"));
    assert!(!map.update_mapping_description(3, "hotkey + x", "Help"));
    assert!(!map.update_mapping_description(9, "hotkey + x", "Help"));
    assert_eq!(map.get_mapping_description(3, "hotkey + x"), "Help");
    assert!(map.remove_mapping(3, "hotkey + x"));
    assert!(!map.remove_mapping(9, "a"));
}

#[test]
fn target_strings() {
    let m = |kind: &str, targets: &[&str]| KeyMapping {
        kind: kind.to_owned(),
        targets: set(targets),
        ..KeyMapping::default()
    };
    assert_eq!(
        m("key", &["KEY_C", "KEY_LEFTCTRL"]).to_target_string(),
        "CTRL+C"
    );
    assert_eq!(
        m("key", &["KEY_RIGHTSHIFT", "KEY_A"]).to_target_string(),
        "RIGHTSHIFT+A"
    );
    assert_eq!(m("key", &["BTN_LEFT"]).to_target_string(), "MOUSE LEFT");
    assert_eq!(m("exec", &["reboot"]).to_target_string(), "(exec) reboot");
    assert_eq!(m("", &["KEY_A"]).to_target_string(), "A");
}

#[test]
fn mouse_mapping_clears_the_stick() {
    let mut map = KeyMappingFile::default();
    map.update_mapping(0, "joystick1up", &set(&["KEY_UP"]));
    map.update_mapping(0, "joystick2up", &set(&["KEY_W"]));
    map.update_mapping(0, "a", &set(&["KEY_A"]));
    assert_eq!(map.get_mouse_mapping(0), "");
    assert!(map.set_mouse_mapping(0, "joystick1"));
    assert_eq!(map.get_mouse_mapping(0), "joystick1");
    let triggers: Vec<_> = map
        .get_player_mappings(0)
        .iter()
        .map(|m| m.triggers.clone())
        .collect();
    assert_eq!(
        triggers,
        [set(&["joystick2up"]), set(&["a"]), set(&["joystick1"])]
    );
    assert!(map.set_mouse_mapping(0, "joystick2"));
    assert_eq!(map.get_mouse_mapping(0), "joystick2");
    assert_eq!(map.get_player_mappings(0).len(), 2);
    assert!(map.set_mouse_mapping(0, ""));
    assert!(!map.set_mouse_mapping(0, ""));
    assert_eq!(map.get_mouse_mapping(0), "");

    // written without target
    map.set_mouse_mapping(1, "joystick1");
    let saved = json(&String::from_utf8(map.to_json()).unwrap());
    assert_eq!(
        saved.get("actions_player2").at(0),
        &json(r#"{"trigger": "joystick1", "type": "mouse"}"#)
    );
}

#[test]
fn p2k_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        &dir,
        "game.zip.p2k.cfg",
        "0:start = enter ;; Start the game\n\
         0:a = s02 ; no description\n\
         0:l1 = space\n\
         0:b = unknownkey\n\
         2:j1up = up\n\
         garbage\n",
    );
    let map = KeyMappingFile::from_p2k(&path);
    assert!(map.is_valid());
    assert_eq!(map.players.len(), 4);
    let p1 = map.get_player_mappings(0);
    assert_eq!(p1.len(), 3);
    assert_eq!(p1[0].targets, set(&["KEY_ENTER"]));
    assert_eq!(p1[0].description, "Start the game");
    assert_eq!(p1[1].targets, set(&["KEY_MINUS"]));
    assert_eq!(p1[1].description, "");
    assert_eq!(p1[2].triggers, set(&["pageup"]));
    // Batocera bug fixed: player 3 stays player 3
    assert!(map.get_player_mappings(1).is_empty());
    assert_eq!(
        map.get_player_mappings(2)[0].triggers,
        set(&["joystick1up"])
    );
    let saved = json(&String::from_utf8(map.to_json()).unwrap());
    assert!(saved.has_member("actions_player3"));
    assert!(!saved.has_member("actions_player2"));
}

#[test]
fn games_and_systems_on_a_batocera_installation() {
    let fx = Fixture::new();
    set_batocera_for_test(true);
    let evmapy = format!("{}/configs/evmapy", fx.home);
    let share = format!("{}/share-evmapy", fx.roms);
    std::fs::create_dir_all(format!("{}/configs/emulationstation", fx.home)).unwrap();
    std::fs::create_dir_all(&share).unwrap();
    std::fs::write(
        format!("{}/configs/emulationstation/emulationstation.ini", fx.home),
        format!("system.padtokey={share}\n"),
    )
    .unwrap();

    let system = fx.system("apple2", &[], &["mr robot.nes", "other.nes", "disk/a.nes"]);
    let root = system.get_root_folder().clone();
    let game = child(&root, "mr robot");
    let other = child(&root, "other");

    // nothing yet
    assert!(!system.has_keyboard_mapping());
    assert!(!game_has_keyboard_mapping(&game));
    assert_eq!(
        system_mapping_path(&system),
        format!("{evmapy}/apple2.keys")
    );

    // Batocera's system file is the starting point of the user's
    std::fs::write(format!("{share}/apple2.keys"), ROM_KEYS).unwrap();
    let sys_map = system_keyboard_mapping(&system);
    assert!(sys_map.is_valid());
    assert_eq!(sys_map.path, format!("{evmapy}/apple2.keys"));
    sys_map.save("");
    assert!(system.has_keyboard_mapping());
    assert_eq!(
        json(&read(&format!("{evmapy}/apple2.keys"))),
        json(ROM_KEYS)
    );

    // a game without its file starts from the system's, saved as its own
    let game_map = game_keyboard_mapping(&game);
    assert_eq!(game_map.path, format!("{}.keys", game.get_path()));
    assert!(game_map.is_valid());
    game_map.save("");
    assert!(game_has_keyboard_mapping(&game));
    let mut game_map = game_keyboard_mapping(&game);
    assert!(game_map.update_mapping(0, "a", &set(&["KEY_A"])));
    game_map.save("");
    assert_eq!(
        game_keyboard_mapping(&game).get_key_mapping(0, "a").targets,
        set(&["KEY_A"])
    );
    game_map.delete_file();
    assert!(!game_has_keyboard_mapping(&game));

    // a .p2k.cfg file counts, and is read as a mapping (not written)
    std::fs::write(format!("{}.p2k.cfg", other.get_path()), "0:a = b\n").unwrap();
    assert!(game_has_keyboard_mapping(&other));
    let p2k = game_keyboard_mapping(&other);
    assert_eq!(p2k.get_key_mapping(0, "a").targets, set(&["KEY_B"]));
    assert_eq!(p2k.path, format!("{}.keys", other.get_path()));
    assert!(!std::path::Path::new(&p2k.path).exists());

    // a folder's file is inside it
    let folder = child(&root, "disk");
    assert_eq!(
        game_mapping_path(&folder),
        format!("{}/padto.keys", folder.get_path())
    );

    // off Batocera: never
    set_batocera_for_test(false);
    std::fs::write(format!("{}.keys", other.get_path()), ROM_KEYS).unwrap();
    assert!(!game_has_keyboard_mapping(&other));
}

/// PADTOKEY SETTINGS: a scraped pad-to-key profile becomes the game's
/// `.p2k.cfg` and replaces its `.keys` file; nothing off a Batocera
/// installation or for a game ScreenScraper has none for.
#[test]
fn scraped_pad_to_key_profiles_are_imported() {
    let fx = Fixture::new();
    let system = fx.system("apple2", &[], &["mr robot.nes"]);
    let root = system.get_root_folder().clone();
    let game = child(&root, "mr robot");
    let p2k = format!("{}.p2k.cfg", game.get_path());
    let keys = format!("{}.keys", game.get_path());

    game_import_p2k(&game, "0:a = b\n");
    assert!(!std::path::Path::new(&p2k).exists());

    set_batocera_for_test(true);
    game_import_p2k(&game, "");
    assert!(!std::path::Path::new(&p2k).exists());
    std::fs::write(&keys, ROM_KEYS).unwrap();
    game_import_p2k(&game, "0:a = b\n");
    assert_eq!(read(&p2k), "0:a = b\n");
    assert!(!std::path::Path::new(&keys).exists());
    assert_eq!(
        game_keyboard_mapping(&game).get_key_mapping(0, "a").targets,
        set(&["KEY_B"])
    );
    set_batocera_for_test(false);
}
