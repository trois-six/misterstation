//! Controller mappings shared with Main_MiSTer: the MiSTer-mode hooks of
//! the input manager and of the input configuration screen. Not an ES
//! file; the conversions are `app::mister::system::input_map`'s (see
//! `docs/porting/mister-system-input.md`).
//!
//! * When the user saves a joystick's configuration
//!   ([`save_main_mapping`], `GuiInputConfig`'s OK), Main's system mapping
//!   of the same device is written too, so the pad works in Main's OSD and
//!   in the cores without being defined there.
//! * When a joystick without ES configuration is added
//!   ([`read_main_mapping`], `InputManager`), a complete mapping file Main
//!   already has for it (defined in Main's OSD) gives its ES configuration,
//!   so ES's configuration screen is not needed.
//!
//! Both only run in MiSTer mode with the system menus on
//! (`mister::system::enabled()`), and only for joysticks the evdev source
//! describes ([`EventSource::joystick_device`]).
//!
//! [`EventSource::joystick_device`]: crate::core::backend::EventSource::joystick_device

use std::io;
use std::path::{Path, PathBuf};

use crate::app::mister::system::input_map::convert::{self, Conversion, OsdChoice, ReadBack};
use crate::app::mister::system::input_map::gcdb::{LookupDevice, MapSource, effective_system_map};
use crate::app::mister::system::input_map::identity::{DeviceIdentity, unique_mapping_values};
use crate::app::mister::system::input_map::{DeviceFileKind, MainMap, MapFiles, slot};
use crate::app::mister::system::{self, Roots, ini};
use crate::core::backend::evdev::DeviceCaps;
use crate::core::input_config::InputConfig;

/// Main_MiSTer's files, as seen from MiSTerStation.
#[derive(Debug, Clone)]
pub struct MainEnv {
    roots: Roots,
    /// Tests: the identity of every device (no event node to query).
    #[cfg(test)]
    identity: Option<DeviceIdentity>,
}

#[cfg(test)]
thread_local! {
    static TEST_ENV: std::cell::RefCell<Option<MainEnv>> = const { std::cell::RefCell::new(None) };
}

/// Tests: makes [`MainEnv::active`] return `roots` (a fake tree) with
/// every device named `identity`; `None` turns MiSTer mode off again.
#[cfg(test)]
pub(crate) fn set_test_env(env: Option<(Roots, DeviceIdentity)>) {
    TEST_ENV.with(|e| {
        *e.borrow_mut() = env.map(|(roots, identity)| MainEnv {
            roots,
            identity: Some(identity),
        });
    });
}

/// A joystick as Main_MiSTer names and reads it.
#[derive(Debug, Clone)]
pub struct MainDevice {
    pub identity: DeviceIdentity,
    pub caps: DeviceCaps,
}

/// What [`MainEnv::save`] wrote.
#[derive(Debug, Clone)]
pub struct Saved {
    /// The mapping file (`config/inputs/input_<id>_v3.map`).
    pub path: PathBuf,
    pub conversion: Conversion,
}

impl Saved {
    /// Which button opens Main's OSD with the written mapping.
    pub fn osd_label(&self) -> &'static str {
        let map = &self.conversion.map.0;
        match self.conversion.osd {
            OsdChoice::Hotkey => "HOTKEY ENABLE",
            OsdChoice::HotkeyCombo if map[slot::OSD_COMBO] == map[slot::START] => {
                "HOTKEY ENABLE + START"
            }
            OsdChoice::HotkeyCombo => "HOTKEY ENABLE + SELECT",
            OsdChoice::Kept => "UNCHANGED",
            OsdChoice::Guide => "GUIDE BUTTON",
            OsdChoice::SelectStart => "SELECT + START",
            OsdChoice::None => "NONE (KEYBOARD F12 OR THE MISTER'S OSD BUTTON)",
        }
    }
}

