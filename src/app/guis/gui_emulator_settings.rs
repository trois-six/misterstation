//! Batocera's EMULATOR SETTINGS (feature E2): the systems offering a
//! choice of emulators or cores, and for each its emulator and core
//! (`GuiMenu::openEmulatorSettings`, `openSystemEmulatorSettings`),
//! re-implemented from Batocera's behavior with ES's menu look.
//!
//! The choice is stored as `<system>.emulator` and `<system>.core` in the
//! system configuration store (`core::system_conf`, kept in
//! `es_settings.cfg`), what `SystemData::get_emulator` / `get_core` read
//! (Batocera wrote this menu's choice to `es_settings.cfg` and its options
//! menu's to `batocera.conf`: both are the same store here). AUTO removes
//! the key. The game-level choice (D9) is in the game's options menu
//! ([`gui_system_options`](super::gui_system_options)).
//!
//! In MiSTer mode (the system has a `<mister>` launch and runs on a
//! MiSTer), there is no emulator to choose: a single CORE list offers the
//! cores of the system's `<emulators>`, which go into the MGL file.
//!
//! The core list follows the emulator selected: Batocera refreshes it from
//! the emulator list's change callback; ES's `OptionListComponent` has
//! none, so the menu checks the emulator after each input it handles and
//! when it comes back on top (the emulator popup closed), and then
//! rebuilds its rows. Nothing runs while the menu is idle.
//!
//! Cost: nothing until the menu opens; then one row per system with a
//! choice (one pass over the systems), and for a system two small lists.

use std::cell::RefCell;
use std::rc::Rc;

use super::gui_settings::GuiSettings;
use crate::app::mister;
use crate::app::system_data::{self, EmulatorData, SystemData, SystemDataRef};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::system_conf;
use crate::core::window;

/// `std::shared_ptr< OptionListComponent<std::string> >`.
type StringList = Rc<RefCell<OptionListComponent<String>>>;

/// Whether `system` is launched in MiSTer mode: a `<mister>` launch on a
/// MiSTer.
pub fn is_mister_mode(system: &SystemData) -> bool {
    system.get_mister_spec().is_some() && mister::framebuffer::is_mister()
}

/// The systems EMULATOR SETTINGS lists: game systems with more than one
/// emulator, or more than one core (Batocera's rule).
pub fn systems_with_choice() -> Vec<SystemDataRef> {
    system_data::system_vector()
        .into_iter()
        .filter(|s| !s.is_collection() && s.has_emulator_selection())
        .collect()
}

/// `GuiMenu::openEmulatorSettings()`: the EMULATOR SETTINGS menu.
pub fn open_emulator_settings() {
    window::push_gui(gui_component::make(build_emulator_settings(
        &systems_with_choice(),
    )));
}

/// The EMULATOR SETTINGS menu for `systems`: one entry per system.
pub(crate) fn build_emulator_settings(systems: &[SystemDataRef]) -> GuiSettings {
    let mut configuration = GuiSettings::new(tr("EMULATOR SETTINGS"));

    // For each activated system
    for system in systems {
        let target = system.clone();
        configuration.add_entry(
            system.get_full_name(),
            true,
            Some(Rc::new(move || open_system_emulator_settings(&target))),
            false,
            false,
        );
    }

    configuration
}

/// `GuiMenu::openSystemEmulatorSettings(system)`.
pub fn open_system_emulator_settings(system: &SystemDataRef) {
    let mister_mode = is_mister_mode(system);
    window::push_gui(gui_component::make(GuiSystemEmulatorSettings::new(
        system,
        mister_mode,
    )));
}

/// The rows of a system's menu.
struct Rows {
    /// EMULATOR (`None` in MiSTer mode).
    emulator: Option<StringList>,
    /// CORE: core names, or `emulator/core` in MiSTer mode.
    core: StringList,
}

/// A system's EMULATOR and CORE menu.
pub struct GuiSystemEmulatorSettings {
    settings: GuiSettings,
    system: SystemDataRef,
    mister_mode: bool,
    rows: Rc<RefCell<Rows>>,
    /// The emulator the core list was built for.
    shown_emulator: String,
}

impl GuiSystemEmulatorSettings {
    /// The menu of `system`; `mister_mode` offers the cores only.
    pub fn new(system: &SystemDataRef, mister_mode: bool) -> Self {
        let mut settings = GuiSettings::new(system.get_full_name());

        let current_emul = system.get_emulator(false);
        let rows = Rc::new(RefCell::new(build_rows(
            &mut settings,
            system,
            mister_mode,
            &current_emul,
        )));

        {
            let system = system.clone();
            let rows = rows.clone();
            settings.add_save_func(move || save(&system, &rows.borrow()));
        }

        Self {
            settings,
            system: system.clone(),
            mister_mode,
            rows,
            shown_emulator: current_emul,
        }
    }

