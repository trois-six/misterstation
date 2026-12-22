//! Port of `es-core/src/InputManager.{h,cpp}`.
//!
//! ES's singleton (`InputManager::getInstance()`) is thread-local state
//! behind the module functions (`input_manager::parse_event(&ev)`). No
//! borrow of that state is held while a GUI is called (`window::input`,
//! `window::text_input`), so GUIs may call back into this module while
//! handling an event (`GuiInputConfig` writing its config,
//! `GuiDetectDevice` counting joysticks, `Window::input` reading the
//! modifier state).
//!
//! # SDL and the event source
//!
//! ES talks to SDL directly: `init` initializes the joystick subsystem,
//! `deinit` quits it, and `main.cpp` pumps `SDL_PollEvent` /
//! `SDL_WaitEventTimeout`. Here the platform layer creates the event
//! source ([`crate::core::backend::create`]) and hands it over:
//!
//! * [`init`]`(events)` takes ownership of a fresh [`EventSource`] (the
//!   joystick subsystem SDL starts in ES's `init`);
//! * [`deinit`] closes the joysticks, calls [`EventSource::shutdown`]
//!   (`SDL_JoystickEventState(SDL_DISABLE)` +
//!   `SDL_QuitSubSystem(SDL_INIT_JOYSTICK)`) and gives the source back;
//!   the caller drops it, and creates a new one for the next [`init`]
//!   (`FileData::launchGame`: `deinit`, run the game, `init`);
//! * [`poll_event`] / [`wait_event_timeout`] are `SDL_PollEvent` /
//!   `SDL_WaitEventTimeout` for the main loop; [`push_event`] is
//!   `SDL_PushEvent`, and [`push_event_from_any_thread`] its thread-safe
//!   form for libCEC's callbacks (`SDL_USER_CECBUTTONDOWN` / `UP`, here
//!   [`Event::CecButtonDown`] / [`Event::CecButtonUp`]);
//!   [`get_mod_state`] is `SDL_GetModState`;
//!   [`start_text_input`] / [`stop_text_input`] /
//!   [`is_text_input_active`] are `SDL_StartTextInput` /
//!   `SDL_StopTextInput` / `SDL_IsTextInputActive`. Text input starts
//!   enabled like SDL's (`SDL_VideoInit` starts it), and its state
//!   survives `deinit` / `init` like SDL's video subsystem does.
//!
//! # Additions
//!
//! * Batocera keeps each joystick's device index and device path
//!   (`SDL_JoystickPathForIndex`, else `<index>@<guid>`); [`init`]
//!   registers [`configured_joysticks`] as the provider of the players'
//!   controllers (`%CONTROLLERSCONFIG%`, `file_data::controllers`). It is
//!   only called when a launch command asks for them.
//! * MiSTer mode (feature `mister-system`, system menus on): a joystick
//!   added without ES configuration takes the one Main_MiSTer's mapping
//!   file gives, when complete, and it is saved to `es_input.cfg`
//!   ([`mister_map`]).
//! * Batocera's other input features (I3, I4, I6, I7, I11, I14, M24):
//!   `es_input.cfg` looked up by GUID and name first, then in a system-wide
//!   `es_input.cfg` next to the binary; unknown pads configured from their
//!   GameController mapping ([`sdl_mapping`]); "connected" /
//!   "disconnected" toasts; the players' assignment and the
//!   `FirstJoystickOnly` filter; trigger axes resting at their minimum;
//!   wheels and the USB / Bluetooth parent from udev's database
//!   ([`sysfs`]); the fixed configurations of the light guns and the mouse.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use super::backend::keycodes::{SDLK_BACKSPACE, SDLK_F4, SDLK_KP_ENTER, SDLK_RETURN};
#[cfg(test)]
use super::backend::keycodes::{
    SDLK_DOWN, SDLK_ESCAPE, SDLK_F1, SDLK_F2, SDLK_LEFT, SDLK_LEFTBRACKET, SDLK_RIGHT,
    SDLK_RIGHTBRACKET, SDLK_UP,
};
use super::backend::{Event, EventSource, JoystickId, JoystickInfo};
use super::cec_input;
use super::input_config::{
    DEVICE_CEC, DEVICE_GUN, DEVICE_KEYBOARD, DEVICE_MOUSE, Input, InputConfig, InputType,
};
use super::platform;
use super::scripting;
use super::settings;
#[cfg(any(feature = "cec", test))]
use super::test_lock;
use super::utils::file_system_util;
use super::utils::pugixml::{XmlDocument, XmlNode, XmlNodeType, XmlParseResult};
use super::utils::xml_writer::{Document, Element};
use super::window;

const KEYBOARD_GUID_STRING: &str = "-1";
const CEC_GUID_STRING: &str = "-2";
const GUN_GUID_STRING: &str = "-4";

// SO HEY POTENTIAL POOR SAP WHO IS TRYING TO MAKE SENSE OF ALL THIS (by which I mean my future self)
// There are like four distinct IDs used for joysticks (crazy, right?)
// 1. Device index - this is the "lowest level" identifier, and is just the Nth joystick plugged in to the system (like /dev/js#).
//    It can change even if the device is the same, and is only used to open joysticks (required to receive SDL events).
// 2. SDL_JoystickID - this is an ID for each joystick that is supposed to remain consistent between plugging and unplugging.
//    ES doesn't care if it does, though.
// 3. "Device ID" - this is something I made up and is what InputConfig's getDeviceID() returns.
//    This is actually just an SDL_JoystickID (also called instance ID), but -1 means "keyboard" instead of "error."
// 4. Joystick GUID - this is some squashed version of joystick vendor, version, and a bunch of other device-specific things.
//    It should remain the same across runs of the program/system restarts/device reordering and is what I use to identify which joystick to load.

/// `InputManager::DEADZONE`.
pub const DEADZONE: i32 = 23000;

/// The members of ES's `InputManager`, plus the SDL state ES reaches
/// through SDL calls (event source, pushed events, text input flag).
struct InputManagerState {
    /// The SDL joystick subsystem and event queue.
    events: Option<Box<dyn EventSource>>,
    /// `mJoysticks`: what `SDL_JoystickOpen` returned.
    joysticks: BTreeMap<JoystickId, JoystickInfo>,
    /// `mInputConfigs`.
    input_configs: BTreeMap<JoystickId, Rc<InputConfig>>,
    /// `mKeyboardInputConfig`.
    keyboard_input_config: Option<Rc<InputConfig>>,
    /// `mCECInputConfig`.
    cec_input_config: Option<Rc<InputConfig>>,
    /// `mPrevAxisValues`.
    prev_axis_values: BTreeMap<JoystickId, Vec<i32>>,
    /// The controller tester is open ([`set_testing`]).
    testing: bool,
    /// `SDL_IsTextInputActive()`.
    text_input_active: bool,
    /// Events pushed with `SDL_PushEvent`, not polled yet.
    pushed_events: VecDeque<Event>,
    /// Batocera's `InputConfig::getDeviceIndex` / `getDevicePath` of each
    /// open joystick.
    devices: BTreeMap<JoystickId, DeviceSlot>,
    /// The Sinden joysticks left to the gun manager (their instance ids):
    /// logged once, not again at the "device added" event SDL and the evdev
    /// source send for a joystick present at startup.
    gun_joysticks: Vec<JoystickId>,
    /// Configurations read from Main_MiSTer's mappings while `init` opens
    /// the joysticks, saved once `init` is done (`writeDeviceConfig`
    /// needs an initialized manager).
    pending_writes: Vec<Rc<InputConfig>>,
    /// Batocera's `mJoysticksInitialValues`: the resting value of each axis
    /// (Batocera's key `<axis>@<GUID>`), taken when a pad of that GUID is
    /// first opened and kept for the session (I11). Kept per GUID, indexed
    /// by axis, so an axis event looks it up without building the key
    /// (wave 6, H: one allocation per axis event less).
    axis_initial_values: BTreeMap<String, Vec<i32>>,
    /// Batocera's `mGunInputConfig` and `mMouseButtonsInputConfig`: fixed
    /// configurations, not read from `es_input.cfg`.
    gun_input_config: Option<Rc<InputConfig>>,
    mouse_input_config: Option<Rc<InputConfig>>,
    /// Batocera's `m_lastKnownPlayersDeviceIndexes`: the joystick of each
    /// player, recomputed on hotplug and when the assignment changes.
    last_known_players: Vec<Option<PlayerDeviceInfo>>,
    /// Changed whenever `last_known_players` changes (see
    /// [`players_generation`]).
    players_generation: u32,
}

