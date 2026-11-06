//! ES input configurations to Main's system mapping and back.
//!
//! **ES to Main** ([`system_map_from_es`]) replays Main's "Define joystick
//! buttons" (menu core) with the presses the ES configuration describes,
//! so the file is the one the user would get by answering Main's prompts
//! with the same buttons: d-pad test, stick tests, the twelve buttons, the
//! OSD button, "Menu: OK / Back" and "Stick 1: Tilt RIGHT / DOWN", with
//! Main's acceptance rules (an analog axis is one whose range exceeds 2,
//! a code already taken by an earlier button is refused, the minimum of an
//! analog axis that is not one of the four stick axes never reaches the
//! mapping...). ES has no question for the OSD button nor for the mouse
//! emulation: see [`OsdChoice`] and the porting notes.
//!
//! **Main to ES** ([`es_inputs_from_system_map`]) reads the entries the
//! way Main uses them (the left stick is `SYS_AXIS_X/Y` or, when 0, the
//! first stick axes, and the right stick the other pair) and assigns them
//! in the order of ES's input configuration screen with its "already
//! taken" rule.
//!
//! Both directions need the device's capabilities: ES numbers buttons,
//! axes and hats the way SDL does for that device, Main uses evdev codes.

use crate::core::backend::evdev::{AbsInfo, DeviceCaps, JoyConfig};
use crate::core::backend::hat;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig, InputType};

use super::{AXIS_FLAG, MainCode, MainMap, NUMBUTTONS, slot};

/// `KEY_MAX`.
const KEY_MAX: u16 = 0x2ff;
/// `BTN_MODE`: the guide button, Main's default OSD button.
const BTN_MODE: u16 = 0x13c;
/// `ABS_HAT0X` / `ABS_HAT3Y`.
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT3Y: u16 = 0x17;
/// Main handles key codes below 256 as keyboard keys, even on a pad.
const FIRST_JOYSTICK_CODE: u16 = 256;

/// Why an ES input did not make it into Main's mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SkipReason {
    /// The device has no such button, axis or hat.
    NotOnDevice,
    /// The button's evdev code is below 256: Main takes it for a keyboard
    /// key, never for a pad button.
    KeyboardCode,
    /// A hat value with several directions (a diagonal).
    Diagonal,
    /// A keyboard key or a CEC button.
    NotJoystick,
    /// An earlier button of the mapping already uses the same code (Main's
    /// "Define joystick buttons" refuses it).
    AlreadyMapped,
    /// The minimum direction of an analog axis that is none of the four
    /// stick axes: Main only reports the maximum of such axes (triggers).
    NeverFires,
    /// Main's system mapping has no entry for it: triggers, thumb buttons,
    /// a stick on buttons, or a stick axis beyond the four Main keeps.
    NoSlot,
}

/// An ES input left out of the mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Skipped {
    /// The ES name (`"leftshoulder"`).
    pub name: &'static str,
    pub reason: SkipReason,
}

/// Where the OSD button of the written mapping comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsdChoice {
    /// ES's hotkey, on a button no other entry uses.
    Hotkey,
    /// ES's hotkey shares its button (usually with Select): the OSD is the
    /// combo of the hotkey and Start (Select when the hotkey is Start).
    HotkeyCombo,
    /// The existing file's OSD button or combo, kept.
    Kept,
    /// No hotkey: the guide button (`BTN_MODE`), Main's own default.
    Guide,
    /// No hotkey nor guide button: the Select + Start combo.
    SelectStart,
    /// No OSD button (keyboard F12 or the MiSTer's OSD button only).
    None,
}

/// The result of [`system_map_from_es`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversion {
    pub map: MainMap,
    /// The configured ES inputs that are not in the mapping.
    pub skipped: Vec<Skipped>,
    pub osd: OsdChoice,
}

/// A device, as both sides number its inputs.
#[derive(Debug, Clone)]
pub struct Device<'a> {
    caps: &'a DeviceCaps,
    joy: JoyConfig,
}

impl<'a> Device<'a> {
    /// Builds SDL's numbering of `caps` (one `ConfigJoystick`; done when
    /// the user saves or opens a mapping, never per frame).
    pub fn new(caps: &'a DeviceCaps) -> Self {
        Self {
            caps,
            joy: JoyConfig::new(caps),
        }
    }

