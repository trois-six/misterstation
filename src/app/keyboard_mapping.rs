//! Batocera's pad-to-keyboard files (`es-app/src/KeyboardMapping.{h,cpp}`),
//! re-implemented from their behavior for a Batocera installation (not in
//! RetroPie ES).
//!
//! Batocera's `evmapy` turns pad buttons into keyboard keys while a game
//! runs. What to send is read from `.keys` files (JSON): a game's own
//! (`<rom>.keys`, `padto.keys` in a folder game), the user's per system
//! (`/userdata/system/configs/evmapy/<system>.keys`), then Batocera's
//! (`/usr/share/evmapy`), merged by `emulatorlauncher` trigger by
//! trigger with `any.keys` and the hotkeys file. Each file holds
//! `actions_player1` to `actions_player4` (and `actions_gun<N>`) arrays of
//! actions: `trigger` (a pad input, or a list of inputs pressed
//! together), `type` (`key`, `mouse`, `exec`), `target` (a key, or a list
//! of keys sent together), and optionally `mode`, `hold`, `description`.
//!
//! [`KeyMappingFile`] is what the editor (`gui_key_mapping_editor`) shows
//! and changes: the actions whose inputs and keys it knows
//! ([`TRIGGER_NAMES`], [`KEY_MAP`]), per player.
//!
//! Batocera bug fixed: Batocera's editor wrote back only what it had
//! loaded, so saving a file lost the rest of it: the actions with an
//! input or a key it does not list (`["hotkey", "start"]` sending
//! `KEY_EXIT`, the hotkeys an `any.keys` extends to players 2 to 4), the
//! players after the fourth, the gun actions, the members it ignores
//! (`hold`, a theme's or a tool's own), and the list form and order of the
//! inputs and keys of the actions it did not change. Here a loaded file
//! keeps its document: the actions not shown are written back as read, at
//! their place; an unchanged action is written as read; a changed one gets
//! Batocera's form and keeps its other members; the other top-level
//! members stay where they were. An action the user defines again for the
//! same inputs replaces the one that was not shown.
//!
//! Nothing here runs off a Batocera installation (the callers check
//! `installation::is_batocera`), and nothing is read until a menu or a
//! theme binding asks: one `stat` per file asked (cached by
//! `file_system_util::exists`), the file parsed only when a menu opens.

use std::collections::BTreeSet;

use crate::app::file_data::{FileDataRef, FileType};
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::system_data::SystemData;
use crate::core::paths;
use crate::core::utils::{file_system_util as fs, string_util};

/// `KeyMappingFile::KeyName`: an evdev key or input name, and its name in
/// the `.p2k.cfg` files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyName {
    pub key: &'static str,
    pub p2kname: String,
    pub p2kname_alt: &'static str,
}

impl KeyName {
    /// `KeyName(k, p2k, p2kAlt)`: without a `.p2k.cfg` name, the key in
    /// lower case after its first `_` (`KEY_A` is `a`).
    fn new(key: &'static str, p2k: &str, p2k_alt: &'static str) -> Self {
        let p2kname = if !p2k.is_empty() {
            p2k.to_owned()
        } else if let Some(pos) = key.find('_') {
            string_util::to_lower(&key[pos + 1..])
        } else {
            string_util::to_lower(key)
        };
        Self {
            key,
            p2kname,
            p2kname_alt: p2k_alt,
        }
    }
}

