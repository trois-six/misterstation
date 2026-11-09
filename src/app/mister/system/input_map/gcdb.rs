//! What Main uses for a pad without a system mapping file: the SDL
//! `gamecontrollerdb` entry of its GUID (`gamecontroller_db.cpp`), else
//! the built-in [`MainMap::main_default`]. A pad is "configured" for Main
//! as soon as it has a system mapping file; otherwise it still works,
//! through one of these two.
//!
//! [`effective_system_map`] tells which one applies, so MiSTerStation can
//! read back the mapping Main really uses (also for pads nobody defined).

use std::io;
use std::path::Path;

use crate::core::backend::evdev::DeviceCaps;

use super::{AXIS_FLAG, KEY_EMU, MainMap, MapFiles, NUMBUTTONS, slot};

/// `GCDB_DIR` (absolute: not under Main's root directory), relative to
/// `/media/fat`.
pub const GCDB_DIR: &str = "linux/gamecontrollerdb";
/// The user's file, read first.
pub const GCDB_USER_FILE: &str = "gamecontrollerdb_user.txt";
/// The distributed file.
pub const GCDB_FILE: &str = "gamecontrollerdb.txt";

const BTN_JOYSTICK: usize = 0x120;
const KEY_MAX: usize = 0x2ff;
const ABS_HAT0X: u16 = 0x10;

/// `sdlname_to_mister_idx`: SDL's `a` (south) is MiSTer's B, `b` (east)
/// MiSTer's A, and the same for `x` / `y`. `guide2` and `menufunc` are
/// MiSTer extensions, `asysx` / `asysy` the core stick.
const SDL_NAMES: [Option<&str>; NUMBUTTONS] = [
    Some("dpright"),
    Some("dpleft"),
    Some("dpdown"),
    Some("dpup"),
    Some("b"),
    Some("a"),
    Some("y"),
    Some("x"),
    Some("leftshoulder"),
    Some("rightshoulder"),
    Some("back"),
    Some("start"),
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    Some("guide"),
    Some("guide2"),
    Some("menufunc"),
    Some("leftx"),
    Some("lefty"),
    Some("rightx"),
    Some("righty"),
    Some("asysx"),
    Some("asysy"),
    None,
    None,
];

/// The GUID Main looks up: bus, vendor, product and version, each
/// byte-swapped and followed by `0000` (no name CRC, unlike SDL >= 2.26).
pub fn gcdb_guid(bustype: u16, vendor: u16, product: u16, version: u16) -> String {
    format!(
        "{:04x}0000{:04x}0000{:04x}0000{:04x}0000",
        bustype.swap_bytes(),
        vendor.swap_bytes(),
        product.swap_bytes(),
        version.swap_bytes()
    )
}

/// `cdb_entry_matches`: the part of an entry (after the GUID) up to its
/// `platform:` field, when the platform is Linux, or MiSTer without core
/// restriction or with a `mistercore:` matching `core` / `orig_core`.
fn entry_matching<'a>(rest: &'a str, core: &str, orig_core: &str) -> Option<&'a str> {
    let lower = rest.to_ascii_lowercase();
    let at = lower.find("platform:")?;
    let (head, platform) = (&rest[..at], &lower[at + "platform:".len()..]);
    if platform.starts_with("linux") {
        return Some(head);
    }
    if !platform.starts_with("mister") {
        return None;
    }
    // core designators live before "platform:" (Main cut the string there)
    let head_lower = head.to_ascii_lowercase();
    let Some(mut pos) = head_lower.find("mistercore:") else {
        return Some(head);
    };
    loop {
        let start = pos + "mistercore:".len();
        let Some(next) = head[start..].find(',').map(|n| start + n) else {
            break;
        };
        let end = head[start..next].find('*').map_or(next, |s| start + s);
        let pattern = &head[start..end];
        // strncasecmp(designator, name, length of the designator)
        let prefix_of = |name: &str| {
            name.as_bytes()
                .get(..pattern.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(pattern.as_bytes()))
        };
        if prefix_of(core) || prefix_of(orig_core) {
            return Some(head);
        }
        match head_lower[next..].find("mistercore:") {
            Some(n) => pos = next + n,
            None => break,
        }
    }
    None
}