    /// The evdev code of SDL button `index`.
    fn button_code(&self, index: i32) -> Option<u16> {
        let index = u8::try_from(index).ok()?;
        (0..KEY_MAX).find(|&c| self.joy.button_of(usize::from(c)) == Some(index))
    }

    /// The evdev code of SDL axis `index`.
    fn axis_code(&self, index: i32) -> Option<u16> {
        let index = u8::try_from(index).ok()?;
        (0..super::ABS_MAX).find(|&c| self.joy.axis_of(usize::from(c)) == Some(index))
    }

    /// The hat pair (0-3) of SDL hat `index`.
    fn hat_pair(&self, index: i32) -> Option<u16> {
        let index = u8::try_from(index).ok()?;
        (0..4u16).find(|&p| self.joy.hat_of(usize::from(p)) == Some(index))
    }

    fn absinfo(&self, axis: u16) -> Option<AbsInfo> {
        self.caps.absinfo.get(usize::from(axis)).copied().flatten()
    }

    /// Main's "analog" test of the define procedure: a range above 2.
    fn is_analog(&self, axis: u16) -> bool {
        self.absinfo(axis).is_some_and(|a| a.maximum > 2)
    }

    /// Main reports both directions of `-1..1` and `0..2` axes (hats,
    /// digital d-pads) whatever the stick axes are.
    fn is_digital_range(&self, axis: u16) -> bool {
        self.absinfo(axis).is_some_and(|a| {
            (a.minimum == -1 && a.maximum == 1) || (a.minimum == 0 && a.maximum == 2)
        })
    }

    /// Main's code of an ES input.
    pub fn main_code(&self, input: &Input) -> Result<MainCode, SkipReason> {
        match input.r#type {
            InputType::Button => {
                let code = self.button_code(input.id).ok_or(SkipReason::NotOnDevice)?;
                if code < FIRST_JOYSTICK_CODE {
                    return Err(SkipReason::KeyboardCode);
                }
                Ok(MainCode::Key(code))
            }
            InputType::Axis => {
                let axis = self.axis_code(input.id).ok_or(SkipReason::NotOnDevice)?;
                Ok(if input.value > 0 {
                    MainCode::AxisMax(axis)
                } else {
                    MainCode::AxisMin(axis)
                })
            }
            InputType::Hat => {
                let pair = self.hat_pair(input.id).ok_or(SkipReason::NotOnDevice)?;
                let x = ABS_HAT0X + pair * 2;
                let y = x + 1;
                match u8::try_from(input.value).unwrap_or(0) {
                    hat::UP => Ok(MainCode::AxisMin(y)),
                    hat::RIGHT => Ok(MainCode::AxisMax(x)),
                    hat::DOWN => Ok(MainCode::AxisMax(y)),
                    hat::LEFT => Ok(MainCode::AxisMin(x)),
                    _ => Err(SkipReason::Diagonal),
                }
            }
            _ => Err(SkipReason::NotJoystick),
        }
    }

    /// The ES input of a Main code (`device_id`: ES's device id, the SDL
    /// instance id). Hat axes SDL turned into a hat give hat inputs, other
    /// axes axis inputs.
    pub fn es_input(&self, code: MainCode, device_id: i32) -> Option<Input> {
        let input =
            |r#type, id: u8, value| Some(Input::new(device_id, r#type, id.into(), value, true));
        match code {
            MainCode::Key(c) => {
                let b = self.joy.button_of(usize::from(c))?;
                input(InputType::Button, b, 1)
            }
            MainCode::AxisMin(a) | MainCode::AxisMax(a) => {
                let max = matches!(code, MainCode::AxisMax(_));
                if (ABS_HAT0X..=ABS_HAT3Y).contains(&a)
                    && let Some(h) = self.joy.hat_of(usize::from((a - ABS_HAT0X) / 2))
                {
                    let is_x = (a - ABS_HAT0X).is_multiple_of(2);
                    let dir = match (is_x, max) {
                        (true, false) => hat::LEFT,
                        (true, true) => hat::RIGHT,
                        (false, false) => hat::UP,
                        (false, true) => hat::DOWN,
                    };
                    return input(InputType::Hat, h, i32::from(dir));
                }
                let id = self.joy.axis_of(usize::from(a))?;
                input(InputType::Axis, id, if max { 1 } else { -1 })
            }
        }
    }

    /// Whether Main ever produces `code` on this device once the stick
    /// axes `sticks` (entries 24-27) are known.
    fn fires(&self, code: MainCode, sticks: &[u32]) -> bool {
        match code {
            MainCode::Key(c) => c >= FIRST_JOYSTICK_CODE,
            MainCode::AxisMax(_) => true,
            MainCode::AxisMin(a) => {
                self.is_digital_range(a)
                    || sticks.iter().any(|&s| s != 0 && (s & 0xFFFF) as u16 == a)
            }
        }
    }
}