/// `keyMap`: the keys the editor offers (and keeps when loading a `key`
/// action), with their `.p2k.cfg` names.
pub const KEY_MAP: &[(&str, &str, &str)] = &[
    ("KEY_ESC", "", ""),
    ("KEY_1", "", ""),
    ("KEY_2", "", ""),
    ("KEY_3", "", ""),
    ("KEY_4", "", ""),
    ("KEY_5", "", ""),
    ("KEY_6", "", ""),
    ("KEY_7", "", ""),
    ("KEY_8", "", ""),
    ("KEY_9", "", ""),
    ("KEY_0", "", ""),
    ("KEY_MINUS", "s02", "-"),
    ("KEY_EQUAL", "s03", "="),
    ("KEY_BACKSPACE", "", ""),
    ("KEY_TAB", "", ""),
    ("KEY_Q", "", ""),
    ("KEY_W", "", ""),
    ("KEY_E", "", ""),
    ("KEY_R", "", ""),
    ("KEY_T", "", ""),
    ("KEY_Y", "", ""),
    ("KEY_U", "", ""),
    ("KEY_I", "", ""),
    ("KEY_O", "", ""),
    ("KEY_P", "", ""),
    ("KEY_LEFTBRACE", "s04", "["),
    ("KEY_RIGHTBRACE", "s05", "]"),
    ("KEY_ENTER", "", ""),
    ("KEY_LEFTCTRL", "", ""),
    ("KEY_A", "", ""),
    ("KEY_S", "", ""),
    ("KEY_D", "", ""),
    ("KEY_F", "", ""),
    ("KEY_G", "", ""),
    ("KEY_H", "", ""),
    ("KEY_J", "", ""),
    ("KEY_K", "", ""),
    ("KEY_L", "", ""),
    ("KEY_SEMICOLON", "s06", ":"),
    ("KEY_APOSTROPHE", "s07", "\""),
    ("KEY_GRAVE", "s01", "~"),
    ("KEY_LEFTSHIFT", "", ""),
    ("KEY_BACKSLASH", "s08", "\\"),
    ("KEY_Z", "", ""),
    ("KEY_X", "", ""),
    ("KEY_C", "", ""),
    ("KEY_V", "", ""),
    ("KEY_B", "", ""),
    ("KEY_N", "", ""),
    ("KEY_M", "", ""),
    ("KEY_COMMA", "s09", ","),
    ("KEY_DOT", "s10", "."),
    ("KEY_SLASH", "s11", "/"),
    ("KEY_RIGHTSHIFT", "", ""),
    ("KEY_KPASTERISK", "", ""),
    ("KEY_LEFTALT", "", ""),
    ("KEY_SPACE", "", ""),
    ("KEY_CAPSLOCK", "", ""),
    ("KEY_F1", "", ""),
    ("KEY_F2", "", ""),
    ("KEY_F3", "", ""),
    ("KEY_F4", "", ""),
    ("KEY_F5", "", ""),
    ("KEY_F6", "", ""),
    ("KEY_F7", "", ""),
    ("KEY_F8", "", ""),
    ("KEY_F9", "", ""),
    ("KEY_F10", "", ""),
    ("KEY_NUMLOCK", "", ""),
    ("KEY_SCROLLLOCK", "", ""),
    ("KEY_KP7", "", ""),
    ("KEY_KP8", "", ""),
    ("KEY_KP9", "", ""),
    ("KEY_KPMINUS", "", ""),
    ("KEY_KP4", "", ""),
    ("KEY_KP5", "", ""),
    ("KEY_KP6", "", ""),
    ("KEY_KPPLUS", "", ""),
    ("KEY_KP1", "", ""),
    ("KEY_KP2", "", ""),
    ("KEY_KP3", "", ""),
    ("KEY_KP0", "", ""),
    ("KEY_KPDOT", "", ""),
    ("KEY_F11", "", ""),
    ("KEY_F12", "", ""),
    ("KEY_KPENTER", "", ""),
    ("KEY_RIGHTCTRL", "", ""),
    ("KEY_KPSLASH", "", ""),
    ("KEY_RIGHTALT", "", ""),
    ("KEY_HOME", "", ""),
    ("KEY_UP", "", ""),
    ("KEY_PAGEUP", "", ""),
    ("KEY_LEFT", "", ""),
    ("KEY_RIGHT", "", ""),
    ("KEY_END", "", ""),
    ("KEY_DOWN", "", ""),
    ("KEY_PAGEDOWN", "", ""),
    ("KEY_INSERT", "", ""),
    ("KEY_DELETE", "", ""),
    ("KEY_PAUSE", "", ""),
    ("KEY_PRINT", "", ""),
    ("KEY_MENU", "", ""),
    ("KEY_LEFTMETA", "", ""),
    ("KEY_RIGHTMETA", "", ""),
    ("BTN_LEFT", "", ""),
    ("BTN_RIGHT", "", ""),
    ("BTN_MIDDLE", "", ""),
];

/// `triggerNames`: the pad inputs an action may be triggered by, with
/// their `.p2k.cfg` names.
pub const TRIGGER_NAMES: &[(&str, &str)] = &[
    ("up", ""),
    ("down", ""),
    ("left", ""),
    ("right", ""),
    ("start", ""),
    ("select", ""),
    ("a", ""),
    ("b", ""),
    ("x", ""),
    ("y", ""),
    ("joystick1up", "j1up"),
    ("joystick1left", "j1left"),
    ("joystick2up", "j2up"),
    ("joystick2left", "j2left"),
    ("pageup", "l1"),
    ("pagedown", "r1"),
    ("l2", ""),
    ("r2", ""),
    ("l3", ""),
    ("r3", ""),
    ("hotkey", ""),
    ("joystick1down", "j1down"),
    ("joystick1right", "j1right"),
    ("joystick2down", "j2down"),
    ("joystick2right", "j2right"),
];

/// `targetOrders`: the modifiers, written (and shown) first.
const TARGET_ORDERS: &[&str] = &[
    "KEY_LEFTCTRL",
    "KEY_LEFTMETA",
    "KEY_LEFTSHIFT",
    "KEY_LEFTALT",
    "KEY_RIGHTCTRL",
    "KEY_RIGHTMETA",
    "KEY_RIGHTSHIFT",
    "KEY_RIGHTALT",
];

/// The players a file holds (`actions_player1` to `4`).
pub const MAX_PLAYERS: usize = 4;

