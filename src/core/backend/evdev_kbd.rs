//! `backend::evdev_kbd`: the text an evdev keyboard types, from the Linux
//! console's keymap (not an ES file). A port of the text part of SDL
//! 2.26's `src/core/linux/SDL_evdev_kbd.c` (itself adapted from the
//! kernel's `drivers/tty/vt/keyboard.c`), which SDL's evdev keyboard uses
//! on the console (KMSDRM), where RetroPie's ES runs: a German or French
//! console layout types German or French text, dead keys and AltGr
//! included.
//!
//! Only the text follows the console's layout; key codes stay SDL's
//! default (US) keymap, as with SDL on the console (see
//! `docs/porting/backend-native.md`).
//!
//! As SDL (`SDL_EVDEV_kbd_init`, the owner's decision of 2026-11-21: SDL
//! is the model for the console keyboard), when the keyboard starts (the
//! event source opens): the console's modifier and LED state, its accent
//! table, its keyboard mode saved, the keyboard set to Unicode
//! (`KDSKBMODE K_UNICODE`: in any other mode the kernel reports the keys
//! of a keymap loaded in Unicode as holes), every table read (256
//! `KDGKBENT` probes, then 256 entries per table that exists: about
//! 1,300 calls with the kernel's default keymap, 512 bytes kept per
//! table), then the console muted (`K_OFF`, [`super::console_kbd`]) so
//! that the keys do not also type into it (a login prompt); the saved
//! mode comes back when the keyboard stops. The keyboard LEDs follow
//! Caps Lock and Num Lock (`KDSETLED`), as SDL sets them.
//!
//! Differences from SDL:
//!
//! * when a screen owner manages the console (MiSTer,
//!   `app::mister::fb_pages::console_managed`), the saved mode comes back
//!   right after the tables are read: the owner mutes the VT it draws
//!   over for as long as it holds it;
//! * a table whose read fails counts as missing (SDL then drops every
//!   table for its built-in US ones);
//! * without a console (no controlling terminal, a pseudo-terminal), SDL
//!   uses the kernel's default US tables built into it; this port uses
//!   the equivalent `keycodes::us_text`, as before.

use std::io;
use std::os::fd::OwnedFd;
use std::path::Path;

use super::InputText;
use super::console_kbd::{KbdIo, KbdMute, Tty};
use crate::core::sys::kd;

/// `NR_KEYS`: entries per table.
const NR_KEYS: usize = 256;
/// `NR_SHIFT`: modifier counters.
const NR_SHIFT: usize = 9;
/// `NR_DEAD`: the `KT_DEAD` diacritics.
const NR_DEAD: usize = 6;

/// `K_NOSUCHMAP`: what `KDGKBENT` reports for index 0 of a missing table.
const K_NOSUCHMAP: u16 = 0x027f;

// Key types (`KTYP`), `linux/keyboard.h`.
const KT_LATIN: u8 = 0;
const KT_SPEC: u8 = 2;
const KT_PAD: u8 = 3;
const KT_DEAD: u8 = 4;
const KT_SHIFT: u8 = 7;
const KT_ASCII: u8 = 9;
const KT_LOCK: u8 = 10;
const KT_LETTER: u8 = 11;
const KT_SLOCK: u8 = 12;
const KT_DEAD2: u8 = 13;

/// `KG_SHIFT`.
const KG_SHIFT: u8 = 0;
/// `KVAL(K_CAPSSHIFT)`.
const KG_CAPSSHIFT: u8 = 8;

// LED flags (`linux/kd.h`).
const K_NUMLOCK: u8 = 0x02;
const K_CAPSLOCK: u8 = 0x04;

// `fn_handler` indices of `KT_SPEC` keys.
const FN_ENTER: u8 = 1;
const FN_CAPS_TOGGLE: u8 = 7;
const FN_NUM: u8 = 8;
const FN_CAPS_ON: u8 = 13;
const FN_COMPOSE: u8 = 14;
const FN_BARE_NUM: u8 = 19;

