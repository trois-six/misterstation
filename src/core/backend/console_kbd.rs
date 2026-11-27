//! `backend::console_kbd`: the console keyboard muted while the program
//! reads the keyboards itself (not an ES file). SDL's way, from
//! `SDL_EVDEV_kbd_init`, `SDL_EVDEV_kbd_quit` and the `kbd_cleanup*`
//! functions of SDL 2.26's `src/core/linux/SDL_evdev_kbd.c` (vendored by
//! `sdl2-sys`), which RetroPie's ES gets on the console:
//!
//! * the keyboard's mode is saved (`KDGKBMODE`), then set to `K_OFF`
//!   (`KDSKBMODE`) unless `SDL_INPUT_LINUX_KEEP_KBD` is set, so that keys
//!   only reach the evdev readers and do not leak to the console (a login
//!   prompt);
//! * an emergency cleanup gives the saved mode back on SDL's fatal
//!   signals ([`crate::core::sys::signal::FATAL_SIGNALS`]; `SIGHUP` and
//!   `SIGPIPE` only when nothing handles them yet), unless
//!   `SDL_NO_SIGNAL_HANDLERS` is true;
//! * quitting gives the saved mode back.
//!
//! On top of SDL (see `docs/porting/backend-native.md` and
//! `docs/porting/mister-fpga.md`):
//!
//! * the emergency cleanup opens the tty again (SDL uses the descriptor it
//!   kept, which a getty respawn on that VT hangs up: `EIO`), with no
//!   allocation; the handlers stay installed after a quit (SDL removes
//!   them), doing nothing but chain while nothing is muted;
//! * `SIGINT` is covered too: the native backends do not make it a quit
//!   event as `SDL_QuitInit` does;
//! * on MiSTer the screen owner mutes the VT it draws over for as long as
//!   it holds it (F12, a core or a command give it back), the panic hook
//!   gives it back, and a marker file serves the next start after a
//!   `SIGKILL` ([`recover`]): the owner's decision of 2026-11-21.

use std::ffi::CStr;
use std::fs;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use crate::core::sys::kd;

/// The console keyboard muted: the controlling terminal (SDL's
/// `/dev/tty`) or a VT (`/dev/tty<n>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tty {
    Controlling,
    Vt(u32),
}

impl Tty {
    /// The path, NUL-terminated, built in `buf` (no allocation: the
    /// emergency cleanup runs in a signal handler).
    fn path(self, buf: &mut [u8; 24]) -> &CStr {
        let mut n = 0;
        for &b in b"/dev/tty" {
            buf[n] = b;
            n += 1;
        }
        if let Tty::Vt(mut vt) = self {
            let mut digits = [0u8; 10];
            let mut d = 0;
            loop {
                digits[d] = b'0' + u8::try_from(vt % 10).unwrap_or(0);
                d += 1;
                vt /= 10;
                if vt == 0 {
                    break;
                }
            }
            while d > 0 {
                d -= 1;
                buf[n] = digits[d];
                n += 1;
            }
        }
        buf[n] = 0;
        CStr::from_bytes_with_nul(&buf[..=n]).unwrap_or(c"/dev/tty")
    }

    /// Opened read-only, not made the controlling terminal (as SDL's
    /// `open("/dev/tty", O_RDONLY | O_CLOEXEC)`; root may set the mode
    /// through any descriptor). Async-signal-safe.
    ///
    /// # Errors
    ///
    /// The terminal cannot be opened.
    pub fn open(self) -> io::Result<OwnedFd> {
        use rustix::fs::{Mode, OFlags};
        let mut buf = [0u8; 24];
        let fd = rustix::fs::open(
            self.path(&mut buf),
            OFlags::RDONLY | OFlags::NOCTTY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        Ok(fd)
    }

    /// The record's form: 0 for the controlling terminal, `n + 1` for VT
    /// `n`.
    fn code(self) -> u32 {
        match self {
            Tty::Controlling => 0,
            Tty::Vt(n) => n.saturating_add(1),
        }
    }

    fn from_code(code: u32) -> Self {
        match code {
            0 => Tty::Controlling,
            n => Tty::Vt(n - 1),
        }
    }
}

/// A console keyboard's mode (`KDGKBMODE` / `KDSKBMODE`; a fake in tests).
pub trait KbdIo {
    /// The keyboard's mode.
    ///
    /// # Errors
    ///
    /// The mode cannot be read (not a virtual console).
    fn get(&mut self) -> io::Result<libc::c_int>;
    /// Sets the keyboard's mode.
    ///
    /// # Errors
    ///
    /// The mode cannot be set.
    fn set(&mut self, mode: libc::c_int) -> io::Result<()>;
}

/// The tty opened for each call (the start-up recovery).
pub struct SysKbd(pub Tty);

impl KbdIo for SysKbd {
    fn get(&mut self) -> io::Result<libc::c_int> {
        kd::get_kb_mode(self.0.open()?)
    }

