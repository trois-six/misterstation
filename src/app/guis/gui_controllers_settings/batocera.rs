//! The Bluetooth, hotkey and keyboard-to-pads entries of CONTROLLER &
//! BLUETOOTH SETTINGS on a Batocera installation (Batocera's
//! `GuiControllersSettings`, `BATOCERA` build), re-implemented from its
//! behavior; not part of RetroPie ES.
//!
//! * BLUETOOTH, with Bluetooth on: PAIR BLUETOOTH PADS AUTOMATICALLY
//!   ([`threaded_bluetooth`]), PAIR A BLUETOOTH DEVICE MANUALLY
//!   ([`GuiBluetoothPair`]), BLUETOOTH DEVICE LIST ([`GuiBluetoothDevices`]).
//! * BEHAVIOR: JOYSTICKS HOTKEYS (player 1's HOTKEY + button actions,
//!   `batocera-joysticks-hotkeys`), GLOBAL HOTKEYS (the keys of special
//!   devices, `batocera-hotkeys`), KEYBOARDTOPADS (`keyboardToPads`),
//!   TRACKBALLS AND SPINNERS (`batocera-trackballs-spinners`, upstream
//!   aa9c7d8b).
//!
//! Cost: nothing until a submenu opens; each runs its script when it
//! opens and when it saves.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use crate::app::api_system::{self, GlobalHotkey, Hotkey, TrackballSpinner, runner};
use crate::app::guis::gui_bluetooth_devices::GuiBluetoothDevices;
use crate::app::guis::gui_bluetooth_pair::GuiBluetoothPair;
use crate::app::guis::gui_keyboardtopads::{self, action_label};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::{GuiSettings, SaveFuncs};
use crate::app::guis::gui_wifi::IntoLoading;
use crate::app::threaded_bluetooth;
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::{n_, tr};
use crate::core::settings;
use crate::core::window;

/// The Bluetooth entries shown with Bluetooth on (after ENABLE
/// BLUETOOTH).
pub(super) fn add_bluetooth_entries(s: &mut GuiSettings) {
    // PAIR A BLUETOOTH CONTROLLER
    s.add_entry(
        tr("PAIR BLUETOOTH PADS AUTOMATICALLY"),
        false,
        Some(Rc::new(threaded_bluetooth::start)),
        false,
        false,
    );

    // PAIR A BLUETOOTH CONTROLLER OR BT AUDIO DEVICE
    s.add_entry(
        tr("PAIR A BLUETOOTH DEVICE MANUALLY"),
        false,
        Some(Rc::new(|| {
            if threaded_bluetooth::is_running() {
                window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                    "BLUETOOTH SCAN IS ALREADY RUNNING.",
                ))));
            } else {
                window::push_gui(gui_component::make(GuiBluetoothPair::new()));
            }
        })),
        false,
        false,
    );

    // FORGET BLUETOOTH CONTROLLERS OR BT AUDIO DEVICES
    s.add_entry(
        tr("BLUETOOTH DEVICE LIST"),
        false,
        Some(Rc::new(|| {
            window::push_gui(gui_component::make(GuiBluetoothDevices::new()));
        })),
        false,
        false,
    );
}

/// `keys_labels`: the pad buttons, by their ES name.
const KEYS_LABELS: &[(&str, &str)] = &[
    ("b", n_("SOUTH")),
    ("a", n_("EAST")),
    ("x", n_("NORTH")),
    ("y", n_("WEST")),
    ("start", n_("START")),
    ("select", n_("SELECT")),
    ("up", n_("D-PAD UP")),
    ("down", n_("D-PAD DOWN")),
    ("left", n_("D-PAD LEFT")),
    ("right", n_("D-PAD RIGHT")),
    ("pageup", n_("LEFT SHOULDER")),
    ("pagedown", n_("RIGHT SHOULDER")),
    ("l2", n_("LEFT TRIGGER")),
    ("r2", n_("RIGHT TRIGGER")),
    ("l3", n_("LEFT STICK PRESS")),
    ("r3", n_("RIGHT STICK PRESS")),
];

/// The row label of HOTKEY + `button`.
pub fn hotkey_label(button: &str) -> String {
    let name = KEYS_LABELS
        .iter()
        .find(|(code, _)| *code == button)
        .map_or(button, |(_, name)| tr(name));
    format!("{} + {name}", tr("HOTKEY"))
}

