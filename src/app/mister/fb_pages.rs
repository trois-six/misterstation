//! `mister::fb_pages`: not an ES file. The two-page mode of `MiSTer_fb`
//! (P1080-1) and the console it depends on: what the framebuffer owner
//! ([`super::framebuffer::FbOwner`]) holds while it draws, given back in
//! the only order the kernel survives. See `docs/porting/mister-fpga.md`,
//! "Two UI pages".
//!
//! The driver lets its `mode` parameter describe more memory than the
//! 8 MiB it maps for the console ([`CONSOLE_BYTES`]), and fbcon redraws a
//! VT in `KD_TEXT` at the mode's size through that mapping: writing the
//! doubled mode in `KD_TEXT`, or a switch to `KD_TEXT` while it is on,
//! makes fbcon draw past the mapping (a kernel oops that leaves the
//! driver's parameters locked until a reboot, board test of 2026-11-20).
//! So:
//!
//! * the doubled mode is written only while the console is held in
//!   `KD_GRAPHICS` ([`Hold::enter_pages`], which checks the VT's mode
//!   first);
//! * Main's mode is written back before the console goes back to text,
//!   and only if the driver still has ours doubled (Main may have set its
//!   own since); when the driver's mode does not then fit the console's
//!   mapping, the console stays in `KD_GRAPHICS` ([`Hold::release`],
//!   `Drop`);
//! * one process-wide record of the doubled mode ([`Restore`]) serves the
//!   owner, the display backend declining page 1 ([`decline_pages`]) and
//!   the panic hook ([`install_crash_cleanup`]); a marker file in `/tmp`
//!   serves the next start after a kill ([`recover_pages`]);
//! * the held VT's keyboard is muted for as long as the console is held
//!   ([`Console::keyboard`], `core::backend::console_kbd`: SDL's mute,
//!   the owner's decision of 2026-11-21), the previous console's given
//!   back before the next one is muted;
//! * when a screen owner manages the console, the display backend keeps
//!   its hands off it ([`console_managed`]): a second `KDSETMODE` writer
//!   restoring the mode it saw when the display opened could set
//!   `KD_TEXT` at 2160 rows.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::framebuffer::FbMode;

/// Bytes the driver maps for the console and clears on a mode write: its
/// 8 MiB device region less the 4 KiB before `smem_start`. A mode within
/// them is safe in `KD_TEXT`.
pub const CONSOLE_BYTES: u64 = 8 * 1024 * 1024 - 4096;

/// Whether fbcon can draw `m` within the driver's own mapping.
pub fn fits_console(m: &FbMode) -> bool {
    u64::from(m.stride) * u64::from(m.height) <= CONSOLE_BYTES
}

/// Where the framebuffer owner notes Main's mode while the two-page mode
/// is on, for the next start after a kill (`SIGKILL` runs no cleanup).
pub const PAGES_MARKER: &str = "/tmp/misterstation.fb_pages";

/// The driver's `mode` parameter (a fake in tests).
pub trait ModeIo: Send + Sync + fmt::Debug {
    fn read(&self) -> Option<FbMode>;
    fn write(&self, mode: &FbMode) -> io::Result<()>;
}

/// `/sys/module/MiSTer_fb/parameters/mode` (or any file).
#[derive(Debug)]
pub struct SysfsMode(pub PathBuf);

impl ModeIo for SysfsMode {
    fn read(&self) -> Option<FbMode> {
        FbMode::read(&self.0)
    }

    fn write(&self, mode: &FbMode) -> io::Result<()> {
        mode.write(&self.0)
    }
}

/// Main's mode, to write back when the two-page mode (or the wide mode of
/// [`Hold::with_mode`]) ends.
#[derive(Debug, Clone)]
pub struct Restore {
    io: Arc<dyn ModeIo>,
    /// Main's mode (`fb_cmd1`'s): one page.
    main: FbMode,
    /// The mode MiSTerStation wrote: Main's doubled, or wider.
    ours: FbMode,
    /// Whether `ours` is the two-page mode (otherwise the wide mode of
    /// [`Hold::with_mode`], left only when it could not be written back).
    pages: bool,
    /// [`PAGES_MARKER`].
    marker: PathBuf,
}