/// Batocera's `PlayerDeviceInfo`: the joystick a player was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerDeviceInfo {
    /// The SDL device index.
    pub index: i32,
    /// The joystick's instance id (ES's device id).
    pub device_id: JoystickId,
    /// udev's `ID_INPUT_WHEEL`.
    pub is_wheel: bool,
}

/// Where an open joystick was found.
#[derive(Debug, Clone)]
struct DeviceSlot {
    /// The SDL device index it was opened with.
    index: i32,
    /// `SDL_JoystickPathForIndex`, or Batocera's `<index>@<guid>` (index
    /// on four digits) when the source does not know it.
    path: String,
    /// Batocera's `getSortDevicePath`: the USB or Bluetooth parent of the
    /// device in sysfs, else `path`.
    sort_path: String,
    /// Batocera's `isWheel`: udev's `ID_INPUT_WHEEL`.
    is_wheel: bool,
}

thread_local! {
    static INSTANCE: RefCell<InputManagerState> = RefCell::new(InputManagerState {
        events: None,
        joysticks: BTreeMap::new(),
        input_configs: BTreeMap::new(),
        keyboard_input_config: None,
        cec_input_config: None,
        prev_axis_values: BTreeMap::new(),
        testing: false,
        text_input_active: true,
        pushed_events: VecDeque::new(),
        devices: BTreeMap::new(),
        gun_joysticks: Vec::new(),
        pending_writes: Vec::new(),
        axis_initial_values: BTreeMap::new(),
        gun_input_config: None,
        mouse_input_config: None,
        last_known_players: Vec::new(),
        players_generation: 0,
    });
}

/// Borrows the state for a bookkeeping operation. Never call a GUI (or
/// anything that may call back into this module) from `f`.
fn with<R>(f: impl FnOnce(&mut InputManagerState) -> R) -> R {
    INSTANCE.with(|s| f(&mut s.borrow_mut()))
}

/// `init`: takes the event source created by the platform layer, opens the
/// joysticks already present and loads the keyboard and CEC configs.
pub fn init(mut events: Box<dyn EventSource>) {
    if initialized() {
        drop(deinit());
    }
    // Degauss: duplicate presses dropped, off by default
    super::backend::debounce::set_enabled(settings::get_bool(super::backend::debounce::SETTING));

    // SDL_HINT_JOYSTICK_ALLOW_BACKGROUND_EVENTS, SDL_HINT_JOYSTICK_HIDAPI,
    // SDL_InitSubSystem(SDL_INIT_JOYSTICK) and SDL_JoystickEventState
    // are the platform layer's job: `events` is already set up.
    with(|s| {
        // a new source starts with text input on, like SDL's video init
        if !s.text_input_active {
            events.set_text_input(false);
        }
        s.events = Some(events);
    });

    // first, open all currently present joysticks
    let num_joysticks = with(|s| s.events.as_mut().map_or(0, |e| e.num_joysticks()));
    for i in 0..num_joysticks {
        add_joystick_by_device_index(i);
    }

    let keyboard = Rc::new(InputConfig::new(
        DEVICE_KEYBOARD,
        "Keyboard",
        KEYBOARD_GUID_STRING,
    ));
    with(|s| s.keyboard_input_config = Some(keyboard.clone()));
    load_input_config(&keyboard);

    // SDL_USER_CECBUTTONDOWN = SDL_RegisterEvents(2);
    // SDL_USER_CECBUTTONUP   = SDL_USER_CECBUTTONDOWN + 1;
    // are the fixed `Event::CecButtonDown` / `Event::CecButtonUp`
    cec_input::init();
    let cec = Rc::new(InputConfig::new(DEVICE_CEC, "CEC", CEC_GUID_STRING));
    with(|s| s.cec_input_config = Some(cec.clone()));
    load_input_config(&cec);

    // Batocera: the guns' and the mouse's fixed configurations
    let gun = Rc::new(InputConfig::new(DEVICE_GUN, "Gun", GUN_GUID_STRING));
    load_default_gun_config(&gun);
    // Mouse input, hardcoded not configurable with es_input.cfg
    let mouse = Rc::new(InputConfig::new(DEVICE_MOUSE, "Mouse", CEC_GUID_STRING));
    let button = |id| Input::new(DEVICE_MOUSE, InputType::Button, id, 1, true);
    mouse.map_input(super::input_config::button_ok(), button(1));
    mouse.map_input(super::input_config::button_back(), button(3));
    with(|s| {
        s.gun_input_config = Some(gun);
        s.mouse_input_config = Some(mouse);
    });

    // configurations read from Main_MiSTer's mappings (or a GameController
    // mapping) while opening
    for config in with(|s| std::mem::take(&mut s.pending_writes)) {
        write_device_config(&config);
    }

    compute_last_known_players_device_indexes();

    // Batocera: the players' controllers of `%CONTROLLERSCONFIG%`
    crate::app::file_data::controllers::set_provider(Box::new(configured_joysticks));

    // Batocera: the light guns present now
    super::gun_manager::init();
}

/// `loadDefaultGunConfig`: the guns' d-pad (`BTN_5`..`BTN_8`), start
/// (`BTN_MIDDLE`) and select (`BTN_1`) buttons, as evdev key codes.
fn load_default_gun_config(cfg: &InputConfig) {
    use super::gun_manager::codes::{BTN_1, BTN_5, BTN_6, BTN_7, BTN_8, BTN_MIDDLE};
    let button = |id| Input::new(DEVICE_GUN, InputType::Button, i32::from(id), 1, true);
    cfg.clear();
    cfg.map_input("up", button(BTN_5));
    cfg.map_input("down", button(BTN_6));
    cfg.map_input("left", button(BTN_7));
    cfg.map_input("right", button(BTN_8));
    cfg.map_input("start", button(BTN_MIDDLE));
    cfg.map_input("select", button(BTN_1));
}

/// A Sinden's joystick, left to the gun manager: closed, logged the first
/// time only (`InputManagerState::gun_joysticks`).
fn leave_to_gun_manager(joy: &JoystickInfo, id: i32) {
    let joy_id = joy.instance_id;
    let known = with(|s| {
        if let Some(events) = s.events.as_mut() {
            events.close_joystick(joy_id);
        }
        if s.gun_joysticks.contains(&joy_id) {
            return true;
        }
        s.gun_joysticks.push(joy_id);
        false
    });
    if !known {
        log::info!(
            "Joystick '{}' (device index: {id}) is a Sinden light gun: left to the gun manager",
            joy.name
        );
    }
}

