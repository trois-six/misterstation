//! Controller mappings shared with Main_MiSTer (not part of ES): the
//! binary mapping files Main keeps under `config/inputs/`, so a pad
//! configured in MiSTerStation works in Main's OSD and in every core, and a
//! pad defined in Main's OSD works in MiSTerStation.
//!
//! Re-implemented from Main's behavior (`input.cpp`, `joymapping.cpp`,
//! `gamecontroller_db.cpp`, `file_io.cpp`); see
//! `docs/porting/mister-system-input.md` for the file format and every rule.
//!
//! * this file: the map layout ([`MainMap`], [`slot`]), Main's event codes
//!   ([`MainCode`]) and the files ([`MapFiles`]: names, the `inputs/`
//!   directory with the legacy fallback, atomic writes);
//! * [`identity`]: the device id Main puts in the file names
//!   (`vvvv_pppp`, its special cases and the `controller_unique_mapping`
//!   hash);
//! * [`convert`]: an ES `InputConfig` to Main's system mapping and back;
//! * [`core_map`]: the per-core mapping Main derives from the system
//!   mapping (`map_joystick`), and what can be done with per-core files
//!   offline;
//! * [`gcdb`]: what Main uses for a pad without a mapping file (its
//!   `gamecontrollerdb` entry, else a built-in default).
//!
//! Nothing here runs by itself: no thread, no file read until a caller
//! (the controller menu or the input configuration screen) asks. Files are
//! written only by [`MapFiles::save_map`] / [`MapFiles::save_kbd_remap`],
//! i.e. when the user saves.

pub mod advanced;
pub mod convert;
pub mod core_map;
pub mod gcdb;
pub mod identity;

use std::io;
use std::path::{Path, PathBuf};

use super::atomic::write_atomic;

/// `NUMBUTTONS`: entries of a mapping.
pub const NUMBUTTONS: usize = 32;

/// Size of a mapping file: `uint32_t map[NUMBUTTONS]`, little-endian (the
/// DE10-Nano's byte order, written raw by Main).
pub const MAP_BYTES: usize = NUMBUTTONS * 4;

/// Size of a keyboard remap file: `uint8_t kbdmap[256]`.
pub const KBD_MAP_BYTES: usize = 256;

/// `KEY_EMU` (`KEY_MAX + 1`): first of the codes Main makes up for the two
/// directions of each absolute axis.
pub const KEY_EMU: u16 = 0x300;

/// `ABS_MAX`.
pub const ABS_MAX: u16 = 0x3f;

/// Flag Main puts in the high half of the axis entries
/// ([`slot::AXIS1_X`]..[`slot::AXIS_MY`]): `(entry >> 16) == 2` marks an
/// analog axis.
pub const AXIS_FLAG: u32 = 0x20000;

/// Indexes of a system mapping (`SYS_BTN_*`, `SYS_MS_*`, `SYS_AXIS*` of
/// `input.h`). In a per-core mapping, 0-3 are the same d-pad and 4.. are
/// the core's buttons in the order of its `J` configuration string.
pub mod slot {
    pub const RIGHT: usize = 0;
    pub const LEFT: usize = 1;
    pub const DOWN: usize = 2;
    pub const UP: usize = 3;
    pub const A: usize = 4;
    pub const B: usize = 5;
    pub const X: usize = 6;
    pub const Y: usize = 7;
    pub const L: usize = 8;
    pub const R: usize = 9;
    pub const SELECT: usize = 10;
    pub const START: usize = 11;
    /// Mouse emulation moves (12-15) and buttons (16-19).
    pub const MS_RIGHT: usize = 12;
    pub const MS_LEFT: usize = 13;
    pub const MS_DOWN: usize = 14;
    pub const MS_UP: usize = 15;
    pub const MS_BTN_L: usize = 16;
    pub const MS_BTN_R: usize = 17;
    pub const MS_BTN_M: usize = 18;
    pub const MS_BTN_EMU: usize = 19;
    /// `SYS_BTN_OSD_KTGL`: the OSD key of a keyboard. Gamepads use the next
    /// two entries: the OSD button, and the second button of a two-button
    /// combo (the same code when there is no combo).
    pub const OSD_KTGL: usize = 20;
    pub const OSD: usize = 21;
    pub const OSD_COMBO: usize = 22;
    /// `SYS_BTN_MENU_FUNC`: low half "Menu: OK", high half "Menu: Back"
    /// (0: the A / B entries).
    pub const MENU_FUNC: usize = 23;
    /// The (up to four) analog axes, in the order Main's "Define joystick
    /// buttons" found them.
    pub const AXIS1_X: usize = 24;
    pub const AXIS1_Y: usize = 25;
    pub const AXIS2_X: usize = 26;
    pub const AXIS2_Y: usize = 27;
    /// The axes of the analog stick sent to the cores ("Stick 1: Tilt
    /// RIGHT / DOWN"); 0 means `AXIS1_X` / `AXIS1_Y`.
    pub const AXIS_X: usize = 28;
    pub const AXIS_Y: usize = 29;
    /// Analog axes of the mouse emulation.
    pub const AXIS_MX: usize = 30;
    pub const AXIS_MY: usize = 31;
}

