//! Tests of the SAVESTATE MANAGER.

use std::fs;

use super::*;
use crate::app::save_states::config::SaveStateConfig;
use crate::app::save_states::state::SLOT_NEW_GAME;
use crate::app::views::view_controller::test_util::{
    keyboard, load_systems, setup, unload_systems,
};
use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

/// A state of `config` in `slot`, dated `date`.
fn state(config: &Rc<SaveStateConfig>, slot: i32, date: i64, file: &str) -> Rc<SaveState> {
    let mut s = SaveState::pseudo(slot);
    s.config = Some(config.clone());
    s.file_name = file.to_owned();
    s.creation_date = date;
    Rc::new(s)
}

/// A libretro layout, for `core`.
fn libretro(core: &str, incremental: bool) -> Rc<SaveStateConfig> {
    let mut c = SaveStateConfig::mister("/s", core);
    c.emulator = "libretro".to_owned();
    c.last_slot = 0;
    c.incremental = incremental;
    Rc::new(c)
}

#[test]
fn items_are_sorted_and_labelled_like_batocera() {
    let _env = setup();
    let active = libretro("snes9x", false);
    let other = libretro("bsnes", false);
    let states = GameStates {
        states: vec![
            state(&active, 2, 200, "/s/a2"),
            state(&other, 1, 300, "/s/b1"),
            state(&active, 1, 100, "/s/a1"),
            state(&active, SLOT_AUTO, 50, "/s/auto"),
        ],
        supports_auto_save: true,
        supports_incremental: false,
        emulator: "libretro".to_owned(),
        core: "snes9x".to_owned(),
    };
    let items = build_items(&states, true, true);
    let labels: Vec<String> = items
        .iter()
        .map(|i| i.label.lines().next().unwrap().to_owned())
        .collect();
    // the auto save exists: no START NEW AUTO SAVE; the active
    // emulator's states first, by slot
    assert_eq!(
        labels,
        ["START NEW GAME", "AUTO SAVE", "SLOT 1", "SLOT 2", "SLOT 1"]
    );
    assert_eq!(items[0].state.slot, SLOT_NEW_GAME);
    // another core's state says which
    assert!(
        items[4].label.ends_with("\nlibretro: bsnes"),
        "{}",
        items[4].label
    );
    assert_eq!(items[2].label.lines().count(), 2);

    // no auto save yet
    let states = GameStates {
        states: vec![],
        ..states
    };
    let labels: Vec<String> = build_items(&states, true, true)
        .iter()
        .map(|i| i.label.clone())
        .collect();
    assert_eq!(labels, ["START NEW GAME", "START NEW AUTO SAVE"]);
    assert_eq!(build_items(&states, false, true).len(), 1);

    // incremental states: dates only, newest first
    let inc = libretro("snes9x", true);
    let states = GameStates {
        states: vec![state(&inc, 1, 100, "/s/1"), state(&inc, 2, 900, "/s/2")],
        supports_auto_save: false,
        supports_incremental: true,
        emulator: "libretro".to_owned(),
        core: "snes9x".to_owned(),
    };
    let items = build_items(&states, false, true);
    assert_eq!(items[1].state.slot, 2);
    assert!(!items[1].label.starts_with("SLOT"));
    // INCREMENTAL SAVESTATES off: slots
    let items = build_items(&states, false, false);
    assert_eq!(items[1].state.slot, 1);
    assert!(items[1].label.starts_with("SLOT 1\n"));
}

/// A key press through the window.
fn press(id: i32) {
    let cfg = keyboard();
    for value in [1, 0] {
        window::input(
            &cfg,
            Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, false),
        );
    }
}

const LEFT: i32 = 3;
const RIGHT: i32 = 4;
const A: i32 = 5;
const B: i32 = 6;
const X: i32 = 7;
const Y: i32 = 8;

