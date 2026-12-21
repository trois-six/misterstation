//! CONTROLLER SETTINGS (Batocera's `GuiControllersSettings`, I7 and the
//! controller rows of I1, I6, I12, I13). Not part of RetroPie ES.
//!
//! * SETTINGS: CONTROLLER MAPPING (the device detection, then the input
//!   configuration, coming back here), SINDEN GUN SETTINGS when a Sinden
//!   is plugged (its border, camera and recoil), NAVIGATE THE MENUS WITH
//!   A LIGHT GUN while a gun is (the owner's decision, not Batocera's);
//! * BLUETOOTH: the Bluetooth menu when the system menus provide one;
//! * DISPLAY OPTIONS: controller and gun toasts, controller activity and
//!   battery, gun crosshair;
//! * PLAYER ASSIGNMENTS: which pad is player 1 to 8 (`INPUT P<n>NAME`,
//!   `GUID`, `PATH`), each pad shown with its device index (its battery
//!   level is in the controller activity bar, as in Batocera);
//! * MiSTer mode with the system menus on: MAIN_MISTER MAPPINGS, where
//!   each pad's mapping in Main_MiSTer comes from (defined, its
//!   `gamecontrollerdb`, its default), and A on a defined pad resets
//!   Main's mapping files after a confirmation. Main's files are read
//!   (before the menu opens) and deleted behind the busy popup, off the UI
//!   thread.
//!
//! On a Batocera installation, Batocera's Bluetooth pairing and device
//! list, joystick and global hotkeys and keyboard-to-pads entries, through
//! Batocera's scripts ([`batocera`]); elsewhere those rows are tied to
//! Batocera's daemons (class B, not added), as are its LED rows.
//! Everything is built when the menu opens and dropped when it closes.

use std::rc::Rc;

use super::gui_settings::GuiSettings;
use super::menu_stubs;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::gui_component::{self, GuiComponent};
use crate::core::guis::gui_detect_device::GuiDetectDevice;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::input_manager::{self, JoystickDescription};
use crate::core::locale::{self, n_, tr};
use crate::core::settings;
use crate::core::{gun_manager, window};

pub mod batocera;

/// The menu's title.
pub const TITLE: &str = n_("CONTROLLER SETTINGS");

/// The title of SINDEN GUN SETTINGS, the label of the row opening it.
const SINDEN_TITLE: &str = n_("SINDEN GUN SETTINGS");

/// The menu's title on a Batocera installation (Batocera's Linux label).
pub const BATOCERA_TITLE: &str = n_("CONTROLLER & BLUETOOTH SETTINGS");

/// `MAX_PLAYERS`.
const MAX_PLAYERS: usize = crate::app::file_data::controllers::MAX_PLAYERS;

/// The pad a player was given in the list (Batocera's `InputConfigInfo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputConfigInfo {
    pub name: String,
    pub guid: String,
    /// `getSortDevicePath`.
    pub path: String,
}

/// `openControllersSettings`. In MiSTer mode with the system menus on
/// and pads connected, Main_MiSTer's mapping state of each pad is read
/// first, behind the busy popup (SD card reads off the UI thread).
pub fn open() {
    #[cfg(any(feature = "mister-system", test))]
    if load_main_mappings() {
        return;
    }
    open_with(None);
}

/// Builds and pushes the menu; `main`: the MAIN_MISTER MAPPINGS section's
/// state, when loaded.
fn open_with(main: Option<MainMappings>) {
    let mut s = build();
    let id = s.id();
    add_mapping_entry(&mut s, id, main);
    window::push_gui(gui_component::make(s));
}

/// The menu without the CONTROLLER MAPPING entry (which needs the menu's
/// id to come back).
fn build() -> GuiSettings {
    let batocera = crate::core::installation::is_batocera();
    let mut s = GuiSettings::new(tr(if batocera { BATOCERA_TITLE } else { TITLE }));
    s.add_group(tr("SETTINGS"));
    s
}