fn key_names() -> impl Iterator<Item = KeyName> {
    KEY_MAP.iter().map(|(k, p, a)| KeyName::new(k, p, a))
}

fn trigger_key_names() -> impl Iterator<Item = KeyName> {
    TRIGGER_NAMES.iter().map(|(k, p)| KeyName::new(k, p, ""))
}

/// `checkTriggerExists(target, type)`: a known pad input; for a `mouse`
/// action, a stick (`joystick1`, `joystick2`).
pub fn check_trigger_exists(target: &str, kind: &str) -> bool {
    if kind == "mouse" {
        return target == "joystick1" || target == "joystick2";
    }
    TRIGGER_NAMES.iter().any(|(k, _)| *k == target)
}

/// `checkTargetExists(target)`: a key of [`KEY_MAP`].
pub fn check_target_exists(target: &str) -> bool {
    KEY_MAP.iter().any(|(k, _, _)| *k == target)
}

/// `getTriggerFromP2k(target)`: the input named `target` in a
/// `.p2k.cfg` file, empty when unknown.
pub fn get_trigger_from_p2k(target: &str) -> String {
    trigger_key_names()
        .find(|m| m.p2kname == target || m.p2kname_alt == target)
        .map(|m| m.key.to_owned())
        .unwrap_or_default()
}

/// `getTargetFromP2k(target)`: the key named `target` in a `.p2k.cfg`
/// file, empty when unknown.
pub fn get_target_from_p2k(target: &str) -> String {
    key_names()
        .find(|m| m.p2kname == target || m.p2kname_alt == target)
        .map(|m| m.key.to_owned())
        .unwrap_or_default()
}

/// The inputs of a trigger written as text (`"hotkey + start"`): split at
/// spaces and `+`.
fn trigger_set(names: &str) -> BTreeSet<String> {
    names
        .split([' ', '+'])
        .map(string_util::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

/// `KeyMappingFile::KeyMapping`: one action.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyMapping {
    pub triggers: BTreeSet<String>,
    /// `type` (`kind`: `type` is a keyword).
    pub kind: String,
    pub mode: String,
    pub targets: BTreeSet<String>,
    pub description: String,
    /// The action as read, when it came from a file (see the module
    /// documentation).
    source: Option<Source>,
}

/// An action read from a file: its document, and the values it was read
/// as (to tell whether the editor changed it).
#[derive(Debug, Clone, PartialEq)]
struct Source {
    value: Value,
    triggers: BTreeSet<String>,
    kind: String,
    mode: String,
    targets: BTreeSet<String>,
    description: String,
}

impl KeyMapping {
    /// `triggerEquals(names)`: the action is triggered by exactly the
    /// inputs of `names` (`"hotkey + start"`).
    pub fn trigger_equals(&self, names: &str) -> bool {
        let test = trigger_set(names);
        !test.is_empty() && test == self.triggers
    }

    /// `toTargetString`: the keys as shown, modifiers first (`CTRL+C`,
    /// `MOUSE LEFT`), the type before them when not `key`.
    pub fn to_target_string(&self) -> String {
        let mut data = String::new();

        for modifier in TARGET_ORDERS {
            if !self.targets.contains(*modifier) {
                continue;
            }
            if !data.is_empty() {
                data.push('+');
            }
            if let Some(pos) = modifier.find("KEY_LEFT") {
                data.push_str(&modifier[pos + 8..]);
                continue;
            }
            if let Some(pos) = modifier.find("KEY_") {
                data.push_str(&modifier[pos + 4..]);
            }
        }

        for target in &self.targets {
            if TARGET_ORDERS.contains(&target.as_str()) {
                continue;
            }
            if !data.is_empty() {
                data.push('+');
            }
            if let Some(pos) = target.find("KEY_") {
                data.push_str(&target[pos + 4..]);
            } else if let Some(pos) = target.find("BTN_") {
                data.push_str("MOUSE ");
                data.push_str(&target[pos + 4..]);
            } else {
                data.push_str(target);
            }
        }

        if self.kind != "key" && !self.kind.is_empty() {
            data = format!("({}) {data}", self.kind);
        }
        data
    }

    /// Whether the action is as it was read.
    fn unchanged(&self) -> Option<&Value> {
        let s = self.source.as_ref()?;
        (s.triggers == self.triggers
            && s.kind == self.kind
            && s.mode == self.mode
            && s.targets == self.targets
            && s.description == self.description)
            .then_some(&s.value)
    }
}

/// `KeyMappingFile::PlayerMapping`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerMapping {
    pub mappings: Vec<KeyMapping>,
    /// The actions of the player's array the editor does not show, with
    /// their index in it (kept as read).
    kept: Vec<(usize, Value)>,
}

/// `KeyMappingFile`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyMappingFile {
    pub players: Vec<PlayerMapping>,
    pub path: String,
    /// The top-level members of the file as read, in order (the players'
    /// arrays among them), when it was read.
    document: Option<Vec<(Vec<u8>, Value)>>,
}