/// One HOTKEY + button row's choices (name, value, selected):
/// DEFAULT (<default action>), NONE, then every action.
pub fn joystick_hotkey_choices(hotkey: &Hotkey, values: &[String]) -> Vec<(String, String, bool)> {
    // build the default label
    let default_label = if hotkey.default_action.is_empty() {
        tr("NONE").to_owned()
    } else {
        action_label(&hotkey.default_action)
    };

    let mut choices = vec![
        (
            format!("{} ({default_label})", tr("DEFAULT")),
            "default".to_owned(),
            hotkey.default_action == hotkey.action,
        ),
        (
            tr("NONE").to_owned(),
            "none".to_owned(),
            !hotkey.default_action.is_empty() && hotkey.action.is_empty(),
        ),
    ];

    // add known hotkeys
    for value in values {
        choices.push((
            action_label(value),
            value.clone(),
            !hotkey.action.is_empty()
                && hotkey.default_action != hotkey.action
                && hotkey.action == *value,
        ));
    }
    choices
}

/// `openControllersHotkeys`: JOYSTICKS HOTKEYS.
pub(super) fn open_controllers_hotkeys() {
    let mut s = GuiSettings::new(tr("JOYSTICKS HOTKEYS"));

    let hotkeys = api_system::get_joysticks_hotkeys();
    let hotkeys_values = api_system::get_joysticks_hotkeys_values();
    let mut btns_elts = Vec::new();

    for hotkey in &hotkeys {
        // find the label
        let label = hotkey_label(&hotkey.button);
        let btn = OptionListComponent::<String>::new(&label, false);
        let mut initial = None;
        for (name, value, selected) in joystick_hotkey_choices(hotkey, &hotkeys_values) {
            if selected {
                initial = Some(value.clone());
            }
            btn.borrow_mut().add(&name, value, selected);
        }
        s.add_with_label(&label, btn.clone());
        btns_elts.push((btn, initial));
    }

    s.add_save_func(move || {
        let selected: Vec<String> = btns_elts
            .iter()
            .map(|(b, _)| b.borrow().get_selected())
            .collect();

        // Batocera bug fixed: every close of the menu wrote the user's
        // hotkeys file (`/userdata/system/configs/hotkeys.keys`), freezing
        // the actions shown as DEFAULT to the current defaults; it is
        // written when a choice changed
        let changed = btns_elts
            .iter()
            .zip(&selected)
            .any(|((_, initial), sel)| initial.as_ref() != Some(sel));
        if !changed {
            return;
        }

        let vals: Vec<Hotkey> = hotkeys
            .iter()
            .zip(&selected)
            .map(|(h, action)| Hotkey {
                button: h.button.clone(),
                action: action.clone(),
                default_action: String::new(),
            })
            .collect();
        api_system::set_joysticks_hotkeys(&vals);

        // change the control center key for es too
        if let Some((h, _)) = hotkeys
            .iter()
            .zip(&selected)
            .find(|(_, action)| *action == "controlcenter")
        {
            settings::set_string(HOTKEY_CONTROLCENTER, &h.button);
            settings::save_file();
        }
    });

    window::push_gui(gui_component::make(s));
}

/// `HOTKEY_CONTROLCENTER`: the button that, with HOTKEY, opens Batocera's
/// control center.
pub const HOTKEY_CONTROLCENTER: &str = "HOTKEY_CONTROLCENTER";

