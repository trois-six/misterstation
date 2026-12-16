//! Tests of the emulator settings menus.

use super::super::gui_settings::test_util::*;
use super::super::gui_system_options::tests::{load, row_labels, unload};
use super::*;

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

/// The menu of the top GUI, a [`GuiSystemEmulatorSettings`].
fn top_menu() -> Rc<RefCell<crate::core::components::menu_component::MenuComponent>> {
    with_top(|g: &GuiSystemEmulatorSettings| g.settings().menu().clone())
}

#[test]
fn systems_with_a_choice() {
    let env = Env::new();
    let (snes, _) = load(&env, false);
    let systems = systems_with_choice();
    assert_eq!(systems.len(), 1);
    assert!(Rc::ptr_eq(&systems[0], &snes));
    let s = build_emulator_settings(&systems);
    assert_eq!(
        s.menu().borrow().title().borrow().text(),
        "EMULATOR SETTINGS"
    );
    assert_eq!(row_labels(s.menu()), ["Super Nintendo"]);
    window::push_gui(gui_component::make(s));
    window::flush_deferred();
    env.press(KEY_A);
    assert!(top_is::<GuiSystemEmulatorSettings>());
    unload();
}

#[test]
fn emulator_then_core() {
    let env = Env::new();
    let (snes, _) = load(&env, false);
    window::push_gui(gui_component::make(GuiSystemEmulatorSettings::new(
        &snes, false,
    )));
    window::flush_deferred();
    let menu = top_menu();
    assert_eq!(menu.borrow().title().borrow().text(), "SUPER NINTENDO");
    assert_eq!(row_labels(&menu), ["EMULATOR", "CORE"]);
    assert_eq!(
        options::<String>(&menu, 0),
        (strings(&["AUTO", "libretro", "mister"]), strings(&[""]))
    );
    // AUTO: no core to choose
    assert_eq!(options::<String>(&menu, 1).0, strings(&["AUTO"]));

    // libretro: its cores
    env.press(KEY_RIGHT);
    let menu = top_menu();
    assert_eq!(
        options::<String>(&menu, 1),
        (strings(&["AUTO", "snes9x", "bsnes_hd"]), strings(&[""]))
    );
    // nothing is stored before the menu closes
    assert_eq!(system_conf::get("snes.emulator"), "");
    env.press(KEY_DOWN);
    env.press(KEY_RIGHT);
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(system_conf::get("snes.emulator"), "libretro");
    assert_eq!(system_conf::get("snes.core"), "bsnes_hd");
    assert_eq!(snes.get_core(true), "bsnes_hd");

    // reopened: the stored choice is selected
    let gui = GuiSystemEmulatorSettings::new(&snes, false);
    let menu = gui.settings().menu().clone();
    assert_eq!(options::<String>(&menu, 0).1, strings(&["libretro"]));
    assert_eq!(options::<String>(&menu, 1).1, strings(&["bsnes_hd"]));
    drop(gui);
    unload();
}

#[test]
fn mister_mode_offers_the_cores() {
    let env = Env::new();
    let (snes, _) = load(&env, false);
    window::push_gui(gui_component::make(GuiSystemEmulatorSettings::new(
        &snes, true,
    )));
    window::flush_deferred();
    let menu = top_menu();
    assert_eq!(row_labels(&menu), ["CORE"]);
    assert_eq!(
        options::<String>(&menu, 0),
        (
            strings(&["AUTO", "snes9x", "bsnes_hd", "SNES"]),
            strings(&[""])
        )
    );
    env.press(KEY_LEFT);
    env.press(KEY_B);
    assert_eq!(system_conf::get("snes.emulator"), "mister");
    assert_eq!(system_conf::get("snes.core"), "SNES");
    unload();
}

