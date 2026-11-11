//! `CustomFeatures` (not in ES): Batocera's `es_features.cfg` catalog of
//! emulator / core / system options, re-implemented from its behavior, and
//! the delivery of the chosen values to the launched game.
//!
//! # The catalog (`es_features.cfg`)
//!
//! An XML file, `~/.emulationstation/es_features.cfg` else
//! `/etc/emulationstation/es_features.cfg`, completed by every
//! `es_features_*.cfg` overlay of those two folders:
//!
//! ```xml
//! <features>
//!   <sharedFeatures>
//!     <feature name="SMOOTH GAMES" value="retroarch.video_smooth" preset="switchauto"/>
//!   </sharedFeatures>
//!   <globalFeatures>
//!     <sharedFeature value="retroarch.video_smooth"/>
//!   </globalFeatures>
//!   <emulator name="libretro" features="netplay, cheevos">
//!     <cores>
//!       <core name="snes9x">
//!         <sharedFeature value="retroarch.video_smooth" group="VIDEO"/>
//!         <feature name="FAST FORWARD" value="ffwd">
//!           <choice name="ON" value="--fast-forward"/>
//!         </feature>
//!         <systems><system name="satellaview" features="autosave"/></systems>
//!       </core>
//!     </cores>
//!     <systems><system name="snes">...</system></systems>
//!   </emulator>
//! </features>
//! ```
//!
//! * a `<feature>` (needs `name`, and choices or a `preset`) is one option:
//!   `value` is the configuration key (`name` with `_` for spaces when
//!   absent), `preset` its editor ([`Preset`]: list, switches, sliders,
//!   text, file pickers...), `preset-parameters`, `description`,
//!   `submenu`, `group`, `order` (stable sort), `requires` (a
//!   configuration key whose value lists the choices offered);
//! * `<sharedFeatures>` defines features once; `<sharedFeature name|value>`
//!   or the `features="a, b"` attribute reference them (a `<sharedFeature>`
//!   may override `submenu`, `preset`, `preset-parameters`, `group`,
//!   `order` and `requires`);
//! * `<globalFeatures>` are the options of every system (GAME SETTINGS);
//! * `<emulator name="a, b">` / `<core name>` / `<system name>` attach
//!   features and capability [`Flags`] (`features="netplay, autosave"`)
//!   to an emulator, a core, and either of them on one system.
//!
//! Lean (Batocera parses the file at startup and copies every feature list
//! per emulator, core and system): nothing is read until [`get`] is first
//! called, i.e. when an options menu opens or a capability is asked; then
//! one `stat` per candidate path, and when the file exists one parse and
//! one listing of each folder for the overlays. Definitions are stored
//! once and lists hold indices into them. A missing file is remembered:
//! no further I/O until [`invalidate`].
//!
//! # Values
//!
//! The values are `core::system_conf` keys: `global.<value>` (GAME
//! SETTINGS), `<system>.<value>` (ADVANCED SYSTEM OPTIONS) and
//! `<system>["<rom file>"].<value>` (ADVANCED GAME OPTIONS); a game reads
//! game → system → global.
//!
//! # Delivery (decided by the project owner)
//!
//! Batocera only stores the values and leaves them to its `configgen`.
//! MiSTerStation delivers them itself, through the configuration only (no
//! emulator knowledge is built in):
//!
//! * `%OPTION:<key>%` in a `<command>`: the game's value of `<key>`, quoted
//!   for the shell, nothing when unset ([`expand_command`]);
//! * `%RETROARCHCONFIG%` in a `<command>`: the path of a RetroArch config
//!   file written for this launch with every `retroarch.<key>` value as
//!   `<key> = "<value>"`, for `retroarch --appendconfig %RETROARCHCONFIG%`;
//! * MiSTer: every `mister.<label>` / `mister.<page>::<label>` value
//!   becomes an MGL `<option>` ([`mister_options`], applied with
//!   `mister::mgl::Mgl::merge_options`); there are no RetroArch options in
//!   MiSTer mode ([`Feature::is_offered`]);
//! * [`game_options`]: every key/value pair of a game, for any other use.
//!
//! A `<command>` without these placeholders reads and writes nothing.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::{BitOr, BitOrAssign};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use crate::app::mister::mgl::MglOption;
use crate::core::paths;
use crate::core::system_conf;
use crate::core::test_lock;
use crate::core::utils::file_system_util as fs;
use crate::core::utils::pugixml::{XmlDocument, XmlNode};
use crate::core::utils::string_util::to_integer;

/// The catalog's file name.
pub const FILE_NAME: &str = "es_features.cfg";
/// The system-wide configuration folder (ES's, as for `es_systems.cfg`).
pub const SYSTEM_DIR: &str = "/etc/emulationstation";
/// The prefix of the overlay files.
const OVERLAY_PREFIX: &str = "es_features_";

/// `%OPTION:<key>%`: a value of the game.
pub const OPTION_TAG: &str = "%OPTION:";
/// `%RETROARCHCONFIG%`: the RetroArch `--appendconfig` file.
pub const RETROARCH_CONFIG_TAG: &str = "%RETROARCHCONFIG%";
/// Keys written to the RetroArch config file (prefix removed).
pub const RETROARCH_PREFIX: &str = "retroarch.";
/// Keys written as MGL options (prefix removed).
pub const MISTER_PREFIX: &str = "mister.";
/// Separates the OSD page from the option label in a `mister.` key.
pub const MISTER_PAGE_SEPARATOR: &str = "::";
/// The RetroArch config file's name, in the temporary folder.
const RETROARCH_CONFIG_FILE: &str = "misterstation-retroarch.cfg";

// ---------------------------------------------------------------------------
// Capability flags
// ---------------------------------------------------------------------------

/// `EmulatorFeatures::Features`: what an emulator or core supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Flags(u32);

impl Flags {
    pub const NONE: Self = Self(0);
    pub const RATIO: Self = Self(1);
    pub const REWIND: Self = Self(2);
    pub const SMOOTH: Self = Self(4);
    pub const SHADERS: Self = Self(8);
    pub const PIXEL_PERFECT: Self = Self(16);
    pub const DECORATION: Self = Self(32);
    pub const LATENCY_REDUCTION: Self = Self(64);
    pub const GAME_TRANSLATION: Self = Self(128);
    pub const AUTOSAVE: Self = Self(256);
    pub const NETPLAY: Self = Self(512);
    pub const FULLBOOT: Self = Self(1024);
    pub const EMULATED_WIIMOTES: Self = Self(2048);
    pub const SCREEN_LAYOUT: Self = Self(4096);
    pub const INTERNAL_RESOLUTION: Self = Self(8192);
    pub const VIDEOMODE: Self = Self(16384);
    pub const COLORIZATION: Self = Self(32768);
    pub const PAD_TO_KEYBOARD: Self = Self(65536);
    pub const CHEEVOS: Self = Self(131072);
    pub const AUTOCONTROLLERS: Self = Self(262144);
    pub const VIDEOFILTERS: Self = Self(524288);
    #[cfg(test)]
    pub const ALL: Self = Self(0x0FFF_FFFF);

    /// Whether every bit of `other` is set.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether no bit is set.
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// `EmulatorFeatures::parseFeatures`: a comma separated list of names.
    /// `is_shared` says whether a shared feature has this value: the
    /// features a shared feature can stand for (all but `autosave`,
    /// `netplay`, `cheevos`, `padtokeyboard` / `joystick2pad`) are then
    /// given by that feature instead of a flag.
    pub fn parse(features: &str, is_shared: impl Fn(&str) -> bool) -> Self {
        let mut ret = Self::NONE;
        for name in features.split(',') {
            let trim = name.trim();
            match trim {
                "autosave" => ret |= Self::AUTOSAVE,
                "netplay" => ret |= Self::NETPLAY,
                "cheevos" => ret |= Self::CHEEVOS,
                "padtokeyboard" | "joystick2pad" => ret |= Self::PAD_TO_KEYBOARD,
                _ => {}
            }

            // The next features can be overriden with sharedFeatures
            if is_shared(trim) {
                continue;
            }

            ret |= match trim {
                "ratio" => Self::RATIO,
                "rewind" => Self::REWIND,
                "smooth" => Self::SMOOTH,
                "shaders" => Self::SHADERS,
                "videofilters" => Self::VIDEOFILTERS,
                "pixel_perfect" => Self::PIXEL_PERFECT,
                "decoration" => Self::DECORATION,
                "latency_reduction" => Self::LATENCY_REDUCTION,
                "game_translation" => Self::GAME_TRANSLATION,
                "fullboot" => Self::FULLBOOT,
                "emulated_wiimotes" => Self::EMULATED_WIIMOTES,
                "screen_layout" => Self::SCREEN_LAYOUT,
                "internal_resolution" => Self::INTERNAL_RESOLUTION,
                "videomode" => Self::VIDEOMODE,
                "colorization" => Self::COLORIZATION,
                "autocontrollers" => Self::AUTOCONTROLLERS,
                _ => Self::NONE,
            };
        }
        ret
    }
}