/// The ES names of the twelve buttons of a system mapping, by slot.
const BUTTON_NAMES: [(usize, &str); 12] = [
    (slot::RIGHT, "right"),
    (slot::LEFT, "left"),
    (slot::DOWN, "down"),
    (slot::UP, "up"),
    (slot::A, "a"),
    (slot::B, "b"),
    (slot::X, "x"),
    (slot::Y, "y"),
    (slot::L, "leftshoulder"),
    (slot::R, "rightshoulder"),
    (slot::SELECT, "select"),
    (slot::START, "start"),
];

/// The ES names [`system_map_from_es`] reads.
const READ_NAMES: [&str; 21] = [
    "right",
    "left",
    "down",
    "up",
    "a",
    "b",
    "x",
    "y",
    "leftshoulder",
    "rightshoulder",
    "select",
    "start",
    "hotkeyenable",
    "leftanalogright",
    "leftanalogleft",
    "leftanalogdown",
    "leftanalogup",
    "rightanalogright",
    "rightanalogleft",
    "rightanalogdown",
    "rightanalogup",
];

/// The ES inputs Main's system mapping has no entry for (reported as
/// skipped by [`system_map_from_es`]).
const NO_SLOT_NAMES: [&str; 4] = ["lefttrigger", "righttrigger", "leftthumb", "rightthumb"];

/// The ES inputs of a configuration, converted once.
struct EsCodes {
    codes: [Option<MainCode>; READ_NAMES.len()],
    skipped: Vec<Skipped>,
}

impl EsCodes {
    fn new(config: &InputConfig, device: &Device) -> Self {
        let mut codes = [None; READ_NAMES.len()];
        let mut skipped = Vec::new();
        for (i, name) in READ_NAMES.iter().enumerate() {
            let Some(input) = config.get_input_by_name(name).filter(|i| i.configured) else {
                continue;
            };
            match device.main_code(&input) {
                Ok(code) => codes[i] = Some(code),
                Err(reason) => skipped.push(Skipped { name, reason }),
            }
        }
        Self { codes, skipped }
    }

    fn get(&self, name: &str) -> Option<MainCode> {
        let i = READ_NAMES.iter().position(|n| *n == name)?;
        self.codes[i]
    }

    /// What the device produces when the user does the `positive` action
    /// (tilt right, tilt down): that input, or the other direction of the
    /// axis of the `negative` one.
    fn tilt(&self, positive: &str, negative: &str) -> Option<MainCode> {
        self.get(positive).or_else(|| match self.get(negative)? {
            MainCode::AxisMin(a) => Some(MainCode::AxisMax(a)),
            MainCode::AxisMax(a) => Some(MainCode::AxisMin(a)),
            MainCode::Key(_) => None,
        })
    }

    fn skip(&mut self, name: &'static str, reason: SkipReason) {
        if !self.skipped.iter().any(|s| s.name == name) {
            self.skipped.push(Skipped { name, reason });
        }
    }
}