    /// The menu.
    #[cfg(test)]
    pub fn settings(&self) -> &GuiSettings {
        &self.settings
    }

    /// Batocera's emulator change callback: the core list of the emulator
    /// now selected.
    fn on_emulator_changed(&mut self) {
        let Some(emulator) = self.rows.borrow().emulator.clone() else {
            return;
        };
        let selected = emulator.borrow().get_selected();
        if selected == self.shown_emulator {
            return;
        }

        self.settings.clear();
        let rows = build_rows(
            &mut self.settings,
            &self.system,
            self.mister_mode,
            &selected,
        );
        *self.rows.borrow_mut() = rows;
        self.shown_emulator = selected;
    }
}

/// Adds AUTO, then the `(label, value)` choices, with `current` selected
/// (AUTO when it is not offered: `selectFirstItem`).
fn add_choices(list: &StringList, choices: &[(String, String)], current: &str) {
    let mut l = list.borrow_mut();
    let found = choices.iter().any(|(_, v)| v == current);
    l.add(tr("AUTO"), String::new(), !found);
    for (name, value) in choices {
        l.add(name, value.clone(), found && value == current);
    }
}

/// Builds the rows, with `emulator` selected (`""`: AUTO).
fn build_rows(
    settings: &mut GuiSettings,
    system: &SystemData,
    mister_mode: bool,
    emulator: &str,
) -> Rows {
    let emulators = system.get_emulators();
    let current_core = system.get_core(false);

    if mister_mode {
        // MiSTer: the cores (Batocera's combined "emulator: core" list)
        let choices = emulators
            .iter()
            .flat_map(|e| {
                e.cores
                    .iter()
                    .map(move |c| (c.name.clone(), format!("{}/{}", e.name, c.name)))
            })
            .collect::<Vec<_>>();
        let current = format!("{}/{current_core}", system.get_emulator(false));
        let core = OptionListComponent::<String>::new(tr("CORE"), false);
        add_choices(&core, &choices, &current);
        settings.add_with_label(tr("CORE"), core.clone());
        return Rows {
            emulator: None,
            core,
        };
    }

    let emul_choice = OptionListComponent::<String>::new(tr("EMULATOR"), false);
    let choices: Vec<(String, String)> = emulators
        .iter()
        .map(|e| (e.name.clone(), e.name.clone()))
        .collect();
    add_choices(&emul_choice, &choices, emulator);
    settings.add_with_label(tr("EMULATOR"), emul_choice.clone());

    let core_choice = OptionListComponent::<String>::new(tr("CORE"), false);
    add_choices(
        &core_choice,
        &core_choices(emulators, emulator),
        &current_core,
    );
    settings.add_with_label(tr("CORE"), core_choice.clone());

    Rows {
        emulator: Some(emul_choice),
        core: core_choice,
    }
}

/// The cores of the emulator `emulator_name` (none for AUTO).
fn core_choices(emulators: &[EmulatorData], emulator_name: &str) -> Vec<(String, String)> {
    emulators
        .iter()
        .filter(|e| e.name == emulator_name)
        .flat_map(|e| e.cores.iter().map(|c| (c.name.clone(), c.name.clone())))
        .collect()
}

/// The save function: `<system>.emulator` and `<system>.core`.
fn save(system: &SystemData, rows: &Rows) {
    let name = system.get_name();
    let core = rows.core.borrow().get_selected();
    match &rows.emulator {
        Some(emulator) => {
            system_conf::set(
                &format!("{name}.emulator"),
                &emulator.borrow().get_selected(),
            );
            system_conf::set(&format!("{name}.core"), &core);
        }
        None => {
            let (emulator, core) = core.split_once('/').unwrap_or(("", ""));
            system_conf::set(&format!("{name}.emulator"), emulator);
            system_conf::set(&format!("{name}.core"), core);
        }
    }
}

impl GuiComponent for GuiSystemEmulatorSettings {
    fn base(&self) -> &GuiComponentBase {
        GuiComponent::base(&self.settings)
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        GuiComponent::base_mut(&mut self.settings)
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        let consumed = self.settings.input(config, input);
        self.on_emulator_changed();
        consumed
    }

    fn top_window(&mut self, is_top: bool) {
        self.settings.top_window(is_top);
        if is_top {
            self.on_emulator_changed();
        }
    }

    fn get_help_style(&mut self) -> HelpStyle {
        self.settings.get_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.settings.get_help_prompts()
    }
}

#[cfg(test)]
mod tests;
