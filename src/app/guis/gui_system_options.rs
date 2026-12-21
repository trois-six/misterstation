//! Batocera's option menus generated from the options engine (feature
//! E5): ADVANCED SYSTEM OPTIONS (`GuiMenu::popSystemConfigurationGui`),
//! ADVANCED GAME OPTIONS (`popGameConfigurationGui`), both built by
//! `popSpecificConfigurationGui`, the global defaults of GAME SETTINGS
//! and its PER SYSTEM ADVANCED CONFIGURATION list
//! (`openGamesSettings`), with the rows `addFeatures` / `addFeatureItem`
//! make. Re-implemented from Batocera's behavior with ES's menu look.
//!
//! # Values
//!
//! Each option is a `core::system_conf` key: `global.<value>` (GAME
//! SETTINGS), `<system>.<value>` (a system), `<system>["<file>"].<value>`
//! (a game), kept in `es_settings.cfg` and only when set (AUTO removes
//! the key). A list shows the value the option inherits ("Current
//! setting : X": the system's for a game, else the global one).
//!
//! # Modes
//!
//! * Emulator mode: the EMULATOR list (emulator and core of the system or
//!   game, D9/E2), then the options of that emulator and core
//!   (`custom_features::features_for`) except the MiSTer ones (`mister.`).
//! * MiSTer mode (a `<mister>` launch on a MiSTer): a CORE list, and only
//!   the MGL options (`mister.` keys); a system without `<emulators>`
//!   takes the options of the catalog's `mister` emulator.
//!
//! Without `es_features.cfg` there are no options (gate-file, decision E4):
//! only the emulator choice and the startup game remain.
//!
//! # The emulator choice
//!
//! Choosing another emulator stores it at once, saves the other rows and
//! rebuilds the menu for that emulator (Batocera reopens the menu from the
//! list's change callback; ES's `OptionListComponent` has none, so the
//! menu checks the list after each input it handles and when it comes
//! back on top). Nothing runs while the menu is idle.
//!
//! # Cost
//!
//! Nothing until a menu opens. Then the catalog is read once
//! (`custom_features::get`, cached), and one row per option is built;
//! submenus are built when opened.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use super::gui_emulator_settings::is_mister_mode;
use super::gui_file_browser::FileTypes;
use super::gui_settings::GuiSettings;
use crate::app::api_system;
use crate::app::custom_features::{
    self, CustomFeatures, Feature, Flags, Preset, SliderParams, Target, storage_name,
};
use crate::app::file_data::FileDataRef;
use crate::app::mister;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::{self, SystemData, SystemDataRef};
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::{MenuComponent, make_arrow};
use crate::core::components::multi_line_menu_entry::MultiLineMenuEntry;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::slider_component::SliderComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{tr, tr_game_option};
use crate::core::system_conf;
use crate::core::utils::string_util;
use crate::core::window;

/// `std::shared_ptr< OptionListComponent<std::string> >`.
type StringList = Rc<RefCell<OptionListComponent<String>>>;

/// The most values a `sliderauto` option shows as a list (see
/// [`add_feature_item`]).
const MAX_SLIDER_AUTO_VALUES: f32 = 256.0;

/// Whether a feature is offered: MiSTer mode shows the MGL options only,
/// the emulator mode everything but them.
fn offered(feature: &Feature, mister_mode: bool) -> bool {
    if mister_mode {
        feature.target() == Target::Mister
    } else {
        feature.is_offered(false)
    }
}

/// The emulator the catalog is asked about: in MiSTer mode, a system
/// without `<emulators>` uses the catalog's `mister` emulator.
fn features_emulator(emulator: String, mister_mode: bool) -> String {
    if emulator.is_empty() && mister_mode {
        "mister".to_owned()
    } else {
        emulator
    }
}

/// Whether a system has an options menu (`hasFeatures() ||
/// hasEmulatorSelection()`): a game system with a choice of emulators,
/// or options in the catalog.
pub fn has_options(system: &SystemData) -> bool {
    has_options_in(system, &Lookups::default())
}

/// What [`has_options`] reads at most once for many systems: the catalog,
/// and whether this is a MiSTer.
#[derive(Default)]
struct Lookups {
    catalog: OnceCell<Option<Arc<CustomFeatures>>>,
    on_mister: OnceCell<bool>,
}

