//! The global game list rows of Batocera's USER INTERFACE SETTINGS
//! (GAMELIST OPTIONS and ICONS) in ES's UI SETTINGS, outside a Batocera
//! installation (RetroPie / ES files and MiSTer): the rows, the
//! keys they save, the per-system overrides of VIEW CUSTOMIZATION winning
//! over them, and the game lists following them.

use std::rc::Rc;

use super::super::gui_settings::test_util::*;
use super::tests::*;
use super::*;
use crate::app::collection_system_manager;
use crate::app::mister::framebuffer;
use crate::app::system_data::{SystemData, SystemDataRef, SystemEnvironmentData};
use crate::app::views::gamelist::game_name_formatter::{FlagPlace, GameNameFormatter};
use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

/// The rows added to ES's UI SETTINGS under the GAMELIST OPTIONS and
/// ICONS headers, in Batocera's order and wording (its SHOW HIDDEN FILES
/// and IGNORE LEADING ARTICLES WHEN SORTING are ES's own rows there).
const ROWS: [&str; 17] = [
    "SHOW FAVORITES ON TOP",
    "SHOW FOLDERS",
    "SHOW FOLDERS FIRST",
    "SHOW '..' PARENT FOLDER",
    // Degauss parity
    "FOLDER ARTWORK FROM A SINGLE GAME",
    "GAME NAME DISPLAY",
    "SHOW FILENAMES INSTEAD",
    "SHOW TAGS ICONS",
    "SHOW REGION FLAG",
    "SHOW SAVESTATE ICON",
    "SHOW MANUAL ICON",
    "SHOW MULTIPLE VERSIONS ICON",
    "SHOW RETROACHIEVEMENTS ICON",
    "SHOW GUN ICON",
    "SHOW WHEEL ICON",
    "SHOW TRACKBALL ICON",
    "SHOW SPINNER ICON",
];

/// MiSTerStation (Degauss parity): the rows a MiSTer adds after SHOW
/// FILENAMES INSTEAD.
const MISTER_ROWS: [&str; 2] = [
    "SHOW MULTI-GAME ZIPS AS FOLDERS",
    "HIDE ARCADE GAMES WITHOUT ROMS",
];

/// The keys of the rows, with Batocera's defaults (what a home that never
/// touched them reads).
const DEFAULTS: [(&str, &str); 14] = [
    ("FavoritesFirst", "false"),
    ("FolderViewMode", "never"),
    ("ShowFoldersFirst", "true"),
    ("ShowParentFolder", "true"),
    ("ShowFilenames", "false"),
    ("ShowTags", ""),
    ("ShowFlags", ""),
    ("ShowSaveStates", "false"),
    ("ShowManualIcon", "false"),
    ("ShowCheevosIcon", "true"),
    ("ShowGunIconOnGames", "true"),
    ("ShowWheelIconOnGames", "true"),
    ("ShowTrackballIconOnGames", "true"),
    ("ShowSpinnerIconOnGames", "true"),
];

const BATOCERA_THEME: &str = "<theme><formatVersion>7</formatVersion>\
    <view name=\"basic\"><textlist name=\"gamelist\"/></view></theme>";

/// The `nes` system on `<home>/roms/nes` (Alpha with tags and a region,
/// Beta a favorite, two games in `sub`), added to the system list; its
/// theme a `batocera` one with `batocera_theme`, else none (RetroPie's
/// dialect).
fn nes(env: &Env, batocera_theme: bool) -> SystemDataRef {
    let start = env.home.path().join("roms/nes");
    std::fs::create_dir_all(start.join("sub")).unwrap();
    for f in ["a.nes", "b.nes", "sub/c.nes", "sub/d.nes"] {
        std::fs::write(start.join(f), "").unwrap();
    }
    std::fs::write(
        start.join("gamelist.xml"),
        "<gameList>\
         <game><path>./a.nes</path><name>Alpha</name><lang>jp</lang>\
         <region>jp</region><tags>FINISHED</tags></game>\
         <game><path>./b.nes</path><name>Beta</name><favorite>true</favorite></game>\
         </gameList>",
    )
    .unwrap();
    if batocera_theme {
        std::fs::write(start.join("theme.xml"), BATOCERA_THEME).unwrap();
        crate::core::components::register_theme_extras();
    }
    // (the first system of the test looked for a theme.xml already)
    file_system_util::reset_exists_cache();
    let env_data = Rc::new(SystemEnvironmentData {
        start_path: start.to_str().unwrap().to_owned(),
        search_extensions: vec![".nes".to_owned()],
        launch_command: "true".to_owned(),
        ..SystemEnvironmentData::default()
    });
    let system = SystemData::new("nes", "NES", env_data, "nes", false);
    system_data::with_system_vector(|v| v.push(system.clone()));
    collection_system_manager::ensure_init_for_tests();
    system
}