/// CONTROLLER MAPPING, SINDEN GUN SETTINGS, then the rest of the menu.
fn add_mapping_entry(
    s: &mut GuiSettings,
    id: crate::core::gui_component::ComponentId,
    main: Option<MainMappings>,
) {
    // CONTROLLER CONFIGURATION
    s.add_entry(
        tr("CONTROLLER MAPPING"),
        false,
        Some(Rc::new(move || {
            let reopen: Rc<dyn Fn()> = Rc::new(move || {
                // Batocera: the menu is rebuilt with the new pad
                window::remove_gui(id);
                window::defer(open);
            });
            let detect: Rc<dyn Fn()> = Rc::new(move || {
                window::push_gui(gui_component::make(GuiDetectDevice::new(
                    false,
                    Some(reopen.clone()),
                )));
            });
            window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                // the confirm button: south on a Batocera installation
                if crate::core::installation::is_batocera() {
                    tr(
                        "YOU ARE GOING TO MAP A CONTROLLER. MAP BASED ON THE BUTTON'S POSITION, \
                 NOT ITS PHYSICAL LABEL. IF YOU DO NOT HAVE A SPECIAL BUTTON FOR HOTKEY, \
                 USE THE SELECT BUTTON. SKIP ALL BUTTONS/STICKS YOU DO NOT HAVE BY \
                 HOLDING ANY BUTTON. PRESS THE SOUTH BUTTON TO CONFIRM WHEN DONE.",
                    )
                } else {
                    tr(
                        "YOU ARE GOING TO MAP A CONTROLLER. MAP BASED ON THE BUTTON'S POSITION, \
                 NOT ITS PHYSICAL LABEL. IF YOU DO NOT HAVE A SPECIAL BUTTON FOR HOTKEY, \
                 USE THE SELECT BUTTON. SKIP ALL BUTTONS/STICKS YOU DO NOT HAVE BY \
                 HOLDING ANY BUTTON. PRESS THE EAST BUTTON TO CONFIRM WHEN DONE.",
                    )
                },
                tr("OK"),
                Some(detect),
                tr("CANCEL"),
                None,
                "",
                None,
            )));
        })),
        false,
        false,
    );

    if gun_manager::has_sinden() {
        s.add_entry(
            tr(SINDEN_TITLE),
            true,
            Some(Rc::new(open_sinden_gun_settings)),
            false,
            false,
        );
    }
    // not Batocera's: the owner's decision, shown while a gun is plugged
    if gun_manager::gun_count() > 0 {
        s.add_switch(
            tr("NAVIGATE THE MENUS WITH A LIGHT GUN"),
            "",
            gun_manager::MENU_NAVIGATION,
            true,
            Some(Rc::new(gun_manager::reload_settings)),
        );
    }

    if crate::core::installation::is_batocera() {
        add_batocera_bluetooth(s, id);
    } else if let Some(bluetooth) = menu_stubs::mister_bluetooth() {
        s.add_group(tr("BLUETOOTH"));
        s.add_entry(
            tr("BLUETOOTH DEVICES"),
            true,
            Some(Rc::new(bluetooth)),
            false,
            false,
        );
    }

    add_display_options(s);
    if crate::core::installation::is_batocera() {
        add_batocera_behavior(s);
    }
    add_player_assignments(s);
    if let Some(main) = main {
        add_main_mappings(s, main);
    }
}

/// BLUETOOTH on a Batocera installation (`batocera-bluetooth`): ENABLE
/// BLUETOOTH (`controllers.bluetooth.enabled`), applied at once, the menu
/// then opened again; with Bluetooth on, the pairing entries and the
/// device list ([`batocera::add_bluetooth_entries`]).
fn add_batocera_bluetooth(s: &mut GuiSettings, id: crate::core::gui_component::ComponentId) {
    use crate::app::api_system::{self, ScriptId};
    use crate::core::components::switch_component::SwitchComponent;
    use crate::core::system_conf;

    if !api_system::is_scripting_supported(ScriptId::Bluetooth) {
        return;
    }
    s.add_group(tr("BLUETOOTH"));

    // Bluetooth enable
    let base_bt_enabled = system_conf::get_bool("controllers.bluetooth.enabled", false);
    let enable_bt = gui_component::make(SwitchComponent::new(false));
    enable_bt.borrow_mut().set_state(base_bt_enabled);
    s.add_with_label(tr("ENABLE BLUETOOTH"), enable_bt.clone());

    let apply = |bt_enabled: bool| {
        system_conf::set_bool("controllers.bluetooth.enabled", bt_enabled);
        system_conf::save();
        if bt_enabled {
            api_system::enable_bluetooth();
        } else {
            api_system::disable_bluetooth();
        }
    };

    let weak = Rc::downgrade(&enable_bt);
    enable_bt
        .borrow_mut()
        .set_on_changed_callback(Some(Rc::new(move || {
            let weak = weak.clone();
            window::defer(move || {
                let Some(switch) = weak.upgrade() else {
                    return;
                };
                let bt_enabled = switch.borrow().get_state();
                if bt_enabled != base_bt_enabled {
                    apply(bt_enabled);
                    // `delete this; openControllersSettings(parent, 2)`
                    window::remove_gui(id);
                    open();
                }
            });
        })));

    s.add_save_func(move || {
        let bt_enabled = enable_bt.borrow().get_state();
        if bt_enabled != system_conf::get_bool("controllers.bluetooth.enabled", false) {
            apply(bt_enabled);
        }
    });

    if base_bt_enabled {
        batocera::add_bluetooth_entries(s);
    }
}