/// [`has_options`] with `lookups`.
fn has_options_in(system: &SystemData, lookups: &Lookups) -> bool {
    if system.is_collection()
        || !system.is_game_system()
        || system.has_platform_id(PlatformId::PlatformIgnore)
    {
        return false;
    }
    if system.has_emulator_selection() {
        return true;
    }
    // MiSTer mode: CORE VERSION, the builds of the system's core
    if system
        .get_mister_spec()
        .is_some_and(mister::core_variants::applies_to)
        && *lookups
            .on_mister
            .get_or_init(mister::framebuffer::is_mister)
    {
        return true;
    }
    // no catalog, no options (decision E4; Batocera shows its built-in
    // RetroArch options)
    let Some(catalog) = lookups.catalog.get_or_init(custom_features::get) else {
        return false;
    };

    // `SystemData::hasFeatures()`
    let emulators = system.get_emulators();
    if emulators.is_empty() {
        return system.get_mister_spec().is_some()
            && *lookups
                .on_mister
                .get_or_init(mister::framebuffer::is_mister)
            && catalog.has_features(system.get_name(), "mister", &[]);
    }
    emulators.iter().any(|e| {
        let cores: Vec<&str> = e.cores.iter().map(|c| c.name.as_str()).collect();
        catalog.has_features(system.get_name(), &e.name, &cores)
    })
}

/// The systems PER SYSTEM ADVANCED CONFIGURATION lists.
pub fn systems_with_options() -> Vec<SystemDataRef> {
    let lookups = Lookups::default();
    system_data::system_vector()
        .into_iter()
        .filter(|s| has_options_in(s, &lookups))
        .collect()
}

/// `popSystemConfigurationGui(system)`: ADVANCED SYSTEM OPTIONS.
pub fn open_system_options(system: &SystemDataRef) {
    let gui = GuiSystemOptions::for_system(system, is_mister_mode(system));
    window::push_gui(gui_component::make(gui));
}

/// `popGameConfigurationGui(file)`: ADVANCED GAME OPTIONS.
pub fn open_game_options(file: &FileDataRef) {
    let system = file.get_source_file_data().get_system();
    let gui = GuiSystemOptions::for_game(file, is_mister_mode(&system));
    window::push_gui(gui_component::make(gui));
}

/// PER SYSTEM ADVANCED CONFIGURATION.
pub fn open_per_system_configuration() {
    window::push_gui(gui_component::make(build_per_system_configuration(
        &systems_with_options(),
    )));
}

/// The PER SYSTEM ADVANCED CONFIGURATION menu for `systems`.
pub(crate) fn build_per_system_configuration(systems: &[SystemDataRef]) -> GuiSettings {
    let mut configuration = GuiSettings::new(tr("PER SYSTEM ADVANCED CONFIGURATION"));

    // For each activated system
    for system in systems {
        let target = system.clone();
        configuration.add_entry(
            system.get_full_name(),
            true,
            Some(Rc::new(move || open_system_options(&target))),
            false,
            false,
        );
    }

    configuration
}

/// The options part of Batocera's GAME SETTINGS, for the menu that holds
/// it: the global defaults of the catalog (DEFAULT GLOBAL SETTINGS) and
/// AUTOCONFIGURE CONTROLLERS, then SYSTEM SETTINGS with PER SYSTEM
/// ADVANCED CONFIGURATION (when a system has options). The values are
/// saved before the per-system menu opens, so that it shows them as
/// inherited.
pub fn add_game_settings_options(s: &mut GuiSettings) {
    add_global_options(s, mister::framebuffer::is_mister());

    if !systems_with_options().is_empty() {
        s.add_group(tr("SYSTEM SETTINGS"));

        // Custom config for systems
        let save = s.save_handle();
        s.add_entry(
            tr("PER SYSTEM ADVANCED CONFIGURATION"),
            true,
            Some(Rc::new(move || {
                save.save();
                open_per_system_configuration();
            })),
            false,
            false,
        );
    }
}

/// The global defaults of the catalog (`addFeatures(GlobalFeatures, ...,
/// "global", ...)`) and the global AUTOCONFIGURE CONTROLLERS switch.
pub(crate) fn add_global_options(s: &mut GuiSettings, mister_mode: bool) {
    let Some(catalog) = custom_features::get() else {
        return;
    };

    // Load global custom features
    let features: Vec<Feature> = catalog
        .global_features()
        .filter(|f| offered(f, mister_mode))
        .cloned()
        .collect();
    add_features(s, &features, "global", tr("DEFAULT GLOBAL SETTINGS"), false);

    if !mister_mode
        && !catalog.has_global_feature("disableautocontrollers")
        && system_data::system_vector()
            .iter()
            .any(|sys| supports_autocontrollers(&catalog, sys))
    {
        let auto_controllers = gui_component::make(SwitchComponent::new(false));
        auto_controllers
            .borrow_mut()
            .set_state(system_conf::get("global.disableautocontrollers") != "1");
        s.add_with_label(tr("AUTOCONFIGURE CONTROLLERS"), auto_controllers.clone());
        s.add_save_func(move || {
            let on = auto_controllers.borrow().get_state();
            system_conf::set("global.disableautocontrollers", if on { "" } else { "1" });
        });
    }
}