/// A string member of an action (`GetString()`: empty when not a
/// string).
fn string_member(action: &Value, name: &str) -> String {
    action.get(name).get_string().into_owned()
}

/// The strings of a `trigger` / `target` member (a string or a list);
/// `None` when a value is not a string.
fn strings_of(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::Array(items) => items
            .iter()
            .map(|v| v.is_string().then(|| v.get_string().into_owned()))
            .collect(),
        Value::String(_) => Some(vec![value.get_string().into_owned()]),
        _ => None,
    }
}

/// An action of a player's array as the editor shows it; `None` for one
/// it does not (an input or a key it does not know, a member that is not
/// text, no input, no key for a non-mouse action).
fn parse_action(action: &Value) -> Option<KeyMapping> {
    if !action.is_object() {
        return None;
    }
    for name in ["type", "mode", "description"] {
        if action.has_member(name) && !action.get(name).is_string() {
            return None;
        }
    }

    let kind = string_member(action, "type");
    let mode = string_member(action, "mode");
    let description = string_member(action, "description");

    let triggers = match action.find_member("trigger") {
        Some(t) => strings_of(t)?,
        None => Vec::new(),
    };
    if !triggers.iter().all(|t| check_trigger_exists(t, &kind)) {
        return None;
    }
    let targets = match action.find_member("target") {
        Some(t) => strings_of(t)?,
        None => Vec::new(),
    };
    if kind == "key" && !targets.iter().all(|t| check_target_exists(t)) {
        return None;
    }

    let triggers: BTreeSet<String> = triggers.into_iter().collect();
    let targets: BTreeSet<String> = targets.into_iter().collect();
    if (targets.is_empty() && kind != "mouse") || triggers.is_empty() {
        return None;
    }

    Some(KeyMapping {
        source: Some(Source {
            value: action.clone(),
            triggers: triggers.clone(),
            kind: kind.clone(),
            mode: mode.clone(),
            targets: targets.clone(),
            description: description.clone(),
        }),
        triggers,
        kind,
        mode,
        targets,
        description,
    })
}

fn player_id(index: usize) -> String {
    format!("actions_player{}", index + 1)
}

impl KeyMappingFile {
    /// `load(fileName)`: the file's players 1 to 4 (always four, empty
    /// when the file is missing or not JSON).
    pub fn load(file_name: &str) -> Self {
        let mut ret = Self {
            path: file_name.to_owned(),
            ..Self::default()
        };

        if !fs::exists(file_name) {
            return ret;
        }

        let json = std::fs::read(file_name).unwrap_or_default();
        let doc = Document::parse(&json);
        if doc.has_parse_error() || !doc.root().is_object() {
            log::error!("KeyMappingFile - Error parsing JSON.");
            return ret;
        }

        for i in 0..MAX_PLAYERS {
            let mut pm = PlayerMapping::default();
            if let Some(Value::Array(actions)) = doc.root().find_member(&player_id(i)) {
                for (index, action) in actions.iter().enumerate() {
                    match parse_action(action) {
                        Some(map) => pm.mappings.push(map),
                        None => pm.kept.push((index, action.clone())),
                    }
                }
            }
            ret.players.push(pm);
        }

        ret.document = Some(
            doc.root()
                .members()
                .map(|(n, v)| (n.to_vec(), v.clone()))
                .collect(),
        );
        ret
    }

    /// `fromP2k(fileName)`: the mappings of a `.p2k.cfg` file
    /// (`<player>:<input> = <key> ;; description` lines, players 0 to 3).
    ///
    /// Batocera bug fixed: Batocera left out the players without mapping,
    /// so the next ones moved up (player 3's keys became player 2's in
    /// the converted file); they are kept empty (and not written).
    pub fn from_p2k(file_name: &str) -> Self {
        let mut ret = Self {
            path: file_name.to_owned(),
            ..Self::default()
        };

        let text = std::fs::read(file_name)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let lines: Vec<&str> = text.split('\n').filter(|l| !l.is_empty()).collect();

        for i in 0..MAX_PLAYERS {
            let mut pm = PlayerMapping::default();
            let pidx = format!("{i}:");

            for ll in &lines {
                let line = string_util::trim(ll);
                if !line.starts_with(&pidx) {
                    continue;
                }

                let mut description = String::new();

                let mut line = line[2..].to_owned();
                if let Some(comment) = line.find(';') {
                    description = line[comment + 1..].to_owned();
                    // Descriptions need two ;;
                    if let Some(rest) = description.strip_prefix(';') {
                        description = string_util::trim(rest);
                    } else {
                        description.clear();
                    }
                    line = string_util::trim(&line[..comment]);
                }

                let values: Vec<&str> = line.split('=').filter(|v| !v.is_empty()).collect();
                if values.len() != 2 {
                    continue;
                }

                let target =
                    get_target_from_p2k(&string_util::trim(&string_util::to_lower(values[1])));
                if target.is_empty() {
                    continue;
                }
                let trigger =
                    get_trigger_from_p2k(&string_util::trim(&string_util::to_lower(values[0])));
                if trigger.is_empty() {
                    continue;
                }

                pm.mappings.push(KeyMapping {
                    triggers: BTreeSet::from([trigger]),
                    kind: "key".to_owned(),
                    targets: BTreeSet::from([target]),
                    description,
                    ..KeyMapping::default()
                });
            }

            ret.players.push(pm);
        }

        ret
    }

