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
//! cores of the system's `<emulators>`, which go into the MGL file, and
//! CORE VERSION the builds of the system's core installed on the card
//! (`mister::core_variants`, Degauss's core versions: STANDARD,
//! RETROACHIEVEMENTS, UNSTABLE, DUAL SDRAM, Y/C, LLAPI, the system's
//! compatible cores), stored as `<system>.corevariant`; the menu then
//! starts with CORE PREFERENCE (STANDARD FIRST or RETROACHIEVEMENTS
//! FIRST: the build AUTO launches when both are installed), and lists the
//! systems whose core has builds to choose from. The game's own choice is
//! in its options menu.
//!
//! The core list follows the emulator selected: Batocera refreshes it from
//! the emulator list's change callback; ES's `OptionListComponent` has
//! none, so the menu checks the emulator after each input it handles and
//! when it comes back on top (the emulator popup closed), and then
//! rebuilds its rows. Nothing runs while the menu is idle.
//!
//! Cost: nothing until the menu opens; then one row per system with a
//! choice (one pass over the systems), and for a system two small lists.
//! In MiSTer mode, opening it lists the core folders once (about ten
//! folders for every system together, kept while unchanged).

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
/// emulator, or more than one core (Batocera's rule; in MiSTer mode
/// [`open_emulator_settings`] adds the systems with core builds).
#[cfg(test)]
pub fn systems_with_choice() -> Vec<SystemDataRef> {
    system_data::system_vector()
        .into_iter()
        .filter(|s| !s.is_collection() && s.has_emulator_selection())
        .collect()
}

/// Whether the system's games are launched on MiSTer cores that may have
/// other builds installed (`mister::core_variants`): known without
/// looking at the card.
pub fn may_have_core_variants(system: &SystemData) -> bool {
    !system.is_collection()
        && system
            .get_mister_spec()
            .is_some_and(mister::core_variants::applies_to)
        && mister::framebuffer::is_mister()
}

/// Whether the main menu shows EMULATOR SETTINGS: a system with a choice
/// of emulators or cores, or, in MiSTer mode, a system whose core may
/// have other builds (looked for when the menu opens).
#[must_use]
pub fn has_entries() -> bool {
    system_data::system_vector()
        .iter()
        .any(|s| (!s.is_collection() && s.has_emulator_selection()) || may_have_core_variants(s))
}

/// `GuiMenu::openEmulatorSettings()`: the EMULATOR SETTINGS menu. In
/// MiSTer mode the installed builds are looked for first (the core
/// folders listed once, kept while unchanged), and it lists the systems
/// with a choice of builds too, after CORE PREFERENCE.
pub fn open_emulator_settings() {
    let mister = mister::framebuffer::is_mister();
    let systems: Vec<SystemDataRef> = system_data::system_vector()
        .into_iter()
        .filter(|s| {
            !s.is_collection()
                && (s.has_emulator_selection()
                    // AUTO and two builds at least (or a choice missing)
                    || (may_have_core_variants(s)
                        && core_variant_choices(s, &system_core_variant(s)).len() > 2))
        })
        .collect();
    window::push_gui(gui_component::make(build_emulator_settings_with(
        &systems, mister,
    )));
}

/// CORE PREFERENCE (MiSTer mode): the build AUTO launches first.
pub(crate) fn add_core_preference(configuration: &mut GuiSettings) {
    use mister::core_variants::{PREFER_RETROACHIEVEMENTS, PREFER_STANDARD, PREFERENCE_SETTING};
    configuration.add_option_list(
        tr("CORE PREFERENCE"),
        tr("The core build AUTO launches when both are installed"),
        &[
            (tr("STANDARD FIRST"), PREFER_STANDARD),
            (tr("RETROACHIEVEMENTS FIRST"), PREFER_RETROACHIEVEMENTS),
        ],
        PREFERENCE_SETTING,
        true,
        None,
    );
}

/// The system's CORE VERSION (`<system>.corevariant`), `""` for AUTO.
pub(crate) fn system_core_variant(system: &SystemData) -> String {
    let value = system_conf::get(&format!(
        "{}.{}",
        system.get_name(),
        mister::core_variants::CHOICE_KEY
    ));
    if value == "auto" {
        String::new()
    } else {
        value
    }
}

/// The storage root the builds are looked for under.
fn storage_root() -> std::path::PathBuf {
    #[cfg(test)]
    if let Some(root) = TEST_ROOT.with(|r| r.borrow().clone()) {
        return root;
    }
    mister::cores::Storage::default().fat
}

#[cfg(test)]
thread_local! {
    static TEST_ROOT: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
}

