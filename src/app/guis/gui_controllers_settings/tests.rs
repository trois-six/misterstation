//! Tests of CONTROLLER SETTINGS: the players' lists, their saving, the
//! Main_MiSTer mappings section and the OTHER SETTINGS rows.

use std::path::PathBuf;

use super::*;
use crate::app::guis::gui_settings::test_util::*;
use crate::app::guis::menu_stubs::MenuFlags;
use crate::core::backend::evdev::DeviceCaps;
use crate::core::backend::{Event, EventSource, JoystickId, JoystickInfo};
use crate::core::input_manager::mister_map;

const XBOX_GUID: &str = "030003f05e0400008e02000014010000";

/// An event source with `pads`, described like the evdev source does.
struct Pads(Vec<JoystickInfo>);

impl EventSource for Pads {
    fn poll_event(&mut self) -> Option<Event> {
        None
    }
    fn wait_event_timeout(&mut self, _timeout_ms: i32) -> Option<Event> {
        None
    }
    fn num_joysticks(&mut self) -> i32 {
        self.0.len() as i32
    }
    fn open_joystick(&mut self, device_index: i32) -> Option<JoystickInfo> {
        self.0.get(device_index as usize).cloned()
    }
    fn close_joystick(&mut self, _id: JoystickId) {}
    fn joystick_axis(&mut self, _id: JoystickId, _axis: i32) -> i16 {
        0
    }
    fn mod_state(&mut self) -> u16 {
        0
    }
    fn set_text_input(&mut self, _enabled: bool) {}
    fn joystick_device(&mut self, id: JoystickId) -> Option<(PathBuf, DeviceCaps)> {
        Some((
            PathBuf::from(format!("/dev/input/event{id}")),
            mister_map::xbox360_caps(),
        ))
    }
}

fn pad(instance_id: JoystickId, name: &str) -> JoystickInfo {
    JoystickInfo {
        instance_id,
        name: name.to_owned(),
        guid: XBOX_GUID.to_owned(),
        num_axes: 6,
        num_buttons: 11,
        num_hats: 1,
        vendor: 0x045e,
        product: 0x028e,
    }
}

/// `es_input.cfg` configuring both test pads (by GUID).
fn configured(env: &Env) {
    std::fs::write(
        env.home.path().join(".emulationstation/es_input.cfg"),
        format!(
            "<inputList><inputConfig type=\"joystick\" deviceName=\"Pad\" deviceGUID=\"{XBOX_GUID}\">\
             <input name=\"a\" type=\"button\" id=\"0\" value=\"1\" /></inputConfig></inputList>"
        ),
    )
    .unwrap();
}

fn description(device_id: i32, name: &str, path: &str) -> JoystickDescription {
    JoystickDescription {
        device_id,
        index: device_id,
        name: name.to_owned(),
        guid: "g".to_owned(),
        sort_path: path.to_owned(),
        path: path.to_owned(),
        is_wheel: false,
        configured: true,
    }
}

#[test]
fn player_lists_select_the_pad_the_settings_name() {
    let pads = vec![
        description(0, "Pad A", "/sys/a"),
        description(1, "Pad B", "/sys/b"),
    ];
    let names = |c: &[(String, Option<InputConfigInfo>, bool)]| {
        c.iter()
            .map(|(n, _, s)| format!("{n}{}", if *s { " *" } else { "" }))
            .collect::<Vec<_>>()
    };
    let mut taken = Vec::new();
    // by path
    let p1 = player_choices("x", "y", "/sys/b", &pads, &mut taken);
    assert_eq!(names(&p1), ["default", "#0 Pad A", "#1 Pad B *"]);
    assert_eq!(p1[2].1.as_ref().unwrap().path, "/sys/b");
    // by name and GUID; a pad already given is not selected again
    let p2 = player_choices("Pad B", "g", "", &pads, &mut taken);
    assert_eq!(names(&p2), ["default *", "#0 Pad A", "#1 Pad B"]);
    let p3 = player_choices("Pad A", "g", "", &pads, &mut taken);
    assert_eq!(names(&p3), ["default", "#0 Pad A *", "#1 Pad B"]);
    assert_eq!(taken, [1, 0]);
    // "DEFAULT": the default entry
    let p4 = player_choices("DEFAULT", "", "", &pads, &mut Vec::new());
    assert_eq!(names(&p4), ["default *", "#0 Pad A", "#1 Pad B"]);
}