/// Converts an ES joystick configuration into Main's system mapping for
/// the same device (`caps`: its capabilities). `existing`: the device's
/// current system mapping, whose mouse-emulation entries (which ES cannot
/// express) and OSD button (when ES has no hotkey) are kept.
///
/// Pure: the caller writes the result with
/// [`MapFiles::save_map`](super::MapFiles::save_map) when the user saves.
pub fn system_map_from_es(
    config: &InputConfig,
    caps: &DeviceCaps,
    existing: Option<&MainMap>,
) -> Conversion {
    let device = Device::new(caps);
    let mut es = EsCodes::new(config, &device);
    let mut map = [0u32; NUMBUTTONS];

    // DPAD test and stick tests: the analog axes, in the order found
    let mut sticks: Vec<u16> = Vec::with_capacity(4);
    let analog_max = |code: Option<MainCode>| match code {
        Some(MainCode::AxisMax(a)) if device.is_analog(a) => Some(a),
        _ => None,
    };
    if let Some(x) = analog_max(es.tilt("right", "left")) {
        sticks.push(x);
        // the vertical test accepts a range above 1
        if let Some(MainCode::AxisMax(y)) = es.tilt("down", "up")
            && y != x
            && device.absinfo(y).is_some_and(|a| a.maximum > 1)
        {
            sticks.push(y);
        }
    }
    for (right, left, down, up) in [
        (
            "leftanalogright",
            "leftanalogleft",
            "leftanalogdown",
            "leftanalogup",
        ),
        (
            "rightanalogright",
            "rightanalogleft",
            "rightanalogdown",
            "rightanalogup",
        ),
    ] {
        if sticks.len() >= 4 {
            break;
        }
        // skipping a stick's X test skips its Y test too
        let Some(x) = analog_max(es.tilt(right, left)).filter(|a| !sticks.contains(a)) else {
            continue;
        };
        sticks.push(x);
        if sticks.len() < 4
            && let Some(y) = analog_max(es.tilt(down, up)).filter(|a| !sticks.contains(a))
        {
            sticks.push(y);
        }
    }
    for (i, a) in sticks.iter().enumerate() {
        map[slot::AXIS1_X + i] = u32::from(*a) | AXIS_FLAG;
    }
    let stick_entries = map[slot::AXIS1_X..=slot::AXIS2_Y].to_vec();

    // the twelve buttons
    for (index, name) in BUTTON_NAMES {
        let Some(code) = es.get(name) else {
            continue;
        };
        if !device.fires(code, &stick_entries) {
            es.skip(name, SkipReason::NeverFires);
            continue;
        }
        let value = u32::from(code.encode());
        if map[..index].contains(&value) {
            es.skip(name, SkipReason::AlreadyMapped);
            continue;
        }
        map[index] = value;
    }

    // mouse emulation: no ES equivalent, kept
    if let Some(old) = existing {
        map[slot::MS_RIGHT..=slot::MS_BTN_EMU]
            .copy_from_slice(&old.0[slot::MS_RIGHT..=slot::MS_BTN_EMU]);
        map[slot::AXIS_MX] = old.0[slot::AXIS_MX];
        map[slot::AXIS_MY] = old.0[slot::AXIS_MY];
    }

    // OSD button
    let usable = |code: Option<MainCode>| code.filter(|c| device.fires(*c, &stick_entries));
    let hotkey = usable(es.get("hotkeyenable"));
    if es.get("hotkeyenable").is_some() && hotkey.is_none() {
        es.skip("hotkeyenable", SkipReason::NeverFires);
    }
    let start = map[slot::START];
    let select = map[slot::SELECT];
    let kept = existing.filter(|old| old.0[slot::OSD] != 0);
    let (osd, combo, choice) = if let Some(h) = hotkey {
        let h = u32::from(h.encode());
        if let Some(old) = kept.filter(|old| old.0[slot::OSD] == h) {
            (old.0[slot::OSD], old.0[slot::OSD_COMBO], OsdChoice::Kept)
        } else if !map[..=slot::START].contains(&h) {
            (h, h, OsdChoice::Hotkey)
        } else if start != 0 && start != h {
            (h, start, OsdChoice::HotkeyCombo)
        } else if select != 0 && select != h {
            (h, select, OsdChoice::HotkeyCombo)
        } else {
            (h, h, OsdChoice::Hotkey)
        }
    } else if let Some(old) = kept {
        (old.0[slot::OSD], old.0[slot::OSD_COMBO], OsdChoice::Kept)
    } else if caps.has_key(usize::from(BTN_MODE))
        && !map[..=slot::START].contains(&u32::from(BTN_MODE))
    {
        let g = u32::from(BTN_MODE);
        (g, g, OsdChoice::Guide)
    } else if select != 0 && start != 0 {
        (select, start, OsdChoice::SelectStart)
    } else {
        (0, 0, OsdChoice::None)
    };
    map[slot::OSD] = osd;
    map[slot::OSD_COMBO] = if combo != 0 { combo } else { osd };

    // Menu: OK / Back (ES's accept / back)
    let menu = |name: &str| {
        usable(es.get(name))
            .map(|c| u32::from(c.encode()))
            .unwrap_or(0)
    };
    map[slot::MENU_FUNC] = (menu("b") << 16) | menu("a");

    // Stick 1: Tilt RIGHT / DOWN
    if let Some(x) = analog_max(es.tilt("leftanalogright", "leftanalogleft")) {
        map[slot::AXIS_X] = u32::from(x) | AXIS_FLAG;
    }
    if let Some(y) = analog_max(es.tilt("leftanalogdown", "leftanalogup"))
        && u32::from(y) != map[slot::AXIS_X] & 0xFFFF
    {
        map[slot::AXIS_Y] = u32::from(y) | AXIS_FLAG;
    }

    // stick inputs that ended nowhere, and inputs Main has no entry for
    for name in [
        "leftanalogright",
        "leftanalogleft",
        "leftanalogdown",
        "leftanalogup",
        "rightanalogright",
        "rightanalogleft",
        "rightanalogdown",
        "rightanalogup",
    ] {
        let Some(code) = es.get(name) else {
            continue;
        };
        let placed = code.axis().is_some_and(|a| {
            map[slot::AXIS1_X..=slot::AXIS_Y]
                .iter()
                .any(|&e| e != 0 && (e & 0xFFFF) as u16 == a)
        });
        if !placed {
            es.skip(name, SkipReason::NoSlot);
        }
    }
    for name in NO_SLOT_NAMES {
        if config.get_input_by_name(name).is_some_and(|i| i.configured) {
            es.skip(name, SkipReason::NoSlot);
        }
    }

    Conversion {
        map: MainMap(map),
        skipped: es.skipped,
        osd: choice,
    }
}