/// An input code as Main sees it: an evdev `EV_KEY` code, or one direction
/// of an absolute axis (`KEY_EMU + axis * 2` for the minimum,
/// `KEY_EMU + axis * 2 + 1` for the maximum). Hats are axes too
/// (`ABS_HAT0X` + 2n, `ABS_HAT0Y` + 2n): left / up are their minimum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainCode {
    /// An `EV_KEY` code (`BTN_SOUTH` 0x130...).
    Key(u16),
    /// The minimum direction of an `EV_ABS` axis.
    AxisMin(u16),
    /// The maximum direction of an `EV_ABS` axis.
    AxisMax(u16),
}

impl MainCode {
    /// The 16-bit code stored in a mapping.
    pub fn encode(self) -> u16 {
        match self {
            Self::Key(code) => code,
            Self::AxisMin(axis) => KEY_EMU + (axis << 1),
            Self::AxisMax(axis) => KEY_EMU + (axis << 1) + 1,
        }
    }

    /// The input a stored code stands for (`None` for 0 and for codes past
    /// the last axis).
    pub fn decode(code: u16) -> Option<Self> {
        if code == 0 {
            None
        } else if code < KEY_EMU {
            Some(Self::Key(code))
        } else {
            let axis = (code - KEY_EMU) >> 1;
            if axis > ABS_MAX {
                None
            } else if (code - KEY_EMU) & 1 == 0 {
                Some(Self::AxisMin(axis))
            } else {
                Some(Self::AxisMax(axis))
            }
        }
    }

    /// The axis of an axis direction.
    pub fn axis(self) -> Option<u16> {
        match self {
            Self::Key(_) => None,
            Self::AxisMin(a) | Self::AxisMax(a) => Some(a),
        }
    }
}

/// A mapping: 32 entries of two 16-bit codes (low half: the code; high
/// half: an alternative code in per-core mappings, "Menu: Back" in
/// [`slot::MENU_FUNC`], [`AXIS_FLAG`] in the axis entries).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MainMap(pub [u32; NUMBUTTONS]);

/// `def_mmap`: what Main uses for a pad that has neither a system mapping
/// file nor a `gamecontrollerdb` entry, laid out for `xpad`-style pads
/// (hat d-pad, A on `BTN_EAST`, B on `BTN_SOUTH`, X on 0x133, Y on 0x134,
/// OSD on the guide button, sticks on X/Y and RX/RY).
#[rustfmt::skip]
const DEFAULT_SYSTEM_MAP: [u32; NUMBUTTONS] = [
    0x0321, 0x0320, 0x0323, 0x0322, // d-pad: right left down up
    0x0131, 0x0130, 0x0133, 0x0134, // A B X Y
    0x0136, 0x0137, 0x013A, 0x013B, // L R Select Start
    0, 0, 0, 0,                     // mouse moves
    0, 0, 0, 0,                     // mouse buttons
    0, 0x013C, 0x013C,              // keyboard OSD, OSD, OSD combo
    0x0130_0131,                    // Menu: Back / OK
    0x20000, 0x20001, 0x20003, 0x20004, // stick axes
    0x20000, 0x20001,               // core stick
    0, 0,                           // mouse axes
];

impl MainMap {
    /// Main's built-in default system mapping (`def_mmap`).
    pub fn main_default() -> Self {
        Self(DEFAULT_SYSTEM_MAP)
    }

    /// The mapping read from a file's content the way `FileLoad` fills the
    /// buffer: the first 128 bytes; a shorter file leaves the remaining
    /// entries as they were (zero for a newly opened device); an empty file
    /// counts as missing (`None`), like Main's `load_map`.
    pub fn from_bytes(data: &[u8]) -> Option<Self> {
        if data.is_empty() {
            return None;
        }
        let mut bytes = [0u8; MAP_BYTES];
        let n = data.len().min(MAP_BYTES);
        bytes[..n].copy_from_slice(&data[..n]);
        let mut map = [0u32; NUMBUTTONS];
        for (entry, chunk) in map.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *entry = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        Some(Self(map))
    }

