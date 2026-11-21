//! Tests of the option menus: rows generated from a catalog, values,
//! inherited values, submenus, the emulator choice and the modes.

use super::super::gui_settings::test_util::*;
use super::*;
use crate::app::collection_system_manager;
use crate::core::backend::keycodes::SDLK_UP as KEY_UP;
use crate::core::components::i_list::IListComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::settings;

/// The systems of the tests: `snes` with two emulators (`libretro`:
/// `snes9x` by default and `bsnes_hd`; `mister`: `SNES`), `nes` without
/// emulators, each with one game.
const SYSTEMS: &str = "<systemList>\
<system><name>snes</name><fullname>Super Nintendo</fullname><path>ROMS/snes</path>\
<extension>.sfc</extension><command>emu %ROM%</command><emulators>\
<emulator name=\"libretro\"><cores><core default=\"true\">snes9x</core><core>bsnes_hd</core></cores></emulator>\
<emulator name=\"mister\"><cores><core>SNES</core></cores></emulator>\
</emulators></system>\
<system><name>nes</name><fullname>Nintendo</fullname><path>ROMS/nes</path>\
<extension>.nes</extension><command>emu %ROM%</command></system>\
</systemList>";

/// The catalog of the tests.
pub(crate) const FEATURES: &str = "<features>\
<sharedFeatures>\
<feature name=\"SMOOTH\" value=\"retroarch.video_smooth\" group=\"VIDEO\">\
<choice name=\"ON\" value=\"true\"/><choice name=\"OFF\" value=\"false\"/></feature>\
</sharedFeatures>\
<globalFeatures features=\"retroarch.video_smooth\">\
<feature name=\"URL\" value=\"ai_url\" preset=\"input\"/>\
</globalFeatures>\
<emulator name=\"libretro\" features=\"retroarch.video_smooth, autocontrollers\"><cores><core name=\"snes9x\">\
<feature name=\"RATIO\" value=\"ratio\" description=\"Aspect\">\
<choice name=\"4/3\" value=\"4/3\"/><choice name=\"16/9\" value=\"16/9\"/></feature>\
<feature name=\"REWIND\" value=\"rewind\" preset=\"switch\"/>\
<feature name=\"VOLUME\" value=\"volume\" preset=\"slider\" preset-parameters=\"0 100 10 50 %\"/>\
<feature name=\"FRAMES\" value=\"frames\" preset=\"sliderauto\" preset-parameters=\"0 4 1\"/>\
<feature name=\"HIDDEN\" value=\"hidden\" preset=\"hidden\"/>\
<feature name=\"TURBO\" value=\"turbo\" submenu=\"INPUT\"><choice name=\"FAST\" value=\"fast\"/></feature>\
<feature name=\"AUTOFIRE\" value=\"autofire\" submenu=\"INPUT\" preset=\"switchauto\"/>\
<feature name=\"NEEDS\" value=\"needs\" requires=\"snes.caps\"><choice name=\"A\" value=\"a\"/></feature>\
</core></cores></emulator>\
<emulator name=\"mister\"><systems>\
<system name=\"snes\">\
<feature name=\"ASPECT\" value=\"mister.Aspect ratio\">\
<choice name=\"ORIGINAL\" value=\"Original\"/><choice name=\"FULL\" value=\"Full Screen\"/></feature>\
<feature name=\"CMD\" value=\"cmdopt\"><choice name=\"X\" value=\"x\"/></feature>\
</system>\
<system name=\"nes\">\
<feature name=\"PALETTE\" value=\"mister.Palette\"><choice name=\"SMOOTH\" value=\"Smooth\"/></feature>\
</system>\
</systems></emulator>\
</features>";