/// BEHAVIOR on a Batocera installation: JOYSTICKS HOTKEYS, RESTRICT
/// JOYSTICKS HOTKEYS TO EXIT (`global.exithotkeyonly`), GLOBAL HOTKEYS,
/// KEYBOARDTOPADS and TRACKBALLS AND SPINNERS.
fn add_batocera_behavior(s: &mut GuiSettings) {
    use crate::core::components::switch_component::SwitchComponent;
    use crate::core::system_conf;

    s.add_group(tr("BEHAVIOR"));

    s.add_entry(
        tr("JOYSTICKS HOTKEYS"),
        true,
        Some(Rc::new(batocera::open_controllers_hotkeys)),
        false,
        false,
    );

    let restrict = gui_component::make(SwitchComponent::new(false));
    restrict
        .borrow_mut()
        .set_state(system_conf::get_bool("global.exithotkeyonly", false));
    s.add_with_label(tr("RESTRICT JOYSTICKS HOTKEYS TO EXIT"), restrict.clone());
    s.add_save_func(move || {
        system_conf::set_bool("global.exithotkeyonly", restrict.borrow().get_state());
    });

    s.add_entry(
        tr("GLOBAL HOTKEYS"),
        true,
        Some(Rc::new(batocera::open_global_hotkeys)),
        false,
        false,
    );
    s.add_entry(
        tr("KEYBOARDTOPADS"),
        true,
        Some(Rc::new(batocera::open_keyboardtopads)),
        false,
        false,
    );
    // upstream aa9c7d8b
    s.add_entry(
        tr("TRACKBALLS AND SPINNERS"),
        true,
        Some(Rc::new(batocera::open_trackball_spinners)),
        false,
        false,
    );
}

/// DISPLAY OPTIONS.
fn add_display_options(s: &mut GuiSettings) {
    s.add_group(tr("DISPLAY OPTIONS"));

    // CONTROLLER NOTIFICATION
    s.add_switch(
        tr("SHOW CONTROLLER NOTIFICATIONS"),
        "",
        "ShowControllerNotifications",
        true,
        None,
    );
    // CONTROLLER ACTIVITY
    s.add_switch(
        tr("SHOW CONTROLLER ACTIVITY"),
        "",
        "ShowControllerActivity",
        true,
        None,
    );
    s.add_switch(
        tr("SHOW CONTROLLER BATTERY LEVEL"),
        "",
        "ShowControllerBattery",
        true,
        None,
    );
    s.add_switch(
        tr("SHOW GUN NOTIFICATIONS"),
        "",
        "ShowGunsNotifications",
        true,
        None,
    );
    s.add_switch(tr("DRAW GUN CROSSHAIR"), "", "DrawGunCrosshair", true, None);
}

/// The label of a pad in a player's list: `#<device index> <name>`
/// (Batocera shows the battery levels in the controller activity bar, not
/// here).
pub fn display_name(index: i32, name: &str) -> String {
    format!("#{index} {name}")
}

/// One player's list (the non-Windows branch of Batocera's menu): the pad
/// the settings name (by path, else by name and GUID), not already given
/// to an earlier player, is selected; "default" otherwise.
pub fn player_choices(
    configured_name: &str,
    configured_guid: &str,
    configured_path: &str,
    pads: &[JoystickDescription],
    already_taken: &mut Vec<i32>,
) -> Vec<(String, Option<InputConfigInfo>, bool)> {
    let mut found = false;
    let mut choices = vec![("default".to_owned(), None, false)];
    for pad in pads {
        let found_from_config = if !configured_path.is_empty() {
            pad.sort_path == configured_path
        } else {
            configured_name == pad.name && configured_guid == pad.guid
        };
        let info = InputConfigInfo {
            name: pad.name.clone(),
            guid: pad.guid.clone(),
            path: pad.sort_path.clone(),
        };
        let selected = found_from_config && !already_taken.contains(&pad.device_id) && !found;
        if selected {
            found = true;
            already_taken.push(pad.device_id);
        }
        choices.push((display_name(pad.index, &pad.name), Some(info), selected));
    }
    if !found {
        choices[0].2 = true;
    }
    choices
}

