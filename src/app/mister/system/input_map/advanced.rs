//! Advanced button maps (`[<core>_]advanced_input_<id>[_m]_v1.map`): Main's
//! OSD "Button/Key remap" of a pad, per core (or for the menu core).
//!
//! Re-implemented from Main_MiSTer's behavior (`input.h`
//! `advancedButtonMap`, `input.cpp` `input_advanced_*`,
//! `advanced_convert_jkmap`, `joymapping.cpp` `map_advanced_key`,
//! `get_jkmap_name`, `menu.cpp` `MENU_JOYKBDMAP*`, `MENU_ADVANCED_MAP_*`);
//! see `docs/porting/mister-system-input.md` ("Advanced button maps").
//!
//! Each entry says: when these inputs of the pad are held together
//! (`input_codes`, up to four, a chord), press these keyboard keys or
//! buttons of the same pad (`output_codes`) and these buttons of the core
//! (`button_mask`, bit `n` is entry `n` of the per-core mapping: 0-3 the
//! d-pad, 4.. the core's buttons), with an optional autofire rate
//! (`autofire_idx`, an index in Main's `autofire_rates`).
//!
//! The file is the raw `advancedButtonMap[32]` array Main keeps in memory:
//! 32 entries of 24 bytes, little-endian, 768 bytes. The list ends at the
//! first entry whose first input is 0.
//!
//! Nothing here runs by itself: the remap editor reads a file when it
//! opens and writes it when the user leaves it.

use std::io;
use std::path::PathBuf;

use super::{MapFiles, mod_suffix, read_optional, remove_optional};
use crate::app::mister::system::atomic::write_atomic;

/// `ADVANCED_MAP_MAX`: entries of a map.
pub const ADVANCED_MAP_MAX: usize = 32;

/// Codes of an entry's inputs or outputs.
pub const MAX_CODES: usize = 4;

/// `sizeof(advancedButtonMap)`: `uint32_t button_mask`,
/// `uint16_t output_codes[4]`, `uint16_t input_codes[4]`,
/// `int autofire_idx` (no padding on ARM EABI).
pub const ENTRY_BYTES: usize = 24;

/// Size of an advanced map file.
pub const ADVANCED_MAP_BYTES: usize = ADVANCED_MAP_MAX * ENTRY_BYTES;

/// Entries of an old joystick-to-keyboard map (`uint16_t jkmap[1024]`,
/// indexed by input code, the key to send).
const JK_ENTRIES: usize = 1024;

/// The name of the menu core in Main's file names (`user_io_get_core_name`
/// while the menu core runs).
pub const MENU_CORE: &str = "MENU";

/// Highest output code Main sends as a keyboard key when it is not one of
/// the pad's mapped buttons (`ocode <= 256` in `process_abm_entry`).
pub const LAST_KEY_CODE: u16 = 256;

/// One `advancedButtonMap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AdvancedEntry {
    /// Core buttons pressed (bit `n`: entry `n` of the per-core mapping).
    pub button_mask: u32,
    /// Keyboard keys (codes up to 256) or buttons of the same pad, 0-ended.
    pub output_codes: [u16; MAX_CODES],
    /// The pad's inputs held together, 0-ended.
    pub input_codes: [u16; MAX_CODES],
    /// The autofire rate (0: off), an index in Main's rates.
    pub autofire_idx: i32,
}

/// The codes of a 0-ended code list.
pub fn codes(list: &[u16; MAX_CODES]) -> impl Iterator<Item = u16> + '_ {
    list.iter().copied().take_while(|&c| c != 0)
}

impl AdvancedEntry {
    fn from_bytes(b: &[u8; ENTRY_BYTES]) -> Self {
        let u16_at = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        let mut entry = Self {
            button_mask: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            autofire_idx: i32::from_le_bytes([b[20], b[21], b[22], b[23]]),
            ..Self::default()
        };
        for i in 0..MAX_CODES {
            entry.output_codes[i] = u16_at(4 + i * 2);
            entry.input_codes[i] = u16_at(12 + i * 2);
        }
        entry
    }

