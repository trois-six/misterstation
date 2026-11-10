//! SDL2 keyboard model (not an ES file): `SDL_Keycode` / `SDL_Scancode`
//! values, `SDL_GetKeyName`, the Linux evdev `KEY_*` -> scancode -> keycode
//! translation SDL2 applies on the console (KMSDRM / fbdev) and US-layout
//! text generation for `SDL_TEXTINPUT`.
//!
//! Every table below is generated from the SDL 2.26.5 sources
//! (`include/SDL_keycode.h`, `include/SDL_scancode.h`,
//! `src/events/SDL_keyboard.c`, `src/events/scancodes_linux.h`) so that the
//! keycodes stored in `es_input.cfg` by EmulationStation stay valid. See
//! `docs/porting/backend-native.md`.
#![allow(non_upper_case_globals)]

/// `SDLK_SCANCODE_MASK`: keycodes of keys without a character are the
/// scancode with this bit set.
pub const SDLK_SCANCODE_MASK: i32 = 1 << 30;

/// `SDL_SCANCODE_TO_KEYCODE`.
#[cfg(test)]
pub const fn scancode_to_keycode(scancode: u16) -> i32 {
    scancode as i32 | SDLK_SCANCODE_MASK
}

/// All `SDL_Keymod` bits (`KMOD_*`); [`super::keymod`] holds the subset ES
/// uses.
pub mod kmod {
    pub const NONE: u16 = 0x0000;
    pub const LSHIFT: u16 = 0x0001;
    pub const RSHIFT: u16 = 0x0002;
    pub const LCTRL: u16 = 0x0040;
    pub const RCTRL: u16 = 0x0080;
    pub const LALT: u16 = 0x0100;
    pub const RALT: u16 = 0x0200;
    pub const LGUI: u16 = 0x0400;
    pub const RGUI: u16 = 0x0800;
    pub const NUM: u16 = 0x1000;
    pub const CAPS: u16 = 0x2000;
    pub const MODE: u16 = 0x4000;
    pub const SCROLL: u16 = 0x8000;
    pub const CTRL: u16 = LCTRL | RCTRL;
    pub const SHIFT: u16 = LSHIFT | RSHIFT;
    pub const ALT: u16 = LALT | RALT;
    pub const GUI: u16 = LGUI | RGUI;
}

/// `SDL_GetScancodeFromTable(SDL_SCANCODE_TABLE_LINUX, code)`: what
/// `SDL_EVDEV_translate_keycode` does with an evdev `KEY_*` code.
pub fn scancode_from_linux(code: u32) -> u16 {
    LINUX_SCANCODES
        .get(code as usize)
        .copied()
        .unwrap_or(scancode::UNKNOWN)
}

/// `SDL_GetDefaultKeyFromScancode`: the keycode of a scancode with SDL's
/// default (US) keymap, the one in effect on KMSDRM / fbdev.
#[cfg(test)]
pub fn default_keycode(scancode: u16) -> i32 {
    DEFAULT_KEYMAP
        .get(scancode as usize)
        .copied()
        .unwrap_or(SDLK_UNKNOWN)
}

/// Evdev `KEY_*` code -> `SDL_Keycode`, as `event.key.keysym.sym` is
/// computed by SDL2's evdev keyboard (`SDLK_UNKNOWN` if SDL ignores it).
#[cfg(test)]
pub fn keycode_from_linux(code: u32) -> i32 {
    default_keycode(scancode_from_linux(code))
}

/// `SDL_GetScancodeFromKey` with the default keymap.
#[cfg(test)]
pub fn scancode_from_keycode(keycode: i32) -> u16 {
    DEFAULT_KEYMAP
        .iter()
        .position(|&k| k == keycode)
        .map_or(scancode::UNKNOWN, |i| i as u16)
}

/// `SDL_GetScancodeName` (`""` for scancodes without a name).
pub fn get_scancode_name(scancode: u16) -> &'static str {
    SCANCODE_NAMES.get(scancode as usize).copied().unwrap_or("")
}

/// `SDL_GetKeyName`: exactly the string SDL2 returns, e.g. `"Return"`,
/// `"A"` for `SDLK_a`, `"Left Shift"`, `"Keypad 5"`, `""` for
/// `SDLK_UNKNOWN`.
pub fn get_key_name(key: i32) -> String {
    if key & SDLK_SCANCODE_MASK != 0 {
        return get_scancode_name((key & !SDLK_SCANCODE_MASK) as u16).to_owned();
    }
    match key {
        SDLK_RETURN => get_scancode_name(scancode::RETURN).to_owned(),
        SDLK_ESCAPE => get_scancode_name(scancode::ESCAPE).to_owned(),
        SDLK_BACKSPACE => get_scancode_name(scancode::BACKSPACE).to_owned(),
        SDLK_TAB => get_scancode_name(scancode::TAB).to_owned(),
        SDLK_SPACE => get_scancode_name(scancode::SPACE).to_owned(),
        SDLK_DELETE => get_scancode_name(scancode::DELETE).to_owned(),
        _ => {
            // Unaccented letter keys on latin keyboards are normally
            // labeled in upper case.
            let key = if (i32::from(b'a')..=i32::from(b'z')).contains(&key) {
                key - 32
            } else {
                key
            };
            let mut buf = [0u8; 4];
            let len = ucs4_to_utf8(key as u32, &mut buf);
            // SDL returns a C string: it stops at the first NUL.
            let end = buf[..len].iter().position(|&b| b == 0).unwrap_or(len);
            String::from_utf8_lossy(&buf[..end]).into_owned()
        }
    }
}

/// `SDL_UCS4ToUTF8`: SDL's encoder, which also encodes values that are not
/// Unicode scalar values (surrogates, values above U+10FFFF).
fn ucs4_to_utf8(ch: u32, dst: &mut [u8; 4]) -> usize {
    if ch <= 0x7F {
        dst[0] = ch as u8;
        1
    } else if ch <= 0x7FF {
        dst[0] = 0xC0 | ((ch >> 6) & 0x1F) as u8;
        dst[1] = 0x80 | (ch & 0x3F) as u8;
        2
    } else if ch <= 0xFFFF {
        dst[0] = 0xE0 | ((ch >> 12) & 0x0F) as u8;
        dst[1] = 0x80 | ((ch >> 6) & 0x3F) as u8;
        dst[2] = 0x80 | (ch & 0x3F) as u8;
        3
    } else {
        dst[0] = 0xF0 | ((ch >> 18) & 0x07) as u8;
        dst[1] = 0x80 | ((ch >> 12) & 0x3F) as u8;
        dst[2] = 0x80 | ((ch >> 6) & 0x3F) as u8;
        dst[3] = 0x80 | (ch & 0x3F) as u8;
        4
    }
}

/// Keyboard state of `SDL_SendKeyboardKey`: pressed scancodes and
/// `SDL_GetModState`, shared by all keyboards like SDL's global keyboard.
#[derive(Debug, Clone)]
pub struct KeyboardState {
    pressed: [bool; scancode::NUM_SCANCODES],
    modstate: u16,
}

impl Default for KeyboardState {
    fn default() -> Self {
        Self {
            pressed: [false; scancode::NUM_SCANCODES],
            modstate: kmod::NONE,
        }
    }
}

/// What [`KeyboardState::send_key`] reports, like the `SDL_KEYDOWN` /
/// `SDL_KEYUP` event SDL would post.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub down: bool,
    pub repeat: bool,
    pub keycode: i32,
    pub scancode: u16,
}

impl KeyboardState {
    /// `SDL_GetModState`.
    pub fn mod_state(&self) -> u16 {
        self.modstate
    }

    /// Port of `SDL_SendKeyboardKeyInternal` (hardware source, default
    /// keymap). Returns `None` when SDL drops the event (unknown scancode,
    /// release of a key that isn't down).
    pub fn send_key(&mut self, down: bool, scancode: u16) -> Option<KeyEvent> {
        let sc = scancode as usize;
        if scancode == scancode::UNKNOWN || sc >= scancode::NUM_SCANCODES {
            return None;
        }
        // Drop events that don't change state.
        let mut repeat = false;
        if down {
            if self.pressed[sc] {
                repeat = true;
            }
        } else if !self.pressed[sc] {
            return None;
        }
        self.pressed[sc] = down;
        let keycode = DEFAULT_KEYMAP[sc];

        // Update modifiers state if applicable.
        let modifier = match keycode {
            SDLK_LCTRL => kmod::LCTRL,
            SDLK_RCTRL => kmod::RCTRL,
            SDLK_LSHIFT => kmod::LSHIFT,
            SDLK_RSHIFT => kmod::RSHIFT,
            SDLK_LALT => kmod::LALT,
            SDLK_RALT => kmod::RALT,
            SDLK_LGUI => kmod::LGUI,
            SDLK_RGUI => kmod::RGUI,
            SDLK_MODE => kmod::MODE,
            _ => kmod::NONE,
        };
        if down {
            match keycode {
                SDLK_NUMLOCKCLEAR => self.modstate ^= kmod::NUM,
                SDLK_CAPSLOCK => self.modstate ^= kmod::CAPS,
                SDLK_SCROLLLOCK => self.modstate ^= kmod::SCROLL,
                _ => self.modstate |= modifier,
            }
        } else {
            self.modstate &= !modifier;
        }
        Some(KeyEvent {
            down,
            repeat,
            keycode,
            scancode,
        })
    }

    /// `SDL_ResetKeyboard`: releases every pressed key.
    #[cfg(test)]
    pub fn reset(&mut self) -> Vec<KeyEvent> {
        let mut released = Vec::new();
        for sc in 0..scancode::NUM_SCANCODES as u16 {
            if self.pressed[sc as usize] {
                released.extend(self.send_key(false, sc));
            }
        }
        released
    }
}

