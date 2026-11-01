//! SYSTEM SETTINGS > CONTROLLERS (not part of ES): the connected pads
//! with the state of their Main_MiSTer mapping (owner's decision:
//! controllers are configured in MiSTerStation, which writes Main's
//! mapping files; see `docs/porting/mister-system-input.md`). Batocera's
//! CONTROLLER SETTINGS layout, ES's menu look.
//!
//! * CONTROLLERS: each connected pad, with "DEFINED" when Main has a
//!   mapping file for it (else Main uses its `gamecontrollerdb` or built-in
//!   default), then BLUETOOTH SETTINGS.
//! * A pad's menu: its ES configuration and Main mapping state, DEFINE
//!   BUTTONS (ES's input configuration screen, which also writes Main's
//!   mapping when saved) and RESET MISTER MAPPINGS (deletes the device's
//!   mapping files, per-core ones included, after a confirmation).
//!
//! Nothing runs until the menu opens. Opening (and coming back after a
//! change) reads each pad's identity (one `open` and three `ioctl`s),
//! `/proc/bus/input/devices`, the INI Main uses and two directory listings
//! per pad, on the busy popup's background thread; no mapping file is
//! read.

use std::cell::{Cell, RefCell};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::live::{self, Builder, LiveMenu, Poll, Screen};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::input_map::identity::{DeviceIdentity, unique_mapping_values};
use crate::app::mister::system::input_map::{DeviceFile, DeviceFileKind, MapFiles};
use crate::app::mister::system::{self, Roots, ini};
use crate::core::backend::evdev::DeviceCaps;
use crate::core::gui_component::{self, GuiComponent};
use crate::core::guis::gui_input_config::GuiInputConfig;
use crate::core::input_config::InputConfig;
use crate::core::input_manager;
use crate::core::window;

// ---------------------------------------------------------------------------
// Main_MiSTer's files
// ---------------------------------------------------------------------------

/// The INI Main reads (`MiSTer.ini`, or the alternative selected in its
/// OSD), parsed in the menu core's context; `None` when it cannot be
/// found.
pub(crate) fn main_ini(roots: &Roots) -> Option<ini::Config> {
    let root = system::main_root_dir(roots);
    let alt = ini::read_altcfg(&roots.map("/dev/mem")).unwrap_or(0);
    let path = if alt == 0 {
        root.join(ini::INI_NAME)
    } else {
        ini::AltInis::scan(&root).ok()?.path(&root, alt)?
    };
    if !path.is_file() {
        return None;
    }
    Some(ini::parse_file(&path, &ini::ParseContext::menu(None)).config)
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

    /// The state shown in the list.
    pub(crate) fn label(&self) -> &'static str {
        if self.id.is_none() {
            "UNKNOWN"
        } else if self.defined() {
            "DEFINED"
        } else {
            "NOT DEFINED"
        }
    }
}

/// Main_MiSTer's mapping files, as seen from the controller menu.
#[derive(Debug, Clone)]
pub(crate) struct MainFiles {
    roots: Roots,
    /// Tests: the identity of every device (no event node to query).
    #[cfg(test)]
    pub identity: Option<DeviceIdentity>,
}

impl MainFiles {
    pub(crate) fn new(roots: Roots) -> Self {
        Self {
            roots,
            #[cfg(test)]
            identity: None,
        }
    }

    /// The identity of the device at `event`.
    fn identity(&self, event: &Path) -> io::Result<DeviceIdentity> {
        #[cfg(test)]
        if let Some(identity) = &self.identity {
            let _ = event;
            return Ok(identity.clone());
        }
        DeviceIdentity::read(event, &self.roots.proc_dir.join("bus/input/devices"))
    }