    fn set(&mut self, mode: libc::c_int) -> io::Result<()> {
        kd::set_kb_mode(self.0.open()?, mode)
    }
}

/// SDL's `getenv("SDL_INPUT_LINUX_KEEP_KBD")`: set, the keyboard is not
/// muted ("for debugging etc.").
fn keep_kbd() -> bool {
    std::env::var_os("SDL_INPUT_LINUX_KEEP_KBD").is_some()
}

/// `SDL_GetHintBoolean(SDL_HINT_NO_SIGNAL_HANDLERS, SDL_FALSE)` from the
/// environment.
fn no_signal_handlers() -> bool {
    hint_bool(
        std::env::var("SDL_NO_SIGNAL_HANDLERS").ok().as_deref(),
        false,
    )
}

/// `SDL_GetStringBoolean`: unset or empty, the default; `0` or `false`
/// (any case), false; anything else, true.
fn hint_bool(value: Option<&str>, default: bool) -> bool {
    match value {
        None | Some("") => default,
        Some(v) => !(v.starts_with('0') || v.eq_ignore_ascii_case("false")),
    }
}

/// A console keyboard's mode, saved ([`Self::save`]), muted
/// ([`Self::mute`]) and given back ([`Self::restore`]).
#[derive(Debug)]
pub struct KbdMute {
    tty: Tty,
    /// Where a muted VT and its saved mode are noted for the next start
    /// after a kill (MiSTer: [`MARKER`]); `None`: SDL's way, no marker.
    marker: Option<PathBuf>,
    /// SDL's `old_kbd_mode`.
    saved: Option<libc::c_int>,
    muted: bool,
}

/// Where the MiSTer screen owner notes the VT it muted and its saved mode.
pub const MARKER: &str = "/tmp/misterstation.kbd_mode";

impl KbdMute {
    #[must_use]
    pub fn new(tty: Tty, marker: Option<PathBuf>) -> Self {
        Self {
            tty,
            marker,
            saved: None,
            muted: false,
        }
    }

    /// The saved mode, if any.
    #[must_use]
    pub fn saved(&self) -> Option<libc::c_int> {
        self.saved
    }

    /// Whether [`Self::mute`] turned the keyboard off (the tests).
    #[cfg(test)]
    #[must_use]
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// `KDGKBMODE`: the mode to give back. False when it fails (not a
    /// console: SDL then neither reads the keymap nor mutes).
    pub fn save(&mut self, io: &mut dyn KbdIo) -> bool {
        match io.get() {
            Ok(m) => {
                self.saved = Some(m);
                true
            }
            Err(_) => false,
        }
    }

    /// "Mute the keyboard so keystrokes only generate evdev events and do
    /// not leak through to the console" (`K_OFF`), unless
    /// `SDL_INPUT_LINUX_KEEP_KBD` is set; then the emergency cleanup.
    /// The saved mode is recorded first (and the marker written), so that
    /// a crash during the switch gives it back. Only after [`Self::save`].
    pub fn mute(&mut self, io: &mut dyn KbdIo) {
        let Some(saved) = self.saved else {
            return;
        };
        if self.muted || keep_kbd() {
            return;
        }
        set_record(Some((self.tty, saved)));
        if let (Some(marker), Tty::Vt(vt)) = (&self.marker, self.tty)
            && let Err(e) = fs::write(marker, format!("{vt} {saved}\n"))
        {
            log::warn!("cannot write {}: {e}", marker.display());
        }
        if let Err(e) = io.set(kd::K_OFF) {
            log::warn!("cannot mute the console keyboard: {e}");
            set_record(None);
            self.remove_marker();
            return;
        }
        self.muted = true;
        // Make sure to restore keyboard if application fails to call
        // SDL_Quit before exit or fatal signal is raised.
        if !no_signal_handlers() {
            register_emergency_cleanup();
        }
    }

    /// `SDL_EVDEV_kbd_quit`: "Restore the original keyboard mode". The
    /// marker stays when the mode cannot be set (the next start tries
    /// again).
    pub fn restore(&mut self, io: &mut dyn KbdIo) {
        let Some(saved) = self.saved.take() else {
            return;
        };
        if std::mem::take(&mut self.muted) {
            set_record(None);
        }
        match io.set(saved) {
            Ok(()) => self.remove_marker(),
            Err(e) => log::warn!("cannot give the console keyboard its mode back: {e}"),
        }
    }

