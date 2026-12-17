//! Port of `es-core/src/InputConfig.{h,cpp}`: the `Input` value a device
//! produces, and the per-device mapping of names (`"a"`, `"up"`,
//! `"leftanalogleft"`, ...) to inputs, loaded from and written to
//! `es_input.cfg`.
//!
//! An `InputConfig` is shared (`Rc<InputConfig>`) between the input manager
//! and the GUIs that receive or edit it (`GuiInputConfig` keeps its target
//! config across events), so its mutating methods take `&self` and use
//! interior mutability. No `RefCell` borrow is ever held across a call out
//! of this module.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use super::backend::hat;
use super::backend::keycodes;
use super::cec_input;
use super::utils::string_util;
use super::utils::xml_writer::{self, Element};

pub const DEVICE_KEYBOARD: i32 = -1;
pub const DEVICE_CEC: i32 = -2;
/// Batocera's `DEVICE_MOUSE`: the mouse buttons (no mouse input is
/// produced yet: the event sources have no mouse events).
pub const DEVICE_MOUSE: i32 = -3;
/// Batocera's `DEVICE_GUN`: the buttons of the light guns
/// (`core::gun_manager`), with a fixed configuration.
pub const DEVICE_GUN: i32 = -4;

/// Whether `device` is a pad, a keyboard or CEC: something a user can
/// configure with `GuiInputConfig`. The light guns' pseudo-device
/// ([`DEVICE_GUN`]) and the mouse ([`DEVICE_MOUSE`]) have fixed
/// configurations, and a user holding only a gun has nothing to press on
/// a configuration screen.
#[must_use]
pub fn is_configurable_device(device: i32) -> bool {
    device != DEVICE_GUN && device != DEVICE_MOUSE
}

/// `enum InputType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputType {
    Axis,
    Button,
    Hat,
    Key,
    CecButton,
    Count,
}

/// `struct Input`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Input {
    pub device: i32,
    pub r#type: InputType,
    pub id: i32,
    pub value: i32,
    pub configured: bool,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            device: DEVICE_KEYBOARD,
            r#type: InputType::Count,
            id: -1,
            value: -999,
            configured: false,
        }
    }
}

impl Input {
    pub fn new(device: i32, r#type: InputType, id: i32, value: i32, configured: bool) -> Self {
        Self {
            device,
            r#type,
            id,
            value,
            configured,
        }
    }

    /// `getHatDir`.
    pub fn get_hat_dir(&self, val: i32) -> &'static str {
        if val & i32::from(hat::UP) != 0 {
            "up"
        } else if val & i32::from(hat::DOWN) != 0 {
            "down"
        } else if val & i32::from(hat::LEFT) != 0 {
            "left"
        } else if val & i32::from(hat::RIGHT) != 0 {
            "right"
        } else {
            "neutral?"
        }
    }

    /// `getCECButtonName`.
    pub fn get_cec_button_name(&self, keycode: i32) -> String {
        // the keycode is passed as an `unsigned int`
        cec_input::get_key_code_string(keycode as u32)
    }

    /// `string()`: the description shown by the input configuration GUI.
    pub fn string(&self) -> String {
        match self.r#type {
            InputType::Button => format!("Button {}", self.id),
            InputType::Axis => {
                format!("Axis {}{}", self.id, if self.value > 0 { "+" } else { "-" })
            }
            InputType::Hat => format!("Hat {} {}", self.id, self.get_hat_dir(self.value)),
            InputType::Key => format!("Key {}", keycodes::get_key_name(self.id)),
            InputType::CecButton => format!("CEC-Button {}", self.get_cec_button_name(self.id)),
            _ => "Input to string error".to_owned(),
        }
    }
}

//some util functions

/// `inputTypeToString`.
pub fn input_type_to_string(r#type: InputType) -> &'static str {
    match r#type {
        InputType::Axis => "axis",
        InputType::Button => "button",
        InputType::Hat => "hat",
        InputType::Key => "key",
        InputType::CecButton => "cec-button",
        _ => "error",
    }
}

/// `stringToInputType`.
pub fn string_to_input_type(r#type: &str) -> InputType {
    match r#type {
        "axis" => InputType::Axis,
        "button" => InputType::Button,
        "hat" => InputType::Hat,
        "key" => InputType::Key,
        "cec-button" => InputType::CecButton,
        _ => InputType::Count,
    }
}

/// The setting swapping the confirm and cancel buttons (Batocera's
/// "switch confirm & cancel buttons", I1).
pub const INVERT_BUTTONS: &str = "InvertButtons";