/// PLAYER ASSIGNMENTS: P1 to P8's controller, saved to `INPUT P<n>NAME`,
/// `GUID` and `PATH`.
fn add_player_assignments(s: &mut GuiSettings) {
    s.add_group(tr("PLAYER ASSIGNMENTS"));

    // the configured pads in player order (Batocera's `getInputConfigs`)
    let all = input_manager::joysticks();
    let pads: Vec<JoystickDescription> = input_manager::player_input_configs()
        .iter()
        .filter_map(|c| all.iter().find(|j| j.device_id == c.get_device_id()))
        .cloned()
        .collect();

    let mut already_taken = Vec::new();
    let mut options = Vec::new();
    for player in 0..MAX_PLAYERS {
        let key = |what: &str| format!("INPUT P{}{what}", player + 1);
        let choices = player_choices(
            &settings::get_string(&key("NAME")),
            &settings::get_string(&key("GUID")),
            &settings::get_string(&key("PATH")),
            &pads,
            &mut already_taken,
        );
        let label = locale::fmt(tr("P{}'S CONTROLLER"), &[&(player + 1)]);
        let list = OptionListComponent::<Option<InputConfigInfo>>::new(&label, false);
        let initial = choices.iter().find(|c| c.2).and_then(|c| c.1.clone());
        for (name, info, selected) in choices {
            list.borrow_mut().add(&name, info, selected);
        }
        s.add_with_label(&label, list.clone());
        options.push((list, initial));
    }

    s.add_save_func(move || {
        let mut changed = false;
        for (player, (list, initial)) in options.iter().enumerate() {
            let key = |what: &str| format!("INPUT P{}{what}", player + 1);
            let mut set = |what: &str, value: &str| {
                if settings::get_string(&key(what)) != value {
                    settings::set_string(&key(what), value);
                    changed = true;
                }
            };
            match list.borrow().get_selected() {
                None => {
                    set("NAME", "DEFAULT");
                    set("GUID", "");
                    set("PATH", "");
                }
                Some(selected) if Some(&selected) != initial.as_ref() => {
                    log::info!(
                        "Found the selected controller : {}, {}, {}",
                        selected.name,
                        selected.guid,
                        selected.path
                    );
                    set("NAME", &selected.name);
                    set("GUID", &selected.guid);
                    set("PATH", &selected.path);
                }
                Some(_) => {}
            }
        }
        if changed {
            settings::save_file();
        }
        // this is dependant of this configuration, thus update it
        input_manager::compute_last_known_players_device_indexes();
    });
}

/// The Sinden rows Batocera's daemon reads (`batocera.conf` keys): a
/// change re-plugs the guns with them ([`open_sinden_gun_settings`]).
const SINDEN_DAEMON_KEYS: [&str; 5] = [
    "controllers.guns.bordersratio",
    "controllers.guns.sinden.contrast",
    "controllers.guns.sinden.brightness",
    "controllers.guns.sinden.exposure",
    "controllers.guns.recoil",
];

/// SINDEN GUN SETTINGS (Batocera 43.1's
/// `openControllersSpecificSettings_sindengun`): the border the gun needs
/// to find the screen (`controllers.guns.borders*`), the gun's camera
/// (contrast, brightness, exposure) and its recoil
/// (`controllers.guns.sinden.*`, `controllers.guns.recoil`), with
/// Batocera's choices and keys (`core::system_conf`: `batocera.conf` on a
/// Batocera installation, MiSTerStation's settings elsewhere).
///
/// When the ratio, a camera row or the recoil was changed in the menu, the
/// keys are saved and, on a Batocera installation, Batocera's
/// `virtual-sindenlightgun-remap` restarts its Sinden software with them
/// (`replugControllers_sindenguns`). Elsewhere the Sinden driver
/// (`core::sinden`) gets them through its control API: the rows show the
/// driver's values (`get_config`) and a changed row sets the driver's keys
/// Batocera's `virtual-sindenlightgun-add` sets for it (`set_config`,
/// [`driver_values`]); the menu itself is reachable only while the driver
/// serves a Sinden (`core::sinden::serves`: a Sinden without a driver is
/// not listed by the gun manager, as if it were not plugged, and there is
/// no row saying so). While a driver answers, AIMED-AWAY DELAY
/// (MiSTerStation's row, not Batocera's) follows its `AimedAwayDelay`
/// ([`add_aimed_away_row`]).
///
/// Batocera bug fixed: its title was the controllers settings' (its
/// Sinden, Wiimote and Steamdeck submenus all reuse
/// `controllers_settings_label`); it is the row's own, SINDEN GUN
/// SETTINGS, as every other submenu's.
///
/// Batocera bug fixed: its save compared the RECOIL list's `auto` with the
/// unset key (`""`), so the first close of the menu re-plugged the guns
/// (restarting the Sinden software) with nothing changed; here only a
/// choice changed in the menu does. The keys themselves are written as
/// Batocera writes them (`auto`, `""`).
fn open_sinden_gun_settings() {
    let mut s = GuiSettings::new(tr(SINDEN_TITLE));
    let on_changed: Option<Rc<dyn Fn()>> = Some(Rc::new(gun_manager::reload_settings));
    s.add_option_list(
        tr("BORDER SIZE"),
        "",
        &[
            (tr("AUTO"), "auto"),
            (tr("THIN"), "thin"),
            (tr("MEDIUM"), "medium"),
            (tr("BIG"), "big"),
        ],
        "controllers.guns.borderssize",
        false,
        on_changed.clone(),
    );
    s.add_option_list(
        tr("BORDER MODE"),
        "",
        &[
            (tr("AUTO"), "auto"),
            (tr("NORMAL"), "normal"),
            (tr("IN GAME ONLY"), "gameonly"),
            (tr("HIDDEN"), "hidden"),
        ],
        "controllers.guns.bordersmode",
        false,
        on_changed.clone(),
    );
    s.add_option_list(
        tr("BORDER COLOR"),
        "",
        &[
            (tr("AUTO"), "auto"),
            (tr("WHITE"), "white"),
            (tr("RED"), "red"),
            (tr("GREEN"), "green"),
            (tr("BLUE"), "blue"),
        ],
        "controllers.guns.borderscolor",
        false,
        on_changed,
    );

    add_sinden_daemon_rows(&mut s);
    window::push_gui(gui_component::make(s));
}