/// Loads [`SYSTEMS`] (and the catalog when `features`) in `env`'s home.
pub(crate) fn load(env: &Env, features: bool) -> (SystemDataRef, SystemDataRef) {
    let home = env.home.path().to_str().unwrap().to_owned();
    let roms = format!("{home}/roms");
    for (dir, file) in [("snes", "game.sfc"), ("nes", "game.nes")] {
        std::fs::create_dir_all(format!("{roms}/{dir}")).unwrap();
        std::fs::write(format!("{roms}/{dir}/{file}"), "").unwrap();
    }
    let es = format!("{home}/.emulationstation");
    std::fs::write(
        format!("{es}/es_systems.cfg"),
        SYSTEMS.replace("ROMS", &roms),
    )
    .unwrap();
    if features {
        std::fs::write(format!("{es}/es_features.cfg"), FEATURES).unwrap();
    }
    for (k, v) in [
        ("ThreadedLoading", false),
        ("ParseGamelistOnly", false),
        ("IgnoreGamelist", true),
        ("HiddenSystemsShowGames", true),
        ("LoadEmptySystems", false),
    ] {
        settings::set_bool(k, v);
    }
    for k in [
        "CollectionSystemsAuto",
        "CollectionSystemsCustom",
        "HiddenSystems",
    ] {
        settings::set_string(k, "");
    }
    settings::set_string("SaveGamelistsMode", "never");
    custom_features::invalidate();
    collection_system_manager::ensure_init_for_tests();
    assert!(SystemData::load_config(false));
    let find = |name: &str| {
        system_data::system_vector()
            .into_iter()
            .find(|s| s.get_name() == name)
            .unwrap()
    };
    (find("snes"), find("nes"))
}

/// Unloads the systems. (The collection manager stays: its `deinit`
/// needs the view controller; it is thread-local, gone with the test's
/// thread.)
pub(crate) fn unload() {
    clear_stack();
    SystemData::delete_systems();
    custom_features::invalidate();
}

/// The label of each row (a text or a label with a description).
pub(crate) fn row_labels(menu: &Rc<RefCell<MenuComponent>>) -> Vec<String> {
    let menu = menu.borrow();
    let list = menu.list().borrow();
    (0..list.size() as usize)
        .map(|i| {
            let c = list.ilist().entries[i].data.elements[0].component.clone();
            let c = c.borrow();
            if let Some(t) = c.as_any().downcast_ref::<TextComponent>() {
                t.text().to_owned()
            } else if let Some(m) = c.as_any().downcast_ref::<MultiLineMenuEntry>() {
                m.get_text().to_owned()
            } else {
                String::new()
            }
        })
        .collect()
}

