//! Tests of the collection settings menu: ES's rows and flows, and
//! Batocera's entries.

use super::super::gui_settings::test_util::*;
use super::*;
use crate::app::system_data::{SystemData, SystemEnvironmentData};

/// A collection `name` / `long_name`.
pub(crate) fn collection(
    name: &str,
    long_name: &str,
    custom: bool,
    enabled: bool,
) -> (String, CollectionSystemData) {
    let system = SystemData::new(
        name,
        long_name,
        Rc::new(SystemEnvironmentData::default()),
        name,
        true,
    );
    (
        name.to_owned(),
        CollectionSystemData {
            system,
            decl: decl(
                if custom {
                    CollectionSystemType::CustomCollection
                } else {
                    CollectionSystemType::AutoAllGames
                },
                name,
                long_name,
                name,
            ),
            is_enabled: enabled,
            is_populated: false,
            needs_save: false,
        },
    )
}

/// A declaration.
pub(super) fn decl(
    r#type: CollectionSystemType,
    name: &str,
    long_name: &str,
    theme_folder: &str,
) -> CollectionSystemDecl {
    CollectionSystemDecl {
        r#type,
        name: name.to_owned(),
        long_name: long_name.to_owned(),
        default_sort: String::new(),
        theme_folder: theme_folder.to_owned(),
        is_custom: r#type == CollectionSystemType::CustomCollection,
    }
}

pub(super) fn data(editing: Option<&str>, unused_folders: &[&str]) -> ManagerData {
    ManagerData {
        auto_decls: vec![
            (
                decl(CollectionSystemType::AutoAllGames, "all", "all games", "x"),
                true,
            ),
            (
                decl(
                    CollectionSystemType::AutoFavorites,
                    "favorites",
                    "favorites",
                    "x",
                ),
                false,
            ),
        ],
        arcade_boards: BTreeSet::new(),
        custom_systems: [
            collection("mycoll", "My Collection", true, true),
            collection("other", "Other", true, false),
        ]
        .into_iter()
        .collect(),
        dynamic: BTreeSet::new(),
        editing: editing.map(str::to_owned),
        unused_folders: unused_folders.iter().map(|f| (*f).to_owned()).collect(),
        systems: ["nes", "snes"]
            .iter()
            .map(|n| SystemEntry {
                name: (*n).to_owned(),
                full_name: format!("{n} full"),
                manufacturer: "Nintendo".to_owned(),
            })
            .collect(),
        hidden_systems: Vec::new(),
        groups: Vec::new(),
        manufacturer_supported: false,
    }
}

pub(super) fn set_defaults() {
    settings::set_string("CollectionSystemsAuto", "all");
    settings::set_string("CollectionSystemsCustom", "mycoll");
    settings::set_bool("UseCustomCollectionsSystem", true);
    settings::set_string("UseCustomCollectionsSystemEx", "");
    settings::set_bool("SortAllSystems", false);
    settings::set_string("SortSystems", "");
    settings::set_bool("CollectionShowSystemInfo", true);
    settings::set_bool("CollectionsShowParenthesisData", false);
    settings::set_bool("DoublePressRemovesFromFavs", false);
    settings::set_string("DefaultScreenSaverCollection", "");
    settings::set_string("HiddenSystems", "");
    settings::set_bool("HiddenSystemsShowGames", true);
    settings::set_bool("LoadEmptySystems", false);
    settings::set_bool("HideUniqueGroups", true);
    actions::CALLS.with(|c| c.borrow_mut().clear());
}

