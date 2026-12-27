//! Tests of Batocera 43.1's collection settings menu.

use super::super::super::gui_settings::test_util::*;
use super::super::tests::{calls, data, decl, set_defaults, strings};
use super::super::{CollectionFilter, GroupEntry};
use super::*;

/// The rows of the menu with the default data (group headers are hidden
/// with ES's menu theme).
const ROWS: [&str; 16] = [
    "SYSTEMS DISPLAYED",
    "AUTOMATIC GAME COLLECTIONS",
    "CUSTOM GAME COLLECTIONS",
    "PERSONAL HOME",
    "CREATE NEW EDITABLE COLLECTION",
    "CREATE NEW DYNAMIC COLLECTION",
    "SORT SYSTEMS",
    "START ON SYSTEM",
    "START ON GAMELIST",
    "GROUP CUSTOM COLLECTIONS",
    "SHOW SYSTEM NAME IN COLLECTIONS",
    "SHOW GAMES OF HIDDEN SYSTEMS IN COLLECTIONS",
    "SHOW EMPTY SYSTEMS",
    "DON'T SHOW GROUPS WITH ONLY ONE SYSTEM",
    "GROUP GAME CLONES/VERSIONS",
    "ASK WHICH VERSION TO LAUNCH",
];

fn row(label: &str) -> usize {
    ROWS.iter().position(|r| *r == label).unwrap()
}

fn startup() -> Vec<(String, String)> {
    vec![
        ("nes".to_owned(), "Nintendo".to_owned()),
        ("snes".to_owned(), "Nintendo".to_owned()),
    ]
}

fn defaults() {
    set_defaults();
    settings::set_string("StartupSystem", "");
    settings::set_string("LastSystem", "snes");
    settings::set_bool("StartupOnGameList", false);
}

fn push(d: ManagerData) {
    window::push_gui(gui_component::make(new(d, startup())));
    window::flush_deferred();
}

#[test]
fn batocera_43_rows() {
    let _env = Env::new();
    defaults();
    let gui = new(data(None, &["arcade"]), startup());
    let menu = gui.menu().clone();
    assert_eq!(
        menu.borrow().title().borrow().text(),
        "GAME COLLECTION SETTINGS"
    );
    assert_eq!(labels_with_descriptions(&menu), ROWS);
    assert_eq!(
        options::<String>(&menu, 0),
        (
            strings(&["nes full", "snes full"]),
            strings(&["nes", "snes"])
        )
    );
    assert_eq!(
        options::<String>(&menu, row("SORT SYSTEMS")),
        (strings(&["NO", "ALPHABETICALLY"]), strings(&[""]))
    );
    assert_eq!(
        options::<String>(&menu, row("START ON SYSTEM")),
        (
            strings(&["NONE", "RESTORE LAST SELECTED", "nes", "snes"]),
            strings(&[""])
        )
    );
    assert_eq!(
        options::<String>(&menu, row("GROUP CUSTOM COLLECTIONS")),
        (strings(&["UNTHEMED", "NEVER", "ALWAYS"]), strings(&[""]))
    );
    assert!(!switch_state(&menu, row("START ON GAMELIST")));
    assert!(switch_state(&menu, row("SHOW SYSTEM NAME IN COLLECTIONS")));
    assert!(switch_state(
        &menu,
        row("SHOW GAMES OF HIDDEN SYSTEMS IN COLLECTIONS")
    ));
    assert!(!switch_state(&menu, row("SHOW EMPTY SYSTEMS")));
    assert!(switch_state(
        &menu,
        row("DON'T SHOW GROUPS WITH ONLY ONE SYSTEM")
    ));
    let buttons: Vec<String> = menu
        .borrow()
        .buttons()
        .iter()
        .map(|b| b.borrow().get_text().to_owned())
        .collect();
    assert_eq!(buttons, ["BACK"]);
}