/// The console the keymap tables and the accent table are read from, its
/// keyboard mode set and its LEDs lit (its `ioctl`s; tests use a fake).
pub trait Console: KbdIo {
    /// `KDGKBENT`: entry `index` of table `table`, as the kernel reports
    /// it; `None` when the call fails.
    fn entry(&mut self, table: u8, index: u8) -> Option<u16>;
    /// `KDGKBDIACR`: the accent table (diacritic, base, result); `None`
    /// when the call fails.
    fn accents(&mut self) -> Option<Vec<[u8; 3]>>;
    /// `KDSETLED`.
    fn set_leds(&mut self, leds: u8);
}

/// `SDL_EVDEV_keyboard_state`, text part.
pub struct KbdState {
    console: Box<dyn Console>,
    /// The console keyboard's saved mode, and its mute.
    mute: KbdMute,
    /// `key_maps`: the tables that exist, by modifier combination.
    key_maps: Vec<(u8, Box<[u16; NR_KEYS]>)>,
    accents: Vec<[u8; 3]>,
    /// shift state counters..
    shift_down: [u8; NR_SHIFT],
    dead_key_next: bool,
    /// `None` or number assembled on pad (SDL: `-1`).
    npadch: Option<u32>,
    diacr: u32,
    /// flag telling character repeat
    rep: bool,
    lockstate: u8,
    slockstate: u8,
    ledflagstate: u8,
    shift_state: u8,
    text: [u8; InputText::CAPACITY],
    text_len: usize,
}

impl KbdState {
    /// The rest of `SDL_EVDEV_kbd_init` on `console`, given the console's
    /// modifier and LED state: the accent table, then, if the keyboard
    /// mode can be read (a virtual console), the keymap read in Unicode
    /// and the console muted. `None` when it cannot be read: SDL keeps
    /// its built-in US tables.
    #[must_use]
    pub fn new(mut console: Box<dyn Console>, shift_state: u8, ledflagstate: u8) -> Option<Self> {
        let accents = console.accents().unwrap_or_default();
        let mut mute = KbdMute::new(Tty::Controlling, None);
        if !mute.save(console.as_mut()) {
            return None;
        }
        let mut kbd = Self {
            console,
            mute,
            key_maps: Vec::new(),
            accents,
            shift_down: [0; NR_SHIFT],
            dead_key_next: false,
            npadch: None,
            diacr: 0,
            rep: false,
            lockstate: 0,
            slockstate: 0,
            ledflagstate,
            shift_state,
            text: [0; InputText::CAPACITY],
            text_len: 0,
        };
        // Set the keyboard in UNICODE mode and load the keymaps
        let _ = kbd.console.set(kd::K_UNICODE);
        kbd.load_keymaps();
        let Self { console, mute, .. } = &mut kbd;
        if crate::app::mister::fb_pages::console_managed() {
            // (the screen owner mutes the VT it holds)
            mute.restore(console.as_mut());
        } else {
            // Mute the keyboard so keystrokes only generate evdev events
            // and do not leak through to the console
            mute.mute(console.as_mut());
        }
        Some(kbd)
    }

    /// `SDL_EVDEV_kbd_init` on the console: opens `tty` and reads its
    /// modifier and LED state, then [`Self::new`]; `None` when it is not
    /// a virtual console (`KDGKBMODE` fails), where SDL keeps its
    /// built-in US tables.
    pub fn open(tty: &Path) -> Option<Self> {
        let console = TtyConsole::open(tty)?;
        let fd = &console.fd;
        // TIOCL_GETSHIFTSTATE: the kernel's modifier state
        let shift_state = kd::get_shift_state(fd).unwrap_or(0);
        let ledflagstate = kd::get_kb_led(fd).unwrap_or(0);
        let kbd = Self::new(Box::new(console), shift_state, ledflagstate)?;
        log::info!("Typed text follows the console keymap of {}", tty.display());
        Some(kbd)
    }