#[test]
fn the_menu_lists_the_players_and_saves_the_assignment() {
    let env = Env::new();
    configured(&env);
    input_manager::init(Box::new(Pads(vec![pad(0, "Pad"), pad(1, "Pad")])));
    assert!(menu_stubs::controllers_settings().is_some());
    open();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let labels = labels(&menu);
    let p1 = labels.iter().position(|l| l == "P1'S CONTROLLER").unwrap();
    assert!(labels.contains(&"CONTROLLER MAPPING".to_owned()));
    assert!(labels.contains(&"SHOW CONTROLLER NOTIFICATIONS".to_owned()));
    // the guns' rows are in LIGHTGUNS
    assert!(labels.contains(&"LIGHTGUNS".to_owned()));
    assert!(!labels.contains(&"DRAW GUN CROSSHAIR".to_owned()));
    assert_eq!(labels[p1 + 7], "P8'S CONTROLLER");
    // outside MiSTer mode, no Main_MiSTer section and no Bluetooth entry
    assert!(!labels.contains(&"#0 PAD".to_owned()));
    assert!(!labels.contains(&"BLUETOOTH DEVICES".to_owned()));

    // nothing assigned: player 1 has the first pad, by path
    let (names, selected) = options::<Option<InputConfigInfo>>(&menu, p1);
    assert_eq!(names, ["default", "#0 Pad", "#1 Pad"]);
    assert_eq!(selected, [None]);

    // P1 takes the second pad
    go_to_row(&env, p1);
    env.press(KEY_LEFT);
    let (_, selected) = options::<Option<InputConfigInfo>>(&menu, p1);
    assert_eq!(
        selected[0].as_ref().map(|i| i.path.as_str()),
        Some("0001@030003f05e0400008e02000014010000")
    );
    env.press(KEY_B);
    assert_eq!(settings::get_string("INPUT P1NAME"), "Pad");
    assert_eq!(settings::get_string("INPUT P1GUID"), XBOX_GUID);
    assert_eq!(
        settings::get_string("INPUT P1PATH"),
        "0001@030003f05e0400008e02000014010000"
    );
    assert!(env.settings_file().contains("INPUT P1PATH"));
    // the players follow at once
    assert_eq!(
        input_manager::last_known_players_device_indexes()[0]
            .as_ref()
            .map(|p| p.index),
        Some(1)
    );
    // reopened: P1 shows the second pad, P2 the first
    open();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let (_, p1_selected) = options::<Option<InputConfigInfo>>(&menu, p1);
    assert_eq!(
        p1_selected[0].as_ref().unwrap().path,
        settings::get_string("INPUT P1PATH")
    );
    clear_stack();
    drop(input_manager::deinit());
}

#[test]
fn controller_mapping_detects_a_device_then_comes_back() {
    let env = Env::new();
    input_manager::init(Box::new(Pads(vec![])));
    open();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let row = labels(&menu)
        .iter()
        .position(|l| l == "CONTROLLER MAPPING")
        .unwrap();
    go_to_row(&env, row);
    env.press(KEY_A);
    assert!(top_is::<GuiMsgBox>());
    // OK
    env.press(KEY_A);
    assert!(top_is::<GuiDetectDevice>());
    clear_stack();
    drop(input_manager::deinit());
}

/// Updates the window until the busy popup of a `T` call is gone (its
/// callback run).
fn finish_loading<T: Send + 'static>() {
    use crate::app::guis::gui_loading::GuiLoading;
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            if !top_is::<GuiLoading<T>>() {
                return true;
            }
            window::update(16);
            window::flush_deferred();
            false
        }),
        "loading hangs"
    );
}

#[test]
fn main_mister_mappings_show_their_source_and_can_be_reset() {
    use crate::core::input_manager::mister_map::MainStatus;

    let env = Env::new();
    configured(&env);
    let map = crate::app::mister::system::input_map::MainMap::main_default();
    let tree = mister_map::test_tree(Some(&map));
    let core_map = tree
        .path()
        .join("media/fat/config/inputs/SNES_input_045e_028e_v3.map");
    std::fs::write(&core_map, map.to_bytes()).unwrap();
    input_manager::init(Box::new(Pads(vec![pad(0, "Pad")])));

    // Main's files are read behind the busy popup, then the menu opens
    open();
    assert!(top_is::<
        crate::app::guis::gui_loading::GuiLoading<Vec<(MainStatus, Vec<PathBuf>)>>,
    >());
    finish_loading::<Vec<(MainStatus, Vec<PathBuf>)>>();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let labels = labels(&menu);
    let row = labels
        .iter()
        .position(|l| l == "#0 PAD")
        .expect("Main_MiSTer section");
    let status = row_component(&menu, row);
    let status = status
        .borrow()
        .as_any()
        .downcast_ref::<crate::core::components::text_component::TextComponent>()
        .map(|t| t.text().to_owned());
    assert_eq!(status.as_deref(), Some("DEFINED"));

    // A: confirmation, then both files are deleted behind the busy popup
    go_to_row(&env, row);
    env.press(KEY_A);
    assert!(top_is::<GuiMsgBox>());
    env.press(KEY_A);
    window::flush_deferred();
    finish_loading::<std::io::Result<usize>>();
    assert!(top_is::<GuiMsgBox>());
    assert!(!core_map.exists());
    assert!(
        !tree
            .path()
            .join("media/fat/config/inputs/input_045e_028e_v3.map")
            .exists()
    );
    clear_stack();

    // without pads, nothing to read: the menu opens at once
    drop(input_manager::deinit());
    input_manager::init(Box::new(Pads(vec![])));
    open();
    assert!(top_is::<GuiSettings>());
    clear_stack();
    mister_map::set_test_env(None);
    drop(input_manager::deinit());
}