    /// The file content.
    pub fn to_bytes(&self) -> [u8; MAP_BYTES] {
        let mut bytes = [0u8; MAP_BYTES];
        for (chunk, entry) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(self.0.iter()) {
            chunk.copy_from_slice(&entry.to_le_bytes());
        }
        bytes
    }

    /// The low half of an entry.
    pub fn code(&self, index: usize) -> u16 {
        self.0[index] as u16
    }

    /// The high half of an entry.
    #[cfg(test)]
    pub fn alt_code(&self, index: usize) -> u16 {
        (self.0[index] >> 16) as u16
    }
}

/// A keyboard remap (`kbd_<id>.map`): `remap[from] = to` for the 256
/// first evdev key codes, 0 for "unchanged". Main applies it to every key
/// below 256 of that keyboard before anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KbdRemap(pub [u8; KBD_MAP_BYTES]);

impl Default for KbdRemap {
    fn default() -> Self {
        Self([0; KBD_MAP_BYTES])
    }
}

impl KbdRemap {
    /// Whether no key is remapped (Main reads it as no file at all).
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|&to| to == 0)
    }

    /// The remapped keys: `(from, to)` in key order.
    pub fn remapped(&self) -> impl Iterator<Item = (u8, u8)> + '_ {
        (0..=255u8)
            .zip(self.0.iter().copied())
            .filter(|&(_, to)| to != 0)
    }

    /// Same loading rule as [`MainMap::from_bytes`].
    pub fn from_bytes(data: &[u8]) -> Option<Self> {
        if data.is_empty() {
            return None;
        }
        let mut map = [0u8; KBD_MAP_BYTES];
        let n = data.len().min(KBD_MAP_BYTES);
        map[..n].copy_from_slice(&data[..n]);
        Some(Self(map))
    }
}

/// `JOYMAP_DIR`, under Main's `config/`.
const JOYMAP_DIR: &str = "inputs";

/// What a mapping file of a device is (see [`MapFiles::device_files`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceFileKind {
    /// `input_<id>[_m]_v3.map`: the system mapping (OSD, defaults of every
    /// core).
    System { modded: bool },
    /// `<core>_input_<id>[_m]_v3.map`: a per-core mapping.
    Core { core: String, modded: bool },
    /// `<core>_input_<id>_jk.map`: an old joystick-to-keyboard mapping,
    /// converted by Main into an advanced mapping when it has none.
    JoyKey { core: String },
    /// `advanced_input_<id>[_m]_v1.map`: advanced button mappings of the
    /// menu core.
    AdvancedSystem { modded: bool },
    /// `<core>_advanced_input_<id>[_m]_v1.map`.
    AdvancedCore { core: String, modded: bool },
    /// `kbd_<id>.map`: the keyboard remap.
    Keyboard,
}

/// A mapping file of a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceFile {
    pub kind: DeviceFileKind,
    pub path: PathBuf,
}

/// Main's mapping files under `<root>/config` (`root`: Main's root
/// directory, [`super::main_root_dir`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapFiles {
    config_dir: PathBuf,
}

/// `_m` when the device is in its alternative mode (Main's `mod` flag:
/// only the Atari VCS joystick's 8-button mode sets it, at run time).
fn mod_suffix(modded: bool) -> &'static str {
    if modded { "_m" } else { "" }
}

impl MapFiles {
    /// The files of Main's root directory `main_root`.
    pub fn new(main_root: &Path) -> Self {
        Self {
            config_dir: main_root.join("config"),
        }
    }

    /// `<root>/config`.
    #[cfg(test)]
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    /// `get_map_name(dev, 1)`: `input_<id>[_m]_v3.map`.
    pub fn system_map_name(id: &str, modded: bool) -> String {
        format!("input_{id}{}_v3.map", mod_suffix(modded))
    }

    /// `get_map_name(dev, 0)` outside the menu core:
    /// `<core>_input_<id>[_m]_v3.map`, `core` being the name of the core's
    /// configuration string (`SNES`), not its file name.
    pub fn core_map_name(core: &str, id: &str, modded: bool) -> String {
        format!("{core}_input_{id}{}_v3.map", mod_suffix(modded))
    }

    /// `get_kbdmap_name`: `kbd_<id>.map`.
    pub fn kbd_map_name(id: &str) -> String {
        format!("kbd_{id}.map")
    }

