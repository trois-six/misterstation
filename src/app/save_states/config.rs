//! Batocera's `SaveStateConfigFile` (K1): where each emulator and core
//! keeps its save states and how their files are named, read from
//! `es_savestates.cfg`. Re-implemented from Batocera's behavior; not part
//! of RetroPie ES.
//!
//! ```xml
//! <savestates>
//!   <emulator name="libretro" directory="{{system}}"
//!             file="{{romfilename}}.state{{slot}}"
//!             image="{{romfilename}}.state{{slot}}.png"
//!             autosave="true" autosave_file="{{romfilename}}.state.auto"
//!             autosave_image="{{romfilename}}.state.auto.png"
//!             incremental="true">
//!     <core name="mame" system="neogeo" directory="/saves/mame/{{system}}"/>
//!     <core name="dosbox" enabled="false"/>
//!   </emulator>
//! </savestates>
//! ```
//!
//! Every value may be an attribute or a child element. Placeholders:
//! `{{system}}`, `{{emulator}}`, `{{core}}` (directories), `{{romfilename}}`
//! and `{{slot}}` (empty for slot 0), `{{slot0}}`, `{{slot00}}` /
//! `{{slot2d}}` (two digits) in file names. A relative directory is under
//! the `saves` folder (`core::paths`).
//!
//! Gate-file: without `es_savestates.cfg` there are no save states.
//! Batocera then falls back to a built-in RetroArch layout
//! ([`SaveStateConfig::retroarch`], `racommands`); MiSTerStation does so
//! **on a Batocera installation only** (the owner's decision of
//! 2026-11-21; never on a MiSTer nor in plain ES mode, decision K1), so
//! elsewhere a missing file costs one failed `stat` per folder, once per
//! run. Batocera 43.1 installs its own `es_savestates.cfg` in
//! `/usr/share/emulationstation`, so the built-in layout only serves a
//! Batocera installation whose file is missing, as in Batocera. The file
//! is parsed once, on the first question; the configurations of a system
//! are computed once.
//!
//! On a MiSTer the layout is Main_MiSTer's own, built in:
//! [`SaveStateConfig::mister`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::app::system_data::EmulatorData;
use crate::core::utils::file_system_util;
use crate::core::utils::pugixml::{XmlDocument, XmlNode};
use crate::core::utils::string_util;
use crate::core::{installation, paths};

/// The configuration file's name.
pub const SAVESTATES_FILENAME: &str = "es_savestates.cfg";

/// `SaveStateCoreConfig`: a `<core>` of an `<emulator>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveStateCoreConfig {
    pub enabled: bool,
    pub name: String,
    pub directory: String,
    pub system: String,
}

/// One part of a file name pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// Text matched as is.
    Literal(String),
    /// `{{romfilename}}`: `(.*)`.
    Any,
    /// `{{slot}}`: `($|[0-9]+)`, empty at the end of the name (slot 0).
    SlotOrEnd,
    /// `{{slot0}}`, `{{slot00}}`, `{{slot2d}}`: `([0-9]+)`.
    Digits,
}

/// A file name pattern (Batocera builds a `std::regex` from the name with
/// its placeholders replaced by groups; the groups are numbered in order
/// of appearance).
///
/// Batocera bug fixed: only `.` and `\` were escaped before the name was
/// compiled as a regular expression, so a name holding another
/// metacharacter (`(`, `[`, `+`...) matched other files or shifted the
/// group numbers. Here everything but the placeholders is literal; the
/// matching order (greedy `.*`, `$` tried before the digits) is the
/// regular expression's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pattern {
    tokens: Vec<Token>,
}

impl Pattern {
    /// Compiles `text` (`SetupRegEx`); `slots` says whether the slot
    /// placeholders are groups (the auto-save pattern only knows
    /// `{{romfilename}}`).
    fn new(text: &str, slots: bool) -> Self {
        let mut tokens = Vec::new();
        let mut literal = String::new();
        let mut rest = text;
        'outer: while !rest.is_empty() {
            let placeholders: &[(&str, Token)] = &[
                ("{{romfilename}}", Token::Any),
                ("{{slot}}", Token::SlotOrEnd),
                ("{{slot0}}", Token::Digits),
                ("{{slot00}}", Token::Digits),
                ("{{slot2d}}", Token::Digits),
            ];
            for (name, token) in placeholders {
                if (slots || *token == Token::Any) && rest.starts_with(name) {
                    if !literal.is_empty() {
                        tokens.push(Token::Literal(std::mem::take(&mut literal)));
                    }
                    tokens.push(token.clone());
                    rest = &rest[name.len()..];
                    continue 'outer;
                }
            }
            let c = rest.chars().next().expect("not empty");
            literal.push(c);
            rest = &rest[c.len_utf8()..];
        }
        if !literal.is_empty() {
            tokens.push(Token::Literal(literal));
        }
        Self { tokens }
    }

    /// `std::regex_match`: the groups when the whole of `name` matches.
    pub fn captures<'a>(&self, name: &'a str) -> Option<Vec<&'a str>> {
        let mut groups = Vec::new();
        match_tokens(&self.tokens, name, 0, &mut groups).then_some(groups)
    }
}

