//! Batocera's `SaveStateRepository` (K2): the save states of one system,
//! listed from the folders of its layouts and grouped by ROM name; the
//! next free slot and the renumbering of slots. Re-implemented from
//! Batocera's behavior; not part of RetroPie ES.
//!
//! Lean: one `readdir` per folder when the system is first asked (the
//! save-state picker, a theme's `md_savestate` or `{game:hasSaveState}`),
//! again after a game and after a change made in the picker; the
//! screenshots are looked up in that listing (Batocera `stat`s two names
//! per state) and one `stat` per state gives its date.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::config::SaveStateConfig;
use super::state::{SLOT_AUTO, SLOT_NONE, SaveState, expand_slot};
use crate::core::utils::file_system_util;

/// The highest slot Batocera looks for (`getNextFreeSlot`).
const MAX_SLOT: i32 = 99999;

/// Batocera's `SaveStateRepository` of one system.
#[derive(Debug, Default)]
pub struct SaveStateRepository {
    system: String,
    configs: Vec<Rc<SaveStateConfig>>,
    /// `mStates`: by ROM name (the file name, or its stem with
    /// `nofileextension`).
    states: HashMap<String, Vec<Rc<SaveState>>>,
}

impl SaveStateRepository {
    /// `SaveStateRepository(system)`: lists the states.
    pub fn new(system: &str, configs: Vec<Rc<SaveStateConfig>>) -> Self {
        let mut repo = Self {
            system: system.to_owned(),
            configs,
            states: HashMap::new(),
        };
        repo.refresh();
        repo
    }

    /// `clear()`.
    pub fn clear(&mut self) {
        self.states.clear();
    }

    /// `supportsAutoSave()`.
    pub fn supports_auto_save(&self) -> bool {
        self.configs.iter().any(|c| c.autosave)
    }

    /// `supportsIncrementalSaveStates()`.
    pub fn supports_incremental_save_states(&self) -> bool {
        self.configs.iter().any(|c| c.incremental)
    }

    /// `refresh()`: lists the folder of each layout.
    pub fn refresh(&mut self) {
        self.clear();

        for rs in &self.configs {
            let path = rs.get_directory(&self.system);
            let files = file_system_util::get_directory_files(&path);
            if files.is_empty() {
                continue;
            }
            let names: HashSet<&str> = files
                .iter()
                .filter(|f| !f.directory)
                .map(|f| file_name_of(&f.path))
                .collect();

            for file in &files {
                if file.hidden || file.directory {
                    continue;
                }
                let file_name = file_name_of(&file.path);

                let (rom, slot) = match rs.match_slot_file(file_name) {
                    Some(found) => found,
                    None => match rs.match_auto_file(file_name) {
                        Some(rom) => (rom, SLOT_AUTO),
                        None => match rs.match_fallback_file(file_name) {
                            // MiSTer: `<rom>.ss` is slot 1 unless `<rom>_1.ss`
                            // exists (Main reads the numbered file first)
                            Some(rom)
                                if !names.contains(
                                    expand_slot(
                                        &rs.file.replace("{{romfilename}}", &rom),
                                        rs.firstslot,
                                    )
                                    .as_str(),
                                ) =>
                            {
                                (rom, rs.firstslot)
                            }
                            _ => continue,
                        },
                    },
                };

                let mut state = SaveState::pseudo(slot);
                state.config = Some(rs.clone());
                state.file_name = file.path.clone();
                state.rom = rom.clone();

                // generators are the same for autosave and slots
                state.file_generator = rs.file.replace("{{romfilename}}", &rom);
                state.image_generator = rs.image.replace("{{romfilename}}", &rom);

                // screenshot
                let png = format!("{file_name}.png");
                if names.contains(png.as_str()) {
                    state.screenshot = format!("{path}/{png}");
                } else {
                    let image = if slot < 0 {
                        &rs.autosave_image
                    } else {
                        &rs.image
                    };
                    if !image.is_empty() {
                        let screenshot = expand_slot(&image.replace("{{romfilename}}", &rom), slot);
                        if names.contains(screenshot.as_str()) {
                            state.screenshot = format!("{path}/{screenshot}");
                        }
                    }
                }

                state.has_autosave = rs.autosave;
                state.creation_date = modification_time(&state.file_name);

                self.states.entry(rom).or_default().push(Rc::new(state));
            }
        }
    }

    /// The ROM name a layout files a game's states under.
    fn rom_name(config: &SaveStateConfig, game_path: &str) -> String {
        if config.nofileextension {
            file_system_util::get_stem(loaded_path(config, game_path))
        } else {
            file_system_util::get_file_name(game_path)
        }
    }