/// The character a key press types with the US layout of the Linux
/// console (the kernel default keymap SDL's evdev keyboard reads), or
/// `None` when SDL would send no `SDL_TEXTINPUT` (control characters,
/// Ctrl / Alt combinations, keypad without Num Lock).
pub fn us_text(code: u16, modstate: u16) -> Option<char> {
    use self::scancode as sc;
    if modstate & (kmod::CTRL | kmod::ALT) != 0 {
        return None;
    }
    let shift = modstate & kmod::SHIFT != 0;
    let caps = modstate & kmod::CAPS != 0;
    let pick = |plain: u8, shifted: u8| char::from(if shift { shifted } else { plain });
    Some(match code {
        sc::A..=sc::Z => {
            let c = b'a' + (code - sc::A) as u8;
            // KT_LETTER: Caps Lock flips the shift state.
            char::from(if shift != caps {
                c.to_ascii_uppercase()
            } else {
                c
            })
        }
        sc::_1..=sc::_0 => {
            let i = (code - sc::_1) as usize;
            pick(b"1234567890"[i], b"!@#$%^&*()"[i])
        }
        sc::SPACE => ' ',
        sc::MINUS => pick(b'-', b'_'),
        sc::EQUALS => pick(b'=', b'+'),
        sc::LEFTBRACKET => pick(b'[', b'{'),
        sc::RIGHTBRACKET => pick(b']', b'}'),
        sc::BACKSLASH => pick(b'\\', b'|'),
        sc::SEMICOLON => pick(b';', b':'),
        sc::APOSTROPHE => pick(b'\'', b'"'),
        sc::GRAVE => pick(b'`', b'~'),
        sc::COMMA => pick(b',', b'<'),
        sc::PERIOD => pick(b'.', b'>'),
        sc::SLASH => pick(b'/', b'?'),
        sc::NONUSBACKSLASH => pick(b'<', b'>'),
        // KT_PAD keys only type with Num Lock on; KP Enter types '\r',
        // which SDL drops as unprintable.
        sc::KP_DIVIDE..=sc::KP_PERIOD if modstate & kmod::NUM != 0 => match code {
            sc::KP_DIVIDE => '/',
            sc::KP_MULTIPLY => '*',
            sc::KP_MINUS => '-',
            sc::KP_PLUS => '+',
            sc::KP_1..=sc::KP_9 => char::from(b'1' + (code - sc::KP_1) as u8),
            sc::KP_0 => '0',
            sc::KP_PERIOD => '.',
            _ => return None,
        },
        _ => return None,
    })
}

// ---- Tables generated from the SDL 2.26.5 sources. ----

/// `SDL_Scancode` values (`SDL_scancode.h`); `SDL_SCANCODE_1` is `_1`.
///
/// A complete mirror of SDL's header: most values have no user, and are
/// kept so that the table stays checkable against SDL's.
#[allow(dead_code)]
pub mod scancode {
    pub const UNKNOWN: u16 = 0;
    pub const A: u16 = 4;
    pub const B: u16 = 5;
    pub const C: u16 = 6;
    pub const D: u16 = 7;
    pub const E: u16 = 8;
    pub const F: u16 = 9;
    pub const G: u16 = 10;
    pub const H: u16 = 11;
    pub const I: u16 = 12;
    pub const J: u16 = 13;
    pub const K: u16 = 14;
    pub const L: u16 = 15;
    pub const M: u16 = 16;
    pub const N: u16 = 17;
    pub const O: u16 = 18;
    pub const P: u16 = 19;
    pub const Q: u16 = 20;
    pub const R: u16 = 21;
    pub const S: u16 = 22;
    pub const T: u16 = 23;
    pub const U: u16 = 24;
    pub const V: u16 = 25;
    pub const W: u16 = 26;
    pub const X: u16 = 27;
    pub const Y: u16 = 28;
    pub const Z: u16 = 29;
    pub const _1: u16 = 30;
    pub const _2: u16 = 31;
    pub const _3: u16 = 32;
    pub const _4: u16 = 33;
    pub const _5: u16 = 34;
    pub const _6: u16 = 35;
    pub const _7: u16 = 36;
    pub const _8: u16 = 37;
    pub const _9: u16 = 38;
    pub const _0: u16 = 39;
    pub const RETURN: u16 = 40;
    pub const ESCAPE: u16 = 41;
    pub const BACKSPACE: u16 = 42;
    pub const TAB: u16 = 43;
    pub const SPACE: u16 = 44;
    pub const MINUS: u16 = 45;
    pub const EQUALS: u16 = 46;
    pub const LEFTBRACKET: u16 = 47;
    pub const RIGHTBRACKET: u16 = 48;
    pub const BACKSLASH: u16 = 49;
    pub const NONUSHASH: u16 = 50;
    pub const SEMICOLON: u16 = 51;
    pub const APOSTROPHE: u16 = 52;
    pub const GRAVE: u16 = 53;
    pub const COMMA: u16 = 54;
    pub const PERIOD: u16 = 55;
    pub const SLASH: u16 = 56;
    pub const CAPSLOCK: u16 = 57;
    pub const F1: u16 = 58;
    pub const F2: u16 = 59;
    pub const F3: u16 = 60;
    pub const F4: u16 = 61;
    pub const F5: u16 = 62;
    pub const F6: u16 = 63;
    pub const F7: u16 = 64;
    pub const F8: u16 = 65;
    pub const F9: u16 = 66;
    pub const F10: u16 = 67;
    pub const F11: u16 = 68;
    pub const F12: u16 = 69;
    pub const PRINTSCREEN: u16 = 70;
    pub const SCROLLLOCK: u16 = 71;
    pub const PAUSE: u16 = 72;
    pub const INSERT: u16 = 73;
    pub const HOME: u16 = 74;
    pub const PAGEUP: u16 = 75;
    pub const DELETE: u16 = 76;
    pub const END: u16 = 77;
    pub const PAGEDOWN: u16 = 78;
    pub const RIGHT: u16 = 79;
    pub const LEFT: u16 = 80;
    pub const DOWN: u16 = 81;
    pub const UP: u16 = 82;
    pub const NUMLOCKCLEAR: u16 = 83;
    pub const KP_DIVIDE: u16 = 84;
    pub const KP_MULTIPLY: u16 = 85;
    pub const KP_MINUS: u16 = 86;
    pub const KP_PLUS: u16 = 87;
    pub const KP_ENTER: u16 = 88;
    pub const KP_1: u16 = 89;
    pub const KP_2: u16 = 90;
    pub const KP_3: u16 = 91;
    pub const KP_4: u16 = 92;
    pub const KP_5: u16 = 93;
    pub const KP_6: u16 = 94;
    pub const KP_7: u16 = 95;
    pub const KP_8: u16 = 96;
    pub const KP_9: u16 = 97;
    pub const KP_0: u16 = 98;
    pub const KP_PERIOD: u16 = 99;
    pub const NONUSBACKSLASH: u16 = 100;
    pub const APPLICATION: u16 = 101;
    pub const POWER: u16 = 102;
    pub const KP_EQUALS: u16 = 103;
    pub const F13: u16 = 104;
    pub const F14: u16 = 105;
    pub const F15: u16 = 106;
    pub const F16: u16 = 107;
    pub const F17: u16 = 108;
    pub const F18: u16 = 109;
    pub const F19: u16 = 110;
    pub const F20: u16 = 111;
    pub const F21: u16 = 112;
    pub const F22: u16 = 113;
    pub const F23: u16 = 114;
    pub const F24: u16 = 115;
    pub const EXECUTE: u16 = 116;
    pub const HELP: u16 = 117;
    pub const MENU: u16 = 118;
    pub const SELECT: u16 = 119;
    pub const STOP: u16 = 120;
    pub const AGAIN: u16 = 121;
    pub const UNDO: u16 = 122;
    pub const CUT: u16 = 123;
    pub const COPY: u16 = 124;
    pub const PASTE: u16 = 125;
    pub const FIND: u16 = 126;
    pub const MUTE: u16 = 127;
    pub const VOLUMEUP: u16 = 128;
    pub const VOLUMEDOWN: u16 = 129;
    pub const KP_COMMA: u16 = 133;
    pub const KP_EQUALSAS400: u16 = 134;
    pub const INTERNATIONAL1: u16 = 135;
    pub const INTERNATIONAL2: u16 = 136;
    pub const INTERNATIONAL3: u16 = 137;
    pub const INTERNATIONAL4: u16 = 138;
    pub const INTERNATIONAL5: u16 = 139;
    pub const INTERNATIONAL6: u16 = 140;
    pub const INTERNATIONAL7: u16 = 141;
    pub const INTERNATIONAL8: u16 = 142;
    pub const INTERNATIONAL9: u16 = 143;
    pub const LANG1: u16 = 144;
    pub const LANG2: u16 = 145;
    pub const LANG3: u16 = 146;
    pub const LANG4: u16 = 147;
    pub const LANG5: u16 = 148;
    pub const LANG6: u16 = 149;
    pub const LANG7: u16 = 150;
    pub const LANG8: u16 = 151;
    pub const LANG9: u16 = 152;
    pub const ALTERASE: u16 = 153;
    pub const SYSREQ: u16 = 154;
    pub const CANCEL: u16 = 155;
    pub const CLEAR: u16 = 156;
    pub const PRIOR: u16 = 157;
    pub const RETURN2: u16 = 158;
    pub const SEPARATOR: u16 = 159;
    pub const OUT: u16 = 160;
    pub const OPER: u16 = 161;
    pub const CLEARAGAIN: u16 = 162;
    pub const CRSEL: u16 = 163;
    pub const EXSEL: u16 = 164;
    pub const KP_00: u16 = 176;
    pub const KP_000: u16 = 177;
    pub const THOUSANDSSEPARATOR: u16 = 178;
    pub const DECIMALSEPARATOR: u16 = 179;
    pub const CURRENCYUNIT: u16 = 180;
    pub const CURRENCYSUBUNIT: u16 = 181;
    pub const KP_LEFTPAREN: u16 = 182;
    pub const KP_RIGHTPAREN: u16 = 183;
    pub const KP_LEFTBRACE: u16 = 184;
    pub const KP_RIGHTBRACE: u16 = 185;
    pub const KP_TAB: u16 = 186;
    pub const KP_BACKSPACE: u16 = 187;
    pub const KP_A: u16 = 188;
    pub const KP_B: u16 = 189;
    pub const KP_C: u16 = 190;
    pub const KP_D: u16 = 191;
    pub const KP_E: u16 = 192;
    pub const KP_F: u16 = 193;
    pub const KP_XOR: u16 = 194;
    pub const KP_POWER: u16 = 195;
    pub const KP_PERCENT: u16 = 196;
    pub const KP_LESS: u16 = 197;
    pub const KP_GREATER: u16 = 198;
    pub const KP_AMPERSAND: u16 = 199;
    pub const KP_DBLAMPERSAND: u16 = 200;
    pub const KP_VERTICALBAR: u16 = 201;
    pub const KP_DBLVERTICALBAR: u16 = 202;
    pub const KP_COLON: u16 = 203;
    pub const KP_HASH: u16 = 204;
    pub const KP_SPACE: u16 = 205;
    pub const KP_AT: u16 = 206;
    pub const KP_EXCLAM: u16 = 207;
    pub const KP_MEMSTORE: u16 = 208;
    pub const KP_MEMRECALL: u16 = 209;
    pub const KP_MEMCLEAR: u16 = 210;
    pub const KP_MEMADD: u16 = 211;
    pub const KP_MEMSUBTRACT: u16 = 212;
    pub const KP_MEMMULTIPLY: u16 = 213;
    pub const KP_MEMDIVIDE: u16 = 214;
    pub const KP_PLUSMINUS: u16 = 215;
    pub const KP_CLEAR: u16 = 216;
    pub const KP_CLEARENTRY: u16 = 217;
    pub const KP_BINARY: u16 = 218;
    pub const KP_OCTAL: u16 = 219;
    pub const KP_DECIMAL: u16 = 220;
    pub const KP_HEXADECIMAL: u16 = 221;
    pub const LCTRL: u16 = 224;
    pub const LSHIFT: u16 = 225;
    pub const LALT: u16 = 226;
    pub const LGUI: u16 = 227;
    pub const RCTRL: u16 = 228;
    pub const RSHIFT: u16 = 229;
    pub const RALT: u16 = 230;
    pub const RGUI: u16 = 231;
    pub const MODE: u16 = 257;
    pub const AUDIONEXT: u16 = 258;
    pub const AUDIOPREV: u16 = 259;
    pub const AUDIOSTOP: u16 = 260;
    pub const AUDIOPLAY: u16 = 261;
    pub const AUDIOMUTE: u16 = 262;
    pub const MEDIASELECT: u16 = 263;
    pub const WWW: u16 = 264;
    pub const MAIL: u16 = 265;
    pub const CALCULATOR: u16 = 266;
    pub const COMPUTER: u16 = 267;
    pub const AC_SEARCH: u16 = 268;
    pub const AC_HOME: u16 = 269;
    pub const AC_BACK: u16 = 270;
    pub const AC_FORWARD: u16 = 271;
    pub const AC_STOP: u16 = 272;
    pub const AC_REFRESH: u16 = 273;
    pub const AC_BOOKMARKS: u16 = 274;
    pub const BRIGHTNESSDOWN: u16 = 275;
    pub const BRIGHTNESSUP: u16 = 276;
    pub const DISPLAYSWITCH: u16 = 277;
    pub const KBDILLUMTOGGLE: u16 = 278;
    pub const KBDILLUMDOWN: u16 = 279;
    pub const KBDILLUMUP: u16 = 280;
    pub const EJECT: u16 = 281;
    pub const SLEEP: u16 = 282;
    pub const APP1: u16 = 283;
    pub const APP2: u16 = 284;
    pub const AUDIOREWIND: u16 = 285;
    pub const AUDIOFASTFORWARD: u16 = 286;
    pub const SOFTLEFT: u16 = 287;
    pub const SOFTRIGHT: u16 = 288;
    pub const CALL: u16 = 289;
    pub const ENDCALL: u16 = 290;
    /// `SDL_NUM_SCANCODES`.
    pub const NUM_SCANCODES: usize = 512;
}