/// Loads a MiSTer `nes` system (with one game) in `env`'s home, its cores
/// looked for under `fat`, in MiSTer mode.
fn load_mister(env: &Env, fat: &std::path::Path) -> SystemDataRef {
    use crate::app::collection_system_manager;
    use crate::core::settings;
    let home = env.home.path().to_str().unwrap().to_owned();
    let roms = format!("{home}/roms/nes");
    std::fs::create_dir_all(&roms).unwrap();
    std::fs::write(format!("{roms}/game.nes"), "").unwrap();
    std::fs::write(
        format!("{home}/.emulationstation/es_systems.cfg"),
        format!(
            "<systemList><system><name>nes</name><fullname>Nintendo</fullname>\
             <path>{roms}</path><extension>.nes</extension><command>mister</command>\
             <mister rbf=\"_Console/NES\" folder=\"NES\">\
             <slot ext=\".nes\" type=\"f\" index=\"1\" delay=\"2\"/>\
             </mister></system></systemList>"
        ),
    )
    .unwrap();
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
    crate::app::custom_features::invalidate();
    collection_system_manager::ensure_init_for_tests();
    assert!(SystemData::load_config(false));
    mister::framebuffer::set_test_is_mister(Some(true));
    set_storage_root_for_tests(Some(fat.to_path_buf()));
    system_data::system_vector()
        .into_iter()
        .find(|s| s.get_name() == "nes")
        .unwrap()
}

fn unload_mister() {
    mister::framebuffer::set_test_is_mister(None);
    set_storage_root_for_tests(None);
    unload();
}

fn touch(root: &std::path::Path, files: &[&str]) {
    for f in files {
        let p = root.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"").unwrap();
    }
}

#[test]
fn mister_mode_offers_the_installed_core_builds() {
    let env = Env::new();
    let fat = tempfile::tempdir().unwrap();
    touch(fat.path(), &["_Console/NES_20260823.rbf"]);
    let nes = load_mister(&env, fat.path());
    assert!(has_entries());
    // one build alone: nothing to choose in EMULATOR SETTINGS
    assert_eq!(core_variant_choices(&nes, "").len(), 2);

    touch(
        fat.path(),
        &[
            "_RA_Cores/Cores/NES.rbf",
            "_Unstable/NES_unstable_20261116_1071c5.rbf",
        ],
    );
    window::push_gui(gui_component::make(GuiSystemEmulatorSettings::new(
        &nes, true,
    )));
    window::flush_deferred();
    let menu = top_menu();
    assert_eq!(row_labels(&menu), ["CORE VERSION"]);
    assert_eq!(
        options::<String>(&menu, 0),
        (
            strings(&[
                "AUTO",
                "STANDARD",
                "RETROACHIEVEMENTS",
                "UNSTABLE 2026-11-16"
            ]),
            strings(&[""])
        )
    );
    env.press(KEY_RIGHT);
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(system_conf::get("nes.corevariant"), "ra");

    // a game's own choice wins; AUTO is its system's
    let game = nes.get_root_folder().get_children()[0].clone();
    assert_eq!(game.get_core_variant(true), "ra");
    game.set_core_variant("unstable");
    assert_eq!(game.get_core_variant(true), "unstable");
    game.set_core_variant("");
    assert_eq!(game.get_core_variant(false), "");

    // the build chosen is removed: shown as not installed
    std::fs::remove_file(fat.path().join("_RA_Cores/Cores/NES.rbf")).unwrap();
    let choices = core_variant_choices(&nes, "ra");
    assert_eq!(
        choices.last().unwrap(),
        &(
            "RETROACHIEVEMENTS (NOT INSTALLED)".to_owned(),
            "ra".to_owned()
        )
    );
    unload_mister();
}

#[test]
fn the_core_preference_comes_first_in_mister_mode() {
    let env = Env::new();
    let fat = tempfile::tempdir().unwrap();
    let nes = load_mister(&env, fat.path());
    let s = build_emulator_settings_with(&[nes], true);
    assert_eq!(row_labels(s.menu()), ["CORE PREFERENCE", "Nintendo"]);
    window::push_gui(gui_component::make(s));
    window::flush_deferred();
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(
        crate::core::settings::get_string(mister::core_variants::PREFERENCE_SETTING),
        "retroachievements"
    );
    unload_mister();
}
