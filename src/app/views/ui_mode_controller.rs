//! Port of `es-app/src/views/UIModeController.{h,cpp}`: the UI mode (Full,
//! Kiosk, Kid) and the passkey sequence that unlocks the Full mode.
//!
//! `UIModeController::getInstance()->foo()` is `ui_mode_controller::foo()`:
//! the singleton is thread-local state created on first use (reading the
//! `UIMode` and `UIMode_passkey` settings, like ES's constructor).

use std::cell::RefCell;

use crate::app::views::view_controller;
use crate::core::input_config::{Input, InputConfig, InputType};
use crate::core::locale::n_;
use crate::core::settings;
use crate::core::utils::string_util;

/// `class UIModeController`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UIModeController {
    // default passkeyseq = "uuddlrlrba", as defined in the setting 'UIMode_passkey'.
    pass_key_sequence: String,
    pass_key_counter: usize,
    current_ui_mode: String,
}

/// `mUIModes` (their names translated where listed, as Batocera does).
const UI_MODES: [&str; 3] = [n_("Full"), n_("Kiosk"), n_("Kid")];

/// `mInputVals`.
const INPUT_VALS: [&str; 8] = ["up", "down", "left", "right", "a", "b", "x", "y"];

thread_local! {
    /// `UIModeController::sInstance`.
    static INSTANCE: RefCell<Option<UIModeController>> = const { RefCell::new(None) };
}

/// `getInstance()` for the duration of `f`.
fn with<R>(f: impl FnOnce(&mut UIModeController) -> R) -> R {
    INSTANCE.with(|i| f(i.borrow_mut().get_or_insert_with(UIModeController::new)))
}

impl Default for UIModeController {
    fn default() -> Self {
        Self::new()
    }
}

impl UIModeController {
    /// `UIModeController()`.
    pub fn new() -> Self {
        Self {
            pass_key_sequence: settings::get_string("UIMode_passkey"),
            pass_key_counter: 0,
            current_ui_mode: settings::get_string("UIMode"),
        }
    }

    /// `monitorUIMode()`: returns whether the mode changed (the caller then
    /// reloads the views, see [`monitor_ui_mode`]).
    ///
    /// Called every frame: the setting is compared in place (Batocera only
    /// looks when the setting changes; ES copied it every frame).
    fn monitor_ui_mode(&mut self) -> bool {
        let changed = settings::with_string("UIMode", |uimode| {
            uimode.unwrap_or("") != self.current_ui_mode
        });
        if changed {
            // UIMODE HAS CHANGED
            self.current_ui_mode = settings::get_string("UIMode");
            // (the displayed lists depend on the kiosk mode)
            crate::app::file_data::data_changed();
            return true;
        }
        false
    }

    /// `listen(config, input)`: monitors input for the passkey; returns true
    /// (consumes input) when the UI mode change is triggered.
    pub fn listen(&mut self, config: &InputConfig, input: Input) -> bool {
        // Reads the current input to listen for the passkey
        // sequence to unlock the UI mode. The progress is saved in mPassKeyCounter
        if settings::get_bool("Debug") {
            self.log_input(config, input);
        }

        if settings::get_string("UIMode") == "Full" || !self.is_valid_input(config, input) {
            return false; // Already unlocked, or invalid input, nothing to do here.
        }

        if !self.input_is_match(config, input) {
            self.pass_key_counter = 0; // current input is incorrect, reset counter
        }

        if self.pass_key_counter == self.pass_key_sequence.len() {
            self.unlock_ui_mode();
            return true;
        }
        false
    }

    /// `inputIsMatch`.
    fn input_is_match(&mut self, config: &InputConfig, input: Input) -> bool {
        // `mPassKeySequence[mPassKeyCounter]`: '\0' past the end
        let expected = self
            .pass_key_sequence
            .as_bytes()
            .get(self.pass_key_counter)
            .copied()
            .unwrap_or(0);
        for valstring in INPUT_VALS {
            if config.is_mapped_like(valstring, input) && expected == valstring.as_bytes()[0] {
                self.pass_key_counter += 1;
                return true;
            }
        }
        false
    }

    /// `unlockUIMode()`: when we have reached the end of the list, trigger
    /// UI_mode unlock.
    fn unlock_ui_mode(&mut self) {
        log::debug!(
            " UIModeController::listen(): Passkey sequence completed, switching UIMode to full"
        );
        settings::set_string("UIMode", "Full");
        settings::save_file();
        self.pass_key_counter = 0;
    }