impl Restore {
    /// Main's mode back, if the driver still has ours (a mode Main set
    /// since is kept). True when the driver's mode then fits the console's
    /// mapping: a switch to `KD_TEXT` is safe; the marker goes then.
    /// `log`: false in the panic hook (the logger's lock may be the one
    /// held).
    fn apply(&self, log: bool) -> bool {
        if self.io.read() == Some(self.ours) {
            match self.io.write(&self.main) {
                Ok(()) if log => log::info!(
                    "MiSTer: framebuffer back to one page ({}x{})",
                    self.main.width,
                    self.main.height
                ),
                Err(e) if log => log::error!("MiSTer: cannot write the framebuffer mode: {e}"),
                _ => {}
            }
        }
        let safe = self.io.read().is_some_and(|m| fits_console(&m));
        if safe {
            let _ = fs::remove_file(&self.marker);
        } else if log {
            log::error!("MiSTer: the framebuffer mode is still larger than the console's mapping");
        }
        safe
    }
}

// The doubled mode, while it is on: one record for the owner, the display
// backend and the panic hook (per thread in tests, which run in parallel).

#[cfg(not(test))]
static PAGES: std::sync::Mutex<Option<Restore>> = std::sync::Mutex::new(None);

#[cfg(test)]
thread_local! {
    static PAGES: std::cell::RefCell<Option<Restore>> = const { std::cell::RefCell::new(None) };
}

fn with_pages<R>(f: impl FnOnce(&mut Option<Restore>) -> R) -> R {
    #[cfg(not(test))]
    return f(&mut PAGES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner));
    #[cfg(test)]
    PAGES.with(|p| f(&mut p.borrow_mut()))
}

/// The record, without waiting (the panic hook: the panicking thread may
/// hold the lock).
fn try_take_pages() -> Option<Restore> {
    #[cfg(not(test))]
    return PAGES.try_lock().ok().and_then(|mut p| p.take());
    #[cfg(test)]
    PAGES.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take()))
}

/// Whether the two-page mode is on.
pub fn pages_on() -> bool {
    with_pages(|p| p.as_ref().is_some_and(|r| r.pages))
}

/// Whether a mode of MiSTerStation's larger than the console's mapping is
/// recorded: the two pages, or a wide mode that could not be written back
/// (the console must then stay in graphics mode).
#[must_use]
pub fn mode_kept() -> bool {
    with_pages(|p| p.is_some())
}

/// The console held in `KD_GRAPHICS` (`super::framebuffer::ConsoleGuard`;
/// a fake in tests). Dropping it gives the VT back (`KD_TEXT`).
pub trait Console {
    /// Whether this VT is the active one: fbcon redraws the *active* VT on
    /// a mode change, whatever the mode of the one held.
    fn active(&self) -> bool;
    /// Whether the VT is in `KD_GRAPHICS` now (set again when something,
    /// an event script, switched it to text).
    fn ensure_graphics(&mut self) -> bool;
    /// The VT's keyboard mode saved and the keyboard muted (`K_OFF`), or
    /// the saved mode back.
    fn keyboard(&mut self, muted: bool);
}

/// What MiSTerStation holds while it draws: the console in `KD_GRAPHICS`
/// and, with two UI pages, the doubled mode (see the module docs for the
/// order).
pub struct Hold<C: Console> {
    console: Option<C>,
}

impl<C: Console> Default for Hold<C> {
    fn default() -> Self {
        Self { console: None }
    }
}

impl<C: Console> Hold<C> {
    /// Takes the console (in `KD_GRAPHICS`) and mutes its keyboard. A
    /// console already held has its keyboard back first; it is given back
    /// only when the driver's mode is safe for `KD_TEXT`, otherwise kept
    /// in graphics mode (forgotten).
    pub fn hold_console(&mut self, mut console: C) {
        self.console_keyboard(false);
        console.keyboard(true);
        if let Some(old) = self.console.replace(console)
            && mode_kept()
        {
            log::error!("MiSTer: a second console taken while the framebuffer's mode is larger");
            std::mem::forget(old);
        }
        set_console_held(true);
    }