/// `addJoystickByDeviceIndex`. Returns the joystick's name and whether
/// it is a wheel when it was not open yet (Batocera's "connected" toast),
/// `None` otherwise.
fn add_joystick_by_device_index(id: i32) -> Option<(String, bool)> {
    debug_assert!(id > -1);

    // open joystick & add to our list
    let Some(joy) = with(|s| s.events.as_mut().and_then(|e| e.open_joystick(id))) else {
        // ES asserts the joystick could be opened
        return None;
    };

    // a Sinden's joystick (its joystick mode) is the gun manager's light
    // gun, not a pad: no player, no toast, no configuration (Main_MiSTer's
    // menu map for the gun would make it one); outside a Batocera
    // installation, whose rules make the gun's raw nodes a virtual gun
    if light_guns::is_sinden_ids(joy.vendor, joy.product)
        && !crate::core::installation::is_batocera()
    {
        leave_to_gun_manager(&joy, id);
        return None;
    }

    // add it to our list so we can close it again later
    let joy_id = joy.instance_id;

    // create the InputConfig
    let config = Rc::new(InputConfig::new(joy_id, &joy.name, &joy.guid));

    // add Vendor and Product IDs
    config.set_vendor_id(joy.vendor);
    config.set_product_id(joy.product);

    let (name, guid, num_axes) = (joy.name.clone(), joy.guid.clone(), joy.num_axes);
    // Batocera: if SDL_JoystickPathForIndex does not exist, store a value
    // containing index + guid
    let path = with(|s| s.events.as_mut().and_then(|e| e.joystick_path(id)))
        .unwrap_or_else(|| format!("{id:04}@{guid}"));
    // the USB / Bluetooth parent and udev's wheel flag (a few sysfs reads
    // per hotplug, only for `/dev/input/eventN` paths)
    let parent = sysfs::parent_sys_path(&path);
    let sort_path = if parent.is_empty() {
        path.clone()
    } else {
        parent
    };
    let is_wheel = sysfs::is_wheel(&path);
    let is_new = with(|s| {
        let is_new = !s.input_configs.contains_key(&joy_id);
        s.devices.insert(
            joy_id,
            DeviceSlot {
                index: id,
                path,
                sort_path,
                is_wheel,
            },
        );
        // Batocera (I11): the resting value of each axis, the first time a
        // pad of this GUID is seen
        // (the axes of a GUID are always added from 0, so the ones not seen
        // yet are those past the end of its list)
        if !s.axis_initial_values.contains_key(&guid) {
            s.axis_initial_values.insert(guid.clone(), Vec::new());
        }
        if let Some(values) = s.axis_initial_values.get_mut(&guid) {
            for axis in values.len() as i32..num_axes.max(0) {
                let value = s
                    .events
                    .as_mut()
                    .map_or(0, |e| i32::from(e.joystick_axis(joy_id, axis)));
                values.push(value);
            }
        }
        s.joysticks.insert(joy_id, joy);
        s.input_configs.insert(joy_id, config.clone());
        is_new
    });

    if !load_input_config(&config) {
        let from = if read_main_mapping(&config) {
            Some("Main_MiSTer's mapping")
        } else if let Some(mapping) = with(|s| {
            s.events
                .as_mut()
                .and_then(|e| e.game_controller_mapping(id))
        })
        .or_else(|| sdl_mapping::mapping_from_files(&guid))
            && sdl_mapping::load_from_sdl_mapping(&config, &mapping)
        {
            Some("SDL Game Controller mapping")
        } else {
            None
        };
        if let Some(from) = from {
            log::info!(
                "Added joystick '{name}' configured from {from} (GUID: {guid}, instance ID: {joy_id}, device index: {id})."
            );
            if initialized() {
                write_device_config(&config);
            } else {
                with(|s| s.pending_writes.push(config.clone()));
            }
        } else {
            log::info!(
                "Added unconfigured joystick '{name}' (GUID: {guid}, instance ID: {joy_id}, device index: {id})."
            );
        }
    } else {
        log::info!("Added known joystick '{name}' (instance ID: {joy_id}, device index: {id})");
    }

    // set up the prevAxisValues
    let num_axes = usize::try_from(num_axes).unwrap_or(0);
    with(|s| s.prev_axis_values.insert(joy_id, vec![0; num_axes])); //initialize array to 0

    is_new.then_some((name, is_wheel))
}

/// MiSTer mode: fills the configuration of a joystick ES does not know
/// from Main_MiSTer's mapping file (see [`mister_map::read_main_mapping`]).
#[cfg(any(feature = "mister-system", test))]
fn read_main_mapping(config: &InputConfig) -> bool {
    mister_map::read_main_mapping(config)
}

#[cfg(not(any(feature = "mister-system", test)))]
fn read_main_mapping(_config: &InputConfig) -> bool {
    false
}

/// The event node and capabilities of an open joystick, when the event
/// source knows them (evdev); see [`EventSource::joystick_device`].
pub fn joystick_device(
    id: JoystickId,
) -> Option<(std::path::PathBuf, super::backend::evdev::DeviceCaps)> {
    with(|s| s.events.as_mut()?.joystick_device(id))
}

/// The configured joysticks, for Batocera's players' controllers
/// (`computePlayersConfigs`' `availableConfigured`): device index, GUID,
/// name, device path, button, hat and axis counts and configuration.
pub fn configured_joysticks() -> Vec<crate::app::file_data::controllers::PlayerDevice> {
    use crate::app::file_data::controllers::PlayerDevice;
    with(|s| {
        s.input_configs
            .iter()
            .filter(|(_, config)| config.is_configured())
            .filter_map(|(id, config)| {
                let joy = s.joysticks.get(id)?;
                let slot = s.devices.get(id)?;
                Some(PlayerDevice {
                    index: slot.index,
                    guid: config.get_device_guid_string().to_owned(),
                    name: config.get_device_name().to_owned(),
                    path: slot.sort_path.clone(),
                    device_path: slot.path.clone(),
                    nb_buttons: joy.num_buttons,
                    nb_hats: joy.num_hats,
                    nb_axes: joy.num_axes,
                    config: Some(config.clone()),
                })
            })
            .collect()
    })
}

/// Whether joystick `device_index` is open already (the source knows its
/// instance id without opening it).
fn is_open_device_index(device_index: i32) -> bool {
    with(|s| {
        let id = s
            .events
            .as_mut()
            .and_then(|e| e.joystick_instance_id(device_index));
        id.is_some_and(|id| s.joysticks.contains_key(&id))
    })
}

/// `removeJoystickByJoystickID`. Returns the name of the removed
/// joystick's configuration and whether it was a wheel (Batocera's
/// "disconnected" toast).
fn remove_joystick_by_joystick_id(joy_id: JoystickId) -> Option<(String, bool)> {
    debug_assert!(joy_id != -1);

    with(|s| {
        // delete old prevAxisValues
        s.prev_axis_values.remove(&joy_id);

        // delete old InputConfig
        let config = s.input_configs.remove(&joy_id);
        let slot = s.devices.remove(&joy_id);

        // close the joystick
        if let Some(joy) = s.joysticks.remove(&joy_id) {
            log::info!("Removed joystick '{}' (instance ID: {joy_id})", joy.name);
            if let Some(events) = s.events.as_mut() {
                events.close_joystick(joy_id);
            }
        }
        config.map(|c| {
            (
                c.get_device_name().to_owned(),
                slot.is_some_and(|d| d.is_wheel),
            )
        })
    })
}

/// `deinit`: closes the joysticks, drops the configs and shuts the event
/// source down (`SDL_QuitSubSystem(SDL_INIT_JOYSTICK)`). Returns the
/// source, now shut down, for the platform layer to drop; `None` if the
/// input manager was not initialized.
pub fn deinit() -> Option<Box<dyn EventSource>> {
    if !initialized() {
        return None;
    }

    with(|s| {
        if let Some(events) = s.events.as_mut() {
            for &id in s.joysticks.keys() {
                events.close_joystick(id);
            }
        }
        s.joysticks.clear();
        s.input_configs.clear();
        s.devices.clear();
        s.pending_writes.clear();
        s.prev_axis_values.clear();
        s.keyboard_input_config = None;
        s.cec_input_config = None;
        s.gun_input_config = None;
        s.mouse_input_config = None;
        set_last_known_players(s, Vec::new());
    });

    cec_input::deinit();
    super::gun_manager::deinit();

    // SDL_JoystickEventState(SDL_DISABLE); SDL_QuitSubSystem(SDL_INIT_JOYSTICK);
    let mut events = with(|s| s.events.take());
    if let Some(events) = events.as_mut() {
        events.shutdown();
    }
    events
}

/// The instance ids (ES's device ids) of the open joysticks, in
/// increasing order.
pub fn joystick_ids() -> Vec<JoystickId> {
    with(|s| s.joysticks.keys().copied().collect())
}

/// `getNumJoysticks`.
pub fn get_num_joysticks() -> i32 {
    with(|s| s.joysticks.len() as i32)
}