    /// The status of each device (blocking: the background thread).
    pub(crate) fn statuses(&self, events: &[Option<PathBuf>]) -> Vec<PadStatus> {
        let root = system::main_root_dir(&self.roots);
        let files = MapFiles::new(&root);
        let unique = if events.iter().any(Option::is_some) {
            main_ini(&self.roots)
                .map(|c| unique_mapping_values(&c))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        events
            .iter()
            .map(|event| {
                let Some(event) = event else {
                    return PadStatus::default();
                };
                let id = match self.identity(event) {
                    Ok(identity) => identity.mapping_id(&unique),
                    Err(e) => {
                        return PadStatus {
                            error: Some(e.to_string()),
                            ..PadStatus::default()
                        };
                    }
                };
                match files.device_files(&id) {
                    Ok(list) => PadStatus {
                        id: Some(id),
                        files: list,
                        error: None,
                    },
                    Err(e) => PadStatus {
                        id: Some(id),
                        files: Vec::new(),
                        error: Some(e.to_string()),
                    },
                }
            })
            .collect()
    }

    /// Deletes `files`; the number deleted (blocking: the background
    /// thread).
    pub(crate) fn delete(files: &[PathBuf]) -> io::Result<usize> {
        let mut n = 0;
        for f in files {
            match std::fs::remove_file(f) {
                Ok(()) => {
                    log::info!("Deleted Main_MiSTer's mapping {}", f.display());
                    n += 1;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(n)
    }
}

/// The connected joysticks (the input manager's open devices).
///
/// The input manager has no list of its joysticks' ids: they are SDL
/// instance ids, given in increasing order from 0, so the ids are tried in
/// order until every joystick is found (a few map lookups; bounded).
pub(crate) fn connected_pads() -> Vec<Pad> {
    const MAX_ID: i32 = 4096;
    let count = input_manager::get_num_joysticks();
    let mut pads = Vec::new();
    let mut id = 0;
    while (pads.len() as i32) < count && id < MAX_ID {
        if input_manager::get_axis_count_by_device(id) >= 0 {
            if let Some(config) = input_manager::get_input_config_by_device(id) {
                pads.push(Pad {
                    event: input_manager::joystick_device(id),
                    config,
                });
            }
        }
        id += 1;
    }
    pads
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
}

impl Backend {
    /// The live system.
    pub(crate) fn system() -> Self {
        Self {
            pads: Box::new(connected_pads),
            files: MainFiles::new(Roots::system()),
            open_bluetooth: Rc::new(super::bluetooth::open),
        }
    }
}

/// The state shared by the controller menus.
pub(crate) struct Ctx {
    backend: Backend,
    pads: RefCell<Vec<(Pad, PadStatus)>>,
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
        let files = self.backend.files.clone();
        let ctx = self.clone();
        push(GuiLoading::new(
            "PLEASE WAIT",
            move |_| files.statuses(&events),
            Some(Box::new(move |statuses: Vec<PadStatus>| {
                *ctx.pads.borrow_mut() = pads.into_iter().zip(statuses).collect();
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
        stale: Cell::new(false),
        generation: Cell::new(0),
    });
    let c = ctx.clone();
    ctx.load(move || {
        push(LiveMenu::new(
            "CONTROLLERS",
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
        b.group("CONTROLLERS");
        let pads = self.ctx.pads.borrow().clone();
        if pads.is_empty() {
            b.entry("none", "NO CONTROLLERS DETECTED", false, None);
        }
        for (i, (pad, status)) in pads.into_iter().enumerate() {
            let label = if pad.config.is_configured() {
                status.label()
            } else {
                "NOT CONFIGURED"
            };
            let name = pad.config.get_device_name().to_owned();
            let ctx = self.ctx.clone();
            b.named(
                &format!("pad:{i}:{}", pad.config.get_device_guid_string()),
                &name,
                label,
                Some(Rc::new(move || open_pad(&ctx, &pad, &status))),
            );
        }

        b.group("BLUETOOTH");
        let open_bluetooth = self.ctx.backend.open_bluetooth.clone();
        b.entry(
            "bluetooth",
            "BLUETOOTH SETTINGS",
            true,
            Some(open_bluetooth),
        );
    }
}

/// A pad's menu.
fn open_pad(ctx: &Rc<Ctx>, pad: &Pad, status: &PadStatus) {
    let name = pad.config.get_device_name().to_owned();
    let mut s = GuiSettings::new(&name);
    let gui = GuiComponent::id(&s);

    s.add_with_label(
        "ES CONFIGURATION",
        live::value_text(if pad.config.is_configured() {
            "CONFIGURED"
        } else {
            "NOT CONFIGURED"
        }),
    );
    let mapping = match (&status.id, &status.error) {
        (None, Some(_)) => "UNREADABLE",
        (None, None) => "NOT A MISTER INPUT DEVICE",
        (Some(_), _) if status.defined() => "DEFINED",
        (Some(_), _) => "MAIN'S DEFAULT",
    };
    s.add_with_label("MISTER MAPPING", live::value_text(mapping));
    if status.id.is_some() {
        s.add_with_label(
            "PER-CORE MAPPINGS",
            live::value_text(&status.core_maps().to_string()),
        );
    }

    let (c, config) = (ctx.clone(), pad.config.clone());
    s.add_entry(
        "DEFINE BUTTONS",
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

    if !status.files.is_empty() {
        let c = ctx.clone();
        let files: Vec<PathBuf> = status.files.iter().map(|f| f.path.clone()).collect();
        let count = files.len();
        s.add_entry(
            "RESET MISTER MAPPINGS",
            false,
            Some(Rc::new(move || {
                let (c, files) = (c.clone(), files.clone());
                live::confirm(
                    &format!(
                        "DELETE THE {count} MISTER MAPPING FILE{} OF '{name}'?\nMAIN_MISTER WILL USE ITS DEFAULT MAPPING.",
                        if count > 1 { "S" } else { "" }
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

/// RESET MISTER MAPPINGS confirmed.
fn reset_pad(ctx: &Rc<Ctx>, gui: gui_component::ComponentId, files: Vec<PathBuf>) {
    let c = ctx.clone();
    window::remove_gui(gui);
    push(GuiLoading::new(
        "PLEASE WAIT",
        move |_| MainFiles::delete(&files).map_err(|e| e.to_string()),
        Some(Box::new(move |result: Result<usize, String>| {
            match result {
                Ok(_) => live::toast("MISTER MAPPINGS RESET"),
                Err(e) => live::message(&format!("THE MAPPINGS COULD NOT BE DELETED:\n{e}")),
            }
            c.stale.set(true);
        })),
    ));
}

#[cfg(test)]
mod tests;