#[test]
fn other_settings_control_rows() {
    let env = Env::new();
    let flags: crate::app::guis::menu_stubs::MenuFlagsRef = Rc::new(MenuFlags::default());
    let mut s = GuiSettings::new("OTHER SETTINGS");
    menu_stubs::input_options_rows(&mut s, &flags);
    let menu = s.menu().clone();
    window::push_gui(gui_component::make(s));
    // (the rows with a description have no plain label)
    let labels = labels(&menu);
    // the five switches (Degauss's X/Y swap and duplicate press filter
    // after the confirm button's), then GUN MOVE TOLERENCE (I8)
    assert_eq!(labels.len(), 6);
    assert_eq!(labels[5], "GUN MOVE TOLERENCE");
    assert_eq!(labels[3], "CONTROL MISTERSTATION WITH FIRST JOYSTICK ONLY");
    assert!(
        !switch_state(&menu, 0)
            && !switch_state(&menu, 1)
            && !switch_state(&menu, 2)
            && !switch_state(&menu, 3)
            && switch_state(&menu, 4)
    );
    // switching the confirm button reloads the views
    go_to_row(&env, 0);
    env.press(KEY_A);
    env.press(KEY_B);
    assert!(settings::get_bool("InvertButtons"));
    assert!(flags.reload_all.get());
    settings::set_bool("InvertButtons", false);
}

/// Degauss's SWITCH X & Y BUTTONS: off by default, next to the confirm
/// button's switch; saved, and the views reloaded (their help prompts).
#[test]
fn the_x_y_swap_row_follows_the_confirm_swap() {
    let env = Env::new();
    let flags: crate::app::guis::menu_stubs::MenuFlagsRef = Rc::new(MenuFlags::default());
    let mut s = GuiSettings::new("OTHER SETTINGS");
    menu_stubs::input_options_rows(&mut s, &flags);
    let menu = s.menu().clone();
    window::push_gui(gui_component::make(s));
    assert!(!settings::get_bool(
        crate::core::input_config::INVERT_XY_BUTTONS
    ));
    assert!(!switch_state(&menu, 1));
    go_to_row(&env, 1);
    env.press(KEY_A);
    env.press(KEY_B);
    assert!(settings::get_bool(
        crate::core::input_config::INVERT_XY_BUTTONS
    ));
    assert!(!settings::get_bool("InvertButtons"));
    assert!(flags.reload_all.get());
    settings::set_bool(crate::core::input_config::INVERT_XY_BUTTONS, false);
}