    /// The held console's keyboard muted again, or its saved mode back
    /// (around a command run while the UI waits, which may read the
    /// console).
    pub fn console_keyboard(&mut self, muted: bool) {
        if let Some(c) = self.console.as_mut() {
            c.keyboard(muted);
        }
    }

    /// Whether the console is held.
    pub fn holds_console(&self) -> bool {
        self.console.is_some()
    }

    /// Doubles the rows of `main` (the mode Main set for us): two pages one
    /// after the other. Only while the console is held in `KD_GRAPHICS`;
    /// `marker` records Main's mode for the next start after a kill. False
    /// (Main's mode kept) when the console is not held or the driver does
    /// not take it.
    pub fn enter_pages(&mut self, io: Arc<dyn ModeIo>, marker: &Path, main: FbMode) -> bool {
        if pages_on() {
            return true;
        }
        // a wide mode left over (its restore failed): Main's mode first
        if mode_kept() && !self.leave_pages() {
            log::warn!("MiSTer: one framebuffer page (the framebuffer's mode is still larger)");
            return false;
        }
        match self.console_ready() {
            Ok(()) => {}
            Err(NOT_HELD) => {
                log::info!("MiSTer: one framebuffer page ({NOT_HELD})");
                return false;
            }
            Err(why) => {
                log::warn!("MiSTer: one framebuffer page ({why})");
                return false;
            }
        }
        match write_ours(&io, marker, main, main.doubled(), true) {
            Ok(_) => {
                log::info!(
                    "MiSTer: two framebuffer pages ({}x{} each)",
                    main.width,
                    main.height
                );
                true
            }
            Err(e) => {
                log::warn!("MiSTer: two framebuffer pages refused ({e}), one page");
                false
            }
        }
    }

    /// Writes `wide` (Main's mode, `main`, with a wider stride: the driver
    /// then maps more of the FPGA's memory) for as long as `f` runs, then
    /// Main's mode back: under the rules of [`Self::enter_pages`] (the
    /// console held in `KD_GRAPHICS`, in front; the record and the marker
    /// for a crash or a kill meanwhile). `None` (and `f` not run) when the
    /// mode could not be written. Not while a mode of ours is recorded (the
    /// two pages, or a wide mode not written back).
    pub fn with_mode<R>(
        &mut self,
        io: &Arc<dyn ModeIo>,
        marker: &Path,
        main: FbMode,
        wide: FbMode,
        f: impl FnOnce() -> R,
    ) -> Option<R> {
        if mode_kept() {
            return None;
        }
        if let Err(why) = self.console_ready() {
            log::info!("MiSTer: the framebuffer mode not widened ({why})");
            return None;
        }
        let restore = match write_ours(io, marker, main, wide, false) {
            Ok(r) => r,
            Err(e) => {
                log::warn!("MiSTer: the framebuffer mode not widened ({e})");
                return None;
            }
        };
        let r = f();
        if restore.apply(true) {
            with_pages(|p| *p = None);
        }
        Some(r)
    }

    /// Whether a mode larger than the console's mapping may be written
    /// now: the console held, in `KD_GRAPHICS`, the active VT; the reason
    /// otherwise.
    fn console_ready(&mut self) -> Result<(), &'static str> {
        let Some(console) = self.console.as_mut() else {
            return Err(NOT_HELD);
        };
        // graphics mode first: once the VT is in graphics mode in front,
        // the kernel ignores VT switches, so the check of the active VT
        // that follows cannot be overtaken by one (in text mode, a switch
        // could land between the two)
        if !console.ensure_graphics() {
            return Err("the console is not in graphics mode");
        }
        if !console.active() {
            return Err("another VT is active");
        }
        Ok(())
    }

    /// Main's mode back if the two-page mode is on (the console stays as
    /// it is). True when the driver's mode is then safe for `KD_TEXT`.
    pub fn leave_pages(&mut self) -> bool {
        let Some(r) = with_pages(Option::take) else {
            return true;
        };
        let safe = r.apply(true);
        if !safe {
            with_pages(|p| *p = Some(r));
        }
        safe
    }

    /// Gives everything back: the console's keyboard, Main's mode, then
    /// the console's text mode; the console stays in graphics mode when
    /// the driver's mode is still too large for it.
    pub fn release(&mut self) {
        self.console_keyboard(false);
        if self.leave_pages() {
            self.console = None;
            set_console_held(false);
        } else if self.console.is_some() {
            log::error!("MiSTer: the console stays in graphics mode (framebuffer mode too large)");
        }
    }
}