impl MainEnv {
    /// The live system when MiSTerStation is the MiSTer frontend with the
    /// system menus on; `None` otherwise (one setting lookup, then one
    /// `stat`).
    pub fn active() -> Option<Self> {
        #[cfg(test)]
        if let Some(env) = TEST_ENV.with(|e| e.borrow().clone()) {
            return Some(env);
        }
        system::enabled().then(|| Self {
            roots: Roots::system(),
            #[cfg(test)]
            identity: None,
        })
    }

    /// Reads the device's identity (one `open`, three `ioctl`s, then
    /// `/proc/bus/input/devices`).
    pub fn device(&self, event_path: &Path, caps: DeviceCaps) -> io::Result<MainDevice> {
        #[cfg(test)]
        if let Some(identity) = &self.identity {
            let _ = event_path;
            return Ok(MainDevice {
                identity: identity.clone(),
                caps,
            });
        }
        let proc_devices = self.roots.proc_dir.join("bus/input/devices");
        Ok(MainDevice {
            identity: DeviceIdentity::read(event_path, &proc_devices)?,
            caps,
        })
    }

    /// Main's root directory and its mapping files.
    fn files(&self) -> (PathBuf, MapFiles) {
        let root = system::main_root_dir(&self.roots);
        let files = MapFiles::new(&root);
        (root, files)
    }

    /// `controller_unique_mapping` of the INI Main reads (`MiSTer.ini`,
    /// or the alternative selected in its OSD), in the menu core's
    /// context.
    fn unique_mapping(&self, root: &Path) -> Vec<u32> {
        let alt = ini::read_altcfg(&self.roots.map("/dev/mem")).unwrap_or(0);
        let path = if alt == 0 {
            Some(root.join(ini::INI_NAME))
        } else {
            ini::AltInis::scan(root)
                .ok()
                .and_then(|alts| alts.path(root, alt))
        };
        let Some(path) = path else {
            return Vec::new();
        };
        let parsed = ini::parse_file(&path, &ini::ParseContext::menu(None));
        unique_mapping_values(&parsed.config)
    }

    /// The name of the device's system mapping file.
    fn map_name(&self, root: &Path, device: &MainDevice) -> String {
        let id = device.identity.mapping_id(&self.unique_mapping(root));
        MapFiles::system_map_name(&id, false)
    }

    /// Converts `config` (an ES joystick configuration of `device`) into
    /// Main's system mapping and writes it, keeping what ES cannot express
    /// from the existing file.
    pub fn save(&self, config: &InputConfig, device: &MainDevice) -> io::Result<Saved> {
        let (root, files) = self.files();
        let name = self.map_name(&root, device);
        let existing: Option<MainMap> = files.load_map(&name)?.map(|(map, _)| map);
        let conversion = convert::system_map_from_es(config, &device.caps, existing.as_ref());
        let path = files.save_map(&name, &conversion.map)?;
        log::info!("Saved Main_MiSTer's mapping {}", path.display());
        Ok(Saved { path, conversion })
    }

    /// The ES configuration of Main's mapping file of `device` (ES id
    /// `device_id`), when there is a file and it gives every input ES
    /// requires. `gamecontrollerdb` entries and Main's built-in default
    /// are not used (they are not a definition the user made).
    pub fn read_back(&self, device: &MainDevice, device_id: i32) -> io::Result<Option<ReadBack>> {
        let (root, files) = self.files();
        let name = self.map_name(&root, device);
        let Some((map, path)) = files.load_map(&name)? else {
            return Ok(None);
        };
        let read_back = convert::es_inputs_from_system_map(&map, &device.caps, device_id);
        if !read_back.is_complete() {
            log::info!(
                "Main_MiSTer's mapping {} lacks {:?}: not used",
                path.display(),
                read_back.missing
            );
            return Ok(None);
        }
        Ok(Some(read_back))
    }