impl BitOr for Flags {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for Flags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

// ---------------------------------------------------------------------------
// Features
// ---------------------------------------------------------------------------

/// `CustomFeatureChoice`: one value of a list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Choice {
    /// The label (translated in the `game_options` context).
    pub name: String,
    /// The stored value (`name` with `_` for spaces when absent).
    pub value: String,
}

/// `CustomFeature`: one option.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Feature {
    /// The label.
    pub name: String,
    /// The configuration key (`name` with `_` for spaces when absent).
    pub value: String,
    pub description: String,
    /// The submenu grouping it (empty: shown in the menu itself).
    pub submenu: String,
    /// The editor (see [`Preset`]).
    pub preset: String,
    pub preset_parameters: String,
    /// The menu group (empty: the default group).
    pub group: String,
    /// The sort key (stable sort).
    pub order: i32,
    /// `requires`: a configuration key, written by the system when the
    /// feature is supported, listing the choice values offered.
    pub required_setting: String,
    pub choices: Vec<Choice>,
}

/// Where a feature's value goes, from its key's prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// `retroarch.`: RetroArch only.
    RetroArch,
    /// `mister.`: an MGL option, MiSTer only.
    Mister,
    /// Anything else (`%OPTION:<key>%`, both modes).
    Command,
}

impl Feature {
    /// `CustomFeature::isAvailable`: no `requires`, or its key is set.
    pub fn is_available(&self) -> bool {
        self.required_setting.is_empty() || !system_conf::get(&self.required_setting).is_empty()
    }

    /// `CustomFeature::availableChoices`: with a required setting, only the
    /// choices it lists (space separated) are offered.
    pub fn available_choices(&self) -> Vec<&Choice> {
        if self.required_setting.is_empty() {
            return self.choices.iter().collect();
        }
        let supported = system_conf::get(&self.required_setting);
        let supported: Vec<&str> = supported.split(' ').filter(|s| !s.is_empty()).collect();
        self.choices
            .iter()
            .filter(|c| supported.contains(&c.value.as_str()))
            .collect()
    }

    /// The editor.
    pub fn kind(&self) -> Preset {
        Preset::parse(&self.preset)
    }

    /// Where the value goes (`global.` removed first).
    pub fn target(&self) -> Target {
        let key = self.value.strip_prefix("global.").unwrap_or(&self.value);
        if key.starts_with(RETROARCH_PREFIX) {
            Target::RetroArch
        } else if key.starts_with(MISTER_PREFIX) {
            Target::Mister
        } else {
            Target::Command
        }
    }

    /// Whether the feature is offered in this mode: no RetroArch option in
    /// MiSTer mode, no MGL option outside it (project owner's decision).
    pub fn is_offered(&self, mister_mode: bool) -> bool {
        match self.target() {
            Target::RetroArch => !mister_mode,
            Target::Mister => mister_mode,
            Target::Command => true,
        }
    }

    /// The slider parameters (`slider` / `sliderauto` presets).
    pub fn slider(&self) -> Option<SliderParams> {
        match self.kind() {
            Preset::Slider => Some(SliderParams::parse(&self.preset_parameters, false)),
            Preset::SliderAuto => Some(SliderParams::parse(&self.preset_parameters, true)),
            _ => None,
        }
    }

    /// The text `getFeatureMenuDescription` shows for a stored value: the
    /// choice's label, `ON` / `OFF` for switches (to be translated), else
    /// the value; upper case.
    pub fn display_value(&self, stored: &str) -> String {
        let mut shown = stored;
        if let Some(ch) = self.choices.iter().find(|c| c.value == stored) {
            shown = &ch.name;
        }
        if self.preset == "switchoff" || self.preset == "switch_default_off_reverse_value" {
            match shown {
                "0" => shown = "ON",
                "1" => shown = "OFF",
                _ => {}
            }
        } else if self.preset.starts_with("switch") {
            match shown {
                "0" => shown = "OFF",
                "1" => shown = "ON",
                _ => {}
            }
        }
        crate::core::utils::string_util::to_upper(shown)
    }
}

/// The editor of a feature (`preset`; any other value is a list).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// AUTO then the (available) choices; AUTO stores `""`.
    List,
    /// Not shown.
    Hidden,
    /// Text input.
    Input,
    /// Masked text input.
    Password,
    /// File browsers.
    Image,
    Video,
    Folder,
    Document,
    Files,
    /// `switch` / `switch_default_off`: on stores `1`, off `""`.
    Switch,
    /// `switchauto`: auto stores `""`, else `1` / `0`.
    SwitchAuto,
    /// `switchon` / `switch_default_on`: on stores `""`, off `0`.
    SwitchOn,
    /// `switchoff` / `switch_default_off_reverse_value`: on stores `""`,
    /// off `1`.
    SwitchOff,
    /// `slider`: `from to step default suffix`.
    Slider,
    /// `sliderauto`: `from to step suffix`, auto stores `""`.
    SliderAuto,
    /// `shaders` / `shaderset`: the shader sets.
    Shaders,
    /// `videofilters`.
    VideoFilters,
    /// `decorations` / `bezel`.
    Decorations,
    /// `videomodes` / `videomode`.
    VideoModes,
    /// `runners`.
    Runners,
}

impl Preset {
    /// The preset of a `preset` attribute.
    pub fn parse(preset: &str) -> Self {
        match preset {
            "hidden" => Self::Hidden,
            "input" => Self::Input,
            "password" => Self::Password,
            "image" => Self::Image,
            "video" => Self::Video,
            "folder" => Self::Folder,
            "document" => Self::Document,
            "files" => Self::Files,
            "switch" | "switch_default_off" => Self::Switch,
            "switchauto" => Self::SwitchAuto,
            "switchon" | "switch_default_on" => Self::SwitchOn,
            "switchoff" | "switch_default_off_reverse_value" => Self::SwitchOff,
            "slider" => Self::Slider,
            "sliderauto" => Self::SliderAuto,
            "shaders" | "shaderset" => Self::Shaders,
            "videofilters" => Self::VideoFilters,
            "decorations" | "bezel" => Self::Decorations,
            "videomodes" | "videomode" => Self::VideoModes,
            "runners" => Self::Runners,
            _ => Self::List,
        }
    }

    /// The switch state of a stored value: `(on, auto)`.
    pub fn switch_state(self, stored: &str) -> Option<(bool, bool)> {
        Some(match self {
            Self::Switch => (stored == "1", false),
            Self::SwitchAuto => (stored == "1", stored.is_empty()),
            Self::SwitchOn => (stored != "0", false),
            Self::SwitchOff => (stored != "1", false),
            _ => return None,
        })
    }

    /// The value a switch stores.
    pub fn switch_value(self, on: bool, auto: bool) -> Option<&'static str> {
        Some(match self {
            Self::Switch => {
                if on {
                    "1"
                } else {
                    ""
                }
            }
            Self::SwitchAuto => {
                if auto {
                    ""
                } else if on {
                    "1"
                } else {
                    "0"
                }
            }
            Self::SwitchOn => {
                if on {
                    ""
                } else {
                    "0"
                }
            }
            Self::SwitchOff => {
                if on {
                    ""
                } else {
                    "1"
                }
            }
            _ => return None,
        })
    }
}

/// The parameters of a slider.
#[derive(Debug, Clone, PartialEq)]
pub struct SliderParams {
    pub from: f32,
    pub to: f32,
    pub step: f32,
    /// `slider` only: the value shown when none is stored.
    pub default: Option<f32>,
    pub suffix: String,
}

impl SliderParams {
    /// `from to step [default] suffix` (space separated, missing ones
    /// default to `0 100 1 0 ""`).
    pub fn parse(parameters: &str, auto: bool) -> Self {
        let tokens: Vec<&str> = if parameters.is_empty() {
            Vec::new()
        } else {
            parameters.split(' ').collect()
        };
        let num = |i: usize, d: f32| tokens.get(i).map_or(d, |t| to_float(t));
        let suffix_at = if auto { 3 } else { 4 };
        Self {
            from: num(0, 0.0),
            to: num(1, 100.0),
            step: num(2, 1.0),
            default: (!auto).then(|| num(3, 0.0)),
            suffix: tokens
                .get(suffix_at)
                .map_or_else(String::new, |s| (*s).to_owned()),
        }
    }

