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
//! Lean: nothing is opened before the first key event, and the console's
//! tables are read one at a time, the first time a modifier combination
//! needs one (one `KDGKBENT` probe, then 256 for a table that exists:
//! about half a millisecond, 512 bytes kept), where SDL reads every table
//! (up to 256) when the keyboard starts. The accent table is read at the
//! first dead key.
//!
//! Differences from SDL:
//!
//! * the console's keyboard mode is not changed: SDL switches it to
//!   Unicode (`KDSKBMODE K_UNICODE`) to read the tables, then mutes it
//!   (`K_OFF`) and restores it at exit. Here the tables are read in the
//!   console's mode; outside the Unicode mode (the kernel's default,
//!   `vt.default_utf8=1`) the kernel reports the keys of a keymap loaded
//!   in Unicode as holes, which then type nothing;
//! * the keyboard LEDs are not set (`KDSETLED`): the console, not muted,
//!   follows Caps Lock and Num Lock itself;
//! * without a console (no controlling terminal, a pseudo-terminal), SDL
//!   uses the kernel's default US tables built into it; this port uses
//!   the equivalent `keycodes::us_text`, as before.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;

use super::InputText;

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

/// What the keymap tables and the accent table are read from (the
/// console's `ioctl`s; tests use a fake).
pub trait Console {
    /// `KDGKBENT`: entry `index` of table `table`, as the kernel reports
    /// it; `None` when the call fails.
    fn entry(&mut self, table: u8, index: u8) -> Option<u16>;
    /// `KDGKBDIACR`: the accent table (diacritic, base, result); `None`
    /// when the call fails.
    fn accents(&mut self) -> Option<Vec<[u8; 3]>>;
}

/// A keymap table: read, or known to be missing.
type KeyMap = Option<Box<[u16; NR_KEYS]>>;

/// `SDL_EVDEV_keyboard_state`, text part.
pub struct KbdState {
    console: Box<dyn Console>,
    /// The tables read so far (`key_maps`), by modifier combination.
    key_maps: Vec<(u8, KeyMap)>,
    /// `accents`, read at the first dead key.
    accents: Option<Vec<[u8; 3]>>,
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
    /// A keyboard state reading `console`, with the console's modifier
    /// and LED state.
    pub fn new(console: Box<dyn Console>, shift_state: u8, ledflagstate: u8) -> Self {
        Self {
            console,
            key_maps: Vec::new(),
            accents: None,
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
        }
    }

    /// `SDL_EVDEV_kbd_init` on the console: opens `tty` and reads its
    /// modifier and LED state; `None` when it is not a virtual console
    /// (`KDGKBMODE` fails), where SDL keeps its built-in US tables.
    pub fn open(tty: &Path) -> Option<Self> {
        let console = TtyConsole::open(tty)?;
        let fd = console.fd.as_raw_fd();
        // TIOCL_GETSHIFTSTATE: the kernel's modifier state
        let mut shift_state = [0u8; std::mem::size_of::<libc::c_long>()];
        shift_state[0] = TIOCL_GETSHIFTSTATE;
        // SAFETY: the buffer is as large as the kernel reads and writes.
        let shift_state = if unsafe { ioctl(fd, TIOCLINUX, shift_state.as_mut_ptr()) } {
            shift_state[0]
        } else {
            0
        };
        let mut flag_state: libc::c_char = 0;
        // SAFETY: KDGKBLED writes one char.
        let ledflagstate = if unsafe { ioctl(fd, KDGKBLED, &raw mut flag_state) } {
            flag_state as u8
        } else {
            0
        };
        let mut mode: libc::c_int = 0;
        // SAFETY: KDGKBMODE writes one int.
        if !unsafe { ioctl(fd, KDGKBMODE, &raw mut mode) } {
            return None;
        }
        log::info!("Typed text follows the console keymap of {}", tty.display());
        Some(Self::new(Box::new(console), shift_state, ledflagstate))
    }