pub(super) fn calls() -> Vec<String> {
    actions::CALLS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

/// The rows of the default menu.
const ROWS: [&str; 20] = [
    "SYSTEMS DISPLAYED",
    "AUTOMATIC GAME COLLECTIONS",
    "CUSTOM GAME COLLECTIONS",
    "RANDOM GAME COLLECTION SETTINGS",
    "PERSONAL HOME",
    "CREATE NEW EDITABLE COLLECTION",
    "CREATE NEW DYNAMIC COLLECTION",
    "SORT SYSTEMS",
    "SORT CUSTOM COLLECTIONS AND SYSTEMS",
    "GROUP CUSTOM COLLECTIONS",
    "SHOW SYSTEM NAME IN COLLECTIONS",
    "SHOW PARENTHESIS IN COLLECTIONS",
    "SHOW GAMES OF HIDDEN SYSTEMS IN COLLECTIONS",
    "SHOW EMPTY SYSTEMS",
    "DON'T SHOW GROUPS WITH ONLY ONE SYSTEM",
    "GROUP GAME CLONES/VERSIONS",
    "ASK WHICH VERSION TO LAUNCH",
    // no GAME SETTINGS menu (no options catalog): Batocera puts it here
    "UPDATE GAMELISTS",
    "PRESS (Y) TWICE TO REMOVE FROM FAVS./COLL.",
    "ADD/REMOVE GAMES WHILE SCREENSAVER TO",
];

pub(super) fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn rows() {
    let _env = Env::new();
    set_defaults();
    let mut gui = GuiCollectionSystemsOptions::with_manager_data(data(None, &["arcade"]));
    let menu = gui.menu().clone();
    assert_eq!(
        menu.borrow().title().borrow().text(),
        "GAME COLLECTION SETTINGS"
    );
    // the group headers are hidden with ES's menu theme
    assert_eq!(labels_with_descriptions(&menu), ROWS);
    assert_eq!(
        options::<String>(&menu, 0),
        (
            strings(&["nes full", "snes full"]),
            strings(&["nes", "snes"])
        )
    );
    assert_eq!(
        options::<String>(&menu, 1),
        (strings(&["all games", "favorites"]), strings(&["all"]))
    );
    assert_eq!(
        options::<String>(&menu, 2),
        (strings(&["My Collection", "Other"]), strings(&["mycoll"]))
    );
    assert_eq!(
        options::<String>(&menu, 7),
        (strings(&["NO", "ALPHABETICALLY"]), strings(&[""]))
    );
    assert_eq!(
        options::<String>(&menu, 9),
        (strings(&["UNTHEMED", "NEVER", "ALWAYS"]), strings(&[""]))
    );
    // only the enabled custom collections
    assert_eq!(
        options::<String>(&menu, 19),
        (strings(&["<DEFAULT>", "My Collection"]), strings(&[""]))
    );
    assert!(!switch_state(&menu, 8));
    assert!(switch_state(&menu, 10));
    assert!(switch_state(&menu, 12));
    assert!(!switch_state(&menu, 13));
    assert!(switch_state(&menu, 14));
    let buttons: Vec<String> = menu
        .borrow()
        .buttons()
        .iter()
        .map(|b| b.borrow().get_text().to_owned())
        .collect();
    assert_eq!(buttons, ["BACK"]);
    assert_eq!(
        gui.get_help_prompts().last(),
        Some(&("b".to_owned(), "back".to_owned()))
    );
}

#[test]
fn batocera_lists() {
    let _env = Env::new();
    set_defaults();
    settings::set_string("SortSystems", "hardware");
    settings::set_string("HiddenSystems", "snes");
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
                CollectionSystemType::Genre(2),
                "_racing",
                "Racing",
                "auto-racing",
            ),
            false,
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
    d.custom_systems
        .extend([collection("zeldas", "zeldas", true, true)]);
    d.dynamic.insert("zeldas".to_owned());
    d.hidden_systems = vec!["snes".to_owned()];
    d.groups = vec![GroupEntry {
        name: "arcade".to_owned(),
        label: "ARCADE".to_owned(),
        systems: vec![
            ("cps1".to_owned(), "CPS-1".to_owned(), true),
            ("neogeo".to_owned(), "Neo Geo".to_owned(), false),
        ],
        all_systems: strings(&["arcade", "cps1", "neogeo"]),
    }];
    d.manufacturer_supported = true;

    let gui = GuiCollectionSystemsOptions::with_manager_data(d);
    let menu = gui.menu().clone();
    assert_eq!(
        labels(&menu)[..8],
        [
            "SYSTEMS DISPLAYED",
            "AUTOMATIC GAME COLLECTIONS",
            "COLLECTIONS PER GENRE",
            "COLLECTIONS PER ARCADE SYSTEM",
            "CUSTOM GAME COLLECTIONS",
            "DYNAMIC GAME COLLECTIONS",
            "GROUPED SYSTEMS",
            "RANDOM GAME COLLECTION SETTINGS",
        ]
    );
    // a hidden system is not displayed
    assert_eq!(options::<String>(&menu, 0).1, strings(&["nes"]));
    assert_eq!(
        options::<String>(&menu, 2),
        (strings(&["Shooter", "Racing"]), strings(&["_shooter"]))
    );
    // only the arcade boards with games
    assert_eq!(
        options::<String>(&menu, 3),
        (strings(&["CPS-1"]), Vec::new())
    );
    // the dynamic collection is not an editable one
    assert_eq!(
        options::<String>(&menu, 4).0,
        strings(&["My Collection", "Other"])
    );
    assert_eq!(
        options::<String>(&menu, 5),
        (strings(&["zeldas"]), strings(&["zeldas"]))
    );
    assert_eq!(
        options::<String>(&menu, 6),
        (strings(&["CPS-1", "Neo Geo"]), strings(&["cps1"]))
    );
    assert_eq!(
        options::<String>(&menu, 11),
        (
            strings(&[
                "NO",
                "ALPHABETICALLY",
                "BY MANUFACTURER",
                "BY HARDWARE TYPE THEN ALPHABETICALLY",
                "BY HARDWARE TYPE THEN YEAR",
                "BY MANUFACTURER AND TYPE",
                "BY RELEASE YEAR",
            ]),
            strings(&["hardware"])
        )
    );
    // a dynamic collection cannot take games during the screensaver
    let last = labels(&menu).len() - 1;
    assert_eq!(
        options::<String>(&menu, last).0,
        strings(&["<DEFAULT>", "My Collection"])
    );

    // the enabled collections are saved with the selection (the disabled
    // arcade board that is not listed is dropped, as in Batocera)
    let state = gui.state.clone();
    assert_eq!(state.auto_selected(), strings(&["all", "_shooter"]));
    assert_eq!(state.custom_selected(), strings(&["mycoll", "zeldas"]));
}