/// The result of [`es_inputs_from_system_map`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadBack {
    /// ES names (lowercase) and inputs, in the order of ES's input
    /// configuration screen.
    pub inputs: Vec<(&'static str, Input)>,
    /// The inputs ES cannot skip (`up`, `down`, `left`, `right`, `a`) that
    /// the mapping does not give: the configuration is then incomplete and
    /// the user must finish it in ES's screen.
    pub missing: Vec<&'static str>,
}

impl ReadBack {
    /// Whether every input ES requires is there.
    pub fn is_complete(&self) -> bool {
        self.missing.is_empty()
    }

    /// Replaces the content of `config` with these inputs.
    pub fn apply_to(&self, config: &InputConfig) {
        config.clear();
        for (name, input) in &self.inputs {
            config.map_input(name, *input);
        }
    }
}

/// An analog stick as `[x, y]` axis codes.
pub type Stick = [Option<u16>; 2];

/// The analog sticks Main sends to the cores, left and right: `stick_l` /
/// `stick_r` of `input.cpp`, computed when the mapping is loaded.
pub fn sticks(map: &MainMap) -> (Stick, Stick) {
    let m = &map.0;
    let ax = if m[slot::AXIS_X] != 0 {
        m[slot::AXIS_X]
    } else {
        m[slot::AXIS1_X]
    };
    let ay = if m[slot::AXIS_Y] != 0 {
        m[slot::AXIS_Y]
    } else {
        m[slot::AXIS1_Y]
    };
    let analog = |i: usize| (m[i] >> 16) == 2;
    let (mut left, mut right) = ([None; 2], [None; 2]);
    if ax == m[slot::AXIS1_X] {
        left[0] = Some(slot::AXIS1_X);
        if analog(slot::AXIS2_X) {
            right[0] = Some(slot::AXIS2_X);
        }
    }
    if ay == m[slot::AXIS1_Y] {
        left[1] = Some(slot::AXIS1_Y);
        if analog(slot::AXIS2_Y) {
            right[1] = Some(slot::AXIS2_Y);
        }
    }
    if ax == m[slot::AXIS2_X] {
        left[0] = Some(slot::AXIS2_X);
        if analog(slot::AXIS1_X) {
            right[0] = Some(slot::AXIS1_X);
        }
    }
    if ay == m[slot::AXIS2_Y] {
        left[1] = Some(slot::AXIS2_Y);
        if analog(slot::AXIS1_Y) {
            right[1] = Some(slot::AXIS1_Y);
        }
    }
    let code = |i: Option<usize>| i.filter(|&i| m[i] != 0).map(|i| m[i] as u16);
    (
        [code(left[0]), code(left[1])],
        [code(right[0]), code(right[1])],
    )
}