/// `!getCompatibleCoreNames(autocontrollers).empty()`.
fn supports_autocontrollers(catalog: &CustomFeatures, system: &SystemData) -> bool {
    system.get_emulators().iter().any(|e| {
        let supported = |core: &str| {
            catalog.is_feature_supported(system.get_name(), &e.name, core, Flags::AUTOCONTROLLERS)
        };
        if e.cores.is_empty() {
            supported("")
        } else {
            e.cores.iter().any(|c| supported(&c.name))
        }
    })
}

/// What a system or game menu is about.
struct Context {
    /// The menu title: the system's full name, or the game's name.
    title: String,
    /// The prefix of the keys: `<system>` or `<system>["<file>"]`.
    config_name: String,
    system: SystemDataRef,
    file: Option<FileDataRef>,
    mister_mode: bool,
}

/// ADVANCED SYSTEM OPTIONS / ADVANCED GAME OPTIONS
/// (`popSpecificConfigurationGui`).
pub struct GuiSystemOptions {
    settings: GuiSettings,
    ctx: Rc<Context>,
    /// The EMULATOR (CORE in MiSTer mode) list, and the value the menu
    /// was built for.
    emulator_choice: Option<(StringList, String)>,
}

impl GuiSystemOptions {
    /// The options of `system`.
    pub fn for_system(system: &SystemDataRef, mister_mode: bool) -> Self {
        Self::new(Context {
            title: system.get_full_name().to_owned(),
            config_name: system.get_name().to_owned(),
            system: system.clone(),
            file: None,
            mister_mode,
        })
    }

    /// The options of the game `file` (a collection entry stands for its
    /// game).
    pub fn for_game(file: &FileDataRef, mister_mode: bool) -> Self {
        Self::new(Context {
            title: file.get_name(),
            config_name: file.get_configuration_name(),
            system: file.get_source_file_data().get_system(),
            file: Some(file.clone()),
            mister_mode,
        })
    }

    fn new(ctx: Context) -> Self {
        let ctx = Rc::new(ctx);
        // The system configuration
        let mut settings = GuiSettings::new(&ctx.title);
        if ctx.file.is_some() {
            settings.set_subtitle(ctx.system.get_full_name());
        }
        let emulator_choice = build(&mut settings, &ctx);
        Self {
            settings,
            ctx,
            emulator_choice,
        }
    }

    /// The menu.
    #[cfg(test)]
    pub fn settings(&self) -> &GuiSettings {
        &self.settings
    }

    /// The emulator list's change callback: the new emulator and core are
    /// stored, the other rows saved, the menu rebuilt for them.
    fn on_emulator_changed(&mut self) {
        let Some((list, shown)) = &self.emulator_choice else {
            return;
        };
        let selected = list.borrow().get_selected();
        if selected == *shown {
            return;
        }

        let (new_emul, new_core) = selected.split_once('/').unwrap_or((&selected, ""));
        match &self.ctx.file {
            Some(file) => {
                file.set_emulator(new_emul);
                file.set_core(new_core);
            }
            None => {
                system_conf::set(&format!("{}.emulator", self.ctx.config_name), new_emul);
                system_conf::set(&format!("{}.core", self.ctx.config_name), new_core);
            }
        }

        // (Batocera deletes the menu, which saves it, and opens another)
        self.settings.save();
        self.settings.clear();
        self.settings.clear_save_funcs();
        self.emulator_choice = build(&mut self.settings, &self.ctx);
    }
}

