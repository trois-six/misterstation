//! Batocera's `SaveState`: one save-state file (or a pseudo state: new
//! game, new auto save, none), its screenshot, and what launching a game
//! from it adds to the launch command. Re-implemented from Batocera's
//! behavior; not part of RetroPie ES.
//!
//! Batocera appends `-state_slot`, `-state_file` and `-autosave`
//! arguments to every command (its `emulatorlauncher` protocol), and with
//! its built-in RetroArch layout (`racommands`) copies the chosen state
//! over RetroArch's auto state, backs files up and compares MD5s after
//! the game ([`RetroArchFiles`]). MiSTerStation never changes an ES
//! command (E7): the same values are offered as `<command>` placeholders
//! ([`LaunchArgs`]). The built-in layout, and so the copies, exist on a
//! Batocera installation only (`config::get_save_state_configs`).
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
    /// `-autosave` written after `-state_slot` (the RetroArch layout's
    /// `-state_slot <n> -autosave 1`, Batocera's order).
    pub autosave_after_slot: bool,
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
        let autosave = self
            .autosave
            .map(|autosave| format!("-autosave {}", i32::from(autosave)));
        if !self.autosave_after_slot {
            parts.extend(autosave.clone());
        }
        if let Some(slot) = self.state_slot {
            parts.push(format!("-state_slot {slot}"));
        }
        if self.autosave_after_slot {
            parts.extend(autosave);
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
    /// The state's layout is Batocera's built-in RetroArch one
    /// (`racommands`).
    #[must_use]
    pub fn racommands(&self) -> bool {
        self.config.as_ref().is_some_and(|c| c.racommands)
    }

    /// `setupSaveState(game, command)`: what the launch adds (the files
    /// of the RetroArch layout are [`setup_retroarch_files`](Self::setup_retroarch_files)).
    pub fn setup_save_state(&self, ctx: &SetupContext) -> LaunchArgs {
        let mut args = LaunchArgs::default();
        let racommands = self.racommands();

        // Savestate has core information ? Setup correct emulator/core
        if self.slot >= SLOT_AUTO
            && ctx.other_emulator
            && !racommands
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
            if racommands || self.file_name.is_empty() {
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
        } else {
            let slot = if incremental_save_states {
                next_slot
            } else {
                self.slot
            };
            args.state_slot = Some(slot);
            if racommands {
                // Run game, and activate AutoSave to load it
                if !self.file_name.is_empty() {
                    args.autosave = Some(true);
                    args.autosave_after_slot = true;
                }
            } else {
                args.state_file = Some(self.file_name.clone());
            }
        }

        args
    }

    /// The file side of `setupSaveState` for the RetroArch layout
    /// (`racommands`), run right before the game: RetroArch's auto state
    /// (`<rom>.state.auto`) and its `.png` are renamed `.bak`, the chosen
    /// state copied over the auto state (which `-autosave 1` makes
    /// RetroArch load) and, with incremental slots, to the next free slot,
    /// its MD5 kept. `None` for another layout or a pseudo state.
    ///
    /// Batocera bug fixed: Batocera made the backup for any state but the
    /// auto save while its restoration ([`RetroArchFiles::on_game_ended`])
    /// skips negative slots, so a START NEW GAME of this layout would have
    /// lost the auto state; only real slots (0 and up) get the copies here
    /// (Batocera's pseudo states never have the layout, so nothing
    /// observable changes).
    ///
    /// Batocera bugs fixed, so that no save is ever lost (SEC-14):
    ///
    /// * a game interrupted (a crash, a power cut, the box switched off)
    ///   left the backup behind and the auto state holding the copy of
    ///   the state the launch loaded; the next launch's backup then
    ///   removed that `.bak`, losing the user's own auto state for good.
    ///   A backup left there is put back first ([`restore_backup`], what
    ///   the end of the game does), by [`Self::restore_interrupted`] for
    ///   every launch of the layout;
    /// * the file in the next free slot was removed before the copy, so
    ///   a copy that could not be made (no space left on the device) lost
    ///   what the slot held; nothing is removed, the copy replaces it in
    ///   one step ([`copy_over`]) or the slot keeps its file;
    /// * a copy was written straight over its destination, so an
    ///   interrupted copy left a truncated state (and `std::fs::copy`
    ///   does not flush it to the device): the bytes go to a temporary
    ///   file, are flushed, then renamed over the destination;
    /// * every error was ignored: they are logged.
    ///
    /// A state without a file (never one of the repository) is left
    /// alone: its folder is unknown, so the `.auto` path would be made up.
    #[must_use]
    pub fn setup_retroarch_files(&self, ctx: &SetupContext) -> Option<RetroArchFiles> {
        if !self.racommands() || self.slot < 0 || self.file_name.is_empty() {
            return None;
        }
        let incremental_save_states = ctx.incremental_setting && ctx.supports_incremental;

        // Copy to state.auto file
        let auto_file = self.make_state_filename(SLOT_AUTO, true, false);
        back_up(&auto_file);
        // Copy to state.auto.png file
        let auto_image = format!("{auto_file}.png");
        back_up(&auto_image);

        let mut files = RetroArchFiles {
            auto_file,
            auto_image,
            new_slot_file: String::new(),
            new_slot_checksum: String::new(),
        };

        copy_over(&self.file_name, &files.auto_file);

        if incremental_save_states && ctx.next_slot >= 0 && self.slot + 1 != ctx.next_slot {
            // Copy file to new slot, if the users want to reload the
            // saved game in the slot directly from retroach
            let new_slot_file = self.make_state_filename(ctx.next_slot, true, false);
            if copy_over(&self.file_name, &new_slot_file) {
                files.new_slot_checksum = crate::app::hasher::get_md5(&self.file_name, false);
                files.new_slot_file = new_slot_file;
            }
        }
        Some(files)
    }

    /// The backups a game interrupted left behind, put back before this
    /// launch of the RetroArch layout touches them (SEC-14): the auto
    /// state and its screenshot of the launch that did not come back hold
    /// the copy its state made, which the end of a game throws away
    /// anyway, and their `.bak` the user's own files.
    pub fn restore_interrupted(&self) {
        if !self.racommands() || self.file_name.is_empty() {
            return;
        }
        let auto_file = self.make_state_filename(SLOT_AUTO, true, false);
        let auto_image = format!("{auto_file}.png");
        for file in [&auto_file, &auto_image] {
            if restore_backup(file) {
                log::info!("SaveState - a game was interrupted: \"{file}\" put back");
            }
        }
    }
}