    /// `isUIModeFull()`.
    ///
    /// ES bug fixed (as Batocera): `ForceKid` also makes the mode not full
    /// (ES reported Full and Kid at once).
    pub fn is_ui_mode_full(&self) -> bool {
        self.current_ui_mode == "Full"
            && !settings::get_bool("ForceKiosk")
            && !settings::get_bool("ForceKid")
    }

    /// `isUIModeKid()`.
    pub fn is_ui_mode_kid(&self) -> bool {
        settings::get_bool("ForceKid")
            || (self.current_ui_mode == "Kid" && !settings::get_bool("ForceKiosk"))
    }

    /// `isUIModeKiosk()`.
    pub fn is_ui_mode_kiosk(&self) -> bool {
        settings::get_bool("ForceKiosk")
            || (self.current_ui_mode == "Kiosk" && !settings::get_bool("ForceKid"))
    }

    /// `getUIModes()`.
    pub fn get_ui_modes(&self) -> Vec<String> {
        UI_MODES.iter().map(|m| (*m).to_owned()).collect()
    }

    /// `getFormattedPassKeyStr()`: the passkey as a comma-separated string
    /// of arrows and button letters.
    pub fn get_formatted_pass_key_str(&self) -> String {
        // supported sequence-inputs: u (up), d (down), l (left), r (right), a, b, x, y

        let mut out = String::new();
        for c in self.pass_key_sequence.bytes() {
            // add a comma after the first entry
            out += if out.is_empty() { "" } else { ", " };

            match c {
                b'u' => out += &string_util::unicode2_chars(0x2191), // arrow pointing up
                b'd' => out += &string_util::unicode2_chars(0x2193), // arrow pointing down
                b'l' => out += &string_util::unicode2_chars(0x2190), // arrow pointing left
                b'r' => out += &string_util::unicode2_chars(0x2192), // arrow pointing right
                b'a' => out += "A",
                b'b' => out += "B",
                b'x' => out += "X",
                b'y' => out += "Y",
                _ => {}
            }
        }
        out
    }

    /// `logInput`.
    fn log_input(&self, config: &InputConfig, input: Input) {
        let mut mapname = String::new();
        let maps = config.get_mapped_to(input);
        for mn in maps {
            mapname += &mn;
            mapname += ", ";
        }
        log::debug!(
            "UIModeController::logInput( {} ):{}, isMappedTo= {}, value={}",
            config.get_device_name(),
            input.string(),
            mapname,
            input.value
        );
    }

    /// `isValidInput`.
    fn is_valid_input(&self, config: &InputConfig, input: Input) -> bool {
        // not a mapped input, so ignore; ignore all HAT inputs; not a key-down event
        !(config.get_mapped_to(input).is_empty()
            || input.r#type == InputType::Hat
            || input.value == 0)
    }
}

/// `UIModeController::getInstance()->listen(config, input)`.
pub fn listen(config: &InputConfig, input: Input) -> bool {
    with(|c| c.listen(config, input))
}

/// `UIModeController::getInstance()->getFormattedPassKeyStr()`.
pub fn get_formatted_pass_key_str() -> String {
    with(|c| c.get_formatted_pass_key_str())
}

/// `UIModeController::getInstance()->monitorUIMode()`: on a change of the
/// `UIMode` setting, `ViewController::get()->ReloadAndGoToStart()`.
pub fn monitor_ui_mode() {
    if with(UIModeController::monitor_ui_mode) {
        view_controller::reload_and_go_to_start();
    }
}

/// `UIModeController::getInstance()->isUIModeFull()`.
pub fn is_ui_mode_full() -> bool {
    with(|c| c.is_ui_mode_full())
}

/// `UIModeController::getInstance()->isUIModeKid()`.
pub fn is_ui_mode_kid() -> bool {
    with(|c| c.is_ui_mode_kid())
}

/// `UIModeController::getInstance()->isUIModeKiosk()`.
pub fn is_ui_mode_kiosk() -> bool {
    with(|c| c.is_ui_mode_kiosk())
}