    /// Batocera's automatic configuration (I4) in MiSTer mode: the ES
    /// configuration of the `gamecontrollerdb` entry Main_MiSTer uses for
    /// `device` when it has no mapping file, when that entry gives every
    /// input ES requires. Reads the two `gamecontrollerdb` text files (only
    /// for a pad without ES configuration nor Main file).
    pub fn read_gamecontrollerdb(
        &self,
        device: &MainDevice,
        device_id: i32,
    ) -> io::Result<Option<ReadBack>> {
        let (root, files) = self.files();
        let id = device.identity.mapping_id(&self.unique_mapping(&root));
        let lookup = LookupDevice {
            id: &id,
            bustype: device.identity.bustype,
            vendor: device.identity.vendor,
            product: device.identity.product,
            version: device.identity.version,
            caps: &device.caps,
        };
        let (map, source) = effective_system_map(&files, &self.roots.media_fat, &lookup)?;
        if source != MapSource::GameControllerDb {
            return Ok(None);
        }
        let read_back = convert::es_inputs_from_system_map(&map, &device.caps, device_id);
        Ok(read_back.is_complete().then_some(read_back))
    }

    /// Where the system mapping Main uses for `device` comes from (its
    /// file, its `gamecontrollerdb`, its built-in default), for the
    /// controller menu.
    pub fn mapping_source(&self, device: &MainDevice) -> io::Result<MapSource> {
        let (root, files) = self.files();
        let id = device.identity.mapping_id(&self.unique_mapping(&root));
        let lookup = LookupDevice {
            id: &id,
            bustype: device.identity.bustype,
            vendor: device.identity.vendor,
            product: device.identity.product,
            version: device.identity.version,
            caps: &device.caps,
        };
        effective_system_map(&files, &self.roots.media_fat, &lookup).map(|(_, source)| source)
    }

    /// Main's mapping files of `device` (system and per-core mappings,
    /// advanced mappings), for "reset Main's mappings".
    pub fn device_files(&self, device: &MainDevice) -> io::Result<Vec<PathBuf>> {
        let (root, files) = self.files();
        let id = device.identity.mapping_id(&self.unique_mapping(&root));
        Ok(files
            .device_files(&id)?
            .into_iter()
            .filter(|f| f.kind != DeviceFileKind::Keyboard)
            .map(|f| f.path)
            .collect())
    }
}

/// Main's mapping of an open joystick, as the controller menu shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MainStatus {
    /// Defined: a mapping file (in Main's OSD or by MiSTerStation).
    Defined,
    /// Main uses its `gamecontrollerdb` entry.
    GameControllerDb,
    /// Main uses its built-in default.
    Default,
    /// Unknown (not a device the event source describes, or an error).
    Unknown,
}

/// The status of Main's mapping of joystick `device_id`, and the files to
/// delete to reset it. `None` outside MiSTer mode.
pub fn main_status(device_id: i32) -> Option<(MainStatus, Vec<PathBuf>)> {
    let env = MainEnv::active()?;
    let Some((path, caps)) = super::joystick_device(device_id) else {
        return Some((MainStatus::Unknown, Vec::new()));
    };
    let Ok(device) = env.device(&path, caps) else {
        return Some((MainStatus::Unknown, Vec::new()));
    };
    let status = match env.mapping_source(&device) {
        Ok(MapSource::File(_)) => MainStatus::Defined,
        Ok(MapSource::GameControllerDb) => MainStatus::GameControllerDb,
        Ok(MapSource::BuiltIn) => MainStatus::Default,
        Err(_) => MainStatus::Unknown,
    };
    let files = env.device_files(&device).unwrap_or_default();
    Some((status, files))
}