pub const SDLK_UNKNOWN: i32 = 0;
pub const SDLK_RETURN: i32 = 13;
pub const SDLK_ESCAPE: i32 = 27;
pub const SDLK_BACKSPACE: i32 = 8;
pub const SDLK_TAB: i32 = 9;
pub const SDLK_SPACE: i32 = 32;
pub const SDLK_EXCLAIM: i32 = 33;
pub const SDLK_QUOTEDBL: i32 = 34;
pub const SDLK_HASH: i32 = 35;
pub const SDLK_PERCENT: i32 = 37;
pub const SDLK_DOLLAR: i32 = 36;
pub const SDLK_AMPERSAND: i32 = 38;
pub const SDLK_QUOTE: i32 = 39;
pub const SDLK_LEFTPAREN: i32 = 40;
pub const SDLK_RIGHTPAREN: i32 = 41;
pub const SDLK_ASTERISK: i32 = 42;
pub const SDLK_PLUS: i32 = 43;
pub const SDLK_COMMA: i32 = 44;
pub const SDLK_MINUS: i32 = 45;
pub const SDLK_PERIOD: i32 = 46;
pub const SDLK_SLASH: i32 = 47;
pub const SDLK_0: i32 = 48;
pub const SDLK_1: i32 = 49;
pub const SDLK_2: i32 = 50;
pub const SDLK_3: i32 = 51;
pub const SDLK_4: i32 = 52;
pub const SDLK_5: i32 = 53;
pub const SDLK_6: i32 = 54;
pub const SDLK_7: i32 = 55;
pub const SDLK_8: i32 = 56;
pub const SDLK_9: i32 = 57;
pub const SDLK_COLON: i32 = 58;
pub const SDLK_SEMICOLON: i32 = 59;
pub const SDLK_LESS: i32 = 60;
pub const SDLK_EQUALS: i32 = 61;
pub const SDLK_GREATER: i32 = 62;
pub const SDLK_QUESTION: i32 = 63;
pub const SDLK_AT: i32 = 64;
pub const SDLK_LEFTBRACKET: i32 = 91;
pub const SDLK_BACKSLASH: i32 = 92;
pub const SDLK_RIGHTBRACKET: i32 = 93;
pub const SDLK_CARET: i32 = 94;
pub const SDLK_UNDERSCORE: i32 = 95;
pub const SDLK_BACKQUOTE: i32 = 96;
pub const SDLK_a: i32 = 97;
pub const SDLK_b: i32 = 98;
pub const SDLK_c: i32 = 99;
pub const SDLK_d: i32 = 100;
pub const SDLK_e: i32 = 101;
pub const SDLK_f: i32 = 102;
pub const SDLK_g: i32 = 103;
pub const SDLK_h: i32 = 104;
pub const SDLK_i: i32 = 105;
pub const SDLK_j: i32 = 106;
pub const SDLK_k: i32 = 107;
pub const SDLK_l: i32 = 108;
pub const SDLK_m: i32 = 109;
pub const SDLK_n: i32 = 110;
pub const SDLK_o: i32 = 111;
pub const SDLK_p: i32 = 112;
pub const SDLK_q: i32 = 113;
pub const SDLK_r: i32 = 114;
pub const SDLK_s: i32 = 115;
pub const SDLK_t: i32 = 116;
pub const SDLK_u: i32 = 117;
pub const SDLK_v: i32 = 118;
pub const SDLK_w: i32 = 119;
pub const SDLK_x: i32 = 120;
pub const SDLK_y: i32 = 121;
pub const SDLK_z: i32 = 122;
pub const SDLK_CAPSLOCK: i32 = 0x40000039;
pub const SDLK_F1: i32 = 0x4000003a;
pub const SDLK_F2: i32 = 0x4000003b;
pub const SDLK_F3: i32 = 0x4000003c;
pub const SDLK_F4: i32 = 0x4000003d;
pub const SDLK_F5: i32 = 0x4000003e;
pub const SDLK_F6: i32 = 0x4000003f;
pub const SDLK_F7: i32 = 0x40000040;
pub const SDLK_F8: i32 = 0x40000041;
pub const SDLK_F9: i32 = 0x40000042;
pub const SDLK_F10: i32 = 0x40000043;
pub const SDLK_F11: i32 = 0x40000044;
pub const SDLK_F12: i32 = 0x40000045;
pub const SDLK_PRINTSCREEN: i32 = 0x40000046;
pub const SDLK_SCROLLLOCK: i32 = 0x40000047;
pub const SDLK_PAUSE: i32 = 0x40000048;
pub const SDLK_INSERT: i32 = 0x40000049;
pub const SDLK_HOME: i32 = 0x4000004a;
pub const SDLK_PAGEUP: i32 = 0x4000004b;
pub const SDLK_DELETE: i32 = 127;
pub const SDLK_END: i32 = 0x4000004d;
pub const SDLK_PAGEDOWN: i32 = 0x4000004e;
pub const SDLK_RIGHT: i32 = 0x4000004f;
pub const SDLK_LEFT: i32 = 0x40000050;
pub const SDLK_DOWN: i32 = 0x40000051;
pub const SDLK_UP: i32 = 0x40000052;
pub const SDLK_NUMLOCKCLEAR: i32 = 0x40000053;
pub const SDLK_KP_DIVIDE: i32 = 0x40000054;
pub const SDLK_KP_MULTIPLY: i32 = 0x40000055;
pub const SDLK_KP_MINUS: i32 = 0x40000056;
pub const SDLK_KP_PLUS: i32 = 0x40000057;
pub const SDLK_KP_ENTER: i32 = 0x40000058;
pub const SDLK_KP_1: i32 = 0x40000059;
pub const SDLK_KP_2: i32 = 0x4000005a;
pub const SDLK_KP_3: i32 = 0x4000005b;
pub const SDLK_KP_4: i32 = 0x4000005c;
pub const SDLK_KP_5: i32 = 0x4000005d;
pub const SDLK_KP_6: i32 = 0x4000005e;
pub const SDLK_KP_7: i32 = 0x4000005f;
pub const SDLK_KP_8: i32 = 0x40000060;
pub const SDLK_KP_9: i32 = 0x40000061;
pub const SDLK_KP_0: i32 = 0x40000062;
pub const SDLK_KP_PERIOD: i32 = 0x40000063;
pub const SDLK_APPLICATION: i32 = 0x40000065;
pub const SDLK_POWER: i32 = 0x40000066;
pub const SDLK_KP_EQUALS: i32 = 0x40000067;
pub const SDLK_F13: i32 = 0x40000068;
pub const SDLK_F14: i32 = 0x40000069;
pub const SDLK_F15: i32 = 0x4000006a;
pub const SDLK_F16: i32 = 0x4000006b;
pub const SDLK_F17: i32 = 0x4000006c;
pub const SDLK_F18: i32 = 0x4000006d;
pub const SDLK_F19: i32 = 0x4000006e;
pub const SDLK_F20: i32 = 0x4000006f;
pub const SDLK_F21: i32 = 0x40000070;
pub const SDLK_F22: i32 = 0x40000071;
pub const SDLK_F23: i32 = 0x40000072;
pub const SDLK_F24: i32 = 0x40000073;
pub const SDLK_EXECUTE: i32 = 0x40000074;
pub const SDLK_HELP: i32 = 0x40000075;
pub const SDLK_MENU: i32 = 0x40000076;
pub const SDLK_SELECT: i32 = 0x40000077;
pub const SDLK_STOP: i32 = 0x40000078;
pub const SDLK_AGAIN: i32 = 0x40000079;
pub const SDLK_UNDO: i32 = 0x4000007a;
pub const SDLK_CUT: i32 = 0x4000007b;
pub const SDLK_COPY: i32 = 0x4000007c;
pub const SDLK_PASTE: i32 = 0x4000007d;
pub const SDLK_FIND: i32 = 0x4000007e;
pub const SDLK_MUTE: i32 = 0x4000007f;
pub const SDLK_VOLUMEUP: i32 = 0x40000080;
pub const SDLK_VOLUMEDOWN: i32 = 0x40000081;
pub const SDLK_KP_COMMA: i32 = 0x40000085;
pub const SDLK_KP_EQUALSAS400: i32 = 0x40000086;
pub const SDLK_ALTERASE: i32 = 0x40000099;
pub const SDLK_SYSREQ: i32 = 0x4000009a;
pub const SDLK_CANCEL: i32 = 0x4000009b;
pub const SDLK_CLEAR: i32 = 0x4000009c;
pub const SDLK_PRIOR: i32 = 0x4000009d;
pub const SDLK_RETURN2: i32 = 0x4000009e;
pub const SDLK_SEPARATOR: i32 = 0x4000009f;
pub const SDLK_OUT: i32 = 0x400000a0;
pub const SDLK_OPER: i32 = 0x400000a1;
pub const SDLK_CLEARAGAIN: i32 = 0x400000a2;
pub const SDLK_CRSEL: i32 = 0x400000a3;
pub const SDLK_EXSEL: i32 = 0x400000a4;
pub const SDLK_KP_00: i32 = 0x400000b0;
pub const SDLK_KP_000: i32 = 0x400000b1;
pub const SDLK_THOUSANDSSEPARATOR: i32 = 0x400000b2;
pub const SDLK_DECIMALSEPARATOR: i32 = 0x400000b3;
pub const SDLK_CURRENCYUNIT: i32 = 0x400000b4;
pub const SDLK_CURRENCYSUBUNIT: i32 = 0x400000b5;
pub const SDLK_KP_LEFTPAREN: i32 = 0x400000b6;
pub const SDLK_KP_RIGHTPAREN: i32 = 0x400000b7;
pub const SDLK_KP_LEFTBRACE: i32 = 0x400000b8;
pub const SDLK_KP_RIGHTBRACE: i32 = 0x400000b9;
pub const SDLK_KP_TAB: i32 = 0x400000ba;
pub const SDLK_KP_BACKSPACE: i32 = 0x400000bb;
pub const SDLK_KP_A: i32 = 0x400000bc;
pub const SDLK_KP_B: i32 = 0x400000bd;
pub const SDLK_KP_C: i32 = 0x400000be;
pub const SDLK_KP_D: i32 = 0x400000bf;
pub const SDLK_KP_E: i32 = 0x400000c0;
pub const SDLK_KP_F: i32 = 0x400000c1;
pub const SDLK_KP_XOR: i32 = 0x400000c2;
pub const SDLK_KP_POWER: i32 = 0x400000c3;
pub const SDLK_KP_PERCENT: i32 = 0x400000c4;
pub const SDLK_KP_LESS: i32 = 0x400000c5;
pub const SDLK_KP_GREATER: i32 = 0x400000c6;
pub const SDLK_KP_AMPERSAND: i32 = 0x400000c7;
pub const SDLK_KP_DBLAMPERSAND: i32 = 0x400000c8;
pub const SDLK_KP_VERTICALBAR: i32 = 0x400000c9;
pub const SDLK_KP_DBLVERTICALBAR: i32 = 0x400000ca;
pub const SDLK_KP_COLON: i32 = 0x400000cb;
pub const SDLK_KP_HASH: i32 = 0x400000cc;
pub const SDLK_KP_SPACE: i32 = 0x400000cd;
pub const SDLK_KP_AT: i32 = 0x400000ce;
pub const SDLK_KP_EXCLAM: i32 = 0x400000cf;
pub const SDLK_KP_MEMSTORE: i32 = 0x400000d0;
pub const SDLK_KP_MEMRECALL: i32 = 0x400000d1;
pub const SDLK_KP_MEMCLEAR: i32 = 0x400000d2;
pub const SDLK_KP_MEMADD: i32 = 0x400000d3;
pub const SDLK_KP_MEMSUBTRACT: i32 = 0x400000d4;
pub const SDLK_KP_MEMMULTIPLY: i32 = 0x400000d5;
pub const SDLK_KP_MEMDIVIDE: i32 = 0x400000d6;
pub const SDLK_KP_PLUSMINUS: i32 = 0x400000d7;
pub const SDLK_KP_CLEAR: i32 = 0x400000d8;
pub const SDLK_KP_CLEARENTRY: i32 = 0x400000d9;
pub const SDLK_KP_BINARY: i32 = 0x400000da;
pub const SDLK_KP_OCTAL: i32 = 0x400000db;
pub const SDLK_KP_DECIMAL: i32 = 0x400000dc;
pub const SDLK_KP_HEXADECIMAL: i32 = 0x400000dd;
pub const SDLK_LCTRL: i32 = 0x400000e0;
pub const SDLK_LSHIFT: i32 = 0x400000e1;
pub const SDLK_LALT: i32 = 0x400000e2;
pub const SDLK_LGUI: i32 = 0x400000e3;
pub const SDLK_RCTRL: i32 = 0x400000e4;
pub const SDLK_RSHIFT: i32 = 0x400000e5;
pub const SDLK_RALT: i32 = 0x400000e6;
pub const SDLK_RGUI: i32 = 0x400000e7;
pub const SDLK_MODE: i32 = 0x40000101;
pub const SDLK_AUDIONEXT: i32 = 0x40000102;
pub const SDLK_AUDIOPREV: i32 = 0x40000103;
pub const SDLK_AUDIOSTOP: i32 = 0x40000104;
pub const SDLK_AUDIOPLAY: i32 = 0x40000105;
pub const SDLK_AUDIOMUTE: i32 = 0x40000106;
pub const SDLK_MEDIASELECT: i32 = 0x40000107;
pub const SDLK_WWW: i32 = 0x40000108;
pub const SDLK_MAIL: i32 = 0x40000109;
pub const SDLK_CALCULATOR: i32 = 0x4000010a;
pub const SDLK_COMPUTER: i32 = 0x4000010b;
pub const SDLK_AC_SEARCH: i32 = 0x4000010c;
pub const SDLK_AC_HOME: i32 = 0x4000010d;
pub const SDLK_AC_BACK: i32 = 0x4000010e;
pub const SDLK_AC_FORWARD: i32 = 0x4000010f;
pub const SDLK_AC_STOP: i32 = 0x40000110;
pub const SDLK_AC_REFRESH: i32 = 0x40000111;
pub const SDLK_AC_BOOKMARKS: i32 = 0x40000112;
pub const SDLK_BRIGHTNESSDOWN: i32 = 0x40000113;
pub const SDLK_BRIGHTNESSUP: i32 = 0x40000114;
pub const SDLK_DISPLAYSWITCH: i32 = 0x40000115;
pub const SDLK_KBDILLUMTOGGLE: i32 = 0x40000116;
pub const SDLK_KBDILLUMDOWN: i32 = 0x40000117;
pub const SDLK_KBDILLUMUP: i32 = 0x40000118;
pub const SDLK_EJECT: i32 = 0x40000119;
pub const SDLK_SLEEP: i32 = 0x4000011a;
pub const SDLK_APP1: i32 = 0x4000011b;
pub const SDLK_APP2: i32 = 0x4000011c;
pub const SDLK_AUDIOREWIND: i32 = 0x4000011d;
pub const SDLK_AUDIOFASTFORWARD: i32 = 0x4000011e;
pub const SDLK_SOFTLEFT: i32 = 0x4000011f;
pub const SDLK_SOFTRIGHT: i32 = 0x40000120;
pub const SDLK_CALL: i32 = 0x40000121;
pub const SDLK_ENDCALL: i32 = 0x40000122;

