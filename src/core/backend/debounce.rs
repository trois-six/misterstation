//! The duplicate press filter: not an ES file, re-implemented from the
//! behaviour of Degauss (its README; Degauss's code is not used).
//!
//! A worn button, or a receiver repeating its reports, delivers one
//! physical press as two press and release pairs a few milliseconds
//! apart. With IGNORE DUPLICATE PRESSES on (`DebouncePresses`, off by
//! default: ES takes every press), a press of a control within
//! [`WINDOW_US`] of its previous press is dropped with its release. Held
//! buttons and presses repeated by hand are further apart: unchanged.
//!
//! Each device has its [`RepeatFilter`], fed by the event sources before
//! an event becomes ES's, with the time the kernel (evdev) or SDL gives
//! it, not the time it is read: a slow frame does not turn two presses
//! into one (SDL stamps an event when it reads it, once a frame at worst).
//!
//! Cost: one cell read per button event while off; on, a search among
//! the controls pressed so far (nothing is allocated once each was
//! pressed). No timer: no event is delayed.

use std::cell::Cell;

/// The setting turning the filter on.
pub const SETTING: &str = "DebouncePresses";

/// The time after a press in which another one of the same control is a
/// duplicate, in microseconds (Degauss's 40 ms).
pub const WINDOW_US: u64 = 40_000;

thread_local! {
    /// (the event sources and the menus live on the main thread)
    static ENABLED: Cell<bool> = const { Cell::new(false) };
}

/// Follows [`SETTING`]: called when the input starts and by the menu row.
pub fn set_enabled(on: bool) {
    ENABLED.set(on);
}

/// A control pressed at least once.
#[derive(Debug, Clone, Copy)]
struct Control {
    id: u64,
    /// The value of its last press kept (1, or a hat's direction).
    value: i32,
    /// When it was pressed.
    pressed_at: u64,
    /// The press being held is a duplicate: its release is dropped too.
    dropping: bool,
}

/// The presses of one device (or of one event source).
#[derive(Debug, Default)]
pub struct RepeatFilter {
    controls: Vec<Control>,
}

impl RepeatFilter {
    /// Whether an event goes on to ES: control `id` takes `value` (0:
    /// released) at `time_us`. Always true while the filter is off.
    pub fn keeps(&mut self, id: u64, value: i32, time_us: u64) -> bool {
        !ENABLED.get() || self.keeps_enabled(id, value, time_us)
    }

    fn keeps_enabled(&mut self, id: u64, value: i32, time_us: u64) -> bool {
        let known = self.controls.iter_mut().find(|c| c.id == id);
        if value == 0 {
            return known.is_none_or(|c| !std::mem::take(&mut c.dropping));
        }
        let Some(control) = known else {
            self.controls.push(Control {
                id,
                value,
                pressed_at: time_us,
                dropping: false,
            });
            return true;
        };
        // (a clock set back gives no elapsed time: the press is kept)
        let duplicate = control.value == value
            && time_us
                .checked_sub(control.pressed_at)
                .is_some_and(|elapsed| elapsed <= WINDOW_US);
        control.dropping = duplicate;
        if !duplicate {
            control.value = value;
            control.pressed_at = time_us;
        }
        !duplicate
    }

    /// Whether the press of `id` being held was dropped (a keyboard's
    /// automatic repeats of it are dropped too).
    #[must_use]
    pub fn is_dropping(&self, id: u64) -> bool {
        self.controls.iter().any(|c| c.id == id && c.dropping)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1000;

    #[test]
    fn two_pairs_within_40_ms_are_one_press() {
        let mut f = RepeatFilter::default();
        assert!(f.keeps_enabled(1, 1, 100 * MS));
        assert!(f.keeps_enabled(1, 0, 108 * MS));
        assert!(!f.keeps_enabled(1, 1, 120 * MS));
        assert!(f.is_dropping(1));
        assert!(!f.keeps_enabled(1, 0, 130 * MS));
        assert!(!f.is_dropping(1));
        // a third pair counts from the press kept
        assert!(!f.keeps_enabled(1, 1, 140 * MS));
        assert!(!f.keeps_enabled(1, 0, 141 * MS));
        assert!(f.keeps_enabled(1, 1, 141 * MS));
        assert!(f.keeps_enabled(1, 0, 150 * MS));
    }

    #[test]
    fn other_presses_are_kept() {
        let mut f = RepeatFilter::default();
        assert!(f.keeps_enabled(1, 1, 100 * MS));
        // another control at the same time
        assert!(f.keeps_enabled(2, 1, 100 * MS));
        assert!(f.keeps_enabled(1, 0, 105 * MS));
        // repeated by hand
        assert!(f.keeps_enabled(1, 1, 180 * MS));
        assert!(f.keeps_enabled(1, 0, 230 * MS));
        // a hat going from one side to the other
        assert!(f.keeps_enabled(3, -1, 300 * MS));
        assert!(f.keeps_enabled(3, 0, 305 * MS));
        assert!(f.keeps_enabled(3, 1, 310 * MS));
        // the clock set back
        assert!(f.keeps_enabled(1, 1, MS));
        assert!(f.keeps_enabled(1, 0, 2 * MS));
        // a release never pressed here
        assert!(f.keeps_enabled(9, 0, 3 * MS));
    }

    #[test]
    fn everything_passes_while_off() {
        let mut f = RepeatFilter::default();
        for t in 0..4 {
            assert!(f.keeps(1, 1, t));
            assert!(f.keeps(1, 0, t));
        }
        assert!(f.controls.is_empty());
    }
}