    fn remove_marker(&self) {
        if let Some(marker) = &self.marker {
            let _ = fs::remove_file(marker);
        }
    }
}

// SDL's `kbd_cleanup_state`: the muted tty and its saved mode, read
// lock-free by the emergency cleanup (per thread in tests, which run in
// parallel).

const NO_RECORD: u64 = u64::MAX;

#[cfg(not(test))]
static RECORD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(NO_RECORD);

#[cfg(test)]
thread_local! {
    static RECORD: std::cell::Cell<u64> = const { std::cell::Cell::new(NO_RECORD) };
}

fn encode(r: Option<(Tty, libc::c_int)>) -> u64 {
    r.map_or(NO_RECORD, |(tty, mode)| {
        (u64::from(tty.code()) << 32) | u64::from(mode.cast_unsigned())
    })
}

fn decode(v: u64) -> Option<(Tty, libc::c_int)> {
    if v == NO_RECORD {
        return None;
    }
    let tty = Tty::from_code(u32::try_from(v >> 32).ok()?);
    let mode = u32::try_from(v & 0xffff_ffff).ok()?.cast_signed();
    Some((tty, mode))
}

fn set_record(r: Option<(Tty, libc::c_int)>) {
    #[cfg(not(test))]
    RECORD.store(encode(r), std::sync::atomic::Ordering::SeqCst);
    #[cfg(test)]
    RECORD.with(|c| c.set(encode(r)));
}

fn take_record() -> Option<(Tty, libc::c_int)> {
    #[cfg(not(test))]
    return decode(RECORD.swap(NO_RECORD, std::sync::atomic::Ordering::SeqCst));
    #[cfg(test)]
    decode(RECORD.with(|c| c.replace(NO_RECORD)))
}

/// SDL's `kbd_cleanup`: the muted keyboard's saved mode back, once; for
/// the fatal signals' handlers and the MiSTer panic hook. Async-signal-
/// safe: an atomic swap, then `open`, `ioctl` and `close` on the tty (a
/// fresh descriptor), no allocation, no lock, no logging. A marker stays
/// (the next start finds the keyboard no longer off and removes it).
pub fn emergency_restore() {
    if let Some((tty, mode)) = take_record() {
        emergency_set(tty, mode);
    }
}

#[cfg(not(test))]
fn emergency_set(tty: Tty, mode: libc::c_int) {
    if let Ok(fd) = tty.open() {
        let _ = kd::set_kb_mode(&fd, mode);
    }
}

#[cfg(test)]
thread_local! {
    static EMERGENCY_SET: std::cell::Cell<Option<(Tty, libc::c_int)>> = const { std::cell::Cell::new(None) };
    static REGISTERED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn emergency_set(tty: Tty, mode: libc::c_int) {
    EMERGENCY_SET.with(|c| c.set(Some((tty, mode))));
}

/// Tests: what [`emergency_restore`] set on this thread, if anything.
#[cfg(test)]
pub(crate) fn take_emergency_set() -> Option<(Tty, libc::c_int)> {
    EMERGENCY_SET.with(std::cell::Cell::take)
}

/// SDL's `kbd_register_emerg_cleanup`: [`emergency_restore`] on each of
/// SDL's fatal signals (`SIGHUP` and `SIGPIPE` only when nothing handles
/// them: Rust ignores `SIGPIPE`), and on `SIGINT` (see the module docs).
/// Installed once per process.
#[cfg(not(test))]
fn register_emergency_cleanup() {
    use crate::core::sys::signal;
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let extra = [libc::SIGINT];
        for sig in signal::FATAL_SIGNALS.into_iter().chain(extra) {
            let only_if_default = matches!(sig, libc::SIGHUP | libc::SIGPIPE | libc::SIGINT);
            if let Err(e) = signal::on_fatal(sig, emergency_restore, only_if_default) {
                log::warn!("sigaction {sig}: {e}");
            }
        }
    });
}

/// Tests: the registration is counted, not installed (the test process
/// keeps its own handlers).
#[cfg(test)]
fn register_emergency_cleanup() {
    REGISTERED.with(|c| c.set(c.get() + 1));
}

/// Tests: how many times [`KbdMute::mute`] registered the emergency
/// cleanup on this thread.
#[cfg(test)]
pub(crate) fn registrations() -> u32 {
    REGISTERED.with(std::cell::Cell::get)
}

/// At start-up (MiSTer): a run killed while a VT's keyboard was muted
/// left `marker` (the VT and its saved mode). If that keyboard is still
/// off, its mode is given back. The marker goes either way.
pub fn recover(marker: &Path) {
    recover_with(marker, |vt| Box::new(SysKbd(Tty::Vt(vt))));
}

fn recover_with(marker: &Path, open: impl FnOnce(u32) -> Box<dyn KbdIo>) {
    let Ok(line) = fs::read_to_string(marker) else {
        return;
    };
    let _ = fs::remove_file(marker);
    let mut fields = line.split_whitespace().map(str::parse::<i64>);
    let (Some(Ok(vt)), Some(Ok(mode)), None) = (fields.next(), fields.next(), fields.next()) else {
        return;
    };
    let (Ok(vt), Ok(mode)) = (u32::try_from(vt), libc::c_int::try_from(mode)) else {
        return;
    };
    let mut io = open(vt);
    if !matches!(io.get(), Ok(kd::K_OFF)) {
        return;
    }
    match io.set(mode) {
        Ok(()) => log::warn!("an earlier run left tty{vt}'s keyboard muted, given back"),
        Err(e) => log::warn!("cannot give tty{vt}'s keyboard back: {e}"),
    }
}

#[cfg(test)]
mod tests;