/// Backtracking match of `tokens` against `s[at..]`, to the end of `s`.
fn match_tokens<'a>(tokens: &[Token], s: &'a str, at: usize, groups: &mut Vec<&'a str>) -> bool {
    let Some((token, rest)) = tokens.split_first() else {
        return at == s.len();
    };
    match token {
        Token::Literal(text) => {
            s[at..].starts_with(text.as_str()) && match_tokens(rest, s, at + text.len(), groups)
        }
        Token::Any => {
            // greedy: the longest first
            let ends: Vec<usize> = s[at..]
                .char_indices()
                .map(|(i, _)| at + i)
                .chain(std::iter::once(s.len()))
                .collect();
            for &end in ends.iter().rev() {
                groups.push(&s[at..end]);
                if match_tokens(rest, s, end, groups) {
                    return true;
                }
                groups.pop();
            }
            false
        }
        Token::SlotOrEnd | Token::Digits => {
            if *token == Token::SlotOrEnd && at == s.len() {
                groups.push("");
                if match_tokens(rest, s, at, groups) {
                    return true;
                }
                groups.pop();
            }
            let digits = s[at..].bytes().take_while(u8::is_ascii_digit).count();
            for len in (1..=digits).rev() {
                groups.push(&s[at..at + len]);
                if match_tokens(rest, s, at + len, groups) {
                    return true;
                }
                groups.pop();
            }
            false
        }
    }
}

/// Batocera's `SaveStateConfig`: the save-state layout of an emulator, or
/// of one of its cores.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveStateConfig {
    pub enabled: bool,
    pub file: String,
    pub rom_group: usize,
    pub slot_group: usize,
    pub image: String,
    pub nofileextension: bool,
    pub firstslot: i32,
    pub autosave: bool,
    pub autosave_file: String,
    pub autosave_image: String,
    pub incremental: bool,

    pub emulator: String,
    pub core: String,

    /// `racommands`: the built-in RetroArch layout, whose launches copy
    /// the state over RetroArch's auto state (`state::RetroArchFiles`).
    pub racommands: bool,

    /// MiSTer: the last slot (Main keeps four); 0 for no limit.
    pub last_slot: i32,
    /// MiSTer: the name Main reads slot 1 from when the numbered file is
    /// missing (`{{romfilename}}.ss`, `FileGenerateSavestatePath(name, 0)`).
    pub first_slot_fallback: String,

    core_configs: Vec<SaveStateCoreConfig>,

    pub(crate) directory: String,
    default_core_directory: String,

    slot_pattern: Pattern,
    auto_pattern: Option<Pattern>,
    fallback_pattern: Option<Pattern>,
}

impl Default for SaveStateConfig {
    /// `SaveStateConfig()`.
    fn default() -> Self {
        Self {
            enabled: true,
            file: String::new(),
            rom_group: 1,  // should be computed (but always 1)
            slot_group: 2, // should be computed (but always 2)
            image: String::new(),
            nofileextension: true,
            firstslot: 0,
            autosave: false,
            autosave_file: String::new(),
            autosave_image: String::new(),
            incremental: false,
            emulator: String::new(),
            core: String::new(),
            racommands: false,
            last_slot: 0,
            first_slot_fallback: String::new(),
            core_configs: Vec::new(),
            directory: String::new(),
            default_core_directory: String::new(),
            slot_pattern: Pattern::default(),
            auto_pattern: None,
            fallback_pattern: None,
        }
    }
}

/// Main_MiSTer's save-state folder (`SAVESTATE_DIR`, under `/media/fat`).
pub const MISTER_SAVESTATES_DIR: &str = "/media/fat/savestates";

/// The slots Main_MiSTer keeps per game (`process_ss`: four).
pub const MISTER_SLOTS: i32 = 4;