    /// The value shown for a stored value (`None`: AUTO).
    pub fn value_of(&self, stored: &str) -> Option<f32> {
        if stored.is_empty() {
            self.default
        } else {
            Some(to_float(stored))
        }
    }

    /// The stored form of a value (`std::to_string(float)`: `"%f"`).
    pub fn stored(value: f32) -> String {
        format!("{value:.6}")
    }
}

/// The key a feature's value is stored under for `config_name` (`global`,
/// `<system>` or `<system>["<rom>"]`): `<config_name>.<value>`, or the
/// value itself for a `global.` value in the global settings.
pub fn storage_name(config_name: &str, value: &str) -> String {
    if config_name == "global" && value.starts_with("global.") {
        return value.to_owned();
    }
    format!("{config_name}.{value}")
}

/// The value a game or system option inherits ("Current setting: X"): the
/// system's for a game, else the global one, when set (neither empty nor
/// `auto`) and different from `stored`; `""` otherwise.
pub fn inherited_value(storage_name: &str, stored: &str) -> String {
    let mut inherited = String::new();
    if storage_name.starts_with("global.") {
        return inherited;
    }

    let mut system_setting = Cow::Borrowed(storage_name);
    let mut query_system_setting = false;

    // Look if we are using a "per-game" setting, then compute the system
    // setting name
    if let Some(start) = storage_name.find("[\"")
        && let Some(end) = storage_name.find("\"]")
    {
        system_setting = Cow::Owned(format!(
            "{}{}",
            &storage_name[..start],
            &storage_name[end + 2..]
        ));
        query_system_setting = true;
    }

    // First find the global option
    if let Some(dot) = system_setting.find('.') {
        let global = system_conf::get(&format!("global.{}", &system_setting[dot + 1..]));
        if !global.is_empty() && global != "auto" && global != stored {
            inherited = global;
        }
    }

    // Then take the system option
    if query_system_setting {
        let system = system_conf::get(&system_setting);
        if !system.is_empty() && system != "auto" && system != stored {
            inherited = system;
        }
    }

    inherited
}

// ---------------------------------------------------------------------------
// The catalog
// ---------------------------------------------------------------------------

/// `SystemFeature`: what an emulator or core has on one system.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SystemFeatures {
    pub name: String,
    pub flags: Flags,
    /// Indices into the catalog ([`CustomFeatures::feature`]).
    pub features: Vec<u32>,
}

/// `CoreData` (the `es_features.cfg` part).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CoreFeatures {
    pub name: String,
    pub flags: Flags,
    pub features: Vec<u32>,
    pub systems: Vec<SystemFeatures>,
}

/// `EmulatorData` (the `es_features.cfg` part).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EmulatorFeatures {
    pub name: String,
    pub flags: Flags,
    pub features: Vec<u32>,
    pub cores: Vec<CoreFeatures>,
    pub systems: Vec<SystemFeatures>,
}

/// The loaded catalog.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CustomFeatures {
    /// Every definition, once.
    defs: Vec<Feature>,
    /// `SharedFeatures`.
    shared: Vec<u32>,
    /// `GlobalFeatures`, sorted by `order`.
    global: Vec<u32>,
    /// `EmulatorFeatures`, by name.
    emulators: BTreeMap<String, EmulatorFeatures>,
}

impl CustomFeatures {
    /// A definition.
    pub fn feature(&self, index: u32) -> &Feature {
        &self.defs[index as usize]
    }

    /// The number of definitions held.
    #[cfg(test)]
    pub fn definition_count(&self) -> usize {
        self.defs.len()
    }

    /// `SharedFeatures`.
    #[cfg(test)]
    pub fn shared_features(&self) -> impl Iterator<Item = &Feature> + '_ {
        self.shared.iter().map(|&i| self.feature(i))
    }

    /// `GlobalFeatures`, sorted by `order`.
    pub fn global_features(&self) -> impl Iterator<Item = &Feature> + '_ {
        self.global.iter().map(|&i| self.feature(i))
    }

    /// `hasGlobalFeature`: a global feature `name` or `global.<name>`.
    pub fn has_global_feature(&self, name: &str) -> bool {
        self.global_features()
            .any(|f| f.value == name || f.value.strip_prefix("global.").is_some_and(|v| v == name))
    }

    /// The emulators, by name.
    #[cfg(test)]
    pub fn emulators(&self) -> impl Iterator<Item = &EmulatorFeatures> + '_ {
        self.emulators.values()
    }

    /// An emulator; `lr-*` emulators are `libretro`.
    pub fn emulator(&self, name: &str) -> Option<&EmulatorFeatures> {
        let name = if name.starts_with("lr-") {
            "libretro"
        } else {
            name
        };
        self.emulators.get(name)
    }

    /// `SystemData::getCustomFeatures(emulator, core)` (with
    /// `loadFeatures`): the emulator's features, its features on `system`,
    /// the core's, the core's on `system`, stable-sorted by `order`.
    /// `emulator` and `core` are the resolved names (not `auto`).
    pub fn features_for(&self, system: &str, emulator: &str, core: &str) -> Vec<&Feature> {
        let mut ret: Vec<&Feature> = Vec::new();
        let Some(emul) = self.emulator(emulator) else {
            return ret;
        };
        ret.extend(emul.features.iter().map(|&i| self.feature(i)));
        for sys in emul.systems.iter().filter(|s| s.name == system) {
            ret.extend(sys.features.iter().map(|&i| self.feature(i)));
        }
        for c in emul.cores.iter().filter(|c| c.name == core) {
            ret.extend(c.features.iter().map(|&i| self.feature(i)));
            for sys in c.systems.iter().filter(|s| s.name == system) {
                ret.extend(sys.features.iter().map(|&i| self.feature(i)));
            }
        }
        ret.sort_by_key(|f| f.order);
        ret
    }

    /// The flags of an emulator and of one of its cores on `system`.
    pub fn flags_for(&self, system: &str, emulator: &str, core: &str) -> (Flags, Flags) {
        let Some(emul) = self.emulator(emulator) else {
            return (Flags::NONE, Flags::NONE);
        };
        let mut emul_flags = emul.flags;
        for sys in emul.systems.iter().filter(|s| s.name == system) {
            emul_flags |= sys.flags;
        }
        let mut core_flags = Flags::NONE;
        for c in emul.cores.iter().filter(|c| c.name == core) {
            core_flags |= c.flags;
            for sys in c.systems.iter().filter(|s| s.name == system) {
                core_flags |= sys.flags;
            }
        }
        (emul_flags, core_flags)
    }

    /// `SystemData::isFeatureSupported`: the core has it, else the
    /// emulator.
    pub fn is_feature_supported(
        &self,
        system: &str,
        emulator: &str,
        core: &str,
        flag: Flags,
    ) -> bool {
        let (emul, core) = self.flags_for(system, emulator, core);
        core.contains(flag) || emul.contains(flag)
    }

    /// `SystemData::hasFeatures` for one emulator and the cores the
    /// system declares for it: any flag or feature on `system`.
    pub fn has_features(&self, system: &str, emulator: &str, cores: &[&str]) -> bool {
        let Some(emul) = self.emulator(emulator) else {
            return false;
        };
        let on_system = |s: &SystemFeatures| s.name == system;
        if !emul.flags.is_none()
            || !emul.features.is_empty()
            || emul
                .systems
                .iter()
                .filter(|s| on_system(s))
                .any(|s| !s.flags.is_none() || !s.features.is_empty())
        {
            return true;
        }
        emul.cores
            .iter()
            .filter(|c| cores.contains(&c.name.as_str()))
            .any(|c| {
                !c.flags.is_none()
                    || !c.features.is_empty()
                    || c.systems
                        .iter()
                        .filter(|s| on_system(s))
                        .any(|s| !s.flags.is_none() || !s.features.is_empty())
            })
    }

    /// Parses a catalog (no overlay). `None` when it is not a catalog.
    #[cfg(test)]
    pub fn parse(xml: &str) -> Option<Self> {
        let mut doc = XmlDocument::new();
        let res = doc.load_string(xml);
        if !res.ok() {
            log::error!("Could not parse {FILE_NAME} file!");
            log::error!("{}", res.description());
            return None;
        }
        let Some(root) = doc.child("features") else {
            log::error!("{FILE_NAME} is missing the <features> tag!");
            return None;
        };
        Some(Self::build(root, &[]))
    }

    /// `loadEsFeaturesFile`: `<user_dir>/es_features.cfg`, else
    /// `<system_dir>/es_features.cfg`, with the `es_features_*.cfg`
    /// overlays of both folders (in name order). `None` when there is no
    /// catalog.
    pub fn load(user_dir: &str, system_dir: &str) -> Option<Self> {
        // a plain `stat`, not ES's cached `exists`: after `invalidate` a
        // file added since the last load is found
        let exists = |p: &str| std::fs::metadata(p).is_ok();
        let mut path = format!("{user_dir}/{FILE_NAME}");
        if !exists(&path) {
            path = format!("{system_dir}/{FILE_NAME}");
        }
        if !exists(&path) {
            return None;
        }

        let mut doc = XmlDocument::new();
        let res = doc.load_file(&path);
        if !res.ok() {
            log::error!("Could not parse {FILE_NAME} file!");
            log::error!("{}", res.description());
            return None;
        }
        let Some(root) = doc.child("features") else {
            log::error!("{FILE_NAME} is missing the <features> tag!");
            return None;
        };

        // loadAdditionnalFeatures: es_features_*.cfg of both folders
        let mut overlays: Vec<XmlDocument> = Vec::new();
        let mut dirs = vec![user_dir];
        if system_dir != user_dir {
            dirs.push(system_dir);
        }
        for dir in dirs {
            for custom_path in fs::get_dir_content(dir, false) {
                let file_name = fs::get_file_name(&custom_path);
                if fs::get_extension(&custom_path) != ".cfg"
                    || !file_name.starts_with(OVERLAY_PREFIX)
                {
                    continue;
                }
                let mut overlay = XmlDocument::new();
                if !overlay.load_file(&custom_path).ok() {
                    log::error!("Could not parse {file_name} file!");
                    continue;
                }
                if overlay.child("features").is_none() {
                    log::error!("{file_name} is missing the <features> tag !");
                    continue;
                }
                overlays.push(overlay);
            }
        }
        let overlay_roots: Vec<XmlNode<'_>> = overlays
            .iter()
            .filter_map(|d| d.child("features"))
            .collect();

        let ret = Self::build(root, &overlay_roots);
        log::info!(
            "Loaded {path} ({} overlays, {} features, {} emulators)",
            overlay_roots.len(),
            ret.defs.len(),
            ret.emulators.len()
        );
        Some(ret)
    }

    /// Builds the catalog from the `<features>` root and the overlays'.
    fn build(root: XmlNode<'_>, overlays: &[XmlNode<'_>]) -> Self {
        // the overlays are merged into the main file's lists: shared and
        // global features replace those with the same `value`, emulators
        // are appended
        let mut shared = root.child("sharedFeatures").map(Container::of);
        let mut global = root.child("globalFeatures").map(Container::of);
        let mut emulators: Vec<XmlNode<'_>> = root.children_named("emulator").collect();
        for overlay in overlays {
            if let Some(add) = overlay.child("sharedFeatures") {
                match &mut shared {
                    Some(c) => c.import(add, "feature"),
                    None => shared = Some(Container::of(add)),
                }
            }
            if let Some(add) = overlay.child("globalFeatures") {
                match &mut global {
                    Some(c) => {
                        c.import(add, "sharedFeature");
                        c.import(add, "feature");
                    }
                    None => global = Some(Container::of(add)),
                }
            }
            emulators.extend(overlay.children_named("emulator"));
        }

        let mut b = Builder::default();
        if let Some(c) = &shared {
            b.shared = b.load_custom_features(c.features_attr, &c.children);
        }
        let mut global_list = match &global {
            Some(c) => b.load_custom_features(c.features_attr, &c.children),
            None => Vec::new(),
        };
        // std::stable_sort on order
        global_list.sort_by_key(|&i| b.defs[i as usize].order);

        let mut emulator_map: BTreeMap<String, EmulatorFeatures> = BTreeMap::new();
        for emulator in emulators {
            b.load_emulator(emulator, &mut emulator_map);
        }

        Self {
            defs: b.defs,
            shared: b.shared,
            global: global_list,
            emulators: emulator_map,
        }
    }
}

