use super::*;
use crate::app::guis::test_util::{Fixture, child};
use crate::core::backend::keycodes::{
    SDLK_BACKSPACE, SDLK_DOWN, SDLK_ESCAPE, SDLK_RETURN, SDLK_x, SDLK_y,
};
use crate::core::components::component_list::GroupHeaderComponent;
use crate::core::components::i_list::IListComponent;
use crate::core::input_config::{DEVICE_KEYBOARD, InputType};
use crate::core::installation::set_batocera_for_test;

const ROM_KEYS: &str = r#"{
  "actions_player1": [
    { "trigger": "y", "type": "key", "target": "KEY_ENTER", "description": "Return" },
    { "trigger": "x", "type": "key", "target": "KEY_SPACE", "description": "Space" },
    { "trigger": ["hotkey", "start"], "type": "key", "target": ["KEY_EXIT"] },
    { "trigger": ["l2", "r2"], "type": "key", "target": "KEY_2" }
  ],
  "actions_player3": [
    { "trigger": "joystick1", "type": "mouse" }
  ]
}"#;

/// Back (`a` on a Batocera installation) = BACKSPACE, confirm (`b`) =
/// RETURN, START = ESCAPE, X, Y, DOWN.
fn keyboard() -> InputConfig {
    let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
    let key = |id| Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true);
    cfg.map_input("a", key(SDLK_BACKSPACE));
    cfg.map_input("b", key(SDLK_RETURN));
    cfg.map_input("start", key(SDLK_ESCAPE));
    cfg.map_input("x", key(SDLK_x));
    cfg.map_input("y", key(SDLK_y));
    cfg.map_input("down", key(SDLK_DOWN));
    cfg
}

fn press(cfg: &InputConfig, id: i32) {
    for value in [1, 0] {
        window::input(
            cfg,
            Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, false),
        );
    }
    window::flush_deferred();
}

/// Each row's texts (a group's label alone).
fn rows(gui: &GuiKeyMappingEditor) -> Vec<Vec<String>> {
    let menu = gui.menu().borrow();
    let list = menu.list().borrow();
    list.ilist()
        .entries
        .iter()
        .map(|e| {
            e.data
                .elements
                .iter()
                .filter_map(|el| {
                    let c = el.component.borrow();
                    if let Some(t) = c.as_any().downcast_ref::<TextComponent>() {
                        return Some(t.text().to_owned());
                    }
                    c.as_any()
                        .downcast_ref::<GroupHeaderComponent>()
                        .map(|g| format!("[{}]", g.text()))
                })
                .collect()
        })
        .collect()
}

fn top_editor<R>(f: impl FnOnce(&GuiKeyMappingEditor) -> R) -> R {
    let top = window::peek_gui().unwrap();
    let top = top.borrow();
    f(top.as_any().downcast_ref::<GuiKeyMappingEditor>().unwrap())
}

struct Game {
    _fx: Fixture,
    game: FileDataRef,
}

use crate::app::file_data::FileDataRef;

fn game_with_keys() -> Game {
    let fx = Fixture::new();
    set_batocera_for_test(true);
    let system = fx.system("apple2", &[], &["robot.nes"]);
    let game = child(system.get_root_folder(), "robot");
    // the view controller stand-in
    window::push_gui(gui_component::make(BasicComponent::default()));
    std::fs::write(format!("{}.keys", game.get_path()), ROM_KEYS).unwrap();
    Game { _fx: fx, game }
}