    /// `config/inputs/<name>`, where Main writes mappings.
    pub fn map_path(&self, name: &str) -> PathBuf {
        self.config_dir.join(JOYMAP_DIR).join(name)
    }

    /// `config/<name>`, where older Main versions wrote them.
    pub fn legacy_map_path(&self, name: &str) -> PathBuf {
        self.config_dir.join(name)
    }

    /// `load_map`: `config/inputs/<name>`, else `config/<name>` (also when
    /// the first is empty). `Ok(None)` when neither gives a mapping.
    pub fn load_map(&self, name: &str) -> io::Result<Option<(MainMap, PathBuf)>> {
        for path in [self.map_path(name), self.legacy_map_path(name)] {
            if let Some(data) = read_optional(&path)?
                && let Some(map) = MainMap::from_bytes(&data)
            {
                return Ok(Some((map, path)));
            }
        }
        Ok(None)
    }

    /// `save_map`: writes `config/inputs/<name>` atomically (creating
    /// `inputs/`), then removes the legacy `config/<name>` so it can never
    /// shadow the new file. Main removes the legacy file first; doing it
    /// after the write keeps the old mapping if the write fails.
    pub fn save_map(&self, name: &str, map: &MainMap) -> io::Result<PathBuf> {
        let path = self.map_path(name);
        std::fs::create_dir_all(self.config_dir.join(JOYMAP_DIR))?;
        write_atomic(&path, &map.to_bytes(), None)?;
        remove_optional(&self.legacy_map_path(name))?;
        Ok(path)
    }

    /// `delete_map`: removes both locations. Whether a file was removed.
    pub fn delete_map(&self, name: &str) -> io::Result<bool> {
        let legacy = remove_optional(&self.legacy_map_path(name))?;
        let current = remove_optional(&self.map_path(name))?;
        Ok(legacy || current)
    }

    /// The keyboard remap of a keyboard (`config/kbd_<id>.map`, no
    /// `inputs/` directory, no fallback).
    pub fn load_kbd_remap(&self, id: &str) -> io::Result<Option<KbdRemap>> {
        let path = self.config_dir.join(Self::kbd_map_name(id));
        Ok(read_optional(&path)?.and_then(|d| KbdRemap::from_bytes(&d)))
    }

    /// Writes a keyboard remap atomically.
    pub fn save_kbd_remap(&self, id: &str, remap: &KbdRemap) -> io::Result<PathBuf> {
        let path = self.config_dir.join(Self::kbd_map_name(id));
        std::fs::create_dir_all(&self.config_dir)?;
        write_atomic(&path, &remap.0, None)?;
        Ok(path)
    }

    /// The ids of the keyboards with a remap file (`config/kbd_<id>.map`),
    /// sorted. One directory listing.
    pub fn kbd_remap_ids(&self) -> io::Result<Vec<String>> {
        let entries = match std::fs::read_dir(&self.config_dir) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry?;
            if let Some(id) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.strip_prefix("kbd_")?.strip_suffix(".map"))
                .filter(|id| !id.is_empty())
                && entry.file_type().is_ok_and(|t| t.is_file())
            {
                ids.push(id.to_owned());
            }
        }
        ids.sort();
        Ok(ids)
    }

    /// Removes a keyboard remap ("Remap keyboard" cancelled with the
    /// clear key does the same).
    pub fn delete_kbd_remap(&self, id: &str) -> io::Result<bool> {
        remove_optional(&self.config_dir.join(Self::kbd_map_name(id)))
    }

    /// Every mapping file of device `id`, in `config/inputs/` and
    /// `config/`, sorted by path. Lists two directories; reads no file.
    pub fn device_files(&self, id: &str) -> io::Result<Vec<DeviceFile>> {
        let mut files = self.devices_files(&[id])?;
        Ok(files.pop().unwrap_or_default())
    }

    /// [`device_files`](Self::device_files) of several devices, with one
    /// listing of each directory for all of them.
    pub fn devices_files(&self, ids: &[&str]) -> io::Result<Vec<Vec<DeviceFile>>> {
        let mut files = vec![Vec::new(); ids.len()];
        if ids.is_empty() {
            return Ok(files);
        }
        for dir in [self.config_dir.join(JOYMAP_DIR), self.config_dir.clone()] {
            let entries = match std::fs::read_dir(&dir) {
                Ok(e) => e,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let in_config = dir == self.config_dir;
            for entry in entries {
                let entry = entry?;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                for (id, list) in ids.iter().zip(files.iter_mut()) {
                    if let Some(kind) = classify_file(&name, id, in_config) {
                        list.push(DeviceFile {
                            kind,
                            path: entry.path(),
                        });
                    }
                }
            }
        }
        for list in &mut files {
            list.sort_by(|a, b| a.path.cmp(&b.path));
        }
        Ok(files)
    }
}