/// The mapping string of the last entry of `text` for `guid` (the part
/// after the name, up to `platform:`).
fn find_entry<'a>(text: &'a str, guid: &str, core: &str, orig_core: &str) -> Option<&'a str> {
    let mut found = None;
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        let Some(comma) = line.find(',') else {
            continue;
        };
        // strncasecmp(line, guid, comma): a prefix of the GUID matches
        let id = &line[..comma];
        if id.len() > guid.len() || !guid[..id.len()].eq_ignore_ascii_case(id) {
            continue;
        }
        let rest = &line[comma..];
        if let Some(head) = entry_matching(rest, core, orig_core)
            && let Some(name_end) = head[1..].find(',')
        {
            found = Some(&head[1 + name_end + 1..]);
        }
    }
    found
}

/// `get_ctrl_index_maps`: SDL button and axis numbers to evdev codes
/// (axes only up to `ABS_HAT0X`).
fn index_maps(caps: &DeviceCaps) -> (Vec<u16>, Vec<u16>) {
    let buttons = (BTN_JOYSTICK..KEY_MAX)
        .chain(0..BTN_JOYSTICK)
        .filter(|&c| caps.has_key(c))
        .map(|c| c as u16)
        .collect();
    let axes = (0..usize::from(ABS_HAT0X))
        .filter(|&a| caps.has_abs(a))
        .map(|a| a as u16)
        .collect();
    (buttons, axes)
}

/// `strtol`: the leading decimal number (0 when none).
fn leading_number(s: &str) -> usize {
    let digits: &str = &s[..s.bytes().take_while(u8::is_ascii_digit).count()];
    digits.parse().unwrap_or(0)
}