impl<C: Console> Drop for Hold<C> {
    fn drop(&mut self) {
        self.console_keyboard(false);
        // before the console (a field) goes back to text; never to text
        // while the driver's mode is too large for it
        if !self.leave_pages()
            && let Some(c) = self.console.take()
        {
            // still held in graphics mode, for good
            std::mem::forget(c);
            return;
        }
        set_console_held(false);
    }
}

const NOT_HELD: &str = "the console is not held";

/// Writes `ours`, a mode larger than the console's mapping, after Main's
/// `main` in `marker` and the process-wide record (a crash or a kill during
/// the write undoes it), then reads it back. The record stays (and is
/// returned) when it applied; otherwise Main's mode is written back and
/// the record kept only while the driver's mode stays too large for the
/// console (which then stays in graphics mode).
fn write_ours(
    io: &Arc<dyn ModeIo>,
    marker: &Path,
    main: FbMode,
    ours: FbMode,
    pages: bool,
) -> Result<Restore, String> {
    if let Err(e) = fs::write(marker, format!("{}{}", main.line(), ours.line())) {
        log::warn!("MiSTer: cannot write {}: {e}", marker.display());
    }
    let restore = Restore {
        io: io.clone(),
        main,
        ours,
        pages,
        marker: marker.to_path_buf(),
    };
    // recorded first: a crash during the write undoes it
    with_pages(|p| *p = Some(restore.clone()));
    let err = match io.write(&ours) {
        Ok(()) if io.read() == Some(ours) => return Ok(restore),
        Ok(()) => "the mode did not apply".to_string(),
        Err(e) => e.to_string(),
    };
    // (kept when the driver is left larger than the console's mapping:
    // the console then stays in graphics mode)
    if restore.apply(true) {
        with_pages(|p| *p = None);
    }
    Err(err)
}

/// Main's mode while the two-page record is kept although the compositor
/// has no pages (Main's mode could not be written back): the display lays
/// out at this size, not at the driver's doubled one.
pub fn kept_mode() -> Option<FbMode> {
    with_pages(|p| p.as_ref().map(|r| r.main))
}

/// The display backend will not use page 1 (its mapping failed, VSync
/// off...): Main's mode back at once, before it draws on page 0.
pub fn decline_pages() {
    let Some(r) = with_pages(Option::take) else {
        return;
    };
    log::warn!("MiSTer: the display uses one page, Main's framebuffer mode back");
    super::compositor::set_two_pages(false);
    if !r.apply(true) {
        with_pages(|p| *p = Some(r));
    }
    note_res_count();
}

/// The panic hook's work: the compositor's table off (a table left on a
/// UI page outlives the process: a core loaded later would show it), then
/// Main's mode back if the two-page mode was on, then the console
/// keyboard's mode. Takes no lock the panicking thread may hold and logs
/// nothing.
fn crash_cleanup() {
    super::compositor::clear_on_crash();
    if let Some(r) = try_take_pages() {
        r.apply(false);
    }
    crate::core::backend::console_kbd::emergency_restore();
}

/// Adds [`crash_cleanup`] to the panic hook, before the message is logged
/// (installed once, by `FbOwner::new`). The console stays in `KD_GRAPHICS`
/// (the release profile aborts: nothing is dropped): fbcon draws nothing,
/// and Main's F9 does not change the VT's mode, so the console stays
/// hidden until the next MiSTerStation run gives it back (or a reboot);
/// its keyboard types again.
pub fn install_crash_cleanup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            crash_cleanup();
            previous(info);
        }));
    });
}