/// The children of a feature list node (`<sharedFeatures>`,
/// `<globalFeatures>`), as merged with the overlays.
struct Container<'d> {
    features_attr: Option<&'d str>,
    children: Vec<XmlNode<'d>>,
}

impl<'d> Container<'d> {
    /// A node's `features` attribute and its children (those of its
    /// `<features>` child when it has one).
    fn of(node: XmlNode<'d>) -> Self {
        let list = node.child("features").unwrap_or(node);
        Self {
            features_attr: attr(node, "features"),
            children: list.children().filter(|c| c.is_element()).collect(),
        }
    }

    /// `importXmlElements(from, element, to, "value")`: each `element`
    /// child of `from` with a `value` replaces the one with the same
    /// `value`, appended at the end; one without `value` is skipped.
    ///
    /// Batocera bug fixed: Batocera's removal (`node.remove_child(node)`)
    /// removed nothing, so the overlay's definition was added after the
    /// original, which kept winning the lookups.
    fn import(&mut self, from: XmlNode<'d>, element: &str) {
        for node in from.children_named(element) {
            let Some(value) = attr(node, "value").filter(|v| !v.is_empty()) else {
                continue;
            };
            if let Some(pos) = self
                .children
                .iter()
                .position(|c| c.name() == element && attr(*c, "value") == Some(value))
            {
                self.children.remove(pos);
            }
            self.children.push(node);
        }
    }
}

/// The definitions being loaded.
#[derive(Default)]
struct Builder {
    defs: Vec<Feature>,
    shared: Vec<u32>,
}

impl Builder {
    fn push(&mut self, feature: Feature) -> u32 {
        self.defs.push(feature);
        (self.defs.len() - 1) as u32
    }

    fn shared_by(&self, key: impl Fn(&Feature) -> bool) -> Option<u32> {
        self.shared
            .iter()
            .copied()
            .find(|&i| key(&self.defs[i as usize]))
    }

    fn is_shared_value(&self, value: &str) -> bool {
        self.shared_by(|f| f.value == value).is_some()
    }

    fn flags(&self, node: XmlNode<'_>) -> Flags {
        attr(node, "features").map_or(Flags::NONE, |f| {
            Flags::parse(f, |v| self.is_shared_value(v))
        })
    }

    /// `loadCustomFeatures(node)`.
    fn load_node(&mut self, node: XmlNode<'_>) -> Vec<u32> {
        let list = node.child("features").unwrap_or(node);
        let children: Vec<XmlNode<'_>> = list.children().filter(|c| c.is_element()).collect();
        self.load_custom_features(attr(node, "features"), &children)
    }