/// NAVIGATE THE MENUS WITH A LIGHT GUN: shown while a gun is plugged,
/// under SINDEN GUN SETTINGS; on by default, its change saved and taken by
/// the gun manager.
#[test]
fn the_light_gun_navigation_row_shows_while_a_gun_is_plugged() {
    use crate::core::components::switch_component::SwitchComponent;
    use crate::core::input_manager::sysfs;
    const ROW: &str = "NAVIGATE THE MENUS WITH A LIGHT GUN";
    fn open_gun(devnode: &str) -> Option<gun_manager::OpenedGun> {
        let range = gun_manager::AxisRange {
            minimum: 0,
            maximum: 100,
        };
        // an event node only, as `open_device`
        devnode
            .starts_with("/dev/input/event")
            .then(|| gun_manager::OpenedGun {
                fd: std::os::fd::OwnedFd::from(crate::core::sys::EventFd::new().unwrap()),
                name: devnode.to_owned(),
                x_range: range,
                y_range: range,
                x: 50,
                y: 50,
            })
    }
    let env = Env::new();
    let tree = tempfile::tempdir().unwrap();
    sysfs::set_test_root(Some(tree.path().to_path_buf()));
    gun_manager::set_test_opener(Some(open_gun));
    input_manager::init(Box::new(Pads(vec![])));
    let open_menu = || {
        open_lightguns();
        with_top(|s: &GuiSettings| s.menu().clone())
    };
    // no gun: no row
    assert!(!labels(&open_menu()).contains(&ROW.to_owned()));
    clear_stack();

    // a Sinden
    sysfs::fake::add_event(
        tree.path(),
        5,
        false,
        "usb1/1-2",
        "E:ID_INPUT_GUN=1\nE:ID_INPUT_GUN_NEED_BORDERS=1\n",
        None,
    );
    gun_manager::rescan();
    let menu = open_menu();
    let labels = labels(&menu);
    let row = labels.iter().position(|l| l == ROW).unwrap();
    assert_eq!(labels[row - 1], "DRAW GUN CROSSHAIR");
    assert!(labels.contains(&"SINDEN GUN SETTINGS".to_owned()));
    // the order: AUTO, the gun plugged and a name chosen before
    let first = labels.iter().position(|l| l == "GUN #1").unwrap();
    assert_eq!(labels[first + 3], "GUN #4");
    let (names, selected) = options::<String>(&menu, first);
    assert_eq!(names, ["AUTO", "/dev/input/event5"]);
    assert_eq!(selected, [""]);
    assert!(switch_state(&menu, row));
    assert!(gun_manager::menu_navigation());
    // switched off and saved: the gun manager reads it
    row_component(&menu, row)
        .borrow_mut()
        .as_any_mut()
        .downcast_mut::<SwitchComponent>()
        .unwrap()
        .set_state(false);
    clear_stack();
    assert!(!settings::get_bool(gun_manager::MENU_NAVIGATION));
    assert!(!gun_manager::menu_navigation());
    assert!(
        env.settings_file()
            .contains(r#"<bool name="GunMenuNavigation" value="false" />"#)
    );
    settings::set_bool(gun_manager::MENU_NAVIGATION, true);
    // GUN #1 chosen, kept in the list once unplugged
    open_menu();
    go_to_row(&env, first);
    env.press(KEY_RIGHT);
    clear_stack();
    let key = gun_manager::ORDER_KEYS[0];
    assert_eq!(crate::core::system_conf::get(key), "/dev/input/event5");
    crate::core::system_conf::set(key, "Another gun");
    let menu = open_menu();
    let (names, selected) = options::<String>(&menu, first);
    assert_eq!(names, ["AUTO", "/dev/input/event5", "Another gun"]);
    assert_eq!(selected, ["Another gun"]);
    clear_stack();

    drop(input_manager::deinit());
    gun_manager::set_test_opener(None);
    sysfs::set_test_root(None);
}

/// Batocera bug fixed: the Sinden submenu was titled like the controllers
/// settings (CONTROLLER SETTINGS); its title is its own, the label of the
/// row opening it, in every language.
#[test]
fn the_sinden_submenu_has_its_own_title() {
    use crate::core::locale::{self, Catalog};
    let _env = Env::new();
    let title = || {
        open_sinden_gun_settings();
        with_top(|s: &GuiSettings| s.menu().borrow().title().borrow().text().to_owned())
    };
    assert_eq!(title(), "SINDEN GUN SETTINGS");

    // French: the row's label as Batocera translates it (the bundled
    // catalog), not the controllers settings' title
    let po = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("resources/locale/fr/misterstation.po"),
    )
    .unwrap();
    locale::set_catalog(Some(Box::leak(Box::new(Catalog::parse("fr", &po)))));
    let french = title();
    let controllers = tr(TITLE).to_owned();
    locale::set_catalog(None);
    assert_eq!(french, "PARAMÈTRES DES PISTOLETS SINDEN");
    assert_eq!(controllers, "PARAMÈTRES DES MANETTES");
}