/// Batocera's `BUTTON_OK`: the input name of the confirm button, which
/// every screen checks and shows in its help prompts.
///
/// It follows the installation (owner's decision): ES's `"a"` (east) with
/// RetroPie / ES files and on MiSTer; on a Batocera installation
/// Batocera's (its non-`INVERTEDINPUTCONFIG` Linux build) `"b"` (south),
/// the button Batocera's users and `es_input.cfg` confirm with. Either way
/// [`INVERT_BUTTONS`] swaps the two (Batocera's `AssignActionButtons`).
///
/// Batocera recomputes `BUTTON_OK` / `BUTTON_BACK` when the setting
/// changes; here the setting is read on each call (one map lookup and an
/// atomic load), so callers ask only for an input that may concern them.
pub fn button_ok() -> &'static str {
    if confirm_is_south() { "b" } else { "a" }
}

/// Batocera's `BUTTON_BACK`: the cancel button, the other one of `"a"` /
/// `"b"` (see [`button_ok`]).
pub fn button_back() -> &'static str {
    if confirm_is_south() { "a" } else { "b" }
}

/// Whether the confirm button is `"b"`: a Batocera installation, or
/// [`INVERT_BUTTONS`] (not both).
fn confirm_is_south() -> bool {
    super::installation::is_batocera() != super::settings::get_bool(INVERT_BUTTONS)
}

/// The setting swapping the X and Y actions (not Batocera's: Degauss's
/// "Swap X and Y", next to its "Swap A and B"; off by default).
pub const INVERT_XY_BUTTONS: &str = "InvertXYButtons";

/// The input name answering the X action (the north or west button every
/// screen checks for `"x"`): `"x"`, or `"y"` with [`INVERT_XY_BUTTONS`].
/// Like [`button_ok`], read on each call.
#[must_use]
pub fn button_x() -> &'static str {
    if super::settings::get_bool(INVERT_XY_BUTTONS) {
        "y"
    } else {
        "x"
    }
}

/// The input name answering the Y action: the other one of `"x"` / `"y"`
/// (see [`button_x`]).
#[must_use]
pub fn button_y() -> &'static str {
    if super::settings::get_bool(INVERT_XY_BUTTONS) {
        "x"
    } else {
        "y"
    }
}

/// The button whose icon the help bar shows for the prompt `name`: the
/// prompts name the X and Y actions (`"x"`, `"y"`), which
/// [`INVERT_XY_BUTTONS`] moves to the other button; every other name is
/// its own icon. (The confirm and cancel prompts already name the button,
/// [`button_ok`].)
#[must_use]
pub fn help_icon_name(name: &str) -> &str {
    match name {
        "x" | "y" if super::settings::get_bool(INVERT_XY_BUTTONS) => {
            if name == "x" {
                "y"
            } else {
                "x"
            }
        }
        _ => name,
    }
}