    /// `loadCustomFeatures`: the shared features named by `features`, then
    /// each `<sharedFeature>` and `<feature>` child.
    fn load_custom_features(
        &mut self,
        features: Option<&str>,
        children: &[XmlNode<'_>],
    ) -> Vec<u32> {
        let mut ret = Vec::new();

        if let Some(features) = features {
            for name in features.split(',') {
                let value = name.trim();
                if let Some(i) = self.shared_by(|f| f.value == value) {
                    ret.push(i);
                }
            }
        }

        for &node in children {
            let name = node.name();
            if name == "sharedFeature" {
                let mut found = attr(node, "name").and_then(|n| self.shared_by(|f| f.name == n));
                if found.is_none()
                    && let Some(v) = attr(node, "value")
                {
                    found = self.shared_by(|f| f.value == v);
                }
                if let Some(i) = found {
                    ret.push(self.override_shared(i, node));
                }
                continue;
            }

            if name != "feature" {
                continue;
            }
            let Some(feature_name) = attr(node, "name") else {
                continue;
            };

            let mut feat = Feature {
                name: feature_name.to_owned(),
                ..Feature::default()
            };
            read_attrs(&mut feat, node);
            if let Some(d) = attr(node, "description") {
                feat.description = d.to_owned();
            }
            feat.value = match attr(node, "value") {
                Some(v) => v.to_owned(),
                None => feat.name.replace(' ', "_"),
            };

            for choice in node.children_named("choice") {
                let Some(choice_name) = attr(choice, "name") else {
                    continue;
                };
                feat.choices.push(Choice {
                    name: choice_name.to_owned(),
                    value: match attr(choice, "value") {
                        Some(v) => v.to_owned(),
                        None => choice_name.replace(' ', "_"),
                    },
                });
            }

            if !feat.choices.is_empty() || !feat.preset.is_empty() {
                ret.push(self.push(feat));
            }
        }

        ret
    }

    /// A shared feature as a `<sharedFeature>` uses it: the same definition
    /// unless it overrides an attribute.
    fn override_shared(&mut self, index: u32, node: XmlNode<'_>) -> u32 {
        let overrides = [
            "submenu",
            "preset",
            "preset-parameters",
            "group",
            "order",
            "requires",
        ];
        if !overrides.iter().any(|a| node.attribute(a).is_some()) {
            return index;
        }
        let mut cs = self.defs[index as usize].clone();
        read_attrs(&mut cs, node);
        self.push(cs)
    }

    /// One `<emulator>` element.
    fn load_emulator(
        &mut self,
        emulator: XmlNode<'_>,
        map: &mut BTreeMap<String, EmulatorFeatures>,
    ) {
        let Some(names) = attr(emulator, "name") else {
            return;
        };
        let custom = self.load_node(emulator);
        let mut flags = self.flags(emulator);
        // Watch if autosave is provided as shared. Batocera bug fixed: a
        // `features` attribute replaced this flag instead of adding to it.
        if self.has_value(&custom, "autosave") {
            flags |= Flags::AUTOSAVE;
        }
        let merge = attr(emulator, "features").is_some() || !custom.is_empty();

        let cores_node = emulator.child("cores").unwrap_or(emulator);
        let cores: Vec<_> = cores_node
            .children_named("core")
            .filter_map(|n| {
                let names = attr(n, "name")?;
                let custom = self.load_node(n);
                let mut flags = self.flags(n);
                if self.has_value(&custom, "autosave") {
                    flags |= Flags::AUTOSAVE;
                }
                let systems_node = n.child("systems").unwrap_or(n);
                let systems: Vec<_> = systems_node
                    .children_named("system")
                    .filter_map(|s| {
                        let names = attr(s, "name")?;
                        let custom = self.load_node(s);
                        let mut flags = self.flags(s);
                        if self.has_value(&custom, "autosave") {
                            flags |= Flags::AUTOSAVE;
                        }
                        // a core's system entry without anything is skipped
                        (!flags.is_none() || !custom.is_empty()).then_some((names, flags, custom))
                    })
                    .collect();
                Some((names, flags, custom, systems))
            })
            .collect();

        let systems_node = emulator.child("systems").unwrap_or(emulator);
        let systems: Vec<_> = systems_node
            .children_named("system")
            .filter_map(|s| {
                let names = attr(s, "name")?;
                Some((names, self.flags(s), self.load_node(s)))
            })
            .collect();

        for emulator_name in names.split(',').map(str::trim) {
            let emul = map
                .entry(emulator_name.to_owned())
                .or_insert_with(|| EmulatorFeatures {
                    name: emulator_name.to_owned(),
                    ..EmulatorFeatures::default()
                });
            if merge {
                emul.flags |= flags;
                emul.features.extend_from_slice(&custom);
            }

            for (core_names, core_flags, core_custom, core_systems) in &cores {
                for core_name in core_names.split(',').map(str::trim) {
                    let mut found = false;
                    for core in emul.cores.iter_mut().filter(|c| c.name == core_name) {
                        found = true;
                        core.flags |= *core_flags;
                        core.features.extend_from_slice(core_custom);
                    }
                    if !found {
                        emul.cores.push(CoreFeatures {
                            name: core_name.to_owned(),
                            flags: *core_flags,
                            features: core_custom.clone(),
                            systems: Vec::new(),
                        });
                    }

                    for (system_names, sys_flags, sys_custom) in core_systems {
                        for system_name in system_names.split(',').map(str::trim) {
                            for core in emul.cores.iter_mut().filter(|c| c.name == core_name) {
                                merge_system(
                                    &mut core.systems,
                                    system_name,
                                    *sys_flags,
                                    sys_custom,
                                );
                            }
                        }
                    }
                }
            }

            for (system_names, sys_flags, sys_custom) in &systems {
                for system_name in system_names.split(',').map(str::trim) {
                    merge_system(&mut emul.systems, system_name, *sys_flags, sys_custom);
                }
            }
        }
    }

    fn has_value(&self, list: &[u32], value: &str) -> bool {
        list.iter().any(|&i| self.defs[i as usize].value == value)
    }
}

/// Adds a system entry's flags and features to the one with that name, or
/// appends it.
fn merge_system(systems: &mut Vec<SystemFeatures>, name: &str, flags: Flags, features: &[u32]) {
    let mut found = false;
    for sys in systems.iter_mut().filter(|s| s.name == name) {
        found = true;
        sys.flags |= flags;
        sys.features.extend_from_slice(features);
    }
    if !found {
        systems.push(SystemFeatures {
            name: name.to_owned(),
            flags,
            features: features.to_vec(),
        });
    }
}

/// The attributes a `<feature>` and a `<sharedFeature>` both set.
fn read_attrs(feat: &mut Feature, node: XmlNode<'_>) {
    if let Some(v) = attr(node, "submenu") {
        feat.submenu = v.to_owned();
    }
    if let Some(v) = attr(node, "preset") {
        feat.preset = v.to_owned();
    }
    if let Some(v) = attr(node, "preset-parameters") {
        feat.preset_parameters = v.to_owned();
    }
    if let Some(v) = attr(node, "group") {
        feat.group = v.to_owned();
    }
    if let Some(v) = attr(node, "order") {
        feat.order = to_integer(v);
    }
    if let Some(v) = attr(node, "requires") {
        feat.required_setting = v.to_owned();
    }
}

fn attr<'a>(node: XmlNode<'a>, name: &str) -> Option<&'a str> {
    node.attribute(name).map(|a| a.value())
}

/// Batocera's `Utils::String::toFloat`: as [`to_integer`], with decimals.
fn to_float(s: &str) -> f32 {
    let s = s.trim_start_matches(' ');
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let int_end = rest.find(['.', ' ']).unwrap_or(rest.len());
    let mut value: i64 = 0;
    for b in rest[..int_end].bytes() {
        if !b.is_ascii_digit() {
            return 0.0;
        }
        value = value.wrapping_mul(10).wrapping_add(i64::from(b - b'0'));
    }
    let mut ret = value as f32;
    if rest[int_end..].starts_with('.') {
        let dec = &rest[int_end + 1..];
        let dec = &dec[..dec.find(' ').unwrap_or(dec.len())];
        let (mut decimal, mut weight): (i64, i64) = (0, 1);
        for b in dec.bytes() {
            if !b.is_ascii_digit() {
                return 0.0;
            }
            decimal = decimal.wrapping_mul(10).wrapping_add(i64::from(b - b'0'));
            weight = weight.wrapping_mul(10);
        }
        ret = value as f32 + decimal as f32 / weight as f32;
    }
    if neg { -ret } else { ret }
}

// ---------------------------------------------------------------------------
// The loaded catalog
// ---------------------------------------------------------------------------

/// The catalog of a configuration folder (`None`: no catalog).
type Cached = (String, Option<Arc<CustomFeatures>>);

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

/// The catalog (Batocera's `CustomFeatures::FeaturesLoaded` is
/// `get().is_some()`): loaded on the first call, again after
/// [`invalidate`] or when the configuration folder changed.
///
/// The cache stays locked while the catalog loads: the system loaders,
/// running in parallel, ask for it at the same time, and the first one
/// loads it for all of them (once per load, like Batocera); the others
/// wait for that catalog instead of each parsing the file.
pub fn get() -> Option<Arc<CustomFeatures>> {
    test_lock::assert_read("custom_features::get");
    let user_dir = paths::get().user_emulation_station.clone();
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((dir, catalog)) = &*cache
        && *dir == user_dir
    {
        return catalog.clone();
    }
    // Batocera's catalog is in its program folder on a Batocera installation
    let system_dir = if crate::core::installation::is_batocera() {
        paths::get().emulation_station.clone()
    } else {
        SYSTEM_DIR.to_owned()
    };
    let catalog = CustomFeatures::load(&user_dir, &system_dir).map(Arc::new);
    *cache = Some((user_dir, catalog.clone()));
    catalog
}