/// The default of `key` in [`DEFAULTS`].
fn default_of(key: &str) -> &'static str {
    DEFAULTS.iter().find(|(k, _)| *k == key).unwrap().1
}

/// Sets `key` back to its default, the stored value removed.
fn reset(key: &str) {
    match default_of(key) {
        "true" => settings::set_bool_unless_default(key, true, true),
        "false" => settings::set_bool_unless_default(key, false, false),
        d => settings::set_string_unless_default(key, d, d),
    }
}

/// The value of `key` as [`DEFAULTS`] writes it.
fn value(key: &str) -> String {
    match default_of(key) {
        "true" | "false" => settings::get_bool(key).to_string(),
        _ => settings::get_string(key),
    }
}

/// ES's defaults for the menus, the game list keys at Batocera's.
fn start() {
    set_defaults();
    crate::test_support::set_gamelist_settings();
    for (key, _) in DEFAULTS {
        reset(key);
    }
    ext::take_log();
}

fn cleanup() {
    clear_stack();
    for (key, _) in DEFAULTS {
        reset(key);
        system_conf::set(&format!("nes.{key}"), "");
    }
    system_data::with_system_vector(Vec::clear);
    ext::take_log();
    set_defaults();
}

/// The position of `label` in the top menu.
fn pos(label: &str) -> usize {
    let labels = top_settings_labels();
    labels
        .iter()
        .position(|l| l == label)
        .unwrap_or_else(|| panic!("no row {label} in {labels:?}"))
}

fn menu() -> Rc<RefCell<MenuComponent>> {
    with_top(|s: &GuiSettings| s.menu().clone())
}

/// Flips the switch `label` of the top menu.
fn flip(label: &str) {
    let c = row_component(&menu(), pos(label));
    let mut c = c.borrow_mut();
    let sw = c.as_any_mut().downcast_mut::<SwitchComponent>().unwrap();
    let state = sw.get_state();
    sw.set_state(!state);
}

/// Moves the option list `label` of the top menu `steps` entries right.
fn step(env: &Env, label: &str, steps: usize) {
    let c = row_component(&menu(), pos(label));
    let key = crate::core::backend::keycodes::SDLK_RIGHT;
    for _ in 0..steps {
        c.borrow_mut().input(
            &env.config,
            Input::new(DEVICE_KEYBOARD, InputType::Key, key, 1, false),
        );
    }
}

/// The names and selection of the option list `label` of the top menu.
fn list(label: &str) -> (Vec<String>, Vec<String>) {
    options::<String>(&menu(), pos(label))
}

/// The names `nes`'s game list shows, as its view builds them.
fn shown(system: &SystemDataRef) -> Vec<String> {
    let formatter = GameNameFormatter::for_list(system, system.get_root_folder());
    system
        .get_root_folder()
        .get_children_list_to_display()
        .iter()
        .map(|f| match &formatter {
            Some(formatter) => formatter.get_display_name(f).text,
            None => f.get_name(),
        })
        .collect()
}