/// `SDL_default_keymap`: scancode -> keycode (US layout).
static DEFAULT_KEYMAP: [i32; scancode::NUM_SCANCODES] = [
    SDLK_UNKNOWN,            // 0
    SDLK_UNKNOWN,            // 1
    SDLK_UNKNOWN,            // 2
    SDLK_UNKNOWN,            // 3
    SDLK_a,                  // 4
    SDLK_b,                  // 5
    SDLK_c,                  // 6
    SDLK_d,                  // 7
    SDLK_e,                  // 8
    SDLK_f,                  // 9
    SDLK_g,                  // 10
    SDLK_h,                  // 11
    SDLK_i,                  // 12
    SDLK_j,                  // 13
    SDLK_k,                  // 14
    SDLK_l,                  // 15
    SDLK_m,                  // 16
    SDLK_n,                  // 17
    SDLK_o,                  // 18
    SDLK_p,                  // 19
    SDLK_q,                  // 20
    SDLK_r,                  // 21
    SDLK_s,                  // 22
    SDLK_t,                  // 23
    SDLK_u,                  // 24
    SDLK_v,                  // 25
    SDLK_w,                  // 26
    SDLK_x,                  // 27
    SDLK_y,                  // 28
    SDLK_z,                  // 29
    SDLK_1,                  // 30
    SDLK_2,                  // 31
    SDLK_3,                  // 32
    SDLK_4,                  // 33
    SDLK_5,                  // 34
    SDLK_6,                  // 35
    SDLK_7,                  // 36
    SDLK_8,                  // 37
    SDLK_9,                  // 38
    SDLK_0,                  // 39
    SDLK_RETURN,             // 40
    SDLK_ESCAPE,             // 41
    SDLK_BACKSPACE,          // 42
    SDLK_TAB,                // 43
    SDLK_SPACE,              // 44
    SDLK_MINUS,              // 45
    SDLK_EQUALS,             // 46
    SDLK_LEFTBRACKET,        // 47
    SDLK_RIGHTBRACKET,       // 48
    SDLK_BACKSLASH,          // 49
    SDLK_HASH,               // 50
    SDLK_SEMICOLON,          // 51
    SDLK_QUOTE,              // 52
    SDLK_BACKQUOTE,          // 53
    SDLK_COMMA,              // 54
    SDLK_PERIOD,             // 55
    SDLK_SLASH,              // 56
    SDLK_CAPSLOCK,           // 57
    SDLK_F1,                 // 58
    SDLK_F2,                 // 59
    SDLK_F3,                 // 60
    SDLK_F4,                 // 61
    SDLK_F5,                 // 62
    SDLK_F6,                 // 63
    SDLK_F7,                 // 64
    SDLK_F8,                 // 65
    SDLK_F9,                 // 66
    SDLK_F10,                // 67
    SDLK_F11,                // 68
    SDLK_F12,                // 69
    SDLK_PRINTSCREEN,        // 70
    SDLK_SCROLLLOCK,         // 71
    SDLK_PAUSE,              // 72
    SDLK_INSERT,             // 73
    SDLK_HOME,               // 74
    SDLK_PAGEUP,             // 75
    SDLK_DELETE,             // 76
    SDLK_END,                // 77
    SDLK_PAGEDOWN,           // 78
    SDLK_RIGHT,              // 79
    SDLK_LEFT,               // 80
    SDLK_DOWN,               // 81
    SDLK_UP,                 // 82
    SDLK_NUMLOCKCLEAR,       // 83
    SDLK_KP_DIVIDE,          // 84
    SDLK_KP_MULTIPLY,        // 85
    SDLK_KP_MINUS,           // 86
    SDLK_KP_PLUS,            // 87
    SDLK_KP_ENTER,           // 88
    SDLK_KP_1,               // 89
    SDLK_KP_2,               // 90
    SDLK_KP_3,               // 91
    SDLK_KP_4,               // 92
    SDLK_KP_5,               // 93
    SDLK_KP_6,               // 94
    SDLK_KP_7,               // 95
    SDLK_KP_8,               // 96
    SDLK_KP_9,               // 97
    SDLK_KP_0,               // 98
    SDLK_KP_PERIOD,          // 99
    SDLK_UNKNOWN,            // 100
    SDLK_APPLICATION,        // 101
    SDLK_POWER,              // 102
    SDLK_KP_EQUALS,          // 103
    SDLK_F13,                // 104
    SDLK_F14,                // 105
    SDLK_F15,                // 106
    SDLK_F16,                // 107
    SDLK_F17,                // 108
    SDLK_F18,                // 109
    SDLK_F19,                // 110
    SDLK_F20,                // 111
    SDLK_F21,                // 112
    SDLK_F22,                // 113
    SDLK_F23,                // 114
    SDLK_F24,                // 115
    SDLK_EXECUTE,            // 116
    SDLK_HELP,               // 117
    SDLK_MENU,               // 118
    SDLK_SELECT,             // 119
    SDLK_STOP,               // 120
    SDLK_AGAIN,              // 121
    SDLK_UNDO,               // 122
    SDLK_CUT,                // 123
    SDLK_COPY,               // 124
    SDLK_PASTE,              // 125
    SDLK_FIND,               // 126
    SDLK_MUTE,               // 127
    SDLK_VOLUMEUP,           // 128
    SDLK_VOLUMEDOWN,         // 129
    SDLK_UNKNOWN,            // 130
    SDLK_UNKNOWN,            // 131
    SDLK_UNKNOWN,            // 132
    SDLK_KP_COMMA,           // 133
    SDLK_KP_EQUALSAS400,     // 134
    SDLK_UNKNOWN,            // 135
    SDLK_UNKNOWN,            // 136
    SDLK_UNKNOWN,            // 137
    SDLK_UNKNOWN,            // 138
    SDLK_UNKNOWN,            // 139
    SDLK_UNKNOWN,            // 140
    SDLK_UNKNOWN,            // 141
    SDLK_UNKNOWN,            // 142
    SDLK_UNKNOWN,            // 143
    SDLK_UNKNOWN,            // 144
    SDLK_UNKNOWN,            // 145
    SDLK_UNKNOWN,            // 146
    SDLK_UNKNOWN,            // 147
    SDLK_UNKNOWN,            // 148
    SDLK_UNKNOWN,            // 149
    SDLK_UNKNOWN,            // 150
    SDLK_UNKNOWN,            // 151
    SDLK_UNKNOWN,            // 152
    SDLK_ALTERASE,           // 153
    SDLK_SYSREQ,             // 154
    SDLK_CANCEL,             // 155
    SDLK_CLEAR,              // 156
    SDLK_PRIOR,              // 157
    SDLK_RETURN2,            // 158
    SDLK_SEPARATOR,          // 159
    SDLK_OUT,                // 160
    SDLK_OPER,               // 161
    SDLK_CLEARAGAIN,         // 162
    SDLK_CRSEL,              // 163
    SDLK_EXSEL,              // 164
    SDLK_UNKNOWN,            // 165
    SDLK_UNKNOWN,            // 166
    SDLK_UNKNOWN,            // 167
    SDLK_UNKNOWN,            // 168
    SDLK_UNKNOWN,            // 169
    SDLK_UNKNOWN,            // 170
    SDLK_UNKNOWN,            // 171
    SDLK_UNKNOWN,            // 172
    SDLK_UNKNOWN,            // 173
    SDLK_UNKNOWN,            // 174
    SDLK_UNKNOWN,            // 175
    SDLK_KP_00,              // 176
    SDLK_KP_000,             // 177
    SDLK_THOUSANDSSEPARATOR, // 178
    SDLK_DECIMALSEPARATOR,   // 179
    SDLK_CURRENCYUNIT,       // 180
    SDLK_CURRENCYSUBUNIT,    // 181
    SDLK_KP_LEFTPAREN,       // 182
    SDLK_KP_RIGHTPAREN,      // 183
    SDLK_KP_LEFTBRACE,       // 184
    SDLK_KP_RIGHTBRACE,      // 185
    SDLK_KP_TAB,             // 186
    SDLK_KP_BACKSPACE,       // 187
    SDLK_KP_A,               // 188
    SDLK_KP_B,               // 189
    SDLK_KP_C,               // 190
    SDLK_KP_D,               // 191
    SDLK_KP_E,               // 192
    SDLK_KP_F,               // 193
    SDLK_KP_XOR,             // 194
    SDLK_KP_POWER,           // 195
    SDLK_KP_PERCENT,         // 196
    SDLK_KP_LESS,            // 197
    SDLK_KP_GREATER,         // 198
    SDLK_KP_AMPERSAND,       // 199
    SDLK_KP_DBLAMPERSAND,    // 200
    SDLK_KP_VERTICALBAR,     // 201
    SDLK_KP_DBLVERTICALBAR,  // 202
    SDLK_KP_COLON,           // 203
    SDLK_KP_HASH,            // 204
    SDLK_KP_SPACE,           // 205
    SDLK_KP_AT,              // 206
    SDLK_KP_EXCLAM,          // 207
    SDLK_KP_MEMSTORE,        // 208
    SDLK_KP_MEMRECALL,       // 209
    SDLK_KP_MEMCLEAR,        // 210
    SDLK_KP_MEMADD,          // 211
    SDLK_KP_MEMSUBTRACT,     // 212
    SDLK_KP_MEMMULTIPLY,     // 213
    SDLK_KP_MEMDIVIDE,       // 214
    SDLK_KP_PLUSMINUS,       // 215
    SDLK_KP_CLEAR,           // 216
    SDLK_KP_CLEARENTRY,      // 217
    SDLK_KP_BINARY,          // 218
    SDLK_KP_OCTAL,           // 219
    SDLK_KP_DECIMAL,         // 220
    SDLK_KP_HEXADECIMAL,     // 221
    SDLK_UNKNOWN,            // 222
    SDLK_UNKNOWN,            // 223
    SDLK_LCTRL,              // 224
    SDLK_LSHIFT,             // 225
    SDLK_LALT,               // 226
    SDLK_LGUI,               // 227
    SDLK_RCTRL,              // 228
    SDLK_RSHIFT,             // 229
    SDLK_RALT,               // 230
    SDLK_RGUI,               // 231
    SDLK_UNKNOWN,            // 232
    SDLK_UNKNOWN,            // 233
    SDLK_UNKNOWN,            // 234
    SDLK_UNKNOWN,            // 235
    SDLK_UNKNOWN,            // 236
    SDLK_UNKNOWN,            // 237
    SDLK_UNKNOWN,            // 238
    SDLK_UNKNOWN,            // 239
    SDLK_UNKNOWN,            // 240
    SDLK_UNKNOWN,            // 241
    SDLK_UNKNOWN,            // 242
    SDLK_UNKNOWN,            // 243
    SDLK_UNKNOWN,            // 244
    SDLK_UNKNOWN,            // 245
    SDLK_UNKNOWN,            // 246
    SDLK_UNKNOWN,            // 247
    SDLK_UNKNOWN,            // 248
    SDLK_UNKNOWN,            // 249
    SDLK_UNKNOWN,            // 250
    SDLK_UNKNOWN,            // 251
    SDLK_UNKNOWN,            // 252
    SDLK_UNKNOWN,            // 253
    SDLK_UNKNOWN,            // 254
    SDLK_UNKNOWN,            // 255
    SDLK_UNKNOWN,            // 256
    SDLK_MODE,               // 257
    SDLK_AUDIONEXT,          // 258
    SDLK_AUDIOPREV,          // 259
    SDLK_AUDIOSTOP,          // 260
    SDLK_AUDIOPLAY,          // 261
    SDLK_AUDIOMUTE,          // 262
    SDLK_MEDIASELECT,        // 263
    SDLK_WWW,                // 264
    SDLK_MAIL,               // 265
    SDLK_CALCULATOR,         // 266
    SDLK_COMPUTER,           // 267
    SDLK_AC_SEARCH,          // 268
    SDLK_AC_HOME,            // 269
    SDLK_AC_BACK,            // 270
    SDLK_AC_FORWARD,         // 271
    SDLK_AC_STOP,            // 272
    SDLK_AC_REFRESH,         // 273
    SDLK_AC_BOOKMARKS,       // 274
    SDLK_BRIGHTNESSDOWN,     // 275
    SDLK_BRIGHTNESSUP,       // 276
    SDLK_DISPLAYSWITCH,      // 277
    SDLK_KBDILLUMTOGGLE,     // 278
    SDLK_KBDILLUMDOWN,       // 279
    SDLK_KBDILLUMUP,         // 280
    SDLK_EJECT,              // 281
    SDLK_SLEEP,              // 282
    SDLK_APP1,               // 283
    SDLK_APP2,               // 284
    SDLK_AUDIOREWIND,        // 285
    SDLK_AUDIOFASTFORWARD,   // 286
    SDLK_SOFTLEFT,           // 287
    SDLK_SOFTRIGHT,          // 288
    SDLK_CALL,               // 289
    SDLK_ENDCALL,            // 290
    SDLK_UNKNOWN,            // 291
    SDLK_UNKNOWN,            // 292
    SDLK_UNKNOWN,            // 293
    SDLK_UNKNOWN,            // 294
    SDLK_UNKNOWN,            // 295
    SDLK_UNKNOWN,            // 296
    SDLK_UNKNOWN,            // 297
    SDLK_UNKNOWN,            // 298
    SDLK_UNKNOWN,            // 299
    SDLK_UNKNOWN,            // 300
    SDLK_UNKNOWN,            // 301
    SDLK_UNKNOWN,            // 302
    SDLK_UNKNOWN,            // 303
    SDLK_UNKNOWN,            // 304
    SDLK_UNKNOWN,            // 305
    SDLK_UNKNOWN,            // 306
    SDLK_UNKNOWN,            // 307
    SDLK_UNKNOWN,            // 308
    SDLK_UNKNOWN,            // 309
    SDLK_UNKNOWN,            // 310
    SDLK_UNKNOWN,            // 311
    SDLK_UNKNOWN,            // 312
    SDLK_UNKNOWN,            // 313
    SDLK_UNKNOWN,            // 314
    SDLK_UNKNOWN,            // 315
    SDLK_UNKNOWN,            // 316
    SDLK_UNKNOWN,            // 317
    SDLK_UNKNOWN,            // 318
    SDLK_UNKNOWN,            // 319
    SDLK_UNKNOWN,            // 320
    SDLK_UNKNOWN,            // 321
    SDLK_UNKNOWN,            // 322
    SDLK_UNKNOWN,            // 323
    SDLK_UNKNOWN,            // 324
    SDLK_UNKNOWN,            // 325
    SDLK_UNKNOWN,            // 326
    SDLK_UNKNOWN,            // 327
    SDLK_UNKNOWN,            // 328
    SDLK_UNKNOWN,            // 329
    SDLK_UNKNOWN,            // 330
    SDLK_UNKNOWN,            // 331
    SDLK_UNKNOWN,            // 332
    SDLK_UNKNOWN,            // 333
    SDLK_UNKNOWN,            // 334
    SDLK_UNKNOWN,            // 335
    SDLK_UNKNOWN,            // 336
    SDLK_UNKNOWN,            // 337
    SDLK_UNKNOWN,            // 338
    SDLK_UNKNOWN,            // 339
    SDLK_UNKNOWN,            // 340
    SDLK_UNKNOWN,            // 341
    SDLK_UNKNOWN,            // 342
    SDLK_UNKNOWN,            // 343
    SDLK_UNKNOWN,            // 344
    SDLK_UNKNOWN,            // 345
    SDLK_UNKNOWN,            // 346
    SDLK_UNKNOWN,            // 347
    SDLK_UNKNOWN,            // 348
    SDLK_UNKNOWN,            // 349
    SDLK_UNKNOWN,            // 350
    SDLK_UNKNOWN,            // 351
    SDLK_UNKNOWN,            // 352
    SDLK_UNKNOWN,            // 353
    SDLK_UNKNOWN,            // 354
    SDLK_UNKNOWN,            // 355
    SDLK_UNKNOWN,            // 356
    SDLK_UNKNOWN,            // 357
    SDLK_UNKNOWN,            // 358
    SDLK_UNKNOWN,            // 359
    SDLK_UNKNOWN,            // 360
    SDLK_UNKNOWN,            // 361
    SDLK_UNKNOWN,            // 362
    SDLK_UNKNOWN,            // 363
    SDLK_UNKNOWN,            // 364
    SDLK_UNKNOWN,            // 365
    SDLK_UNKNOWN,            // 366
    SDLK_UNKNOWN,            // 367
    SDLK_UNKNOWN,            // 368
    SDLK_UNKNOWN,            // 369
    SDLK_UNKNOWN,            // 370
    SDLK_UNKNOWN,            // 371
    SDLK_UNKNOWN,            // 372
    SDLK_UNKNOWN,            // 373
    SDLK_UNKNOWN,            // 374
    SDLK_UNKNOWN,            // 375
    SDLK_UNKNOWN,            // 376
    SDLK_UNKNOWN,            // 377
    SDLK_UNKNOWN,            // 378
    SDLK_UNKNOWN,            // 379
    SDLK_UNKNOWN,            // 380
    SDLK_UNKNOWN,            // 381
    SDLK_UNKNOWN,            // 382
    SDLK_UNKNOWN,            // 383
    SDLK_UNKNOWN,            // 384
    SDLK_UNKNOWN,            // 385
    SDLK_UNKNOWN,            // 386
    SDLK_UNKNOWN,            // 387
    SDLK_UNKNOWN,            // 388
    SDLK_UNKNOWN,            // 389
    SDLK_UNKNOWN,            // 390
    SDLK_UNKNOWN,            // 391
    SDLK_UNKNOWN,            // 392
    SDLK_UNKNOWN,            // 393
    SDLK_UNKNOWN,            // 394
    SDLK_UNKNOWN,            // 395
    SDLK_UNKNOWN,            // 396
    SDLK_UNKNOWN,            // 397
    SDLK_UNKNOWN,            // 398
    SDLK_UNKNOWN,            // 399
    SDLK_UNKNOWN,            // 400
    SDLK_UNKNOWN,            // 401
    SDLK_UNKNOWN,            // 402
    SDLK_UNKNOWN,            // 403
    SDLK_UNKNOWN,            // 404
    SDLK_UNKNOWN,            // 405
    SDLK_UNKNOWN,            // 406
    SDLK_UNKNOWN,            // 407
    SDLK_UNKNOWN,            // 408
    SDLK_UNKNOWN,            // 409
    SDLK_UNKNOWN,            // 410
    SDLK_UNKNOWN,            // 411
    SDLK_UNKNOWN,            // 412
    SDLK_UNKNOWN,            // 413
    SDLK_UNKNOWN,            // 414
    SDLK_UNKNOWN,            // 415
    SDLK_UNKNOWN,            // 416
    SDLK_UNKNOWN,            // 417
    SDLK_UNKNOWN,            // 418
    SDLK_UNKNOWN,            // 419
    SDLK_UNKNOWN,            // 420
    SDLK_UNKNOWN,            // 421
    SDLK_UNKNOWN,            // 422
    SDLK_UNKNOWN,            // 423
    SDLK_UNKNOWN,            // 424
    SDLK_UNKNOWN,            // 425
    SDLK_UNKNOWN,            // 426
    SDLK_UNKNOWN,            // 427
    SDLK_UNKNOWN,            // 428
    SDLK_UNKNOWN,            // 429
    SDLK_UNKNOWN,            // 430
    SDLK_UNKNOWN,            // 431
    SDLK_UNKNOWN,            // 432
    SDLK_UNKNOWN,            // 433
    SDLK_UNKNOWN,            // 434
    SDLK_UNKNOWN,            // 435
    SDLK_UNKNOWN,            // 436
    SDLK_UNKNOWN,            // 437
    SDLK_UNKNOWN,            // 438
    SDLK_UNKNOWN,            // 439
    SDLK_UNKNOWN,            // 440
    SDLK_UNKNOWN,            // 441
    SDLK_UNKNOWN,            // 442
    SDLK_UNKNOWN,            // 443
    SDLK_UNKNOWN,            // 444
    SDLK_UNKNOWN,            // 445
    SDLK_UNKNOWN,            // 446
    SDLK_UNKNOWN,            // 447
    SDLK_UNKNOWN,            // 448
    SDLK_UNKNOWN,            // 449
    SDLK_UNKNOWN,            // 450
    SDLK_UNKNOWN,            // 451
    SDLK_UNKNOWN,            // 452
    SDLK_UNKNOWN,            // 453
    SDLK_UNKNOWN,            // 454
    SDLK_UNKNOWN,            // 455
    SDLK_UNKNOWN,            // 456
    SDLK_UNKNOWN,            // 457
    SDLK_UNKNOWN,            // 458
    SDLK_UNKNOWN,            // 459
    SDLK_UNKNOWN,            // 460
    SDLK_UNKNOWN,            // 461
    SDLK_UNKNOWN,            // 462
    SDLK_UNKNOWN,            // 463
    SDLK_UNKNOWN,            // 464
    SDLK_UNKNOWN,            // 465
    SDLK_UNKNOWN,            // 466
    SDLK_UNKNOWN,            // 467
    SDLK_UNKNOWN,            // 468
    SDLK_UNKNOWN,            // 469
    SDLK_UNKNOWN,            // 470
    SDLK_UNKNOWN,            // 471
    SDLK_UNKNOWN,            // 472
    SDLK_UNKNOWN,            // 473
    SDLK_UNKNOWN,            // 474
    SDLK_UNKNOWN,            // 475
    SDLK_UNKNOWN,            // 476
    SDLK_UNKNOWN,            // 477
    SDLK_UNKNOWN,            // 478
    SDLK_UNKNOWN,            // 479
    SDLK_UNKNOWN,            // 480
    SDLK_UNKNOWN,            // 481
    SDLK_UNKNOWN,            // 482
    SDLK_UNKNOWN,            // 483
    SDLK_UNKNOWN,            // 484
    SDLK_UNKNOWN,            // 485
    SDLK_UNKNOWN,            // 486
    SDLK_UNKNOWN,            // 487
    SDLK_UNKNOWN,            // 488
    SDLK_UNKNOWN,            // 489
    SDLK_UNKNOWN,            // 490
    SDLK_UNKNOWN,            // 491
    SDLK_UNKNOWN,            // 492
    SDLK_UNKNOWN,            // 493
    SDLK_UNKNOWN,            // 494
    SDLK_UNKNOWN,            // 495
    SDLK_UNKNOWN,            // 496
    SDLK_UNKNOWN,            // 497
    SDLK_UNKNOWN,            // 498
    SDLK_UNKNOWN,            // 499
    SDLK_UNKNOWN,            // 500
    SDLK_UNKNOWN,            // 501
    SDLK_UNKNOWN,            // 502
    SDLK_UNKNOWN,            // 503
    SDLK_UNKNOWN,            // 504
    SDLK_UNKNOWN,            // 505
    SDLK_UNKNOWN,            // 506
    SDLK_UNKNOWN,            // 507
    SDLK_UNKNOWN,            // 508
    SDLK_UNKNOWN,            // 509
    SDLK_UNKNOWN,            // 510
    SDLK_UNKNOWN,            // 511
];