/// `getAxisCountByDevice`: `-1` for a device that is not an open joystick
/// (`SDL_JoystickNumAxes(NULL)`).
pub fn get_axis_count_by_device(id: i32) -> i32 {
    with(|s| s.joysticks.get(&id).map_or(-1, |j| j.num_axes))
}

/// `getButtonCountByDevice`.
pub fn get_button_count_by_device(id: i32) -> i32 {
    if id == DEVICE_KEYBOARD {
        120 //it's a lot, okay.
    } else if id == DEVICE_CEC {
        // ES quirk: guarded by `HAVE_CECLIB`, which is never defined (the
        // libCEC define is `HAVE_LIBCEC`), so CEC always has 0 buttons.
        0
    } else {
        with(|s| s.joysticks.get(&id).map_or(-1, |j| j.num_buttons))
    }
}

/// `getInputConfigByDevice`: `None` where ES returns `NULL`.
pub fn get_input_config_by_device(device: i32) -> Option<Rc<InputConfig>> {
    with(|s| {
        if device == DEVICE_KEYBOARD {
            s.keyboard_input_config.clone()
        } else if device == DEVICE_CEC {
            s.cec_input_config.clone()
        } else if device == DEVICE_MOUSE {
            s.mouse_input_config.clone()
        } else if device == DEVICE_GUN {
            s.gun_input_config.clone()
        } else {
            s.input_configs.get(&device).cloned()
        }
    })
}

/// `window->input(getInputConfigByDevice(device), input)`.
///
/// Batocera's `FirstJoystickOnly` (M24, `Window::input`): when the setting
/// is on, a joystick other than player 1's is ignored (any joystick but
/// device index 0 when no player has one). One settings lookup per
/// joystick input.
fn window_input(device: i32, input: Input) {
    if device >= 0 && !first_joystick_accepts(device) {
        return;
    }
    if let Some(config) = get_input_config_by_device(device) {
        window::input(&config, input);
    }
}

/// Batocera's `getKeyboardKeyId` (07e76e75): keypad Enter acts as Return,
/// unless the keyboard config maps it itself. Remotes that pair as a
/// keyboard send keypad Enter for their OK button.
fn keyboard_key_id(keycode: i32) -> i32 {
    if keycode != SDLK_KP_ENTER {
        return keycode;
    }
    let mapped = get_input_config_by_device(DEVICE_KEYBOARD).is_some_and(|config| {
        !config
            .get_mapped_to(Input::new(
                DEVICE_KEYBOARD,
                InputType::Key,
                SDLK_KP_ENTER,
                1,
                true,
            ))
            .is_empty()
    });
    if mapped { keycode } else { SDLK_RETURN }
}

/// Whether joystick `device` may control ES under `FirstJoystickOnly`.
fn first_joystick_accepts(device: JoystickId) -> bool {
    if !settings::get_bool("FirstJoystickOnly") {
        return true;
    }
    with(|s| {
        if s.testing {
            return true;
        }
        let Some(index) = s.devices.get(&device).map(|d| d.index) else {
            return true;
        };
        match s.last_known_players.first() {
            // Find first player controller info
            Some(Some(player)) => index == player.index,
            // Not found ? Use SDL device index
            _ => index <= 0,
        }
    })
}

/// `parseEvent`: turns an SDL event into `Window::input` /
/// `Window::textInput` calls and handles joystick hotplug. Returns whether
/// the event caused an input.
pub fn parse_event(ev: &Event) -> bool {
    // Batocera: a gun plugged or unplugged (the event source saw
    // `/dev/input` change)
    super::gun_manager::rescan_if_requested();

    let mut caused_event = false;
    match *ev {
        Event::JoyAxisMotion { which, axis, value } => {
            // Batocera (I11): some axes are "full" (from -32768 to 32767),
            // their unpressed state is not 0 (triggers): the value is taken
            // relative to the axis' resting value
            let axis = usize::from(axis);
            let Some((value, prev)) = with(|s| {
                let guid = s.input_configs.get(&which)?.get_device_guid_string();
                let initial = s
                    .axis_initial_values
                    .get(guid)
                    .and_then(|values| values.get(axis))
                    .copied()
                    .unwrap_or(0);
                let value = i32::from(value) - initial;
                let prev = s.prev_axis_values.get_mut(&which)?.get_mut(axis)?;
                Some((value, std::mem::replace(prev, value)))
            }) else {
                return false;
            };

            // ES bug fixed: an axis jumping from + to - (or back) between
            // two reads stayed outside the dead zone, so ES saw no boundary
            // switch and the input was lost (the old direction stayed
            // pressed for the GUIs). The release of the old direction is
            // reported first, as if the axis had gone through the dead
            // zone; the press of the new one follows below.
            let flipped =
                value.abs() > DEADZONE && prev.abs() > DEADZONE && (value > 0) != (prev > 0);
            if flipped {
                window_input(
                    which,
                    Input::new(which, InputType::Axis, axis as i32, 0, false),
                );
            }

            //if it switched boundaries
            if flipped || (value.abs() > DEADZONE) != (prev.abs() > DEADZONE) {
                let norm_value = if value.abs() <= DEADZONE {
                    0
                } else if value > 0 {
                    1
                } else {
                    -1
                };

                window_input(
                    which,
                    Input::new(which, InputType::Axis, axis as i32, norm_value, false),
                );
                caused_event = true;
            }

            caused_event
        }

        Event::JoyButtonDown { which, button } | Event::JoyButtonUp { which, button } => {
            let pressed = matches!(ev, Event::JoyButtonDown { .. });
            window_input(
                which,
                Input::new(
                    which,
                    InputType::Button,
                    i32::from(button),
                    i32::from(pressed),
                    false,
                ),
            );
            true
        }

        Event::JoyHatMotion { which, hat, value } => {
            window_input(
                which,
                Input::new(
                    which,
                    InputType::Hat,
                    i32::from(hat),
                    i32::from(value),
                    false,
                ),
            );
            true
        }

        Event::KeyDown { keycode, repeat } => {
            if keycode == SDLK_BACKSPACE && is_text_input_active() {
                window::text_input("\u{8}");
            }

            if repeat {
                return false;
            }

            if keycode == SDLK_F4 {
                push_event(Event::Quit);
                return false;
            }

            window_input(
                DEVICE_KEYBOARD,
                Input::new(
                    DEVICE_KEYBOARD,
                    InputType::Key,
                    keyboard_key_id(keycode),
                    1,
                    false,
                ),
            );
            true
        }

        Event::KeyUp { keycode } => {
            window_input(
                DEVICE_KEYBOARD,
                Input::new(
                    DEVICE_KEYBOARD,
                    InputType::Key,
                    keyboard_key_id(keycode),
                    0,
                    false,
                ),
            );
            true
        }

        Event::TextInput { ref text } => {
            window::text_input(text);
            // break: not a CEC event either
            false
        }

        Event::JoyDeviceAdded { device_index } => {
            // ES bug fixed: every joystick present at startup also sends
            // a "device added" event (SDL queues one per joystick it finds
            // when the subsystem starts), and ES opened it a second time:
            // the second `SDL_JoystickOpen` took a second reference that
            // removal never released, so an unplugged startup pad stayed
            // open until the next game launch (one file descriptor or
            // joystick record each), and every such event read the input
            // configuration and scanned for guns again. A joystick already
            // open is left as it is.
            if is_open_device_index(device_index) {
                return true;
            }
            let added = add_joystick_by_device_index(device_index); // ev.jdevice.which is a device index
            compute_last_known_players_device_indexes();
            if let Some((name, is_wheel)) = added {
                notify_controller(&name, is_wheel, "connected");
            }
            // a gun may come with a joystick node
            super::gun_manager::rescan();
            true
        }

        Event::JoyDeviceRemoved { which } => {
            with(|s| s.gun_joysticks.retain(|&j| j != which));
            let removed = remove_joystick_by_joystick_id(which); // ev.jdevice.which is an SDL_JoystickID (instance ID)
            compute_last_known_players_device_indexes();
            if let Some((name, is_wheel)) = removed {
                notify_controller(&name, is_wheel, "disconnected");
            }
            super::gun_manager::rescan();
            false
        }

        // Batocera (I8): the mouse and the touch screens
        Event::MouseButton { button, down, x, y } => {
            parse_mouse_button(i32::from(button), down, x, y);
            true
        }

        Event::MouseMotion { x, y, touch } => {
            // Batocera reads only the touch screens' motion on its own
            // installations (Buildroot): a mouse there clicks where SDL's
            // hidden pointer is, which the motion still moves
            if touch || !super::installation::is_batocera() {
                super::mouse::queue_motion(x, y, touch);
            }
            false
        }

        Event::MouseWheel { y } => {
            // Batocera bug fixed: under the screensaver or the sleeping
            // screen the wheel scrolled the hidden list without waking it
            if !window::wake_from_pointer() {
                super::mouse::process_mouse_wheel(y);
            }
            false
        }

        Event::Quit | Event::Other => false,

        // SDL_USER_CECBUTTONDOWN / SDL_USER_CECBUTTONUP (tested after the
        // switch in ES)
        #[cfg(any(feature = "cec", test))]
        Event::CecButtonDown { code } | Event::CecButtonUp { code } => {
            let pressed = matches!(ev, Event::CecButtonDown { .. });
            window_input(
                DEVICE_CEC,
                Input::new(
                    DEVICE_CEC,
                    InputType::CecButton,
                    code,
                    i32::from(pressed),
                    false,
                ),
            );
            true
        }
    }
}