    /// `isValid`: an action with an input and a key.
    pub fn is_valid(&self) -> bool {
        self.players.iter().any(|p| {
            p.mappings
                .iter()
                .any(|m| !m.targets.is_empty() && !m.triggers.is_empty())
        })
    }

    /// The player `player`, created (with the ones before it) if needed.
    fn player_mut(&mut self, player: usize) -> &mut PlayerMapping {
        while player >= self.players.len() {
            self.players.push(PlayerMapping::default());
        }
        &mut self.players[player]
    }

    /// `updateMapping(player, trigger, targets)`: sets the keys of the
    /// action of `trigger` (`"hotkey + start"`), removing it without keys,
    /// adding a `key` action when there is none. Whether it changed.
    pub fn update_mapping(
        &mut self,
        player: usize,
        trigger: &str,
        targets: &BTreeSet<String>,
    ) -> bool {
        if trigger.is_empty() {
            return false;
        }

        let pm = self.player_mut(player);

        if let Some(pos) = pm.mappings.iter().position(|m| m.trigger_equals(trigger)) {
            if targets.is_empty() {
                pm.mappings.remove(pos);
                return true;
            }
            if pm.mappings[pos].targets != *targets {
                pm.mappings[pos].targets = targets.clone();
                return true;
            }
            return false;
        }

        if targets.is_empty() {
            return false;
        }

        let triggers = trigger_set(trigger);
        if triggers.is_empty() {
            return false;
        }

        pm.mappings.push(KeyMapping {
            triggers,
            kind: "key".to_owned(),
            targets: targets.clone(),
            ..KeyMapping::default()
        });
        true
    }

    /// `getMouseMapping(player)`: the stick moving the mouse cursor
    /// (`joystick1`, `joystick2`), empty when none.
    pub fn get_mouse_mapping(&self, player: usize) -> String {
        self.players
            .get(player)
            .and_then(|pm| {
                pm.mappings
                    .iter()
                    .find(|m| m.kind == "mouse" && !m.triggers.is_empty())
            })
            .and_then(|m| m.triggers.iter().next().cloned())
            .unwrap_or_default()
    }

    /// `clearAnalogJoysticksMappings(player, trigger)`: the `key` actions
    /// of the stick that now moves the mouse lose its directions (and go
    /// without inputs left).
    fn clear_analog_joysticks_mappings(&mut self, player: usize, trigger: &str) {
        let Some(pm) = self.players.get_mut(player) else {
            return;
        };
        let stick = if trigger == "joystick2" {
            "joystick2"
        } else {
            "joystick1"
        };
        pm.mappings.retain_mut(|m| {
            if m.kind != "key" {
                return true;
            }
            for dir in ["up", "left", "down", "right"] {
                m.triggers.remove(&format!("{stick}{dir}"));
            }
            !m.triggers.is_empty()
        });
    }

    /// `setMouseMapping(player, trigger)`: the stick moving the mouse
    /// cursor (none when empty). Whether it changed.
    pub fn set_mouse_mapping(&mut self, player: usize, trigger: &str) -> bool {
        let pm = self.player_mut(player);

        if let Some(pos) = pm.mappings.iter().position(|m| m.kind == "mouse") {
            if trigger.is_empty() {
                pm.mappings.remove(pos);
                return true;
            }
            let m = &mut pm.mappings[pos];
            m.triggers.clear();
            m.triggers.insert(trigger.to_owned());
            m.targets.clear();
            self.clear_analog_joysticks_mappings(player, trigger);
            return true;
        }

        if trigger.is_empty() {
            return false;
        }

        pm.mappings.push(KeyMapping {
            triggers: BTreeSet::from([trigger.to_owned()]),
            kind: "mouse".to_owned(),
            ..KeyMapping::default()
        });
        self.clear_analog_joysticks_mappings(player, trigger);
        true
    }

    /// `removeMapping(player, trigger)`. Whether there was one.
    pub fn remove_mapping(&mut self, player: usize, trigger: &str) -> bool {
        if trigger.is_empty() {
            return false;
        }
        let Some(pm) = self.players.get_mut(player) else {
            return false;
        };
        match pm.mappings.iter().position(|m| m.trigger_equals(trigger)) {
            Some(pos) => {
                pm.mappings.remove(pos);
                true
            }
            None => false,
        }
    }

