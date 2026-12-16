//! Long-press input helper: one button, two actions (a short press and a
//! 500 ms hold).
//!
//! Not an ES file: re-implemented from the behavior of Batocera's
//! `MultiStateInput` (feature A10 of the Batocera inventory). A view keeps
//! one `MultiStateInput` per watched button, feeds it every input event
//! (`is_short_pressed`) and its frame time (`is_long_pressed`):
//!
//! * pressing the button arms it and starts counting the hold time;
//! * releasing it before [`HOLD_TIME`] is a short press
//!   (`is_short_pressed` returns `true` on the release);
//! * holding it [`HOLD_TIME`] ms is a long press (`is_long_pressed` returns
//!   `true` once, during the update that crosses the threshold); the
//!   release that follows is then ignored;
//! * any other input disarms it (neither press fires).
//!
//! Cost: two fields per watched button. `is_long_pressed` is a single bool
//! test while the button is up, so views that never press it pay nothing;
//! the hold time is only accumulated while the button is held.
//!
//! Usage:
//! ```
//! use misterstation::core::multi_state_input::MultiStateInput;
//! # use misterstation::core::input_config::{Input, InputConfig};
//! let mut select = MultiStateInput::new("select");
//! # let config = InputConfig::new(-1, "Keyboard", "-1");
//! # let input = Input::default();
//! // in input():
//! if select.is_short_pressed(&config, input) {
//!     // short action
//! }
//! // in update(delta_time):
//! if select.is_long_pressed(16) {
//!     // long action
//! }
//! ```

use super::input_config::{Input, InputConfig, button_back, button_ok, button_x, button_y};

/// The hold time, in milliseconds, that makes a press a long press.
pub const HOLD_TIME: i32 = 500; // ms

/// A watched button with a short and a long press.
#[derive(Debug, Clone)]
pub struct MultiStateInput {
    button_name: String,
    time_holding_button: i32,
    is_pressed: bool,
}

impl MultiStateInput {
    /// Watches `button_name`: an input name (`"select"`, `"x"`...) or
    /// `"OK"` / `"BACK"` for the confirm / cancel buttons (Batocera's
    /// `BUTTON_OK` / `BUTTON_BACK`, which follow `InvertButtons`: see
    /// [`button_ok`]). `"x"` and `"y"` are the X and Y actions, which
    /// follow `InvertXYButtons` ([`button_x`]).
    pub fn new(button_name: &str) -> Self {
        Self {
            button_name: button_name.to_owned(),
            time_holding_button: 0,
            is_pressed: false,
        }
    }

    /// Feeds an input event; true on the release of a short press.
    ///
    /// A press of the watched button arms it and restarts the hold time;
    /// any other input disarms it.
    pub fn is_short_pressed(&mut self, config: &InputConfig, input: Input) -> bool {
        let button_name = match self.button_name.as_str() {
            "OK" => button_ok(),
            "BACK" => button_back(),
            // the X and Y actions follow `InvertXYButtons`
            "x" => button_x(),
            "y" => button_y(),
            name => name,
        };

        if config.is_mapped_to(button_name, input) {
            let pressed = input.value != 0;

            if pressed == self.is_pressed {
                return false;
            }

            self.is_pressed = pressed;
            if !self.is_pressed {
                return true;
            }

            self.time_holding_button = 0;
        } else {
            self.is_pressed = false;
        }

        false
    }

    /// Advances the hold time by `delta_time` ms; true once when the button
    /// has been held [`HOLD_TIME`] ms (the following release is then not a
    /// short press).
    pub fn is_long_pressed(&mut self, delta_time: i32) -> bool {
        if self.is_pressed {
            self.time_holding_button += delta_time;
            if self.time_holding_button >= HOLD_TIME {
                self.is_pressed = false;
                return true;
            }
        }

        false
    }

    /// MiSTerStation addition: true while the watched button is held and
    /// its long press has not fired yet. A view lets the power saver sleep
    /// when this is false: the long press needs frame times only while the
    /// button is held.
    pub fn is_held(&self) -> bool {
        self.is_pressed
    }

