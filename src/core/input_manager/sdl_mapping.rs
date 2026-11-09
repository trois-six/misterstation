//! Batocera's `InputManager::loadFromSdlMapping` (I4): a joystick ES has
//! no configuration for is configured from its SDL GameController mapping
//! (`a:b0,b:b1,leftx:a0,dpup:h0.1,...`), and the result is saved to
//! `es_input.cfg` like a configuration made in ES's screen.
//!
//! Batocera writes its own input names (`pageup`, `joystick1left`...);
//! here the mapping is turned into ES's names, so `es_input.cfg` stays an
//! ES file: SDL's south button `a` is ES's `b`, its east button `b` ES's
//! `a`, `x` / `y` (west / north) are ES's `y` / `x`, a stick axis gives
//! both of ES's directions (`leftx:a0`: `leftanalogleft` axis 0 -1 and
//! `leftanalogright` axis 0 +1). As in Batocera, `select` also becomes the
//! hotkey when the mapping has none.
//!
//! Where the mapping comes from, by order (`mapping_for`):
//!
//! 1. MiSTer mode: Main_MiSTer's own `gamecontrollerdb` entry of the pad
//!    (see `mister_map`), so ES and Main use the same mapping;
//! 2. a `gamecontrollerdb.txt` file in `~/.emulationstation`, then next to
//!    the binary (Batocera's files on Windows, where SDL is given them):
//!    one `stat` each per unconfigured pad, read only when present.
//!
//! The mapping SDL itself knows (`SDL_GameControllerMappingForDeviceIndex`,
//! SDL's built-in database) needs the SDL event source to expose it; see
//! the porting notes.

use super::guid_eq_ignoring_crc;
use crate::core::input_config::{Input, InputConfig, InputType};
use crate::core::utils::{c_num, file_system_util};

/// Batocera's `_sdlToEsMapping`, with ES's names. The second name is the
/// opposite direction of a stick axis.
const SDL_TO_ES: &[(&str, &str, Option<&str>)] = &[
    ("a", "b", None),
    ("b", "a", None),
    ("x", "y", None),
    ("y", "x", None),
    ("back", "select", None),
    ("start", "start", None),
    ("leftshoulder", "leftshoulder", None),
    ("rightshoulder", "rightshoulder", None),
    ("dpup", "up", None),
    ("dpright", "right", None),
    ("dpdown", "down", None),
    ("dpleft", "left", None),
    ("leftx", "leftanalogleft", Some("leftanalogright")),
    ("lefty", "leftanalogup", Some("leftanalogdown")),
    ("rightx", "rightanalogleft", Some("rightanalogright")),
    ("righty", "rightanalogup", Some("rightanalogdown")),
    ("lefttrigger", "lefttrigger", None),
    ("righttrigger", "righttrigger", None),
    ("leftstick", "leftthumb", None),
    ("rightstick", "rightthumb", None),
];

/// Fields of a valid SDL mapping that ES does not use (not logged).
const IGNORED_KEYS: &[&str] = &[
    "platform", "crc", "hint", "sdk", "guide", "touchpad", "paddle1", "paddle2", "paddle3",
    "paddle4", "misc1", "misc2", "misc3", "misc4", "misc5", "misc6",
];

/// The leading number of an input id (Batocera's
/// `Utils::String::toInteger`). Batocera bug fixed: `toInteger` gives 0
/// for a number followed by anything but `.`, a space or a line break, so
/// an inverted axis (`a2~`) became axis 0; the leading number is read
/// (C's `atoi`).
fn to_integer(s: &str) -> i32 {
    c_num::atoi(s)
}

/// `loadFromSdlMapping(config, mapping)`: maps the inputs of an SDL
/// mapping string (`guid,name,key:value,...`) into `config`. Whether any
/// input was mapped.
pub fn load_from_sdl_mapping(config: &InputConfig, mapping: &str) -> bool {
    let mut is_configured = false;
    let device = config.get_device_id();

    // the GUID and the name come first (a name may hold a ':')
    for field in mapping.split(',').skip(2) {
        let Some((key, value)) = field.split_once(':') else {
            continue;
        };
        let Some(&(_, name, reversed)) = SDL_TO_ES.iter().find(|(sdl, _, _)| *sdl == key) else {
            if !IGNORED_KEYS.contains(&key) {
                log::error!("[InputDevice] Unknown mapping: {key}");
            }
            continue;
        };

        let (sign, value) = match value.as_bytes().first() {
            Some(b'-') => (-1, &value[1..]),
            Some(b'+') => (1, &value[1..]),
            _ => (1, value),
        };

        let input = match value.as_bytes().first() {
            Some(b'a') => {
                // Invert directions for these mappings: a stick axis is
                // named by its negative direction
                let norm = if reversed.is_some() { -sign } else { sign };
                Some(Input::new(
                    device,
                    InputType::Axis,
                    to_integer(&value[1..]),
                    norm,
                    true,
                ))
            }
            Some(b'b') => Some(Input::new(
                device,
                InputType::Button,
                to_integer(&value[1..]),
                1,
                true,
            )),
            Some(b'h') => value[1..].split_once('.').map(|(hat, dir)| {
                Input::new(
                    device,
                    InputType::Hat,
                    to_integer(hat),
                    to_integer(dir),
                    true,
                )
            }),
            _ => None,
        };

        if let Some(input) = input {
            config.map_input(name, input);
            if let Some(reversed) = reversed {
                config.map_input(
                    reversed,
                    Input {
                        value: -input.value,
                        ..input
                    },
                );
            }
            is_configured = true;
        }
    }

    if is_configured {
        // Use select button if hotkey is undefined
        if config.get_input_by_name("hotkeyenable").is_none()
            && let Some(select) = config.get_input_by_name("select")
        {
            config.map_input("hotkeyenable", select);
        }
    }

    is_configured
}

