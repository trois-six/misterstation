//! The device id in Main's mapping file names, computed like Main when it
//! opens `/dev/input/eventN`:
//!
//! * `idstr`: `vvvv_pppp` (lowercase hex of `EVIOCGID`), except Arduino /
//!   Teensy / Reflex Adapt / RetroZord adapters with a `uniq`
//!   (`vvvv_pppp_<uniq>`, `/`, space, `*` and `:` replaced by `_`) and the
//!   ControllaBLE ids `1209:face` / `1209:faca` (`vvvv_pppp_<sum of the
//!   name's bytes>`);
//! * `unique_hash`: djb2 of the `/proc/bus/input/devices` "id" (`Phys` and
//!   `Uniq` joined by `/`) continued over `Uniq`, appended as `_%08x` when
//!   `controller_unique_mapping` in `MiSTer.ini` selects the device.
//!
//! ES knows a joystick by its SDL GUID and name instead; the GUID holds the
//! bus, vendor, product and version, so the common `vvvv_pppp` id can also
//! be derived offline from an `es_input.cfg` entry
//! ([`offline_id_from_guid`]).

use std::fs::File;
use std::io;
use std::path::Path;

use crate::app::mister::system::ini;
use crate::core::sys::input;

/// What Main reads from an event device to name its mapping files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceIdentity {
    /// `EVIOCGID`.
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
    /// `EVIOCGNAME` into `char name[128]`.
    pub name: Vec<u8>,
    /// `EVIOCGUNIQ` into `char uniq[32]`.
    pub uniq: Vec<u8>,
    /// `P: Phys=` of the device's `/proc/bus/input/devices` block (kept to
    /// 63 bytes like Main's `phys[64]`), if any.
    pub phys: Vec<u8>,
    /// `U: Uniq=` of that block (63 bytes).
    pub proc_uniq: Vec<u8>,
    /// Whether the device was found in `/proc/bus/input/devices` (Main
    /// computes the hash only then; it stays 0 otherwise).
    pub in_proc: bool,
}

/// `str_hash`: djb2 (`hash * 33 + c`), with `char` unsigned as on ARM.
pub fn str_hash(s: &[u8], initial: u32) -> u32 {
    s.iter().fold(initial, |hash, &c| {
        (hash << 5).wrapping_add(hash).wrapping_add(u32::from(c))
    })
}

/// djb2's initial value.
pub const STR_HASH_INIT: u32 = 5381;

/// Truncates like `snprintf` into `char buf[size]`.
fn truncated(s: &[u8], size: usize) -> &[u8] {
    &s[..s.len().min(size - 1)]
}

/// The bytes before the first NUL (a C string).
fn c_str(s: &[u8]) -> &[u8] {
    s.split(|&b| b == 0).next().unwrap_or(&[])
}

/// Devices whose `uniq` tells several devices with the same VID:PID apart.
fn uses_uniq(vendor: u16, product: u16) -> bool {
    vendor == 0x2341
        || (vendor == 0x16C0 && (product >> 8) == 0x4)
        || (vendor == 0x16D0 && (product == 0x127E || product == 0x1460))
        || (vendor == 0x1209 && product == 0x595A)
}

/// ControllaBLE: the name tells the devices apart.
fn uses_name_sum(vendor: u16, product: u16) -> bool {
    vendor == 0x1209 && (product == 0xFACE || product == 0xFACA)
}

impl DeviceIdentity {
    /// `idstr`.
    pub fn idstr(&self) -> String {
        let uniq = c_str(&self.uniq);
        let base = format!("{:04x}_{:04x}", self.vendor, self.product);
        let id = if uses_uniq(self.vendor, self.product) && !uniq.is_empty() {
            let mut s = format!("{base}_");
            s.extend(uniq.iter().map(|&b| match b {
                b'/' | b' ' | b'*' | b':' => '_',
                // Main copies bytes; ids are ASCII in practice
                _ => char::from(b),
            }));
            s
        } else if uses_name_sum(self.vendor, self.product) {
            let sum: u32 = c_str(&self.name)
                .iter()
                .take(128)
                .map(|&b| u32::from(b))
                .sum();
            format!("{base}_{sum}")
        } else {
            base
        };
        // char idstr[256]
        let mut id = id;
        id.truncate(255);
        id
    }

    /// `unique_hash`: `str_hash(mac, str_hash(id))`, 0 when the device has
    /// no `/proc/bus/input/devices` entry with a phys or uniq.
    pub fn unique_hash(&self) -> u32 {
        if !self.in_proc {
            return 0;
        }
        let phys = truncated(&self.phys, 64);
        let uniq = truncated(&self.proc_uniq, 64);
        let mut id = Vec::with_capacity(64);
        if !phys.is_empty() && !uniq.is_empty() {
            id.extend_from_slice(phys);
            id.push(b'/');
            id.extend_from_slice(uniq);
        } else if !phys.is_empty() {
            id.extend_from_slice(phys);
        } else {
            id.extend_from_slice(uniq);
        }
        // char id[64]
        id.truncate(63);
        if id.is_empty() {
            return 0;
        }
        str_hash(uniq, str_hash(&id, STR_HASH_INIT))
    }

