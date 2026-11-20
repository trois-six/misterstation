//! Batocera's `SaveState`: one save-state file (or a pseudo state: new
//! game, new auto save, none), its screenshot, and what launching a game
//! from it adds to the launch command. Re-implemented from Batocera's
//! behavior; not part of RetroPie ES.
//!
//! Batocera appends `-state_slot`, `-state_file` and `-autosave`
//! arguments to every command (its `emulatorlauncher` protocol), and with
//! its built-in RetroArch layout (`racommands`) copies the chosen state
//! over RetroArch's auto state, backs files up and compares MD5s after
//! the game. MiSTerStation never changes an ES command (E7) and has no
//! built-in layout (K1): the same values are offered as `<command>`
//! placeholders ([`LaunchArgs`]) and no file is copied around a launch.

use std::rc::Rc;

use super::config::SaveStateConfig;
use crate::app::file_data::{Piece, PlaceholderValue};
use crate::core::utils::time_util::{self, TimeT};

/// `SaveState(-99)`, `isSlotValid() == false`: no state (a plain launch).
pub const SLOT_NONE: i32 = -99;
/// The auto save (`-1`).
pub const SLOT_AUTO: i32 = -1;
/// START NEW GAME (`-2`): a new game without the auto save.
pub const SLOT_NEW_GAME: i32 = -2;

/// Batocera's `SaveState`.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveState {
    pub rom: String,
    pub file_name: String,
    pub screenshot: String,
    pub file_generator: String,
    pub image_generator: String,
    pub has_autosave: bool,
    pub slot: i32,
    /// `creationDate`: the file's modification time.
    pub creation_date: TimeT,
    pub config: Option<Rc<SaveStateConfig>>,
}

impl SaveState {
    /// `SaveState(slotId)`: a pseudo state.
    pub fn pseudo(slot: i32) -> Self {
        Self {
            rom: String::new(),
            file_name: String::new(),
            screenshot: String::new(),
            file_generator: String::new(),
            image_generator: String::new(),
            has_autosave: false,
            slot,
            creation_date: 0,
            config: None,
        }
    }

    /// `isSlotValid()`.
    pub fn is_slot_valid(&self) -> bool {
        self.slot != SLOT_NONE
    }

    /// `getScreenShot()`.
    pub fn get_screen_shot(&self) -> &str {
        &self.screenshot
    }

    /// `creationDate.toLocalTimeString()`: `%x %R`.
    pub fn creation_date_string(&self) -> String {
        time_util::time_to_locale_string(self.creation_date, "%x %R")
    }

    /// `makeStateFilename(slot, fullPath, useImageGenerator)`.
    pub fn make_state_filename(
        &self,
        slot: i32,
        full_path: bool,
        use_image_generator: bool,
    ) -> String {
        let generator = if use_image_generator {
            &self.image_generator
        } else {
            &self.file_generator
        };
        let ret = expand_slot(generator, slot);

        if full_path {
            return format!("{}/{ret}", parent_of(&self.file_name));
        }
        ret
    }

    /// `remove()`: deletes the state and its screenshot.
    pub fn remove(&self) {
        if !self.is_slot_valid() {
            return;
        }
        if !self.file_name.is_empty() {
            let _ = std::fs::remove_file(&self.file_name);
        }
        if !self.get_screen_shot().is_empty() {
            let _ = std::fs::remove_file(self.get_screen_shot());
        }
    }

    /// `copyToSlot(slot, move)`: copies (or renames) the state and its
    /// screenshot to `slot`.
    pub fn copy_to_slot(&self, slot: i32, do_move: bool) -> bool {
        if slot < 0 {
            return false;
        }
        if !super::config::file_exists(&self.file_name) {
            return false;
        }

        let dest_state = self.make_state_filename(slot, true, false);
        let dest_state_image = self.make_state_filename(slot, true, true);
        let has_image = !self.get_screen_shot().is_empty() && !self.image_generator.is_empty();

        if do_move {
            let _ = std::fs::rename(&self.file_name, &dest_state);
            if has_image {
                let _ = std::fs::rename(self.get_screen_shot(), &dest_state_image);
            }
        } else {
            let _ = std::fs::copy(&self.file_name, &dest_state);
            if has_image {
                let _ = std::fs::copy(self.get_screen_shot(), &dest_state_image);
            }
        }

        true
    }
}

/// The `{{slot}}` placeholders of a generator for `slot` (`.auto` for the
/// auto save: "only for the default behavior").
pub fn expand_slot(generator: &str, slot: i32) -> String {
    if slot < 0 {
        return generator
            .replace("{{slot}}", ".auto")
            .replace("{{slot0}}", ".auto")
            .replace("{{slot00}}", ".auto")
            .replace("{{slot2d}}", ".auto");
    }
    let two = format!("{slot:02}");
    generator
        .replace(
            "{{slot}}",
            &if slot == 0 {
                String::new()
            } else {
                slot.to_string()
            },
        )
        .replace("{{slot0}}", &slot.to_string())
        .replace("{{slot00}}", &two)
        .replace("{{slot2d}}", &two)
}