#[test]
fn picker_moves_copies_deletes_and_launches() {
    let env = setup();
    save_states::reset();
    env.write("snes/Mario.nes", "");
    let home = crate::core::utils::file_system_util::get_home_path();
    fs::write(
        format!("{home}/.emulationstation/es_savestates.cfg"),
        r#"<savestates><emulator name="libretro" directory="{{system}}" file="{{romfilename}}.state{{slot}}"/></savestates>"#,
    )
    .unwrap();
    let saves = format!(
        "{}/saves/snes",
        crate::core::utils::file_system_util::get_parent(&home)
    );
    fs::create_dir_all(&saves).unwrap();
    fs::write(format!("{saves}/Mario.state1"), "1").unwrap();
    let systems = load_systems(
        &env,
        &[(
            "snes",
            "<emulators><emulator name=\"libretro\"/></emulators>",
        )],
    );
    let mario = systems[0].get_root_folder().get_children()[0].clone();
    crate::core::system_conf::set("global.incrementalsavestates", "0");

    let gui = gui_component::make(GuiSaveState::new(&mario));
    window::push_gui(gui.clone());
    window::update(16);
    let labels = |g: &GuiSaveState| -> Vec<String> {
        g.items()
            .iter()
            .map(|i| i.label.lines().next().unwrap().to_owned())
            .collect()
    };
    assert_eq!(labels(&gui.borrow()), ["START NEW GAME", "SLOT 1"]);
    assert_eq!(gui.borrow().cursor(), 0);
    // no delete or copy on START NEW GAME
    assert_eq!(gui.borrow_mut().get_help_prompts().len(), 2);
    press(Y);
    press(X);
    assert_eq!(labels(&gui.borrow()), ["START NEW GAME", "SLOT 1"]);

    press(LEFT);
    assert_eq!(gui.borrow().cursor(), 0, "no wrapping");
    press(RIGHT);
    assert_eq!(gui.borrow().cursor(), 1);
    assert_eq!(gui.borrow_mut().get_help_prompts().len(), 4);

    // X: copy to the next free slot
    press(X);
    assert_eq!(
        labels(&gui.borrow()),
        ["START NEW GAME", "SLOT 1", "SLOT 2"]
    );
    assert!(std::path::Path::new(&format!("{saves}/Mario.state2")).exists());

    // Y: delete after YES; the slots are renumbered from the first one
    // (0): slot 2 moves to slot 0
    press(Y);
    press(A); // the message box's YES
    window::update(16);
    assert_eq!(labels(&gui.borrow()), ["START NEW GAME", "SLOT 0"]);
    assert!(!std::path::Path::new(&format!("{saves}/Mario.state2")).exists());
    assert!(std::path::Path::new(&format!("{saves}/Mario.state")).exists());

    // A: launches from the slot and closes
    gui.borrow().model.borrow_mut().cursor = 1;
    press(A);
    assert_eq!(
        save_states::take_launched_for_tests(),
        [mario.get_path().to_owned()]
    );
    assert_eq!(save_states::pending_for_tests().unwrap().1.slot, 0);
    window::flush_deferred();
    assert!(window::peek_gui_id() != Some(gui.borrow().id()));

    // B closes
    let gui = gui_component::make(GuiSaveState::new(&mario));
    let id = gui.borrow().id();
    window::push_gui(gui);
    press(B);
    window::flush_deferred();
    assert!(window::peek_gui_id() != Some(id));

    crate::core::system_conf::set("global.incrementalsavestates", "");
    save_states::reset();
    unload_systems();
}

#[test]
fn picker_renders_in_the_lower_part_of_the_screen() {
    let env = setup();
    save_states::reset();
    env.write("snes/Mario.nes", "");
    let systems = load_systems(&env, &[("snes", "")]);
    let mario = systems[0].get_root_folder().get_children()[0].clone();
    let mut gui = GuiSaveState::new(&mario);
    let size = gui.get_size();
    assert_eq!(size.x, renderer::get_screen_width() as f32);
    assert_eq!(size.y, (renderer::get_screen_height() as f32 * 0.4).round());
    // Batocera's `animateTo`: sliding up from the bottom edge, fading in
    assert!(gui.is_opening());
    assert_eq!(gui.get_position().y, renderer::get_screen_height() as f32);
    assert_eq!(gui.get_opacity(), 0);
    // START NEW GAME only
    assert_eq!(gui.items().len(), 1);
    gui.update(16);
    gui.render(&Transform::IDENTITY);
    gui.update(400);
    assert!(!gui.is_opening());
    assert_eq!(
        gui.get_position().y,
        renderer::get_screen_height() as f32 - size.y
    );
    assert_eq!(gui.get_opacity(), 255);
    gui.render(&Transform::IDENTITY);
    save_states::reset();
    unload_systems();
}

/// A `batocera` menu theme: the `menuShader` shows under the picker's
/// frame, computed once. RetroPie themes: none.
#[test]
fn picker_blurs_under_its_frame_with_a_batocera_theme() {
    use crate::core::components::test_util as core_util;
    let env = setup();
    save_states::reset();
    env.write("snes/Mario.nes", "");
    let systems = load_systems(&env, &[("snes", "")]);
    let mario = systems[0].get_root_folder().get_children()[0].clone();
    let rec = core_util::Recorder::install(1280, 720);
    core_util::use_blur_menu_theme(true);
    let mut gui = GuiSaveState::new(&mario);
    gui.update(16);
    let first = core_util::draw_over_flat(&rec, &mut gui);
    let layers = core_util::menu_shader_layers(&first);
    assert_eq!(layers.len(), 1);
    let texture = layers[0].texture.clone().unwrap();
    let again = core_util::draw_over_flat(&rec, &mut gui);
    assert!(Rc::ptr_eq(
        &texture,
        core_util::menu_shader_layers(&again)[0]
            .texture
            .as_ref()
            .unwrap()
    ));
    core_util::use_blur_menu_theme(false);
    let mut gui = GuiSaveState::new(&mario);
    gui.update(16);
    let frame = core_util::draw_over_flat(&rec, &mut gui);
    assert!(core_util::menu_shader_layers(&frame).is_empty());
    save_states::reset();
    unload_systems();
}