#[test]
fn the_rows_are_in_es_s_ui_settings_in_every_mode() {
    let env = Env::new();
    // RetroPie / ES files, then MiSTer
    for mister in [false, true] {
        start();
        framebuffer::set_test_is_mister(Some(mister));
        assert!(!crate::core::installation::is_batocera());
        push_menu();
        go_to_row(&env, row_of("UI SETTINGS"));
        env.press(KEY_A);
        let labels = top_settings_labels();
        // (a group header has no label text)
        let rows: Vec<&str> = labels
            .iter()
            .map(String::as_str)
            .filter(|l| !l.is_empty())
            .collect();
        // MiSTer: Degauss's library rows after SHOW FILENAMES INSTEAD
        let mut expected = ROWS.to_vec();
        if mister {
            let at = expected
                .iter()
                .position(|r| *r == "SHOW FILENAMES INSTEAD")
                .unwrap()
                + 1;
            expected.splice(at..at, MISTER_ROWS);
        }
        assert_eq!(
            rows[rows.len() - expected.len()..],
            expected,
            "after the display rows, last"
        );
        // right after the display rows (the GAMELIST OPTIONS and ICONS
        // headers are invisible with ES's menu theme, as OTHER SETTINGS's)
        assert_eq!(
            labels[pos("SHOW FAVORITES ON TOP") - 1],
            "SHOW OVERLAY WHEN VOLUME CHANGES"
        );
        // ES's own rows of the two settings Batocera's group also has
        assert!(!labels.iter().any(|l| l == "SHOW HIDDEN FILES"));
        assert!(
            !labels
                .iter()
                .any(|l| l.starts_with("IGNORE LEADING ARTICLES"))
        );
        assert!(
            labels
                .iter()
                .any(|l| l == "IGNORE ARTICLES (NAME SORT ONLY)")
        );

        // the values shown are Batocera's defaults
        assert!(!switch_state(&menu(), pos("SHOW FAVORITES ON TOP")));
        assert_eq!(
            list("SHOW FOLDERS"),
            (
                ["always", "never", "having multiple games"]
                    .map(str::to_owned)
                    .to_vec(),
                vec!["never".to_owned()]
            )
        );
        assert!(switch_state(&menu(), pos("SHOW FOLDERS FIRST")));
        assert!(switch_state(&menu(), pos("SHOW '..' PARENT FOLDER")));
        assert!(!switch_state(&menu(), pos("SHOW FILENAMES INSTEAD")));
        assert_eq!(list("SHOW REGION FLAG").1, ["auto"]);
        assert!(!switch_state(&menu(), pos("SHOW SAVESTATE ICON")));
        assert!(switch_state(&menu(), pos("SHOW GUN ICON")));
        if mister {
            for label in MISTER_ROWS {
                assert!(!switch_state(&menu(), pos(label)), "{label}");
            }
        }

        // closed untouched: nothing saved, nothing reloaded
        clear_stack();
        assert_eq!(ext::take_log(), Vec::<String>::new());
        let file = env.settings_file();
        for (key, _) in DEFAULTS {
            assert!(!file.contains(&format!("\"{key}\"")), "{key} in {file}");
        }
    }
    framebuffer::set_test_is_mister(None);
    cleanup();
}

#[test]
fn the_rows_save_batocera_s_keys_and_reload_the_views() {
    let env = Env::new();
    start();
    open_ui_settings();
    flip("SHOW FAVORITES ON TOP");
    step(&env, "SHOW FOLDERS", 2); // never -> always
    flip("SHOW FOLDERS FIRST");
    flip("SHOW '..' PARENT FOLDER");
    step(&env, "SHOW REGION FLAG", 2); // NO -> AFTER NAME
    flip("SHOW SAVESTATE ICON");
    flip("SHOW MANUAL ICON");
    flip("SHOW RETROACHIEVEMENTS ICON");
    flip("SHOW GUN ICON");
    flip("SHOW WHEEL ICON");
    flip("SHOW TRACKBALL ICON");
    flip("SHOW SPINNER ICON");
    clear_stack();
    assert_eq!(ext::take_log(), ["reload all false"]);
    assert!(settings::get_bool("FavoritesFirst"));
    assert_eq!(settings::get_string("FolderViewMode"), "always");
    assert!(!settings::get_bool("ShowFoldersFirst"));
    assert!(!settings::get_bool("ShowParentFolder"));
    assert_eq!(settings::get_string("ShowFlags"), "2");
    for key in ["ShowSaveStates", "ShowManualIcon"] {
        assert!(settings::get_bool(key), "{key}");
    }
    for key in [
        "ShowCheevosIcon",
        "ShowGunIconOnGames",
        "ShowWheelIconOnGames",
        "ShowTrackballIconOnGames",
        "ShowSpinnerIconOnGames",
    ] {
        assert!(!settings::get_bool(key), "{key}");
    }
    let file = env.settings_file();
    for line in [
        "<bool name=\"FavoritesFirst\" value=\"true\" />",
        "<string name=\"FolderViewMode\" value=\"always\" />",
        "<bool name=\"ShowFoldersFirst\" value=\"false\" />",
        "<bool name=\"ShowParentFolder\" value=\"false\" />",
        "<string name=\"ShowFlags\" value=\"2\" />",
        "<bool name=\"ShowGunIconOnGames\" value=\"false\" />",
    ] {
        assert!(file.contains(line), "{line} not in {file}");
    }

    // SHOW FILENAMES INSTEAD: the collections, then the views
    open_ui_settings();
    flip("SHOW FILENAMES INSTEAD");
    clear_stack();
    assert_eq!(ext::take_log(), ["update systems list", "reload all false"]);
    assert!(settings::get_bool("ShowFilenames"));

    // back to the defaults: nothing of them left in the file
    open_ui_settings();
    for label in [
        "SHOW FAVORITES ON TOP",
        "SHOW FOLDERS FIRST",
        "SHOW '..' PARENT FOLDER",
        "SHOW FILENAMES INSTEAD",
        "SHOW SAVESTATE ICON",
        "SHOW MANUAL ICON",
        "SHOW MULTIPLE VERSIONS ICON",
        "SHOW RETROACHIEVEMENTS ICON",
        "SHOW GUN ICON",
        "SHOW WHEEL ICON",
        "SHOW TRACKBALL ICON",
        "SHOW SPINNER ICON",
    ] {
        flip(label);
    }
    step(&env, "SHOW FOLDERS", 1); // always -> never
    step(&env, "SHOW REGION FLAG", 1); // AFTER NAME -> NO
    clear_stack();
    let file = env.settings_file();
    for (key, default) in DEFAULTS {
        if key != "ShowFlags" {
            assert_eq!(value(key), default, "{key}");
            assert!(!file.contains(&format!("\"{key}\"")), "{key} in {file}");
        }
    }
    // (NO is Batocera's `auto`, which a string setting keeps)
    assert_eq!(settings::get_string("ShowFlags"), "auto");
    cleanup();
}