/// Batocera's controller toasts (I6): `<icon> <name> connected` (a wheel
/// for wheels, a pad otherwise) when `ShowControllerNotifications` is on.
fn notify_controller(name: &str, is_wheel: bool, what: &str) {
    if name.is_empty() || !settings::get_bool("ShowControllerNotifications") {
        return;
    }
    let icon = if is_wheel { "\u{F1B9}" } else { "\u{F11B}" };
    window::display_notification_message(&format!("{icon} {} {what}", name.trim()), -1);
}

/// `loadInputConfig`: returns true if successfully loaded, false if not
/// (or didn't exist).
///
/// Batocera's lookup (I3): the user's `es_input.cfg` then the system-wide
/// one next to the binary, each first by exact device (GUID and name,
/// then the GUID without SDL 2.26's name CRC and the name), then
/// approximately (GUID, then name, then the GUID without the CRC on both
/// sides). ES looked the GUID up, then the name, in the user's file only.
fn load_input_config(config: &InputConfig) -> bool {
    let path = get_config_path();
    let shared_path = get_system_config_path();

    // Find exact device
    try_load_input_config(&path, config, false)
        // Find system exact device
        || try_load_input_config(&shared_path, config, false)
        // Find user Approximative device
        || try_load_input_config(&path, config, true)
        // Find system Approximative device
        || try_load_input_config(&shared_path, config, true)
}

/// `tryLoadInputConfig(path, config, allowApproximate)`.
///
/// Performance (wave 6, H): the file is parsed once and its entries kept
/// ([`input_files::with_entries`]) instead of being parsed again by each
/// of the four lookups of every device.
fn try_load_input_config(path: &str, config: &InputConfig, allow_approximate: bool) -> bool {
    if !file_system_util::exists(path) {
        return false;
    }

    input_files::with_entries(path, |entries| {
        let entries = match entries {
            Ok(entries) => entries,
            Err(description) => {
                log::error!("Error parsing input config: {description}");
                return false;
            }
        };
        let Some(config_node) = find_input_config(entries, config, allow_approximate) else {
            return false;
        };
        config.load_from_xml(config_node);
        true
    })
}

/// The `<inputConfig>` children of `<inputList>` of a parsed
/// `es_input.cfg`, or pugixml's error description: what
/// [`try_load_input_config`] looks devices up in. An empty list when the
/// document has no `<inputList>` (no device found, like ES).
///
/// Only these entries are copied out of the parsed document (wave 6, H):
/// the rest of the file (`<inputAction>`, other elements) is read in
/// place, not copied into an owned `Document` first.
fn input_config_entries(
    dom: &XmlDocument,
    res: &XmlParseResult,
) -> Result<Vec<Element>, &'static str> {
    if !res.ok() {
        return Err(res.description());
    }
    let is_element =
        |n: &XmlNode<'_>, name: &str| n.node_type() == XmlNodeType::Element && n.name() == name;
    let root = dom.children().find(|n| is_element(n, "inputList"));
    Ok(root.map_or_else(Vec::new, |root| {
        root.children()
            .filter(|n| is_element(n, "inputConfig"))
            .map(Element::from_dom)
            .collect()
    }))
}

/// Fuzzing entry point (`fuzz/`, `--cfg fuzzing` builds only, never in a
/// shipped binary): reads the `es_input.cfg` at `path` as
/// [`try_load_input_config`] does (without its cache), then, for each
/// `<inputConfig>` entry, looks up a device with that entry's GUID and
/// name, exactly then approximately, and loads what is found into an
/// [`InputConfig`]. Returns the number of entries.
#[cfg(fuzzing)]
#[doc(hidden)]
pub fn fuzz_load_input_configs(path: &str) -> usize {
    let mut dom = XmlDocument::new();
    let res = dom.load_file(path);
    let Ok(entries) = input_config_entries(&dom, &res) else {
        return 0;
    };
    for (i, entry) in entries.iter().enumerate() {
        let config = InputConfig::new(
            i32::try_from(i).unwrap_or(i32::MAX),
            entry.attribute("deviceName").unwrap_or(""),
            entry.attribute("deviceGUID").unwrap_or(""),
        );
        for approximate in [false, true] {
            if let Some(found) = find_input_config(&entries, &config, approximate) {
                config.load_from_xml(found);
            }
        }
        config.is_configured();
    }
    entries.len()
}

/// The search of `tryLoadInputConfig` in the file's `<inputConfig>`
/// entries (in file order).
fn find_input_config<'a>(
    entries: &'a [Element],
    config: &InputConfig,
    allow_approximate: bool,
) -> Option<&'a Element> {
    let guid = config.get_device_guid_string();
    let name = config.get_device_name();
    // (borrowed: no copy of each attribute per comparison)
    fn attr<'e>(e: &'e Element, key: &str) -> &'e str {
        e.attribute(key).unwrap_or("")
    }

    // Search for exact match guid + name
    let mut found = entries
        .iter()
        .find(|e| attr(e, "deviceGUID") == guid && attr(e, "deviceName") == name);

    // Search for guid + name match but test guid without the new crc16
    // bytes (SDL2 2.26)
    if found.is_none() {
        let crc_less = guid_without_crc(guid);
        if crc_less != guid {
            found = entries
                .iter()
                .find(|e| attr(e, "deviceGUID") == crc_less && attr(e, "deviceName") == name);
        }
    }

    if found.is_none() && allow_approximate {
        // Search for exact match guid, then for name match (ES's order)
        found = entries
            .iter()
            .find(|e| attr(e, "deviceGUID") == guid)
            .or_else(|| entries.iter().find(|e| attr(e, "deviceName") == name))
            .or_else(|| {
                // ES bug fixed: SDL 2.26 put a CRC of the device name in
                // GUID bytes 2-3 and renamed many pads, so a pad configured
                // with an older SDL matched neither its GUID nor its name
                // and showed as unconfigured. Last resort: the GUID without
                // the CRC bytes.
                entries
                    .iter()
                    .find(|e| guid_eq_ignoring_crc(attr(e, "deviceGUID"), guid))
            });
        if let Some(e) = found {
            log::info!(
                "Approximative device found using guid={} name={})",
                attr(e, "deviceGUID"),
                attr(e, "deviceName")
            );
        }
    }

    found
}