/// `SDL_scancode_names` (`""` where SDL has `NULL`).
static SCANCODE_NAMES: [&str; scancode::NUM_SCANCODES] = [
    "",                   // 0
    "",                   // 1
    "",                   // 2
    "",                   // 3
    "A",                  // 4
    "B",                  // 5
    "C",                  // 6
    "D",                  // 7
    "E",                  // 8
    "F",                  // 9
    "G",                  // 10
    "H",                  // 11
    "I",                  // 12
    "J",                  // 13
    "K",                  // 14
    "L",                  // 15
    "M",                  // 16
    "N",                  // 17
    "O",                  // 18
    "P",                  // 19
    "Q",                  // 20
    "R",                  // 21
    "S",                  // 22
    "T",                  // 23
    "U",                  // 24
    "V",                  // 25
    "W",                  // 26
    "X",                  // 27
    "Y",                  // 28
    "Z",                  // 29
    "1",                  // 30
    "2",                  // 31
    "3",                  // 32
    "4",                  // 33
    "5",                  // 34
    "6",                  // 35
    "7",                  // 36
    "8",                  // 37
    "9",                  // 38
    "0",                  // 39
    "Return",             // 40
    "Escape",             // 41
    "Backspace",          // 42
    "Tab",                // 43
    "Space",              // 44
    "-",                  // 45
    "=",                  // 46
    "[",                  // 47
    "]",                  // 48
    "\\",                 // 49
    "#",                  // 50
    ";",                  // 51
    "'",                  // 52
    "`",                  // 53
    ",",                  // 54
    ".",                  // 55
    "/",                  // 56
    "CapsLock",           // 57
    "F1",                 // 58
    "F2",                 // 59
    "F3",                 // 60
    "F4",                 // 61
    "F5",                 // 62
    "F6",                 // 63
    "F7",                 // 64
    "F8",                 // 65
    "F9",                 // 66
    "F10",                // 67
    "F11",                // 68
    "F12",                // 69
    "PrintScreen",        // 70
    "ScrollLock",         // 71
    "Pause",              // 72
    "Insert",             // 73
    "Home",               // 74
    "PageUp",             // 75
    "Delete",             // 76
    "End",                // 77
    "PageDown",           // 78
    "Right",              // 79
    "Left",               // 80
    "Down",               // 81
    "Up",                 // 82
    "Numlock",            // 83
    "Keypad /",           // 84
    "Keypad *",           // 85
    "Keypad -",           // 86
    "Keypad +",           // 87
    "Keypad Enter",       // 88
    "Keypad 1",           // 89
    "Keypad 2",           // 90
    "Keypad 3",           // 91
    "Keypad 4",           // 92
    "Keypad 5",           // 93
    "Keypad 6",           // 94
    "Keypad 7",           // 95
    "Keypad 8",           // 96
    "Keypad 9",           // 97
    "Keypad 0",           // 98
    "Keypad .",           // 99
    "",                   // 100
    "Application",        // 101
    "Power",              // 102
    "Keypad =",           // 103
    "F13",                // 104
    "F14",                // 105
    "F15",                // 106
    "F16",                // 107
    "F17",                // 108
    "F18",                // 109
    "F19",                // 110
    "F20",                // 111
    "F21",                // 112
    "F22",                // 113
    "F23",                // 114
    "F24",                // 115
    "Execute",            // 116
    "Help",               // 117
    "Menu",               // 118
    "Select",             // 119
    "Stop",               // 120
    "Again",              // 121
    "Undo",               // 122
    "Cut",                // 123
    "Copy",               // 124
    "Paste",              // 125
    "Find",               // 126
    "Mute",               // 127
    "VolumeUp",           // 128
    "VolumeDown",         // 129
    "",                   // 130
    "",                   // 131
    "",                   // 132
    "Keypad ,",           // 133
    "Keypad = (AS400)",   // 134
    "",                   // 135
    "",                   // 136
    "",                   // 137
    "",                   // 138
    "",                   // 139
    "",                   // 140
    "",                   // 141
    "",                   // 142
    "",                   // 143
    "",                   // 144
    "",                   // 145
    "",                   // 146
    "",                   // 147
    "",                   // 148
    "",                   // 149
    "",                   // 150
    "",                   // 151
    "",                   // 152
    "AltErase",           // 153
    "SysReq",             // 154
    "Cancel",             // 155
    "Clear",              // 156
    "Prior",              // 157
    "Return",             // 158
    "Separator",          // 159
    "Out",                // 160
    "Oper",               // 161
    "Clear / Again",      // 162
    "CrSel",              // 163
    "ExSel",              // 164
    "",                   // 165
    "",                   // 166
    "",                   // 167
    "",                   // 168
    "",                   // 169
    "",                   // 170
    "",                   // 171
    "",                   // 172
    "",                   // 173
    "",                   // 174
    "",                   // 175
    "Keypad 00",          // 176
    "Keypad 000",         // 177
    "ThousandsSeparator", // 178
    "DecimalSeparator",   // 179
    "CurrencyUnit",       // 180
    "CurrencySubUnit",    // 181
    "Keypad (",           // 182
    "Keypad )",           // 183
    "Keypad {",           // 184
    "Keypad }",           // 185
    "Keypad Tab",         // 186
    "Keypad Backspace",   // 187
    "Keypad A",           // 188
    "Keypad B",           // 189
    "Keypad C",           // 190
    "Keypad D",           // 191
    "Keypad E",           // 192
    "Keypad F",           // 193
    "Keypad XOR",         // 194
    "Keypad ^",           // 195
    "Keypad %",           // 196
    "Keypad <",           // 197
    "Keypad >",           // 198
    "Keypad &",           // 199
    "Keypad &&",          // 200
    "Keypad |",           // 201
    "Keypad ||",          // 202
    "Keypad :",           // 203
    "Keypad #",           // 204
    "Keypad Space",       // 205
    "Keypad @",           // 206
    "Keypad !",           // 207
    "Keypad MemStore",    // 208
    "Keypad MemRecall",   // 209
    "Keypad MemClear",    // 210
    "Keypad MemAdd",      // 211
    "Keypad MemSubtract", // 212
    "Keypad MemMultiply", // 213
    "Keypad MemDivide",   // 214
    "Keypad +/-",         // 215
    "Keypad Clear",       // 216
    "Keypad ClearEntry",  // 217
    "Keypad Binary",      // 218
    "Keypad Octal",       // 219
    "Keypad Decimal",     // 220
    "Keypad Hexadecimal", // 221
    "",                   // 222
    "",                   // 223
    "Left Ctrl",          // 224
    "Left Shift",         // 225
    "Left Alt",           // 226
    "Left GUI",           // 227
    "Right Ctrl",         // 228
    "Right Shift",        // 229
    "Right Alt",          // 230
    "Right GUI",          // 231
    "",                   // 232
    "",                   // 233
    "",                   // 234
    "",                   // 235
    "",                   // 236
    "",                   // 237
    "",                   // 238
    "",                   // 239
    "",                   // 240
    "",                   // 241
    "",                   // 242
    "",                   // 243
    "",                   // 244
    "",                   // 245
    "",                   // 246
    "",                   // 247
    "",                   // 248
    "",                   // 249
    "",                   // 250
    "",                   // 251
    "",                   // 252
    "",                   // 253
    "",                   // 254
    "",                   // 255
    "",                   // 256
    "ModeSwitch",         // 257
    "AudioNext",          // 258
    "AudioPrev",          // 259
    "AudioStop",          // 260
    "AudioPlay",          // 261
    "AudioMute",          // 262
    "MediaSelect",        // 263
    "WWW",                // 264
    "Mail",               // 265
    "Calculator",         // 266
    "Computer",           // 267
    "AC Search",          // 268
    "AC Home",            // 269
    "AC Back",            // 270
    "AC Forward",         // 271
    "AC Stop",            // 272
    "AC Refresh",         // 273
    "AC Bookmarks",       // 274
    "BrightnessDown",     // 275
    "BrightnessUp",       // 276
    "DisplaySwitch",      // 277
    "KBDIllumToggle",     // 278
    "KBDIllumDown",       // 279
    "KBDIllumUp",         // 280
    "Eject",              // 281
    "Sleep",              // 282
    "App1",               // 283
    "App2",               // 284
    "AudioRewind",        // 285
    "AudioFastForward",   // 286
    "SoftLeft",           // 287
    "SoftRight",          // 288
    "Call",               // 289
    "EndCall",            // 290
    "",                   // 291
    "",                   // 292
    "",                   // 293
    "",                   // 294
    "",                   // 295
    "",                   // 296
    "",                   // 297
    "",                   // 298
    "",                   // 299
    "",                   // 300
    "",                   // 301
    "",                   // 302
    "",                   // 303
    "",                   // 304
    "",                   // 305
    "",                   // 306
    "",                   // 307
    "",                   // 308
    "",                   // 309
    "",                   // 310
    "",                   // 311
    "",                   // 312
    "",                   // 313
    "",                   // 314
    "",                   // 315
    "",                   // 316
    "",                   // 317
    "",                   // 318
    "",                   // 319
    "",                   // 320
    "",                   // 321
    "",                   // 322
    "",                   // 323
    "",                   // 324
    "",                   // 325
    "",                   // 326
    "",                   // 327
    "",                   // 328
    "",                   // 329
    "",                   // 330
    "",                   // 331
    "",                   // 332
    "",                   // 333
    "",                   // 334
    "",                   // 335
    "",                   // 336
    "",                   // 337
    "",                   // 338
    "",                   // 339
    "",                   // 340
    "",                   // 341
    "",                   // 342
    "",                   // 343
    "",                   // 344
    "",                   // 345
    "",                   // 346
    "",                   // 347
    "",                   // 348
    "",                   // 349
    "",                   // 350
    "",                   // 351
    "",                   // 352
    "",                   // 353
    "",                   // 354
    "",                   // 355
    "",                   // 356
    "",                   // 357
    "",                   // 358
    "",                   // 359
    "",                   // 360
    "",                   // 361
    "",                   // 362
    "",                   // 363
    "",                   // 364
    "",                   // 365
    "",                   // 366
    "",                   // 367
    "",                   // 368
    "",                   // 369
    "",                   // 370
    "",                   // 371
    "",                   // 372
    "",                   // 373
    "",                   // 374
    "",                   // 375
    "",                   // 376
    "",                   // 377
    "",                   // 378
    "",                   // 379
    "",                   // 380
    "",                   // 381
    "",                   // 382
    "",                   // 383
    "",                   // 384
    "",                   // 385
    "",                   // 386
    "",                   // 387
    "",                   // 388
    "",                   // 389
    "",                   // 390
    "",                   // 391
    "",                   // 392
    "",                   // 393
    "",                   // 394
    "",                   // 395
    "",                   // 396
    "",                   // 397
    "",                   // 398
    "",                   // 399
    "",                   // 400
    "",                   // 401
    "",                   // 402
    "",                   // 403
    "",                   // 404
    "",                   // 405
    "",                   // 406
    "",                   // 407
    "",                   // 408
    "",                   // 409
    "",                   // 410
    "",                   // 411
    "",                   // 412
    "",                   // 413
    "",                   // 414
    "",                   // 415
    "",                   // 416
    "",                   // 417
    "",                   // 418
    "",                   // 419
    "",                   // 420
    "",                   // 421
    "",                   // 422
    "",                   // 423
    "",                   // 424
    "",                   // 425
    "",                   // 426
    "",                   // 427
    "",                   // 428
    "",                   // 429
    "",                   // 430
    "",                   // 431
    "",                   // 432
    "",                   // 433
    "",                   // 434
    "",                   // 435
    "",                   // 436
    "",                   // 437
    "",                   // 438
    "",                   // 439
    "",                   // 440
    "",                   // 441
    "",                   // 442
    "",                   // 443
    "",                   // 444
    "",                   // 445
    "",                   // 446
    "",                   // 447
    "",                   // 448
    "",                   // 449
    "",                   // 450
    "",                   // 451
    "",                   // 452
    "",                   // 453
    "",                   // 454
    "",                   // 455
    "",                   // 456
    "",                   // 457
    "",                   // 458
    "",                   // 459
    "",                   // 460
    "",                   // 461
    "",                   // 462
    "",                   // 463
    "",                   // 464
    "",                   // 465
    "",                   // 466
    "",                   // 467
    "",                   // 468
    "",                   // 469
    "",                   // 470
    "",                   // 471
    "",                   // 472
    "",                   // 473
    "",                   // 474
    "",                   // 475
    "",                   // 476
    "",                   // 477
    "",                   // 478
    "",                   // 479
    "",                   // 480
    "",                   // 481
    "",                   // 482
    "",                   // 483
    "",                   // 484
    "",                   // 485
    "",                   // 486
    "",                   // 487
    "",                   // 488
    "",                   // 489
    "",                   // 490
    "",                   // 491
    "",                   // 492
    "",                   // 493
    "",                   // 494
    "",                   // 495
    "",                   // 496
    "",                   // 497
    "",                   // 498
    "",                   // 499
    "",                   // 500
    "",                   // 501
    "",                   // 502
    "",                   // 503
    "",                   // 504
    "",                   // 505
    "",                   // 506
    "",                   // 507
    "",                   // 508
    "",                   // 509
    "",                   // 510
    "",                   // 511
];