    /// `key_maps[table]`.
    fn key_map(&self, table: u8) -> Option<&[u16; NR_KEYS]> {
        self.key_maps
            .iter()
            .find(|(t, _)| *t == table)
            .map(|(_, m)| &**m)
    }

    /// `SDL_EVDEV_kbd_load_keymaps`: every table that exists (of
    /// `MAX_NR_KEYMAPS`, 256).
    fn load_keymaps(&mut self) {
        for table in 0..=u8::MAX {
            match self.console.entry(table, 0) {
                None | Some(K_NOSUCHMAP) => continue,
                Some(_) => {}
            }
            if let Some(map) = self.read_key_map(table) {
                self.key_maps.push((table, map));
            }
        }
    }

    fn read_key_map(&mut self, table: u8) -> Option<Box<[u16; NR_KEYS]>> {
        let mut map = Box::new([0u16; NR_KEYS]);
        for (j, entry) in map.iter_mut().enumerate() {
            *entry = self.console.entry(table, j as u8)? ^ 0xf000;
        }
        Some(map)
    }

    // Helper Functions -------------------------------------------------------

    fn put_queue(&mut self, c: u8) {
        if self.text_len < self.text.len() {
            self.text[self.text_len] = c;
            self.text_len += 1;
        }
    }

    fn put_utf8(&mut self, c: u32) {
        if c == 0xFFFF {
            return;
        }
        // (surrogates and values past U+10FFFF type nothing, as in SDL)
        if let Some(c) = char::from_u32(c) {
            let mut buf = [0u8; 4];
            for &b in c.encode_utf8(&mut buf).as_bytes() {
                self.put_queue(b);
            }
        }
    }

    /// We have a combining character DIACR here, followed by the character
    /// CH. If the combination occurs in the table, return the
    /// corresponding value. Otherwise, if CH is a space or equals DIACR,
    /// return DIACR. Otherwise, conclude that DIACR was not combining after
    /// all, queue it and return CH.
    fn handle_diacr(&mut self, ch: u32) -> u32 {
        let d = self.diacr;
        self.diacr = 0;

        if let Some(a) = self
            .accents
            .iter()
            .find(|a| u32::from(a[0]) == d && u32::from(a[1]) == ch)
        {
            return u32::from(a[2]);
        }

        if ch == u32::from(b' ') || ch == d {
            return d;
        }

        self.put_utf8(d);

        ch
    }

    fn vc_kbd_led(&self, flag: u8) -> bool {
        self.ledflagstate & flag != 0
    }

    fn set_vc_kbd_led(&mut self, flag: u8) {
        self.ledflagstate |= flag;
        self.console.set_leds(self.ledflagstate);
    }

    fn clr_vc_kbd_led(&mut self, flag: u8) {
        self.ledflagstate &= !flag;
        self.console.set_leds(self.ledflagstate);
    }

    fn chg_vc_kbd_led(&mut self, flag: u8) {
        self.ledflagstate ^= flag;
        self.console.set_leds(self.ledflagstate);
    }

    // Special function handlers ---------------------------------------------

    fn fn_enter(&mut self) {
        if self.diacr != 0 {
            self.put_utf8(self.diacr);
            self.diacr = 0;
        }
    }

    fn fn_caps_toggle(&mut self) {
        if self.rep {
            return;
        }
        self.chg_vc_kbd_led(K_CAPSLOCK);
    }

    fn fn_caps_on(&mut self) {
        if self.rep {
            return;
        }
        self.set_vc_kbd_led(K_CAPSLOCK);
    }

    fn fn_num(&mut self) {
        if !self.rep {
            self.chg_vc_kbd_led(K_NUMLOCK);
        }
    }

    fn fn_compose(&mut self) {
        self.dead_key_next = true;
    }

    // Special key handlers --------------------------------------------------

    fn k_spec(&mut self, value: u8, up_flag: bool) {
        if up_flag {
            return;
        }
        match value {
            FN_ENTER => self.fn_enter(),
            FN_CAPS_TOGGLE => self.fn_caps_toggle(),
            FN_NUM | FN_BARE_NUM => self.fn_num(),
            FN_CAPS_ON => self.fn_caps_on(),
            FN_COMPOSE => self.fn_compose(),
            _ => {}
        }
    }

