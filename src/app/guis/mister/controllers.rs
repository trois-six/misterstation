//! SYSTEM SETTINGS > CONTROLLERS (not part of ES): the connected pads
//! with the state of their Main_MiSTer mapping (owner's decision:
//! controllers are configured in MiSTerStation, which writes Main's
//! mapping files; see `docs/porting/mister-system-input.md`). Batocera's
//! CONTROLLER SETTINGS layout, ES's menu look.
//!
//! * CONTROLLERS: each connected pad, with "DEFINED" when Main has a
//!   mapping file for it (else Main uses its `gamecontrollerdb` or built-in
//!   default); NOT CONNECTED: the pads `es_input.cfg` knows that are not
//!   plugged in, by the id their SDL GUID gives; KEYBOARDS: each connected
//!   keyboard with its key remap; then BLUETOOTH SETTINGS.
//! * A pad's menu: its ES configuration and Main mapping state, PER-CORE
//!   MAPPINGS (the files made in Main's OSD for one core: each deleted
//!   alone, or all, so the core derives its mapping from the pad's again),
//!   ARCADE GAME BUTTONS (for an `.mra` of `_Arcade`, which of the pad's
//!   buttons each of the game's buttons follows when the core has no
//!   per-core mapping: Main's `map_joystick` on the MRA's names),
//!   BUTTON/KEY REMAP (Main's advanced button map of a core: pad inputs to
//!   keyboard keys, pad or core buttons, autofire; [`remap`]),
//!   DEFINE BUTTONS (ES's input configuration screen, which also writes
//!   Main's mapping when saved; connected pads) and RESET MISTER MAPPINGS
//!   (deletes the device's mapping files, per-core ones included, after a
//!   confirmation). A pad not plugged in whose file names need the device
//!   (Main's special ids, `controller_unique_mapping`) only shows that.
//! * KEYBOARD REMAP: Main's "Remap keyboard" (`kbd_<id>.map`): the remapped
//!   keys, REMAP A KEY (the key, then what it types, from lists so a pad
//!   can edit it) and CLEAR ALL REMAPS; written when the menu closes,
//!   removed when nothing is remapped (Main's "Clear").
//!
//! Nothing runs until the menu opens. Opening (and coming back after a
//! change) reads each pad's and keyboard's identity (one `open` and three
//! `ioctl`s), `/proc/bus/input/devices`, `es_input.cfg`, the INI Main uses,
//! two directory listings for all the devices and each keyboard's remap
//! (256 bytes), on the busy popup's background thread; no mapping file is
//! read.

use std::cell::{Cell, RefCell};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::live::{self, Builder, LiveMenu, Poll, Screen};
use super::system_screen::{self, Loaded};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::input_map::core_map::{CoreButtons, default_core_map};
use crate::app::mister::system::input_map::identity::{
    DeviceIdentity, offline_id_from_guid, proc_keyboards,
};
use crate::app::mister::system::input_map::{
    DeviceFile, DeviceFileKind, KbdRemap, MainLookup, MainMap, MapFiles, NUMBUTTONS, delete_files,
    slot,
};
use crate::app::mister::system::{self, Roots, ini};
use crate::core::backend::evdev::DeviceCaps;
use crate::core::backend::keycodes::{get_scancode_name, scancode_from_linux};
use crate::core::gui_component::{self, ComponentId, GuiComponent};
use crate::core::guis::gui_input_config::GuiInputConfig;
use crate::core::input_config::InputConfig;
use crate::core::input_manager;
use crate::core::locale::{self, tr};
use crate::core::utils::pugixml::{XmlDocument, XmlNodeType};
use crate::core::utils::string_util::to_upper;
use crate::core::window;

// ---------------------------------------------------------------------------
// Main_MiSTer's files
// ---------------------------------------------------------------------------

/// The INI Main reads (`MiSTer.ini`, or the alternative selected in its
/// OSD), parsed in the menu core's context; `None` when it cannot be
/// found.
pub(crate) fn main_ini(roots: &Roots) -> Option<ini::Config> {
    ini::main_config(roots, &system::main_root_dir(roots))
}

/// A connected controller.
#[derive(Clone)]
pub(crate) struct Pad {
    pub config: Rc<InputConfig>,
    /// Its event node and capabilities (evdev); `None` when the event
    /// source cannot describe it (SDL).
    pub event: Option<(PathBuf, DeviceCaps)>,
}

/// What Main_MiSTer has for a pad.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PadStatus {
    /// The id in Main's file names; `None` when the pad could not be read.
    pub id: Option<String>,
    /// Its mapping files.
    pub files: Vec<DeviceFile>,
    /// Why it could not be read.
    pub error: Option<String>,
}

impl PadStatus {
    /// Whether Main has a system mapping file (the pad was defined).
    pub(crate) fn defined(&self) -> bool {
        self.files
            .iter()
            .any(|f| matches!(f.kind, DeviceFileKind::System { .. }))
    }

    /// The per-core mapping files.
    pub(crate) fn core_maps(&self) -> usize {
        self.files
            .iter()
            .filter(|f| matches!(f.kind, DeviceFileKind::Core { .. }))
            .count()
    }

