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