    /// The watched button, as given to [`new`](Self::new).
    #[cfg(test)]
    pub fn button_name(&self) -> &str {
        &self.button_name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::keycodes::{SDLK_ESCAPE, SDLK_RETURN, SDLK_x};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, false)
    }

    fn keyboard() -> InputConfig {
        let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        cfg.map_input(
            "a",
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_RETURN, 1, true),
        );
        cfg.map_input(
            "b",
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_ESCAPE, 1, true),
        );
        cfg.map_input(
            "x",
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_x, 1, true),
        );
        cfg
    }

    #[test]
    fn a_quick_release_is_a_short_press() {
        // ("x" follows InvertXYButtons)
        let _lock = crate::core::test_lock::lock();
        let cfg = keyboard();
        let mut x = MultiStateInput::new("x");
        assert_eq!(x.button_name(), "x");
        assert!(!x.is_held());

        assert!(!x.is_short_pressed(&cfg, key(SDLK_x, 1)));
        assert!(x.is_held());
        assert!(!x.is_long_pressed(300));
        assert!(!x.is_long_pressed(199));
        assert!(x.is_short_pressed(&cfg, key(SDLK_x, 0)));
        assert!(!x.is_held());
        // nothing more once released
        assert!(!x.is_long_pressed(1000));
        // a repeated release is not another short press
        assert!(!x.is_short_pressed(&cfg, key(SDLK_x, 0)));
    }

    #[test]
    fn a_hold_is_one_long_press_and_no_short_press() {
        let _lock = crate::core::test_lock::lock();
        let cfg = keyboard();
        let mut x = MultiStateInput::new("x");

        x.is_short_pressed(&cfg, key(SDLK_x, 1));
        assert!(!x.is_long_pressed(499));
        assert!(x.is_long_pressed(1));
        assert!(!x.is_held());
        // fires once
        assert!(!x.is_long_pressed(1000));
        // the release after a long press is ignored
        assert!(!x.is_short_pressed(&cfg, key(SDLK_x, 0)));

        // a new press restarts the hold time
        x.is_short_pressed(&cfg, key(SDLK_x, 1));
        assert!(!x.is_long_pressed(400));
        x.is_short_pressed(&cfg, key(SDLK_x, 0));
        x.is_short_pressed(&cfg, key(SDLK_x, 1));
        assert!(!x.is_long_pressed(400));
        assert!(x.is_long_pressed(100));
    }

    #[test]
    fn another_input_disarms_the_button() {
        let _lock = crate::core::test_lock::lock();
        let cfg = keyboard();
        let mut x = MultiStateInput::new("x");

        x.is_short_pressed(&cfg, key(SDLK_x, 1));
        // pressing (or releasing) anything else cancels both actions
        assert!(!x.is_short_pressed(&cfg, key(SDLK_RETURN, 1)));
        assert!(!x.is_held());
        assert!(!x.is_long_pressed(1000));
        assert!(!x.is_short_pressed(&cfg, key(SDLK_x, 0)));

        // a repeated press event does not restart the hold time
        x.is_short_pressed(&cfg, key(SDLK_x, 1));
        assert!(!x.is_long_pressed(300));
        assert!(!x.is_short_pressed(&cfg, key(SDLK_x, 1)));
        assert!(x.is_long_pressed(200));
    }

    #[test]
    fn ok_and_back_are_the_confirm_and_cancel_buttons() {
        let _lock = crate::core::test_lock::lock();
        let cfg = keyboard();
        let mut ok = MultiStateInput::new("OK");
        ok.is_short_pressed(&cfg, key(SDLK_RETURN, 1));
        assert!(ok.is_short_pressed(&cfg, key(SDLK_RETURN, 0)));

        let mut back = MultiStateInput::new("BACK");
        back.is_short_pressed(&cfg, key(SDLK_ESCAPE, 1));
        assert!(back.is_long_pressed(HOLD_TIME));

        // an unmapped name never fires
        let mut none = MultiStateInput::new("select");
        none.is_short_pressed(&cfg, key(SDLK_x, 1));
        assert!(!none.is_held());
    }

    #[test]
    fn invert_buttons_swaps_ok_and_back() {
        let _lock = crate::core::test_lock::lock();
        crate::core::settings::set_bool(crate::core::input_config::INVERT_BUTTONS, true);
        let cfg = keyboard();
        // OK is now "b" (Escape here), BACK "a" (Return)
        let mut ok = MultiStateInput::new("OK");
        ok.is_short_pressed(&cfg, key(SDLK_ESCAPE, 1));
        assert!(ok.is_short_pressed(&cfg, key(SDLK_ESCAPE, 0)));
        ok.is_short_pressed(&cfg, key(SDLK_RETURN, 1));
        assert!(!ok.is_held());

        let mut back = MultiStateInput::new("BACK");
        back.is_short_pressed(&cfg, key(SDLK_RETURN, 1));
        assert!(back.is_long_pressed(HOLD_TIME));
    }
}