    /// The cores with a per-core mapping, sorted.
    pub(crate) fn cores(&self) -> Vec<String> {
        let mut cores: Vec<String> = Vec::new();
        for f in &self.files {
            if let DeviceFileKind::Core { core, .. } = &f.kind
                && !cores.contains(core)
            {
                cores.push(core.clone());
            }
        }
        cores.sort_by_key(|c| c.to_lowercase());
        cores
    }

    /// The state shown in the list.
    pub(crate) fn label(&self) -> &'static str {
        if self.id.is_none() {
            tr("UNKNOWN")
        } else if self.defined() {
            tr("DEFINED")
        } else {
            tr("NOT DEFINED")
        }
    }
}

/// A pad `es_input.cfg` knows that is not plugged in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OfflinePad {
    /// `deviceName`.
    pub name: String,
    /// `deviceGUID`.
    pub guid: String,
    /// Its files, by the id its GUID gives (`vvvv_pppp`).
    pub status: PadStatus,
    /// Main names its files with more than the GUID tells (its special
    /// ids, `controller_unique_mapping`): the files listed may be another
    /// device's, so nothing is offered until it is plugged in.
    pub needs_device: bool,
}

/// A connected keyboard and its key remap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Keyboard {
    /// `N: Name=` of `/proc/bus/input/devices`.
    pub name: String,
    /// The id in Main's file names; `None` when it could not be read.
    pub id: Option<String>,
    pub remap: KbdRemap,
    /// Where the remap is (Main's root, `config/`).
    pub files: Option<MapFiles>,
    pub error: Option<String>,
    /// Plugged in; otherwise only its remap file is known (`name` is
    /// empty).
    pub connected: bool,
}

impl Keyboard {
    /// The name shown: the device's, or the id for one not plugged in.
    pub(crate) fn shown_name(&self) -> String {
        if self.connected {
            self.name.clone()
        } else {
            locale::fmt(
                tr("KEYBOARD {} (NOT CONNECTED)"),
                &[&self.id.as_deref().unwrap_or("").to_ascii_uppercase()],
            )
        }
    }

    /// The state shown in the list.
    pub(crate) fn label(&self) -> String {
        let n = self.remap.remapped().count();
        if self.id.is_none() {
            tr("UNKNOWN").to_owned()
        } else if self.error.is_some() {
            // the remap file could not be read
            tr("UNREADABLE").to_owned()
        } else if n == 0 {
            tr("NOT REMAPPED").to_owned()
        } else {
            locale::fmt(
                locale::ngettext("{} KEY REMAPPED", "{} KEYS REMAPPED", n as u64),
                &[&n],
            )
        }
    }
}

/// What the CONTROLLERS screen shows besides the connected pads.
#[derive(Debug, Clone, Default)]
pub(crate) struct Survey {
    /// The connected pads' status, in their order.
    pub pads: Vec<PadStatus>,
    pub offline: Vec<OfflinePad>,
    pub keyboards: Vec<Keyboard>,
}

/// `ARCADE_DIR`: the arcade games under Main's root.
const ARCADE_DIR: &str = "_Arcade";

/// The `.mra` files at the top of `_Arcade` under Main's root `root`,
/// sorted case-insensitively (one directory listing).
pub(crate) fn arcade_games(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root.join(ARCADE_DIR)) else {
        return Vec::new();
    };
    let mut games: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mra"))
                && !p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('.'))
        })
        .collect();
    games.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    games
}

/// The button names of an `.mra` (`<buttons names="..." default="..."/>`),
/// as Main reads them; `None` without them (the core's own names apply,
/// which only the running core gives).
pub(crate) fn mra_buttons(mra: &Path) -> Option<CoreButtons> {
    let mut dom = XmlDocument::new();
    if !dom.load_file(&mra.to_string_lossy()).ok() {
        return None;
    }
    let root = dom.child("misterromdescription")?;
    let buttons = root.child("buttons")?;
    let names = buttons.attribute("names")?.value();
    let default = buttons.attribute("default").map(|a| a.value());
    Some(CoreButtons::from_mra(names, default, None))
}

/// The names of the system mapping's buttons a core button can follow
/// (`joy_bnames` of Main's define screen).
const SYSTEM_BUTTONS: [(usize, &str); 8] = [
    (slot::A, "A"),
    (slot::B, "B"),
    (slot::X, "X"),
    (slot::Y, "Y"),
    (slot::L, "L"),
    (slot::R, "R"),
    (slot::SELECT, "SELECT"),
    (slot::START, "START"),
];

/// For each button of `buttons` (but Main's `-` placeholders), the system
/// button it follows without a per-core mapping, from Main's
/// `map_joystick` ([`default_core_map`] on a system mapping whose entries
/// are their own index). The core's positional `jp` names
/// (`gamepad_defaults=1`) are unknown offline.
pub(crate) fn arcade_button_sources(buttons: &CoreButtons) -> Vec<(String, Option<&'static str>)> {
    /// A code no device has: entry `i` holds `MARK + i`.
    const MARK: u32 = 0x100;
    let mut marked = [0u32; NUMBUTTONS];
    for (i, entry) in marked.iter_mut().enumerate() {
        *entry = MARK + i as u32;
    }
    let map = default_core_map(&MainMap(marked), buttons, false, false);
    buttons
        .names()
        .iter()
        .enumerate()
        .filter(|(_, name)| name.as_str() != "-")
        .map(|(i, name)| {
            let code = map.0.get(i + 4).map_or(0, |e| e & 0xFFFF);
            let source = SYSTEM_BUTTONS
                .iter()
                .find(|(s, _)| code == MARK + *s as u32)
                .map(|(_, n)| *n);
            (name.clone(), source)
        })
        .collect()
}