    fn k_self(&mut self, value: u8, up_flag: bool) {
        if up_flag {
            return; // no action, if this is a key release
        }

        let mut value = u32::from(value);
        if self.diacr != 0 {
            value = self.handle_diacr(value);
        }

        if self.dead_key_next {
            self.dead_key_next = false;
            self.diacr = value;
            return;
        }
        self.put_utf8(value);
    }

    fn k_deadunicode(&mut self, value: u32, up_flag: bool) {
        if up_flag {
            return;
        }

        self.diacr = if self.diacr != 0 {
            self.handle_diacr(value)
        } else {
            value
        };
    }

    fn k_dead(&mut self, value: u8, up_flag: bool) {
        const RET_DIACR: [u8; NR_DEAD] = *b"`'^~\",";

        // (SDL reads past the table for a value it does not know)
        if let Some(&d) = RET_DIACR.get(usize::from(value)) {
            self.k_deadunicode(u32::from(d), up_flag);
        }
    }

    fn k_pad(&mut self, value: u8, up_flag: bool) {
        const PAD_CHARS: &[u8] = b"0123456789+-*/\r,.?()#";

        if up_flag {
            return; // no action, if this is a key release
        }

        if !self.vc_kbd_led(K_NUMLOCK) {
            // unprintable action
            return;
        }

        if let Some(&c) = PAD_CHARS.get(usize::from(value)) {
            self.put_queue(c);
        }
    }

    fn k_shift(&mut self, mut value: u8, up_flag: bool) {
        let old_state = self.shift_state;

        if self.rep {
            return;
        }
        // Mimic typewriter:
        // a CapsShift key acts like Shift but undoes CapsLock
        if value == KG_CAPSSHIFT {
            value = KG_SHIFT;
            if !up_flag {
                self.clr_vc_kbd_led(K_CAPSLOCK);
            }
        }
        // (SDL indexes past its counters for a value it does not know)
        let Some(down) = self.shift_down.get_mut(usize::from(value)) else {
            return;
        };

        if up_flag {
            // handle the case that two shift or control
            // keys are depressed simultaneously
            *down = down.saturating_sub(1);
        } else {
            *down = down.saturating_add(1);
        }

        if *down != 0 {
            self.shift_state |= 1 << value;
        } else {
            self.shift_state &= !(1 << value);
        }

        // kludge
        if up_flag
            && self.shift_state != old_state
            && let Some(npadch) = self.npadch.take()
        {
            self.put_utf8(npadch);
        }
    }

    fn k_ascii(&mut self, mut value: u8, up_flag: bool) {
        if up_flag {
            return;
        }

        let base = if value < 10 {
            // decimal input of code, while Alt depressed
            10
        } else {
            // hexadecimal input of code, while AltGr depressed
            value -= 10;
            16
        };

        self.npadch = Some(match self.npadch {
            None => u32::from(value),
            Some(n) => n.saturating_mul(base).saturating_add(u32::from(value)),
        });
    }

    fn k_lock(&mut self, value: u8, up_flag: bool) {
        if up_flag || self.rep {
            return;
        }

        // chg_vc_kbd_lock
        if value < 8 {
            self.lockstate ^= 1 << value;
        }
    }

    fn k_slock(&mut self, value: u8, up_flag: bool) {
        self.k_shift(value, up_flag);
        if up_flag || self.rep {
            return;
        }

        // chg_vc_kbd_slock
        if value < 8 {
            self.slockstate ^= 1 << value;
            // try to make Alt, oops, AltGr and such work
            if self.key_map(self.lockstate ^ self.slockstate).is_none() {
                self.slockstate = 0;
                self.slockstate ^= 1 << value;
            }
        }
    }