/// SINDEN GUN SETTINGS: Batocera 43.1's rows, and Batocera's Sinden
/// software re-plugged when a row it reads changed (BORDER RATIO
/// included), on a Batocera installation only.
#[test]
fn sinden_rows_and_their_replug() {
    use crate::app::api_system::runner;
    use crate::core::system_conf;
    let env = Env::new();
    runner::reset();
    let open_menu = || {
        open_sinden_gun_settings();
        with_top(|s: &GuiSettings| s.menu().clone())
    };
    let menu = open_menu();
    let labels = labels(&menu);
    assert_eq!(
        labels,
        [
            "BORDER SIZE",
            "BORDER MODE",
            "BORDER COLOR",
            "BORDER RATIO",
            "CAMERA CONTRAST",
            "CAMERA BRIGHTNESS",
            "CAMERA EXPOSURE",
            "ENABLE RECOIL",
            "RECOIL STRENGTH",
            "RAPID FIRE DELAY"
        ]
    );
    let row = |l: &str| labels.iter().position(|x| x == l).unwrap();
    assert_eq!(
        options::<String>(&menu, row("CAMERA EXPOSURE")).0,
        [
            "AUTO",
            "Projector/CRT (-5)",
            "Projector/CRT (-6)",
            "Default (-7)",
            "Other (-8)",
            "Other (-9)"
        ]
    );
    // no recoil until it is turned on, then Batocera's defaults
    assert!(!switch_state(&menu, row("ENABLE RECOIL")));
    assert_eq!(slider_value(&menu, row("RECOIL STRENGTH")), 100.0);
    assert_eq!(slider_value(&menu, row("RAPID FIRE DELAY")), 150.0);

    // elsewhere: kept in MiSTerStation's settings, nothing run
    go_to_row(&env, row("CAMERA CONTRAST"));
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(system_conf::get("controllers.guns.sinden.contrast"), "40");
    assert!(
        env.settings_file()
            .contains("controllers.guns.sinden.contrast")
    );
    assert!(runner::take_commands().is_empty());

    // on Batocera: closing unchanged runs nothing
    crate::core::installation::set_batocera_for_test(true);
    std::fs::write(env.home.path().join("batocera.conf"), "").unwrap();
    system_conf::reset_conf();
    open_menu();
    clear_stack();
    let c = runner::take_commands();
    assert!(c.is_empty(), "{c:?}");
    // the border's size, color, mode: drawn here, nothing to re-plug
    open_menu();
    env.press(KEY_RIGHT);
    clear_stack();
    assert_eq!(system_conf::get("controllers.guns.borderssize"), "thin");
    assert!(runner::take_commands().is_empty());
    // BORDER RATIO re-plugs the guns, after saving
    open_menu();
    go_to_row(&env, row("BORDER RATIO"));
    env.press(KEY_RIGHT);
    clear_stack();
    assert_eq!(system_conf::get("controllers.guns.bordersratio"), "4:3");
    assert_eq!(
        runner::take_commands(),
        ["/usr/bin/virtual-sindenlightgun-remap"]
    );
    // the recoil too, turned on
    open_menu();
    go_to_row(&env, row("ENABLE RECOIL"));
    env.press(KEY_B); // Batocera confirms with it
    env.press(KEY_DOWN);
    env.press(KEY_LEFT);
    clear_stack();
    assert_eq!(system_conf::get(RECOIL_KEY), "1");
    assert_eq!(system_conf::get(RECOIL_STRENGTH_KEY), "90");
    assert_eq!(system_conf::get(RAPID_FIRE_DELAY_KEY), "150");
    assert_eq!(
        runner::take_commands(),
        ["/usr/bin/virtual-sindenlightgun-remap"]
    );
    // saved to batocera.conf before the script runs (it reads them there)
    let conf = std::fs::read_to_string(env.home.path().join("batocera.conf")).unwrap();
    assert!(conf.contains("controllers.guns.bordersratio=4:3"), "{conf}");
    assert!(
        conf.contains("controllers.guns.sinden.recoilstrength=90"),
        "{conf}"
    );
    // an older Batocera's script reads the old key
    assert!(conf.contains("controllers.guns.recoil=gun"), "{conf}");
    system_conf::reset_conf();
}