/// `find_linux_code_for_button`.
fn linux_code(name: &str, buttons: &[u16], axes: &[u16]) -> Option<u32> {
    let bytes = name.as_bytes();
    let edge = match bytes.first()? {
        b'-' => 1,
        b'+' => 2,
        _ => 0,
    };
    let kind = if edge != 0 { *bytes.get(1)? } else { bytes[0] };
    match kind {
        // with a sign, Main reads the number from the 'b' (0)
        b'b' => Some(u32::from(
            buttons
                .get(leading_number(&name[1..]))
                .copied()
                .unwrap_or(0),
        )),
        b'a' => {
            let index = leading_number(&name[if edge != 0 { 2 } else { 1 }..]);
            let axis = u32::from(axes.get(index).copied().unwrap_or(0));
            Some(if edge != 0 {
                u32::from(KEY_EMU) + (axis << 1) - 1 + edge
            } else {
                axis
            })
        }
        b'h' => {
            let index = leading_number(&name[1..]) as u32;
            let base = u32::from(ABS_HAT0X) + index * 2;
            let dir = leading_number(&name[name.find('.')? + 1..]);
            let emu = u32::from(KEY_EMU);
            match dir {
                1 => Some(emu + ((base + 1) << 1)),
                2 => Some(emu + (base << 1) + 1),
                4 => Some(emu + ((base + 1) << 1) + 1),
                8 => Some(emu + (base << 1)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// `find_mister_button_num`: the entry and whether the code goes in the
/// high half.
fn mister_index(name: &str) -> Option<(usize, bool)> {
    if let Some(i) = SDL_NAMES.iter().position(|n| *n == Some(name)) {
        return Some((i, false));
    }
    if name.eq_ignore_ascii_case("menuok") {
        return Some((slot::MENU_FUNC, false));
    }
    if name.eq_ignore_ascii_case("menuesc") {
        return Some((slot::MENU_FUNC, true));
    }
    None
}

/// `parse_mapping_string`: fills Main's mapping from an SDL mapping string
/// (`a:b0,b:b1,...,`), starting from `initial` (Main ORs into the
/// device's previous buffer, zero for a newly opened device). `None` when
/// no field was understood.
pub fn parse_mapping(mapping: &str, caps: &DeviceCaps, initial: &MainMap) -> Option<MainMap> {
    let (buttons, axes) = index_maps(caps);
    let mut map = initial.0;
    let mut parsed = false;
    // a pair is only processed when a ',' follows it
    let mut fields: Vec<&str> = mapping.split(',').collect();
    fields.pop();
    for f in fields {
        let Some((m, l)) = f.split_once(':') else {
            continue;
        };
        // the last ':' starts the code (Main restarts the code at each ':')
        let l = l.rsplit(':').next().unwrap_or(l);
        // names and codes are cut at 20 bytes; a character crossing byte 20
        // (only in a broken line: names and codes are ASCII, and such a
        // name matches nothing in Main either) is dropped whole instead of
        // panicking on the slice
        let m = &m[..m.floor_char_boundary(20)];
        let l = &l[..l.floor_char_boundary(20)];
        if m.is_empty() || l.is_empty() {
            continue;
        }
        let (Some((index, high)), Some(code)) = (mister_index(m), linux_code(l, &buttons, &axes))
        else {
            continue;
        };
        parsed = true;
        map[index] = if high {
            (code << 16) | map[index]
        } else {
            (code & 0xFFFF) | map[index]
        };
        if (slot::AXIS1_X..=slot::AXIS_MX).contains(&index) {
            map[index] = code | AXIS_FLAG;
        }
    }
    if !parsed {
        return None;
    }
    if map[slot::MENU_FUNC] & 0xFFFF == 0 {
        map[slot::MENU_FUNC] = map[slot::A] & 0xFFFF;
    }
    if map[slot::MENU_FUNC] & 0xFFFF_0000 == 0 {
        map[slot::MENU_FUNC] |= map[slot::B] << 16;
    }
    if map[slot::OSD_COMBO] == 0 {
        map[slot::OSD_COMBO] = map[slot::OSD];
    }
    // a d-pad on stick axes makes them the first stick axes, otherwise
    // only their maximum would be reported
    if map[slot::AXIS1_X] == 0 && map[slot::RIGHT] > u32::from(KEY_EMU) {
        map[slot::AXIS1_X] = ((map[slot::RIGHT] - u32::from(KEY_EMU)) >> 1) | AXIS_FLAG;
    }
    if map[slot::AXIS1_Y] == 0 && map[slot::UP] > u32::from(KEY_EMU) {
        map[slot::AXIS1_Y] = ((map[slot::UP] - u32::from(KEY_EMU)) >> 1) | AXIS_FLAG;
    }
    if map[slot::AXIS_X] == 0 {
        map[slot::AXIS_X] = map[slot::AXIS1_X];
    }
    if map[slot::AXIS_Y] == 0 {
        map[slot::AXIS_Y] = map[slot::AXIS1_Y];
    }
    Some(MainMap(map))
}

/// Where the system mapping Main uses for a device comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapSource {
    /// `config/inputs/input_<id>_v3.map` (or its legacy location): the pad
    /// was defined, in Main's OSD or by MiSTerStation.
    File(std::path::PathBuf),
    /// An entry of `gamecontrollerdb_user.txt` / `gamecontrollerdb.txt`.
    GameControllerDb,
    /// Main's built-in default.
    BuiltIn,
}

/// The device a mapping is looked up for.
#[derive(Debug, Clone, Copy)]
pub struct LookupDevice<'a> {
    /// The mapping id ([`DeviceIdentity::mapping_id`](super::identity::DeviceIdentity::mapping_id)).
    pub id: &'a str,
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    /// The version Main gives the `gamecontrollerdb` lookup: the input
    /// version, or the USB `bcdDevice` for Reflex Adapt and RetroZord
    /// adapters.
    pub version: u16,
    pub caps: &'a DeviceCaps,
}

/// The system mapping Main uses for a device in the menu core, and where
/// it comes from, as Main loads it: the file, else the
/// `gamecontrollerdb` (user file first), else the built-in default. Reads
/// at most one mapping file and two text files, on demand.
pub fn effective_system_map(
    files: &MapFiles,
    media_fat: &Path,
    device: &LookupDevice,
) -> io::Result<(MainMap, MapSource)> {
    if let Some((map, path)) = files.load_map(&MapFiles::system_map_name(device.id, false))? {
        return Ok((map, MapSource::File(path)));
    }
    let guid = gcdb_guid(
        device.bustype,
        device.vendor,
        device.product,
        device.version,
    );
    let dir = media_fat.join(GCDB_DIR);
    for name in [GCDB_USER_FILE, GCDB_FILE] {
        let text = match std::fs::read(dir.join(name)) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let text = String::from_utf8_lossy(&text);
        if let Some(mapping) = find_entry(&text, &guid, "MENU", "MENU")
            && let Some(map) = parse_mapping(mapping, device.caps, &MainMap::default())
        {
            return Ok((map, MapSource::GameControllerDb));
        }
    }
    Ok((MainMap::main_default(), MapSource::BuiltIn))
}