#[test]
fn group_custom_collections_shows_es_setting() {
    let _env = Env::new();
    set_defaults();
    settings::set_bool("UseCustomCollectionsSystem", false);
    let gui = GuiCollectionSystemsOptions::with_manager_data(data(None, &[]));
    assert_eq!(options::<String>(gui.menu(), 9).1, strings(&["false"]));
    settings::set_string("UseCustomCollectionsSystemEx", "true");
    let gui = GuiCollectionSystemsOptions::with_manager_data(data(None, &[]));
    assert_eq!(options::<String>(gui.menu(), 9).1, strings(&["true"]));
}

#[test]
fn update_gamelists_asks_first() {
    let env = Env::new();
    set_defaults();
    window::push_gui(gui_component::make(
        GuiCollectionSystemsOptions::with_manager_data(data(None, &[])),
    ));
    window::flush_deferred();
    go_to_row(
        &env,
        ROWS.iter().position(|r| *r == "UPDATE GAMELISTS").unwrap(),
    );
    env.press(KEY_A);
    with_top(|m: &crate::core::guis::gui_msg_box::GuiMsgBox| {
        assert_eq!(m.msg().borrow().text(), "REALLY UPDATE GAMELISTS?");
    });
    clear_stack();
    set_defaults();
}

#[test]
fn editing_offers_to_finish() {
    let _env = Env::new();
    set_defaults();
    let gui = GuiCollectionSystemsOptions::with_manager_data(data(Some("mycoll"), &["arcade"]));
    let labels = labels(gui.menu());
    assert_eq!(labels[5], "FINISH EDITING 'MYCOLL' COLLECTION");
    assert_eq!(labels[6], "SORT SYSTEMS");
    assert_eq!(labels.len(), ROWS.len() - 1);
}