/// MiSTerStation (Degauss parity): the library rows change what the scan
/// lists: saved, and the games reloaded when the menu closes.
#[test]
fn the_mister_library_rows_reload_the_games() {
    let env = Env::new();
    start();
    framebuffer::set_test_is_mister(Some(true));
    for (label, key) in [
        ("SHOW MULTI-GAME ZIPS AS FOLDERS", "MiSTerZipFolders"),
        (
            "HIDE ARCADE GAMES WITHOUT ROMS",
            "MiSTerHideArcadeWithoutRoms",
        ),
    ] {
        open_ui_settings();
        flip(label);
        clear_stack();
        assert_eq!(ext::take_log(), ["reload games false"], "{label}");
        assert!(settings::get_bool(key), "{key}");
        assert!(
            env.settings_file()
                .contains(&format!("<bool name=\"{key}\" value=\"true\" />")),
            "{key}"
        );
        open_ui_settings();
        flip(label);
        clear_stack();
        assert_eq!(ext::take_log(), ["reload games false"], "{label}");
        assert!(!settings::get_bool(key), "{key}");
    }
    framebuffer::set_test_is_mister(None);
    cleanup();
}

#[test]
fn tags_row_shows_what_applies_with_the_theme() {
    let env = Env::new();
    start();

    // a RetroPie theme: an unset ShowTags shows no tags, and reads NO;
    // BEFORE NAME stores `0`, before the name for Batocera too
    let system = nes(&env, false);
    assert!(!system.get_theme().is_batocera());
    open_ui_settings();
    assert_eq!(
        list("SHOW TAGS ICONS"),
        (
            ["BEFORE NAME", "AFTER NAME", "NO"]
                .map(str::to_owned)
                .to_vec(),
            vec!["2".to_owned()]
        )
    );
    step(&env, "SHOW TAGS ICONS", 1); // NO -> BEFORE NAME
    clear_stack();
    assert_eq!(settings::get_string("ShowTags"), "0");
    assert_eq!(ext::take_log(), ["reload all false"]);
    // a value set by hand shows as itself; NO left unchanged stores nothing
    open_ui_settings();
    assert_eq!(list("SHOW TAGS ICONS").1, ["0"]);
    clear_stack();
    settings::set_string("ShowTags", "auto");
    open_ui_settings();
    assert_eq!(list("SHOW TAGS ICONS").1, ["2"]);
    clear_stack();
    assert_eq!(settings::get_string("ShowTags"), "auto");
    assert_eq!(ext::take_log(), Vec::<String>::new());
    system_data::with_system_vector(Vec::clear);
    reset("ShowTags");

    // a Batocera theme: Batocera's row, an unset value BEFORE NAME
    let system = nes(&env, true);
    assert!(system.get_theme().is_batocera());
    open_ui_settings();
    assert_eq!(
        list("SHOW TAGS ICONS"),
        (
            ["BEFORE NAME", "AFTER NAME", "NO"]
                .map(str::to_owned)
                .to_vec(),
            vec!["auto".to_owned()]
        )
    );
    clear_stack();
    assert_eq!(settings::get_string("ShowTags"), "");
    assert_eq!(ext::take_log(), Vec::<String>::new());
    cleanup();
}