impl SaveStateConfig {
    /// `SaveStateConfig::Default()`: Batocera's built-in RetroArch layout,
    /// used for every system of a Batocera installation without
    /// `es_savestates.cfg`: `<saves>/<system>/<rom>.state<n>` and its
    /// `.png`, the auto save `<rom>.state.auto`, incremental slots, and
    /// RetroArch's own commands (`racommands`).
    #[must_use]
    pub fn retroarch() -> Self {
        let mut c = Self {
            directory: "{{system}}".to_owned(),
            file: "{{romfilename}}.state{{slot}}".to_owned(),
            image: "{{romfilename}}.state{{slot}}.png".to_owned(),
            nofileextension: true,
            firstslot: 0,
            incremental: true,
            autosave: true,
            autosave_file: "{{romfilename}}.state.auto".to_owned(),
            autosave_image: "{{romfilename}}.state.auto.png".to_owned(),
            racommands: true,
            ..Self::default()
        };
        c.setup_reg_ex();
        c
    }

    /// Main_MiSTer's layout (`FileGenerateSavestatePath`): the states of
    /// `core` in `<root>/<core>/<rom stem>_<1..4>.ss`, slot 1 read from
    /// `<rom stem>.ss` when `_1` is missing; no screenshots, no auto-save,
    /// fixed slots.
    pub fn mister(root: &str, core: &str) -> Self {
        let mut c = Self {
            emulator: "mister".to_owned(),
            core: core.to_owned(),
            directory: format!("{root}/{core}"),
            file: "{{romfilename}}_{{slot}}.ss".to_owned(),
            firstslot: 1,
            last_slot: MISTER_SLOTS,
            first_slot_fallback: "{{romfilename}}.ss".to_owned(),
            ..Self::default()
        };
        c.setup_reg_ex();
        c
    }

    /// `getDirectory(system)`.
    ///
    /// Batocera bug fixed: a relative directory went under the `saves`
    /// folder, which generic builds leave empty (the directory was then
    /// relative to the working folder); it falls back to `<root>/saves`,
    /// Batocera's own layout (`/userdata/saves`).
    pub fn get_directory(&self, system: &str) -> String {
        let path = self.directory.replace("{{system}}", system);
        let path = path.replace("{{emulator}}", &self.emulator);
        let path = path.replace(
            "{{core}}",
            if self.core.is_empty() {
                &self.emulator
            } else {
                &self.core
            },
        );

        if path.starts_with('/') {
            return path;
        }
        let paths = paths::get();
        let saves = if paths.saves.is_empty() {
            format!("{}/saves", paths.root)
        } else {
            paths.saves.clone()
        };
        format!("{}/{path}", saves.trim_end_matches('/'))
    }

    /// `SetupRegEx`.
    pub(crate) fn setup_reg_ex(&mut self) {
        self.slot_pattern = Pattern::new(&self.file, true);
        self.auto_pattern = (self.autosave && !self.autosave_file.is_empty())
            .then(|| Pattern::new(&self.autosave_file, false));
        self.fallback_pattern = (!self.first_slot_fallback.is_empty())
            .then(|| Pattern::new(&self.first_slot_fallback, false));
    }

    /// `matchSlotFile(filename, romName, slot)`.
    pub fn match_slot_file(&self, filename: &str) -> Option<(String, i32)> {
        if self.file.is_empty() {
            return None;
        }
        let groups = self.slot_pattern.captures(filename)?;
        let rom = groups.get(self.rom_group.checked_sub(1)?)?;
        let slot = groups.get(self.slot_group.checked_sub(1)?)?;
        let slot = string_util::to_integer(slot);
        if self.last_slot > 0 && !(self.firstslot..=self.last_slot).contains(&slot) {
            return None;
        }
        (!rom.is_empty()).then(|| ((*rom).to_owned(), slot))
    }

    /// `matchAutoFile(filename, romName)`.
    pub fn match_auto_file(&self, filename: &str) -> Option<String> {
        let groups = self.auto_pattern.as_ref()?.captures(filename)?;
        groups
            .first()
            .filter(|rom| !rom.is_empty())
            .map(|rom| (*rom).to_owned())
    }

    /// MiSTer: the ROM name of a slot-1 file without its number.
    pub fn match_fallback_file(&self, filename: &str) -> Option<String> {
        let groups = self.fallback_pattern.as_ref()?.captures(filename)?;
        groups
            .first()
            .filter(|rom| !rom.is_empty())
            .map(|rom| (*rom).to_owned())
    }

