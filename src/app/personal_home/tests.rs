//! The personal folders on systems loaded from a test configuration.

use super::*;
use crate::app::collection_system_manager;
use crate::app::views::view_controller::test_util::*;

fn target(kind: TargetKind, system: &str, path: &str, label: &str) -> Item {
    Item::Target(Target {
        kind,
        system: system.to_owned(),
        path: path.to_owned(),
        label: label.to_owned(),
    })
}

fn row(system: &str, hidden: bool) -> Row {
    Row {
        system: system.to_owned(),
        hidden,
    }
}

fn names(system: &SystemDataRef) -> Vec<String> {
    let root = system.get_root_folder();
    root.get_children_list_to_display()
        .iter()
        .map(|f| f.get_name())
        .collect()
}

/// `nes` and `snes`, the option on.
fn start(env: &Env) {
    env.write("nes/b.nes", "");
    env.write("nes/a.nes", "");
    env.write("nes/rpg/c.nes", "");
    env.write("snes/d.nes", "");
    settings::set_string("FolderViewMode", "never");
    settings::set_bool(SETTING, true);
    load_systems(env, &[("nes", ""), ("snes", "")]);
}

fn finish() {
    settings::set_bool(SETTING, false);
    collection_system_manager::update_systems_list();
    let _ = std::fs::remove_file(path());
    unload_systems();
}

/// A folder of each kind of entry, in the user's order.
fn sample(env: &Env) -> Home {
    let nes = format!("{}/nes", env.roms);
    Home {
        rows: vec![row("Weekend", false), row("snes", false), row("nes", true)],
        folders: vec![Folder {
            name: "Weekend".to_owned(),
            items: vec![
                target(TargetKind::System, "snes", "", "snes full"),
                target(TargetKind::Game, "nes", &format!("{nes}/b.nes"), "b"),
                Item::Folder(Folder {
                    name: "snes".to_owned(),
                    items: vec![target(
                        TargetKind::Game,
                        "nes",
                        &format!("{nes}/a.nes"),
                        "a",
                    )],
                }),
                target(TargetKind::Library, "nes", &format!("{nes}/rpg"), "rpg"),
                target(TargetKind::Game, "nes", &format!("{nes}/gone.nes"), "Gone"),
                target(TargetKind::System, "md", "", "Mega Drive"),
            ],
        }],
    }
}

fn system_names() -> Vec<String> {
    system_data::system_vector()
        .iter()
        .map(|s| s.get_name().to_owned())
        .collect()
}

#[test]
fn the_file_keeps_the_organisation() {
    let env = setup();
    let home = sample(&env);
    assert_eq!(Home::from_xml(&home.to_xml()), home);
    let text = home.to_xml().save();
    let mut doc = Document::new();
    assert!(doc.load_string(&text).ok());
    assert_eq!(Home::from_xml(&doc), home);
    // what is unknown, unnamed or too deep is left out
    let doc = Document::parse(
        "<personalHome><folder/><folder name=\"a\"><core/><folder name=\"b\">\
         <folder name=\"c\"><folder name=\"d\"/></folder></folder></folder></personalHome>",
    )
    .unwrap();
    let home = Home::from_xml(&doc);
    assert_eq!(home.folders.len(), 1);
    assert_eq!(home.folders[0].height(), MAX_DEPTH);
}

#[test]
fn folders_are_listed_in_the_users_order() {
    let env = setup();
    start(&env);
    assert_eq!(system_names(), ["nes", "snes"]);
    assert!(save(sample(&env)));
    collection_system_manager::update_systems_list();
    assert_eq!(system_names(), ["Weekend", "snes", "nes"]);
    let systems = system_data::system_vector();
    let visible: Vec<bool> = systems.iter().map(|s| s.is_visible()).collect();
    assert_eq!(visible, [true, true, false]);
    // every entry, folders kept, nothing sorted
    let weekend = systems[0].clone();
    assert_eq!(
        names(&weekend),
        [
            "snes full",
            // (ES's SHOW SYSTEM NAME IN COLLECTIONS)
            "b [NES]",
            "snes",
            "rpg",
            "Gone (NOT AVAILABLE)",
            "Mega Drive (NOT AVAILABLE)"
        ]
    );
    // the game's own data
    let nes = systems[2].clone();
    let b = gamelist::find_file(&nes, &format!("{}/nes/b.nes", env.roms)).unwrap();
    assert_eq!(entries_of(&b).len(), 1);
    b.metadata.borrow_mut().set("name", "Renamed");
    collection_system_manager::refresh_collection_systems(&b);
    assert_eq!(names(&weekend)[1], "Renamed [NES]");

    // read again from the file, the same system while the name stays
    deinit();
    assert!(systems[2].is_visible());
    collection_system_manager::update_systems_list();
    assert_eq!(system_names(), ["Weekend", "snes", "nes"]);
    let kept = system_named("Weekend").unwrap();
    collection_system_manager::update_systems_list();
    assert!(Rc::ptr_eq(&kept, &system_named("Weekend").unwrap()));

    // off: the systems as ES lists them, the file kept
    settings::set_bool(SETTING, false);
    collection_system_manager::update_systems_list();
    assert!(!system_names().contains(&"Weekend".to_owned()));
    assert!(system_named("nes").unwrap().is_visible());
    assert!(std::path::Path::new(&path()).exists());
    finish();
}