    fn write_bytes(&self, b: &mut [u8; ENTRY_BYTES]) {
        b[0..4].copy_from_slice(&self.button_mask.to_le_bytes());
        for i in 0..MAX_CODES {
            b[4 + i * 2..6 + i * 2].copy_from_slice(&self.output_codes[i].to_le_bytes());
            b[12 + i * 2..14 + i * 2].copy_from_slice(&self.input_codes[i].to_le_bytes());
        }
        b[20..24].copy_from_slice(&self.autofire_idx.to_le_bytes());
    }

    /// Whether the slot holds an entry (Main lists entries up to the first
    /// one without input).
    #[must_use]
    pub fn is_used(&self) -> bool {
        self.input_codes[0] != 0
    }

    /// Whether the inputs are keyboard keys (`input_codes[0] <= 256`):
    /// a keyboard's map, whose outputs can only be keys.
    #[must_use]
    pub fn is_keyboard_input(&self) -> bool {
        self.input_codes[0] != 0 && self.input_codes[0] <= LAST_KEY_CODE
    }

    /// Whether Main keeps the entry when it is saved: it has inputs, and
    /// outputs or core buttons (`input_advanced_save_entry`).
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.input_codes[0] != 0 && (self.output_codes[0] != 0 || self.button_mask != 0)
    }

    /// Stores `list` (in order, at most [`MAX_CODES`]; zeros skipped) as
    /// the inputs.
    pub fn set_inputs(&mut self, list: &[u16]) {
        self.input_codes = code_list(list);
    }

    /// Stores `list` as the outputs.
    pub fn set_outputs(&mut self, list: &[u16]) {
        self.output_codes = code_list(list);
    }

    /// The core buttons pressed (indexes of the per-core mapping).
    pub fn core_buttons(&self) -> impl Iterator<Item = usize> + '_ {
        (0..32).filter(|&i| self.button_mask & (1 << i) != 0)
    }
}

/// A 0-ended code list from `list`. As Main's capture
/// (`map_advanced_key`), a fifth code replaces the fourth.
fn code_list(list: &[u16]) -> [u16; MAX_CODES] {
    let mut out = [0u16; MAX_CODES];
    let mut n = 0;
    for &c in list.iter().filter(|&&c| c != 0) {
        out[n] = c;
        if n < MAX_CODES - 1 {
            n += 1;
        }
    }
    out
}

/// What [`AdvancedMap::save_entry`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOutcome {
    /// Stored at this index.
    Stored(usize),
    /// The entry was incomplete: removed (or not added).
    Removed,
    /// The map is full: not added.
    Full,
}

/// A pad's advanced map: `advancedButtonMap[ADVANCED_MAP_MAX]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AdvancedMap(pub [AdvancedEntry; ADVANCED_MAP_MAX]);

impl AdvancedMap {
    /// The map read from a file's content, the way `input_advanced_load`
    /// fills its zeroed buffer: the first 768 bytes, the rest zero for a
    /// shorter file; an empty file counts as missing (`FileLoadConfig`
    /// returns 0, Main then converts the old joystick-to-keyboard map).
    #[must_use]
    pub fn from_bytes(data: &[u8]) -> Option<Self> {
        if data.is_empty() {
            return None;
        }
        let mut bytes = [0u8; ADVANCED_MAP_BYTES];
        let n = data.len().min(ADVANCED_MAP_BYTES);
        bytes[..n].copy_from_slice(&data[..n]);
        let mut map = Self::default();
        for (entry, chunk) in map.0.iter_mut().zip(bytes.as_chunks::<ENTRY_BYTES>().0) {
            *entry = AdvancedEntry::from_bytes(chunk);
        }
        Some(map)
    }

