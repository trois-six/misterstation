//! Per-core mappings (`<core>_input_<id>_v3.map`).
//!
//! A core declares its buttons in its configuration string (`J1,A,B,...`,
//! optionally `jn,...` and `jp,...`), which Main reads from the FPGA while
//! the core runs; MiSTerStation cannot read it offline. Without a per-core
//! file, Main derives the core's mapping from the system mapping each time
//! the core starts (`map_joystick`), so writing the system mapping is
//! enough for every core. [`default_core_map`] reproduces that derivation
//! for a caller that knows the names, e.g. from an arcade `.mra`
//! (`<buttons names="..." default="..."/>`, which overrides the core's `J`
//! and `jn` lists). Per-core files the user made in Main's OSD can be
//! listed and removed through [`MapFiles`](super::MapFiles).

use super::{MainMap, NUMBUTTONS, slot};

/// `DPAD_COUNT`.
const DPAD_COUNT: usize = 4;

/// Most names Main reads (`NUMBUTTONS - DPAD_COUNT`).
const MAX_NAMES: usize = NUMBUTTONS - DPAD_COUNT;

/// The button names of a core, as `read_buttons` prepares them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoreButtons {
    /// `joy_names`: the `J` list (or the MRA's `names`), as given.
    names: Vec<String>,
    /// `joy_nnames`: the names used for the name mapping.
    nnames: Vec<String>,
    /// `joy_pnames`: the `jp` list, when the core has one.
    pnames: Option<Vec<String>>,
}

/// `substrcpy(d, s, idx)`: field `idx` of a comma-separated list.
fn field(s: &str, idx: usize) -> &str {
    s.split(',').nth(idx).unwrap_or("")
}

/// `trim`: spaces only.
fn trim(s: &str) -> &str {
    s.trim_matches(' ')
}

impl CoreButtons {
    /// From the lists of a core's configuration string, each without its
    /// `J1,` / `jn,` / `jp,` prefix.
    pub fn new(j: &str, jn: Option<&str>, jp: Option<&str>) -> Self {
        let mut names = Vec::new();
        let mut nnames = Vec::new();
        for n in 0..MAX_NAMES {
            let name = field(j, n);
            if name.is_empty() {
                break;
            }
            // the part before '(' is the name: "Fire (Jump)" -> "Fire"
            let nname = trim(name.split('(').next().unwrap_or(""));
            if nname.is_empty() {
                break;
            }
            names.push(name.to_owned());
            nnames.push(nname.to_owned());
        }
        let count = names.len();
        if let Some(jn) = jn.filter(|s| !s.is_empty()) {
            nnames = (0..count).map(|n| trim(field(jn, n)).to_owned()).collect();
        }
        let pnames = jp
            .filter(|s| !s.is_empty())
            .map(|jp| (0..count).map(|n| trim(field(jp, n)).to_owned()).collect());
        Self {
            names,
            nnames,
            pnames,
        }
    }

    /// From an arcade `.mra`'s `<buttons>` element (`names`, `default`)
    /// and the core's own `jp` list, if any.
    pub fn from_mra(names: &str, default: Option<&str>, core_jp: Option<&str>) -> Self {
        Self::new(names, default, core_jp)
    }

    /// `joy_count`.
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.names.len()
    }

    /// The names as the core gives them (Main's OSD shows these).
    pub fn names(&self) -> &[String] {
        &self.names
    }
}

/// `is_fire`: "Fire", "Fire 1".."Fire 4", "Button 1".."Button 4".
fn is_fire(name: &str) -> u8 {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("fire") || lower.starts_with("button") {
        if lower == "fire" || name.contains('1') {
            return 1;
        }
        for (digit, n) in [('2', 2), ('3', 3), ('4', 4)] {
            if name.contains(digit) {
                return n;
            }
        }
    }
    0
}

/// `map_joystick`: the mapping Main gives a core that has no per-core
/// file, from the system mapping `system`. `gamepad_defaults`: the
/// `MiSTer.ini` option (1: positional `jp` names when the core has them);
/// `is_psx`: the running core is the PlayStation core, whose d-pad does
/// not also follow the analog stick.
pub fn default_core_map(
    system: &MainMap,
    buttons: &CoreButtons,
    gamepad_defaults: bool,
    is_psx: bool,
) -> MainMap {
    let mm = &system.0;
    let mut map = [0u32; NUMBUTTONS];
    for i in slot::RIGHT..=slot::UP {
        map[i] = mm[i] & 0xFFFF;
    }
    if mm[slot::AXIS_X] != 0 && !is_psx {
        let key = u32::from(super::KEY_EMU) + (u32::from(mm[slot::AXIS_X] as u16) << 1);
        map[slot::LEFT] |= key << 16;
        map[slot::RIGHT] |= (key + 1) << 16;
    }
    if mm[slot::AXIS_Y] != 0 && !is_psx {
        let key = u32::from(super::KEY_EMU) + (u32::from(mm[slot::AXIS_Y] as u16) << 1);
        map[slot::UP] |= key << 16;
        map[slot::DOWN] |= (key + 1) << 16;
    }

    let positional = gamepad_defaults && buttons.pnames.is_some();
    let empty = String::new();
    let mut n = 0;
    for (i, name) in buttons.names.iter().enumerate() {
        if name == "-" {
            continue;
        }
        let idx = i + DPAD_COUNT;
        // Main quirk kept: the n-th name (n not counting "-" entries) is
        // used for the i-th button
        let source = if positional {
            buttons.pnames.as_ref().and_then(|p| p.get(n))
        } else {
            buttons.nnames.get(n)
        }
        .unwrap_or(&empty);
        let btn = source.split('|').next().unwrap_or("");
        let is = |s: &str| btn.eq_ignore_ascii_case(s);
        let from = if is("A") || is("Jump") || is_fire(btn) == 1 {
            Some(slot::A)
        } else if is("B") || is_fire(btn) == 2 {
            Some(slot::B)
        } else if is("X") || is("C") || is_fire(btn) == 3 {
            Some(slot::X)
        } else if is("Y") || is("D") || is_fire(btn) == 4 {
            Some(slot::Y)
        } else if is("R") || is("RT") || is("Coin") {
            // Genesis C and Z  and TG16 V and VI
            Some(slot::R)
        } else if is("L") || is("LT") {
            Some(slot::L)
        } else if is("Select") || is("Mode") || is("Game Select") || is("Start 2P") {
            Some(slot::SELECT)
        } else if is("Start") || is("Run") || is("Pause") || is("Start 1P") {
            Some(slot::START)
        } else {
            None
        };
        if let Some(from) = from
            && idx < NUMBUTTONS
        {
            map[idx] = mm[from];
        }
        n += 1;
    }
    MainMap(map)
}