/// `<path>` renamed `<path>.bak`, when it exists. A `.bak` of a game
/// interrupted is put back first (SEC-14): the rename never removes the
/// user's own file.
fn back_up(path: &str) {
    restore_backup(path);
    if super::config::file_exists(path) {
        let backup = format!("{path}.bak");
        if let Err(e) = std::fs::rename(path, &backup) {
            log::error!("SaveState - \"{path}\" could not be backed up: {e}");
        }
    }
}

/// `<path>.bak` renamed back to `<path>`, when it exists, and whether it
/// was. The rename replaces `<path>` in one step, so neither file is ever
/// the only copy left.
fn restore_backup(path: &str) -> bool {
    let backup = format!("{path}.bak");
    if !super::config::file_exists(&backup) {
        return false;
    }
    if let Err(e) = std::fs::rename(&backup, path) {
        log::error!("SaveState - \"{backup}\" could not be put back: {e}");
        return false;
    }
    true
}

/// A copy of `src` over `dst` that can lose neither (SEC-14): the bytes
/// go to a temporary file next to `dst`, are flushed to the device, then
/// renamed over `dst` in one step, so `dst` holds either its own bytes or
/// all of the new ones. Whether it was copied; errors are logged.
pub(super) fn copy_over(src: &str, dst: &str) -> bool {
    let temp = format!("{dst}.tmp");
    match copy_to_temp(src, &temp).and_then(|()| std::fs::rename(&temp, dst)) {
        Ok(()) => true,
        Err(e) => {
            log::error!("SaveState - \"{src}\" could not be copied to \"{dst}\": {e}");
            let _ = std::fs::remove_file(&temp);
            false
        }
    }
}

/// `path` removed, when it is there; an error other than its absence is
/// logged.
fn remove(path: &str) {
    if let Err(e) = std::fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        log::error!("SaveState - \"{path}\" could not be removed: {e}");
    }
}

/// `src` copied to `temp` (an older one overwritten) and flushed to the
/// device.
fn copy_to_temp(src: &str, temp: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut from = std::fs::File::open(src)?;
    let mut to = std::fs::File::create(temp)?;
    std::io::copy(&mut from, &mut to)?;
    to.flush()?;
    to.sync_all()
}

/// The files a launch of the RetroArch layout changed
/// ([`SaveState::setup_retroarch_files`]), put back after the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetroArchFiles {
    /// RetroArch's auto state (`mAutoFileBackup`).
    pub auto_file: String,
    /// Its screenshot (`mAutoImageBackup`).
    pub auto_image: String,
    /// The copy in the next free slot (`mNewSlotFile`), `""` for none.
    pub new_slot_file: String,
    /// The MD5 of the copied state (`mNewSlotCheckSum`), `""` for none.
    pub new_slot_checksum: String,
}

impl RetroArchFiles {
    /// `SaveState::onGameEnded`'s RetroArch part: the next slot's copy
    /// removed when the game did not change it (same MD5), then the auto
    /// state and its screenshot replaced by their `.bak`.
    ///
    /// Batocera bug fixed (SEC-14): Batocera removed the file and then
    /// renamed the backup over it, so an interrupted rename left neither;
    /// the backup is renamed over the file in one step ([`restore_backup`]),
    /// and the file (the copy this launch made) is removed only when there
    /// is no backup to put back, as Batocera does.
    pub fn on_game_ended(&self) {
        if !self.new_slot_checksum.is_empty() && super::config::file_exists(&self.new_slot_file) {
            // Check if the file in the slot has changed. If it's the same,
            // then delete it & clear the slot
            if crate::app::hasher::get_md5(&self.new_slot_file, false) == self.new_slot_checksum {
                remove(&self.new_slot_file);
            }
        }
        for file in [&self.auto_file, &self.auto_image] {
            if !restore_backup(file) {
                remove(file);
            }
        }
    }
}