/// Deletes Main's mapping files `files` (after the user confirmed): Main
/// falls back to its `gamecontrollerdb` or default mapping at its next
/// start. The number of files removed.
pub fn reset_main_mappings(files: &[PathBuf]) -> io::Result<usize> {
    let mut removed = 0;
    for file in files {
        match std::fs::remove_file(file) {
            Ok(()) => removed += 1,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(removed)
}

/// `GuiInputConfig`'s OK in MiSTer mode: writes Main's mapping of the
/// configured joystick. `None` when there is nothing to do (not MiSTer
/// mode, not a joystick, or a device the event source cannot describe).
pub fn save_main_mapping(config: &InputConfig) -> Option<io::Result<Saved>> {
    if !convert::is_joystick_config(config) {
        return None;
    }
    let env = MainEnv::active()?;
    let (path, caps) = super::joystick_device(config.get_device_id())?;
    Some(
        env.device(&path, caps)
            .and_then(|device| env.save(config, &device)),
    )
}

/// `InputManager` adding a joystick without ES configuration in MiSTer
/// mode: fills `config` from Main's mapping file of the device when it is
/// complete. Whether it did.
pub fn read_main_mapping(config: &InputConfig) -> bool {
    let Some(env) = MainEnv::active() else {
        return false;
    };
    let id = config.get_device_id();
    let Some((path, caps)) = super::joystick_device(id) else {
        return false;
    };
    match env.device(&path, caps).and_then(|device| {
        match env.read_back(&device, id)? {
            Some(read_back) => Ok(Some(read_back)),
            // Batocera: the pad's GameController database entry (I4)
            None => env.read_gamecontrollerdb(&device, id),
        }
    }) {
        Ok(Some(read_back)) => {
            read_back.apply_to(config);
            true
        }
        Ok(None) => false,
        Err(e) => {
            log::warn!("Main_MiSTer's mapping of {}: {e}", path.display());
            false
        }
    }
}

#[cfg(test)]
/// Tests: a wired Xbox 360 pad as the `xpad` driver exposes it (SDL numbering of
/// the ES configurations of the tests).
pub(crate) fn xbox360_caps() -> DeviceCaps {
    use crate::core::backend::evdev::{AbsInfo, InputId};
    let absinfo = |minimum, maximum, fuzz, flat| AbsInfo {
        value: 0,
        minimum,
        maximum,
        fuzz,
        flat,
        resolution: 0,
    };
    let stick = absinfo(-32768, 32767, 16, 128);
    let trigger = absinfo(0, 255, 0, 0);
    let mut caps = DeviceCaps::default();
    for b in [
        0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e,
    ] {
        caps = caps.with_key(b);
    }
    caps = caps
        .with_abs(0x00, stick)
        .with_abs(0x01, stick)
        .with_abs(0x02, trigger)
        .with_abs(0x03, stick)
        .with_abs(0x04, stick)
        .with_abs(0x05, trigger)
        .with_abs(0x10, absinfo(-1, 1, 0, 0))
        .with_abs(0x11, absinfo(-1, 1, 0, 0));
    caps.id = InputId {
        bustype: 0x03,
        vendor: 0x045e,
        product: 0x028e,
        version: 0x0114,
    };
    caps
}

#[cfg(test)]
/// Tests: MiSTer mode on a fake tree: Main's root is `<tree>/media/fat`.
pub(crate) fn test_tree(map: Option<&MainMap>) -> tempfile::TempDir {
    use crate::app::mister::system::Roots;
    use crate::app::mister::system::input_map::identity::DeviceIdentity;
    let tree = tempfile::tempdir().unwrap();
    let inputs = tree.path().join("media/fat/config/inputs");
    std::fs::create_dir_all(&inputs).unwrap();
    if let Some(map) = map {
        std::fs::write(inputs.join("input_045e_028e_v3.map"), map.to_bytes()).unwrap();
    }
    let identity = DeviceIdentity {
        bustype: 3,
        vendor: 0x045e,
        product: 0x028e,
        version: 0x0114,
        ..DeviceIdentity::default()
    };
    set_test_env(Some((Roots::under(tree.path()), identity)));
    tree
}