#[test]
fn names_and_combinations() {
    let names = mapping_names();
    assert_eq!(names.len(), 29);
    assert_eq!(names[6].disp_name, "EAST");
    assert_eq!(names[24].name, "hotkey + start");
    let mut m = KeyMapping::default();
    m.triggers = ["l2", "r2", "unknown"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let ifo = combination_info(&m, &names).unwrap();
    assert_eq!(ifo.name, "l2 + r2");
    assert_eq!(ifo.disp_name, "LEFT TRIGGER + RIGHT TRIGGER");
    assert_eq!(ifo.icon, ":/help/button_lt.svg");
    assert_eq!(ifo.combination, ":/help/button_rt.svg");
    let mut none = KeyMapping::default();
    none.triggers = ["nope"].iter().map(|s| (*s).to_owned()).collect();
    assert!(combination_info(&none, &names).is_none());
}

#[test]
fn read_only_view_lists_the_mapped_inputs() {
    let g = game_with_keys();
    edit_keyboard_mappings(&MapContainer::Game(g.game.clone()), false);
    window::flush_deferred();
    top_editor(|gui| {
        let menu = gui.menu().borrow();
        // PLAYER 1, and PLAYER 3 (which has a mapping)
        assert_eq!(menu.tabs().unwrap().borrow().ilist().size(), 2);
        assert_eq!(menu.buttons().len(), 1);
        drop(menu);
        assert_eq!(
            rows(gui),
            [
                vec![
                    "NORTH".to_owned(),
                    "SPACE".to_owned(),
                    "\u{F05A}  Space".to_owned()
                ],
                vec![
                    "WEST".to_owned(),
                    "ENTER".to_owned(),
                    "\u{F05A}  Return".to_owned()
                ],
                vec![
                    "LEFT TRIGGER + RIGHT TRIGGER".to_owned(),
                    "2".to_owned(),
                    String::new()
                ],
            ]
        );
    });
}

#[test]
fn editing_deleting_and_saving() {
    let g = game_with_keys();
    let path = format!("{}.keys", g.game.get_path());
    let cfg = keyboard();
    edit_keyboard_mappings(&MapContainer::Game(g.game.clone()), true);
    window::flush_deferred();

    let (x_row, labels) = top_editor(|gui| {
        let rows = rows(gui);
        let x_row = rows.iter().position(|r| r[0] == "NORTH").unwrap();
        let labels: Vec<String> = rows.iter().map(|r| r[0].clone()).collect();
        (x_row, labels)
    });
    assert_eq!(labels[0], "D-PAD UP");
    // (the group headers show only with a theme styling them)
    assert!(labels.contains(&"LEFT TRIGGER + RIGHT TRIGGER".to_owned()));
    assert_eq!(labels.last().unwrap(), "EMULATE MOUSE CURSOR");

    // X on NORTH: deleted after the question
    top_editor(|gui| {
        gui.menu()
            .borrow()
            .list()
            .borrow_mut()
            .set_cursor_to_row(x_row as i32, true);
    });
    press(&cfg, SDLK_x);
    assert!(
        window::peek_gui()
            .unwrap()
            .borrow()
            .as_any()
            .is::<GuiMsgBox>()
    );
    press(&cfg, SDLK_RETURN);
    assert!(top_editor(|gui| gui.is_dirty()));
    assert!(top_editor(|gui| gui
        .mapping()
        .get_key_mapping(0, "x")
        .targets
        .is_empty()));

    // back: SAVE CHANGES? YES
    press(&cfg, SDLK_BACKSPACE);
    assert!(
        window::peek_gui()
            .unwrap()
            .borrow()
            .as_any()
            .is::<GuiMsgBox>()
    );
    press(&cfg, SDLK_RETURN);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("KEY_SPACE"));
    // what the editor did not show is still there
    assert!(saved.contains("KEY_EXIT"));
    assert!(saved.contains("actions_player3"));
    assert!(saved.contains("\"description\": \"Return\""));
}

#[test]
fn start_saves_and_closes() {
    let g = game_with_keys();
    let path = format!("{}.keys", g.game.get_path());
    let cfg = keyboard();
    edit_keyboard_mappings(&MapContainer::Game(g.game.clone()), true);
    window::flush_deferred();
    top_editor(|gui| {
        let changed = gui.editor.mapping.borrow_mut().update_mapping(
            1,
            "start",
            &["KEY_ENTER".to_owned()].into_iter().collect(),
        );
        assert!(changed);
        gui.editor.dirty.set(true);
    });
    press(&cfg, SDLK_ESCAPE);
    assert_eq!(window::get_gui_stack_size(), 1);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("actions_player2")
    );
}

#[test]
fn delete_removes_the_file() {
    let g = game_with_keys();
    let path = format!("{}.keys", g.game.get_path());
    edit_keyboard_mappings(&MapContainer::Game(g.game.clone()), true);
    window::flush_deferred();
    let names: Vec<String> = top_editor(|gui| {
        gui.menu()
            .borrow()
            .buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect()
    });
    assert_eq!(names, ["SAVE", "DELETE", "CANCEL"]);
    top_editor(|gui| gui.editor.delete_mapping());
    let cfg = keyboard();
    press(&cfg, SDLK_RETURN);
    assert!(!std::path::Path::new(&path).exists());
    assert_eq!(window::get_gui_stack_size(), 1);
}

#[test]
fn not_editable_outside_the_full_ui() {
    let g = game_with_keys();
    crate::core::settings::set_string("UIMode", "Kid");
    edit_keyboard_mappings(&MapContainer::Game(g.game.clone()), true);
    window::flush_deferred();
    assert_eq!(top_editor(|gui| gui.menu().borrow().buttons().len()), 1);
}

#[test]
fn entry_points() {
    use crate::app::api_system::runner;
    use crate::app::guis::gui_game_options::pad_to_key_entry;
    use crate::app::guis::gui_system_options::GuiSystemOptions;

    let fx = Fixture::new();
    set_batocera_for_test(true);
    runner::reset();
    let system = fx.system("apple2", &[], &["robot.nes", "other.nes"]);
    let game = child(system.get_root_folder(), "robot");
    let other = child(system.get_root_folder(), "other");
    std::fs::write(format!("{}.keys", game.get_path()), ROM_KEYS).unwrap();

    let system_labels = || {
        let gui = GuiSystemOptions::for_system(&system, false);
        crate::app::guis::gui_settings::test_util::labels(gui.settings().menu())
    };

    // without evmapy: none
    assert_eq!(pad_to_key_entry(&game), None);
    assert!(!system_labels().iter().any(|l| l.contains("PADTOKEY")));

    runner::set_executables(&["evmapy"]);
    assert_eq!(pad_to_key_entry(&game), Some("EDIT PADTOKEY PROFILE"));
    // without es_features.cfg, every game may have one
    assert_eq!(pad_to_key_entry(&other), Some("CREATE PADTOKEY PROFILE"));
    assert!(system_labels().contains(&"CREATE PADTOKEY PROFILE".to_owned()));
    // not for a folder, never elsewhere
    assert_eq!(pad_to_key_entry(system.get_root_folder()), None);
    set_batocera_for_test(false);
    assert_eq!(pad_to_key_entry(&game), None);
    assert!(!system_labels().iter().any(|l| l.contains("PADTOKEY")));
}