    /// `equals(other)`: the same folder, emulator and core.
    pub fn equals(&self, other: &SaveStateConfig) -> bool {
        other.directory == self.directory
            && other.emulator == self.emulator
            && other.core == self.core
    }

    /// `isActiveConfig(game)`: the game's current emulator (and core,
    /// when this layout is a core's).
    pub fn is_active_config(&self, game_emulator: &str, game_core: &str) -> bool {
        if self.core.is_empty() {
            return self.emulator == game_emulator;
        }
        self.emulator == game_emulator && self.core == game_core
    }

    /// Whether the slots are fixed (MiSTer) rather than open-ended.
    pub fn has_slot_limit(&self) -> bool {
        self.last_slot > 0
    }
}

/// `readXmlValue(node, name, defaultValue)`: the attribute, else the child
/// element's text, else the default.
fn read_xml_value(node: XmlNode<'_>, name: &str, default_value: &str) -> String {
    if let Some(attr) = node.attribute(name) {
        return attr.value().to_owned();
    }
    if let Some(child) = node.child(name) {
        return child.text().get().to_owned();
    }
    default_value.to_owned()
}

/// The parsed `es_savestates.cfg` (`SaveStateConfigFile`).
#[derive(Debug, Default)]
pub struct SaveStateConfigFile {
    /// `mSaveStateConfigMode`: the file exists and is valid.
    enabled: bool,
    /// `mSaveStateConfigs`, by emulator name.
    configs: HashMap<String, Rc<SaveStateConfig>>,
}

impl SaveStateConfigFile {
    /// `SaveStateConfigFile()`: reads `~/.emulationstation/es_savestates.cfg`,
    /// else the one next to the binary.
    fn load() -> Self {
        let p = paths::get();
        let user = format!("{}/{SAVESTATES_FILENAME}", p.user_emulation_station);
        let path = if file_exists(&user) {
            user
        } else if !p.emulation_station.is_empty() {
            format!("{}/{SAVESTATES_FILENAME}", p.emulation_station)
        } else {
            return Self::default();
        };
        if !file_exists(&path) {
            return Self::default();
        }
        let mut doc = XmlDocument::new();
        let res = doc.load_file(&path);
        if !res.ok() {
            log::error!("Could not parse es_savestates.cfg file!");
            log::error!("{}", res.description());
            return Self::default();
        }
        Self::parse(&doc)
    }

    /// Reads a parsed document.
    pub fn parse(doc: &XmlDocument) -> Self {
        let Some(savestates) = doc.child("savestates") else {
            log::error!("es_savestates.cfg is missing the <savestates> tag!");
            return Self::default();
        };

        let mut file = Self {
            enabled: true,
            configs: HashMap::new(),
        };

        for emulator_node in savestates.children() {
            if emulator_node.name() != "emulator" || emulator_node.attribute("name").is_none() {
                continue;
            }
            let read = |name: &str, default: &str| read_xml_value(emulator_node, name, default);
            let mut emul = SaveStateConfig {
                emulator: read("name", ""),
                enabled: read("enabled", "") != "false",
                directory: read("directory", "{{system}}"),
                default_core_directory: read("defaultCoreDirectory", ""),
                file: read("file", ""),
                rom_group: string_util::to_integer(&read("romGroup", "1")).max(0) as usize,
                slot_group: string_util::to_integer(&read("slotGroup", "2")).max(0) as usize,
                image: read("image", ""),
                nofileextension: read("nofileextension", "true") == "true",
                firstslot: string_util::to_integer(&read("firstslot", "0")),
                autosave: read("autosave", "false") == "true",
                autosave_file: read("autosave_file", ""),
                autosave_image: read("autosave_image", ""),
                incremental: read("incremental", "") == "true",
                ..SaveStateConfig::default()
            };

            for core_node in emulator_node.children_named("core") {
                let name = read_xml_value(core_node, "name", "");
                if name.is_empty() {
                    continue;
                }
                let core = SaveStateCoreConfig {
                    enabled: read_xml_value(core_node, "enabled", "true") != "false",
                    system: read_xml_value(core_node, "system", ""),
                    directory: read_xml_value(core_node, "directory", ""),
                    name,
                };
                if core.enabled && core.directory.is_empty() {
                    continue;
                }
                emul.core_configs.push(core);
            }

            emul.setup_reg_ex();
            file.configs.insert(emul.emulator.clone(), Rc::new(emul));
        }

        file
    }

    /// `isEnabled()`.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// `getSaveStateConfig(emulator)`: an enabled emulator's layout.
    fn get_save_state_config(&self, emulator: &str) -> Option<&Rc<SaveStateConfig>> {
        self.configs.get(emulator).filter(|c| c.enabled)
    }