    /// The file content, as `input_advanced_save` writes it: the whole
    /// array, unused slots included.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; ADVANCED_MAP_BYTES] {
        let mut bytes = [0u8; ADVANCED_MAP_BYTES];
        for (chunk, entry) in bytes
            .as_chunks_mut::<ENTRY_BYTES>()
            .0
            .iter_mut()
            .zip(self.0.iter())
        {
            entry.write_bytes(chunk);
        }
        bytes
    }

    /// `advanced_convert_jkmap`: the map Main makes from an old
    /// joystick-to-keyboard map (`jkmap[code] = key`), one entry per mapped
    /// code, in code order. `None` for an empty file (no map).
    ///
    /// Main bug avoided: Main fills one entry per mapped code without a
    /// bound, writing past its 32 entries when more codes are mapped, and
    /// reads a file shorter than 2048 bytes into an uninitialized buffer.
    /// Here the first 32 mapped codes are kept and missing bytes are zero.
    #[must_use]
    pub fn from_jk_map(data: &[u8]) -> Option<Self> {
        if data.is_empty() {
            return None;
        }
        let mut map = Self::default();
        let mut slots = map.0.iter_mut();
        for (code, pair) in (0u16..).zip(data.as_chunks::<2>().0.iter().take(JK_ENTRIES)) {
            let key = u16::from_le_bytes(*pair);
            if key == 0 {
                continue;
            }
            let Some(slot) = slots.next() else { break };
            *slot = AdvancedEntry {
                input_codes: [code, 0, 0, 0],
                output_codes: [key, 0, 0, 0],
                ..AdvancedEntry::default()
            };
        }
        Some(map)
    }

    /// The entries, up to the first unused slot (what Main lists and
    /// applies).
    #[must_use]
    pub fn entries(&self) -> &[AdvancedEntry] {
        let n = self.0.iter().take_while(|e| e.is_used()).count();
        &self.0[..n]
    }

    /// Whether there is no entry.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries().is_empty()
    }

    /// Whether no entry can be added (Main greys "New" out).
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.entries().len() >= ADVANCED_MAP_MAX
    }

    /// `input_advanced_find_match`: the listed entry with the same inputs
    /// as `entry`, in any order.
    #[must_use]
    pub fn find_match(&self, entry: &AdvancedEntry) -> Option<usize> {
        let wanted = codes(&entry.input_codes).count();
        self.entries().iter().position(|e| {
            let have = codes(&e.input_codes).count();
            let matching: usize = codes(&entry.input_codes)
                .map(|c| codes(&e.input_codes).filter(|&a| a == c).count())
                .sum();
            have == wanted && matching == wanted
        })
    }

    /// `input_advanced_delete`: removes entry `index`, moving the next ones
    /// up.
    ///
    /// Main bug fixed: Main moves the following entries up without clearing
    /// the last slot, so deleting from a full map leaves the last entry
    /// twice. The freed slot is cleared here.
    pub fn delete(&mut self, index: usize) {
        if index >= ADVANCED_MAP_MAX {
            return;
        }
        self.0.copy_within(index + 1.., index);
        self.0[ADVANCED_MAP_MAX - 1] = AdvancedEntry::default();
    }

    /// `input_advanced_save_entry`: stores the entry being edited.
    /// `editing`: the index of the listed entry it changes, `None` for a
    /// new one (Main's "New", or the quick remap). An incomplete entry
    /// (no input, or neither output nor core button) is removed; a new
    /// entry with the inputs of a listed one replaces it; otherwise it
    /// takes the first free slot, and is dropped when there is none.
    pub fn save_entry(&mut self, editing: Option<usize>, entry: AdvancedEntry) -> SaveOutcome {
        if !entry.is_complete() {
            if let Some(index) = editing {
                self.delete(index);
            }
            return SaveOutcome::Removed;
        }
        if let Some(index) = editing.filter(|&i| i < ADVANCED_MAP_MAX) {
            self.0[index] = entry;
            return SaveOutcome::Stored(index);
        }
        let slot = self.find_match(&entry).or_else(|| {
            self.0
                .iter()
                .position(|e| e.input_codes[0] == 0 && e.output_codes[0] == 0)
        });
        match slot {
            Some(index) => {
                self.0[index] = entry;
                SaveOutcome::Stored(index)
            }
            None => SaveOutcome::Full,
        }
    }
}

/// Where a loaded advanced map came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdvancedSource {
    /// The advanced map file.
    File(PathBuf),
    /// Converted from the old joystick-to-keyboard map at this path (Main
    /// does it on every start of the core until an advanced map is saved).
    JoyKey(PathBuf),
    /// Neither exists.
    None,
}