/// A SINDEN GUN SETTINGS row: its label and its choices (label, value).
type SindenRow = (&'static str, Vec<(&'static str, &'static str)>);

/// The rows Batocera's Sinden software reads, in order (the keys are
/// [`SINDEN_DAEMON_KEYS`]).
fn sinden_rows() -> [SindenRow; 5] {
    [
        (tr("BORDER RATIO"), vec![(tr("AUTO"), ""), ("4:3", "4:3")]),
        (
            tr("CAMERA CONTRAST"),
            vec![
                (tr("AUTO"), ""),
                (tr("Daytime/Bright Sunlight (40)"), "40"),
                (tr("Default (50)"), "50"),
                (tr("Dim Display/Evening (60)"), "60"),
            ],
        ),
        (
            tr("CAMERA BRIGHTNESS"),
            vec![
                (tr("AUTO"), ""),
                (tr("Daytime/Bright Sunlight (80)"), "80"),
                (tr("Default (100)"), "100"),
                (tr("Dim Display/Evening (120)"), "120"),
            ],
        ),
        (
            tr("CAMERA EXPOSURE"),
            vec![
                (tr("AUTO"), ""),
                (tr("Projector/CRT (-5)"), "-5"),
                (tr("Projector/CRT (-6)"), "-6"),
                (tr("Default (-7)"), "-7"),
                (tr("Other (-8)"), "-8"),
                (tr("Other (-9)"), "-9"),
            ],
        ),
        (
            tr("RECOIL"),
            vec![
                (tr("AUTO"), "auto"),
                (tr("DISABLED"), "disabled"),
                (tr("GUN"), "gun"),
                (tr("MACHINE GUN"), "machinegun"),
                (tr("QUIET GUN"), "gun-quiet"),
                (tr("QUIET MACHINE GUN"), "machinegun-quiet"),
            ],
        ),
    ]
}

/// SINDEN GUN SETTINGS' rows Batocera's Sinden software reads (ratio,
/// camera, recoil): a choice changed in the menu saves the keys and, on a
/// Batocera installation, re-plugs the guns; elsewhere sets the driver's
/// keys.
fn add_sinden_daemon_rows(s: &mut GuiSettings) {
    use crate::core::sinden;
    let batocera = crate::core::installation::is_batocera();
    // the driver's file is the truth: read once when the menu opens (one
    // local request, only while a driver answers)
    let driver = if batocera { None } else { sinden::get_config() };
    let rows = sinden_rows();
    let ratio_changed: Option<Rc<dyn Fn()>> = Some(Rc::new(gun_manager::reload_settings));
    let lists: Vec<_> = rows
        .into_iter()
        .zip(SINDEN_DAEMON_KEYS)
        .map(|((label, choices), key)| {
            let on_changed = if key == SINDEN_DAEMON_KEYS[0] {
                ratio_changed.clone()
            } else {
                None
            };
            let list = s.add_option_list(label, "", &choices, key, false, on_changed);
            if let Some(config) = &driver {
                let stored = list.borrow().get_selected();
                let shown = shown_choice(key, &stored, &choices, config);
                if shown != stored {
                    let mut l = list.borrow_mut();
                    l.clear();
                    l.add_range(&choices, &shown);
                }
            }
            let shown = list.borrow().get_selected();
            (key, list, shown)
        })
        .collect();
    // never on a Batocera installation (no driver read there)
    let aimed_away = driver
        .as_ref()
        .and_then(|config| add_aimed_away_row(s, config));
    // after the rows' own save functions
    s.add_save_func(move || {
        let changed: Vec<(&str, String)> = lists
            .iter()
            .map(|(key, list, shown)| (*key, list.borrow().get_selected(), shown))
            .filter(|(_, selected, shown)| selected != *shown)
            .map(|(key, selected, _)| (key, selected))
            .collect();
        if !changed.is_empty() {
            crate::core::system_conf::save();
            if batocera {
                crate::app::api_system::replug_controllers_sinden_guns();
                return;
            }
        }
        let mut values: Vec<(String, String)> = changed
            .iter()
            .flat_map(|(key, choice)| driver_values(key, choice))
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
        if let Some((list, shown)) = &aimed_away {
            let selected = list.borrow().get_selected();
            if selected != *shown {
                values.push((AIMED_AWAY_KEY.to_owned(), selected));
            }
        }
        if values.is_empty() {
            return;
        }
        // the driver writes its file and restarts the guns (one request
        // for every row changed)
        sinden::set_config(values, |_| {});
    });
}

/// The Sinden driver's key behind AIMED-AWAY DELAY: how many seconds
/// (decimals allowed, `0` never) a gun goes without the screen in sight
/// before the driver takes it for aimed away and decodes a frame each
/// quarter second only. A key of `sinden-driver` from 0.2.3, not of
/// Sinden's driver nor of Batocera.
const AIMED_AWAY_KEY: &str = "AimedAwayDelay";

/// The first driver version reading [`AIMED_AWAY_KEY`].
const AIMED_AWAY_DRIVER: &str = "0.2.3";

/// The driver's default for [`AIMED_AWAY_KEY`], also what it takes for a
/// negative or unreadable value.
const AIMED_AWAY_DEFAULT: &str = "5";

/// AIMED-AWAY DELAY's choices, in seconds (`0`: never).
const AIMED_AWAY_CHOICES: [&str; 6] = ["0", "2", "5", "10", "20", "30"];

/// AIMED-AWAY DELAY (MiSTerStation's row, not Batocera's), added while a
/// driver answers, with its `config`: its list and the value it shows
/// (sent with `set_config` when the menu closes with another one). A
/// driver older than 0.2.3 does not report the key (it reports every key
/// it reads): the row only says which driver it needs, as such a driver
/// would write the key in its file and restart the guns for nothing.
fn add_aimed_away_row(
    s: &mut GuiSettings,
    config: &crate::core::sinden::DriverConfig,
) -> Option<(Rc<std::cell::RefCell<OptionListComponent<String>>>, String)> {
    let label = tr("AIMED-AWAY DELAY");
    let description = tr(
        "Without the screen in sight for this long, the gun looks for it four times a second only, to spare the CPU.",
    );
    let Some(value) = config.get(AIMED_AWAY_KEY) else {
        use crate::core::components::menu_theme::{menu_text, menu_theme};
        use crate::core::resources::font::Alignment;
        let _theme = menu_theme();
        let needs = locale::fmt(tr("NEEDS DRIVER {}"), &[&AIMED_AWAY_DRIVER]);
        let text = menu_text(&needs, Alignment::Right);
        s.add_with_description(label, description, Some(text), None, false, true);
        return None;
    };
    let (choices, shown) = aimed_away_choices(value);
    let choices: Vec<(&str, &str)> = choices
        .iter()
        .map(|(label, value)| (label.as_str(), value.as_str()))
        .collect();
    let list = OptionListComponent::<String>::new(label, false);
    list.borrow_mut().add_range(&choices, &shown);
    s.add_labelled(label, description, list.clone());
    Some((list, shown))
}

/// AIMED-AWAY DELAY's choices `(label, value)` for the driver's `value`,
/// and the one shown: the choice equal to it as a number; the default
/// for a value the driver does not take (negative, unreadable: it uses
/// its default); else the file's value itself, added in its place among
/// the choices (`7.5 S`), so that the menu never changes it unasked.
fn aimed_away_choices(value: &str) -> (Vec<(String, String)>, String) {
    let same = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let mut choices: Vec<(f64, String)> = AIMED_AWAY_CHOICES
        .iter()
        .filter_map(|v| Some((v.parse().ok()?, (*v).to_owned())))
        .collect();
    let shown = match value.trim().parse::<f64>() {
        Ok(seconds) if seconds.is_finite() && seconds >= 0.0 => {
            if let Some((_, v)) = choices.iter().find(|(c, _)| same(*c, seconds)) {
                v.clone()
            } else {
                let at = choices.partition_point(|(c, _)| *c < seconds);
                choices.insert(at, (seconds, value.to_owned()));
                value.to_owned()
            }
        }
        _ => AIMED_AWAY_DEFAULT.to_owned(),
    };
    let label = |seconds: f64| {
        if same(seconds, 0.0) {
            tr("NEVER").to_owned()
        } else {
            format!("{seconds} S")
        }
    };
    let choices = choices
        .into_iter()
        .map(|(seconds, v)| (label(seconds), v))
        .collect();
    (choices, shown)
}

/// The keys of the Sinden driver's configuration a SINDEN GUN SETTINGS
/// row sets for `choice`, as Batocera 43.1's `virtual-sindenlightgun-add`
/// sets them in `LightgunMono.exe.config` (its defaults for AUTO: contrast
/// 60, brightness 120, exposure -7; the recoil off for AUTO and DISABLED).
fn driver_values(key: &str, choice: &str) -> Vec<(&'static str, String)> {
    let camera = |name: &'static str, auto: &str| {
        vec![(
            name,
            if choice.is_empty() { auto } else { choice }.to_owned(),
        )]
    };
    let list = |pairs: &[(&'static str, &str)]| {
        pairs
            .iter()
            .map(|&(k, v)| (k, v.to_owned()))
            .collect::<Vec<_>>()
    };
    match key {
        "controllers.guns.bordersratio" if choice == "4:3" => list(&[
            ("OffsetX", "12.5"),
            ("OffsetXRatio", "0.75"),
            ("OffsetY", "0"),
            ("OffsetYRatio", "1"),
        ]),
        "controllers.guns.bordersratio" => list(&[
            ("OffsetX", "0"),
            ("OffsetXRatio", "1"),
            ("OffsetY", "0"),
            ("OffsetYRatio", "1"),
        ]),
        "controllers.guns.sinden.contrast" => camera("CameraContrast", "60"),
        "controllers.guns.sinden.brightness" => camera("CameraBrightness", "120"),
        "controllers.guns.sinden.exposure" => camera("CameraExposure", "-7"),
        "controllers.guns.recoil" => {
            // EnableRecoil, TriggerRecoilNormalOrRepeat, AutoRecoilStrength,
            // AutoRecoilStartDelay, AutoRecoilDelayBetweenPulses
            let (on, strength, delay) = match choice {
                "machinegun" => ("1", "100", "1"),
                "machinegun-quiet" => ("1", "40", "1"),
                "gun" => ("1", "100", "150"),
                "gun-quiet" => ("1", "40", "150"),
                _ => ("0", "100", "150"),
            };
            list(&[
                ("EnableRecoil", on),
                ("TriggerRecoilNormalOrRepeat", "1"),
                ("AutoRecoilStrength", strength),
                ("AutoRecoilStartDelay", delay),
                ("AutoRecoilDelayBetweenPulses", "10"),
            ])
        }
        _ => Vec::new(),
    }
}

/// The choice a row shows with the driver's configuration `config`: the
/// stored one when the driver has its values, else the first choice whose
/// values the driver has, else the stored one (a value the menu has no
/// choice for).
fn shown_choice(
    key: &str,
    stored: &str,
    choices: &[(&str, &str)],
    config: &crate::core::sinden::DriverConfig,
) -> String {
    let same = |a: &str, b: &str| {
        a == b
            || matches!((a.trim().parse::<f64>(), b.trim().parse::<f64>()), (Ok(x), Ok(y)) if (x - y).abs() < 1e-9)
    };
    let matches = |choice: &str| {
        let mut values = driver_values(key, choice);
        // the recoil off: its other keys do not matter
        if values
            .first()
            .is_some_and(|(k, v)| *k == "EnableRecoil" && v == "0")
        {
            values.truncate(1);
        }
        !values.is_empty()
            && values
                .iter()
                .all(|(k, v)| config.get(k).is_some_and(|c| same(c, v)))
    };
    if matches(stored) {
        return stored.to_owned();
    }
    choices
        .iter()
        .map(|&(_, v)| v)
        .find(|v| matches(v))
        .unwrap_or(stored)
        .to_owned()
}

/// The pads and Main_MiSTer's mapping state of each (its status and the
/// files a reset deletes).
#[cfg(any(feature = "mister-system", test))]
type MainMappings = Vec<(
    JoystickDescription,
    crate::core::input_manager::mister_map::MainStatus,
    Vec<std::path::PathBuf>,
)>;
#[cfg(not(any(feature = "mister-system", test)))]
type MainMappings = ();

/// MiSTer mode with the system menus on and pads connected: reads Main's
/// mapping state of the pads behind the busy popup, then opens the menu.
/// Whether it did (`false`: nothing to read, open at once).
#[cfg(any(feature = "mister-system", test))]
fn load_main_mappings() -> bool {
    use crate::app::guis::gui_loading::GuiLoading;
    use crate::core::input_manager::mister_map;

    let pads = input_manager::joysticks();
    if pads.is_empty() {
        return false;
    }
    let ids: Vec<i32> = pads.iter().map(|p| p.device_id).collect();
    let Some(query) = mister_map::status_query(&ids) else {
        return false;
    };
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| query.run(),
        Some(Box::new(move |statuses: Vec<_>| {
            let main = pads
                .into_iter()
                .zip(statuses)
                .map(|(pad, (status, files))| (pad, status, files))
                .collect();
            open_with(Some(main));
        })),
    )));
    true
}