#[test]
fn a_shortcut_opens_its_list_and_back_returns() {
    let env = setup();
    start(&env);
    assert!(save(sample(&env)));
    collection_system_manager::update_systems_list();
    view_controller::init();
    let controller = view_controller::get();
    let weekend = system_named("Weekend").unwrap();
    let (nes, snes) = (system_named("nes").unwrap(), system_named("snes").unwrap());
    let entry = |i: usize| weekend.get_root_folder().get_children()[i].clone();
    let shown = || {
        window::flush_deferred();
        controller.get_selected_system().unwrap()
    };
    controller.go_to_game_list(&weekend);

    // a system
    assert!(open_target(&entry(0)));
    assert!(Rc::ptr_eq(&shown(), &snes));
    assert!(!go_back(&nes, None));
    assert!(go_back(&snes, None));
    assert!(Rc::ptr_eq(&shown(), &weekend));
    // once
    assert!(!go_back(&snes, None));

    // a library folder: only its own top returns
    assert!(open_target(&entry(3)));
    assert!(Rc::ptr_eq(&shown(), &nes));
    let rpg = gamelist::find_file(&nes, &format!("{}/nes/rpg", env.roms)).unwrap();
    assert!(!go_back(&nes, None));
    assert!(go_back(&nes, Some(&rpg)));
    assert!(Rc::ptr_eq(&shown(), &weekend));
    let view = controller.get_game_list_view(&weekend);
    assert!(view.borrow_mut().get_cursor() == entry(3));

    // the system view forgets it
    assert!(open_target(&entry(0)));
    window::flush_deferred();
    controller.go_to_system_view(&snes);
    assert!(!go_back(&snes, None));

    // missing: a message
    let stack = window::get_gui_stack_size();
    assert!(open_target(&entry(5)));
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), stack + 1);
    // a plain folder is none of ours
    assert!(!open_target(&entry(2)));
    drop(view);
    view_controller::deinit();
    finish();
}

#[test]
fn items_move_between_folders() {
    let folder = |name: &str, items| {
        Item::Folder(Folder {
            name: name.to_owned(),
            items,
        })
    };
    let game = target(TargetKind::Game, "nes", "/g", "g");
    let mut home = Home {
        rows: Vec::new(),
        folders: vec![
            Folder {
                name: "A".to_owned(),
                items: vec![
                    game.clone(),
                    folder("B", vec![folder("C", Vec::new())]),
                    folder("D", Vec::new()),
                ],
            },
            Folder {
                name: "E".to_owned(),
                items: Vec::new(),
            },
        ],
    };
    let names = |list: Vec<(Vec<usize>, String)>| -> Vec<String> {
        list.into_iter().map(|(_, n)| n).collect()
    };
    assert_eq!(
        names(home.all_folders()),
        ["A", "A / B", "A / B / C", "A / D", "E"]
    );
    assert_eq!(
        names(home.destinations(&[0], 0)),
        ["A / B", "A / B / C", "A / D", "E"]
    );
    // B holds a folder: it fits one level down only, never in itself
    assert_eq!(names(home.destinations(&[0], 1)), ["E"]);
    // the index of the destination follows the removal
    home.move_item(&[0], 0, &[0, 2]);
    assert_eq!(home.folder(&[0, 1]).unwrap().items, [game]);
    home.move_item(&[0], 0, &[1]);
    assert_eq!(
        names(home.all_folders()),
        ["A", "A / D", "E", "E / B", "E / B / C"]
    );
}

#[test]
fn names_are_free_and_plain() {
    let _env = setup();
    let home = Home {
        rows: Vec::new(),
        folders: vec![Folder {
            name: "RPG".to_owned(),
            items: Vec::new(),
        }],
    };
    assert_eq!(free_system_name("RPG", &home), "RPG (2)");
    assert_eq!(free_system_name(" A/B: \"C\" ", &home), "AB C");
    assert_eq!(free_system_name("../", &home), "");
}
