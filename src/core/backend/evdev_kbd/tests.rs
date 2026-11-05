//! Characterization tests: what SDL 2.26's `SDL_EVDEV_kbd_keycode` types
//! with a French-like console keymap.

use std::cell::Cell;
use std::rc::Rc;

use super::*;

const KEY_2: u32 = 3;
const KEY_Q: u32 = 16;
const KEY_E: u32 = 18;
const KEY_LEFTBRACE: u32 = 26;
const KEY_ENTER: u32 = 28;
const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_LEFTALT: u32 = 56;
const KEY_SPACE: u32 = 57;
const KEY_CAPSLOCK: u32 = 58;
const KEY_NUMLOCK: u32 = 69;
const KEY_KP1: u32 = 79;
const KEY_RIGHTALT: u32 = 100;

/// `K_HOLE` (internal form).
const HOLE: u16 = 0xf200;

/// A console with tables 0 (plain), 1 (Shift), 2 (AltGr) and 4 (Ctrl),
/// counting its `KDGKBENT` calls.
pub(crate) struct FakeConsole {
    pub calls: Rc<Cell<u32>>,
}

/// The internal form of entry `key` of table `table` (`None`: no table).
fn internal(table: u8, key: u32) -> Option<u16> {
    if !matches!(table, 0 | 1 | 2 | 4) {
        return None;
    }
    // (plain, shift, altgr, ctrl)
    let pick = |v: [u16; 4]| {
        v[match table {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 3,
        }]
    };
    Some(match key {
        // KT_LETTER a / A, Ctrl-A
        KEY_Q => pick([0xfb61, 0xfb41, HOLE, 0x0001]),
        // é (Unicode) / KT_LATIN 2
        KEY_2 => pick([0x00e9, 0xf032, HOLE, HOLE]),
        // e / E / € / Ctrl-E
        KEY_E => pick([0xfb65, 0xfb45, 0x20ac, 0x0005]),
        // dead circumflex / dead diaeresis (KT_DEAD)
        KEY_LEFTBRACE => pick([0xf402, 0xf404, HOLE, HOLE]),
        KEY_ENTER => 0xf201,
        KEY_SPACE => 0xf020,
        KEY_LEFTSHIFT => 0xf700,
        KEY_RIGHTALT => 0xf701,
        KEY_LEFTCTRL => 0xf702,
        KEY_LEFTALT => 0xf703,
        KEY_CAPSLOCK => 0xf207,
        KEY_NUMLOCK => 0xf208,
        KEY_KP1 => 0xf301,
        _ => HOLE,
    })
}

impl Console for FakeConsole {
    fn entry(&mut self, table: u8, index: u8) -> Option<u16> {
        self.calls.set(self.calls.get() + 1);
        // the kernel reports `U(entry)`, and K_NOSUCHMAP at index 0 of a
        // missing table
        Some(match internal(table, u32::from(index)) {
            Some(v) => v ^ 0xf000,
            None if index == 0 => K_NOSUCHMAP,
            None => 0x0200,
        })
    }

    fn accents(&mut self) -> Option<Vec<[u8; 3]>> {
        Some(vec![[b'^', b'e', 0xea], [b'"', b'e', 0xeb]])
    }
}

/// A keyboard state on the fake French console, and its call counter.
pub(crate) fn french() -> (KbdState, Rc<Cell<u32>>) {
    let calls = Rc::new(Cell::new(0));
    let console = FakeConsole {
        calls: calls.clone(),
    };
    (KbdState::new(Box::new(console), 0, 0), calls)
}

/// Presses and releases `key`, returning the text of the press.
fn tap(kbd: &mut KbdState, key: u32) -> Option<String> {
    let text = kbd.keycode(key, 1).map(|t| t.as_str().to_owned());
    assert_eq!(kbd.keycode(key, 0), None);
    text
}

fn text(t: &str) -> Option<String> {
    Some(t.to_owned())
}

#[test]
fn letters_symbols_and_unicode_follow_the_layout() {
    let (mut kbd, calls) = french();
    assert_eq!(tap(&mut kbd, KEY_Q), text("a"));
    assert_eq!(tap(&mut kbd, KEY_2), text("é"));
    // a repeat types again; a hole types nothing
    assert_eq!(kbd.keycode(KEY_Q, 1), Some(InputText::from("a")));
    assert_eq!(kbd.keycode(KEY_Q, 2), Some(InputText::from("a")));
    assert_eq!(kbd.keycode(KEY_Q, 0), None);
    assert_eq!(tap(&mut kbd, 1), None);
    // only the plain table was read: one probe and 256 entries
    assert_eq!(calls.get(), 257);
}