    /// `SDL_EVDEV_kbd_keycode`: a key event (`down`: evdev's value, 0
    /// release, 1 press, 2 repeat) of Linux key `keycode`. Returns the text
    /// it types, before `SDL_SendKeyboardText`'s filter (unprintable text
    /// is the caller's to drop).
    pub fn keycode(&mut self, keycode: u32, down: i32) -> Option<InputText> {
        self.rep = down == 2;

        let mut shift_final = (self.shift_state | self.slockstate) ^ self.lockstate;
        let Some(key_map) = self.key_map(shift_final) else {
            // Unsupported shift state (e.g. ctrl = 4, alt = 8), just reset to the default state
            self.shift_state = 0;
            self.slockstate = 0;
            self.lockstate = 0;
            return None;
        };

        let mut keysym = *key_map.get(usize::try_from(keycode).ok()?)?;

        let mut ty = (keysym >> 8) as u8;

        if ty < 0xf0 {
            if down != 0 {
                self.put_utf8(u32::from(keysym));
            }
        } else {
            ty -= 0xf0;

            // if type is KT_LETTER then it can be affected by Caps Lock
            if ty == KT_LETTER {
                ty = KT_LATIN;

                if self.vc_kbd_led(K_CAPSLOCK) {
                    shift_final ^= 1 << KG_SHIFT;
                    if let Some(key_map) = self.key_map(shift_final) {
                        keysym = key_map[keycode as usize];
                    }
                }
            }

            let value = (keysym & 0xff) as u8;
            let up_flag = down == 0;
            match ty {
                KT_LATIN => self.k_self(value, up_flag),
                KT_SPEC => self.k_spec(value, up_flag),
                KT_PAD => self.k_pad(value, up_flag),
                KT_DEAD => self.k_dead(value, up_flag),
                KT_SHIFT => self.k_shift(value, up_flag),
                KT_ASCII => self.k_ascii(value, up_flag),
                KT_LOCK => self.k_lock(value, up_flag),
                KT_SLOCK => self.k_slock(value, up_flag),
                KT_DEAD2 => self.k_deadunicode(u32::from(value), up_flag),
                // k_fn, k_cons, k_cur, k_meta, k_lowercase, k_brl,
                // k_ignore: nothing
                _ => {}
            }

            if ty != KT_SLOCK {
                self.slockstate = 0;
            }
        }

        if self.text_len == 0 {
            return None;
        }
        let len = std::mem::take(&mut self.text_len);
        // (put_utf8 only queues whole characters)
        std::str::from_utf8(&self.text[..len])
            .ok()
            .map(InputText::from)
    }
}

impl Drop for KbdState {
    /// `SDL_EVDEV_kbd_quit`: "Restore the original keyboard mode".
    fn drop(&mut self) {
        let Self { console, mute, .. } = self;
        mute.restore(console.as_mut());
    }
}

// The console -----------------------------------------------------------------

/// The console (`/dev/tty`).
struct TtyConsole {
    fd: OwnedFd,
}

impl TtyConsole {
    fn open(path: &Path) -> Option<Self> {
        // This might fail if we're not connected to a tty
        let file = std::fs::File::open(path).ok()?;
        Some(Self {
            fd: OwnedFd::from(file),
        })
    }
}

impl KbdIo for TtyConsole {
    fn get(&mut self) -> io::Result<libc::c_int> {
        kd::get_kb_mode(&self.fd)
    }

    fn set(&mut self, mode: libc::c_int) -> io::Result<()> {
        kd::set_kb_mode(&self.fd, mode)
    }
}

impl Console for TtyConsole {
    fn entry(&mut self, table: u8, index: u8) -> Option<u16> {
        kd::get_kb_entry(&self.fd, table, index).ok()
    }

    fn accents(&mut self) -> Option<Vec<[u8; 3]>> {
        kd::get_kb_diacr(&self.fd).ok()
    }

    fn set_leds(&mut self, leds: u8) {
        let _ = kd::set_led(&self.fd, leds);
    }
}

#[cfg(test)]
pub(crate) mod tests;