    /// `get_unique_mapping(dev, 0)`: the id of the mapping file names.
    /// `unique_mapping`: the `controller_unique_mapping` values of the
    /// `MiSTer.ini` Main uses ([`unique_mapping_values`]); a value of 1
    /// selects every device, `0xVVVVPPPP` one VID:PID, and the list stops
    /// at the first 0.
    pub fn mapping_id(&self, unique_mapping: &[u32]) -> String {
        let vidpid = (u32::from(self.vendor) << 16) | u32::from(self.product);
        let unique = unique_mapping
            .iter()
            .take_while(|&&v| v != 0)
            .any(|&v| v == 1 || v == vidpid);
        if unique {
            format!("{}_{:08x}", self.idstr(), self.unique_hash())
        } else {
            self.idstr()
        }
    }

    /// `get_unique_mapping(dev, 1)`: the id `player_N_controller` also
    /// matches.
    #[cfg(test)]
    pub fn unique_id(&self) -> String {
        format!("{}_{:08x}", self.idstr(), self.unique_hash())
    }

    /// Reads a live device: `EVIOCGID`, `EVIOCGNAME`, `EVIOCGUNIQ` on the
    /// event node, then its block of `proc_devices`
    /// (`/proc/bus/input/devices`). One `open`, three `ioctl`s and one
    /// small read; called when the user saves or opens the controller
    /// menu, never per frame.
    pub fn read(event_path: &Path, proc_devices: &Path) -> io::Result<Self> {
        let file = File::open(event_path)?;
        let mut name = [0u8; 128];
        let mut uniq = [0u8; 32];
        let id = input::get_id(&file)?;
        // Main ignores failures of these two (the buffers stay empty)
        let _ = input::get_name(&file, &mut name);
        let _ = input::get_uniq(&file, &mut uniq);
        let mut identity = Self {
            bustype: id.bustype,
            vendor: id.vendor,
            product: id.product,
            version: id.version,
            name: c_str(&name).to_vec(),
            uniq: c_str(&uniq).to_vec(),
            ..Self::default()
        };
        let node = event_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if let Ok(text) = std::fs::read(proc_devices) {
            identity.set_proc(&parse_proc_devices(&text), node);
        }
        Ok(identity)
    }

    /// Takes `phys` and `uniq` from the block of `entries` whose handlers
    /// include `node` (`event3`).
    pub fn set_proc(&mut self, entries: &[ProcDevice], node: &str) {
        // Main keeps the last matching block
        if let Some(e) = entries.iter().rev().find(|e| e.has_handler(node)) {
            self.phys = e.phys.clone();
            self.proc_uniq = e.uniq.clone();
            self.in_proc = true;
        }
    }
}

/// One block of `/proc/bus/input/devices`, reduced to what Main reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcDevice {
    /// `P: Phys=`, kept to 63 bytes.
    pub phys: Vec<u8>,
    /// `U: Uniq=`, kept to 63 bytes.
    pub uniq: Vec<u8>,
    /// `S: Sysfs=`.
    pub sysfs: Vec<u8>,
    /// The text after `H: Handlers=`.
    pub handlers: Vec<u8>,
}

impl ProcDevice {
    /// Main's test: the handler list contains `"<node> "` (`event3 `).
    pub fn has_handler(&self, node: &str) -> bool {
        let needle = format!("{node} ");
        self.handlers
            .windows(needle.len())
            .any(|w| w == needle.as_bytes())
    }
}

/// Parses `/proc/bus/input/devices` the way `mergedevs` does: `P:`, `U:`
/// and `S:` lines fill the current block, an `H:` line closes it (only
/// blocks with a phys or a uniq are kept, as Main ignores the others), a
/// blank line resets phys and uniq.
pub fn parse_proc_devices(text: &[u8]) -> Vec<ProcDevice> {
    let mut out = Vec::new();
    let mut phys: Vec<u8> = Vec::new();
    let mut uniq: Vec<u8> = Vec::new();
    let mut sysfs: Vec<u8> = Vec::new();
    let value = |line: &[u8]| -> Vec<u8> {
        line.iter()
            .position(|&b| b == b'=')
            .map(|p| line[p + 1..].to_vec())
            .unwrap_or_default()
    };
    for line in text.split(|&b| b == b'\n') {
        if line.is_empty() {
            phys.clear();
            uniq.clear();
        } else if line.starts_with(b"P: Phys") {
            phys = truncated(&value(line), 64).to_vec();
        } else if line.starts_with(b"U: Uniq") {
            uniq = truncated(&value(line), 64).to_vec();
        } else if line.starts_with(b"S: Sysfs") {
            sysfs = truncated(&value(line), 512).to_vec();
        } else if line.starts_with(b"H: ") && (!phys.is_empty() || !uniq.is_empty()) {
            out.push(ProcDevice {
                phys: phys.clone(),
                uniq: uniq.clone(),
                sysfs: sysfs.clone(),
                handlers: value(line),
            });
        }
    }
    out
}

