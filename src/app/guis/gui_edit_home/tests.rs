//! EDIT HOME and ADD TO A PERSONAL FOLDER on a test configuration.

use super::*;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::views::view_controller::test_util::*;
use crate::core::settings;

fn start(env: &Env) {
    env.write("nes/a.nes", "");
    env.write("nes/rpg/c.nes", "");
    env.write("snes/d.nes", "");
    settings::set_bool(personal_home::SETTING, true);
    load_systems(env, &[("nes", ""), ("snes", "")]);
}

fn finish() {
    while let Some(id) = window::peek_gui_id() {
        window::remove_gui(id);
    }
    settings::set_bool(personal_home::SETTING, false);
    collection_system_manager::update_systems_list();
    unload_systems();
}

fn press(button: &str) {
    for value in [1, 0] {
        window::input(&keyboard(), key(button, value));
    }
    window::flush_deferred();
}

fn stack() -> usize {
    window::get_gui_stack_size()
}

fn is_menu() -> bool {
    window::peek_gui().is_some_and(|g| g.borrow().as_any().is::<GuiSettings>())
}

#[test]
fn rows_move_hide_and_are_saved() {
    let env = setup();
    start(&env);
    let base = stack();
    let draft: Draft = Rc::new(RefCell::new(Home {
        rows: shown_rows(),
        folders: Vec::new(),
    }));
    add_folder(&mut draft.borrow_mut(), &[], "Mine").unwrap();
    let rows = |d: &Draft| -> Vec<String> {
        let home = d.borrow();
        home.rows.iter().map(|r| row_label(r, &home)).collect()
    };
    assert_eq!(rows(&draft), ["nes full", "snes full", "[Mine]"]);

    // right moves the row down, the list shown again on it
    open_list(&draft, &[], 0);
    window::flush_deferred();
    press("right");
    assert_eq!(rows(&draft), ["snes full", "nes full", "[Mine]"]);
    press("right");
    assert_eq!(rows(&draft), ["snes full", "[Mine]", "nes full"]);
    // the end
    press("right");
    press("left");
    assert_eq!(rows(&draft), ["snes full", "nes full", "[Mine]"]);
    assert_eq!(stack(), base + 1);

    // A: MOVE UP, MOVE DOWN, HIDE ON HOME
    press("a");
    assert_eq!(stack(), base + 2);
    press("down");
    press("down");
    press("a");
    assert_eq!(stack(), base + 1);
    assert_eq!(rows(&draft), ["snes full", "nes full (HIDDEN)", "[Mine]"]);
    assert!(is_menu());

    // everything hidden: refused
    for i in [0, 2] {
        draft.borrow_mut().rows[i].hidden = true;
    }
    save_draft(&draft);
    assert_eq!(stack(), base + 2);
    window::remove_gui(window::peek_gui_id().unwrap());
    draft.borrow_mut().rows[0].hidden = false;
    save_draft(&draft);
    assert_eq!(personal_home::home(), *draft.borrow());
    finish();
}

#[test]
fn removing_a_folder_removes_its_row() {
    let mut home = Home::default();
    home.rows.push(Row {
        system: "nes".to_owned(),
        hidden: false,
    });
    let _env = setup();
    let at = add_folder(&mut home, &[], "A").unwrap();
    let sub = add_folder(&mut home, &at, "B").unwrap();
    assert_eq!(sub, [0, 0]);
    add_folder(&mut home, &at, "B").unwrap();
    assert_eq!(home.folder(&at).unwrap().items[1].label(), "B (2)");
    remove(&mut home, &at, 0);
    assert_eq!(home.folder(&at).unwrap().items.len(), 1);
    // a system's row is not removed
    remove(&mut home, &[], 0);
    assert_eq!(home.rows.len(), 2);
    remove(&mut home, &[], 1);
    assert_eq!((home.rows.len(), home.folders.len()), (1, 0));
}

#[test]
fn the_list_shown_is_added() {
    let env = setup();
    start(&env);
    let nes = system_data::system_vector()[0].clone();
    let find = |path: &str| {
        crate::app::gamelist::find_file(&nes, &format!("{}/nes/{path}", env.roms)).unwrap()
    };
    let (a, rpg) = (find("a.nes"), find("rpg"));
    let targets = candidates(&nes, Some(&rpg), Some(&a));
    let kinds: Vec<TargetKind> = targets.iter().map(|t| t.kind).collect();
    assert_eq!(
        kinds,
        [TargetKind::Game, TargetKind::Library, TargetKind::System]
    );
    let mut home = Home {
        rows: shown_rows(),
        folders: Vec::new(),
    };
    let at = add_folder(&mut home, &[], "Mine").unwrap();
    add_target(home, &at, targets[0].clone());
    window::flush_deferred();
    let mine = system_data::system_vector()
        .into_iter()
        .find(|s| s.get_name() == "Mine")
        .unwrap();
    assert!(mine.is_personal_home() && mine.is_visible());
    let entry = mine.get_root_folder().get_children()[0].clone();
    assert!(entry.get_source_file_data() == a);
    // in the personal folder: the game's own target, not the folder's
    let again = candidates(&mine, None, Some(&entry));
    assert_eq!(again, targets[..1]);
    // twice: refused
    let before = stack();
    add_target(personal_home::home(), &at, targets[0].clone());
    window::flush_deferred();
    assert_eq!(stack(), before + 1);
    assert_eq!(personal_home::home().folders[0].items.len(), 1);
    finish();
}