/// `getParent(path)` of a generic path.
fn parent_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// What a launch from a state adds to the command (Batocera's
/// `setupSaveState` arguments), expanded by the `<command>` placeholders
/// of [`super::expand_placeholder`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchArgs {
    /// `-state_slot <n>`: the slot the emulator loads or saves into.
    pub state_slot: Option<i32>,
    /// `-state_file "<path>"`: the state to load.
    pub state_file: Option<String>,
    /// `-autosave 0|1`.
    pub autosave: Option<bool>,
    /// `-emulator` / `-core`: the state belongs to another emulator or
    /// core than the game's current one.
    pub emulator_core: Option<(String, String)>,
}

impl LaunchArgs {
    /// Batocera's appended arguments, as one string (no leading space):
    /// `-state_slot <n> -state_file "<path>"`, `-autosave 1 -state_slot
    /// <n>`... in Batocera's order.
    pub fn to_command_line(&self) -> String {
        PlaceholderValue::pieces(self.to_pieces()).text()
    }

    /// The same arguments, piece by piece: Batocera's text, the path
    /// between double quotes as is.
    ///
    /// Batocera bug fixed (SEC-7): the path is put between double quotes as
    /// is, so a state named `x$(reboot).state1` (from the ROM's name) ran
    /// `reboot`. The text stays Batocera's, with backslashes added where it
    /// would not hold, or the launch is refused
    /// (`file_data::expand_command`).
    pub fn to_pieces(&self) -> Vec<Piece> {
        let mut parts: Vec<String> = Vec::new();
        if let Some(autosave) = self.autosave {
            parts.push(format!("-autosave {}", i32::from(autosave)));
        }
        if let Some(slot) = self.state_slot {
            parts.push(format!("-state_slot {slot}"));
        }
        let mut pieces = vec![Piece::literal(parts.join(" "))];
        if let Some(file) = &self.state_file {
            let space = if parts.is_empty() { "" } else { " " };
            pieces.extend([
                Piece::literal(format!("{space}-state_file ")),
                Piece::quoted(file.clone()),
            ]);
        }
        pieces
    }
}

/// What `setupSaveState` needs to know about the game and its states.
#[derive(Debug, Clone, Copy)]
pub struct SetupContext {
    /// The state's layout is not the game's current emulator / core.
    pub other_emulator: bool,
    /// `incremental` of the state's layout (or of any layout of the
    /// system, for a plain launch).
    pub supports_incremental: bool,
    /// `getNextFreeSlot(game, config)`.
    pub next_slot: i32,
    /// `SystemConf::getIncrementalSaveStates()`.
    pub incremental_setting: bool,
    /// `SystemConf::getIncrementalSaveStatesUseCurrentSlot()`.
    pub use_current_slot: bool,
}

impl SaveState {
    /// `setupSaveState(game, command)` without the RetroArch
    /// (`racommands`) branches: what the launch adds.
    pub fn setup_save_state(&self, ctx: &SetupContext) -> LaunchArgs {
        let mut args = LaunchArgs::default();

        // Savestate has core information ? Setup correct emulator/core
        if self.slot >= SLOT_AUTO
            && ctx.other_emulator
            && let Some(config) = &self.config
        {
            args.emulator_core = Some((config.emulator.clone(), config.core.clone()));
        }

        // We start games with new slots : If the users saves the game, we
        // don't loose the previous save
        let next_slot = ctx.next_slot;

        if !self.is_slot_valid() {
            if next_slot > 0 && !ctx.use_current_slot && ctx.supports_incremental {
                // We start a game normally but there are saved games :
                // Start game on next free slot to avoid loosing a saved game
                args.state_slot = Some(next_slot);
            }
            return args;
        }

        let incremental_save_states = ctx.incremental_setting && ctx.supports_incremental;

        if self.slot == SLOT_AUTO {
            // Run current AutoSave
            if self.file_name.is_empty() {
                args.autosave = Some(true);
                args.state_slot = Some(next_slot);
            } else {
                args.state_slot = Some(next_slot);
                args.state_file = Some(self.file_name.clone());
            }
        } else if self.slot == SLOT_NEW_GAME {
            // Run new game without AutoSave
            args.autosave = Some(false);
            args.state_slot = Some(next_slot);
        } else if incremental_save_states {
            args.state_slot = Some(next_slot);
            args.state_file = Some(self.file_name.clone());
        } else {
            args.state_slot = Some(self.slot);
            args.state_file = Some(self.file_name.clone());
        }

        args
    }
}