/// `UIModeController::getInstance()->getUIModes()`.
pub fn get_ui_modes() -> Vec<String> {
    with(|c| c.get_ui_modes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::keycodes;
    use crate::core::input_config::DEVICE_KEYBOARD;
    use crate::core::utils::file_system_util::{set_home_path, test_home_lock};

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true)
    }

    fn keyboard() -> InputConfig {
        let config = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        config.map_input("up", key(keycodes::SDLK_UP, 1));
        config.map_input("down", key(keycodes::SDLK_DOWN, 1));
        config.map_input("left", key(keycodes::SDLK_LEFT, 1));
        config.map_input("right", key(keycodes::SDLK_RIGHT, 1));
        config.map_input("a", key(keycodes::SDLK_RETURN, 1));
        config.map_input("b", key(keycodes::SDLK_BACKSPACE, 1));
        config
    }

    #[test]
    fn passkey_sequence_unlocks_full_mode() {
        let _lock = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        set_home_path(dir.path().to_str().unwrap());
        std::fs::create_dir_all(dir.path().join(".emulationstation")).unwrap();
        settings::set_string("UIMode", "Kid");
        settings::set_string("UIMode_passkey", "uuddlrlrba");

        let config = keyboard();
        let mut c = UIModeController::new();
        assert!(c.is_ui_mode_kid() && !c.is_ui_mode_full() && !c.is_ui_mode_kiosk());
        assert_eq!(
            c.get_formatted_pass_key_str(),
            "\u{2191}, \u{2191}, \u{2193}, \u{2193}, \u{2190}, \u{2192}, \u{2190}, \u{2192}, B, A"
        );

        let seq = [
            keycodes::SDLK_UP,
            keycodes::SDLK_UP,
            keycodes::SDLK_DOWN,
            keycodes::SDLK_DOWN,
            keycodes::SDLK_LEFT,
            keycodes::SDLK_RIGHT,
            keycodes::SDLK_LEFT,
            keycodes::SDLK_RIGHT,
            keycodes::SDLK_BACKSPACE,
        ];

        // a wrong key resets the progress
        for k in &seq[..3] {
            assert!(!c.listen(&config, key(*k, 1)));
        }
        assert!(!c.listen(&config, key(keycodes::SDLK_BACKSPACE, 1)));
        assert_eq!(c.pass_key_counter, 0);
        // ES quirk: the wrong key is not re-tested as the start of the sequence
        assert!(!c.listen(&config, key(keycodes::SDLK_UP, 1)));
        assert_eq!(c.pass_key_counter, 1);
        c.pass_key_counter = 0;

        // key releases and unmapped keys are ignored
        for k in seq {
            assert!(!c.listen(&config, key(k, 1)));
            assert!(!c.listen(&config, key(k, 0)));
            assert!(!c.listen(&config, key(keycodes::SDLK_F1, 1)));
        }
        assert_eq!(c.pass_key_counter, 9);
        assert!(c.listen(&config, key(keycodes::SDLK_RETURN, 1)));
        assert_eq!(settings::get_string("UIMode"), "Full");
        assert_eq!(c.pass_key_counter, 0);
        // the current mode only changes when monitored
        assert!(c.is_ui_mode_kid());
        assert!(c.monitor_ui_mode());
        assert!(c.is_ui_mode_full());
        assert!(!c.monitor_ui_mode());

        // already unlocked: nothing to do
        assert!(!c.listen(&config, key(keycodes::SDLK_UP, 1)));
        settings::set_string("UIMode", "Full");
    }

    #[test]
    fn forced_modes() {
        let _lock = test_home_lock();
        settings::set_string("UIMode", "Full");
        let c = UIModeController::new();
        assert!(c.is_ui_mode_full());
        // ES bug fixed: ForceKid is not full too
        settings::set_bool("ForceKid", true);
        assert!(!c.is_ui_mode_full() && c.is_ui_mode_kid());
        settings::set_bool("ForceKid", false);

        settings::set_string("UIMode", "Kiosk");
        let c = UIModeController::new();
        assert!(c.is_ui_mode_kiosk());
        settings::set_bool("ForceKid", true);
        assert!(c.is_ui_mode_kid());
        assert!(!c.is_ui_mode_kiosk());
        settings::set_bool("ForceKiosk", true);
        // ForceKid wins for isUIModeKid, ForceKiosk for isUIModeKiosk
        assert!(c.is_ui_mode_kid() && c.is_ui_mode_kiosk() && !c.is_ui_mode_full());
        settings::set_bool("ForceKid", false);
        settings::set_bool("ForceKiosk", false);
        settings::set_string("UIMode", "Full");
        assert_eq!(c.get_ui_modes(), ["Full", "Kiosk", "Kid"]);
    }
}