/// At start-up: a run killed while the two-page mode (or a wide mode) was
/// on left `marker` (Main's mode, then ours: Main's doubled when an older
/// run wrote Main's alone). If the driver still has ours, Main's mode is
/// written back (less memory: safe in any console mode), so that the
/// console size read next is Main's. The marker goes either way.
pub fn recover_pages(path: &Path, marker: &Path) {
    let Ok(text) = fs::read_to_string(marker) else {
        return;
    };
    let mut lines = text.lines();
    let Some(main) = lines.next().and_then(FbMode::parse) else {
        let _ = fs::remove_file(marker);
        return;
    };
    let ours = lines
        .next()
        .and_then(FbMode::parse)
        .unwrap_or_else(|| main.doubled());
    let io: Arc<dyn ModeIo> = Arc::new(SysfsMode(path.to_path_buf()));
    if io.read() == Some(ours) {
        log::warn!("MiSTer: an earlier run left the framebuffer's mode larger, Main's again");
    }
    Restore {
        io,
        main,
        ours,
        pages: ours == main.doubled(),
        marker: marker.to_path_buf(),
    }
    .apply(true);
    let _ = fs::remove_file(marker);
}

// ---------------------------------------------------------------------------
// The console's owner

static CONSOLE_MANAGED: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    static TEST_CONSOLE_MANAGED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// A screen owner manages the console from now on (set where the
/// display platform gets one, `es_main::PlatformState::new`).
pub fn set_console_managed() {
    #[cfg(test)]
    TEST_CONSOLE_MANAGED.with(|c| c.set(Some(true)));
    #[cfg(not(test))]
    CONSOLE_MANAGED.store(true, Ordering::Relaxed);
}

/// Whether a screen owner manages the console: the display backend then
/// takes a console guard only while the owner holds none, and that guard
/// gives the console back only if the owner still holds none.
pub fn console_managed() -> bool {
    #[cfg(test)]
    if let Some(v) = TEST_CONSOLE_MANAGED.with(std::cell::Cell::get) {
        return v;
    }
    CONSOLE_MANAGED.load(Ordering::Relaxed)
}

/// Tests: [`console_managed`] answers `v` on this thread.
#[cfg(test)]
pub(crate) fn set_test_console_managed(v: Option<bool>) {
    TEST_CONSOLE_MANAGED.with(|c| c.set(v));
}

#[cfg(not(test))]
static CONSOLE_HELD: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    static TEST_CONSOLE_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn set_console_held(v: bool) {
    #[cfg(test)]
    TEST_CONSOLE_HELD.with(|c| c.set(v));
    #[cfg(not(test))]
    CONSOLE_HELD.store(v, Ordering::Relaxed);
}

/// Whether the screen owner holds the console (in `KD_GRAPHICS`).
pub fn console_held() -> bool {
    #[cfg(test)]
    return TEST_CONSOLE_HELD.with(std::cell::Cell::get);
    #[cfg(not(test))]
    CONSOLE_HELD.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------------------
// The driver's mode changes

/// `res_count` after the last mode MiSTerStation wrote or saw applied
/// (`u32::MAX`: unknown).
static RES_SEEN: AtomicU32 = AtomicU32::new(u32::MAX);

fn read_res_count() -> Option<u32> {
    fs::read_to_string(super::paths::FB_RES_COUNT)
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Notes the driver's `res_count` after a mode MiSTerStation set.
pub fn note_res_count() {
    RES_SEEN.store(read_res_count().unwrap_or(u32::MAX), Ordering::Relaxed);
}

/// Whether someone else (Main's F9 within one poll of an F12, a late
/// `fb_cmd1`) wrote the driver's mode since [`note_res_count`]: the write
/// cleared page 0 and the top of page 1 while the screen stayed ours.
pub fn mode_rewritten() -> bool {
    rewritten(RES_SEEN.load(Ordering::Relaxed), read_res_count())
}

fn rewritten(seen: u32, now: Option<u32>) -> bool {
    seen != u32::MAX && now.is_some_and(|n| n != seen)
}

#[cfg(test)]
mod tests;