/// Forgets the loaded catalog (systems reloaded, file changed): the next
/// [`get`] reads it again.
pub fn invalidate() {
    *CACHE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// `SystemData::isFeatureSupported`: true for anything when there is no
/// catalog, as Batocera.
pub fn is_feature_supported(system: &str, emulator: &str, core: &str, flag: Flags) -> bool {
    match get() {
        Some(c) => c.is_feature_supported(system, emulator, core, flag),
        None => true,
    }
}

// ---------------------------------------------------------------------------
// Delivery
// ---------------------------------------------------------------------------

/// Every option of a game, by key: the `global.<key>` values, replaced by
/// the `<system>.<key>` ones, replaced by the
/// `<system>["<rom file>"].<key>` ones (empty and `auto` values skipped).
/// `system` is the game's own system. Reads the settings only.
pub fn game_options(system: &str, game_path: &str) -> Vec<(String, String)> {
    let game = system_conf::configuration_name(system, game_path);
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for prefix in [
        "global.".to_owned(),
        format!("{system}."),
        format!("{game}."),
    ] {
        for key in system_conf::keys_starting_with(&prefix) {
            let value = system_conf::get(&key);
            if value.is_empty() || value == "auto" {
                continue;
            }
            map.insert(key[prefix.len()..].to_owned(), value);
        }
    }
    map.into_iter().collect()
}

/// The game's value of one option (`""` when unset or `auto`).
pub fn option_value(system: &str, game_path: &str, key: &str) -> String {
    let value = system_conf::get_current_game_setting(system, game_path, key);
    if value == "auto" {
        String::new()
    } else {
        value
    }
}

/// The RetroArch config text of the `retroarch.<key>` options:
/// `<key> = "<value>"` lines. A key that is not a RetroArch key
/// (`[A-Za-z0-9_]`) or a value RetroArch cannot read (`"`, line break) is
/// skipped.
pub fn retroarch_config(options: &[(String, String)]) -> String {
    let mut out = String::from("# Written by MiSTerStation for this launch\n");
    for (key, value) in options {
        let Some(key) = key.strip_prefix(RETROARCH_PREFIX) else {
            continue;
        };
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            log::warn!("RetroArch option \"{key}\" is not a RetroArch key: skipped");
            continue;
        }
        if value.contains(['"', '\n', '\r']) {
            log::warn!("RetroArch option \"{key}\": value \"{value}\" cannot be written: skipped");
            continue;
        }
        out.push_str(key);
        out.push_str(" = \"");
        out.push_str(value);
        out.push_str("\"\n");
    }
    out
}

/// Where the RetroArch config file of a launch is written (the temporary
/// folder: RAM on MiSTer and most Linux systems).
pub fn retroarch_config_path() -> PathBuf {
    std::env::temp_dir().join(RETROARCH_CONFIG_FILE)
}

/// The MGL options of a game: each `mister.<label>` option, or
/// `mister.<page>::<label>`, is `<option name="<label>" value="<value>"
/// [page="<page>"]/>`.
pub fn mister_options(system: &str, game_path: &str) -> Vec<MglOption> {
    mgl_options_of(&game_options(system, game_path))
}

/// The MGL options among `options` (see [`mister_options`]).
pub fn mgl_options_of(options: &[(String, String)]) -> Vec<MglOption> {
    options
        .iter()
        .filter_map(|(key, value)| {
            let rest = key.strip_prefix(MISTER_PREFIX)?;
            let (page, name) = match rest.split_once(MISTER_PAGE_SEPARATOR) {
                Some((page, name)) => (Some(page.to_owned()), name),
                None => (None, rest),
            };
            Some(MglOption {
                name: name.to_owned(),
                value: value.clone(),
                page,
                default: false,
            })
        })
        .collect()
}

/// Expands the option placeholders of a `<command>` for a game:
///
/// * `%RETROARCHCONFIG%`: writes [`retroarch_config`] of the game's
///   options to [`retroarch_config_path`] and puts the path;
/// * `%OPTION:<key>%`: the game's value of `<key>` ([`option_value`]),
///   quoted for the shell; nothing when unset.
///
/// Values put in the command are not expanded again. A command without
/// these placeholders is returned as is: nothing is read or written.
/// `system` is the game's own system (the source system of a collection
/// entry).
pub fn expand_command<'a>(command: &'a str, system: &str, game_path: &str) -> Cow<'a, str> {
    let has_options = command.contains(OPTION_TAG);
    let has_retroarch = command.contains(RETROARCH_CONFIG_TAG);
    if !has_options && !has_retroarch {
        return Cow::Borrowed(command);
    }

    let mut out = command.to_owned();
    if has_retroarch {
        let path = retroarch_config_path();
        let text = retroarch_config(&game_options(system, game_path));
        if let Err(e) = std::fs::write(&path, text) {
            log::error!("Could not write {}: {e}", path.display());
        }
        out = out.replace(RETROARCH_CONFIG_TAG, &shell_quote(&path.to_string_lossy()));
    }
    if has_options {
        out = expand_option_tags(&out, |key| option_value(system, game_path, key));
    }
    Cow::Owned(out)
}