#[test]
fn b_applies_without_refresh() {
    let env = Env::new();
    set_defaults();
    settings::set_string("DefaultScreenSaverCollection", "other");
    window::push_gui(gui_component::make(
        GuiCollectionSystemsOptions::with_manager_data(data(None, &["arcade"])),
    ));
    window::flush_deferred();
    // "other" is not enabled: <DEFAULT> is shown, nothing selected
    with_top(|g: &GuiCollectionSystemsOptions| {
        assert!(options::<String>(g.menu(), 19).1.is_empty());
    });
    // double press on, screensaver collection -> My Collection
    go_to_row(&env, 18);
    env.press(KEY_A);
    env.press(KEY_DOWN);
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(window::get_gui_stack_size(), 1);
    assert!(settings::get_bool("DoublePressRemovesFromFavs"));
    assert_eq!(
        settings::get_string("DefaultScreenSaverCollection"),
        "mycoll"
    );
    let file = env.settings_file();
    assert!(file.contains("<bool name=\"DoublePressRemovesFromFavs\" value=\"true\" />"));
    assert!(file.contains("<string name=\"DefaultScreenSaverCollection\" value=\"mycoll\" />"));
    assert!(calls().is_empty());
    set_defaults();
}

#[test]
fn collection_settings_refresh_the_collections() {
    let env = Env::new();
    set_defaults();
    window::push_gui(gui_component::make(
        GuiCollectionSystemsOptions::with_manager_data(data(None, &[])),
    ));
    window::flush_deferred();
    // SORT SYSTEMS -> ALPHABETICALLY, GROUP CUSTOM COLLECTIONS -> NEVER
    go_to_row(&env, 7);
    env.press(KEY_RIGHT);
    env.press(KEY_DOWN);
    env.press(KEY_DOWN);
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(window::get_gui_stack_size(), 1);
    assert_eq!(settings::get_string("SortSystems"), "alpha");
    assert_eq!(
        settings::get_string("UseCustomCollectionsSystemEx"),
        "false"
    );
    assert_eq!(calls(), ["refresh"]);
    set_defaults();
}

#[test]
fn system_list_changes_reload_the_systems() {
    let env = Env::new();
    set_defaults();
    settings::set_bool("arcade.ungroup", true);
    settings::set_bool("neogeo.ungroup", false);
    let mut d = data(None, &[]);
    d.groups = vec![GroupEntry {
        name: "arcade".to_owned(),
        label: "ARCADE".to_owned(),
        systems: vec![("neogeo".to_owned(), "Neo Geo".to_owned(), true)],
        all_systems: strings(&["neogeo"]),
    }];
    window::push_gui(gui_component::make(
        GuiCollectionSystemsOptions::with_manager_data(d),
    ));
    window::flush_deferred();
    // SYSTEMS DISPLAYED: nes unchecked
    env.press(KEY_A);
    env.press(KEY_A);
    env.press(KEY_B);
    assert!(top_is::<GuiCollectionSystemsOptions>());
    // GROUPED SYSTEMS: neogeo unchecked
    go_to_row(&env, 3);
    env.press(KEY_A);
    env.press(KEY_A);
    env.press(KEY_B);
    env.press(KEY_B);
    assert_eq!(window::get_gui_stack_size(), 1);
    assert_eq!(settings::get_string("HiddenSystems"), "nes");
    assert!(settings::get_bool_or("neogeo.ungroup", false));
    // (a group's own flag is cleared, as in Batocera)
    assert!(!settings::get_bool_or("arcade.ungroup", true));
    assert_eq!(calls(), ["reload systems"]);
    assert!(
        env.settings_file()
            .contains("<string name=\"HiddenSystems\" value=\"nes\" />")
    );

    // SHOW EMPTY SYSTEMS alone reloads them too
    window::push_gui(gui_component::make(
        GuiCollectionSystemsOptions::with_manager_data(data(None, &[])),
    ));
    window::flush_deferred();
    go_to_row(&env, 13);
    env.press(KEY_A);
    env.press(KEY_B);
    assert!(settings::get_bool("LoadEmptySystems"));
    assert_eq!(calls(), ["reload systems"]);
    settings::set_bool("neogeo.ungroup", false);
    set_defaults();
}