    /// `getKeyMapping(player, trigger)`: the action of `trigger`, an empty
    /// one when none.
    pub fn get_key_mapping(&self, player: usize, trigger: &str) -> KeyMapping {
        if trigger.is_empty() {
            return KeyMapping::default();
        }
        self.players
            .get(player)
            .and_then(|pm| pm.mappings.iter().find(|m| m.trigger_equals(trigger)))
            .cloned()
            .unwrap_or_default()
    }

    /// `getPlayerMappings(player)`.
    pub fn get_player_mappings(&self, player: usize) -> &[KeyMapping] {
        self.players
            .get(player)
            .map_or(&[], |pm| pm.mappings.as_slice())
    }

    /// `getMappingDescription(player, trigger)`.
    pub fn get_mapping_description(&self, player: usize, trigger: &str) -> String {
        if trigger.is_empty() {
            return String::new();
        }
        self.players
            .get(player)
            .and_then(|pm| pm.mappings.iter().find(|m| m.trigger_equals(trigger)))
            .map(|m| m.description.clone())
            .unwrap_or_default()
    }

    /// `updateMappingDescription(player, trigger, description)`. Whether
    /// it changed.
    pub fn update_mapping_description(
        &mut self,
        player: usize,
        trigger: &str,
        description: &str,
    ) -> bool {
        if trigger.is_empty() {
            return false;
        }
        let Some(pm) = self.players.get_mut(player) else {
            return false;
        };
        let mut changed = false;
        for m in pm.mappings.iter_mut().filter(|m| m.trigger_equals(trigger)) {
            if m.description != description {
                m.description = description.to_owned();
                changed = true;
            }
        }
        changed
    }

    /// `deleteFile`.
    pub fn delete_file(&self) {
        if !self.path.is_empty() && fs::exists(&self.path) {
            fs::remove_file(&self.path);
        }
    }

    /// `save(fileName)`: writes the file (to `file_name`, else to its
    /// path), its folder created when missing.
    pub fn save(&self, file_name: &str) {
        let data = self.to_json();

        let target = if file_name.is_empty() {
            self.path.as_str()
        } else {
            file_name
        };
        if target.is_empty() {
            return;
        }
        // Batocera creates the folder of `path`, whatever file it writes
        let parent = fs::get_parent(target);
        if !fs::is_directory(&parent) {
            fs::create_directory(&parent);
        }
        if let Err(e) = fs::write_file_atomic(target, &data) {
            log::error!("KeyMappingFile - Cannot write {target}: {e}");
        }
    }

    /// The text [`save`](Self::save) writes: RapidJSON's `PrettyWriter`
    /// form (4 spaces).
    pub fn to_json(&self) -> Vec<u8> {
        let mut members: Vec<(Vec<u8>, Value)> = Vec::new();
        let mut written = [false; MAX_PLAYERS];
        let mut seen = [false; MAX_PLAYERS];

        if let Some(document) = &self.document {
            for (name, value) in document {
                // the player's array is the first member of its name (the
                // one read), when an array
                let player = (0..MAX_PLAYERS).find(|&i| name.as_slice() == player_id(i).as_bytes());
                let first = player.is_some_and(|i| !std::mem::replace(&mut seen[i], true));
                match player {
                    Some(i) if first && value.is_array() => {
                        written[i] = true;
                        if let Some(actions) = self.player_actions(i) {
                            members.push((name.clone(), actions));
                        }
                    }
                    _ => members.push((name.clone(), value.clone())),
                }
            }
        }

        // the players the file did not have, after the players before them
        for (i, done) in written.iter().enumerate() {
            if *done {
                continue;
            }
            let Some(actions) = self.player_actions(i) else {
                continue;
            };
            let after = members
                .iter()
                .rposition(|(n, _)| (0..i).any(|j| n.as_slice() == player_id(j).as_bytes()))
                .map_or_else(
                    || {
                        members
                            .iter()
                            .position(|(n, _)| n.starts_with(b"actions_player"))
                            .unwrap_or(members.len())
                    },
                    |p| p + 1,
                );
            members.insert(after, (player_id(i).into_bytes(), actions));
        }

        let mut out = Vec::new();
        write_value(&mut out, &Value::Object(members), 0);
        out
    }

    /// The array of player `i`; `None` (left out, as Batocera) when it has
    /// no action.
    fn player_actions(&self, i: usize) -> Option<Value> {
        let pm = self.players.get(i)?;

        let mut actions: Vec<Value> = pm
            .mappings
            .iter()
            .filter(|m| !m.triggers.is_empty() && (!m.targets.is_empty() || m.kind == "mouse"))
            .map(mapping_value)
            .collect();

        // the actions not shown, at their place, unless defined again
        for (index, action) in &pm.kept {
            let redefined = action
                .find_member("trigger")
                .and_then(strings_of)
                .map(|t| t.into_iter().collect::<BTreeSet<String>>())
                .is_some_and(|t| !t.is_empty() && pm.mappings.iter().any(|m| m.triggers == t));
            if redefined {
                continue;
            }
            let at = (*index).min(actions.len());
            actions.insert(at, action.clone());
        }

        (!actions.is_empty()).then_some(Value::Array(actions))
    }
}

