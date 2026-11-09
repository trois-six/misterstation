//! CONTROLLER SETTINGS (Batocera's `GuiControllersSettings`, I7 and the
//! controller rows of I1, I6, I12, I13). Not part of RetroPie ES.
//!
//! * SETTINGS: CONTROLLER MAPPING (the device detection, then the input
//!   configuration, coming back here), SINDEN GUN SETTINGS when a Sinden
//!   is plugged (its border);
//! * BLUETOOTH: the Bluetooth menu when the system menus provide one;
//! * DISPLAY OPTIONS: controller and gun toasts, controller activity and
//!   battery, gun crosshair;
//! * PLAYER ASSIGNMENTS: which pad is player 1 to 8 (`INPUT P<n>NAME`,
//!   `GUID`, `PATH`), each pad shown with its device index and, when its
//!   driver reports it, its battery level;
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
            tr("SINDEN GUN SETTINGS"),
            true,
            Some(Rc::new(open_sinden_gun_settings)),
            false,
            false,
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
/// JOYSTICKS HOTKEYS TO EXIT (`global.exithotkeyonly`), GLOBAL HOTKEYS and
/// KEYBOARDTOPADS.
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

/// The label of a pad in a player's list: `#<device index> <name>`, and
/// its battery level when known.
pub fn display_name(index: i32, name: &str, battery: Option<i32>) -> String {
    match battery {
        Some(level) => format!("#{index} {name} ({level}%)"),
        None => format!("#{index} {name}"),
    }
}

/// One player's list (the non-Windows branch of Batocera's menu): the pad
/// the settings name (by path, else by name and GUID), not already given
/// to an earlier player, is selected; "default" otherwise.
pub fn player_choices(
    configured_name: &str,
    configured_guid: &str,
    configured_path: &str,
    pads: &[(JoystickDescription, Option<i32>)],
    already_taken: &mut Vec<i32>,
) -> Vec<(String, Option<InputConfigInfo>, bool)> {
    let mut found = false;
    let mut choices = vec![("default".to_owned(), None, false)];
    for (pad, battery) in pads {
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
        choices.push((
            display_name(pad.index, &pad.name, *battery),
            Some(info),
            selected,
        ));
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

    // the configured pads in player order (Batocera's `getInputConfigs`),
    // with their battery level (a few sysfs reads per pad, once)
    let all = input_manager::joysticks();
    let pads: Vec<(JoystickDescription, Option<i32>)> = input_manager::player_input_configs()
        .iter()
        .filter_map(|c| all.iter().find(|j| j.device_id == c.get_device_id()))
        .map(|j| {
            (
                j.clone(),
                input_manager::joystick_battery_level(j.device_id),
            )
        })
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

/// SINDEN GUN SETTINGS: the border the gun needs to find the screen
/// (`controllers.guns.borders*`). Batocera's camera and recoil rows drive
/// its Sinden daemon (class B, not added).
fn open_sinden_gun_settings() {
    let mut s = GuiSettings::new(tr(TITLE));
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
        on_changed.clone(),
    );
    s.add_option_list(
        tr("BORDER RATIO"),
        "",
        &[(tr("AUTO"), ""), ("4:3", "4:3")],
        "controllers.guns.bordersratio",
        false,
        on_changed,
    );
    window::push_gui(gui_component::make(s));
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
    use crate::core::components::menu_theme::menu_theme;
    use crate::core::components::text_component::TextComponent;
    use crate::core::input_manager::mister_map::{self, MainStatus};
    use crate::core::resources::font::Alignment;

    if main.is_empty() {
        return;
    }
    s.add_group(tr("MAIN_MISTER MAPPINGS"));
    let theme = menu_theme();
    for (pad, status, files) in main {
        let text = match status {
            MainStatus::Defined => tr("DEFINED"),
            MainStatus::GameControllerDb => tr("GAMECONTROLLERDB"),
            MainStatus::Default => tr("MAIN'S DEFAULT"),
            MainStatus::Unknown => tr("UNKNOWN"),
        };
        let value = gui_component::make(TextComponent::with_text(
            text,
            theme.text_font(),
            theme.text_color,
            Alignment::Right,
        ));
        let name = pad.name.to_uppercase();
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
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    &question,
                    tr("YES"),
                    Some(reset),
                    tr("NO"),
                    None,
                    "",
                    None,
                )));
            }) as Rc<dyn Fn()>
        });
        s.add_with_label_ex(
            &display_name(pad.index, &pad.name, None),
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
                    Err(e) => locale::fmt(tr("COULD NOT DELETE THE MAPPING FILES: {}"), &[&e])
                        .to_uppercase(),
                };
                window::push_gui(gui_component::make(GuiMsgBox::new(&message)));
            })),
        )));
    }
}

#[cfg(not(any(feature = "mister-system", test)))]
fn add_main_mappings(_s: &mut GuiSettings, _main: MainMappings) {}

/// OTHER SETTINGS, user interface: Batocera's control rows (I1, M24, the
/// right stick volume). Batocera's GUN MOVE TOLERENCE only moves its mouse
/// pointer, which is not ported (see the porting notes): not shown.
pub fn add_input_options_rows(s: &mut GuiSettings, flags: &super::menu_stubs::MenuFlagsRef) {
    let f = flags.clone();
    s.add_switch(
        tr("SWITCH CONFIRM & CANCEL BUTTONS IN MISTERSTATION"),
        tr("Switches the South and East buttons' functionality"),
        crate::core::input_config::INVERT_BUTTONS,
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
}

#[cfg(test)]
mod tests;