/// ES's non-skippable inputs.
const REQUIRED: [&str; 5] = ["up", "down", "left", "right", "a"];

/// Reads Main's system mapping of a device as an ES configuration
/// (`device_id`: ES's id of the device). Main's entries without an ES
/// equivalent (mouse emulation, "Menu: OK / Back" when they differ from A
/// / B) are not read; ES's triggers and thumb buttons have no entry in
/// Main's system mapping.
pub fn es_inputs_from_system_map(map: &MainMap, caps: &DeviceCaps, device_id: i32) -> ReadBack {
    let device = Device::new(caps);
    let mut candidates: Vec<(&'static str, Option<MainCode>)> = Vec::with_capacity(21);
    let entry = |i: usize| MainCode::decode(map.code(i));
    for (name, index) in [
        ("up", slot::UP),
        ("down", slot::DOWN),
        ("left", slot::LEFT),
        ("right", slot::RIGHT),
        ("start", slot::START),
        ("select", slot::SELECT),
        ("a", slot::A),
        ("b", slot::B),
        ("x", slot::X),
        ("y", slot::Y),
        ("leftshoulder", slot::L),
        ("rightshoulder", slot::R),
    ] {
        candidates.push((name, entry(index)));
    }
    let (left, right) = sticks(map);
    for (prefix, [x, y]) in [("left", left), ("right", right)] {
        let names: [&'static str; 4] = if prefix == "left" {
            [
                "leftanalogup",
                "leftanalogdown",
                "leftanalogleft",
                "leftanalogright",
            ]
        } else {
            [
                "rightanalogup",
                "rightanalogdown",
                "rightanalogleft",
                "rightanalogright",
            ]
        };
        candidates.push((names[0], y.map(MainCode::AxisMin)));
        candidates.push((names[1], y.map(MainCode::AxisMax)));
        candidates.push((names[2], x.map(MainCode::AxisMin)));
        candidates.push((names[3], x.map(MainCode::AxisMax)));
    }
    candidates.push(("hotkeyenable", entry(slot::OSD)));

    // GuiInputConfig::assign's rule, on a scratch configuration
    let scratch = InputConfig::new(device_id, "", "");
    let mut inputs = Vec::new();
    for (name, code) in candidates {
        let Some(input) = code.and_then(|c| device.es_input(c, device_id)) else {
            continue;
        };
        if !scratch.get_mapped_to(input).is_empty()
            && !scratch.is_mapped_to(name, input)
            && name != "hotkeyenable"
        {
            continue;
        }
        scratch.map_input(name, input);
        inputs.push((name, input));
    }
    let missing = REQUIRED
        .iter()
        .copied()
        .filter(|r| !inputs.iter().any(|(n, _)| n == r))
        .collect();
    ReadBack { inputs, missing }
}

/// Whether an ES configuration is one this module converts (a joystick,
/// not the keyboard nor CEC).
pub fn is_joystick_config(config: &InputConfig) -> bool {
    config.get_device_id() > DEVICE_KEYBOARD
}

/// A copy of what [`system_map_from_es`] reads of `config` (the inputs it
/// converts or reports), for a conversion on a background thread (the
/// input manager's configurations are shared on the UI thread).
pub fn conversion_snapshot(config: &InputConfig) -> InputConfig {
    let copy = InputConfig::new(
        config.get_device_id(),
        config.get_device_name(),
        config.get_device_guid_string(),
    );
    for name in READ_NAMES.iter().chain(&NO_SLOT_NAMES) {
        if let Some(input) = config.get_input_by_name(name) {
            copy.map_input(name, input);
        }
    }
    copy
}