/// The joysticks of an `es_input.cfg`: `(deviceName, deviceGUID)`, in file
/// order, each once. Nothing for a file that cannot be read or parsed.
pub(crate) fn es_joysticks(path: &Path) -> Vec<(String, String)> {
    let mut dom = XmlDocument::new();
    if !dom.load_file(&path.to_string_lossy()).ok() {
        return Vec::new();
    }
    let is_element = |n: &crate::core::utils::pugixml::XmlNode<'_>, name: &str| {
        n.node_type() == XmlNodeType::Element && n.name() == name
    };
    let mut out: Vec<(String, String)> = Vec::new();
    let Some(root) = dom.children().find(|n| is_element(n, "inputList")) else {
        return out;
    };
    for e in root.children().filter(|n| is_element(n, "inputConfig")) {
        let attr = |key: &str| e.attribute(key).map_or("", |a| a.value()).to_owned();
        if attr("type") != "joystick" {
            continue;
        }
        let entry = (attr("deviceName"), attr("deviceGUID"));
        if !out.contains(&entry) {
            out.push(entry);
        }
    }
    out
}

/// Main_MiSTer's mapping files, as seen from the controller menu.
#[derive(Debug, Clone)]
pub(crate) struct MainFiles {
    roots: Roots,
    /// Tests: the identity of every device (no event node to query).
    #[cfg(test)]
    pub identity: Option<DeviceIdentity>,
    /// Tests: the identity of the device of an event node (`event2`),
    /// before [`identity`](Self::identity).
    #[cfg(test)]
    pub identities: Vec<(String, DeviceIdentity)>,
}

impl MainFiles {
    pub(crate) fn new(roots: Roots) -> Self {
        Self {
            roots,
            #[cfg(test)]
            identity: None,
            #[cfg(test)]
            identities: Vec::new(),
        }
    }

    /// Main's root directory (`device.bin`: blocking).
    pub(crate) fn main_root(&self) -> PathBuf {
        system::main_root_dir(&self.roots)
    }

    /// The identity of the device at `event`.
    fn identity(&self, event: &Path) -> io::Result<DeviceIdentity> {
        #[cfg(test)]
        {
            let node = event.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if let Some((_, identity)) = self.identities.iter().find(|(n, _)| n == node) {
                return Ok(identity.clone());
            }
            if let Some(identity) = &self.identity {
                return Ok(identity.clone());
            }
        }
        DeviceIdentity::read(event, &self.roots.proc_dir.join("bus/input/devices"))
    }