/// A picker of Mario with two states (SLOT 1, SLOT 2) after START NEW
/// GAME, opened and at rest.
fn open_picker_with_states(
    env: &crate::app::views::view_controller::test_util::Env,
) -> (Rc<RefCell<GuiSaveState>>, FileDataRef) {
    save_states::reset();
    env.write("snes/Mario.nes", "");
    let home = crate::core::utils::file_system_util::get_home_path();
    fs::write(
        format!("{home}/.emulationstation/es_savestates.cfg"),
        r#"<savestates><emulator name="libretro" directory="{{system}}" file="{{romfilename}}.state{{slot}}"/></savestates>"#,
    )
    .unwrap();
    let saves = format!(
        "{}/saves/snes",
        crate::core::utils::file_system_util::get_parent(&home)
    );
    fs::create_dir_all(&saves).unwrap();
    fs::write(format!("{saves}/Mario.state1"), "1").unwrap();
    fs::write(format!("{saves}/Mario.state2"), "2").unwrap();
    let systems = load_systems(
        env,
        &[(
            "snes",
            "<emulators><emulator name=\"libretro\"/></emulators>",
        )],
    );
    let mario = systems[0].get_root_folder().get_children()[0].clone();
    crate::core::system_conf::set("global.incrementalsavestates", "0");
    let gui = gui_component::make(GuiSaveState::new(&mario));
    window::push_gui(gui.clone());
    for _ in 0..100 {
        if !gui.borrow().is_opening() {
            break;
        }
        window::update(16);
    }
    window::update(16);
    (gui, mario)
}

/// The screen point at the center of the tile showing entry `item`.
fn tile_center(gui: &Rc<RefCell<GuiSaveState>>, item: usize) -> (i32, i32) {
    let mut g = gui.borrow_mut();
    let trans = g.get_transform();
    let i = g
        .tiles
        .iter()
        .position(|t| t.item == Some(item))
        .expect("tile shown");
    let p = trans
        * Vec3::new(
            g.grid_pos.x + column_x(i, g.tile_size) + g.tile_size.x / 2.0,
            g.grid_pos.y + g.tile_size.y / 2.0,
            0.0,
        );
    (p.x as i32, p.y as i32)
}

#[test]
fn the_mouse_selects_launches_scrolls_and_closes_the_picker() {
    use crate::core::mouse::test_util as mouse;
    let env = setup();
    mouse::init();
    let (gui, mario) = open_picker_with_states(&env);
    assert_eq!(gui.borrow().items().len(), 3);
    assert_eq!(gui.borrow().cursor(), 0);

    // a click on another tile selects it, launches nothing
    let (x, y) = tile_center(&gui, 1);
    mouse::move_to(x, y);
    mouse::click(x, y);
    assert_eq!(gui.borrow().cursor(), 1);
    assert!(save_states::take_launched_for_tests().is_empty());

    // the wheel moves the cursor, a notch per state
    mouse::wheel(-1);
    assert_eq!(gui.borrow().cursor(), 2);
    mouse::wheel(1);
    assert_eq!(gui.borrow().cursor(), 1);

    // a click inside the panel but off the tiles keeps it open
    let id = gui.borrow().id();
    let (tx, ty) = {
        let mut g = gui.borrow_mut();
        let trans = g.get_transform() * g.background.get_transform();
        let p = trans * Vec3::new(4.0, 4.0, 0.0);
        (p.x as i32, p.y as i32)
    };
    mouse::move_to(tx, ty);
    mouse::click(tx, ty);
    assert_eq!(window::peek_gui_id(), Some(id));

    // a click on the selected tile launches from its state
    let (x, y) = tile_center(&gui, 1);
    mouse::move_to(x, y);
    mouse::click(x, y);
    assert_eq!(
        save_states::take_launched_for_tests(),
        [mario.get_path().to_owned()]
    );
    assert_eq!(save_states::pending_for_tests().unwrap().1.slot, 1);
    window::flush_deferred();
    assert!(window::peek_gui_id() != Some(id));

    // a click outside the panel closes it, without launching
    let gui = gui_component::make(GuiSaveState::new(&mario));
    let id = gui.borrow().id();
    window::push_gui(gui);
    mouse::move_to(2, 2);
    mouse::click(2, 2);
    window::flush_deferred();
    assert!(window::peek_gui_id() != Some(id));
    assert!(save_states::take_launched_for_tests().is_empty());

    mouse::deinit();
    crate::core::system_conf::set("global.incrementalsavestates", "");
    save_states::reset();
    unload_systems();
}