/// GROUP GAME CLONES/VERSIONS makes the lists again, without scanning the
/// systems; ASK WHICH VERSION TO LAUNCH is only saved.
#[test]
fn versions_of_a_game() {
    use crate::app::file_data::versions;
    let env = Env::new();
    set_defaults();
    for (label, key, expected) in [
        ("ASK WHICH VERSION TO LAUNCH", versions::ASK, &[][..]),
        (
            "GROUP GAME CLONES/VERSIONS",
            versions::GROUP,
            &["refresh"][..],
        ),
    ] {
        window::push_gui(gui_component::make(
            GuiCollectionSystemsOptions::with_manager_data(data(None, &[])),
        ));
        window::flush_deferred();
        go_to_row(&env, ROWS.iter().position(|r| *r == label).unwrap());
        env.press(KEY_A);
        env.press(KEY_B);
        assert!(settings::get_bool(key), "{label}");
        assert_eq!(calls(), expected, "{label}");
        settings::set_bool(key, false);
    }
    set_defaults();
}

#[test]
fn theme_folder_menu_and_name_popup() {
    let env = Env::new();
    set_defaults();
    window::push_gui(gui_component::make(
        GuiCollectionSystemsOptions::with_manager_data(data(None, &["arcade", "nes"])),
    ));
    window::flush_deferred();
    go_to_row(&env, 5);
    env.press(KEY_A);
    assert!(top_is::<GuiSettings>());
    with_top(|s: &GuiSettings| {
        assert_eq!(
            s.menu().borrow().title().borrow().text(),
            "CREATE NEW EDITABLE COLLECTION"
        );
        assert_eq!(labels(s.menu()), ["ENTER NAME", "ARCADE", "NES"]);
    });
    // ENTER NAME: the name popup; B cancels
    env.press(KEY_A);
    assert!(top_is::<GuiTextEditPopup>());
    with_top(|p: &GuiTextEditPopup| assert_eq!(p.text().borrow().get_value(), ""));
    env.press(KEY_B);
    assert!(top_is::<GuiSettings>());
    env.press(KEY_B);
    assert!(top_is::<GuiCollectionSystemsOptions>());

    // no theme folder left: the name popup at once
    clear_stack();
    // the view controller stand-in
    window::push_gui(gui_component::make(
        crate::core::gui_component::BasicComponent::default(),
    ));
    window::push_gui(gui_component::make(
        GuiCollectionSystemsOptions::with_manager_data(data(None, &[])),
    ));
    window::flush_deferred();
    go_to_row(&env, 6);
    env.press(KEY_A);
    assert!(top_is::<GuiTextEditPopup>());
    env.press(KEY_B);
    assert!(top_is::<GuiCollectionSystemsOptions>());
}