/// The help prompt name whose icon is the button `button` itself (`"x"`
/// or `"y"`), for the screens that read the X and Y buttons without the
/// swap (the on-screen keyboards, as in Degauss): the inverse of
/// [`help_icon_name`], which moves the X and Y prompts with
/// [`INVERT_XY_BUTTONS`]. Every other name is its own prompt.
#[must_use]
pub fn unswapped_prompt(button: &'static str) -> &'static str {
    match button {
        "x" if super::settings::get_bool(INVERT_XY_BUTTONS) => "y",
        "y" if super::settings::get_bool(INVERT_XY_BUTTONS) => "x",
        _ => button,
    }
}

/// Batocera's input names (`GuiInputConfig`'s list) that differ from
/// ES's: Batocera's name, ES's name, and ES's name of the reversed axis
/// for the sticks Batocera names by one direction. Batocera's shoulders,
/// `pageup` / `pagedown`, are ES's older names, which ES's
/// `isMappedLike` already accepts: they are left as ES reads them.
pub const BATOCERA_INPUT_NAMES: &[(&str, &str, Option<&str>)] = &[
    ("l2", "lefttrigger", None),
    ("r2", "righttrigger", None),
    ("l3", "leftthumb", None),
    ("r3", "rightthumb", None),
    ("hotkey", "hotkeyenable", None),
    ("joystick1up", "leftanalogup", Some("leftanalogdown")),
    ("joystick1left", "leftanalogleft", Some("leftanalogright")),
    ("joystick2up", "rightanalogup", Some("rightanalogdown")),
    ("joystick2left", "rightanalogleft", Some("rightanalogright")),
];

/// `class InputConfig`. Mutating methods take `&self` (interior
/// mutability) because configs are shared (`Rc<InputConfig>`) between the
/// input manager and the GUIs receiving input.
#[derive(Debug)]
pub struct InputConfig {
    /// `std::map<std::string, Input>`: ordered by name, byte-wise.
    name_map: RefCell<BTreeMap<String, Input>>,
    device_id: i32,
    device_name: String,
    device_guid: String,

    vendor_id: Cell<u16>,
    product_id: Cell<u16>,
}

impl InputConfig {
    /// `InputConfig(deviceId, deviceName, deviceGUID)`.
    pub fn new(device_id: i32, device_name: &str, device_guid: &str) -> Self {
        Self {
            name_map: RefCell::new(BTreeMap::new()),
            device_id,
            device_name: device_name.to_owned(),
            device_guid: device_guid.to_owned(),
            vendor_id: Cell::new(0),
            product_id: Cell::new(0),
        }
    }

    /// `clear`.
    pub fn clear(&self) {
        self.name_map.borrow_mut().clear();
    }

    /// The mapped inputs, to put back with [`InputConfig::restore`] when a
    /// reconfiguration is abandoned (Batocera has no such thing: its
    /// `GuiInputConfig` clears the configuration at once).
    #[must_use]
    pub fn snapshot(&self) -> BTreeMap<String, Input> {
        self.name_map.borrow().clone()
    }

    /// Puts back what [`InputConfig::snapshot`] returned.
    pub fn restore(&self, snapshot: BTreeMap<String, Input>) {
        *self.name_map.borrow_mut() = snapshot;
    }

    /// `isConfigured`.
    pub fn is_configured(&self) -> bool {
        !self.name_map.borrow().is_empty()
    }

    /// `mapInput`.
    pub fn map_input(&self, name: &str, input: Input) {
        self.name_map
            .borrow_mut()
            .insert(string_util::to_lower(name), input);
    }

    /// `unmapInput`: unmap all Inputs mapped to this name.
    pub fn unmap_input(&self, name: &str) {
        self.name_map
            .borrow_mut()
            .remove(&string_util::to_lower(name));
    }

    pub fn get_device_id(&self) -> i32 {
        self.device_id
    }

    pub fn get_device_name(&self) -> &str {
        &self.device_name
    }

    pub fn get_device_guid_string(&self) -> &str {
        &self.device_guid
    }

    #[cfg(test)]
    pub fn get_vendor_id(&self) -> u16 {
        self.vendor_id.get()
    }

    #[cfg(test)]
    pub fn get_product_id(&self) -> u16 {
        self.product_id.get()
    }

    pub fn set_vendor_id(&self, vendor_id: u16) {
        self.vendor_id.set(vendor_id);
    }

    pub fn set_product_id(&self, product_id: u16) {
        self.product_id.set(product_id);
    }

    /// `getInputByName`: the Input mapped to this name, if any.
    pub fn get_input_by_name(&self, name: &str) -> Option<Input> {
        self.name_map
            .borrow()
            .get(&string_util::to_lower(name))
            .copied()
    }

    /// `isMappedTo`: true if Input is mapped to this name, false otherwise.
    ///
    /// ES quirk: the device of `input` is not compared (only
    /// [`get_mapped_to`](Self::get_mapped_to) checks it).
    pub fn is_mapped_to(&self, name: &str, input: Input) -> bool {
        let Some(comp) = self.get_input_by_name(name) else {
            return false;
        };

        if comp.configured && comp.r#type == input.r#type && comp.id == input.id {
            if comp.r#type == InputType::Hat {
                return input.value == 0 || input.value & comp.value != 0;
            }

            if comp.r#type == InputType::Axis {
                return input.value == 0 || comp.value == input.value;
            } else {
                return true;
            }
        }
        false
    }

    /// `isMappedLike`: `left` / `right` / `up` / `down` also match the two
    /// analog sticks, `leftshoulder` / `rightshoulder` also match
    /// `pageup` / `pagedown`.
    pub fn is_mapped_like(&self, name: &str, input: Input) -> bool {
        match name {
            "left" => {
                self.is_mapped_to("left", input)
                    || self.is_mapped_to("leftanalogleft", input)
                    || self.is_mapped_to("rightanalogleft", input)
            }
            "right" => {
                self.is_mapped_to("right", input)
                    || self.is_mapped_to("leftanalogright", input)
                    || self.is_mapped_to("rightanalogright", input)
            }
            "up" => {
                self.is_mapped_to("up", input)
                    || self.is_mapped_to("leftanalogup", input)
                    || self.is_mapped_to("rightanalogup", input)
            }
            "down" => {
                self.is_mapped_to("down", input)
                    || self.is_mapped_to("leftanalogdown", input)
                    || self.is_mapped_to("rightanalogdown", input)
            }
            "leftshoulder" => {
                self.is_mapped_to("leftshoulder", input) || self.is_mapped_to("pageup", input)
            }
            "rightshoulder" => {
                self.is_mapped_to("rightshoulder", input) || self.is_mapped_to("pagedown", input)
            }
            _ => self.is_mapped_to(name, input),
        }
    }

    /// `getMappedTo`: the names this input is mapped to, in name order.
    pub fn get_mapped_to(&self, input: Input) -> Vec<String> {
        let mut maps = Vec::new();

        for (name, chk) in self.name_map.borrow().iter() {
            if !chk.configured {
                continue;
            }

            if chk.device == input.device && chk.r#type == input.r#type && chk.id == input.id {
                if chk.r#type == InputType::Hat {
                    if input.value == 0 || input.value & chk.value != 0 {
                        maps.push(name.clone());
                    }
                    continue;
                }

                if input.r#type == InputType::Axis {
                    if input.value == 0 || chk.value == input.value {
                        maps.push(name.clone());
                    }
                } else {
                    maps.push(name.clone());
                }
            }
        }

        maps
    }

    /// `loadFromXML`: reads the `<input>` children of an `<inputConfig>`.
    /// The vendor and product ids are not read (ES only writes them).
    pub fn load_from_xml(&self, node: &Element) {
        self.clear();

        for input in node.elements_named("input") {
            let name = input.attribute("name").unwrap_or("");
            let r#type = input.attribute("type").unwrap_or("");
            let type_enum = string_to_input_type(r#type);

            if type_enum == InputType::Count {
                log::error!(
                    "InputConfig load error - input of type \"{type}\" is invalid! Skipping input \"{name}\".\n"
                );
                continue;
            }

            let id = xml_writer::as_int(input.attribute("id").unwrap_or(""));
            let value = xml_writer::as_int(input.attribute("value").unwrap_or(""));

            if value == 0 {
                log::warn!("WARNING: InputConfig value is 0 for {type} {id}!\n");
            }

            self.name_map.borrow_mut().insert(
                string_util::to_lower(name),
                Input::new(self.device_id, type_enum, id, value, true),
            );
        }

        self.add_batocera_aliases();
    }

    /// Batocera (I2): an `es_input.cfg` written by Batocera names some
    /// inputs differently (`l2`, `l3`, `joystick1up`, `hotkey`...).
    /// Each such input is also mapped under ES's name when the entry has
    /// no input of that name, so the pad works in ES's screens; Batocera's
    /// names are kept (written back unchanged). A stick axis Batocera
    /// names once (`joystick1up`: up, and down by reversing the axis) gives
    /// ES's two names (`leftanalogup` and `leftanalogdown`). One lookup per
    /// input read; nothing for an ES configuration.
    fn add_batocera_aliases(&self) {
        let mut map = self.name_map.borrow_mut();
        let mut added: Vec<(&'static str, Input)> = Vec::new();
        for (name, input) in map.iter() {
            let Some(&(_, es_name, reversed)) = BATOCERA_INPUT_NAMES
                .iter()
                .find(|(batocera, _, _)| batocera == name)
            else {
                continue;
            };
            added.push((es_name, *input));
            if let Some(reversed) = reversed
                && input.r#type == InputType::Axis
            {
                added.push((
                    reversed,
                    Input {
                        value: -input.value,
                        ..*input
                    },
                ));
            }
        }
        for (name, input) in added {
            map.entry(name.to_owned()).or_insert(input);
        }
    }

    /// `writeToXML`: appends an `<inputConfig>` to `parent`.
    pub fn write_to_xml(&self, parent: &mut Element) {
        let cfg = parent.append_child("inputConfig");

        if self.device_id == DEVICE_KEYBOARD {
            cfg.append_attribute("type", "keyboard");
            cfg.append_attribute("deviceName", "Keyboard");
        } else if self.device_id == DEVICE_CEC {
            cfg.append_attribute("type", "cec");
            cfg.append_attribute("deviceName", "CEC");
        } else {
            cfg.append_attribute("type", "joystick");
            cfg.append_attribute("deviceName", self.device_name.as_str());
            if self.vendor_id.get() != 0 && self.product_id.get() != 0 {
                cfg.append_attribute("vendorId", self.vendor_id.get().to_string());
                cfg.append_attribute("productId", self.product_id.get().to_string());
            }
        }

        cfg.append_attribute("deviceGUID", self.device_guid.as_str());

        for (name, input) in self.name_map.borrow().iter() {
            if !input.configured {
                continue;
            }

            let node = cfg.append_child("input");
            node.append_attribute("name", name.as_str());
            node.append_attribute("type", input_type_to_string(input.r#type));
            node.append_attribute("id", xml_writer::format_int(input.id));
            node.append_attribute("value", xml_writer::format_int(input.value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::keycodes::*;
    use crate::core::utils::xml_writer::Document;

    const XBOX_GUID: &str = "030000005e0400008e02000014010000";

    fn joy(r#type: InputType, id: i32, value: i32) -> Input {
        Input::new(0, r#type, id, value, false)
    }

    /// An Xbox 360 pad as ES's input configuration GUI maps it.
    fn xbox_config() -> InputConfig {
        let cfg = InputConfig::new(0, "Xbox 360 Controller", XBOX_GUID);
        let m = |name: &str, t, id, value| cfg.map_input(name, Input::new(0, t, id, value, true));
        m("up", InputType::Hat, 0, 1);
        m("down", InputType::Hat, 0, 4);
        m("left", InputType::Hat, 0, 8);
        m("right", InputType::Hat, 0, 2);
        m("a", InputType::Button, 0, 1);
        m("b", InputType::Button, 1, 1);
        m("leftanalogup", InputType::Axis, 1, -1);
        m("leftanalogdown", InputType::Axis, 1, 1);
        m("leftanalogleft", InputType::Axis, 0, -1);
        m("leftanalogright", InputType::Axis, 0, 1);
        m("rightanalogup", InputType::Axis, 4, -1);
        m("rightanalogdown", InputType::Axis, 4, 1);
        m("rightanalogleft", InputType::Axis, 3, -1);
        m("rightanalogright", InputType::Axis, 3, 1);
        m("leftshoulder", InputType::Button, 4, 1);
        m("rightshoulder", InputType::Button, 5, 1);
        cfg
    }

    #[test]
    fn input_defaults() {
        let i = Input::default();
        assert_eq!(i.device, DEVICE_KEYBOARD);
        assert_eq!(i.r#type, InputType::Count);
        assert_eq!(i.id, -1);
        assert_eq!(i.value, -999);
        assert!(!i.configured);
    }

    #[test]
    fn input_strings() {
        assert_eq!(joy(InputType::Button, 3, 1).string(), "Button 3");
        assert_eq!(joy(InputType::Axis, 1, 1).string(), "Axis 1+");
        assert_eq!(joy(InputType::Axis, 1, -1).string(), "Axis 1-");
        // 0 is not positive
        assert_eq!(joy(InputType::Axis, 2, 0).string(), "Axis 2-");
        assert_eq!(joy(InputType::Hat, 0, 1).string(), "Hat 0 up");
        assert_eq!(joy(InputType::Hat, 0, 2).string(), "Hat 0 right");
        assert_eq!(joy(InputType::Hat, 0, 4).string(), "Hat 0 down");
        assert_eq!(joy(InputType::Hat, 0, 8).string(), "Hat 0 left");
        // diagonals: up wins over right, down over left
        assert_eq!(joy(InputType::Hat, 1, 3).string(), "Hat 1 up");
        assert_eq!(joy(InputType::Hat, 1, 12).string(), "Hat 1 down");
        assert_eq!(joy(InputType::Hat, 0, 0).string(), "Hat 0 neutral?");
        let key = |k| Input::new(DEVICE_KEYBOARD, InputType::Key, k, 1, false);
        assert_eq!(key(SDLK_a).string(), "Key A");
        assert_eq!(key(SDLK_RETURN).string(), "Key Return");
        assert_eq!(key(SDLK_UP).string(), "Key Up");
        assert_eq!(key(SDLK_LEFTBRACKET).string(), "Key [");
        let cec = |k| Input::new(DEVICE_CEC, InputType::CecButton, k, 1, false);
        assert_eq!(cec(0x01).string(), "CEC-Button Up");
        assert_eq!(cec(-1).string(), "CEC-Button Unknown");
        assert_eq!(
            joy(InputType::Count, 0, 0).string(),
            "Input to string error"
        );
    }

    #[test]
    fn input_type_strings() {
        for (t, s) in [
            (InputType::Axis, "axis"),
            (InputType::Button, "button"),
            (InputType::Hat, "hat"),
            (InputType::Key, "key"),
            (InputType::CecButton, "cec-button"),
        ] {
            assert_eq!(input_type_to_string(t), s);
            assert_eq!(string_to_input_type(s), t);
        }
        assert_eq!(input_type_to_string(InputType::Count), "error");
        assert_eq!(string_to_input_type("Axis"), InputType::Count);
        assert_eq!(string_to_input_type(""), InputType::Count);
    }

    #[test]
    fn names_are_case_insensitive() {
        let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        assert!(!cfg.is_configured());
        let a = Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_RETURN, 1, true);
        cfg.map_input("A", a);
        assert!(cfg.is_configured());
        assert_eq!(cfg.get_input_by_name("a"), Some(a));
        assert_eq!(cfg.get_input_by_name("A"), Some(a));
        assert_eq!(cfg.get_input_by_name("b"), None);
        cfg.unmap_input("a");
        assert!(!cfg.is_configured());
        cfg.map_input("a", a);
        cfg.clear();
        assert!(!cfg.is_configured());
    }

    #[test]
    fn is_mapped_to_rules() {
        let cfg = xbox_config();
        // buttons: any value
        assert!(cfg.is_mapped_to("a", joy(InputType::Button, 0, 1)));
        assert!(cfg.is_mapped_to("a", joy(InputType::Button, 0, 0)));
        assert!(!cfg.is_mapped_to("a", joy(InputType::Button, 1, 1)));
        assert!(!cfg.is_mapped_to("a", joy(InputType::Axis, 0, 1)));
        // axes: same direction, or released (0)
        assert!(cfg.is_mapped_to("leftanalogleft", joy(InputType::Axis, 0, -1)));
        assert!(cfg.is_mapped_to("leftanalogleft", joy(InputType::Axis, 0, 0)));
        assert!(!cfg.is_mapped_to("leftanalogleft", joy(InputType::Axis, 0, 1)));
        // hats: any common bit, or centered (0)
        assert!(cfg.is_mapped_to("up", joy(InputType::Hat, 0, 1)));
        assert!(cfg.is_mapped_to("up", joy(InputType::Hat, 0, 3)));
        assert!(cfg.is_mapped_to("up", joy(InputType::Hat, 0, 0)));
        assert!(!cfg.is_mapped_to("up", joy(InputType::Hat, 0, 4)));
        assert!(!cfg.is_mapped_to("up", joy(InputType::Hat, 1, 1)));
        // unknown names
        assert!(!cfg.is_mapped_to("hotkeyenable", joy(InputType::Button, 8, 1)));
        // ES quirk: the device is not compared
        let other = Input::new(7, InputType::Button, 0, 1, false);
        assert!(cfg.is_mapped_to("a", other));
        // unconfigured mappings never match
        cfg.map_input("x", Input::new(0, InputType::Button, 2, 1, false));
        assert!(!cfg.is_mapped_to("x", joy(InputType::Button, 2, 1)));
    }

    #[test]
    fn is_mapped_like_equivalences() {
        let cfg = xbox_config();
        let axis = |id, v| joy(InputType::Axis, id, v);
        let hat = |v| joy(InputType::Hat, 0, v);

        assert!(cfg.is_mapped_like("left", hat(8)));
        assert!(cfg.is_mapped_like("left", axis(0, -1)));
        assert!(cfg.is_mapped_like("left", axis(3, -1)));
        assert!(!cfg.is_mapped_like("left", axis(0, 1)));
        assert!(!cfg.is_mapped_like("left", hat(2)));

        assert!(cfg.is_mapped_like("right", hat(2)));
        assert!(cfg.is_mapped_like("right", axis(0, 1)));
        assert!(cfg.is_mapped_like("right", axis(3, 1)));
        assert!(!cfg.is_mapped_like("right", axis(4, 1)));

        assert!(cfg.is_mapped_like("up", hat(1)));
        assert!(cfg.is_mapped_like("up", axis(1, -1)));
        assert!(cfg.is_mapped_like("up", axis(4, -1)));
        assert!(!cfg.is_mapped_like("up", axis(1, 1)));

        assert!(cfg.is_mapped_like("down", hat(4)));
        assert!(cfg.is_mapped_like("down", axis(1, 1)));
        assert!(cfg.is_mapped_like("down", axis(4, 1)));
        assert!(!cfg.is_mapped_like("down", hat(1)));

        // a released axis matches every direction of that axis
        assert!(cfg.is_mapped_like("left", axis(0, 0)));
        assert!(cfg.is_mapped_like("right", axis(0, 0)));
        // a centered hat matches every direction
        assert!(cfg.is_mapped_like("up", hat(0)));
        assert!(cfg.is_mapped_like("down", hat(0)));
        // diagonals
        assert!(cfg.is_mapped_like("up", hat(9)));
        assert!(cfg.is_mapped_like("left", hat(9)));

        // shoulders also match pageup / pagedown
        assert!(cfg.is_mapped_like("leftshoulder", joy(InputType::Button, 4, 1)));
        assert!(!cfg.is_mapped_like("leftshoulder", joy(InputType::Button, 9, 1)));
        cfg.map_input("pageup", Input::new(0, InputType::Button, 9, 1, true));
        cfg.map_input("pagedown", Input::new(0, InputType::Button, 10, 1, true));
        assert!(cfg.is_mapped_like("leftshoulder", joy(InputType::Button, 9, 1)));
        assert!(cfg.is_mapped_like("rightshoulder", joy(InputType::Button, 10, 1)));
        assert!(!cfg.is_mapped_like("rightshoulder", joy(InputType::Button, 9, 1)));

        // names are compared as is: "Left" is not "left"
        assert!(!cfg.is_mapped_like("Left", axis(3, -1)));
        // other names fall back to isMappedTo
        assert!(cfg.is_mapped_like("a", joy(InputType::Button, 0, 1)));
        // the reverse equivalence does not exist
        assert!(!cfg.is_mapped_like("leftanalogleft", hat(8)));
    }

    #[test]
    fn get_mapped_to_rules() {
        let cfg = xbox_config();
        assert_eq!(cfg.get_mapped_to(joy(InputType::Hat, 0, 1)), ["up"]);
        // centered: every direction of the hat, in name order
        assert_eq!(
            cfg.get_mapped_to(joy(InputType::Hat, 0, 0)),
            ["down", "left", "right", "up"]
        );
        assert_eq!(cfg.get_mapped_to(joy(InputType::Hat, 0, 9)), ["left", "up"]);
        assert_eq!(
            cfg.get_mapped_to(joy(InputType::Axis, 0, 0)),
            ["leftanalogleft", "leftanalogright"]
        );
        assert_eq!(
            cfg.get_mapped_to(joy(InputType::Axis, 0, 1)),
            ["leftanalogright"]
        );
        assert_eq!(cfg.get_mapped_to(joy(InputType::Button, 0, 0)), ["a"]);
        // the device is compared here
        let other = Input::new(1, InputType::Button, 0, 1, false);
        assert!(cfg.get_mapped_to(other).is_empty());
        // the same input under several names
        cfg.map_input("hotkeyenable", Input::new(0, InputType::Button, 0, 1, true));
        assert_eq!(
            cfg.get_mapped_to(joy(InputType::Button, 0, 1)),
            ["a", "hotkeyenable"]
        );
    }

    #[test]
    fn load_from_xml_reads_inputs() {
        let doc = Document::parse(
            "<inputConfig type=\"joystick\" deviceName=\"Pad\" vendorId=\"1\" productId=\"2\" deviceGUID=\"g\">\
             <input name=\"A\" type=\"button\" id=\"0\" value=\"1\" />\
             <input name=\"up\" type=\"hat\" id=\"0\" value=\"1\" />\
             <input name=\"bad\" type=\"bogus\" id=\"0\" value=\"1\" />\
             <input name=\"zero\" type=\"axis\" id=\"0x10\" value=\"0\" />\
             <other name=\"b\" type=\"button\" id=\"1\" value=\"1\" />\
             </inputConfig>",
        )
        .unwrap();
        let cfg = InputConfig::new(3, "Pad", "g");
        cfg.map_input("stale", Input::new(3, InputType::Button, 9, 1, true));
        cfg.load_from_xml(doc.child("inputConfig").unwrap());

        assert_eq!(
            cfg.get_input_by_name("a"),
            Some(Input::new(3, InputType::Button, 0, 1, true))
        );
        assert_eq!(
            cfg.get_input_by_name("up"),
            Some(Input::new(3, InputType::Hat, 0, 1, true))
        );
        // invalid types are skipped; value 0 only warns; pugixml's as_int
        // reads hex
        assert_eq!(cfg.get_input_by_name("bad"), None);
        assert_eq!(
            cfg.get_input_by_name("zero"),
            Some(Input::new(3, InputType::Axis, 16, 0, true))
        );
        assert_eq!(cfg.get_input_by_name("b"), None);
        // cleared first
        assert_eq!(cfg.get_input_by_name("stale"), None);
        // vendor and product ids are not read
        assert_eq!((cfg.get_vendor_id(), cfg.get_product_id()), (0, 0));
    }

    #[test]
    fn batocera_input_names_also_get_es_names() {
        let doc = Document::parse(
            "<inputConfig type=\"joystick\" deviceName=\"Pad\" deviceGUID=\"g\">\
             <input name=\"pageup\" type=\"button\" id=\"4\" value=\"1\" />\
             <input name=\"l2\" type=\"axis\" id=\"2\" value=\"1\" />\
             <input name=\"r3\" type=\"button\" id=\"10\" value=\"1\" />\
             <input name=\"hotkey\" type=\"button\" id=\"8\" value=\"1\" />\
             <input name=\"joystick1up\" type=\"axis\" id=\"1\" value=\"-1\" />\
             <input name=\"joystick2left\" type=\"axis\" id=\"3\" value=\"-1\" />\
             <input name=\"rightthumb\" type=\"button\" id=\"7\" value=\"1\" />\
             </inputConfig>",
        )
        .unwrap();
        let cfg = InputConfig::new(0, "Pad", "g");
        cfg.load_from_xml(doc.child("inputConfig").unwrap());
        let get = |name| {
            cfg.get_input_by_name(name)
                .map(|i| (i.r#type, i.id, i.value))
        };

        // pageup is ES's own older name: read as ES does
        assert_eq!(get("leftshoulder"), None);
        assert!(cfg.is_mapped_like("leftshoulder", joy(InputType::Button, 4, 1)));
        assert_eq!(get("lefttrigger"), Some((InputType::Axis, 2, 1)));
        assert_eq!(get("leftthumb"), None);
        assert_eq!(get("hotkeyenable"), Some((InputType::Button, 8, 1)));
        // a stick named by one direction gives both of ES's names
        assert_eq!(get("leftanalogup"), Some((InputType::Axis, 1, -1)));
        assert_eq!(get("leftanalogdown"), Some((InputType::Axis, 1, 1)));
        assert_eq!(get("rightanalogleft"), Some((InputType::Axis, 3, -1)));
        assert_eq!(get("rightanalogright"), Some((InputType::Axis, 3, 1)));
        // ES's own name wins
        assert_eq!(get("rightthumb"), Some((InputType::Button, 7, 1)));
        // Batocera's names are kept
        assert_eq!(get("pageup"), Some((InputType::Button, 4, 1)));
        assert_eq!(get("joystick1up"), Some((InputType::Axis, 1, -1)));
        assert!(cfg.is_mapped_like("up", joy(InputType::Axis, 1, -1)));
    }

    #[test]
    fn write_to_xml_formats() {
        let mut root = Element::new("inputList");

        let kb = InputConfig::new(DEVICE_KEYBOARD, "ignored", "-1");
        kb.map_input("b", Input::new(-1, InputType::Key, SDLK_ESCAPE, 1, true));
        kb.map_input("a", Input::new(-1, InputType::Key, SDLK_RETURN, 1, true));
        kb.map_input("x", Input::new(-1, InputType::Key, SDLK_a, 1, false));
        kb.write_to_xml(&mut root);

        let cec = InputConfig::new(DEVICE_CEC, "ignored", "-2");
        cec.write_to_xml(&mut root);

        let pad = InputConfig::new(2, "Pad & \"Co\"", "abc");
        pad.set_vendor_id(1118);
        pad.write_to_xml(&mut root);
        pad.set_product_id(654);
        pad.write_to_xml(&mut root);

        let mut doc = Document::new();
        doc.append_node(xml_writer::Node::Element(root));
        assert_eq!(
            doc.save(),
            "<?xml version=\"1.0\"?>\n\
             <inputList>\n\
             \t<inputConfig type=\"keyboard\" deviceName=\"Keyboard\" deviceGUID=\"-1\">\n\
             \t\t<input name=\"a\" type=\"key\" id=\"13\" value=\"1\" />\n\
             \t\t<input name=\"b\" type=\"key\" id=\"27\" value=\"1\" />\n\
             \t</inputConfig>\n\
             \t<inputConfig type=\"cec\" deviceName=\"CEC\" deviceGUID=\"-2\" />\n\
             \t<inputConfig type=\"joystick\" deviceName=\"Pad &amp; &quot;Co&quot;\" deviceGUID=\"abc\" />\n\
             \t<inputConfig type=\"joystick\" deviceName=\"Pad &amp; &quot;Co&quot;\" vendorId=\"1118\" productId=\"654\" deviceGUID=\"abc\" />\n\
             </inputList>\n"
        );
    }

    #[test]
    fn confirm_and_cancel_follow_invert_buttons() {
        let _lock = crate::core::test_lock::lock();
        // ES: confirm east ("a"), cancel south ("b")
        assert_eq!((button_ok(), button_back()), ("a", "b"));
        crate::core::settings::set_bool(INVERT_BUTTONS, true);
        assert_eq!((button_ok(), button_back()), ("b", "a"));
        crate::core::settings::set_bool(INVERT_BUTTONS, false);
        assert_eq!((button_ok(), button_back()), ("a", "b"));
    }

    #[test]
    fn x_and_y_follow_invert_xy_buttons() {
        let _lock = crate::core::test_lock::lock();
        // off by default: the names are the buttons
        assert_eq!((button_x(), button_y()), ("x", "y"));
        assert_eq!(
            (
                help_icon_name("x"),
                help_icon_name("y"),
                help_icon_name("a")
            ),
            ("x", "y", "a")
        );
        crate::core::settings::set_bool(INVERT_XY_BUTTONS, true);
        assert_eq!((button_x(), button_y()), ("y", "x"));
        // the help bar shows the button answering each action; A and B
        // are left to InvertButtons
        assert_eq!(
            (
                help_icon_name("x"),
                help_icon_name("y"),
                help_icon_name("b")
            ),
            ("y", "x", "b")
        );
        assert_eq!((button_ok(), button_back()), ("a", "b"));
        // a press of the physical Y button is the X action
        let cfg = InputConfig::new(0, "Pad", "guid");
        cfg.map_input("x", Input::new(0, InputType::Button, 2, 1, true));
        cfg.map_input("y", Input::new(0, InputType::Button, 3, 1, true));
        assert!(cfg.is_mapped_to(button_x(), joy(InputType::Button, 3, 1)));
        assert!(cfg.is_mapped_to(button_y(), joy(InputType::Button, 2, 1)));
        crate::core::settings::set_bool(INVERT_XY_BUTTONS, false);
        assert!(cfg.is_mapped_to(button_x(), joy(InputType::Button, 2, 1)));
    }

    #[test]
    fn unswapped_prompts_show_the_button_itself() {
        let _lock = crate::core::test_lock::lock();
        for swap in [false, true] {
            crate::core::settings::set_bool(INVERT_XY_BUTTONS, swap);
            for button in ["x", "y", "a", "b", "start"] {
                assert_eq!(help_icon_name(unswapped_prompt(button)), button);
            }
        }
        assert_eq!((unswapped_prompt("x"), unswapped_prompt("y")), ("y", "x"));
        crate::core::settings::set_bool(INVERT_XY_BUTTONS, false);
        assert_eq!((unswapped_prompt("x"), unswapped_prompt("y")), ("x", "y"));
    }

    #[test]
    fn confirm_and_cancel_follow_the_installation() {
        let _lock = crate::core::test_lock::lock();
        // Batocera installation: confirm south ("b"), cancel east ("a")
        crate::core::installation::set_batocera_for_test(true);
        assert_eq!((button_ok(), button_back()), ("b", "a"));
        // InvertButtons swaps them there too
        crate::core::settings::set_bool(INVERT_BUTTONS, true);
        assert_eq!((button_ok(), button_back()), ("a", "b"));
        crate::core::installation::set_batocera_for_test(false);
        assert_eq!((button_ok(), button_back()), ("b", "a"));
    }
}