/// The description of row `i`.
fn description(menu: &Rc<RefCell<MenuComponent>>, i: usize) -> String {
    let menu = menu.borrow();
    let list = menu.list().borrow();
    let c = list.ilist().entries[i].data.elements[0].component.clone();
    let c = c.borrow();
    c.as_any()
        .downcast_ref::<MultiLineMenuEntry>()
        .map(|m| m.get_description().to_owned())
        .unwrap_or_default()
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

/// The menu of the top GUI, a [`GuiSystemOptions`].
fn top_menu() -> Rc<RefCell<MenuComponent>> {
    with_top(|g: &GuiSystemOptions| g.settings().menu().clone())
}

#[test]
fn system_options_from_the_catalog() {
    let env = Env::new();
    let (snes, nes) = load(&env, true);
    system_conf::set("global.ratio", "16/9");

    assert!(has_options(&snes));
    // no emulators, no option outside MiSTer mode
    assert!(!has_options(&nes));
    assert_eq!(systems_with_options().len(), 1);

    window::push_gui(gui_component::make(GuiSystemOptions::for_system(
        &snes, false,
    )));
    window::flush_deferred();
    let menu = top_menu();
    assert_eq!(menu.borrow().title().borrow().text(), "SUPER NINTENDO");
    // the group headers are hidden with ES's menu theme; HIDDEN is not
    // shown, NEEDS is not available, AUTOFIRE is in the INPUT submenu
    assert_eq!(
        row_labels(&menu),
        [
            "EMULATOR",
            "SMOOTH",
            "RATIO",
            "REWIND",
            "VOLUME",
            "FRAMES",
            "INPUT",
            "AUTOCONFIGURE CONTROLLERS",
        ]
    );
    assert_eq!(
        options::<String>(&menu, 0),
        (
            strings(&[
                "AUTO",
                "libretro: snes9x",
                "libretro: bsnes hd",
                "mister: SNES"
            ]),
            strings(&[""])
        )
    );
    assert_eq!(
        options::<String>(&menu, 2),
        (strings(&["AUTO", "4/3", "16/9"]), strings(&[""]))
    );
    // the inherited value under the description
    assert_eq!(description(&menu, 2), "Aspect\nCurrent setting : 16/9");
    assert_eq!(
        options::<String>(&menu, 5),
        (strings(&["AUTO", "0", "1", "2", "3", "4"]), strings(&[""]))
    );
    assert_eq!(
        options::<String>(&menu, 7),
        (strings(&["AUTO", "ON", "OFF"]), strings(&[""]))
    );

    // RATIO 4/3, REWIND on, the slider left alone
    go_to_row(&env, 2);
    env.press(KEY_RIGHT);
    env.press(KEY_DOWN);
    env.press(KEY_A);
    env.press(KEY_B);
    assert_eq!(window::get_gui_stack_size(), 1);
    assert_eq!(system_conf::get("snes.ratio"), "4/3");
    assert_eq!(system_conf::get("snes.rewind"), "1");
    // Batocera bug fixed: an untouched slider is not stored
    assert_eq!(system_conf::get("snes.volume"), "");
    assert_eq!(system_conf::get("snes.retroarch.video_smooth"), "");
    assert_eq!(system_conf::get("snes.frames"), "");
    assert!(env.settings_file().contains("snes.ratio"));
    unload();
}

#[test]
fn submenu_and_its_description() {
    let env = Env::new();
    let (snes, _) = load(&env, true);
    system_conf::set("snes.autofire", "1");
    window::push_gui(gui_component::make(GuiSystemOptions::for_system(
        &snes, false,
    )));
    window::flush_deferred();
    assert_eq!(description(&top_menu(), 6), "AUTOFIRE : ON");
    go_to_row(&env, 6);
    env.press(KEY_A);
    assert!(top_is::<GuiSettings>());
    with_top(|s: &GuiSettings| {
        assert_eq!(s.menu().borrow().title().borrow().text(), "INPUT");
        assert_eq!(row_labels(s.menu()), ["TURBO", "AUTOFIRE"]);
        assert_eq!(
            options::<String>(s.menu(), 1),
            (strings(&["AUTO", "ON", "OFF"]), strings(&["1"]))
        );
    });
    // TURBO fast, AUTOFIRE off
    env.press(KEY_RIGHT);
    env.press(KEY_DOWN);
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    window::flush_deferred();
    assert_eq!(system_conf::get("snes.turbo"), "fast");
    assert_eq!(system_conf::get("snes.autofire"), "0");
    assert_eq!(description(&top_menu(), 6), "TURBO : FAST\nAUTOFIRE : OFF");
    unload();
}

#[test]
fn choosing_an_emulator_rebuilds_the_menu() {
    let env = Env::new();
    let (snes, _) = load(&env, true);
    window::push_gui(gui_component::make(GuiSystemOptions::for_system(
        &snes, false,
    )));
    window::flush_deferred();
    // RATIO 4/3 (saved when the emulator changes), then the emulator
    go_to_row(&env, 2);
    env.press(KEY_RIGHT);
    env.press(KEY_UP);
    env.press(KEY_UP);
    env.press(KEY_RIGHT);
    assert_eq!(system_conf::get("snes.ratio"), "4/3");
    assert_eq!(system_conf::get("snes.emulator"), "libretro");
    assert_eq!(system_conf::get("snes.core"), "snes9x");
    env.press(KEY_RIGHT);
    assert_eq!(system_conf::get("snes.core"), "bsnes_hd");
    // bsnes_hd has the emulator's options only
    assert_eq!(
        row_labels(&top_menu()),
        ["EMULATOR", "SMOOTH", "AUTOCONFIGURE CONTROLLERS"]
    );
    assert_eq!(
        options::<String>(&top_menu(), 0).1,
        strings(&["libretro/bsnes_hd"])
    );
    // back to AUTO: the keys are removed
    env.press(KEY_LEFT);
    env.press(KEY_LEFT);
    assert_eq!(system_conf::get("snes.emulator"), "");
    assert_eq!(system_conf::get("snes.core"), "");
    assert_eq!(row_labels(&top_menu()).len(), 8);
    env.press(KEY_B);
    unload();
}

#[test]
fn mister_mode_shows_the_cores_and_mgl_options() {
    let env = Env::new();
    let (snes, nes) = load(&env, true);
    system_conf::set("snes.emulator", "mister");
    system_conf::set("snes.core", "SNES");
    let gui = GuiSystemOptions::for_system(&snes, true);
    let menu = gui.settings().menu().clone();
    // no RetroArch or command option, no controller autoconfiguration
    assert_eq!(row_labels(&menu), ["CORE", "ASPECT"]);
    assert_eq!(
        options::<String>(&menu, 0),
        (
            strings(&["AUTO", "snes9x", "bsnes_hd", "SNES"]),
            strings(&["mister/SNES"])
        )
    );
    // a system without emulators: the catalog's "mister" emulator
    let gui = GuiSystemOptions::for_system(&nes, true);
    assert_eq!(row_labels(gui.settings().menu()), ["PALETTE"]);
    // ... and nothing in emulator mode
    let gui = GuiSystemOptions::for_system(&nes, false);
    assert!(row_labels(gui.settings().menu()).is_empty());
    unload();
}

#[test]
fn game_options() {
    let env = Env::new();
    let (snes, _) = load(&env, true);
    system_conf::set("snes.ratio", "16/9");
    let game = snes.get_root_folder().get_children()[0].clone();
    window::push_gui(gui_component::make(GuiSystemOptions::for_game(
        &game, false,
    )));
    window::flush_deferred();
    let menu = top_menu();
    assert_eq!(menu.borrow().title().borrow().text(), "GAME");
    assert_eq!(menu.borrow().subtitle().as_deref(), Some("Super Nintendo"));
    let labels = row_labels(&menu);
    assert_eq!(labels.first().map(String::as_str), Some("EMULATOR"));
    assert_eq!(
        labels.last().map(String::as_str),
        Some("LAUNCH THIS GAME AT STARTUP")
    );
    // the system's value is the one inherited
    assert_eq!(description(&menu, 2), "Aspect\nCurrent setting : 16/9");

    // RATIO 4/3 for the game, the game's own emulator
    go_to_row(&env, 2);
    env.press(KEY_RIGHT);
    env.press(KEY_UP);
    env.press(KEY_UP);
    env.press(KEY_LEFT);
    assert_eq!(system_conf::get("snes[\"game.sfc\"].ratio"), "4/3");
    assert_eq!(game.get_emulator(false), "mister");
    assert_eq!(game.get_core(false), "SNES");
    assert_eq!(system_conf::get("snes.emulator"), "");
    env.press(KEY_B);
    unload();
}

/// A catalog with Batocera's legacy flags only (no shared feature
/// standing for them).
const LEGACY_FEATURES: &str = "<features>\
<emulator name=\"libretro\" features=\"ratio, videomode, smooth, rewind, autosave, shaders, \
videofilters, pixel_perfect, decoration, latency_reduction, colorization, fullboot, \
emulated_wiimotes, screen_layout, internal_resolution\"/>\
</features>";

/// Batocera's rows of the legacy `features` flags, in its order, before
/// the catalog's features; SHADER SET, VIDEO FILTER and DECORATIONS only
/// with something installed; the values under the system's (or game's)
/// name.
#[test]
fn legacy_feature_rows() {
    let env = Env::new();
    let (snes, _) = load(&env, false);
    let es = format!("{}/.emulationstation", env.home.path().to_str().unwrap());
    std::fs::write(format!("{es}/es_features.cfg"), LEGACY_FEATURES).unwrap();
    custom_features::invalidate();
    crate::app::api_system::runner::reset();
    system_conf::set("snes.internalresolution", "4");

    window::push_gui(gui_component::make(GuiSystemOptions::for_system(
        &snes, false,
    )));
    window::flush_deferred();
    let menu = top_menu();
    assert_eq!(
        row_labels(&menu),
        [
            "EMULATOR",
            "GAME ASPECT RATIO",
            "VIDEO MODE",
            "SMOOTH GAMES (BILINEAR FILTERING)",
            "REWIND",
            "AUTO SAVE/LOAD ON GAME LAUNCH",
            "INTEGER SCALING (PIXEL PERFECT)",
            "LATENCY REDUCTION",
            "COLORIZATION",
            "FULL BOOT",
            "EMULATED WIIMOTES",
            "CHANGE SCREEN LAYOUT",
            "INTERNAL RESOLUTION",
        ]
    );
    assert_eq!(
        description(&menu, 5),
        "Load latest save state on game launch and save state when exiting game."
    );
    let (names, _) = options::<String>(&menu, 8);
    assert_eq!(names.len(), 128);
    assert_eq!(names[..3], strings(&["AUTO", "NONE", "GB - DMG"]));
    assert_eq!(names[127], "TWB76 - Yellow Banana");
    assert_eq!(
        options::<String>(&menu, 11),
        (
            strings(&["AUTO", "LARGE SCREEN", "SIDE BY SIDE"]),
            strings(&["auto"])
        )
    );
    assert_eq!(
        options::<String>(&menu, 12).1,
        strings(&["4"]),
        "the stored value is selected"
    );

    // SMOOTH GAMES on, COLORIZATION NONE: saved under the system's name
    go_to_row(&env, 3);
    env.press(KEY_RIGHT);
    for _ in 0..5 {
        env.press(KEY_DOWN);
    }
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(system_conf::get("snes.smooth"), "1");
    assert_eq!(system_conf::get("snes-renderer.colorization"), "none");
    // (AUTO is not stored)
    assert_eq!(system_conf::get("snes.rewind"), "");
    unload();
}

/// Without the flags (Batocera 43.1's catalog gives these options as
/// shared features), no legacy row; AUTO SAVE/LOAD is left to a catalog
/// feature of that name.
#[test]
fn legacy_rows_need_their_flags() {
    let env = Env::new();
    let (snes, _) = load(&env, false);
    let es = format!("{}/.emulationstation", env.home.path().to_str().unwrap());
    std::fs::write(
        format!("{es}/es_features.cfg"),
        "<features><emulator name=\"libretro\" features=\"autosave, rewind\">\
         <feature name=\"AUTOSAVE\" value=\"autosave\" preset=\"switch\"/>\
         </emulator></features>",
    )
    .unwrap();
    custom_features::invalidate();

    window::push_gui(gui_component::make(GuiSystemOptions::for_system(
        &snes, false,
    )));
    window::flush_deferred();
    assert_eq!(row_labels(&top_menu()), ["EMULATOR", "REWIND", "AUTOSAVE"]);
    unload();
}

#[test]
fn global_options_and_per_system_list() {
    let env = Env::new();
    let (_snes, _) = load(&env, true);
    system_conf::set("global.ai_url", "http://x");
    let mut s = GuiSettings::new("GAME SETTINGS");
    add_game_settings_options(&mut s);
    assert_eq!(
        row_labels(s.menu()),
        [
            "SMOOTH",
            "URL",
            "AUTOCONFIGURE CONTROLLERS",
            "PER SYSTEM ADVANCED CONFIGURATION",
        ]
    );
    assert!(switch_state(s.menu(), 2));
    window::push_gui(gui_component::make(s));
    window::flush_deferred();
    // SMOOTH on, controllers off
    env.press(KEY_RIGHT);
    go_to_row(&env, 2);
    env.press(KEY_A);
    env.press(KEY_DOWN);
    env.press(KEY_A);
    // the values are saved before the list opens
    assert_eq!(system_conf::get("global.retroarch.video_smooth"), "true");
    assert_eq!(system_conf::get("global.disableautocontrollers"), "1");
    with_top(|s: &GuiSettings| {
        assert_eq!(
            s.menu().borrow().title().borrow().text(),
            "PER SYSTEM ADVANCED CONFIGURATION"
        );
        assert_eq!(row_labels(s.menu()), ["Super Nintendo"]);
    });
    env.press(KEY_A);
    assert!(top_is::<GuiSystemOptions>());

    // MiSTer mode: neither RetroArch nor command options
    let mut s = GuiSettings::new("GAME SETTINGS");
    add_global_options(&mut s, true);
    assert!(row_labels(s.menu()).is_empty());
    unload();
}

#[test]
fn without_catalog_only_the_emulator_choice() {
    let env = Env::new();
    let (snes, nes) = load(&env, false);
    assert!(has_options(&snes));
    assert!(!has_options(&nes));
    let gui = GuiSystemOptions::for_system(&snes, false);
    assert_eq!(row_labels(gui.settings().menu()), ["EMULATOR"]);
    let mut s = GuiSettings::new("GAME SETTINGS");
    add_global_options(&mut s, false);
    assert!(row_labels(s.menu()).is_empty());
    unload();
}

/// Batocera's feature catalog of [`feature_labels_are_translated`].
const FEATURES_PO: &str = r#"msgid ""
msgstr ""
"Plural-Forms: nplurals=2; plural=(n > 1);\n"

msgctxt "game_options"
msgid "SMOOTH"
msgstr "LISSAGE"

msgctxt "game_options"
msgid "RATIO"
msgstr "RAPPORT"

msgctxt "game_options"
msgid "Aspect"
msgstr "Format"

msgctxt "game_options"
msgid "16/9"
msgstr "16:9"

msgctxt "game_options"
msgid "INPUT"
msgstr "ENTRÉES"

msgctxt "game_options"
msgid "TURBO"
msgstr "RAPIDE"
"#;

#[test]
fn feature_labels_are_translated() {
    let env = Env::new();
    let (snes, _) = load(&env, true);
    system_conf::set("global.ratio", "16/9");
    system_conf::set("snes.turbo", "fast");
    let dir = env
        .home
        .path()
        .join(".emulationstation/resources/locale/xd");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(crate::core::locale::FEATURES_CATALOG_FILE),
        FEATURES_PO,
    )
    .unwrap();
    let ui: &'static crate::core::locale::Catalog =
        Box::leak(Box::new(crate::core::locale::Catalog::parse(
            "xd_XD",
            "msgid \"\"\nmsgstr \"\"\n\nmsgid \"Current setting\"\nmsgstr \"Réglage actuel\"\n",
        )));
    crate::core::locale::set_catalog(Some(ui));

    window::push_gui(gui_component::make(GuiSystemOptions::for_system(
        &snes, false,
    )));
    window::flush_deferred();
    let menu = top_menu();
    // Batocera's pgettext("game_options", ...) of names, submenus,
    // descriptions and choices
    assert_eq!(
        row_labels(&menu),
        [
            "EMULATOR",
            "LISSAGE",
            "RAPPORT",
            "REWIND",
            "VOLUME",
            "FRAMES",
            "ENTRÉES",
            "AUTOCONFIGURE CONTROLLERS",
        ]
    );
    assert_eq!(
        options::<String>(&menu, 2),
        (strings(&["AUTO", "4/3", "16:9"]), strings(&[""]))
    );
    assert_eq!(description(&menu, 2), "Format\nRéglage actuel : 16:9");
    assert_eq!(description(&menu, 6), "RAPIDE : FAST");
    go_to_row(&env, 6);
    env.press(KEY_A);
    with_top(|s: &GuiSettings| {
        assert_eq!(s.menu().borrow().title().borrow().text(), "ENTRÉES");
        assert_eq!(row_labels(s.menu()), ["RAPIDE", "AUTOFIRE"]);
    });

    crate::core::locale::set_catalog(None);
    unload();
}