/// Replaces each `%OPTION:<key>%` (a key without spaces) by
/// `shell_quote(lookup(key))`, left to right; inserted text is not
/// scanned again.
pub fn expand_option_tags(command: &str, mut lookup: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(i) = rest.find(OPTION_TAG) {
        out.push_str(&rest[..i]);
        let after = &rest[i + OPTION_TAG.len()..];
        match after.find('%') {
            Some(j) if j > 0 && !after[..j].contains(char::is_whitespace) => {
                out.push_str(&shell_quote(&lookup(&after[..j])));
                rest = &after[j + 1..];
            }
            _ => {
                out.push_str(OPTION_TAG);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A value as one shell word: as is when it only has safe characters,
/// else in single quotes; nothing for an empty value (the argument
/// disappears).
pub fn shell_quote(value: &str) -> Cow<'_, str> {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"_./:=,+@%-".contains(&b);
    if value.bytes().all(safe) {
        return Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for c in value.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::settings;
    use crate::test_support::TempHome;

    /// The test lock and settings from an empty home.
    struct Env(TempHome);

    impl Env {
        fn new() -> Self {
            let home = TempHome::new();
            settings::reset();
            Self(home)
        }

        fn es_dir(&self) -> std::path::PathBuf {
            self.0.es_dir()
        }
    }

    const CATALOG: &str = r#"<?xml version="1.0"?>
<features>
  <sharedFeatures>
    <feature name="SMOOTH GAMES" value="smooth" preset="switchauto" group="VIDEO"/>
    <feature name="RATIO" value="ratio" order="5">
      <choice name="4/3" value="4/3"/>
      <choice name="16 9"/>
    </feature>
    <feature name="No choices"/>
    <feature name="AUTO SAVE" value="autosave" preset="switch"/>
  </sharedFeatures>
  <globalFeatures features="smooth">
    <feature name="Late" value="late" order="9" preset="input"/>
    <sharedFeature value="ratio" order="1"/>
    <feature name="Early One" order="-1" preset="hidden"/>
  </globalFeatures>
  <emulator name="libretro, retroarch" features="netplay, ratio, rewind">
    <feature name="EMU OPT" value="emu" preset="switch"/>
    <cores>
      <core name="snes9x, bsnes" features="cheevos">
        <sharedFeature name="SMOOTH GAMES" submenu="VIDEO OPTIONS"/>
        <systems>
          <system name="satellaview" features="autosave"/>
          <system name="snes"/>
        </systems>
      </core>
      <core name="fceumm">
        <feature name="PALETTE" value="fceumm_palette" order="2">
          <choice name="Default"/>
          <choice name="Real" value="real"/>
        </feature>
      </core>
    </cores>
    <systems>
      <system name="snes, sfc">
        <feature name="SYS OPT" value="sysopt" order="1" preset="switchon"/>
      </system>
    </systems>
  </emulator>
  <emulator name="libretro">
    <cores><core name="snes9x" features="padtokeyboard"/></cores>
  </emulator>
  <emulator name="dolphin">
    <sharedFeature value="autosave"/>
  </emulator>
</features>"#;

    fn names(features: &[&Feature]) -> Vec<String> {
        features.iter().map(|f| f.name.clone()).collect()
    }

    #[test]
    fn flags_parse_and_shared_override() {
        let f = Flags::parse("netplay, ratio ,rewind,joystick2pad,unknown", |_| false);
        assert_eq!(
            f,
            Flags::NETPLAY | Flags::RATIO | Flags::REWIND | Flags::PAD_TO_KEYBOARD
        );
        // a shared feature stands for "ratio", not for "netplay"
        let f = Flags::parse("netplay, ratio", |v| v == "ratio" || v == "netplay");
        assert_eq!(f, Flags::NETPLAY);
        assert!(Flags::ALL.contains(Flags::VIDEOFILTERS));
        assert!(Flags::NONE.is_none());
    }

    #[test]
    fn shared_and_global_features() {
        let c = CustomFeatures::parse(CATALOG).unwrap();
        // "No choices" has neither choices nor preset: dropped
        let shared: Vec<_> = c.shared_features().map(|f| f.value.as_str()).collect();
        assert_eq!(shared, ["smooth", "ratio", "autosave"]);
        let ratio = c.shared_features().nth(1).unwrap();
        assert_eq!(ratio.choices[1].value, "16_9");
        assert_eq!(ratio.order, 5);

        // features attribute, then children; stable-sorted by order
        let global: Vec<_> = c
            .global_features()
            .map(|f| (f.value.as_str(), f.order))
            .collect();
        assert_eq!(
            global,
            [("Early_One", -1), ("smooth", 0), ("ratio", 1), ("late", 9)]
        );
        assert!(c.has_global_feature("late"));
        assert!(!c.has_global_feature("nothing"));
    }

    #[test]
    fn shared_definitions_are_stored_once() {
        let c = CustomFeatures::parse(CATALOG).unwrap();
        // smooth, ratio, autosave (shared), late, ratio with order
        // (override), early, emu, smooth with submenu (override), palette,
        // sysopt
        assert_eq!(c.definition_count(), 10);
        let libretro = c.emulator("libretro").unwrap();
        let retroarch = c.emulator("retroarch").unwrap();
        // the same definitions for both names
        assert_eq!(libretro.features, retroarch.features);
    }

    #[test]
    fn emulator_core_and_system_features() {
        let c = CustomFeatures::parse(CATALOG).unwrap();
        let emul = c.emulator("lr-snes9x").unwrap();
        assert_eq!(emul.name, "libretro");
        assert_eq!(emul.flags, Flags::NETPLAY | Flags::REWIND);
        // the second <emulator name="libretro"> merged into the first
        let snes9x = emul.cores.iter().find(|c| c.name == "snes9x").unwrap();
        assert_eq!(snes9x.flags, Flags::CHEEVOS | Flags::PAD_TO_KEYBOARD);
        // the core's "snes" entry has nothing: skipped
        assert_eq!(snes9x.systems.len(), 1);
        assert_eq!(snes9x.systems[0].name, "satellaview");

        let f = c.features_for("snes", "libretro", "snes9x");
        // stable-sorted by order: EMU OPT and SMOOTH GAMES (0), SYS OPT (1),
        // RATIO (5)
        assert_eq!(names(&f), ["EMU OPT", "SMOOTH GAMES", "SYS OPT", "RATIO"]);
        assert_eq!(f[1].submenu, "VIDEO OPTIONS");
        assert_eq!(f[1].group, "VIDEO");
        let f = c.features_for("nes", "libretro", "fceumm");
        assert_eq!(names(&f), ["EMU OPT", "PALETTE", "RATIO"]);
        assert_eq!(f[1].choices[0].value, "Default");
        assert!(c.features_for("snes", "unknown", "").is_empty());

        assert!(c.is_feature_supported("satellaview", "libretro", "snes9x", Flags::AUTOSAVE));
        assert!(!c.is_feature_supported("snes", "libretro", "snes9x", Flags::AUTOSAVE));
        assert!(c.is_feature_supported("snes", "libretro", "snes9x", Flags::NETPLAY));
        assert!(!c.is_feature_supported("snes", "libretro", "snes9x", Flags::RATIO));
        // autosave given as a shared feature
        assert!(c.is_feature_supported("gc", "dolphin", "", Flags::AUTOSAVE));
        assert!(c.has_features("gc", "dolphin", &[]));
        assert!(c.has_features("nes", "libretro", &["fceumm"]));
        assert!(!c.has_features("nes", "unknown", &["x"]));
        let only_core = CustomFeatures::parse(
            r#"<features><emulator name="e"><core name="c" features="netplay"/></emulator></features>"#,
        )
        .unwrap();
        assert!(!only_core.has_features("s", "e", &[]));
        assert!(only_core.has_features("s", "e", &["c"]));
    }

    #[test]
    fn invalid_catalogs() {
        assert!(CustomFeatures::parse("<features").is_none());
        assert!(CustomFeatures::parse("<systemList/>").is_none());
        let empty = CustomFeatures::parse("<features/>").unwrap();
        assert_eq!(empty.definition_count(), 0);
        assert_eq!(empty.emulators().count(), 0);
    }

    #[test]
    fn numbers_as_batocera() {
        assert_eq!(to_float("1.5"), 1.5);
        assert_eq!(to_float("-0.25"), -0.25);
        assert_eq!(to_float("x"), 0.0);
        assert_eq!(to_float("2 3"), 2.0);
    }

    #[test]
    fn presets() {
        assert_eq!(Preset::parse(""), Preset::List);
        assert_eq!(Preset::parse("whatever"), Preset::List);
        assert_eq!(Preset::parse("switch_default_on"), Preset::SwitchOn);
        assert_eq!(Preset::parse("bezel"), Preset::Decorations);
        assert_eq!(Preset::Switch.switch_state("1"), Some((true, false)));
        assert_eq!(Preset::Switch.switch_value(false, false), Some(""));
        assert_eq!(Preset::SwitchAuto.switch_state(""), Some((false, true)));
        assert_eq!(Preset::SwitchAuto.switch_value(false, false), Some("0"));
        assert_eq!(Preset::SwitchAuto.switch_value(true, true), Some(""));
        assert_eq!(Preset::SwitchOn.switch_state(""), Some((true, false)));
        assert_eq!(Preset::SwitchOn.switch_value(false, false), Some("0"));
        assert_eq!(Preset::SwitchOff.switch_state(""), Some((true, false)));
        assert_eq!(Preset::SwitchOff.switch_value(false, false), Some("1"));
        assert_eq!(Preset::List.switch_state("1"), None);
    }

    #[test]
    fn sliders() {
        let p = SliderParams::parse("1 10 0.5 3 px", false);
        assert_eq!(p.from, 1.0);
        assert_eq!(p.to, 10.0);
        assert_eq!(p.step, 0.5);
        assert_eq!(p.default, Some(3.0));
        assert_eq!(p.suffix, "px");
        assert_eq!(p.value_of(""), Some(3.0));
        assert_eq!(p.value_of("2.5"), Some(2.5));
        let a = SliderParams::parse("0 4 1 x", true);
        assert_eq!(a.default, None);
        assert_eq!(a.suffix, "x");
        assert_eq!(a.value_of(""), None);
        let d = SliderParams::parse("", false);
        assert_eq!(
            (d.from, d.to, d.step, d.default),
            (0.0, 100.0, 1.0, Some(0.0))
        );
        assert_eq!(SliderParams::stored(50.0), "50.000000");
    }

    #[test]
    fn display_values() {
        let mut f = Feature {
            preset: "switchoff".into(),
            ..Feature::default()
        };
        assert_eq!(f.display_value("1"), "OFF");
        f.preset = "switchauto".into();
        assert_eq!(f.display_value("0"), "OFF");
        f.preset = String::new();
        f.choices = vec![Choice {
            name: "Real colors".into(),
            value: "real".into(),
        }];
        assert_eq!(f.display_value("real"), "REAL COLORS");
        assert_eq!(f.display_value("other"), "OTHER");
    }

    #[test]
    fn targets() {
        let f = |v: &str| Feature {
            value: v.into(),
            ..Feature::default()
        };
        assert_eq!(f("retroarch.video_smooth").target(), Target::RetroArch);
        assert_eq!(
            f("global.retroarch.rewind_enable").target(),
            Target::RetroArch
        );
        assert_eq!(f("retroarch_x").target(), Target::Command);
        assert_eq!(f("mister.Aspect ratio").target(), Target::Mister);
        assert_eq!(f("smooth").target(), Target::Command);
        assert!(!f("retroarch.x").is_offered(true));
        assert!(f("retroarch.x").is_offered(false));
        assert!(f("mister.x").is_offered(true));
        assert!(!f("mister.x").is_offered(false));
        assert!(f("x").is_offered(true));
    }

    #[test]
    fn storage_names() {
        assert_eq!(storage_name("global", "smooth"), "global.smooth");
        assert_eq!(storage_name("global", "global.ai"), "global.ai");
        assert_eq!(storage_name("snes", "global.ai"), "snes.global.ai");
        assert_eq!(
            storage_name("snes[\"a.zip\"]", "smooth"),
            "snes[\"a.zip\"].smooth"
        );
    }

    #[test]
    fn inherited_values_and_requirements() {
        let _env = Env::new();
        assert_eq!(inherited_value("snes.smooth", ""), "");
        system_conf::set("global.smooth", "1");
        assert_eq!(inherited_value("snes.smooth", ""), "1");
        assert_eq!(inherited_value("snes.smooth", "1"), "");
        assert_eq!(inherited_value("global.smooth", ""), "");
        system_conf::set("snes.smooth", "0");
        assert_eq!(inherited_value("snes[\"a.zip\"].smooth", ""), "0");
        assert_eq!(inherited_value("snes[\"a.zip\"].smooth", "0"), "1");

        let f = Feature {
            required_setting: "system.supported".into(),
            choices: vec![
                Choice {
                    name: "A".into(),
                    value: "a".into(),
                },
                Choice {
                    name: "B".into(),
                    value: "b".into(),
                },
            ],
            ..Feature::default()
        };
        assert!(!f.is_available());
        system_conf::set("system.supported", "b c");
        assert!(f.is_available());
        let values: Vec<_> = f
            .available_choices()
            .iter()
            .map(|c| c.value.clone())
            .collect();
        assert_eq!(values, ["b"]);
    }

    #[test]
    fn game_options_cascade() {
        let _env = Env::new();
        let game = "/roms/snes/Game.zip";
        system_conf::set("global.retroarch.video_smooth", "true");
        system_conf::set("global.shared", "g");
        system_conf::set("snes.shared", "s");
        system_conf::set("snes[\"Game.zip\"].shared", "x");
        system_conf::set("snes[\"Other.zip\"].other", "no");
        system_conf::set("nes.shared", "no");
        settings::set_string("snes.autoed", "auto");
        let opts = game_options("snes", game);
        assert_eq!(
            opts,
            [
                ("retroarch.video_smooth".to_owned(), "true".to_owned()),
                ("shared".to_owned(), "x".to_owned()),
            ]
        );
        assert_eq!(option_value("snes", game, "shared"), "x");
        assert_eq!(option_value("snes", game, "none"), "");
        settings::set_string("global.autoed", "auto");
        assert_eq!(option_value("snes", game, "autoed"), "");
    }

    #[test]
    fn retroarch_config_text() {
        let opts = vec![
            ("other".to_owned(), "1".to_owned()),
            ("retroarch.video_smooth".to_owned(), "true".to_owned()),
            ("retroarch.aspect_ratio_index".to_owned(), "22".to_owned()),
            ("retroarch.bad key".to_owned(), "1".to_owned()),
            ("retroarch.quoted".to_owned(), "a\"b".to_owned()),
        ];
        assert_eq!(
            retroarch_config(&opts),
            "# Written by MiSTerStation for this launch\n\
             video_smooth = \"true\"\n\
             aspect_ratio_index = \"22\"\n"
        );
    }

    #[test]
    fn mgl_options_from_keys() {
        let opts = vec![
            ("mister.Region".to_owned(), "NTSC".to_owned()),
            (
                "mister.Audio & Video::Aspect ratio".to_owned(),
                "Full Screen".to_owned(),
            ),
            ("retroarch.x".to_owned(), "1".to_owned()),
        ];
        let m = mgl_options_of(&opts);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].name, "Region");
        assert_eq!(m[0].page, None);
        assert_eq!(m[1].name, "Aspect ratio");
        assert_eq!(m[1].page.as_deref(), Some("Audio & Video"));
        assert_eq!(m[1].value, "Full Screen");
        assert!(!m[1].default);
    }

    #[test]
    fn shell_quoting() {
        assert_eq!(shell_quote("--fullscreen"), "--fullscreen");
        assert_eq!(shell_quote(""), "");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote("$(rm)"), "'$(rm)'");
    }

    #[test]
    fn option_tags() {
        let lookup = |k: &str| match k {
            "fs" => "--fullscreen".to_owned(),
            "name" => "My %OPTION:fs% Name".to_owned(),
            _ => String::new(),
        };
        assert_eq!(
            expand_option_tags(
                "emu %OPTION:fs% %OPTION:unset% -n %OPTION:name% %ROM%",
                lookup
            ),
            "emu --fullscreen  -n 'My %OPTION:fs% Name' %ROM%"
        );
        // not a tag: kept as is
        assert_eq!(expand_option_tags("a %OPTION:% b", lookup), "a %OPTION:% b");
        assert_eq!(
            expand_option_tags("a %OPTION:x y% %OPTION:fs", lookup),
            "a %OPTION:x y% %OPTION:fs"
        );
    }

    #[test]
    fn commands_without_placeholders_are_untouched() {
        // no lock needed: nothing is read
        let cmd = "retroarch -L core.so %ROM%";
        assert!(matches!(
            expand_command(cmd, "snes", "/r/a.zip"),
            Cow::Borrowed(c) if c == cmd
        ));
    }

    #[test]
    fn commands_with_placeholders() {
        let _env = Env::new();
        system_conf::set("snes.retroarch.video_smooth", "true");
        system_conf::set("snes.args", "-x 1");
        let cmd = "retroarch --appendconfig %RETROARCHCONFIG% %OPTION:args% %ROM%";
        let out = expand_command(cmd, "snes", "/r/a.zip");
        let path = retroarch_config_path();
        assert_eq!(
            out,
            format!(
                "retroarch --appendconfig {} '-x 1' %ROM%",
                shell_quote(&path.to_string_lossy())
            )
        );
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.ends_with("video_smooth = \"true\"\n"));
    }

    #[test]
    fn loaded_lazily_with_overlays() {
        let env = Env::new();
        invalidate();
        // no file: no catalog, every capability supported
        assert!(get().is_none());
        assert!(is_feature_supported(
            "snes",
            "libretro",
            "x",
            Flags::NETPLAY
        ));

        let dir = env.es_dir();
        std::fs::write(dir.join(FILE_NAME), CATALOG).unwrap();
        // the missing catalog is remembered until invalidated
        assert!(get().is_none());
        invalidate();
        let c = get().unwrap();
        assert!(Arc::ptr_eq(&c, &get().unwrap()));
        assert!(!is_feature_supported(
            "snes",
            "libretro",
            "snes9x",
            Flags::RATIO
        ));

        // overlays: shared/global replaced by value, emulators appended
        std::fs::write(
            dir.join("es_features_b.cfg"),
            r#"<features>
  <sharedFeatures>
    <feature name="RATIO 2" value="ratio"><choice name="1/1"/></feature>
    <feature name="Unkeyed"><choice name="x"/></feature>
  </sharedFeatures>
  <globalFeatures>
    <feature name="Late 2" value="late" preset="password"/>
  </globalFeatures>
  <emulator name="mame" features="ratio"/>
</features>"#,
        )
        .unwrap();
        std::fs::write(dir.join("es_features_a.cfg"), "<oops>").unwrap();
        std::fs::write(dir.join("es_features_c.txt"), "<features/>").unwrap();
        std::fs::write(dir.join("es_features_d.cfg"), "<other/>").unwrap();
        invalidate();
        let c = get().unwrap();
        let shared: Vec<_> = c.shared_features().map(|f| f.name.as_str()).collect();
        assert_eq!(shared, ["SMOOTH GAMES", "AUTO SAVE", "RATIO 2"]);
        let late = c.global_features().find(|f| f.value == "late").unwrap();
        assert_eq!(late.name, "Late 2");
        assert_eq!(late.kind(), Preset::Password);
        // the global sharedFeature resolved to the replacement
        let ratio = c.global_features().find(|f| f.value == "ratio").unwrap();
        assert_eq!(ratio.name, "RATIO 2");
        // mame: "ratio" is a shared feature, not a flag
        let mame = c.emulator("mame").unwrap();
        assert_eq!(mame.flags, Flags::NONE);
        assert_eq!(c.features_for("arcade", "mame", "")[0].name, "RATIO 2");
        invalidate();
    }

    #[test]
    fn loaded_once_by_parallel_callers() {
        // the system loaders ask for the catalog in parallel: one load for
        // all of them (each loaded its own copy, 4 parses of Batocera's
        // 483 KB file per load on the cabinet)
        let env = Env::new();
        std::fs::write(env.es_dir().join(FILE_NAME), CATALOG).unwrap();
        invalidate();
        let barrier = std::sync::Barrier::new(8);
        let catalogs: Vec<Arc<CustomFeatures>> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        barrier.wait();
                        get().unwrap()
                    })
                })
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert!(catalogs.iter().all(|c| Arc::ptr_eq(c, &catalogs[0])));
        assert!(Arc::ptr_eq(&catalogs[0], &get().unwrap()));
        invalidate();
    }

    #[test]
    fn retroarch_example_catalog() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/examples/retroarch/es_features.cfg"
        );
        let c = CustomFeatures::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(c.shared_features().count(), 19);
        assert_eq!(c.global_features().count(), 24);
        let system = c.features_for("snes", "lr-snes9x", "snes9x");
        assert_eq!(system.len(), 17);
        // stored once, referenced by the global list and the emulator
        assert_eq!(c.definition_count(), 19 + 5);
        let mut options = Vec::new();
        for f in c.global_features() {
            assert_eq!(f.target(), Target::RetroArch, "{}", f.value);
            assert!(!f.is_offered(true));
            assert!(f.kind() != Preset::List || !f.choices.is_empty());
            let value = f.choices.first().map_or("x", |ch| ch.value.as_str());
            options.push((f.value.clone(), value.to_owned()));
        }
        // every key is a valid RetroArch key: one line each
        assert_eq!(retroarch_config(&options).lines().count(), 1 + 24);
        // sorted by order, run-ahead in its submenu
        let orders: Vec<i32> = system.iter().map(|f| f.order).collect();
        assert!(orders.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(
            system
                .iter()
                .filter(|f| f.submenu == "LATENCY REDUCTION")
                .count(),
            4
        );
    }
}