/// The parsed `es_input.cfg` files (wave 6, H): Batocera's lookup tries
/// the user's file and the system-wide one, exactly then approximately,
/// for the keyboard, CEC and every joystick (twice for the joysticks
/// present at start-up: they also send "device added"), and ES parsed the
/// file again for each try (three to eight parses at start-up). Each file
/// is now parsed once and its `<inputConfig>` entries kept.
///
/// A kept file is checked with one `stat` per lookup (device, inode,
/// size, modification time: an edit by another program is seen, as when
/// ES re-read it), and forgotten when MiSTerStation writes the input
/// configuration ([`forget`], from `write_device_config` and after the
/// `onfinish` commands). Bounded: two files at most (the user's and the
/// system-wide one), each kept only up to [`MAX_KEPT_BYTES`]; a larger
/// file is parsed per lookup, as before. A typical file (keyboard and two
/// or three pads, 3-6 KB) keeps 10-25 KB of heap.
mod input_files {
    use std::cell::RefCell;
    use std::os::unix::fs::MetadataExt;

    use super::super::utils::pugixml::XmlDocument;
    use super::super::utils::xml_writer::Element;
    use super::input_config_entries;

    /// The largest file kept parsed (a file of a few hundred pads).
    pub(super) const MAX_KEPT_BYTES: u64 = 256 * 1024;
    /// The user's file and the system-wide one.
    const MAX_FILES: usize = 2;

    /// What identifies the version of a file that was parsed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Stamp {
        dev: u64,
        ino: u64,
        len: u64,
        mtime: i64,
        mtime_nsec: i64,
        ctime: i64,
        ctime_nsec: i64,
    }

    impl Stamp {
        fn of(m: &std::fs::Metadata) -> Self {
            Self {
                dev: m.dev(),
                ino: m.ino(),
                len: m.len(),
                mtime: m.mtime(),
                mtime_nsec: m.mtime_nsec(),
                ctime: m.ctime(),
                ctime_nsec: m.ctime_nsec(),
            }
        }
    }

    type Entries = Result<Vec<Element>, &'static str>;

    struct Kept {
        path: String,
        stamp: Stamp,
        entries: Entries,
    }

    thread_local! {
        static FILES: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
        /// Parses made, for the tests.
        #[cfg(test)]
        static PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn parse(path: &str) -> Entries {
        #[cfg(test)]
        PARSES.with(|p| p.set(p.get() + 1));
        let mut dom = XmlDocument::new();
        let res = dom.load_file(path);
        input_config_entries(&dom, &res)
    }

    /// Runs `f` on the entries of `path` (or its parse error), parsing
    /// the file only when it is not kept or changed since.
    pub(super) fn with_entries<R>(path: &str, f: impl FnOnce(&Entries) -> R) -> R {
        let stamp = match std::fs::metadata(path) {
            Ok(m) if m.len() <= MAX_KEPT_BYTES => Stamp::of(&m),
            // gone since `exists` or too large: parsed for this lookup only
            // (the same error as before when it is gone)
            _ => return f(&parse(path)),
        };
        FILES.with(|files| {
            let mut files = files.borrow_mut();
            let at = match files.iter().position(|k| k.path == path) {
                Some(i) if files[i].stamp == stamp => i,
                found => {
                    let kept = Kept {
                        path: path.to_owned(),
                        stamp,
                        entries: parse(path),
                    };
                    match found {
                        Some(i) => {
                            files[i] = kept;
                            i
                        }
                        None => {
                            if files.len() == MAX_FILES {
                                files.remove(0);
                            }
                            files.push(kept);
                            files.len() - 1
                        }
                    }
                }
            };
            f(&files[at].entries)
        })
    }

    /// Forgets the kept files (the input configuration was written).
    pub(super) fn forget() {
        FILES.with(|files| files.borrow_mut().clear());
    }

    /// The number of kept files, for the tests.
    #[cfg(test)]
    pub(super) fn kept() -> usize {
        FILES.with(|files| files.borrow().len())
    }

    /// The number of parses so far on this thread, for the tests.
    #[cfg(test)]
    pub(super) fn parses() -> usize {
        PARSES.with(std::cell::Cell::get)
    }
}

/// A GUID with SDL 2.26's name CRC (hex characters 4 to 7) zeroed.
fn guid_without_crc(guid: &str) -> String {
    guid.char_indices()
        .map(|(i, c)| if (4..8).contains(&i) { '0' } else { c })
        .collect()
}

/// Whether two SDL joystick GUID strings are equal once the CRC16 of the
/// device name that SDL 2.26 stores in bytes 2-3 (hex characters 4 to 7)
/// is ignored on both sides: an older SDL wrote `0000` there.
pub fn guid_eq_ignoring_crc(a: &str, b: &str) -> bool {
    const GUID_LEN: usize = 32;
    const CRC: std::ops::Range<usize> = 4..8;
    a.len() == GUID_LEN
        && b.len() == GUID_LEN
        && a.as_bytes()[..CRC.start] == b.as_bytes()[..CRC.start]
        && a.as_bytes()[CRC.end..] == b.as_bytes()[CRC.end..]
}

/// `loadDefaultKBConfig`: used in an "emergency" where no keyboard config
/// could be loaded from the inputmanager config file; allows the user to
/// select to reconfigure in menus if this happens without having to delete
/// es_input.cfg manually. (Private and never called in ES.)
#[cfg(test)]
pub fn load_default_kb_config() {
    let Some(cfg) = get_input_config_by_device(DEVICE_KEYBOARD) else {
        return;
    };
    let key = |id| Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true);

    cfg.clear();
    cfg.map_input("up", key(SDLK_UP));
    cfg.map_input("down", key(SDLK_DOWN));
    cfg.map_input("left", key(SDLK_LEFT));
    cfg.map_input("right", key(SDLK_RIGHT));

    // Batocera: the confirm and cancel buttons (`BUTTON_OK`, `BUTTON_BACK`)
    cfg.map_input(super::input_config::button_ok(), key(SDLK_RETURN));
    cfg.map_input(super::input_config::button_back(), key(SDLK_ESCAPE));
    cfg.map_input("start", key(SDLK_F1));
    cfg.map_input("select", key(SDLK_F2));

    cfg.map_input("leftshoulder", key(SDLK_LEFTBRACKET));
    cfg.map_input("rightshoulder", key(SDLK_RIGHTBRACKET));
}

/// `writeDeviceConfig`: saves `config` into `es_input.cfg`, replacing the
/// entry with the same GUID and the entry with the same name, then runs the
/// `onfinish` commands and reloads `config` from the file.
///
/// If `es_input.cfg` has an `<inputAction type="onfinish">`, the config is
/// written alone into `es_temporaryinput.cfg` instead, and the `onfinish`
/// commands are expected to merge it.
pub fn write_device_config(config: &InputConfig) {
    debug_assert!(initialized());

    let mut path = get_config_path();

    let mut doc = Document::new();

    if file_system_util::exists(&path) {
        // merge files
        let result = doc.load_file(&path);
        if !result.ok() {
            // the partially parsed document is kept and saved below, like ES
            log::error!("Error parsing input config: {}", result.description());
            // ES bug fixed: the entries after the error are lost by that
            // save: the user's file is kept in `.bak` first
            file_system_util::keep_unparseable_copy(&path);
        } else {
            // successfully loaded, delete the old entry if it exists
            let has_on_finish = doc.child("inputList").is_some_and(|root| {
                root.find_child_by_attribute("inputAction", "type", "onfinish")
                    .is_some()
            });
            if has_on_finish {
                // if inputAction @type=onfinish is set, let onfinish command take care for creating input configuration.
                // we just put the input configuration into a temporary input config file.
                path = get_temporary_config_path();
                doc.reset();
                doc.append_child("inputList");
            } else if let Some(root) = doc.child_mut("inputList") {
                if let Some(old_entry) = root.find_child_by_attribute(
                    "inputConfig",
                    "deviceGUID",
                    config.get_device_guid_string(),
                ) {
                    root.remove_child(old_entry);
                }
                if let Some(old_entry) = root.find_child_by_attribute(
                    "inputConfig",
                    "deviceName",
                    config.get_device_name(),
                ) {
                    root.remove_child(old_entry);
                }
            }
        }
    }

    if doc.child("inputList").is_none() {
        doc.append_child("inputList");
    }
    if let Some(root) = doc.child_mut("inputList") {
        config.write_to_xml(root);
    }
    // (ES does not report a failed save)
    if !doc.save_file(&path) {
        log::error!("Could not save the input config to \"{path}\"");
    }
    input_files::forget();

    scripting::fire_event("config-changed", &[]);
    scripting::fire_event("controls-changed", &[]);

    // execute any onFinish commands and re-load the config for changes
    do_on_finish();
    load_input_config(config);
}