#[test]
fn one_list_per_kind_of_collection() {
    let _env = Env::new();
    defaults();
    let mut d = data(None, &[]);
    d.auto_decls.extend([
        (
            decl(
                CollectionSystemType::Genre(1),
                "_shooter",
                "Shooter",
                "auto-shooter",
            ),
            true,
        ),
        (
            decl(
                CollectionSystemType::ArcadeSystem(1),
                "zcps1",
                "CPS-1",
                "cps1",
            ),
            false,
        ),
        (
            decl(
                CollectionSystemType::ArcadeSystem(2),
                "zcps2",
                "CPS-2",
                "cps2",
            ),
            true,
        ),
    ]);
    d.arcade_boards.insert("cps1".to_owned());
    d.custom_systems.extend([super::super::tests::collection(
        "zeldas", "zeldas", true, true,
    )]);
    d.dynamic.insert("zeldas".to_owned());
    d.groups = vec![GroupEntry {
        name: "arcade".to_owned(),
        label: "ARCADE".to_owned(),
        systems: vec![
            ("cps1".to_owned(), "CPS-1".to_owned(), true),
            ("neogeo".to_owned(), "Neo Geo".to_owned(), false),
        ],
        all_systems: strings(&["arcade", "cps1", "neogeo"]),
    }];
    let gui = new(d, startup());
    let menu = gui.menu().clone();
    assert_eq!(
        labels(&menu)[..6],
        [
            "SYSTEMS DISPLAYED",
            "AUTOMATIC GAME COLLECTIONS",
            "CUSTOM GAME COLLECTIONS",
            "GROUPED SYSTEMS",
            "PERSONAL HOME",
            "CREATE NEW EDITABLE COLLECTION",
        ]
    );
    // the automatic, genre and arcade board (with games) collections in
    // one list
    assert_eq!(
        options::<String>(&menu, 1),
        (
            strings(&["all games", "favorites", "Shooter", "CPS-1"]),
            strings(&["all", "_shooter"])
        )
    );
    // the editable then the dynamic collections in one list
    assert_eq!(
        options::<String>(&menu, 2),
        (
            strings(&["My Collection", "Other", "zeldas"]),
            strings(&["mycoll", "zeldas"])
        )
    );
    assert_eq!(
        options::<String>(&menu, 3),
        (strings(&["CPS-1", "Neo Geo"]), strings(&["cps1"]))
    );
}

#[test]
fn no_custom_collection_no_row() {
    let _env = Env::new();
    defaults();
    let mut d = data(None, &[]);
    d.custom_systems.clear();
    let gui = new(d, startup());
    assert!(
        !labels(gui.menu())
            .iter()
            .any(|l| l == "CUSTOM GAME COLLECTIONS")
    );
}

#[test]
fn closing_untouched_changes_nothing() {
    let env = Env::new();
    defaults();
    // Batocera's default sort without system metadata (a value of its own
    // off a Batocera installation, where these tests run), a start system
    // that is not listed (hidden)
    settings::set_string("SortSystems", "manufacturer");
    settings::set_string("StartupSystem", "psx");
    push(data(None, &[]));
    with_top(|g: &GuiSettings| {
        assert_eq!(
            options::<String>(g.menu(), row("SORT SYSTEMS")).1,
            strings(&[""])
        );
        assert_eq!(
            options::<String>(g.menu(), row("START ON SYSTEM")).1,
            strings(&[""])
        );
    });
    env.press(KEY_B);
    assert_eq!(window::get_gui_stack_size(), 1);
    assert_eq!(settings::get_string("SortSystems"), "manufacturer");
    assert_eq!(settings::get_string("StartupSystem"), "psx");
    assert_eq!(settings::get_string("LastSystem"), "snes");
    assert_eq!(settings::get_string("CollectionSystemsAuto"), "all");
    assert_eq!(settings::get_string("CollectionSystemsCustom"), "mycoll");
    assert!(calls().is_empty());
    // not saved as NO
    assert!(
        !env.settings_file()
            .contains("<string name=\"SortSystems\" value=\"\" />")
    );
    defaults();
}

#[test]
fn collection_settings_reload_the_views() {
    let env = Env::new();
    defaults();
    push(data(None, &[]));
    // SORT SYSTEMS -> ALPHABETICALLY, START ON SYSTEM -> RESTORE LAST
    // SELECTED, START ON GAMELIST on
    go_to_row(&env, row("SORT SYSTEMS"));
    env.press(KEY_RIGHT);
    env.press(KEY_DOWN);
    env.press(KEY_RIGHT);
    env.press(KEY_DOWN);
    env.press(KEY_A);
    env.press(KEY_B);
    assert_eq!(window::get_gui_stack_size(), 1);
    assert_eq!(settings::get_string("SortSystems"), "alpha");
    assert_eq!(settings::get_string("StartupSystem"), "lastsystem");
    // a new start system forgets the last one (Batocera)
    assert_eq!(settings::get_string("LastSystem"), "");
    assert!(settings::get_bool("StartupOnGameList"));
    assert_eq!(calls(), ["refresh"]);
    assert!(
        env.settings_file()
            .contains("<string name=\"SortSystems\" value=\"alpha\" />")
    );
    defaults();
}