/// Tests: the storage root of the menus (`None`: `/media/fat`).
#[cfg(test)]
pub(crate) fn set_storage_root_for_tests(root: Option<std::path::PathBuf>) {
    TEST_ROOT.with(|r| *r.borrow_mut() = root);
}

/// The name of a core build in the menus.
fn variant_label(system: &SystemData, id: &str, build: Option<u32>) -> String {
    use mister::core_variants as cv;
    let date = build.map_or_else(String::new, |b| {
        format!(" {}-{:02}-{:02}", b / 10_000, b / 100 % 100, b % 100)
    });
    match id {
        cv::STANDARD => tr("STANDARD").to_owned(),
        cv::RETROACHIEVEMENTS => tr("RETROACHIEVEMENTS").to_owned(),
        cv::UNSTABLE => format!("{}{date}", tr("UNSTABLE")),
        cv::DUAL_SDRAM => tr("DUAL SDRAM").to_owned(),
        cv::DUAL_SDRAM_UNSTABLE => format!("{}{date}", tr("DUAL SDRAM UNSTABLE")),
        cv::YC => "Y/C".to_owned(),
        cv::LLAPI => "LLAPI".to_owned(),
        _ => system
            .get_mister_spec()
            .and_then(|s| s.cores.iter().find(|c| c.rbf == id))
            .map_or_else(|| id.to_owned(), |c| c.label.to_uppercase()),
    }
}

/// The CORE VERSION choices of `system` (`(label, id)`; empty when its
/// games have none): AUTO, the installed builds, and `current` when it is
/// not installed (shown so, its launch failing until it is).
pub(crate) fn core_variant_choices(system: &SystemData, current: &str) -> Vec<(String, String)> {
    let Some(spec) = system.get_mister_spec() else {
        return Vec::new();
    };
    if !mister::core_variants::applies_to(spec) {
        return Vec::new();
    }
    let installed = mister::core_variants::installed(&storage_root(), spec);
    let mut choices = vec![(tr("AUTO").to_owned(), String::new())];
    choices.extend(
        installed
            .iter()
            .map(|v| (variant_label(system, &v.id, v.build), v.id.clone())),
    );
    if !current.is_empty() && current != "auto" && !installed.iter().any(|v| v.id == current) {
        choices.push((
            format!(
                "{} ({})",
                variant_label(system, current, None),
                tr("NOT INSTALLED")
            ),
            current.to_owned(),
        ));
    }
    choices
}

/// Adds CORE VERSION with `current` selected (MiSTer mode, a system whose
/// core has a build installed); `None` when none is.
pub(crate) fn add_core_variant_row(
    settings: &mut GuiSettings,
    system: &SystemData,
    current: &str,
) -> Option<StringList> {
    let choices = core_variant_choices(system, current);
    if choices.len() < 2 {
        return None;
    }
    let list = OptionListComponent::<String>::new(tr("CORE VERSION"), false);
    {
        let mut l = list.borrow_mut();
        for (label, id) in &choices {
            l.add(label, id.clone(), id == current);
        }
        if !choices.iter().any(|(_, id)| id == current) {
            l.select_first_item();
        }
    }
    settings.add_with_label(tr("CORE VERSION"), list.clone());
    Some(list)
}

/// The EMULATOR SETTINGS menu for `systems`: one entry per system.
#[cfg(test)]
pub(crate) fn build_emulator_settings(systems: &[SystemDataRef]) -> GuiSettings {
    build_emulator_settings_with(systems, false)
}

/// [`build_emulator_settings`], CORE PREFERENCE first with `mister`.
pub(crate) fn build_emulator_settings_with(systems: &[SystemDataRef], mister: bool) -> GuiSettings {
    let mut configuration = GuiSettings::new(tr("EMULATOR SETTINGS"));
    if mister {
        add_core_preference(&mut configuration);
    }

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
    /// CORE: core names, or `emulator/core` in MiSTer mode (`None` in
    /// MiSTer mode for a system without emulators).
    core: Option<StringList>,
    /// CORE VERSION (MiSTer mode, builds to choose from).
    variant: Option<StringList>,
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
        let core = (!emulators.is_empty()).then(|| {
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
            core
        });
        // and the builds of its MiSTer core installed
        let variant = add_core_variant_row(settings, system, &system_core_variant(system));
        return Rows {
            emulator: None,
            core,
            variant,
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
        core: Some(core_choice),
        variant: None,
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
    if let Some(variant) = &rows.variant {
        system_conf::set(
            &format!("{name}.{}", mister::core_variants::CHOICE_KEY),
            &variant.borrow().get_selected(),
        );
    }
    let Some(core) = &rows.core else {
        return;
    };
    let core = core.borrow().get_selected();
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