/// The rows of `popSpecificConfigurationGui`; returns the emulator list
/// and its value.
fn build(settings: &mut GuiSettings, ctx: &Context) -> Option<(StringList, String)> {
    let system = &ctx.system;
    let mister_mode = ctx.mister_mode;

    let (current_emulator, current_core) = match &ctx.file {
        Some(file) => (file.get_emulator(false), file.get_core(false)),
        None => (system.get_emulator(false), system.get_core(false)),
    };

    let emulator_choice = system.has_emulator_selection().then(|| {
        add_emulator_choice(
            settings,
            system,
            mister_mode,
            &current_emulator,
            &current_core,
        )
    });
    if mister_mode {
        add_core_variant(settings, ctx);
    }

    // the options of the emulator and core in use
    let Some(catalog) = custom_features::get() else {
        add_pad_to_key(settings, ctx);
        add_startup_game(settings, ctx);
        return emulator_choice;
    };
    let (emulator, core) = match &ctx.file {
        Some(file) => (file.get_emulator(true), file.get_core(true)),
        None => (system.get_emulator(true), system.get_core(true)),
    };
    let emulator = features_emulator(emulator, mister_mode);

    // the rows of the legacy `features` flags (GAME ASPECT RATIO ...
    // INTERNAL RESOLUTION); emulator mode only (MiSTer mode shows the MGL
    // options)
    if !mister_mode {
        super::gui_menu::add_legacy_feature_rows(
            settings,
            &catalog,
            &ctx.config_name,
            system.get_name(),
            &emulator,
            &core,
        );
    }

    // Load per-game / per-emulator / per-system custom features
    let features: Vec<Feature> = catalog
        .features_for(system.get_name(), &emulator, &core)
        .into_iter()
        .filter(|f| offered(f, mister_mode))
        .cloned()
        .collect();
    add_features(settings, &features, &ctx.config_name, tr("SETTINGS"), true);

    // automatic controller configuration
    if !mister_mode
        && catalog.is_feature_supported(system.get_name(), &emulator, &core, Flags::AUTOCONTROLLERS)
    {
        settings.add_option_list(
            tr("AUTOCONFIGURE CONTROLLERS"),
            "",
            &[(tr("AUTO"), ""), (tr("ON"), "0"), (tr("OFF"), "1")],
            &format!("{}.disableautocontrollers", ctx.config_name),
            false,
            None,
        );
    }

    add_pad_to_key(settings, ctx);
    add_startup_game(settings, ctx);
    emulator_choice
}

/// EDIT / CREATE PADTOKEY PROFILE in a system's options, on a Batocera
/// installation with `evmapy`, when the system's emulator and core have
/// the `padtokeyboard` feature: the system's pad-to-keyboard editor
/// (`gui_key_mapping_editor`).
fn add_pad_to_key(settings: &mut GuiSettings, ctx: &Context) {
    use crate::app::api_system::{self, ScriptId};
    use crate::app::keyboard_mapping::MapContainer;

    if ctx.file.is_some()
        || !crate::core::installation::is_batocera()
        || !api_system::is_scripting_supported(ScriptId::Evmapy)
        || !ctx
            .system
            .is_current_feature_supported(Flags::PAD_TO_KEYBOARD)
    {
        return;
    }
    let label = if ctx.system.has_keyboard_mapping() {
        tr("EDIT PADTOKEY PROFILE")
    } else {
        tr("CREATE PADTOKEY PROFILE")
    };
    let system = ctx.system.clone();
    settings.add_entry(
        label,
        true,
        Some(Rc::new(move || {
            crate::app::guis::gui_key_mapping_editor::edit_keyboard_mappings(
                &MapContainer::System(system.clone()),
                true,
            )
        })),
        false,
        false,
    );
}

/// The EMULATOR list: AUTO, then each emulator, or each `emulator: core`
/// (`emulator/core` stored); in MiSTer mode, CORE with the core names.
fn add_emulator_choice(
    settings: &mut GuiSettings,
    system: &SystemData,
    mister_mode: bool,
    current_emulator: &str,
    current_core: &str,
) -> (StringList, String) {
    let title = if mister_mode {
        tr("CORE")
    } else {
        tr("EMULATOR")
    };

    let mut entries: Vec<(String, String, bool)> = Vec::new();
    for emul in system.get_emulators() {
        if emul.cores.is_empty() {
            entries.push((
                emul.name.clone(),
                emul.name.clone(),
                emul.name == current_emulator,
            ));
            continue;
        }
        for core in &emul.cores {
            let selected = emul.name == current_emulator && core.name == current_core;
            let label = if mister_mode || emul.name == core.name {
                if mister_mode {
                    core.name.clone()
                } else {
                    emul.name.clone()
                }
            } else {
                format!("{}: {}", emul.name, core.name.replace('_', " "))
            };
            entries.push((label, format!("{}/{}", emul.name, core.name), selected));
        }
    }

    let selected = entries
        .iter()
        .find(|e| e.2)
        .map(|e| e.1.clone())
        .unwrap_or_default();

    let list = OptionListComponent::<String>::new(title, false);
    {
        let mut l = list.borrow_mut();
        l.add(tr("AUTO"), String::new(), selected.is_empty());
        for (label, value, _) in entries {
            let is_selected = !selected.is_empty() && value == selected;
            l.add(&label, value, is_selected);
        }
    }
    settings.add_with_label(title, list.clone());
    (list, selected)
}