/// MAIN_MISTER MAPPINGS (MiSTer mode with the system menus on): where the
/// mapping Main uses for each pad comes from; A on a pad with mapping files
/// offers to delete them (on the busy popup's background thread).
#[cfg(any(feature = "mister-system", test))]
fn add_main_mappings(s: &mut GuiSettings, main: MainMappings) {
    use crate::app::guis::gui_loading::GuiLoading;
    use crate::core::components::menu_theme::{menu_text, menu_theme};
    use crate::core::utils::string_util;

    use crate::core::input_manager::mister_map::{self, MainStatus};
    use crate::core::resources::font::Alignment;

    if main.is_empty() {
        return;
    }
    s.add_group(tr("MAIN_MISTER MAPPINGS"));
    let _theme = menu_theme();
    for (pad, status, files) in main {
        let text = match status {
            MainStatus::Defined => tr("DEFINED"),
            MainStatus::GameControllerDb => tr("GAMECONTROLLERDB"),
            MainStatus::Default => tr("MAIN'S DEFAULT"),
            MainStatus::Unknown => tr("UNKNOWN"),
        };
        let value = menu_text(text, Alignment::Right);
        let name = string_util::to_upper(&pad.name);
        let func: Option<Rc<dyn Fn()>> = (!files.is_empty()).then(|| {
            Rc::new(move || {
                let count = files.len();
                let (files, name) = (files.clone(), name.clone());
                let question = locale::fmt(
                    tr("RESET MAIN_MISTER'S MAPPINGS OF {}? {} FILE(S) WILL BE DELETED, INCLUDING THE MAPPINGS OF EACH CORE."),
                    &[&name, &count],
                );
                let reset: Rc<dyn Fn()> = Rc::new(move || {
                    let (files, name) = (files.clone(), name.clone());
                    // the message box is being dispatched to
                    window::defer(move || reset_main_mappings(files, name));
                });
                window::push_gui(gui_component::make(GuiMsgBox::yes_no(&question, move || reset())));
            }) as Rc<dyn Fn()>
        });
        s.add_with_label_ex(
            &display_name(pad.index, &pad.name),
            Some(value),
            false,
            func,
        );
    }

    /// Deletes `files` behind the busy popup, then says what was done.
    fn reset_main_mappings(files: Vec<std::path::PathBuf>, name: String) {
        window::push_gui(gui_component::make(GuiLoading::new(
            tr("PLEASE WAIT"),
            move |_| mister_map::reset_main_mappings(&files),
            Some(Box::new(move |result: std::io::Result<usize>| {
                let message = match result {
                    Ok(n) => locale::fmt(
                        tr(
                            "{} MAPPING FILE(S) OF {} DELETED. MAIN_MISTER USES ITS DEFAULT MAPPING AFTER ITS NEXT START.",
                        ),
                        &[&n, &name],
                    ),
                    Err(e) => string_util::to_upper(&locale::fmt(
                        tr("COULD NOT DELETE THE MAPPING FILES: {}"),
                        &[&e],
                    )),
                };
                window::push_gui(gui_component::make(GuiMsgBox::new(&message)));
            })),
        )));
    }
}