impl MapFiles {
    /// `input_advanced_save_filename`: `advanced_input_<id>[_m]_v1.map` for
    /// the menu core (`core` `None`), else
    /// `<core>_advanced_input_<id>[_m]_v1.map`, `core` being the core's
    /// name as Main writes it to `/tmp/CORENAME`.
    #[must_use]
    pub fn advanced_map_name(core: Option<&str>, id: &str, modded: bool) -> String {
        match core {
            None => format!("advanced_input_{id}{}_v1.map", mod_suffix(modded)),
            Some(core) => format!("{core}_advanced_input_{id}{}_v1.map", mod_suffix(modded)),
        }
    }

    /// `get_jkmap_name`: `<core>_input_<id>_jk.map` (`MENU` for the menu
    /// core).
    #[must_use]
    pub fn jk_map_name(core: Option<&str>, id: &str) -> String {
        format!("{}_input_{id}_jk.map", core.unwrap_or(MENU_CORE))
    }

    /// `input_advanced_load`: `config/inputs/<advanced name>` (no legacy
    /// location), else the conversion of the joystick-to-keyboard map
    /// (`load_map`: `config/inputs/`, then `config/`), else an empty map.
    ///
    /// # Errors
    ///
    /// A file that exists but cannot be read.
    pub fn load_advanced(
        &self,
        core: Option<&str>,
        id: &str,
    ) -> io::Result<(AdvancedMap, AdvancedSource)> {
        let path = self.map_path(&Self::advanced_map_name(core, id, false));
        if let Some(map) = read_optional(&path)?.and_then(|d| AdvancedMap::from_bytes(&d)) {
            return Ok((map, AdvancedSource::File(path)));
        }
        let jk = Self::jk_map_name(core, id);
        for path in [self.map_path(&jk), self.legacy_map_path(&jk)] {
            if let Some(map) = read_optional(&path)?.and_then(|d| AdvancedMap::from_jk_map(&d)) {
                return Ok((map, AdvancedSource::JoyKey(path)));
            }
        }
        Ok((AdvancedMap::default(), AdvancedSource::None))
    }

    /// `input_advanced_save`: writes the whole map to
    /// `config/inputs/<advanced name>` (creating `inputs/`), atomically.
    /// Like Main, an emptied map is written (zeros), which also stops the
    /// joystick-to-keyboard conversion; [`delete_advanced`] is Main's
    /// "Clear".
    ///
    /// # Errors
    ///
    /// `inputs/` cannot be created or the file cannot be written.
    ///
    /// [`delete_advanced`]: Self::delete_advanced
    pub fn save_advanced(
        &self,
        core: Option<&str>,
        id: &str,
        map: &AdvancedMap,
    ) -> io::Result<PathBuf> {
        let path = self.map_path(&Self::advanced_map_name(core, id, false));
        std::fs::create_dir_all(self.map_path(""))?;
        write_atomic(&path, &map.to_bytes(), None)?;
        Ok(path)
    }

    /// `input_advanced_clear`: removes the advanced map file. Whether it
    /// existed.
    ///
    /// # Errors
    ///
    /// The file exists but cannot be removed.
    pub fn delete_advanced(&self, core: Option<&str>, id: &str) -> io::Result<bool> {
        remove_optional(&self.map_path(&Self::advanced_map_name(core, id, false)))
    }