/// `doOnFinish`: runs the `<command>`s of `es_input.cfg`'s
/// `<inputAction type="onfinish">` through the shell.
pub fn do_on_finish() {
    debug_assert!(initialized());
    let path = get_config_path();

    if !file_system_util::exists(&path) {
        return;
    }

    let mut doc = Document::new();
    let result = doc.load_file(&path);
    if !result.ok() {
        log::error!("Error parsing input config: {}", result.description());
        return;
    }

    let Some(root) = doc.child("inputList") else {
        return;
    };
    let Some(action) = root
        .find_child_by_attribute("inputAction", "type", "onfinish")
        .and_then(|i| root.children[i].as_element())
    else {
        return;
    };

    for command in action.elements_named("command") {
        let tocall = command.text();

        log::info!("\t{tocall}");
        println!("==============================================\ninput config finish command:");
        let exit_code = platform::run_system_command(tocall);
        println!("==============================================");

        if exit_code != 0 {
            log::warn!("...launch terminated with nonzero exit code {exit_code}!");
        }
        // the commands may have rewritten es_input.cfg
        input_files::forget();
    }
}

/// `getConfigPath`: `~/.emulationstation/es_input.cfg` (Batocera's
/// configuration folder on a Batocera installation, see `core::paths`).
pub fn get_config_path() -> String {
    let mut path = crate::core::paths::user_es();
    path += "/es_input.cfg";
    path
}

/// Batocera's system-wide `es_input.cfg`, in the program's folder
/// (`Paths::getEmulationStationPath()`: the binary's folder,
/// `/usr/share/emulationstation` on a Batocera installation): read after
/// the user's file, never written.
pub fn get_system_config_path() -> String {
    let program = if crate::core::installation::is_batocera() {
        crate::core::paths::get().emulation_station.clone()
    } else {
        file_system_util::get_exe_path()
    };
    format!("{program}/es_input.cfg")
}

/// `getTemporaryConfigPath`: `~/.emulationstation/es_temporaryinput.cfg`.
pub fn get_temporary_config_path() -> String {
    let mut path = crate::core::paths::user_es();
    path += "/es_temporaryinput.cfg";
    path
}

/// `initialized`.
fn initialized() -> bool {
    with(|s| s.keyboard_input_config.is_some())
}

/// `getNumConfiguredDevices`: joysticks, keyboard and CEC with at least
/// one mapping.
pub fn get_num_configured_devices() -> i32 {
    with(|s| {
        let mut num = 0;
        for config in s.input_configs.values() {
            if config.is_configured() {
                num += 1;
            }
        }

        if s.keyboard_input_config
            .as_ref()
            .is_some_and(|c| c.is_configured())
        {
            num += 1;
        }

        if s.cec_input_config
            .as_ref()
            .is_some_and(|c| c.is_configured())
        {
            num += 1;
        }

        num
    })
}

/// `getDeviceGUIDString`.
#[cfg(test)]
pub fn get_device_guid_string(device_id: i32) -> String {
    if device_id == DEVICE_KEYBOARD {
        return KEYBOARD_GUID_STRING.to_owned();
    }

    if device_id == DEVICE_CEC {
        return CEC_GUID_STRING.to_owned();
    }

    match with(|s| s.joysticks.get(&device_id).map(|j| j.guid.clone())) {
        Some(guid) => guid,
        None => {
            log::error!("getDeviceGUIDString - deviceId {device_id} not found!");
            "something went horribly wrong".to_owned()
        }
    }
}

// Batocera: players, devices -------------------------------------------------

/// `computeLastKnownPlayersDeviceIndexes`: the joystick of each player
/// (`computePlayersConfigs`), kept for `FirstJoystickOnly` and the
/// controller activity. Recomputed on hotplug and when the assignment
/// changes: a few settings lookups.
pub fn compute_last_known_players_device_indexes() {
    use crate::app::file_data::controllers::assign_players;
    let players = assign_players(configured_joysticks(), settings::get_string);
    let infos: Vec<Option<PlayerDeviceInfo>> = players
        .into_iter()
        .map(|p| {
            let p = p?;
            let device_id = p.config.as_ref()?.get_device_id();
            Some(PlayerDeviceInfo {
                index: p.index,
                device_id,
                is_wheel: with(|s| s.devices.get(&device_id).is_some_and(|d| d.is_wheel)),
            })
        })
        .collect();
    for (player, info) in infos.iter().enumerate() {
        if let Some(info) = info {
            log::info!(
                "computePlayersConfigs : Player {player} => device index {}",
                info.index
            );
        }
    }
    with(|s| set_last_known_players(s, infos));
}

/// Keeps the players' joysticks, changing [`players_generation`] when they
/// changed.
fn set_last_known_players(s: &mut InputManagerState, infos: Vec<Option<PlayerDeviceInfo>>) {
    if s.last_known_players != infos {
        s.last_known_players = infos;
        s.players_generation = s.players_generation.wrapping_add(1);
    }
}

/// `lastKnownPlayersDeviceIndexes`: the joystick of each player (index 0
/// is player 1), as last computed.
pub fn last_known_players_device_indexes() -> Vec<Option<PlayerDeviceInfo>> {
    with(|s| s.last_known_players.clone())
}

/// Copies the joystick of each player, as last computed, into `out`
/// (players past its end are left out; slots past the players are
/// `None`): [`last_known_players_device_indexes`] without an allocation,
/// for the controller activity bar. Returns the [`players_generation`] of
/// the copy.
pub fn copy_last_known_players(out: &mut [Option<PlayerDeviceInfo>]) -> u32 {
    with(|s| {
        out.fill(None);
        for (slot, player) in out.iter_mut().zip(&s.last_known_players) {
            *slot = *player;
        }
        s.players_generation
    })
}

/// A number that changes each time the players' joysticks change
/// (hotplug, a new assignment): one thread-local read, so the controller
/// activity bar can follow them every frame (Batocera reads them every
/// frame).
pub fn players_generation() -> u32 {
    with(|s| s.players_generation)
}

/// `getInputConfigs`: the configured joysticks in player order.
pub fn player_input_configs() -> Vec<Rc<InputConfig>> {
    use crate::app::file_data::controllers::assign_players;
    assign_players(configured_joysticks(), settings::get_string)
        .into_iter()
        .flatten()
        .filter_map(|p| p.config)
        .filter(|c| c.is_configured())
        .collect()
}

/// An open joystick as the controller menu shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoystickDescription {
    /// The instance id (ES's device id).
    pub device_id: JoystickId,
    /// The SDL device index.
    pub index: i32,
    pub name: String,
    pub guid: String,
    /// `getSortDevicePath`: what `INPUT P<n>PATH` holds.
    pub sort_path: String,
    /// The device node (or `<index>@<guid>`).
    pub path: String,
    pub is_wheel: bool,
    pub configured: bool,
}

/// Every open joystick, by device index.
pub fn joysticks() -> Vec<JoystickDescription> {
    with(|s| {
        let mut list: Vec<JoystickDescription> = s
            .joysticks
            .iter()
            .filter_map(|(id, joy)| {
                let slot = s.devices.get(id)?;
                Some(JoystickDescription {
                    device_id: *id,
                    index: slot.index,
                    name: joy.name.clone(),
                    guid: joy.guid.clone(),
                    sort_path: slot.sort_path.clone(),
                    path: slot.path.clone(),
                    is_wheel: slot.is_wheel,
                    configured: s.input_configs.get(id).is_some_and(|c| c.is_configured()),
                })
            })
            .collect();
        list.sort_by_key(|j| j.index);
        list
    })
}