/// A keyboard of `/proc/bus/input/devices`, to name its key remap file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcKeyboard {
    /// `N: Name=`, without its quotes.
    pub name: String,
    /// Its event node (`event2`).
    pub event: String,
}

/// The keyboards of `/proc/bus/input/devices`: blocks with the `kbd`
/// handler and an event node whose events repeat (`EV_REP`) and whose keys
/// include `KEY_A`, which leaves out power buttons, remotes and pads that
/// also report a few keys. Main remaps the keys of any device; these are
/// the ones a user would call keyboards.
pub fn proc_keyboards(text: &[u8]) -> Vec<ProcKeyboard> {
    /// `EV_REP`.
    const EV_REP: u32 = 0x14;
    /// `KEY_A`.
    const KEY_A: u32 = 30;
    let mut out = Vec::new();
    for block in text
        .split(|&b| b == b'\n')
        .collect::<Vec<_>>()
        .split(|l| l.is_empty())
    {
        let value = |prefix: &[u8]| {
            block
                .iter()
                .find_map(|l| l.strip_prefix(prefix))
                .map(|v| String::from_utf8_lossy(v).into_owned())
        };
        // the lowest bits are in the last word (one `%lx` per long)
        let bit = |prefix: &[u8], n: u32| {
            value(prefix)
                .and_then(|v| v.split(' ').next_back().map(str::to_owned))
                .and_then(|w| u64::from_str_radix(&w, 16).ok())
                .is_some_and(|w| w >> n & 1 == 1)
        };
        let handlers = value(b"H: Handlers=").unwrap_or_default();
        let mut words = handlers.split_ascii_whitespace();
        let kbd = handlers.split_ascii_whitespace().any(|h| h == "kbd");
        let Some(event) = words.find(|h| {
            h.strip_prefix("event")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        }) else {
            continue;
        };
        if !kbd || !bit(b"B: EV=", EV_REP) || !bit(b"B: KEY=", KEY_A) {
            continue;
        }
        let name = value(b"N: Name=").unwrap_or_default();
        out.push(ProcKeyboard {
            name: name.trim_matches('"').to_owned(),
            event: event.to_owned(),
        });
    }
    out
}

/// The `controller_unique_mapping` list of a parsed `MiSTer.ini`.
pub fn unique_mapping_values(config: &ini::Config) -> Vec<u32> {
    match config.get("CONTROLLER_UNIQUE_MAPPING") {
        Some(ini::Value::UintList(v)) => v.clone(),
        _ => Vec::new(),
    }
}

/// An id derived from an ES `deviceGUID` alone (no live device).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfflineId {
    pub vendor: u16,
    pub product: u16,
    /// `vvvv_pppp`.
    pub idstr: String,
    /// The real id may differ: the device is one whose id needs its `uniq`
    /// or name ([`DeviceIdentity::idstr`]), or `controller_unique_mapping`
    /// selects it. Only a live device gives the right file name then.
    pub needs_device: bool,
}

/// The id of the device an `es_input.cfg` entry describes, from its SDL
/// GUID (bus, CRC16 of the name, vendor, product, version, little-endian
/// 16-bit words). `None` for GUIDs without a VID:PID (Bluetooth devices
/// the kernel gives no ids, virtual devices).
pub fn offline_id_from_guid(guid: &str, unique_mapping: &[u32]) -> Option<OfflineId> {
    let bytes = parse_guid(guid)?;
    let (vendor, product, _version, _crc) = crate::core::backend::evdev::joystick_guid_info(&bytes);
    if vendor == 0 && product == 0 {
        return None;
    }
    let vidpid = (u32::from(vendor) << 16) | u32::from(product);
    let unique = unique_mapping
        .iter()
        .take_while(|&&v| v != 0)
        .any(|&v| v == 1 || v == vidpid);
    Some(OfflineId {
        vendor,
        product,
        idstr: format!("{vendor:04x}_{product:04x}"),
        needs_device: unique || uses_uniq(vendor, product) || uses_name_sum(vendor, product),
    })
}

/// 32 hex digits to 16 bytes.
fn parse_guid(s: &str) -> Option<[u8; 16]> {
    let s = s.as_bytes();
    if s.len() != 32 {
        return None;
    }
    let digit = |c: u8| char::from(c).to_digit(16).map(|d| d as u8);
    let mut out = [0u8; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = digit(s[2 * i])? << 4 | digit(s[2 * i + 1])?;
    }
    Some(out)
}