    /// The core names in the mapping files of `config/inputs/` and
    /// `config/` (any device): the names Main gave the cores the user
    /// mapped in its OSD, sorted case-insensitively, each once whatever
    /// its case (the first found, `config/inputs/` first), without the
    /// menu core.
    /// Two directory listings, no file read.
    ///
    /// # Errors
    ///
    /// A folder that exists but cannot be listed.
    pub fn mapped_cores(&self) -> io::Result<Vec<String>> {
        let mut cores: Vec<String> = Vec::new();
        for dir in [self.map_path(""), self.legacy_map_path("")] {
            let entries = match std::fs::read_dir(&dir) {
                Ok(e) => e,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            for entry in entries {
                let entry = entry?;
                if let Some(core) = entry.file_name().to_str().and_then(core_of_file_name)
                    && core != MENU_CORE
                    // one name per core: Main's SD card is case-insensitive
                    && !cores.iter().any(|c| c.eq_ignore_ascii_case(core))
                {
                    cores.push(core.to_owned());
                }
            }
        }
        cores.sort_by_cached_key(|c| c.to_lowercase());
        Ok(cores)
    }
}

/// The core a mapping file name is for: `<core>_advanced_input_..._v1.map`,
/// `<core>_input_..._v3.map`, `<core>_input_..._jk.map`.
#[must_use]
pub fn core_of_file_name(name: &str) -> Option<&str> {
    let core = if name.ends_with("_v1.map") {
        name.split_once("_advanced_input_")?.0
    } else if name.ends_with("_v3.map") || name.ends_with("_jk.map") {
        if name.starts_with("advanced_input_") || name.starts_with("input_") {
            return None;
        }
        name.split_once("_input_")?.0
    } else {
        return None;
    };
    (!core.is_empty()).then_some(core)
}

/// Main's autofire rates (`autofire.cpp`, `parse_autofire_cfg`): the names
/// the editor shows for `autofire_idx`, index 0 being "disabled". From the
/// INI's `autofire_rates` (`None`: Main's default `10,15,30`).
#[must_use]
pub fn autofire_rate_names(rates: Option<&str>) -> Vec<String> {
    let parsed = build_autofire_names(rates.unwrap_or(DEFAULT_AUTOFIRE_RATES));
    if parsed.len() > 1 {
        parsed
    } else {
        build_autofire_names(DEFAULT_AUTOFIRE_RATES)
    }
}

/// `cfg.autofire_rates`' default.
const DEFAULT_AUTOFIRE_RATES: &str = "10,15,30";

/// `MAX_AF_RATES`.
const MAX_AF_RATES: usize = 32;

/// `autofire_patterns`: named patterns and their cycle length.
const AUTOFIRE_PATTERNS: &[(&str, u8)] = &[("GUNFRONTIER", 9), ("GAREGGA", 7)];

/// `set_autofire_name`: `"<name> (<hz>hz)"` or `"<hz>hz"`, `hz` being
/// `60 / cycle_length` with one decimal.
fn autofire_name(base: Option<&str>, cycle_length: u8) -> String {
    let hz = 60.0f32 / f32::from(cycle_length);
    match base {
        Some(base) => format!("{base} ({hz:.1}hz)"),
        None => format!("{hz:.1}hz"),
    }
}

/// `build_autofire_data`: "disabled", then one name per valid token
/// (`strtok` on `,`: empty tokens skipped), at most 31 (the INI value is
/// cut to 255 bytes first).
fn build_autofire_names(rates: &str) -> Vec<String> {
    let mut out = vec!["disabled".to_owned()];
    let mut cut = rates.len().min(255);
    while !rates.is_char_boundary(cut) {
        cut -= 1;
    }
    for token in rates[..cut].split(',').filter(|t| !t.is_empty()) {
        if out.len() >= MAX_AF_RATES {
            break;
        }
        if let Some((name, len)) = AUTOFIRE_PATTERNS
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(token))
        {
            out.push(autofire_name(Some(name), *len));
            continue;
        }
        // parse_autofire_literal: 0b followed by 1 to 64 binary digits
        if let Some(bits) = token
            .strip_prefix("0b")
            .or_else(|| token.strip_prefix("0B"))
            && let Ok(len @ 1..=64) = u8::try_from(bits.len())
            && bits.bytes().all(|b| b == b'0' || b == b'1')
        {
            out.push(autofire_name(Some("custom"), len));
            continue;
        }
        // strtof on the whole token, 0 < f <= 30; mask_from_hertz
        // (strtof skips leading spaces; hexadecimal floats are not read)
        if let Ok(f) = token
            .trim_start_matches(|c: char| c.is_ascii_whitespace())
            .parse::<f32>()
            && f > 0.0
            && f <= 30.0
        {
            // ceil(60 / f) clamped to 2..=64
            let cycle = 60.0f64 / f64::from(f);
            let period = (2u8..=64).find(|&p| f64::from(p) >= cycle).unwrap_or(64);
            out.push(autofire_name(None, period));
        }
    }
    out
}

#[cfg(test)]
mod tests;