/// The battery level of joystick `device` in percent, when its driver
/// reports one (`sysfs::BATTERY_CHARGING` while it charges; read from
/// sysfs on each call: for menus and overlays, not per frame).
pub fn joystick_battery_level(device: JoystickId) -> Option<i32> {
    let path = with(|s| s.devices.get(&device).map(|d| d.path.clone()))?;
    sysfs::battery_level(&path)
}

/// `SDL_JoystickNumHats` of an open joystick, `-1` otherwise.
pub fn get_hat_count_by_device(id: i32) -> i32 {
    with(|s| s.joysticks.get(&id).map_or(-1, |j| j.num_hats))
}

/// The axes of an open joystick as its driver last sent them (-32768 to
/// 32767), in `out`; false when it is not open.
pub fn read_axes(id: JoystickId, out: &mut Vec<i32>) -> bool {
    out.clear();
    with(|s| {
        let Some(values) = s.prev_axis_values.get(&id) else {
            return false;
        };
        // (kept relative to the resting values)
        let initial = s
            .input_configs
            .get(&id)
            .and_then(|c| s.axis_initial_values.get(c.get_device_guid_string()));
        out.extend(
            values.iter().enumerate().map(|(axis, value)| {
                value + initial.and_then(|v| v.get(axis)).copied().unwrap_or(0)
            }),
        );
        true
    })
}

/// While the controller tester is open, every joystick is heard
/// (`FirstJoystickOnly` suspended).
pub fn set_testing(on: bool) {
    with(|s| s.testing = on);
}

// SDL calls ES makes directly ------------------------------------------------

/// The next pushed event: this thread's first, then other threads'.
fn pop_pushed_event(s: &mut InputManagerState) -> Option<Event> {
    s.pushed_events.pop_front().or_else(pop_thread_event)
}

/// `SDL_PollEvent`: events pushed with [`push_event`] /
/// [`push_event_from_any_thread`] first, then the event source's.
pub fn poll_event() -> Option<Event> {
    with(|s| {
        if let Some(ev) = pop_pushed_event(s) {
            return Some(ev);
        }
        s.events.as_mut()?.poll_event()
    })
}

/// `SDL_WaitEventTimeout`: returns a pushed event at once, otherwise waits
/// on the event source (forever if `timeout_ms` is negative).
///
/// While libCEC is open its callbacks may push events from another
/// thread, which must end the wait like they end SDL's: the source is
/// then waited on in slices of at most [`CEC_WAIT_SLICE_MS`], checking for
/// pushed events in between (SDL 2 itself polled every millisecond).
pub fn wait_event_timeout(timeout_ms: i32) -> Option<Event> {
    with(|s| {
        if let Some(ev) = pop_pushed_event(s) {
            return Some(ev);
        }
        if !cec_input::is_open() {
            return s.events.as_mut()?.wait_event_timeout(timeout_ms);
        }

        let start = std::time::Instant::now();
        loop {
            let slice = if timeout_ms < 0 {
                CEC_WAIT_SLICE_MS
            } else {
                let elapsed = i32::try_from(start.elapsed().as_millis()).unwrap_or(i32::MAX);
                let remaining = timeout_ms.saturating_sub(elapsed);
                if remaining <= 0 {
                    return None;
                }
                remaining.min(CEC_WAIT_SLICE_MS)
            };
            if let Some(ev) = s.events.as_mut()?.wait_event_timeout(slice) {
                return Some(ev);
            }
            if let Some(ev) = pop_thread_event() {
                return Some(ev);
            }
        }
    })
}

/// The longest [`wait_event_timeout`] waits on the source without
/// checking for events pushed by libCEC's threads.
pub const CEC_WAIT_SLICE_MS: i32 = 10;

/// `SDL_PushEvent`.
pub fn push_event(ev: Event) {
    with(|s| s.pushed_events.push_back(ev));
}

/// SDL's event queue as seen from other threads: `SDL_PushEvent` is
/// thread-safe, and libCEC calls `CECInput`'s callbacks on its own threads.
static THREAD_EVENTS: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());

/// `SDL_PushEvent` from any thread (libCEC's key press callback).
#[cfg(any(feature = "cec", test))]
pub fn push_event_from_any_thread(ev: Event) {
    test_lock::assert_held("input_manager::push_event_from_any_thread");
    THREAD_EVENTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back(ev);
}

/// The oldest event [`push_event_from_any_thread`] queued.
fn pop_thread_event() -> Option<Event> {
    // in tests, the queue belongs to the test holding the test lock (its
    // events must not be stolen by the tests polling in parallel)
    #[cfg(test)]
    if !test_lock::held() {
        return None;
    }
    THREAD_EVENTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pop_front()
}

/// Empties the queue of [`push_event_from_any_thread`] (the test lock,
/// when released).
#[cfg(test)]
pub(crate) fn clear_thread_events() {
    THREAD_EVENTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

/// `SDL_GetModState`.
pub fn get_mod_state() -> u16 {
    with(|s| s.events.as_mut().map_or(0, |e| e.mod_state()))
}

/// `SDL_ShowCursor`: true when the platform draws the pointer itself
/// (see [`super::backend::EventSource::show_cursor`]).
pub fn show_cursor(show: bool) -> bool {
    with(|s| s.events.as_mut().is_some_and(|e| e.show_cursor(show)))
}

/// Whether the event source reports light guns' buttons as mouse buttons
/// (see [`super::backend::EventSource::reports_gun_buttons`]).
pub fn platform_reports_gun_buttons() -> bool {
    with(|s| s.events.as_ref().is_some_and(|e| e.reports_gun_buttons()))
}

/// `SDL_MOUSEBUTTONDOWN` / `UP` (Batocera): a component under the pointer
/// takes the button (`Window::processMouseButton`), otherwise it is an
/// input of the mouse's fixed configuration (button 1 OK, 3 BACK).
///
/// Batocera bug fixed: a click while the screensaver (or the sleeping
/// screen) hid the GUIs reached the element under the pointer, which was
/// not on screen; it only ends the screensaver, as any other input.
pub fn parse_mouse_button(button: i32, down: bool, x: i32, y: i32) {
    let hidden = window::is_screen_saver_shown() || window::is_sleeping();
    if !hidden && super::mouse::process_mouse_button(button, down, x, y) {
        return;
    }
    if let Some(config) = get_input_config_by_device(DEVICE_MOUSE) {
        window::input(
            &config,
            Input::new(
                DEVICE_MOUSE,
                InputType::Button,
                button,
                i32::from(down),
                false,
            ),
        );
    }
}

/// A light gun's trigger or second button as a mouse button where the gun
/// aims (`GunManager`'s `processMouseButton`, then the mouse's inputs):
/// [`parse_mouse_button`], but in a menu a shot that hits no element
/// confirms the selected row (owner's decision, see
/// [`super::mouse::gun_menu_shot`]).
pub fn parse_gun_button(button: i32, down: bool, x: i32, y: i32) {
    super::mouse::as_gun_shot(|| parse_mouse_button(button, down, x, y));
}

/// `InputManager::sendMouseClick`: a press and a release of a mouse button
/// as inputs of the mouse's configuration (a list row clicked twice acts
/// as OK).
pub fn send_mouse_click(button: i32) {
    if let Some(config) = get_input_config_by_device(DEVICE_MOUSE) {
        for value in [1, 0] {
            window::input(
                &config,
                Input::new(DEVICE_MOUSE, InputType::Button, button, value, false),
            );
        }
    }
}

/// `SDL_StartTextInput`.
pub fn start_text_input() {
    set_text_input(true);
}

/// `SDL_StopTextInput`.
pub fn stop_text_input() {
    set_text_input(false);
}

fn set_text_input(enabled: bool) {
    with(|s| {
        s.text_input_active = enabled;
        if let Some(events) = s.events.as_mut() {
            events.set_text_input(enabled);
        }
    });
}

/// `SDL_IsTextInputActive`.
pub fn is_text_input_active() -> bool {
    with(|s| s.text_input_active)
}

pub mod light_guns;
#[cfg(any(feature = "mister-system", test))]
pub mod mister_map;
pub mod sdl_mapping;
pub mod sysfs;

#[cfg(test)]
mod tests;