/// The entry of a `gamecontrollerdb.txt` text for `guid`: the last line
/// whose GUID is `guid` (or the same without SDL 2.26's name CRC), for
/// Linux or without a platform; comments skipped.
pub fn find_in_db<'a>(text: &'a str, guid: &str) -> Option<&'a str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter(|line| {
            let platform = line.split(',').find_map(|f| f.strip_prefix("platform:"));
            platform.is_none_or(|p| p == "Linux")
        })
        .rfind(|line| {
            let entry_guid = line.split(',').next().unwrap_or("");
            entry_guid.eq_ignore_ascii_case(guid)
                || guid_eq_ignoring_crc(&entry_guid.to_ascii_lowercase(), guid)
        })
}

/// The `gamecontrollerdb.txt` files read, in priority order.
fn db_files() -> [String; 2] {
    [
        format!("{}/gamecontrollerdb.txt", crate::core::paths::user_es()),
        format!("{}/gamecontrollerdb.txt", file_system_util::get_exe_path()),
    ]
}

/// The SDL mapping of a joystick `guid` from the `gamecontrollerdb.txt`
/// files (user file first). One `stat` per file; a file is read only when
/// it exists.
pub fn mapping_from_files(guid: &str) -> Option<String> {
    for file in db_files() {
        if !file_system_util::exists(&file) {
            continue;
        }
        let Ok(text) = std::fs::read(&file) else {
            continue;
        };
        let text = String::from_utf8_lossy(&text);
        if let Some(line) = find_in_db(&text, guid) {
            return Some(line.to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdl_names_become_es_names() {
        let config = InputConfig::new(2, "Pad", "g");
        let mapping = "030000005e0400008e02000014010000,Xbox: 360,a:b0,b:b1,x:b2,y:b3,\
            back:b6,guide:b8,start:b7,leftstick:b9,rightstick:b10,leftshoulder:b4,\
            rightshoulder:b5,dpup:h0.1,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,leftx:a0,\
            lefty:a1,rightx:a3,righty:a4,lefttrigger:a2,righttrigger:+a5,misc1:b11,\
            bogus:b12,platform:Linux,";
        assert!(load_from_sdl_mapping(&config, mapping));
        let get = |name| {
            config
                .get_input_by_name(name)
                .map(|i| (i.device, i.r#type, i.id, i.value))
        };
        assert_eq!(get("b"), Some((2, InputType::Button, 0, 1)));
        assert_eq!(get("a"), Some((2, InputType::Button, 1, 1)));
        assert_eq!(get("y"), Some((2, InputType::Button, 2, 1)));
        assert_eq!(get("x"), Some((2, InputType::Button, 3, 1)));
        assert_eq!(get("select"), Some((2, InputType::Button, 6, 1)));
        assert_eq!(get("leftthumb"), Some((2, InputType::Button, 9, 1)));
        assert_eq!(get("left"), Some((2, InputType::Hat, 0, 8)));
        assert_eq!(get("rightanalogup"), Some((2, InputType::Axis, 4, -1)));
        assert_eq!(get("rightanalogdown"), Some((2, InputType::Axis, 4, 1)));
        assert_eq!(get("righttrigger"), Some((2, InputType::Axis, 5, 1)));
        assert_eq!(get("hotkeyenable"), get("select"));
        // the GUID, the name, and what ES does not use are not inputs
        assert_eq!(get("guide"), None);
        assert_eq!(get("misc1"), None);
        assert_eq!(get("bogus"), None);

        // a mapping without inputs configures nothing
        let empty = InputConfig::new(2, "Pad", "g");
        assert!(!load_from_sdl_mapping(&empty, "guid,name,platform:Linux"));
        assert!(!empty.is_configured());

        // an inverted axis keeps its id (Batocera's toInteger gave 0)
        let inverted = InputConfig::new(2, "Pad", "g");
        assert!(load_from_sdl_mapping(&inverted, "guid,name,lefty:a1~"));
        let input = inverted.get_input_by_name("leftanalogup").unwrap();
        assert_eq!((input.r#type, input.id), (InputType::Axis, 1));
    }

    #[test]
    fn database_lines_by_guid_and_platform() {
        let text = "# a comment\n\
            030000005e0400008e02000014010000,A,a:b1,platform:Linux,\n\
            030000005e0400008e02000014010000,B,a:b2,platform:Mac OS X,\n\
            030000005e0400008e02000014010000,C,a:b3,\n\
            03000000aaaa0000bbbb000000000000,D,a:b4,platform:Linux,\n";
        // the last matching line for Linux or without a platform
        assert!(
            find_in_db(text, "030000005e0400008e02000014010000")
                .unwrap()
                .contains(",C,")
        );
        // an SDL 2.26 GUID (name CRC) matches an entry without it
        assert!(
            find_in_db(text, "0300abcdaaaa0000bbbb000000000000")
                .unwrap()
                .contains(",D,")
        );
        assert!(find_in_db(text, "05000000aaaa0000bbbb000000000000").is_none());
    }
}