#[test]
fn lists_follow_the_rows_and_the_per_system_overrides_win() {
    let env = Env::new();
    start();
    let s = nes(&env, false);
    let finished = crate::app::file_tag::get_display_icons("FINISHED")[0];

    // Batocera's defaults: no folders, ES's names with a RetroPie theme
    assert_eq!(shown(&s), ["Alpha", "Beta", "c", "d"]);

    // SHOW FAVORITES ON TOP
    open_ui_settings();
    flip("SHOW FAVORITES ON TOP");
    clear_stack();
    assert_eq!(shown(&s), ["Beta", "Alpha", "c", "d"]);
    // VIEW CUSTOMIZATION's NO for the system wins (game -> system ->
    // global)
    system_conf::set("nes.FavoritesFirst", "0");
    assert_eq!(shown(&s), ["Alpha", "Beta", "c", "d"]);
    system_conf::set("nes.FavoritesFirst", "");

    // SHOW FOLDERS ALWAYS, folders first (Batocera's default), then not
    open_ui_settings();
    step(&env, "SHOW FOLDERS", 2); // never -> always
    clear_stack();
    assert_eq!(shown(&s), ["Beta", "sub", "Alpha"]);
    open_ui_settings();
    flip("SHOW FAVORITES ON TOP");
    clear_stack();
    assert_eq!(shown(&s), ["sub", "Alpha", "Beta"]);
    open_ui_settings();
    flip("SHOW FOLDERS FIRST");
    clear_stack();
    assert_eq!(shown(&s), ["Alpha", "Beta", "sub"]);
    // the system's NEVER wins over the global ALWAYS
    system_conf::set("nes.FolderViewMode", "never");
    assert_eq!(shown(&s), ["Alpha", "Beta", "c", "d"]);
    system_conf::set("nes.FolderViewMode", "");

    // SHOW '..' PARENT FOLDER, and the system's override
    assert!(s.get_show_parent_folder());
    open_ui_settings();
    flip("SHOW '..' PARENT FOLDER");
    clear_stack();
    assert!(!s.get_show_parent_folder());
    system_conf::set("nes.ShowParentFolder", "1");
    assert!(s.get_show_parent_folder());
    system_conf::set("nes.ShowParentFolder", "");

    // SHOW FILENAMES INSTEAD, and the system's override
    open_ui_settings();
    flip("SHOW FILENAMES INSTEAD");
    clear_stack();
    assert_eq!(shown(&s), ["a", "b", "sub"]);
    system_conf::set("nes.ShowFilenames", "0");
    assert_eq!(shown(&s), ["Alpha", "Beta", "sub"]);
    system_conf::set("nes.ShowFilenames", "");
    open_ui_settings();
    flip("SHOW FILENAMES INSTEAD");
    clear_stack();

    // SHOW REGION FLAG before the name; the system's NO wins
    open_ui_settings();
    step(&env, "SHOW REGION FLAG", 1); // NO -> BEFORE NAME
    clear_stack();
    let f = GameNameFormatter::for_list(&s, s.get_root_folder()).expect("a flag to draw");
    let alpha = s
        .get_root_folder()
        .get_children_list_to_display()
        .iter()
        .find(|g| g.get_name() == "Alpha")
        .cloned()
        .unwrap();
    let name = f.get_display_name(&alpha);
    assert_eq!(name.text, " Alpha");
    assert_eq!(name.flag.map(|f| f.place), Some(FlagPlace::Before));
    system_conf::set("nes.ShowFlags", "0");
    assert!(GameNameFormatter::for_list(&s, s.get_root_folder()).is_none());
    system_conf::set("nes.ShowFlags", "");
    open_ui_settings();
    step(&env, "SHOW REGION FLAG", 2); // BEFORE NAME -> NO
    clear_stack();
    assert!(GameNameFormatter::for_list(&s, s.get_root_folder()).is_none());

    // SHOW TAGS ICONS before the name; the system's NO wins
    open_ui_settings();
    step(&env, "SHOW TAGS ICONS", 1); // NO -> BEFORE NAME
    clear_stack();
    assert_eq!(
        shown(&s),
        [format!("{finished} Alpha"), "Beta".into(), "sub".into()]
    );
    system_conf::set("nes.ShowTags", "2");
    assert_eq!(shown(&s), ["Alpha", "Beta", "sub"]);
    system_conf::set("nes.ShowTags", "");

    // the save state icon is drawn only for games with one: the row turns
    // the decoration on, names unchanged here
    open_ui_settings();
    step(&env, "SHOW TAGS ICONS", 2); // BEFORE NAME -> NO
    flip("SHOW SAVESTATE ICON");
    clear_stack();
    assert!(GameNameFormatter::for_list(&s, s.get_root_folder()).is_some());
    system_conf::set("nes.ShowSaveStates", "0");
    assert!(GameNameFormatter::for_list(&s, s.get_root_folder()).is_none());

    cleanup();
}