#[test]
fn system_list_changes_reload_the_systems() {
    let env = Env::new();
    defaults();
    push(data(None, &[]));
    // SYSTEMS DISPLAYED: nes unchecked
    env.press(KEY_A);
    env.press(KEY_A);
    env.press(KEY_B);
    assert!(top_is::<GuiSettings>());
    // SHOW EMPTY SYSTEMS on
    go_to_row(&env, row("SHOW EMPTY SYSTEMS"));
    env.press(KEY_A);
    env.press(KEY_B);
    assert_eq!(window::get_gui_stack_size(), 1);
    assert_eq!(settings::get_string("HiddenSystems"), "nes");
    assert!(settings::get_bool("LoadEmptySystems"));
    assert_eq!(calls(), ["reload systems"]);
    defaults();
}

#[test]
fn create_entries_offer_a_name_or_the_theme_folders() {
    let env = Env::new();
    defaults();
    push(data(None, &["arcade", "nes"]));
    go_to_row(&env, row("CREATE NEW EDITABLE COLLECTION"));
    env.press(KEY_A);
    with_top(|s: &GuiSettings| {
        assert_eq!(
            s.menu().borrow().title().borrow().text(),
            "CREATE NEW EDITABLE COLLECTION"
        );
        assert_eq!(labels(s.menu()), ["ENTER NAME", "ARCADE", "NES"]);
    });
    env.press(KEY_A);
    assert!(top_is::<GuiTextEditPopup>());
    env.press(KEY_B);
    env.press(KEY_B);
    with_top(|s: &GuiSettings| {
        assert_eq!(
            s.menu().borrow().title().borrow().text(),
            "GAME COLLECTION SETTINGS"
        );
    });

    // no theme folder left: the name popup at once
    clear_stack();
    window::push_gui(gui_component::make(
        crate::core::gui_component::BasicComponent::default(),
    ));
    push(data(None, &[]));
    go_to_row(&env, row("CREATE NEW DYNAMIC COLLECTION"));
    env.press(KEY_A);
    assert!(top_is::<GuiTextEditPopup>());
    clear_stack();
    defaults();
}

#[test]
fn editable_collection_opens_its_game_list() {
    let env = Env::new();
    defaults();
    collection_system_manager::ensure_init_for_tests();
    push(data(None, &["shooters"]));
    go_to_row(&env, row("CREATE NEW EDITABLE COLLECTION"));
    env.press(KEY_A);
    // the theme folder
    env.press(KEY_DOWN);
    env.press(KEY_A);
    window::flush_deferred();
    // enabled, the menus closed, its game list shown (no edit mode)
    assert_eq!(
        settings::get_string("CollectionSystemsCustom"),
        "mycoll,shooters"
    );
    assert!(!collection_system_manager::is_editing());
    assert_eq!(
        calls(),
        ["refresh", "system view shooters", "game list shooters"]
    );
    assert_eq!(window::get_gui_stack_size(), 1);
    collection_system_manager::deinit();
    defaults();
}

#[test]
fn dynamic_collection_from_a_theme_folder() {
    let env = Env::new();
    defaults();
    collection_system_manager::ensure_init_for_tests();
    push(data(None, &["shooters"]));
    go_to_row(&env, row("CREATE NEW DYNAMIC COLLECTION"));
    env.press(KEY_A);
    env.press(KEY_DOWN);
    env.press(KEY_A);
    window::flush_deferred();
    let path = CollectionFilter::path_for("shooters");
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("<text>SHOOTERS</text>")
    );
    assert_eq!(
        settings::get_string("CollectionSystemsCustom"),
        "mycoll,shooters"
    );
    assert_eq!(calls(), ["show shooters"]);
    assert_eq!(window::get_gui_stack_size(), 1);
    collection_system_manager::deinit();
    defaults();
}

#[test]
fn the_installation_picks_the_menu() {
    let _env = Env::new();
    defaults();
    crate::core::installation::set_batocera_for_test(true);
    collection_system_manager::ensure_init_for_tests();
    super::super::open();
    window::flush_deferred();
    assert!(top_is::<GuiSettings>());
    clear_stack();
    crate::core::installation::set_batocera_for_test(false);
    super::super::open();
    window::flush_deferred();
    assert!(top_is::<super::super::GuiCollectionSystemsOptions>());
    clear_stack();
    collection_system_manager::deinit();
    defaults();
}