    /// What the screen shows (blocking: the background thread): the status
    /// of the connected pads (`events`), with `es_input` the pads of
    /// `es_input.cfg` whose GUID is not in `connected` (`deviceGUID`s), and
    /// with `keyboards` the connected keyboards. Main's root and INI are
    /// read once, only when a device can be described; the mapping
    /// directories are listed once for every device.
    pub(crate) fn survey(
        &self,
        events: &[Option<PathBuf>],
        es_input: Option<(&Path, &[String])>,
        keyboards: bool,
    ) -> Survey {
        let offline: Vec<(String, String)> = es_input.map_or_else(Vec::new, |(path, connected)| {
            es_joysticks(path)
                .into_iter()
                .filter(|(_, guid)| {
                    !connected
                        .iter()
                        .any(|c| input_manager::guid_eq_ignoring_crc(c, guid))
                })
                .collect()
        });
        let found_keyboards = if keyboards {
            std::fs::read(self.roots.proc_dir.join("bus/input/devices"))
                .map(|text| proc_keyboards(&text))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut survey = Survey {
            pads: vec![PadStatus::default(); events.len()],
            ..Survey::default()
        };
        if events.iter().all(Option::is_none) && offline.is_empty() && found_keyboards.is_empty() {
            if keyboards {
                // remaps of keyboards not plugged in: Main's root only
                let files = MapFiles::new(&self.main_root());
                survey.keyboards = offline_keyboards(&files, &[]);
            }
            return survey;
        }
        let lookup = MainLookup::read(&self.roots);

        // every id, then one listing for all of them
        let mut ids: Vec<String> = Vec::new();
        let mut pad_ids = Vec::with_capacity(events.len());
        for event in events {
            pad_ids.push(event.as_ref().map(|event| {
                self.identity(event)
                    .map(|identity| lookup.mapping_id(&identity))
                    .map_err(|e| e.to_string())
            }));
        }
        for id in pad_ids.iter().flatten().flatten() {
            ids.push(id.clone());
        }
        let offline_ids: Vec<_> = offline
            .iter()
            .map(|(_, guid)| offline_id_from_guid(guid, &lookup.unique))
            .collect();
        for id in offline_ids.iter().flatten() {
            ids.push(id.idstr.clone());
        }
        let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let (listed, list_error) = match lookup.files.devices_files(&id_refs) {
            Ok(l) => (l, None),
            Err(e) => (vec![Vec::new(); ids.len()], Some(e.to_string())),
        };
        let mut listed = listed.into_iter();
        let mut status_of = |id: String| PadStatus {
            id: Some(id),
            files: listed.next().unwrap_or_default(),
            error: list_error.clone(),
        };

        for (slot, id) in survey.pads.iter_mut().zip(pad_ids) {
            *slot = match id {
                None => PadStatus::default(),
                Some(Err(e)) => PadStatus {
                    error: Some(e),
                    ..PadStatus::default()
                },
                Some(Ok(id)) => status_of(id),
            };
        }
        for ((name, guid), id) in offline.into_iter().zip(offline_ids) {
            // a GUID without vendor and product names no file
            let Some(id) = id else { continue };
            survey.offline.push(OfflinePad {
                name,
                guid,
                needs_device: id.needs_device,
                status: status_of(id.idstr),
            });
        }
        for kb in found_keyboards {
            let event = self.roots.map(&format!("/dev/input/{}", kb.event));
            let keyboard = match self.identity(&event) {
                Ok(identity) => {
                    let id = lookup.mapping_id(&identity);
                    let (remap, error) = match lookup.files.load_kbd_remap(&id) {
                        Ok(r) => (r.unwrap_or_default(), None),
                        Err(e) => (KbdRemap::default(), Some(e.to_string())),
                    };
                    Keyboard {
                        name: kb.name,
                        id: Some(id),
                        remap,
                        files: Some(lookup.files.clone()),
                        error,
                        connected: true,
                    }
                }
                Err(e) => Keyboard {
                    name: kb.name,
                    id: None,
                    remap: KbdRemap::default(),
                    files: None,
                    error: Some(e.to_string()),
                    connected: true,
                },
            };
            survey.keyboards.push(keyboard);
        }
        if keyboards {
            let connected: Vec<String> = survey
                .keyboards
                .iter()
                .filter_map(|k| k.id.clone())
                .collect();
            let more = offline_keyboards(&lookup.files, &connected);
            survey.keyboards.extend(more);
        }
        survey
    }
}

/// The keyboards with a remap file in `files` whose id is not in
/// `connected`, with their remap (one listing of `config/`, one 256-byte
/// read each).
fn offline_keyboards(files: &MapFiles, connected: &[String]) -> Vec<Keyboard> {
    let ids = match files.kbd_remap_ids() {
        Ok(ids) => ids,
        Err(e) => {
            log::warn!("MiSTer: cannot list the keyboard remaps: {e}");
            return Vec::new();
        }
    };
    ids.into_iter()
        .filter(|id| !connected.contains(id))
        .map(|id| {
            let (remap, error) = match files.load_kbd_remap(&id) {
                Ok(r) => (r.unwrap_or_default(), None),
                Err(e) => (KbdRemap::default(), Some(e.to_string())),
            };
            Keyboard {
                name: String::new(),
                id: Some(id),
                remap,
                files: Some(files.clone()),
                error,
                connected: false,
            }
        })
        .collect()
}

/// The connected joysticks (the input manager's open devices).
pub(crate) fn connected_pads() -> Vec<Pad> {
    input_manager::joystick_ids()
        .into_iter()
        .filter_map(|id| {
            Some(Pad {
                event: input_manager::joystick_device(id),
                config: input_manager::get_input_config_by_device(id)?,
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// The menus
// ---------------------------------------------------------------------------

/// What the controller menus use.
pub(crate) struct Backend {
    /// Lists the connected pads (UI thread).
    pub pads: Box<dyn Fn() -> Vec<Pad>>,
    pub files: MainFiles,
    /// Opens BLUETOOTH.
    pub open_bluetooth: Rc<dyn Fn()>,
    /// `es_input.cfg`, for the pads not plugged in (`None`: not listed).
    pub es_input: Option<PathBuf>,
    /// Whether the keyboards are listed.
    pub keyboards: bool,
}

impl Backend {
    /// The live system.
    pub(crate) fn system() -> Self {
        Self {
            pads: Box::new(connected_pads),
            files: MainFiles::new(Roots::system()),
            open_bluetooth: Rc::new(super::bluetooth::open),
            es_input: Some(PathBuf::from(input_manager::get_config_path())),
            keyboards: true,
        }
    }
}

/// The state shared by the controller menus.
pub(crate) struct Ctx {
    backend: Backend,
    pads: RefCell<Vec<(Pad, PadStatus)>>,
    offline: RefCell<Vec<OfflinePad>>,
    keyboards: RefCell<Vec<Keyboard>>,
    /// The pads changed (defined, reset): read them again.
    stale: Cell<bool>,
    generation: Cell<u64>,
}

impl Ctx {
    /// Reads the pads and their status in the background, then runs
    /// `done`.
    fn load(self: &Rc<Self>, done: impl FnOnce() + 'static) {
        self.stale.set(false);
        let pads = (self.backend.pads)();
        let events: Vec<Option<PathBuf>> = pads
            .iter()
            .map(|p| p.event.as_ref().map(|(path, _)| path.clone()))
            .collect();
        let connected: Vec<String> = pads
            .iter()
            .map(|p| p.config.get_device_guid_string().to_owned())
            .collect();
        let es_input = self.backend.es_input.clone();
        let keyboards = self.backend.keyboards;
        let files = self.backend.files.clone();
        let ctx = self.clone();
        push(GuiLoading::new(
            tr("PLEASE WAIT"),
            move |_| {
                let es_input = es_input.as_deref().map(|p| (p, connected.as_slice()));
                files.survey(&events, es_input, keyboards)
            },
            Some(Box::new(move |survey: Survey| {
                *ctx.pads.borrow_mut() = pads.into_iter().zip(survey.pads).collect();
                *ctx.offline.borrow_mut() = survey.offline;
                *ctx.keyboards.borrow_mut() = survey.keyboards;
                ctx.generation.set(ctx.generation.get() + 1);
                done();
            })),
        ));
    }
}

/// Pushes a GUI.
fn push(gui: impl GuiComponent) {
    window::push_gui(gui_component::make(gui));
}

/// The SYSTEM SETTINGS entry: opens CONTROLLERS on the live system.
pub fn open() {
    open_with(Backend::system());
}

/// Opens CONTROLLERS on `backend` once the pads are read.
pub(crate) fn open_with(backend: Backend) {
    let ctx = Rc::new(Ctx {
        backend,
        pads: RefCell::new(Vec::new()),
        offline: RefCell::new(Vec::new()),
        keyboards: RefCell::new(Vec::new()),
        stale: Cell::new(false),
        generation: Cell::new(0),
    });
    let c = ctx.clone();
    ctx.load(move || {
        push(LiveMenu::new(
            tr("CONTROLLERS"),
            ControllersScreen { ctx: c, seen: 0 },
        ));
    });
}

/// CONTROLLERS.
pub(crate) struct ControllersScreen {
    ctx: Rc<Ctx>,
    seen: u64,
}

impl Screen for ControllersScreen {
    fn poll(&mut self) -> Poll {
        if self.ctx.stale.get() {
            self.ctx.load(|| {});
        }
        let now = self.ctx.generation.get();
        if now == self.seen {
            return Poll::Same;
        }
        self.seen = now;
        Poll::Rebuild
    }

    fn build(&mut self, b: &mut Builder) {
        b.group(tr("CONTROLLERS"));
        let pads = self.ctx.pads.borrow().clone();
        if pads.is_empty() {
            b.entry("none", tr("NO CONTROLLERS DETECTED"), false, None);
        }
        for (i, (pad, status)) in pads.into_iter().enumerate() {
            let label = if pad.config.is_configured() {
                status.label()
            } else {
                tr("NOT CONFIGURED")
            };
            let name = pad.config.get_device_name().to_owned();
            let ctx = self.ctx.clone();
            let device = pad.event.as_ref().map(|(_, caps)| remap::PadDevice {
                config: pad.config.clone(),
                caps: caps.clone(),
            });
            let view = PadView {
                name: name.clone(),
                config: Some(pad.config.clone()),
                device,
                status,
                needs_device: false,
            };
            b.named(
                &format!("pad:{i}:{}", pad.config.get_device_guid_string()),
                &name,
                label,
                Some(Rc::new(move || open_pad(&ctx, &view))),
            );
        }

        let offline = self.ctx.offline.borrow().clone();
        if !offline.is_empty() {
            b.group(tr("NOT CONNECTED"));
        }
        for (i, pad) in offline.into_iter().enumerate() {
            let label = if pad.needs_device {
                tr("UNKNOWN")
            } else {
                pad.status.label()
            };
            let ctx = self.ctx.clone();
            let key = format!("offline:{i}:{}", pad.guid);
            let view = PadView {
                name: pad.name.clone(),
                config: None,
                device: None,
                status: pad.status,
                needs_device: pad.needs_device,
            };
            b.named(
                &key,
                &pad.name,
                label,
                Some(Rc::new(move || open_pad(&ctx, &view))),
            );
        }

        let keyboards = self.ctx.keyboards.borrow().clone();
        if !keyboards.is_empty() {
            b.group(tr("KEYBOARDS"));
        }
        for (i, kb) in keyboards.into_iter().enumerate() {
            let ctx = self.ctx.clone();
            let (name, label) = (kb.shown_name(), kb.label());
            // an unreadable remap is not edited (saving would replace it)
            let editable = kb.id.is_some() && kb.files.is_some() && kb.error.is_none();
            let func: Option<Rc<dyn Fn()>> =
                editable.then(|| Rc::new(move || open_keyboard(&ctx, &kb)) as Rc<dyn Fn()>);
            b.named(&format!("keyboard:{i}"), &name, &label, func);
        }

        b.group(tr("BLUETOOTH"));
        let open_bluetooth = self.ctx.backend.open_bluetooth.clone();
        b.entry(
            "bluetooth",
            tr("BLUETOOTH SETTINGS"),
            true,
            Some(open_bluetooth),
        );
    }
}

/// What a pad's menu shows: a connected pad, or one of `es_input.cfg`
/// that is not plugged in (no configuration to define).
#[derive(Clone)]
struct PadView {
    name: String,
    config: Option<Rc<InputConfig>>,
    /// The connected pad's capabilities (BUTTON/KEY REMAP captures from
    /// it).
    device: Option<remap::PadDevice>,
    status: PadStatus,
    needs_device: bool,
}

/// A pad's menu.
fn open_pad(ctx: &Rc<Ctx>, pad: &PadView) {
    let name = pad.name.clone();
    let status = &pad.status;
    let mut s = GuiSettings::new(&name);
    let gui = GuiComponent::id(&s);

    let configured = pad.config.as_ref().is_none_or(|c| c.is_configured());
    s.add_with_label(
        tr("MISTERSTATION CONFIGURATION"),
        live::value_text(if configured {
            tr("CONFIGURED")
        } else {
            tr("NOT CONFIGURED")
        }),
    );
    if pad.config.is_none() {
        s.add_with_label(tr("CONTROLLER"), live::value_text(tr("NOT CONNECTED")));
    }
    if pad.needs_device {
        // Main names its files from the device (its special ids,
        // controller_unique_mapping)
        s.add_with_label(tr("MISTER MAPPING"), live::value_text(tr("UNKNOWN")));
        s.add_entry(
            tr("CONNECT THE CONTROLLER TO SEE ITS MISTER FILES"),
            false,
            None,
            false,
            false,
        );
        push(s);
        return;
    }
    add_mister_mapping(&mut s, ctx, pad, gui);

    if let Some(config) = &pad.config {
        let (c, config) = (ctx.clone(), config.clone());
        s.add_entry(
            tr("DEFINE BUTTONS"),
            true,
            Some(Rc::new(move || {
                let c = c.clone();
                window::remove_gui(gui);
                push(GuiInputConfig::new(
                    config.clone(),
                    true,
                    Some(Rc::new(move || c.stale.set(true))),
                ));
            })),
            false,
            false,
        );
    }

    if !status.files.is_empty() {
        let c = ctx.clone();
        let files: Vec<PathBuf> = status.files.iter().map(|f| f.path.clone()).collect();
        let count = files.len();
        s.add_entry(
            tr("RESET MISTER MAPPINGS"),
            false,
            Some(Rc::new(move || {
                let (c, files) = (c.clone(), files.clone());
                live::confirm(
                    &locale::fmt(
                        locale::ngettext_above_one(
                            "DELETE THE {} MISTER MAPPING FILE OF '{}'?\n\
                             MAIN_MISTER WILL USE ITS DEFAULT MAPPING.",
                            "DELETE THE {} MISTER MAPPING FILES OF '{}'?\n\
                             MAIN_MISTER WILL USE ITS DEFAULT MAPPING.",
                            count as u64,
                        ),
                        &[&count, &name],
                    ),
                    move || reset_pad(&c, gui, files.clone()),
                );
            })),
            false,
            false,
        );
    }
    push(s);
}

/// A pad's MISTER MAPPING, then, for a MiSTer input device, the entries
/// of its Main_MiSTer files.
fn add_mister_mapping(s: &mut GuiSettings, ctx: &Rc<Ctx>, pad: &PadView, gui: ComponentId) {
    let status = &pad.status;
    let mapping = match (&status.id, &status.error) {
        (None, Some(_)) => tr("UNREADABLE"),
        (None, None) => tr("NOT A MISTER INPUT DEVICE"),
        (Some(_), _) if status.defined() => tr("DEFINED"),
        (Some(_), _) => tr("MAIN'S DEFAULT"),
    };
    s.add_with_label(tr("MISTER MAPPING"), live::value_text(mapping));
    let Some(id) = &status.id else { return };
    let count = live::value_text(&status.core_maps().to_string());
    let cores = status.cores();
    let func: Option<Rc<dyn Fn()>> = (!cores.is_empty()).then(|| {
        let (c, name, id) = (ctx.clone(), pad.name.clone(), id.clone());
        Rc::new(move || open_core_maps(&c, gui, &name, &id, &cores)) as Rc<dyn Fn()>
    });
    s.add_with_description(tr("PER-CORE MAPPINGS"), "", Some(count), func, false, false);
    let c = ctx.clone();
    s.add_entry(
        tr("ARCADE GAME BUTTONS"),
        true,
        Some(Rc::new(move || pick_arcade_game(&c))),
        false,
        false,
    );
    let (c, pad_name, id, device) = (
        ctx.clone(),
        pad.name.clone(),
        id.clone(),
        pad.device.clone(),
    );
    s.add_entry(
        tr("BUTTON/KEY REMAP"),
        true,
        Some(Rc::new(move || {
            remap::open(&c, &pad_name, &id, device.clone());
        })),
        false,
        false,
    );
}

/// PER-CORE MAPPINGS of a pad: the cores with a mapping made in Main's
/// OSD. Deleting one makes Main derive that core's mapping from the pad's
/// mapping again (`map_joystick`), as Main's "Define joystick buttons" of
/// a core cleared with its reset key does (`delete_map`).
fn open_core_maps(ctx: &Rc<Ctx>, pad_gui: ComponentId, pad: &str, id: &str, cores: &[String]) {
    let mut s = GuiSettings::new(tr("PER-CORE MAPPINGS"));
    s.set_subtitle(pad);
    let gui = GuiComponent::id(&s);
    for core in cores {
        let (c, core, pad, id) = (ctx.clone(), core.clone(), pad.to_owned(), id.to_owned());
        s.add_entry(
            &core.clone(),
            false,
            Some(Rc::new(move || {
                let (c, core, id) = (c.clone(), core.clone(), id.clone());
                live::confirm(
                    &locale::fmt(
                        tr("DELETE THE {} MAPPING OF '{}'?\n\
                            THE CORE WILL FOLLOW THE MISTER MAPPING AGAIN."),
                        &[&core, &pad],
                    ),
                    move || {
                        let toast = locale::fmt(tr("{} MAPPING DELETED"), &[&core]);
                        let job = delete_core_maps(&c, &id, vec![core.clone()]);
                        delete_and_reload(&c, &[gui, pad_gui], job, toast);
                    },
                );
            })),
            false,
            false,
        );
    }
    let count = cores.len();
    let (c, pad, id, cores) = (ctx.clone(), pad.to_owned(), id.to_owned(), cores.to_vec());
    s.add_entry(
        tr("DELETE ALL PER-CORE MAPPINGS"),
        false,
        Some(Rc::new(move || {
            let (c, id, cores) = (c.clone(), id.clone(), cores.clone());
            live::confirm(
                &locale::fmt(
                    locale::ngettext(
                        "DELETE THE MAPPING OF {} CORE FOR '{}'?",
                        "DELETE THE MAPPINGS OF {} CORES FOR '{}'?",
                        count as u64,
                    ),
                    &[&count, &pad],
                ),
                move || {
                    let toast = tr("PER-CORE MAPPINGS DELETED").to_owned();
                    let job = delete_core_maps(&c, &id, cores.clone());
                    delete_and_reload(&c, &[gui, pad_gui], job, toast);
                },
            );
        })),
        false,
        false,
    );
    push(s);
}

/// ARCADE GAME BUTTONS: an `.mra` of `_Arcade`, then its buttons.
fn pick_arcade_game(ctx: &Rc<Ctx>) {
    let files = ctx.backend.files.clone();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || arcade_games(&files.main_root()),
        |games| {
            if games.is_empty() {
                live::message(tr("NO ARCADE GAME FOUND IN _ARCADE"));
                return;
            }
            let choices = games
                .iter()
                .map(|p| {
                    let stem = p
                        .file_stem()
                        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                    (stem, p.to_string_lossy().into_owned())
                })
                .collect();
            system_screen::pick(tr("ARCADE GAME BUTTONS"), choices, "", |mra| {
                let path = PathBuf::from(&mra);
                system_screen::busy(
                    tr(system_screen::LOADING),
                    move || mra_buttons(&path).map(|b| arcade_button_sources(&b)),
                    move |sources| show_arcade_buttons(&mra, sources),
                );
            });
        },
    );
}

/// The buttons of an arcade game and the pad's buttons they follow.
fn show_arcade_buttons(mra: &str, sources: Option<Vec<(String, Option<&'static str>)>>) {
    let name = Path::new(mra)
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let Some(sources) = sources.filter(|s| !s.is_empty()) else {
        live::message(&locale::fmt(
            tr("'{}' NAMES NO BUTTONS: ITS CORE'S OWN NAMES APPLY."),
            &[&name],
        ));
        return;
    };
    let mut s = GuiSettings::new(tr("ARCADE GAME BUTTONS"));
    s.set_subtitle(&name);
    for (button, source) in sources {
        let value = source.map_or_else(|| tr("NOT MAPPED"), |b| b);
        s.add_with_label(&to_upper(&button), live::value_text(value));
    }
    push(s);
}

/// A deletion run on the busy popup's thread: the number of files
/// deleted.
type DeleteJob = Box<dyn FnOnce() -> io::Result<usize> + Send>;

/// Deletes the per-core mappings of device `id` for `cores`, as Main's
/// `delete_map(get_map_name(dev, 0))` does for each (both locations; the
/// alternative mode's name too).
fn delete_core_maps(ctx: &Rc<Ctx>, id: &str, cores: Vec<String>) -> DeleteJob {
    let (main, id) = (ctx.backend.files.clone(), id.to_owned());
    Box::new(move || {
        let files = MapFiles::new(&main.main_root());
        let mut n = 0;
        for core in &cores {
            for modded in [false, true] {
                if files.delete_map(&MapFiles::core_map_name(core, &id, modded))? {
                    log::info!("Deleted Main_MiSTer's {core} mapping of {id}");
                    n += 1;
                }
            }
        }
        Ok(n)
    })
}

/// Runs `job` behind the busy popup, closing `guis` first, then shows
/// `toast` and reads the pads again.
fn delete_and_reload(ctx: &Rc<Ctx>, guis: &[ComponentId], job: DeleteJob, toast: String) {
    let c = ctx.clone();
    for gui in guis {
        window::remove_gui(*gui);
    }
    push(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| job().map_err(|e| e.to_string()),
        Some(Box::new(move |result: Result<usize, String>| {
            match result {
                Ok(_) => live::toast(&toast),
                Err(e) => live::message_fmt(tr("THE MAPPINGS COULD NOT BE DELETED:\n{}"), &e),
            }
            c.stale.set(true);
        })),
    ));
}

/// RESET MISTER MAPPINGS confirmed.
fn reset_pad(ctx: &Rc<Ctx>, gui: ComponentId, files: Vec<PathBuf>) {
    let toast = tr("MISTER MAPPINGS RESET").to_owned();
    delete_and_reload(ctx, &[gui], Box::new(move || delete_files(&files)), toast);
}

// ---------------------------------------------------------------------------
// KEYBOARD REMAP
// ---------------------------------------------------------------------------

/// The name of an evdev key code (SDL's name of its scancode, as on the
/// keyboard), `0x3A` for a code without one.
pub(crate) fn key_name(code: u8) -> String {
    let name = get_scancode_name(scancode_from_linux(u32::from(code)));
    if name.is_empty() {
        format!("0x{code:02X}")
    } else {
        to_upper(name)
    }
}

/// The keys a remap can use: every code below 256 with a name, but
/// `except`.
fn key_choices(except: Option<u8>) -> Vec<(String, String)> {
    (1..=255u8)
        .filter(|&c| Some(c) != except)
        .filter(|&c| !get_scancode_name(scancode_from_linux(u32::from(c))).is_empty())
        .map(|c| (key_name(c), c.to_string()))
        .collect()
}

/// The edits of an open KEYBOARD REMAP.
struct KbdEdit {
    /// What the file holds.
    saved: KbdRemap,
    remap: KbdRemap,
}

type KbdScreen = Loaded<KbdRemap>;

/// KEYBOARD REMAP for a connected keyboard.
fn open_keyboard(ctx: &Rc<Ctx>, kb: &Keyboard) {
    let (Some(id), Some(files)) = (kb.id.clone(), kb.files.clone()) else {
        return;
    };
    let edit = Rc::new(RefCell::new(KbdEdit {
        saved: kb.remap,
        remap: kb.remap,
    }));
    let (c, name) = (ctx.clone(), kb.shown_name());
    let initial = kb.remap;
    Loaded::open_with(
        tr("KEYBOARD REMAP"),
        kb.remap,
        move || initial,
        move |s, remap, screen| {
            build_keyboard(s, &c, &edit, &files, &id, &name, remap, screen);
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn build_keyboard(
    s: &mut GuiSettings,
    ctx: &Rc<Ctx>,
    edit: &Rc<RefCell<KbdEdit>>,
    files: &MapFiles,
    id: &str,
    name: &str,
    remap: KbdRemap,
    screen: &KbdScreen,
) {
    s.set_subtitle(name);
    s.add_group(tr("REMAPPED KEYS"));
    if remap.is_empty() {
        s.add_entry(tr("NO KEY REMAPPED"), false, None, false, false);
    }
    for (from, to) in remap.remapped() {
        let (edit, screen) = (edit.clone(), screen.clone());
        system_screen::add_action(s, &key_name(from), "", &key_name(to), move || {
            pick_target(&edit, &screen, from, to);
        });
    }

    s.add_group(tr("ACTIONS"));
    {
        let (edit, screen) = (edit.clone(), screen.clone());
        system_screen::add_action(s, tr("REMAP A KEY"), "", "", move || {
            let (edit, screen) = (edit.clone(), screen.clone());
            system_screen::pick(tr("KEY TO CHANGE"), key_choices(None), "", move |from| {
                let Ok(from) = from.parse::<u8>() else { return };
                let to = edit.borrow().remap.0[usize::from(from)];
                pick_target(&edit, &screen, from, to);
            });
        });
    }
    if !remap.is_empty() {
        let (edit, screen, name) = (edit.clone(), screen.clone(), name.to_owned());
        system_screen::add_action(s, tr("CLEAR ALL REMAPS"), "", "", move || {
            let (edit, screen) = (edit.clone(), screen.clone());
            live::confirm(
                &locale::fmt(tr("CLEAR EVERY KEY REMAP OF '{}'?"), &[&name]),
                move || {
                    edit.borrow_mut().remap = KbdRemap::default();
                    screen.show(KbdRemap::default());
                },
            );
        });
    }

    // closing the menu writes the remap (Main's "Finish"), or removes the
    // file when nothing is remapped (Main's "Clear")
    let (ctx, edit, files, id) = (ctx.clone(), edit.clone(), files.clone(), id.to_owned());
    s.add_save_func(move || {
        let (saved, remap) = {
            let e = edit.borrow();
            (e.saved, e.remap)
        };
        if saved == remap {
            return;
        }
        edit.borrow_mut().saved = remap;
        let (files, id, ctx) = (files.clone(), id.clone(), ctx.clone());
        system_screen::busy(
            tr("SAVING..."),
            move || {
                if remap.is_empty() {
                    files.delete_kbd_remap(&id).map(|_| ())
                } else {
                    files.save_kbd_remap(&id, &remap).map(|_| ())
                }
                .map_err(|e| e.to_string())
            },
            move |r| {
                if let Err(e) = r {
                    live::message_fmt(tr("THE KEYBOARD REMAP COULD NOT BE SAVED:\n{}"), &e);
                }
                ctx.stale.set(true);
            },
        );
    });
}

/// What key `from` types: NOT REMAPPED, or another key.
fn pick_target(edit: &Rc<RefCell<KbdEdit>>, screen: &KbdScreen, from: u8, current: u8) {
    let mut choices = vec![(tr("NOT REMAPPED").to_owned(), "0".to_owned())];
    choices.extend(key_choices(Some(from)));
    let title = locale::fmt(tr("{} TYPES"), &[&key_name(from)]);
    let (edit, screen) = (edit.clone(), screen.clone());
    system_screen::pick(&title, choices, &current.to_string(), move |to| {
        let Ok(to) = to.parse::<u8>() else { return };
        let remap = {
            let mut e = edit.borrow_mut();
            e.remap.0[usize::from(from)] = to;
            e.remap
        };
        screen.show(remap);
    });
}

mod remap;

#[cfg(test)]
mod tests;