/// A string value.
fn string_value(s: &str) -> Value {
    Value::String(s.as_bytes().to_vec())
}

/// A list of strings, the modifiers first (`targetOrders`).
fn ordered_targets(targets: &BTreeSet<String>) -> Vec<&String> {
    let mut list: Vec<&String> = TARGET_ORDERS
        .iter()
        .filter_map(|m| targets.get(*m))
        .collect();
    list.extend(
        targets
            .iter()
            .filter(|t| !TARGET_ORDERS.contains(&t.as_str())),
    );
    list
}

/// An action as written: as read when unchanged; else Batocera's members
/// (`trigger`, `mode`, `type`, `target`, `description`), then the other
/// members it was read with.
fn mapping_value(m: &KeyMapping) -> Value {
    if let Some(value) = m.unchanged() {
        return value.clone();
    }

    let mut members: Vec<(Vec<u8>, Value)> = Vec::new();

    let trigger = if m.triggers.len() == 1 {
        string_value(m.triggers.iter().next().map_or("", String::as_str))
    } else {
        Value::Array(m.triggers.iter().map(|t| string_value(t)).collect())
    };
    members.push((b"trigger".to_vec(), trigger));

    if !m.mode.is_empty() {
        members.push((b"mode".to_vec(), string_value(&m.mode)));
    }
    if !m.kind.is_empty() {
        members.push((b"type".to_vec(), string_value(&m.kind)));
    }
    if !m.targets.is_empty() {
        let target = if m.targets.len() == 1 {
            string_value(m.targets.iter().next().map_or("", String::as_str))
        } else {
            Value::Array(
                ordered_targets(&m.targets)
                    .into_iter()
                    .map(|t| string_value(t))
                    .collect(),
            )
        };
        members.push((b"target".to_vec(), target));
    }
    if !m.description.is_empty() {
        members.push((b"description".to_vec(), string_value(&m.description)));
    }

    if let Some(source) = &m.source {
        const OWN: [&[u8]; 5] = [b"trigger", b"mode", b"type", b"target", b"description"];
        for (name, value) in source.value.members() {
            if !OWN.contains(&name) {
                members.push((name.to_vec(), value.clone()));
            }
        }
    }

    Value::Object(members)
}

// ---- writer --------------------------------------------------------------

/// RapidJSON's `Writer::WriteString`: `"`, `\` and the control characters
/// escaped, the rest (UTF-8 included) as is.
fn write_string(out: &mut Vec<u8>, s: &[u8]) {
    out.push(b'"');
    for &c in s {
        match c {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0C => out.extend_from_slice(b"\\f"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            c if c < 0x20 => out.extend_from_slice(format!("\\u{c:04X}").as_bytes()),
            c => out.push(c),
        }
    }
    out.push(b'"');
}

/// A number as written: integral values without a fraction.
fn write_number(out: &mut Vec<u8>, n: f64) {
    let text = if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e17 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    };
    out.extend_from_slice(text.as_bytes());
}

fn indent(out: &mut Vec<u8>, level: usize) {
    out.extend(std::iter::repeat_n(b' ', level * 4));
}

/// `PrettyWriter` (4 spaces): one member or element per line, empty
/// arrays and objects as `[]` / `{}`.
fn write_value(out: &mut Vec<u8>, value: &Value, level: usize) {
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::False => out.extend_from_slice(b"false"),
        Value::True => out.extend_from_slice(b"true"),
        Value::Int(i) => out.extend_from_slice(i.to_string().as_bytes()),
        Value::Number(n) => write_number(out, *n),
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            if items.is_empty() {
                out.extend_from_slice(b"[]");
                return;
            }
            out.extend_from_slice(b"[\n");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.extend_from_slice(b",\n");
                }
                indent(out, level + 1);
                write_value(out, item, level + 1);
            }
            out.push(b'\n');
            indent(out, level);
            out.push(b']');
        }
        Value::Object(members) => {
            if members.is_empty() {
                out.extend_from_slice(b"{}");
                return;
            }
            out.extend_from_slice(b"{\n");
            for (i, (name, item)) in members.iter().enumerate() {
                if i > 0 {
                    out.extend_from_slice(b",\n");
                }
                indent(out, level + 1);
                write_string(out, name);
                out.extend_from_slice(b": ");
                write_value(out, item, level + 1);
            }
            out.push(b'\n');
            indent(out, level);
            out.push(b'}');
        }
    }
}

// ---- games and systems (IKeyboardMapContainer) ---------------------------

/// What a pad-to-keyboard mapping belongs to (`IKeyboardMapContainer`).
#[derive(Clone)]
pub enum MapContainer {
    Game(FileDataRef),
    System(crate::app::system_data::SystemDataRef),
}