/// CORE VERSION (MiSTer mode): the build of the system's core the game
/// (AUTO: its system's) or the system (AUTO: CORE PREFERENCE's) launches
/// on, among those installed (Degauss's per-game core version).
fn add_core_variant(settings: &mut GuiSettings, ctx: &Context) {
    use super::gui_emulator_settings::{add_core_variant_row, system_core_variant};
    let current = match &ctx.file {
        Some(file) => file.get_core_variant(false),
        None => system_core_variant(&ctx.system),
    };
    let Some(list) = add_core_variant_row(settings, &ctx.system, &current) else {
        return;
    };
    let key = format!(
        "{}.{}",
        ctx.config_name,
        crate::app::mister::core_variants::CHOICE_KEY
    );
    settings.add_save_func(move || {
        system_conf::set(&key, &list.borrow().get_selected());
    });
}

/// LAUNCH THIS GAME AT STARTUP (E10), in a game's menu.
fn add_startup_game(settings: &mut GuiSettings, ctx: &Context) {
    if let Some(file) = &ctx.file {
        // saved with the settings file, which keeps the system values
        crate::app::guis::gui_menu::add_startup_game_switch(settings, file);
    }
}

/// `addFeatures(features, ..., configName, ..., defaultGroupName,
/// addDefaultGroupOnlyIfNotFirst)`: the available features by group
/// (in the order they first appear), those with a `submenu` behind one
/// entry per submenu.
pub(crate) fn add_features(
    settings: &mut GuiSettings,
    all_features: &[Feature],
    config_name: &str,
    default_group_name: &str,
    add_default_group_only_if_not_first: bool,
) {
    let mut first_group = true;

    let features: Vec<&Feature> = all_features.iter().filter(|f| f.is_available()).collect();

    let mut groups: Vec<(&str, Vec<&Feature>)> = Vec::new();
    for feat in &features {
        match groups.iter_mut().find(|(g, _)| *g == feat.group) {
            Some((_, items)) => items.push(feat),
            None => groups.push((&feat.group, vec![feat])),
        }
    }

    for (group, items) in &groups {
        settings.remove_last_row_if_group();

        if !group.is_empty() {
            settings.add_group(tr_game_option(group));
        } else if !default_group_name.is_empty()
            && (!add_default_group_only_if_not_first || !first_group)
        {
            settings.add_group(default_group_name);
        }

        first_group = false;

        let mut processed: BTreeSet<&str> = BTreeSet::new();

        for feat in items {
            if feat.submenu.is_empty() {
                add_feature_item(settings, feat, config_name);
                continue;
            }

            if !processed.insert(&feat.submenu) {
                continue;
            }

            let sub_items: Vec<Feature> = features
                .iter()
                .filter(|x| x.kind() != Preset::Hidden && x.submenu == feat.submenu)
                .map(|x| (*x).clone())
                .collect();
            if !sub_items.is_empty() {
                add_submenu(settings, &feat.submenu, sub_items, config_name);
            }
        }
    }
}

/// A submenu entry: its name, the options set in it as a description,
/// and an arrow; A opens the submenu, whose closing refreshes the
/// description.
fn add_submenu(settings: &mut GuiSettings, submenu: &str, items: Vec<Feature>, config_name: &str) {
    let label = string_util::to_upper(tr_game_option(submenu));
    let description = feature_menu_description(config_name, &items);

    let entry = gui_component::make(MultiLineMenuEntry::new(&label, &description, true));

    let mut row = ComponentListRow::new();
    row.add_element(entry.clone(), true, true);
    row.add_element(make_arrow(), false, true);
    row.focus_all_elements = true;

    let menu: Weak<RefCell<MenuComponent>> = Rc::downgrade(settings.menu());
    let items = Rc::new(items);
    let config_name = config_name.to_owned();
    let title = tr_game_option(submenu).to_owned();
    row.make_accept_input_handler(move || {
        let mut group_settings = GuiSettings::new(&title);

        for feat in items.iter() {
            add_feature_item(&mut group_settings, feat, &config_name);
        }

        let entry = entry.clone();
        let menu = menu.clone();
        let items = items.clone();
        let config_name = config_name.clone();
        group_settings.add_save_func(move || {
            let new_desc = feature_menu_description(&config_name, &items);
            if new_desc != entry.borrow().get_description() {
                entry.borrow_mut().set_description(&new_desc);
                update_menu_size(&menu);
            }
        });

        window::push_gui(gui_component::make(group_settings));
    });

    settings.add_row(&row);
}

