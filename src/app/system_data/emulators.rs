//! Batocera's emulators and cores of a system (E1, system model side):
//! `<emulators><emulator name command incompatible_extensions><cores>
//! <core default netplay command incompatible_extensions>name</core>...`
//! in `es_systems.cfg`, parsed with the file and resolved against the
//! `<system>.emulator` / `<system>.core` choices of `system_conf`.
//! Launching with them belongs to the launcher.
//!
//! A system without `<emulators>` (every ES file) has an empty list and
//! keeps ES's `<command>`.

use crate::core::system_conf;
use crate::core::utils::pugixml::XmlNode;

/// Batocera's `CoreData`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoreData {
    pub name: String,
    /// `netplay="true"`.
    pub netplay: bool,
    /// `default="true"`.
    pub is_default: bool,
    /// `incompatible_extensions`, lower-cased.
    pub incompatible_extensions: Vec<String>,
    /// `command`: replaces the system's `<command>` for this core.
    pub custom_command_line: String,
}

/// Batocera's `EmulatorData`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmulatorData {
    pub name: String,
    /// `command`: replaces the system's `<command>` for this emulator.
    pub custom_command_line: String,
    /// `incompatible_extensions`, lower-cased.
    pub incompatible_extensions: Vec<String>,
    pub cores: Vec<CoreData>,
}

/// `readList` of an `incompatible_extensions` attribute: lower-cased,
/// without duplicates.
fn read_extensions(node: XmlNode<'_>) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    if let Some(attr) = node.attribute("incompatible_extensions") {
        for ext in super::read_list(attr.value()) {
            let extlow = ext.to_lowercase();
            if !list.contains(&extlow) {
                list.push(extlow);
            }
        }
    }
    list
}

/// The `"true"` test of Batocera's attributes.
fn is_true(node: XmlNode<'_>, name: &str) -> bool {
    node.attribute(name).is_some_and(|a| a.value() == "true")
}

/// The emulators of a `<system>` element: the `<emulator>` children of
/// `<emulators>`, or of the system itself; the `<core>` children of
/// `<cores>`, or of the emulator itself.
pub fn parse_emulators(system: XmlNode<'_>) -> Vec<EmulatorData> {
    let emulators_node = system.child("emulators").unwrap_or(system);

    let mut system_emulators = Vec::new();
    for emu_node in emulators_node.children_named("emulator") {
        let mut emulator_data = EmulatorData {
            name: emu_node
                .attribute("name")
                .map_or("", |a| a.value())
                .to_owned(),
            custom_command_line: emu_node
                .attribute("command")
                .map_or("", |a| a.value())
                .to_owned(),
            incompatible_extensions: read_extensions(emu_node),
            cores: Vec::new(),
        };

        let cores_node = emu_node.child("cores").unwrap_or(emu_node);
        for core_node in cores_node.children_named("core") {
            emulator_data.cores.push(CoreData {
                name: core_node.text().get().to_owned(),
                netplay: is_true(core_node, "netplay"),
                is_default: is_true(core_node, "default"),
                incompatible_extensions: read_extensions(core_node),
                custom_command_line: core_node
                    .attribute("command")
                    .map_or("", |a| a.value())
                    .to_owned(),
            });
        }

        system_emulators.push(emulator_data);
    }

    system_emulators
}

/// The emulator and core resolution of a system (Batocera's
/// `getEmulator`, `getCore`, `getDefaultEmulator`, `getDefaultCore`,
/// `getLaunchCommand`, `getCoreNames`, `hasEmulatorSelection`), on its
/// list of emulators.
pub struct Emulators<'a> {
    pub system_name: &'a str,
    pub list: &'a [EmulatorData],
    pub launch_command: &'a str,
}

impl Emulators<'_> {
    /// `getEmulator(resolveDefault)`: the `<system>.emulator` choice when
    /// it names one of the emulators, else the default one (or `""`).
    pub fn get_emulator(&self, resolve_default: bool) -> String {
        let emulator = system_conf::get(&format!("{}.emulator", self.system_name));

        if self.list.iter().any(|e| e.name == emulator) {
            return emulator;
        }

        if resolve_default {
            return self.get_default_emulator();
        }

        String::new()
    }

    /// `getCore(resolveDefault)`: the `<system>.core` choice when it is a
    /// core of the chosen emulator, else that emulator's default core.
    pub fn get_core(&self, resolve_default: bool) -> String {
        let core = system_conf::get(&format!("{}.core", self.system_name));

        if !core.is_empty() && core != "auto" {
            let emul = self.get_emulator(true);

            if self
                .list
                .iter()
                .filter(|e| e.name == emul)
                .any(|e| e.cores.iter().any(|c| c.name == core))
            {
                return core;
            }
        }

        let chosen = self.get_emulator(false);
        if !chosen.is_empty() {
            return self.get_default_core(&chosen);
        }

        if resolve_default {
            return self.get_default_core(&self.get_emulator(true));
        }

        String::new()
    }

    /// `getDefaultEmulator()`: the emulator of the first `default="true"`
    /// core, else the first emulator.
    pub fn get_default_emulator(&self) -> String {
        // Seeking default="true" attribute
        for emul in self.list {
            if emul.cores.iter().any(|c| c.is_default) {
                return emul.name.clone();
            }
        }

        self.list
            .first()
            .map(|e| e.name.clone())
            .unwrap_or_default()
    }

    /// `getDefaultCore(emulatorName)`: the `default="true"` core of the
    /// emulator (the default emulator for `""` / `auto`), else its first
    /// core.
    pub fn get_default_core(&self, emulator_name: &str) -> String {
        let mut emul = emulator_name.to_owned();
        if emul.is_empty() || emul == "auto" {
            emul = self.get_default_emulator();
        }

        if emul.is_empty() {
            return String::new();
        }

        for it in self.list.iter().filter(|e| e.name == emul) {
            if let Some(core) = it.cores.iter().find(|c| c.is_default) {
                return core.name.clone();
            }

            if let Some(core) = it.cores.first() {
                return core.name.clone();
            }
        }

        String::new()
    }

    /// `getLaunchCommand(emulatorName, coreName)`: the core's `command`,
    /// else the emulator's, else the system's `<command>`.
    pub fn get_launch_command(&self, emulator_name: &str, core_name: &str) -> String {
        for emulator in self.list.iter().filter(|e| e.name == emulator_name) {
            if let Some(core) = emulator
                .cores
                .iter()
                .find(|c| c.name == core_name && !c.custom_command_line.is_empty())
            {
                return core.custom_command_line.clone();
            }

            if !emulator.custom_command_line.is_empty() {
                return emulator.custom_command_line.clone();
            }
        }

        self.launch_command.to_owned()
    }

    /// `getCoreNames(emulatorName)`.
    #[cfg(test)]
    pub fn get_core_names(&self, emulator_name: &str) -> Vec<String> {
        self.list
            .iter()
            .filter(|e| e.name == emulator_name)
            .flat_map(|e| e.cores.iter().map(|c| c.name.clone()))
            .collect()
    }

    /// The emulator/core count test of `hasEmulatorSelection` (more than
    /// one emulator, or more than one core in all).
    pub fn has_selection(&self) -> bool {
        let cores: usize = self.list.iter().map(|e| e.cores.len()).sum();
        self.list.len() > 1 || cores > 1
    }

    /// Whether a core declares `netplay="true"`.
    pub fn has_netplay_core(&self) -> bool {
        self.list.iter().any(|e| e.cores.iter().any(|c| c.netplay))
    }
}