thread_local! {
    /// `hotkeyPressed` of Batocera's main loop.
    static HOTKEY_PRESSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Batocera's main loop "global hotkeys" (a Batocera installation): a
/// button of player 1's pad, HOTKEY held, mapped to the
/// `HOTKEY_CONTROLCENTER` button shows the control center (when
/// `batocera-controlcenter` does it: blocking, as Batocera's `system()`);
/// whether the event was taken.
///
/// Cost: a map lookup per joystick button event.
pub fn control_center_event(event: &crate::core::backend::Event) -> bool {
    use crate::core::backend::Event;
    use crate::core::input_config::{Input, InputType};
    use crate::core::input_manager;

    let (which, button, pressed) = match *event {
        Event::JoyButtonDown { which, button } => (which, button, true),
        Event::JoyButtonUp { which, button } => (which, button, false),
        _ => return false,
    };
    let Some(config) = input_manager::get_input_config_by_device(which) else {
        return false;
    };
    // Find first player controller info
    let players = input_manager::last_known_players_device_indexes();
    let Some(Some(player)) = players.first() else {
        return false;
    };
    if config.get_device_id() != player.device_id {
        return false;
    }

    let input = Input::new(
        which,
        InputType::Button,
        i32::from(button),
        i32::from(pressed),
        false,
    );
    if config.is_mapped_to("hotkey", input) {
        HOTKEY_PRESSED.with(|h| h.set(input.value != 0));
    }

    if HOTKEY_PRESSED.with(std::cell::Cell::get)
        && input.value != 0
        && config.is_mapped_to(&settings::get_string(HOTKEY_CONTROLCENTER), input)
    {
        HOTKEY_PRESSED.with(|h| h.set(false));
        open_control_center();
        return true;
    }
    false
}

/// Batocera's control center: on this window, else (several screens, or no
/// description of it) by the system's program.
fn open_control_center() {
    #[cfg(not(feature = "mister-system"))]
    if crate::app::control_center::toggle_in_process() {
        return;
    }
    api_system::launch_controlcenter();
}

/// `openGlobalHotkeys`: GLOBAL HOTKEYS.
pub(super) fn open_global_hotkeys() {
    let s = GuiSettings::new(tr("GLOBAL HOTKEYS"));
    let menu = s.menu().clone();
    let saves = s.save_handle();
    initialize_global_hotkeys(&menu, &saves);
    window::push_gui(gui_component::make(s));
}

/// The choices of a global hotkey: NONE, then every action.
pub fn global_hotkey_choices(
    hotkey: &GlobalHotkey,
    values: &[String],
) -> Vec<(String, String, bool)> {
    let mut choices = vec![(
        tr("NONE").to_owned(),
        "none".to_owned(),
        hotkey.action.is_empty(),
    )];
    // add known hotkeys
    for value in values {
        choices.push((action_label(value), value.clone(), hotkey.action == *value));
    }
    choices
}

/// `initializeGlobalHotkeys(window, s)`: DECLARE A NEW GLOBAL HOTKEY, then
/// the hotkeys device by device; saving removes those set to NONE and sets
/// the others changed.
fn initialize_global_hotkeys(menu: &Rc<RefCell<MenuComponent>>, saves: &Rc<SaveFuncs>) {
    // save the current step to avoid loosing information, will do nothing
    // the first time while there is no save function
    saves.save();
    menu.borrow_mut().clear();

    let (weak_menu, weak_saves) = (Rc::downgrade(menu), Rc::downgrade(saves));
    menu.borrow_mut().add_entry(
        tr("DECLARE A NEW GLOBAL HOTKEY"),
        false,
        Some(Rc::new(move || {
            declare_global_hotkey(weak_menu.clone(), weak_saves.clone());
        })),
        false,
        false,
        "",
        true,
    );

    let hotkeys = api_system::get_global_hotkeys();
    let values = api_system::get_global_hotkeys_values();
    let mut current_device = String::new();
    let mut elts = Vec::new();

    for hotkey in &hotkeys {
        if current_device != hotkey.device_fancy_name {
            current_device.clone_from(&hotkey.device_fancy_name);
            menu.borrow_mut().add_group(&current_device, false, true);
        }

        let elt = OptionListComponent::<String>::new(&hotkey.key, false);
        let mut initial = None;
        for (name, value, selected) in global_hotkey_choices(hotkey, &values) {
            if selected {
                initial = Some(value.clone());
            }
            elt.borrow_mut().add(&name, value, selected);
        }
        menu.borrow_mut()
            .add_with_label(&hotkey.key, elt.clone(), false, true);
        elts.push((elt, initial));
    }

    // reset the save function
    saves.clear();
    saves.add(Rc::new(move || {
        for (hotkey, (elt, initial)) in hotkeys.iter().zip(&elts) {
            let selected = elt.borrow().get_selected();
            if selected == "none" {
                // save save time, we do cleaning of none values
                api_system::remove_global_hotkey(&hotkey.device_config, &hotkey.key);
            } else if initial.as_ref() != Some(&selected) {
                api_system::set_global_hotkey(&hotkey.device_config, &hotkey.key, &selected);
            }
        }
    }));
}

/// `declareGlobalHotkey`: 4 s to press the new hotkey twice (behind the
/// busy popup); a single key found is added (its action NONE) and the
/// menu rebuilt.
fn declare_global_hotkey(menu: Weak<RefCell<MenuComponent>>, saves: Weak<SaveFuncs>) {
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("YOU'VE 4 SECONDS TO PRESS EXACTLY 2 TIMES THE GLOBAL HOTKEY"),
        runner::carry(|| {
            let res = api_system::detect_global_hotkeys();
            if let [hotkey] = res.as_slice() {
                api_system::set_global_hotkey(&hotkey.device_config, &hotkey.key, "none");
            }
            res.len()
        })
        .into_loading(),
        Some(Box::new(move |ret: usize| match ret {
            1 => {
                if let (Some(menu), Some(saves)) = (menu.upgrade(), saves.upgrade()) {
                    initialize_global_hotkeys(&menu, &saves);
                }
            }
            0 => window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                "NO GLOBAL HOTKEY DETECTED",
            )))),
            _ => window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                "MORE THAN ONE GLOBAL HOTKEY DETECTED",
            )))),
        })),
    )));
}