#[test]
fn shift_altgr_and_caps_lock_pick_their_tables() {
    let (mut kbd, calls) = french();
    assert_eq!(kbd.keycode(KEY_LEFTSHIFT, 1), None);
    assert_eq!(tap(&mut kbd, KEY_Q), text("A"));
    assert_eq!(tap(&mut kbd, KEY_2), text("2"));
    assert_eq!(kbd.keycode(KEY_LEFTSHIFT, 0), None);
    assert_eq!(tap(&mut kbd, KEY_Q), text("a"));
    // the shift table read once
    assert_eq!(calls.get(), 2 * 257);

    assert_eq!(kbd.keycode(KEY_RIGHTALT, 1), None);
    assert_eq!(tap(&mut kbd, KEY_E), text("€"));
    assert_eq!(kbd.keycode(KEY_RIGHTALT, 0), None);

    // Caps Lock flips the shift state of letters only
    assert_eq!(tap(&mut kbd, KEY_CAPSLOCK), None);
    assert_eq!(tap(&mut kbd, KEY_Q), text("A"));
    assert_eq!(tap(&mut kbd, KEY_2), text("é"));
    kbd.keycode(KEY_LEFTSHIFT, 1);
    assert_eq!(tap(&mut kbd, KEY_Q), text("a"));
    kbd.keycode(KEY_LEFTSHIFT, 0);
    // a repeated Caps Lock does not toggle again
    kbd.keycode(KEY_CAPSLOCK, 1);
    kbd.keycode(KEY_CAPSLOCK, 2);
    kbd.keycode(KEY_CAPSLOCK, 0);
    assert_eq!(tap(&mut kbd, KEY_Q), text("a"));
}

#[test]
fn dead_keys_compose_with_the_console_accents() {
    let (mut kbd, _) = french();
    assert_eq!(tap(&mut kbd, KEY_LEFTBRACE), None);
    assert_eq!(tap(&mut kbd, KEY_E), text("ê"));
    kbd.keycode(KEY_LEFTSHIFT, 1);
    assert_eq!(tap(&mut kbd, KEY_LEFTBRACE), None);
    kbd.keycode(KEY_LEFTSHIFT, 0);
    assert_eq!(tap(&mut kbd, KEY_E), text("ë"));
    // a space types the accent itself, a letter without a combination
    // types both
    tap(&mut kbd, KEY_LEFTBRACE);
    assert_eq!(tap(&mut kbd, KEY_SPACE), text("^"));
    tap(&mut kbd, KEY_LEFTBRACE);
    assert_eq!(tap(&mut kbd, KEY_Q), text("^a"));
    // Enter flushes a pending accent
    tap(&mut kbd, KEY_LEFTBRACE);
    assert_eq!(tap(&mut kbd, KEY_ENTER), text("^"));
}

#[test]
fn keypad_types_with_num_lock_only() {
    let (mut kbd, _) = french();
    assert_eq!(tap(&mut kbd, KEY_KP1), None);
    tap(&mut kbd, KEY_NUMLOCK);
    assert_eq!(tap(&mut kbd, KEY_KP1), text("1"));
    // the console's LED state at start
    let (kbd2, _) = french();
    let mut kbd2 = KbdState {
        ledflagstate: K_NUMLOCK,
        ..kbd2
    };
    assert_eq!(tap(&mut kbd2, KEY_KP1), text("1"));
}

#[test]
fn control_and_missing_tables() {
    let (mut kbd, calls) = french();
    // Ctrl's table types a control character (the caller drops it, as
    // SDL_SendKeyboardText)
    kbd.keycode(KEY_LEFTCTRL, 1);
    assert_eq!(tap(&mut kbd, KEY_E), text("\u{5}"));
    kbd.keycode(KEY_LEFTCTRL, 0);
    // Alt's table does not exist: the state is reset (one probe)
    let before = calls.get();
    kbd.keycode(KEY_LEFTALT, 1);
    assert_eq!(tap(&mut kbd, KEY_Q), None);
    assert_eq!(calls.get(), before + 1);
    kbd.keycode(KEY_LEFTALT, 0);
    assert_eq!(tap(&mut kbd, KEY_Q), text("a"));
    // keys past the tables type nothing
    assert_eq!(kbd.keycode(300, 1), None);
}

#[test]
fn a_terminal_that_is_not_a_console_is_not_used() {
    // /dev/null is no virtual console: KDGKBMODE fails
    assert!(KbdState::open(Path::new("/dev/null")).is_none());
    assert!(KbdState::open(Path::new("/nonexistent/tty")).is_none());
}