impl MapContainer {
    /// `getKeyboardMapping()`.
    pub fn get_keyboard_mapping(&self) -> KeyMappingFile {
        match self {
            Self::Game(file) => game_keyboard_mapping(file),
            Self::System(system) => system_keyboard_mapping(system),
        }
    }
}

/// The game's path, and whether it is a folder (`padto.keys` inside).
fn game_base(file: &FileDataRef) -> (String, bool) {
    let source = file.get_source_file_data();
    let path = source.get_path().to_owned();
    let is_dir = source.get_type() == FileType::Folder || fs::is_directory(&path);
    (path, is_dir)
}

/// `FileData::getKeyboardMappingFilePath()`: `<rom>.keys`, or
/// `<folder>/padto.keys` for a folder game.
pub fn game_mapping_path(file: &FileDataRef) -> String {
    let (path, is_dir) = game_base(file);
    if is_dir {
        format!("{path}/padto.keys")
    } else {
        format!("{path}.keys")
    }
}

/// The game's `.p2k.cfg` (`<rom>.p2k.cfg`, `<folder>/.p2k.cfg`).
fn game_p2k_path(file: &FileDataRef) -> String {
    let (path, is_dir) = game_base(file);
    if is_dir {
        format!("{path}/.p2k.cfg")
    } else {
        format!("{path}.p2k.cfg")
    }
}

/// `FileData::hasP2kFile()`.
pub fn game_has_p2k_file(file: &FileDataRef) -> bool {
    fs::exists(&game_p2k_path(file))
}

/// `FileData::importP2k(p2k)`: a scraped pad-to-key profile becomes the
/// game's `.p2k.cfg`, and its `.keys` file (made from the previous one) is
/// removed. Nothing for an empty profile, nor off a Batocera installation
/// (whose `batocera-evmapy` is what reads them).
pub fn game_import_p2k(file: &FileDataRef, p2k: &str) {
    if p2k.is_empty() || !crate::core::installation::is_batocera() {
        return;
    }
    let path = game_p2k_path(file);
    if let Err(e) = fs::write_file_atomic(&path, p2k.as_bytes()) {
        log::error!("Unable to write \"{path}\": {e}");
        return;
    }
    let keys = game_mapping_path(file);
    if fs::exists(&keys) {
        fs::remove_file(&keys);
    }
}

/// `FileData::hasKeyboardMapping()`: the game has its own `.keys` file
/// (or a `.p2k.cfg` one). Always false off a Batocera installation.
pub fn game_has_keyboard_mapping(file: &FileDataRef) -> bool {
    if !crate::core::installation::is_batocera() {
        return false;
    }
    fs::exists(&game_mapping_path(file)) || game_has_p2k_file(file)
}

/// `FileData::getKeyboardMapping()`: the game's file; a `.p2k.cfg` one
/// converted (in memory: Batocera writes the `.keys` file and removes it
/// at once); else the system's mapping, to start from. Its path is the
/// game's file either way.
pub fn game_keyboard_mapping(file: &FileDataRef) -> KeyMappingFile {
    let path = game_mapping_path(file);

    let mut ret = if !fs::exists(&path) && game_has_p2k_file(file) {
        // If pk2.cfg file but no .keys file, then convert & load
        let map = KeyMappingFile::from_p2k(&game_p2k_path(file));
        if map.is_valid() {
            map
        } else {
            KeyMappingFile::default()
        }
    } else if fs::exists(&path) {
        KeyMappingFile::load(&path)
    } else {
        // if .keys file does not exist, take system config as predefined
        // mapping
        let mut system = system_keyboard_mapping(&file.get_system());
        // a new file: nothing of the system's document is copied but its
        // actions
        system.document = None;
        for pm in &mut system.players {
            pm.kept.clear();
        }
        system
    };

    ret.path = path;
    ret
}

/// `SystemData::getKeyboardMappingFilePath()`: the user's
/// `<system>.keys`.
pub fn system_mapping_path(system: &SystemData) -> String {
    format!(
        "{}/{}.keys",
        paths::get().user_keyboard_mappings,
        system.get_name()
    )
}

/// `SystemData::getKeyboardMapping()`: the user's file, else Batocera's
/// (`/usr/share/evmapy/<system>.keys`); its path is the user's file.
pub fn system_keyboard_mapping(system: &SystemData) -> KeyMappingFile {
    let user = system_mapping_path(system);
    let mut ret = if fs::exists(&user) {
        KeyMappingFile::load(&user)
    } else {
        let folder = paths::get().keyboard_mappings.clone();
        if folder.is_empty() {
            KeyMappingFile::default()
        } else {
            // saved to the user's file (Batocera's is not changed), with
            // what it holds
            KeyMappingFile::load(&format!("{folder}/{}.keys", system.get_name()))
        }
    };
    ret.path = user;
    ret
}

#[cfg(test)]
mod tests;