/// The keys a SINDEN GUN SETTINGS row sets in the driver's file, as
/// Batocera's `virtual-sindenlightgun-add` sets them, and the choice a
/// row shows for the driver's values.
#[test]
fn sinden_rows_map_to_the_driver_s_keys() {
    use crate::core::sinden::DriverConfig;
    let v = |key: &str, choice: &str| {
        driver_values(key, choice)
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        v("controllers.guns.sinden.contrast", ""),
        ["CameraContrast=60"]
    );
    assert_eq!(
        v("controllers.guns.sinden.contrast", "40"),
        ["CameraContrast=40"]
    );
    assert_eq!(
        v("controllers.guns.sinden.brightness", ""),
        ["CameraBrightness=120"]
    );
    assert_eq!(
        v("controllers.guns.sinden.exposure", ""),
        ["CameraExposure=-7"]
    );
    assert_eq!(
        v("controllers.guns.bordersratio", "4:3"),
        [
            "OffsetX=12.5",
            "OffsetXRatio=0.75",
            "OffsetY=0",
            "OffsetYRatio=1"
        ]
    );
    // never a button key: the gun's buttons keep Sinden's defaults
    for key in SINDEN_DAEMON_KEYS {
        for choice in ["", "auto", "4:3", "40", "gun", "machinegun"] {
            assert!(v(key, choice).iter().all(|kv| !kv.contains("Button")));
        }
    }

    let config = |pairs: &[(&str, &str)]| DriverConfig {
        path: String::new(),
        values: pairs
            .iter()
            .map(|&(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
    };
    let contrast = [("AUTO", ""), ("40", "40"), ("50", "50"), ("60", "60")];
    let key = "controllers.guns.sinden.contrast";
    // the stored choice when the driver has its value
    assert_eq!(
        shown_choice(key, "", &contrast, &config(&[("CameraContrast", "60")])),
        ""
    );
    // else the driver's
    assert_eq!(
        shown_choice(key, "", &contrast, &config(&[("CameraContrast", "50")])),
        "50"
    );
    // a value without a choice: the stored one
    assert_eq!(
        shown_choice(key, "40", &contrast, &config(&[("CameraContrast", "77")])),
        "40"
    );
    // numbers compared as numbers
    let ratio = [("AUTO", ""), ("4:3", "4:3")];
    let off = config(&[
        ("OffsetX", "012.5"),
        ("OffsetXRatio", "0.75"),
        ("OffsetY", "00"),
        ("OffsetYRatio", "01"),
    ]);
    assert_eq!(
        shown_choice("controllers.guns.bordersratio", "", &ratio, &off),
        "4:3"
    );
}

/// The value of a slider row.
fn slider_value(
    menu: &Rc<std::cell::RefCell<crate::core::components::menu_component::MenuComponent>>,
    row: usize,
) -> f32 {
    use crate::core::components::slider_component::SliderComponent;
    row_component(menu, row)
        .borrow()
        .as_any()
        .downcast_ref::<SliderComponent>()
        .unwrap()
        .get_value()
}

/// The recoil's three keys, the RECOIL list they replaced, and the
/// driver's keys.
#[test]
fn the_recoil_reads_its_keys_then_the_old_list() {
    use crate::core::sinden::DriverConfig;
    use crate::core::system_conf;
    let _env = Env::new();
    let recoil = |enabled, strength: i16, delay: i16| Recoil {
        enabled,
        strength: strength.into(),
        delay: delay.into(),
    };
    assert_eq!(Recoil::stored(false), recoil(false, 100, 150));
    assert_eq!(Recoil::stored(true), recoil(true, 100, 150));
    // the old list, while no new key is set
    for (old, expected) in [
        ("auto", recoil(false, 100, 150)),
        ("disabled", recoil(false, 100, 150)),
        ("gun", recoil(true, 100, 150)),
        ("gun-quiet", recoil(true, 40, 150)),
        ("machinegun", recoil(true, 100, 1)),
        ("machinegun-quiet", recoil(true, 40, 1)),
    ] {
        system_conf::set(OLD_RECOIL_KEY, old);
        assert_eq!(Recoil::stored(false), expected, "{old}");
        if old != "auto" {
            assert_eq!(expected.old_choice(), old);
        }
    }
    // the new keys win; a value out of range is the default
    system_conf::set(OLD_RECOIL_KEY, "disabled");
    system_conf::set(RECOIL_STRENGTH_KEY, "30");
    system_conf::set(RAPID_FIRE_DELAY_KEY, "500");
    assert_eq!(Recoil::stored(false), recoil(false, 30, 150));
    assert_eq!(Recoil::stored(true), recoil(true, 30, 150));
    system_conf::set(RECOIL_KEY, "0");
    assert_eq!(Recoil::stored(true), recoil(false, 30, 150));
    // elsewhere than on Batocera the old key is left alone
    recoil(true, 50, 5).store(false);
    assert_eq!(system_conf::get(OLD_RECOIL_KEY), "disabled");
    assert_eq!(Recoil::stored(false), recoil(true, 50, 5));

    let config = |values: &[(&str, &str)]| DriverConfig {
        path: String::new(),
        values: values
            .iter()
            .map(|&(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
    };
    let pairs = recoil(true, 40, 5).driver_values(&config(&[("EnableRecoil", "0")]));
    let pairs: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect();
    assert_eq!(
        pairs,
        [
            "EnableRecoil=1",
            "TriggerRecoilNormalOrRepeat=1",
            "AutoRecoilStrength=40",
            "AutoRecoilStartDelay=5",
            "AutoRecoilDelayBetweenPulses=10"
        ]
    );
    // a file with the second gun's own switch: both guns are set
    let pairs = recoil(true, 40, 5).driver_values(&config(&[("EnableRecoilP2", "0")]));
    assert_eq!(pairs.len(), 6);
    for key in ["EnableRecoil", "EnableRecoilP2"] {
        assert!(pairs.contains(&(key.to_owned(), "1".to_owned())), "{key}");
    }
    // the driver's file is what the rows show
    let config = config(&[("EnableRecoil", "0"), ("AutoRecoilStrength", "5")]);
    assert_eq!(
        recoil(true, 50, 5).shown_with(&config),
        recoil(false, 10, 5)
    );
}

/// With nothing chosen, ENABLE RECOIL shows what the guns do: off without
/// Batocera or with a script older than the key, on with a newer one.
#[test]
fn the_recoil_is_off_until_turned_on_but_with_batocera_s_new_script() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("virtual-sindenlightgun-add");
    assert!(!recoil_default(true, &script));
    std::fs::write(&script, "batocera-settings-get controllers.guns.recoil").unwrap();
    assert!(!recoil_default(true, &script));
    std::fs::write(&script, format!("batocera-settings-get {RECOIL_KEY}")).unwrap();
    assert!(recoil_default(true, &script));
    assert!(!recoil_default(false, &script));
}

/// Outside Batocera, SINDEN GUN SETTINGS read the driver's values and
/// change them through its control API; without the driver's program a
/// row says so.
#[test]
fn sinden_rows_go_to_the_driver() {
    use crate::core::sinden;
    let env = Env::new();
    sinden::reset();
    let run = tempfile::tempdir().unwrap();
    let device = run.path().join("usb1-1");
    std::fs::create_dir_all(&device).unwrap();
    sinden::fake::scenario(
        run.path(),
        &format!("guns=1:{}:joystick\n", device.display()),
    );
    sinden::set_test_plan(Some(sinden::fake::plan(run.path())));
    sinden::sync(std::slice::from_ref(&device));
    assert!(crate::test_support::wait_until(
        crate::test_support::WAIT,
        || { matches!(sinden::phase(), sinden::Phase::Running { .. }) }
    ));

    open_sinden_gun_settings();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let rows = labels(&menu);
    let row = rows.iter().position(|l| l == "CAMERA CONTRAST").unwrap();
    // the driver's file has 50, AUTO would set 60: "Default (50)" shown
    assert_eq!(options::<String>(&menu, row).1, ["50"]);
    go_to_row(&env, row);
    env.press(KEY_RIGHT);
    clear_stack();
    assert_eq!(
        crate::core::system_conf::get("controllers.guns.sinden.contrast"),
        "60"
    );
    assert!(crate::test_support::wait_until(
        crate::test_support::WAIT,
        || { sinden::get_config().is_some_and(|c| c.get("CameraContrast") == Some("60")) }
    ));
    // the recoil: every key of it, as the menu shows it
    open_sinden_gun_settings();
    let row = rows.iter().position(|l| l == "RAPID FIRE DELAY").unwrap();
    go_to_row(&env, row);
    env.press(KEY_LEFT);
    clear_stack();
    assert!(crate::test_support::wait_until(
        crate::test_support::WAIT,
        || {
            sinden::get_config().is_some_and(|c| {
                c.get("TriggerRecoilNormalOrRepeat") == Some("1")
                    && c.get("AutoRecoilStartDelay")
                        == Some(crate::core::system_conf::get(RAPID_FIRE_DELAY_KEY).as_str())
            })
        }
    ));
    sinden::reset();
}

/// AIMED-AWAY DELAY's choices for the driver's `AimedAwayDelay`: the
/// list's choice equal to it as a number, a value of the file without a
/// choice kept in its place, the default for a value the driver does not
/// take.
#[test]
fn aimed_away_choices_follow_the_driver_s_value() {
    let _lock = crate::core::test_lock::lock();
    let list = |value: &str| {
        let (choices, shown) = aimed_away_choices(value);
        let labels: Vec<String> = choices.iter().map(|(l, _)| l.clone()).collect();
        let values: Vec<String> = choices.into_iter().map(|(_, v)| v).collect();
        (labels, values, shown)
    };
    let (labels, values, shown) = list("5");
    assert_eq!(labels, ["NEVER", "2 S", "5 S", "10 S", "20 S", "30 S"]);
    assert_eq!(values, ["0", "2", "5", "10", "20", "30"]);
    assert_eq!(shown, "5");
    // numbers compared as numbers
    assert_eq!(list("0.0").2, "0");
    assert_eq!(list(" 10.00 ").2, "10");
    // a value without a choice: shown in its place, as the file has it
    let (labels, values, shown) = list("7.50");
    assert_eq!(
        labels,
        ["NEVER", "2 S", "5 S", "7.5 S", "10 S", "20 S", "30 S"]
    );
    assert_eq!(values[3], "7.50");
    assert_eq!(shown, "7.50");
    let (labels, _, shown) = list("45");
    assert_eq!(labels.last().unwrap(), "45 S");
    assert_eq!(shown, "45");
    // the driver takes its default for these
    for bad in ["-1", "abc", "", "inf", "NaN"] {
        let (labels, _, shown) = list(bad);
        assert_eq!(labels.len(), AIMED_AWAY_CHOICES.len(), "{bad}");
        assert_eq!(shown, AIMED_AWAY_DEFAULT, "{bad}");
    }
}

/// AIMED-AWAY DELAY (MiSTerStation's row): the driver's value shown, a
/// change sent with `set_config`; with a driver older than 0.2.3 (no
/// `AimedAwayDelay` reported) the row says which driver it needs; with no
/// driver, no row.
#[test]
fn sinden_aimed_away_delay_goes_to_the_driver() {
    use crate::core::sinden;
    let env = Env::new();
    sinden::reset();
    let run = tempfile::tempdir().unwrap();
    let device = run.path().join("usb1-1");
    std::fs::create_dir_all(&device).unwrap();
    let start = |scenario: &str, program: bool| {
        sinden::reset();
        sinden::fake::scenario(
            run.path(),
            &format!("guns=1:{}:joystick\n{scenario}", device.display()),
        );
        let mut plan = sinden::fake::plan(run.path());
        if !program {
            plan.program = None;
        }
        sinden::set_test_plan(Some(plan));
        sinden::sync(std::slice::from_ref(&device));
    };
    let running = || matches!(sinden::phase(), sinden::Phase::Running { .. });
    let aimed_away =
        || sinden::get_config().and_then(|c| c.get("AimedAwayDelay").map(str::to_owned));

    // a value of the file without a choice: shown as it is
    start("file=AimedAwayDelay=7.5\n", true);
    assert!(crate::test_support::wait_until(
        crate::test_support::WAIT,
        running
    ));
    open_sinden_gun_settings();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let rows = labels(&menu);
    // after the recoil rows (its label is drawn with its description)
    let row = rows.len() - 1;
    assert_eq!(rows[row - 1], "RAPID FIRE DELAY");
    let (names, selected) = options::<String>(&menu, row);
    assert_eq!(
        names,
        ["NEVER", "2 S", "5 S", "7.5 S", "10 S", "20 S", "30 S"]
    );
    assert_eq!(selected, ["7.5"]);
    // closed unchanged: nothing sent, the file keeps its value
    clear_stack();
    assert_eq!(aimed_away().as_deref(), Some("7.5"));
    // one step right: 10 s, written by the driver
    open_sinden_gun_settings();
    go_to_row(&env, row);
    env.press(KEY_RIGHT);
    clear_stack();
    assert!(crate::test_support::wait_until(
        crate::test_support::WAIT,
        || aimed_away().as_deref() == Some("10")
    ));
    // the menu opened again shows it
    open_sinden_gun_settings();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    assert_eq!(options::<String>(&menu, row).1, ["10"]);
    // back to NEVER
    go_to_row(&env, row);
    for _ in 0..3 {
        env.press(KEY_LEFT);
    }
    clear_stack();
    assert!(crate::test_support::wait_until(
        crate::test_support::WAIT,
        || aimed_away().as_deref() == Some("0")
    ));

    // a driver older than 0.2.3: no value to show, nothing to change
    start("", true);
    assert!(crate::test_support::wait_until(
        crate::test_support::WAIT,
        running
    ));
    open_sinden_gun_settings();
    let menu = with_top(|s: &GuiSettings| s.menu().clone());
    let rows = labels(&menu);
    let last = row_component(&menu, rows.len() - 1);
    let text = last
        .borrow()
        .as_any()
        .downcast_ref::<crate::core::components::text_component::TextComponent>()
        .map(|t| t.text().to_owned());
    assert_eq!(text.as_deref(), Some("NEEDS DRIVER 0.2.3"));
    clear_stack();
    assert_eq!(aimed_away(), None);

    sinden::reset();
}