/// `updateSize()` of a parent menu, now or right after the current event
/// when it is busy.
fn update_menu_size(menu: &Weak<RefCell<MenuComponent>>) {
    let Some(m) = menu.upgrade() else {
        return;
    };
    if let Ok(mut m) = m.try_borrow_mut() {
        m.update_size();
        return;
    }
    let menu = menu.clone();
    window::defer(move || {
        if let Some(m) = menu.upgrade() {
            m.borrow_mut().update_size();
        }
    });
}

/// `getFeatureMenuDescription(configName, items)`: `NAME : VALUE` for each
/// option set, one per line.
///
/// Batocera bug fixed: the keys were read as `<configName>.<value>`, so a
/// global option whose value starts with `global.` was read from
/// `global.global.<key>` and never shown; the key is the one the option
/// is stored under.
fn feature_menu_description(config_name: &str, items: &[Feature]) -> String {
    items
        .iter()
        .filter_map(|item| {
            let stored = system_conf::get(&storage_name(config_name, &item.value));
            (!stored.is_empty()).then(|| {
                format!(
                    "{} : {}",
                    tr_game_option(&item.name),
                    item.display_value(&stored)
                )
            })
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `addWithDescription` when there is a description, else
/// `addWithLabel`.
fn add_labelled(settings: &mut GuiSettings, label: &str, description: &str, comp: ComponentRef) {
    if description.is_empty() {
        settings.add_with_label(label, comp);
    } else {
        let multi_line = description.contains('\n');
        settings.add_with_description(label, description, Some(comp), None, false, multi_line);
    }
}

/// An option list of `(label, value)` with the entry of `value` selected
/// (the first one when none is).
fn option_list(title: &str, entries: &[(String, String)], value: &str) -> StringList {
    let list = OptionListComponent::<String>::new(title, false);
    {
        let mut l = list.borrow_mut();
        let found = entries.iter().position(|(_, v)| v == value).unwrap_or(0);
        for (i, (label, v)) in entries.iter().enumerate() {
            l.add(label, v.clone(), i == found);
        }
    }
    list
}

/// `addFeatureItem(settings, feature, configName, ...)`: the row of one
/// option, stored under [`storage_name`].
pub(crate) fn add_feature_item(settings: &mut GuiSettings, feat: &Feature, config_name: &str) {
    let kind = feat.kind();
    if kind == Preset::Hidden {
        return;
    }

    let storage = storage_name(config_name, &feat.value);
    // pgettext("game_options", ...): the labels of es_features.cfg
    let name = tr_game_option(&feat.name);
    let description = tr_game_option(&feat.description);

    let browser = match kind {
        Preset::Input | Preset::Password => {
            settings.add_input_text_config_row(
                name,
                &storage,
                kind == Preset::Password,
                false,
                None,
            );
            return;
        }
        Preset::Image => Some(FileTypes::IMAGES),
        Preset::Video => Some(FileTypes::VIDEO),
        Preset::Folder => Some(FileTypes::DIRECTORY),
        Preset::Document => Some(FileTypes::MANUALS),
        Preset::Files => Some(FileTypes::FILES),
        _ => None,
    };
    if let Some(types) = browser {
        settings.add_file_browser(name, &storage, types, false);
        return;
    }

    let stored = system_conf::get(&storage);
    let inherited = custom_features::inherited_value(&storage, &stored);

    match kind {
        Preset::Switch | Preset::SwitchOn | Preset::SwitchOff => {
            let (on, _) = kind.switch_state(&stored).unwrap_or_default();
            let switch = gui_component::make(SwitchComponent::new(false));
            switch.borrow_mut().set_state(on);
            add_labelled(settings, name, description, switch.clone());
            settings.add_save_func(move || {
                let value = kind
                    .switch_value(switch.borrow().get_state(), false)
                    .unwrap_or_default();
                system_conf::set(&storage, value);
            });
        }
        Preset::SwitchAuto => {
            // a switch with an AUTO state: AUTO, ON, OFF (ES's switch has
            // no third state)
            let (on, auto) = kind.switch_state(&stored).unwrap_or_default();
            let value = if auto {
                ""
            } else if on {
                "1"
            } else {
                "0"
            };
            let list = option_list(
                name,
                &[
                    (tr("AUTO").to_owned(), String::new()),
                    (tr("ON").to_owned(), "1".to_owned()),
                    (tr("OFF").to_owned(), "0".to_owned()),
                ],
                value,
            );
            add_labelled(settings, name, description, list.clone());
            settings.add_save_func(move || {
                system_conf::set(&storage, &list.borrow().get_selected());
            });
        }
        Preset::Slider => add_slider(settings, feat, storage, &stored),
        Preset::SliderAuto => {
            let params = feat
                .slider()
                .unwrap_or_else(|| SliderParams::parse("", true));
            let count = if params.step > 0.0 {
                ((params.to - params.from) / params.step).floor() + 1.0
            } else {
                f32::INFINITY
            };
            if !(1.0..=MAX_SLIDER_AUTO_VALUES).contains(&count) {
                add_slider(settings, feat, storage, &stored);
                return;
            }
            // AUTO and each value of the slider (ES's slider has no AUTO
            // state); the stored text is kept for its value
            let mut entries = vec![(tr("AUTO").to_owned(), String::new())];
            let stored_value = if stored.is_empty() {
                None
            } else {
                params.value_of(&stored)
            };
            let mut stored_listed = stored.is_empty();
            for i in 0..count as u32 {
                let v = params.from + i as f32 * params.step;
                let label = format!("{v}{}", params.suffix);
                if !stored_listed
                    && stored_value.is_some_and(|s| (s - v).abs() < params.step / 1000.0)
                {
                    entries.push((label, stored.clone()));
                    stored_listed = true;
                } else {
                    entries.push((label, SliderParams::stored(v)));
                }
            }
            if !stored_listed {
                entries.push((format!("{stored}{}", params.suffix), stored.clone()));
            }
            let list = option_list(name, &entries, &stored);
            add_labelled(settings, name, description, list.clone());
            settings.add_save_func(move || {
                system_conf::set(&storage, &list.borrow().get_selected());
            });
        }
        _ => {
            // the lists Batocera fills from its system (shaders, video
            // filters, decorations, video modes, runners) offer the
            // choices the catalog declares, and keep a stored value
            let system_list = matches!(
                kind,
                Preset::Shaders
                    | Preset::VideoFilters
                    | Preset::Decorations
                    | Preset::VideoModes
                    | Preset::Runners
            );
            let auto_value = if system_list { "auto" } else { "" };

            let mut entries = vec![(tr("AUTO").to_owned(), auto_value.to_owned())];
            // on a Batocera installation, Batocera's lists: the shader
            // sets, video filters and decoration sets installed
            let installed = batocera_system_list(kind);
            let mut decoration_sets = None;
            match installed {
                Some(BatoceraList::Names(names)) => {
                    if !names.is_empty() {
                        entries.push((tr("NONE").to_owned(), "none".to_owned()));
                    }
                    for name in names {
                        let label = tr_game_option(&string_util::to_upper(&name)).to_owned();
                        entries.push((label, name));
                    }
                }
                Some(BatoceraList::Decorations(sets)) => {
                    if !sets.is_empty() {
                        entries.push((tr("NONE").to_owned(), "none".to_owned()));
                        for set in &sets {
                            entries.push((set.name.clone(), set.name.clone()));
                        }
                        decoration_sets = Some(Rc::new(sets));
                    }
                }
                None => {
                    for choice in feat.available_choices() {
                        entries.push((
                            tr_game_option(&choice.name).to_owned(),
                            choice.value.clone(),
                        ));
                    }
                }
            }
            let selected = if stored.is_empty() {
                auto_value.to_owned()
            } else {
                stored.clone()
            };
            if system_list && !entries.iter().any(|(_, v)| *v == selected) {
                entries.push((selected.clone(), selected.clone()));
            }
            let list = option_list(name, &entries, &selected);
            // on a Batocera installation, `batocera-resolution`'s modes,
            // listed while the menu is open (L2)
            if kind == Preset::VideoModes && crate::core::installation::is_batocera() {
                super::gui_menu::fill_video_modes(&list, &selected, "", true);
            }
            if let Some(sets) = decoration_sets {
                list.borrow_mut()
                    .set_row_template(Some(decoration_row_template(sets)));
            }

            let mut desc = description.to_owned();
            if !inherited.is_empty()
                && let Some((display_name, _)) = entries.iter().find(|(_, v)| *v == inherited)
            {
                let current = format!("{} : {display_name}", tr("Current setting"));
                if desc.is_empty() {
                    desc = current;
                } else {
                    desc = desc + "\n" + &current;
                }
            }

            add_labelled(settings, name, &desc, list.clone());
            settings.add_save_func(move || {
                system_conf::set(&storage, &list.borrow().get_selected());
            });
        }
    }
}

/// What a Batocera installation fills a system list with.
enum BatoceraList {
    /// Shader sets or video filters.
    Names(Vec<String>),
    Decorations(Vec<api_system::DecorationSetInfo>),
}

/// On a Batocera installation, the installed shader sets
/// (`getShaderList`), video filters (`getVideoFilterList`) or decoration
/// sets (`getDecorationsSets` of the system on screen) of a `shaders` /
/// `shaderset`, `videofilters` or `decorations` / `bezel` option, as
/// Batocera's `addFeatureItem` lists them; `None` elsewhere (the
/// catalog's choices).
fn batocera_system_list(kind: Preset) -> Option<BatoceraList> {
    if !crate::core::installation::is_batocera() {
        return None;
    }
    match kind {
        Preset::Shaders => Some(BatoceraList::Names(api_system::get_shader_list())),
        Preset::VideoFilters => Some(BatoceraList::Names(api_system::get_video_filter_list())),
        Preset::Decorations => Some(BatoceraList::Decorations(api_system::get_decorations_sets(
            current_system_name().as_deref(),
        ))),
        _ => None,
    }
}

/// The name of the system on screen (`ViewController::get()->
/// getSelectedSystem()`: the carousel's system on the system view, upstream
/// d82d8b98; the state's system was the one last entered), none before the
/// views exist.
pub(crate) fn current_system_name() -> Option<String> {
    if !crate::app::views::view_controller::is_initialized() {
        return None;
    }
    crate::app::views::view_controller::get()
        .get_selected_system()
        .map(|s| s.get_name().to_owned())
}

/// `GuiMenu::createDecorationItemTemplate`: a decoration set's popup row,
/// its name (AUTO, NONE, or the set's in capitals, `_` as spaces) and its
/// preview (at most 14 % of the screen, tinted with the menu's text color
/// as Batocera does).
pub(crate) fn decoration_row_template(
    sets: Rc<Vec<api_system::DecorationSetInfo>>,
) -> crate::core::components::option_list_component::RowTemplate<String> {
    use crate::core::components::image_component::ImageComponent;
    use crate::core::components::menu_theme::{menu_text, menu_theme};

    use crate::core::gui_component::BasicComponent;
    use crate::core::math::Vec2;
    use crate::core::renderer;
    use crate::core::resources::font::Alignment;

    Rc::new(move |data: &String, row: &mut ComponentListRow| {
        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let max_size = Vec2::new(sw * 0.14, sh * 0.14);
        let padding = (sh * 0.01) as i32 as f32;
        let theme = menu_theme();

        let image_url = sets
            .iter()
            .rev()
            .find(|set| set.name == *data)
            .map(|set| set.image_url.as_str())
            .unwrap_or("");

        // spacer between icon and text: as tall as a preview only when
        // there is one (upstream d82d8b98)
        let mut spacer = BasicComponent::default();
        spacer.set_size(
            padding,
            if image_url.is_empty() {
                0.0
            } else {
                max_size.y
            },
        );
        row.add_element(gui_component::make(spacer), false, true);

        let label = if data.is_empty() {
            tr("AUTO").to_owned()
        } else if data == "none" {
            tr("NONE").to_owned()
        } else {
            string_util::to_upper(&data.replace('_', " "))
        };
        row.add_element(menu_text(&label, Alignment::Left), true, true);

        // image
        if !image_url.is_empty() {
            let mut icon = ImageComponent::new_ex(true, false);
            icon.set_max_size_v(max_size);
            icon.set_image(image_url, false);
            icon.set_color_shift(theme.text_color);
            // setPadding: the picture inside a box `padding` larger
            let size = icon.get_size();
            let mut boxed = BasicComponent::default();
            boxed.set_size(size.x + padding * 2.0, size.y + padding * 2.0);
            icon.set_position(padding, padding, 0.0);
            let icon = gui_component::make(icon);
            boxed.base.add_child(icon);
            row.add_element(gui_component::make(boxed), false, true);
        }
    })
}

/// A slider row; the value is stored when it was moved.
///
/// Batocera bug fixed: Batocera stored every slider of a menu when it
/// closed, moved or not, so opening a system's or a game's options set
/// each slider's default at that level, hiding the global value from then
/// on.
fn add_slider(settings: &mut GuiSettings, feat: &Feature, storage: String, stored: &str) {
    let params = feat
        .slider()
        .unwrap_or_else(|| SliderParams::parse(&feat.preset_parameters, false));
    let slider = gui_component::make(SliderComponent::new(
        params.from,
        params.to,
        params.step,
        &params.suffix,
    ));
    slider
        .borrow_mut()
        .set_value(params.value_of(stored).unwrap_or(params.from));
    let shown = slider.borrow().get_value();
    add_labelled(
        settings,
        tr_game_option(&feat.name),
        tr_game_option(&feat.description),
        slider.clone(),
    );
    settings.add_save_func(move || {
        let value = slider.borrow().get_value();
        if value != shown {
            system_conf::set(&storage, &SliderParams::stored(value));
        }
    });
}

impl GuiComponent for GuiSystemOptions {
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
pub(crate) mod tests;