/// L2: on a Batocera installation, a `videomodes` option offers
/// `batocera-resolution`'s modes, listed while the menu is open; the
/// stored mode stays offered.
#[test]
fn video_modes_of_a_batocera_installation() {
    use crate::app::api_system::runner;
    let env = Env::new();
    let home = env.home.path().to_str().unwrap().to_owned();
    let catalog = FEATURES.replace(
        "<feature name=\"REWIND\"",
        "<feature name=\"VMODE\" value=\"vmode\" preset=\"videomodes\">\
         <choice name=\"CATALOG\" value=\"catalog\"/></feature><feature name=\"REWIND\"",
    );
    // (a Batocera installation reads its configuration folder)
    for dir in [".emulationstation", "configs/emulationstation"] {
        std::fs::create_dir_all(format!("{home}/{dir}")).unwrap();
        std::fs::write(format!("{home}/{dir}/es_features.cfg"), &catalog).unwrap();
    }
    let (snes, _) = load(&env, false);
    assert!(has_options(&snes));
    let open = || {
        window::push_gui(gui_component::make(GuiSystemOptions::for_system(
            &snes, false,
        )));
        window::flush_deferred();
        let menu = top_menu();
        let row = row_labels(&menu)
            .iter()
            .position(|l| l == "VMODE")
            .unwrap_or_else(|| panic!("{:?}", row_labels(&menu)));
        (menu, row)
    };
    let run_posted = || {
        while let Some(mut posted) = window::take_posted() {
            window::process_posted_functions(&mut posted);
        }
    };

    // elsewhere: the catalog's choices
    let (menu, row) = open();
    assert_eq!(
        options::<String>(&menu, row).0,
        strings(&["AUTO", "CATALOG"])
    );
    clear_stack();

    runner::reset();
    runner::set_output(
        "batocera-resolution listModes",
        &["1280x720.60:1280x720 60Hz", "640x480.60:640x480 60Hz"],
        0,
    );
    crate::core::installation::set_batocera_for_test(true);
    system_conf::set("snes.vmode", "old");
    let (menu, row) = open();
    assert_eq!(options::<String>(&menu, row).0, strings(&["AUTO", "old"]));
    run_posted();
    assert_eq!(
        options::<String>(&menu, row),
        (
            strings(&["AUTO", "1280x720 60Hz", "640x480 60Hz", "old"]),
            strings(&["old"])
        )
    );
    crate::core::installation::set_batocera_for_test(false);
    system_conf::set("snes.vmode", "");
    runner::reset();
    unload();
}