    /// `key_maps[table]`, read the first time it is needed.
    fn key_map(&mut self, table: u8) -> Option<&[u16; NR_KEYS]> {
        let i = match self.key_maps.iter().position(|(t, _)| *t == table) {
            Some(i) => i,
            None => {
                let map = self.load_key_map(table);
                self.key_maps.push((table, map));
                self.key_maps.len() - 1
            }
        };
        self.key_maps[i].1.as_deref()
    }

    /// `SDL_EVDEV_kbd_load_keymaps` for one table.
    fn load_key_map(&mut self, table: u8) -> KeyMap {
        match self.console.entry(table, 0) {
            None | Some(K_NOSUCHMAP) => return None,
            Some(_) => {}
        }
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

        let console = &mut self.console;
        let accents = self
            .accents
            .get_or_insert_with(|| console.accents().unwrap_or_default());
        if let Some(a) = accents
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
        self.ledflagstate ^= K_CAPSLOCK;
    }

    fn fn_caps_on(&mut self) {
        if self.rep {
            return;
        }
        self.ledflagstate |= K_CAPSLOCK;
    }

    fn fn_num(&mut self) {
        if !self.rep {
            self.ledflagstate ^= K_NUMLOCK;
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
                self.ledflagstate &= !K_CAPSLOCK;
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

// The console -----------------------------------------------------------------

const KDGKBENT: u32 = 0x4B46;
const KDGKBDIACR: u32 = 0x4B4A;
const KDGKBMODE: u32 = 0x4B44;
const KDGKBLED: u32 = 0x4B64;
const TIOCLINUX: u32 = 0x541C;
const TIOCL_GETSHIFTSTATE: u8 = 6;

/// `ioctl(fd, request, ptr)`, returning whether it succeeded.
///
/// # Safety
/// `ptr` must point to a writable object as large as `request` uses.
unsafe fn ioctl<T>(fd: libc::c_int, request: u32, ptr: *mut T) -> bool {
    // The request parameter is `c_ulong` on glibc and `c_int` on musl.
    // SAFETY: the caller's contract (`ptr` is valid for the request).
    unsafe { libc::ioctl(fd, request as _, ptr) >= 0 }
}

/// The console (`/dev/tty`), read-only.
struct TtyConsole {
    fd: OwnedFd,
}

impl TtyConsole {
    fn open(path: &Path) -> Option<Self> {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        // This might fail if we're not connected to a tty
        // SAFETY: a NUL-terminated path; the descriptor is owned at once.
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
        (fd >= 0).then(|| Self {
            // SAFETY: a fresh descriptor nothing else owns.
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
        })
    }
}

/// `struct kbentry`.
#[repr(C)]
struct KbEntry {
    kb_table: u8,
    kb_index: u8,
    kb_value: u16,
}

/// `struct kbdiacrs`.
#[repr(C)]
struct KbDiacrs {
    kb_cnt: libc::c_uint,
    kbdiacr: [[u8; 3]; 256],
}

impl Console for TtyConsole {
    fn entry(&mut self, table: u8, index: u8) -> Option<u16> {
        let mut kbe = KbEntry {
            kb_table: table,
            kb_index: index,
            kb_value: 0,
        };
        // SAFETY: KDGKBENT reads and writes a `struct kbentry`.
        unsafe { ioctl(self.fd.as_raw_fd(), KDGKBENT, &raw mut kbe) }.then_some(kbe.kb_value)
    }

    fn accents(&mut self) -> Option<Vec<[u8; 3]>> {
        let mut diacrs = KbDiacrs {
            kb_cnt: 0,
            kbdiacr: [[0; 3]; 256],
        };
        // SAFETY: KDGKBDIACR writes a `struct kbdiacrs`.
        if !unsafe { ioctl(self.fd.as_raw_fd(), KDGKBDIACR, &raw mut diacrs) } {
            return None;
        }
        let count = (diacrs.kb_cnt as usize).min(diacrs.kbdiacr.len());
        Some(diacrs.kbdiacr[..count].to_vec())
    }
}

#[cfg(test)]
pub(crate) mod tests;