#[cfg(not(any(feature = "mister-system", test)))]
fn add_main_mappings(_s: &mut GuiSettings, _main: MainMappings) {}

/// OTHER SETTINGS, user interface: Batocera's control rows (I1, Degauss's
/// X/Y swap, M24, the
/// right stick volume, GUN MOVE TOLERENCE: how far a light gun moves
/// before it moves the mouse pointer, I8).
pub fn add_input_options_rows(s: &mut GuiSettings, flags: &super::menu_stubs::MenuFlagsRef) {
    let f = flags.clone();
    s.add_switch(
        tr("SWITCH CONFIRM & CANCEL BUTTONS IN MISTERSTATION"),
        tr("Switches the South and East buttons' functionality"),
        crate::core::input_config::INVERT_BUTTONS,
        true,
        Some(Rc::new(move || f.reload_all.set(true))),
    );
    // Degauss: X and Y swapped, next to A and B
    let f = flags.clone();
    s.add_switch(
        tr("SWITCH X & Y BUTTONS IN MISTERSTATION"),
        tr("Switches the North and West buttons' functionality"),
        crate::core::input_config::INVERT_XY_BUTTONS,
        true,
        Some(Rc::new(move || f.reload_all.set(true))),
    );
    s.add_switch(
        tr("CONTROL MISTERSTATION WITH FIRST JOYSTICK ONLY"),
        "",
        "FirstJoystickOnly",
        true,
        None,
    );
    // Keep default behavior, but make it configurable
    s.add_switch(
        tr("RIGHT ANALOG STICK CHANGES VOLUME"),
        tr("Move the right stick up/down to raise or lower the audio volume."),
        "RightStickVolume",
        true,
        None,
    );
    s.add_slider(
        tr("GUN MOVE TOLERENCE"),
        "",
        "GunMoveTolerence",
        super::gui_settings::SliderStore::Float,
        0.0,
        10.0,
        0.1,
        "%",
        None,
    );
}

#[cfg(test)]
mod tests;