/// `openTrackballSpinners` (upstream aa9c7d8b): TRACKBALLS AND SPINNERS.
pub(super) fn open_trackball_spinners() {
    let s = GuiSettings::new(tr("TRACKBALLS AND SPINNERS"));
    let menu = s.menu().clone();
    initialize_trackball_spinners(&menu);
    window::push_gui(gui_component::make(s));
}

/// The label of a known trackball or spinner: its name, `- USER DEFINED`
/// added for one the user declared (which A offers to remove).
#[must_use]
pub fn trackball_spinner_label(device: &TrackballSpinner) -> String {
    if device.source == "user" {
        format!("{} - {}", device.name, tr("USER DEFINED"))
    } else {
        device.name.clone()
    }
}

/// `initializeTrackballSpinners(window, s)`: DECLARE A NEW TRACKBALL,
/// DECLARE A NEW SPINNER, then the known TRACKBALLS and SPINNERS (a
/// group each, when there are some).
fn initialize_trackball_spinners(menu: &Rc<RefCell<MenuComponent>>) {
    menu.borrow_mut().clear();
    for (label, kind) in [
        (tr("DECLARE A NEW TRACKBALL"), "trackball"),
        (tr("DECLARE A NEW SPINNER"), "spinner"),
    ] {
        let weak = Rc::downgrade(menu);
        menu.borrow_mut().add_entry(
            label,
            false,
            Some(Rc::new(move || {
                declare_trackball_spinners(weak.clone(), kind);
            })),
            false,
            false,
            "",
            true,
        );
    }

    let devices = api_system::get_trackball_spinners();
    for (kind, group, question) in [
        (
            "trackball",
            tr("TRACKBALLS"),
            tr("DO YOU WANT TO REMOVE THIS TRACKBALL"),
        ),
        (
            "spinner",
            tr("SPINNERS"),
            tr("DO YOU WANT TO REMOVE THIS SPINNER"),
        ),
    ] {
        let mut group_set = false;
        for device in devices.iter().filter(|d| d.kind == kind) {
            if !group_set {
                group_set = true;
                menu.borrow_mut().add_group(group, false, true);
            }
            let action: Option<Rc<dyn Fn()>> = (device.source == "user").then(|| {
                let (weak, key) = (Rc::downgrade(menu), device.key.clone());
                Rc::new(move || confirm_trackball_spinner_removal(weak.clone(), &key, question))
                    as Rc<dyn Fn()>
            });
            menu.borrow_mut().add_entry(
                &trackball_spinner_label(device),
                false,
                action,
                false,
                false,
                "",
                true,
            );
        }
    }
}

/// A user-defined device chosen: removed after YES, the menu rebuilt.
fn confirm_trackball_spinner_removal(
    menu: Weak<RefCell<MenuComponent>>,
    key: &str,
    question: &str,
) {
    let key = key.to_owned();
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        question,
        tr("NO"),
        Some(Rc::new(|| {})),
        tr("YES"),
        Some(Rc::new(move || {
            api_system::remove_trackball_spinners(&key);
            if let Some(menu) = menu.upgrade() {
                initialize_trackball_spinners(&menu);
            }
        })),
        "",
        None,
    )));
}

/// `declareTrackballSpinners`: 8 s to move the device (behind the busy
/// popup), then the menu rebuilt.
///
/// Batocera bug fixed: Batocera rebuilt the menu on the popup's worker
/// thread; here the detection runs there and the menu is rebuilt on the
/// UI thread when it ends.
fn declare_trackball_spinners(menu: Weak<RefCell<MenuComponent>>, kind: &'static str) {
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("YOU'VE 8 SECONDS TO MOVE THE DEVICE AS MUCH AS POSSIBLE"),
        runner::carry(move || {
            api_system::detect_trackball_spinners(kind);
            true
        })
        .into_loading(),
        Some(Box::new(move |_: bool| {
            if let Some(menu) = menu.upgrade() {
                initialize_trackball_spinners(&menu);
            }
        })),
    )));
}

/// `openKeyboardtopads`: the keyboards `keyboardToPads` handles, each
/// opening its editor.
pub(super) fn open_keyboardtopads() {
    let mut s = GuiSettings::new_tabbed(tr("KEYBOARDTOPADS"));

    let keyboardtopads = api_system::get_keyboardtopads();
    if keyboardtopads.is_empty() {
        s.add_entry(
            tr("NO DEVICE FOUND (JAMMASD, IPAC, ...)"),
            false,
            None,
            false,
            false,
        );
    } else {
        for ktp in keyboardtopads {
            let name = ktp.name.clone();
            s.add_entry(
                &name,
                false,
                Some(Rc::new(move || gui_keyboardtopads::open(ktp.clone()))),
                false,
                false,
            );
        }
    }

    window::push_gui(gui_component::make(s));
}

#[cfg(test)]
mod tests;