#[test]
fn dynamic_collection_from_a_theme_folder() {
    let env = Env::new();
    set_defaults();
    settings::set_string("CollectionSystemsCustom", "");
    collection_system_manager::ensure_init_for_tests();
    window::push_gui(gui_component::make(
        GuiCollectionSystemsOptions::with_manager_data(data(None, &["shooters"])),
    ));
    window::flush_deferred();
    go_to_row(&env, 6);
    env.press(KEY_A);
    with_top(|s: &GuiSettings| {
        assert_eq!(
            s.menu().borrow().title().borrow().text(),
            "CREATE NEW DYNAMIC COLLECTION"
        );
    });
    env.press(KEY_DOWN);
    env.press(KEY_A);
    window::flush_deferred();
    // the filter searches the folder's name; the collection is enabled
    // and shown, the menus closed
    let path = CollectionFilter::path_for("shooters");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "<?xml version=\"1.0\"?>\n<filter name=\"shooters\">\n\t<text>SHOOTERS</text>\n</filter>\n"
    );
    assert!(collection_system_manager::is_dynamic_collection("shooters"));
    assert_eq!(settings::get_string("CollectionSystemsCustom"), "shooters");
    assert_eq!(calls(), ["show shooters"]);
    assert_eq!(window::get_gui_stack_size(), 1);
    collection_system_manager::deinit();
    set_defaults();
}

#[test]
fn named_dynamic_collection_opens_its_filters() {
    let _env = Env::new();
    set_defaults();
    settings::set_string("CollectionSystemsCustom", "");
    collection_system_manager::ensure_init_for_tests();
    let gui = GuiCollectionSystemsOptions::with_manager_data(data(None, &[]));
    let state = gui.state.clone();
    drop(gui);
    calls();
    // a name typed: no text filter, the filter editor opens
    create_filter_collection(&state, "racing", true);
    let path = CollectionFilter::path_for("racing");
    assert!(!std::fs::read_to_string(&path).unwrap().contains("<text>"));
    assert_eq!(calls(), ["show racing", "edit filters racing racing"]);
    collection_system_manager::deinit();
    set_defaults();
}

/// Off a Batocera installation the defaults are ES's order: SORT SYSTEMS
/// shows NO, and closing the menu untouched writes no sort.
#[test]
fn the_system_sort_shows_es_order_by_default() {
    let env = Env::new();
    set_defaults();
    // left at its default
    settings::set_string_unless_default("SortSystems", "", "");
    window::push_gui(gui_component::make(
        GuiCollectionSystemsOptions::with_manager_data(data(None, &[])),
    ));
    window::flush_deferred();
    with_top(|g: &GuiCollectionSystemsOptions| {
        assert_eq!(options::<String>(g.menu(), 7).1, strings(&[""]));
    });
    env.press(KEY_B);
    assert_eq!(settings::get_string("SortSystems"), "");
    assert!(calls().is_empty());
    assert!(!env.settings_file().contains("\"SortSystems\""));
    set_defaults();
}

#[test]
fn an_unoffered_system_sort_survives_closing() {
    let env = Env::new();
    set_defaults();
    // a sort chosen (Batocera's default, ES's order being the default off
    // a Batocera installation), without the system metadata that offers it
    settings::set_string("SortSystems", "manufacturer");
    window::push_gui(gui_component::make(
        GuiCollectionSystemsOptions::with_manager_data(data(None, &[])),
    ));
    window::flush_deferred();
    with_top(|g: &GuiCollectionSystemsOptions| {
        // NO is shown (Batocera's first entry)
        assert_eq!(options::<String>(g.menu(), 7).1, strings(&[""]));
    });
    env.press(KEY_B);
    assert_eq!(window::get_gui_stack_size(), 1);
    // nothing changed: the sort is kept and nothing is reloaded
    assert_eq!(settings::get_string("SortSystems"), "manufacturer");
    assert!(calls().is_empty());
    // saved as the user's value it is, not as NO
    assert!(
        env.settings_file()
            .contains("<string name=\"SortSystems\" value=\"manufacturer\" />")
    );

    // a sort picked is saved
    window::push_gui(gui_component::make(
        GuiCollectionSystemsOptions::with_manager_data(data(None, &[])),
    ));
    window::flush_deferred();
    go_to_row(&env, 7);
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(settings::get_string("SortSystems"), "alpha");
    assert_eq!(calls(), ["refresh"]);
    set_defaults();
}