/// `linux_scancode_table` (`scancodes_linux.h`): evdev `KEY_*` -> scancode.
static LINUX_SCANCODES: [u16; 768] = [
    0, 41, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 45, 46, 42, 43, // 0x000
    20, 26, 8, 21, 23, 28, 24, 12, 18, 19, 47, 48, 40, 224, 4, 22, // 0x010
    7, 9, 10, 11, 13, 14, 15, 51, 52, 53, 225, 49, 29, 27, 6, 25, // 0x020
    5, 17, 16, 54, 55, 56, 229, 85, 226, 44, 57, 58, 59, 60, 61, 62, // 0x030
    63, 64, 65, 66, 67, 83, 71, 95, 96, 97, 86, 92, 93, 94, 87, 89, // 0x040
    90, 91, 98, 99, 0, 148, 100, 68, 69, 135, 146, 147, 138, 136, 139, 139, // 0x050
    88, 228, 84, 154, 230, 0, 74, 82, 75, 80, 79, 77, 81, 78, 73, 76, // 0x060
    0, 127, 129, 128, 102, 103, 215, 72, 0, 133, 144, 145, 137, 227, 231, 101, // 0x070
    120, 121, 0, 122, 0, 124, 0, 125, 126, 123, 117, 118, 266, 0, 282, 0, // 0x080
    0, 0, 0, 0, 283, 284, 264, 0, 0, 0, 0, 265, 274, 267, 270, 271, // 0x090
    0, 281, 281, 258, 261, 259, 260, 0, 285, 0, 0, 0, 269, 273, 0, 0, // 0x0a0
    0, 0, 0, 182, 183, 0, 121, 104, 105, 106, 107, 108, 109, 110, 111, 112, // 0x0b0
    113, 114, 115, 0, 0, 0, 0, 0, 261, 0, 0, 0, 0, 0, 0, 261, // 0x0c0
    286, 0, 70, 0, 0, 0, 0, 265, 0, 268, 0, 0, 0, 0, 153, 155, // 0x0d0
    275, 276, 263, 277, 278, 279, 280, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x0e0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x0f0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x100
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x110
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x120
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x130
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x140
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x150
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x160
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x170
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x180
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x190
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x1a0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x1b0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x1c0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x1d0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x1e0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x1f0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x200
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x210
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x220
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x230
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x240
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x250
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x260
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x270
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x280
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x290
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x2a0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x2b0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x2c0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x2d0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x2e0
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 0x2f0
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keycode_values_are_sdl2() {
        assert_eq!(SDLK_UNKNOWN, 0);
        assert_eq!(SDLK_RETURN, 13);
        assert_eq!(SDLK_ESCAPE, 27);
        assert_eq!(SDLK_a, 97);
        assert_eq!(SDLK_LEFTBRACKET, 91);
        assert_eq!(SDLK_UP, 0x4000_0052);
        assert_eq!(SDLK_F1, 0x4000_003A);
        assert_eq!(SDLK_LSHIFT, 0x4000_00E1);
        assert_eq!(SDLK_KP_ENTER, 0x4000_0058);
        assert_eq!(SDLK_ENDCALL, 0x4000_0122);
        assert_eq!(scancode_to_keycode(scancode::CAPSLOCK), SDLK_CAPSLOCK);
    }

    #[test]
    fn linux_keys_translate_like_sdl_evdev() {
        // (evdev KEY_* code, keycode SDL reports)
        let samples = [
            (1, SDLK_ESCAPE),       // KEY_ESC
            (2, SDLK_1),            // KEY_1
            (14, SDLK_BACKSPACE),   // KEY_BACKSPACE
            (15, SDLK_TAB),         // KEY_TAB
            (16, SDLK_q),           // KEY_Q
            (28, SDLK_RETURN),      // KEY_ENTER
            (29, SDLK_LCTRL),       // KEY_LEFTCTRL
            (30, SDLK_a),           // KEY_A
            (42, SDLK_LSHIFT),      // KEY_LEFTSHIFT
            (57, SDLK_SPACE),       // KEY_SPACE
            (59, SDLK_F1),          // KEY_F1
            (76, SDLK_KP_5),        // KEY_KP5
            (86, SDLK_UNKNOWN),     // KEY_102ND: no keycode in SDL's keymap
            (96, SDLK_KP_ENTER),    // KEY_KPENTER
            (100, SDLK_RALT),       // KEY_RIGHTALT
            (103, SDLK_UP),         // KEY_UP
            (105, SDLK_LEFT),       // KEY_LEFT
            (111, SDLK_DELETE),     // KEY_DELETE
            (113, SDLK_MUTE),       // KEY_MUTE
            (125, SDLK_LGUI),       // KEY_LEFTMETA
            (0x130, SDLK_UNKNOWN),  // BTN_SOUTH
            (0x2ff, SDLK_UNKNOWN),  // KEY_MAX
            (0x1000, SDLK_UNKNOWN), // out of the table
        ];
        for (code, keycode) in samples {
            assert_eq!(keycode_from_linux(code), keycode, "KEY {code}");
        }
        assert_eq!(scancode_from_linux(30), scancode::A);
        assert_eq!(scancode_from_keycode(SDLK_a), scancode::A);
    }

    #[test]
    fn key_names_match_sdl_get_key_name() {
        let samples = [
            (SDLK_UNKNOWN, ""),
            (SDLK_RETURN, "Return"),
            (SDLK_ESCAPE, "Escape"),
            (SDLK_BACKSPACE, "Backspace"),
            (SDLK_TAB, "Tab"),
            (SDLK_SPACE, "Space"),
            (SDLK_DELETE, "Delete"),
            (SDLK_a, "A"),
            (SDLK_z, "Z"),
            (SDLK_1, "1"),
            (SDLK_LEFTBRACKET, "["),
            (SDLK_BACKSLASH, "\\"),
            (SDLK_UP, "Up"),
            (SDLK_F12, "F12"),
            (SDLK_LSHIFT, "Left Shift"),
            (SDLK_RALT, "Right Alt"),
            (SDLK_KP_5, "Keypad 5"),
            (SDLK_KP_ENTER, "Keypad Enter"),
            (SDLK_PAGEDOWN, "PageDown"),
            (0xE9, "\u{e9}"),
            (scancode_to_keycode(400), ""),
        ];
        for (key, name) in samples {
            assert_eq!(get_key_name(key), name, "key {key:#x}");
        }
    }

    #[test]
    fn modifier_state_follows_sdl_send_keyboard_key() {
        let mut kb = KeyboardState::default();
        let ev = kb.send_key(true, scancode::LSHIFT).unwrap();
        assert!(!ev.repeat);
        assert_eq!(kb.mod_state(), kmod::LSHIFT);
        assert!(kb.send_key(true, scancode::LSHIFT).unwrap().repeat);
        kb.send_key(true, scancode::CAPSLOCK);
        kb.send_key(false, scancode::CAPSLOCK);
        assert_eq!(kb.mod_state(), kmod::LSHIFT | kmod::CAPS);
        kb.send_key(false, scancode::LSHIFT);
        assert_eq!(kb.mod_state(), kmod::CAPS);
        assert_eq!(kb.send_key(false, scancode::LSHIFT), None);
        assert_eq!(kb.send_key(true, scancode::UNKNOWN), None);
        kb.send_key(true, scancode::NUMLOCKCLEAR);
        assert_eq!(kb.mod_state(), kmod::CAPS | kmod::NUM);
        kb.send_key(true, scancode::A);
        let released = kb.reset();
        assert_eq!(released.len(), 2);
        assert!(released.iter().all(|e| !e.down));
    }

    #[test]
    fn us_layout_text() {
        use self::scancode as sc;
        assert_eq!(us_text(sc::A, 0), Some('a'));
        assert_eq!(us_text(sc::A, kmod::LSHIFT), Some('A'));
        assert_eq!(us_text(sc::A, kmod::CAPS), Some('A'));
        assert_eq!(us_text(sc::A, kmod::CAPS | kmod::RSHIFT), Some('a'));
        assert_eq!(us_text(sc::_1, kmod::CAPS), Some('1'));
        assert_eq!(us_text(sc::_2, kmod::LSHIFT), Some('@'));
        assert_eq!(us_text(sc::_0, kmod::LSHIFT), Some(')'));
        assert_eq!(us_text(sc::APOSTROPHE, kmod::LSHIFT), Some('"'));
        assert_eq!(us_text(sc::GRAVE, 0), Some('`'));
        assert_eq!(us_text(sc::SPACE, kmod::LSHIFT), Some(' '));
        assert_eq!(us_text(sc::A, kmod::LCTRL), None);
        assert_eq!(us_text(sc::A, kmod::LALT), None);
        assert_eq!(us_text(sc::RETURN, 0), None);
        assert_eq!(us_text(sc::BACKSPACE, 0), None);
        assert_eq!(us_text(sc::KP_7, 0), None);
        assert_eq!(us_text(sc::KP_7, kmod::NUM), Some('7'));
        assert_eq!(us_text(sc::KP_0, kmod::NUM), Some('0'));
        assert_eq!(us_text(sc::KP_PLUS, kmod::NUM), Some('+'));
        assert_eq!(us_text(sc::KP_ENTER, kmod::NUM), None);
        assert_eq!(us_text(sc::F1, 0), None);
    }
}