    /// `getSaveStateConfigs(system)` without its cache: the layouts of
    /// the system's emulators (one per core when the folder depends on
    /// the core).
    pub fn configs_for(
        &self,
        system_name: &str,
        emulators: &[EmulatorData],
        default_emulator: &str,
        default_core: &str,
    ) -> Vec<Rc<SaveStateConfig>> {
        let mut ret = Vec::new();
        if !self.enabled {
            return ret;
        }

        for emul in emulators {
            let Some(info) = self.get_save_state_config(&emul.name) else {
                continue;
            };

            let splitted_cores = info.directory.contains("{{core}}");

            if emul.cores.is_empty() || !splitted_cores {
                if info.default_core_directory.is_empty() {
                    ret.push(info.clone());
                } else {
                    let mut copy = (**info).clone();
                    copy.directory = info.default_core_directory.clone();
                    ret.push(Rc::new(copy));
                }
                continue;
            }

            for core in &emul.cores {
                let core_conf = info
                    .core_configs
                    .iter()
                    .find(|x| x.name == core.name && x.system == system_name)
                    .or_else(|| info.core_configs.iter().find(|x| x.name == core.name));

                if core_conf.is_some_and(|c| !c.enabled) {
                    continue;
                }

                let mut copy = (**info).clone();
                copy.core = core.name.clone();

                if let Some(c) = core_conf.filter(|c| !c.directory.is_empty()) {
                    copy.directory = c.directory.clone();
                } else if !info.default_core_directory.is_empty()
                    && emul.name == default_emulator
                    && core.name == default_core
                {
                    copy.directory = info.default_core_directory.clone();
                }

                ret.push(Rc::new(copy));
            }
        }

        ret
    }
}

thread_local! {
    /// `SaveStateConfigFile::Instance()`: parsed on first use.
    static INSTANCE: RefCell<Option<Rc<SaveStateConfigFile>>> = const { RefCell::new(None) };
    /// `_cache`: the layouts of each system, by name.
    static CACHE: RefCell<HashMap<String, Vec<Rc<SaveStateConfig>>>> = RefCell::new(HashMap::new());
    /// `SaveStateConfig::Default()`'s `_default`: made on first use.
    static RETROARCH_DEFAULT: std::cell::OnceCell<Rc<SaveStateConfig>> = const { std::cell::OnceCell::new() };
}

/// `SaveStateConfigFile::Instance()`.
pub fn instance() -> Rc<SaveStateConfigFile> {
    INSTANCE.with(|i| {
        i.borrow_mut()
            .get_or_insert_with(|| Rc::new(SaveStateConfigFile::load()))
            .clone()
    })
}

/// `SaveStateConfigFile::isEnabled()`: `es_savestates.cfg` exists and is
/// valid (parsed on the first call).
pub fn is_enabled() -> bool {
    instance().is_enabled()
}

/// `getSaveStateConfigs(system)`: computed once per system.
pub fn get_save_state_configs(
    system_name: &str,
    emulators: &[EmulatorData],
    default_emulator: impl FnOnce() -> String,
    default_core: impl FnOnce(&str) -> String,
) -> Vec<Rc<SaveStateConfig>> {
    if let Some(found) = CACHE.with(|c| c.borrow().get(system_name).cloned()) {
        return found;
    }
    let file = instance();
    let ret = if file.is_enabled() {
        let emulator = default_emulator();
        let core = default_core(&emulator);
        file.configs_for(system_name, emulators, &emulator, &core)
    } else if installation::is_batocera() {
        // Batocera's built-in layout, one for every system (its `_default`)
        vec![RETROARCH_DEFAULT.with(|d| {
            d.get_or_init(|| Rc::new(SaveStateConfig::retroarch()))
                .clone()
        })]
    } else {
        Vec::new()
    };
    CACHE.with(|c| c.borrow_mut().insert(system_name.to_owned(), ret.clone()));
    ret
}

/// Forgets the parsed file and the per-system layouts (the next question
/// reads the file again).
#[cfg(test)]
pub fn reset() {
    INSTANCE.with(|i| i.borrow_mut().take());
    CACHE.with(|c| c.borrow_mut().clear());
}

/// Whether `path` names a file (no cache: save states change while the
/// frontend runs, unlike ES's media).
pub(crate) fn file_exists(path: &str) -> bool {
    !path.is_empty() && std::fs::metadata(file_system_util::get_generic_path(path)).is_ok()
}