    /// `hasSaveStates(game)`, for a game of this system.
    pub fn has_save_states(&self, game_path: &str) -> bool {
        if self.states.is_empty() {
            return false;
        }

        let name = file_system_util::get_file_name(game_path);
        if self.states.contains_key(&name) {
            return true;
        }

        self.configs
            .iter()
            .filter(|rs| rs.nofileextension)
            .any(|rs| {
                let stem = file_system_util::get_stem(loaded_path(rs, game_path));
                self.states.contains_key(&stem)
            })
    }

    /// `getSaveStates(game, config)`, for a game of this system: its
    /// states, of `config` only when given.
    pub fn get_save_states(
        &self,
        game_path: &str,
        config: Option<&SaveStateConfig>,
    ) -> Vec<Rc<SaveState>> {
        let mut ret = Vec::new();
        for rs in &self.configs {
            if config.is_some_and(|c| !c.equals(rs)) {
                continue;
            }
            let name = Self::rom_name(rs, game_path);
            if let Some(list) = self.states.get(&name) {
                ret.extend(
                    list.iter()
                        .filter(|item| item.config.as_ref().is_some_and(|c| rs.equals(c)))
                        .cloned(),
                );
            }
        }
        ret
    }

    /// `getNextFreeSlot(game, config)`: the slot after the highest one,
    /// the first slot without states; [`SLOT_NONE`] when none is free.
    ///
    /// Batocera bug fixed: with an auto save but no numbered state the
    /// search found no slot and copying the auto save to a free slot did
    /// nothing; the first slot is free then.
    ///
    /// MiSTer (fixed slots): past the last slot, the first gap.
    pub fn get_next_free_slot(&self, game_path: &str, config: Option<&SaveStateConfig>) -> i32 {
        let states = self.get_save_states(game_path, config);
        let first = config.map_or(0, |c| c.firstslot);

        let highest = states.iter().map(|s| s.slot).filter(|&s| s >= 0).max();
        let Some(highest) = highest else {
            return first;
        };
        if highest >= MAX_SLOT {
            return SLOT_NONE;
        }

        match config.filter(|c| c.has_slot_limit()) {
            Some(c) if highest >= c.last_slot => (c.firstslot..=c.last_slot)
                .find(|slot| !states.iter().any(|s| s.slot == *slot))
                .unwrap_or(SLOT_NONE),
            _ => highest + 1,
        }
    }

    /// `renumberSlots(game, config)`: lists the folders again, then moves
    /// the game's states of `config` to consecutive slots from the first
    /// one. Fixed slots (MiSTer) are not renumbered: they are what the
    /// core's keys and menu load.
    pub fn renumber_slots(&mut self, game_path: &str, config: Option<&SaveStateConfig>) {
        self.refresh();
        if config.is_some_and(SaveStateConfig::has_slot_limit) {
            return;
        }

        let mut states = self.get_save_states(game_path, config);
        if states.is_empty() {
            return;
        }

        states.sort_by_key(|s| s.slot);

        let mut slot = config.map_or(0, |c| c.firstslot);
        for state in states {
            if state.slot < 0 {
                continue;
            }
            if state.slot != slot {
                state.copy_to_slot(slot, true);
            }
            slot += 1;
        }
    }

    /// `getGameAutoSave(game)`: the auto save of the game's current
    /// emulator and core (else of its emulator, else of the first
    /// layout), or a new auto save.
    pub fn get_game_auto_save(&self, game_path: &str, emulator: &str, core: &str) -> SaveState {
        let current = self
            .configs
            .iter()
            .find(|c| c.emulator == emulator && c.core == core)
            .or_else(|| self.configs.iter().find(|c| c.emulator == emulator))
            .or_else(|| self.configs.first());

        if let Some(current) = current
            && let Some(state) = self
                .get_save_states(game_path, Some(current))
                .into_iter()
                .find(|x| x.slot == SLOT_AUTO)
        {
            return (*state).clone();
        }

        SaveState::pseudo(SLOT_AUTO)
    }
}

/// The path whose name a layout gives a game's states: MiSTer extracts a
/// gzip's one member (`Game.nes.gz` holds `Game.nes`) and Main names the
/// states after the loaded file (`Game_1.ss`); otherwise `game_path`.
fn loaded_path<'a>(config: &SaveStateConfig, game_path: &'a str) -> &'a str {
    let n = game_path.len();
    if config.emulator == "mister"
        && n > 3
        && game_path.is_char_boundary(n - 3)
        && game_path[n - 3..].eq_ignore_ascii_case(".gz")
    {
        &game_path[..n - 3]
    } else {
        game_path
    }
}

/// The file name of a generic path.
fn file_name_of(path: &str) -> &str {
    path.rfind('/').map_or(path, |i| &path[i + 1..])
}

/// `getFileModificationDate(path)`: seconds since the epoch, 0 when
/// unknown.
fn modification_time(path: &str) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}