/// Deletes mapping files (a device's reset, after the user confirmed);
/// files already gone are skipped. The number deleted. Blocking (SD
/// card): called on a background thread.
pub fn delete_files(files: &[PathBuf]) -> io::Result<usize> {
    let mut n = 0;
    for f in files {
        if remove_optional(f)? {
            log::info!("Deleted Main_MiSTer's mapping {}", f.display());
            n += 1;
        }
    }
    Ok(n)
}

/// What names a device's mapping files, read once for a set of look-ups
/// (a menu opening, a save, a pad added): Main's root directory
/// (`device.bin`, [`super::main_root_dir`]), its mapping files, and
/// `controller_unique_mapping` of the INI Main reads
/// ([`super::ini::main_config`]: `/dev/mem`, `MiSTer.ini`). Blocking
/// (SD card): built on a background thread, except for a pad added to the
/// input manager.
#[derive(Debug, Clone)]
pub struct MainLookup {
    /// Main's root directory.
    #[cfg(test)]
    pub root: PathBuf,
    pub files: MapFiles,
    /// `controller_unique_mapping`.
    pub unique: Vec<u32>,
}

impl MainLookup {
    /// Reads Main's root and its INI.
    pub fn read(roots: &super::Roots) -> Self {
        let root = super::main_root_dir(roots);
        let unique = super::ini::main_config(roots, &root)
            .map(|c| identity::unique_mapping_values(&c))
            .unwrap_or_default();
        Self {
            files: MapFiles::new(&root),
            #[cfg(test)]
            root,
            unique,
        }
    }

    /// The id of `identity` in Main's file names.
    pub fn mapping_id(&self, identity: &identity::DeviceIdentity) -> String {
        identity.mapping_id(&self.unique)
    }

    /// The name of the system mapping file of `identity` (`modded` off).
    pub fn system_map_name(&self, identity: &identity::DeviceIdentity) -> String {
        MapFiles::system_map_name(&self.mapping_id(identity), false)
    }
}

/// The kind of file `name` is for device `id`. `in_config`: the file is in
/// `config/` (keyboard remaps and legacy mappings) rather than
/// `config/inputs/`.
fn classify_file(name: &str, id: &str, in_config: bool) -> Option<DeviceFileKind> {
    if in_config && name == MapFiles::kbd_map_name(id) {
        return Some(DeviceFileKind::Keyboard);
    }
    // "<prefix>input_<id><_m?>_v3.map" and friends: `prefix` is "" or
    // "<core>_".
    let core_of = |prefix: &str| -> Option<Option<String>> {
        if prefix.is_empty() {
            Some(None)
        } else {
            let core = prefix.strip_suffix('_')?;
            (!core.is_empty()).then(|| Some(core.to_owned()))
        }
    };
    for modded in [false, true] {
        let suffix = format!("input_{id}{}_v3.map", mod_suffix(modded));
        if let Some(prefix) = name.strip_suffix(suffix.as_str()) {
            // "advanced_input_..." ends with "input_<id>_v3.map" only for
            // _v1 names, so no ambiguity here
            return match core_of(prefix)? {
                None => Some(DeviceFileKind::System { modded }),
                Some(core) => Some(DeviceFileKind::Core { core, modded }),
            };
        }
        let suffix = format!("advanced_input_{id}{}_v1.map", mod_suffix(modded));
        if !in_config && let Some(prefix) = name.strip_suffix(suffix.as_str()) {
            return match core_of(prefix)? {
                None => Some(DeviceFileKind::AdvancedSystem { modded }),
                Some(core) => Some(DeviceFileKind::AdvancedCore { core, modded }),
            };
        }
    }
    let suffix = format!("_input_{id}_jk.map");
    if let Some(core) = name.strip_suffix(suffix.as_str())
        && !core.is_empty()
    {
        return Some(DeviceFileKind::JoyKey {
            core: core.to_owned(),
        });
    }
    None
}

/// Reads a file, `None` when it does not exist.
fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(d) => Ok(Some(d)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Removes a file, `false` when it did not exist.
fn remove_optional(path: &Path) -> io::Result<bool> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;
