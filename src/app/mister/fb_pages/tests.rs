//! The two-page mode against a fake driver parameter and a fake console:
//! the board test's rules (2026-11-20), checked at every step the console
//! goes back to text.

use super::*;
use crate::app::mister::command::FbFormat;
use crate::core::backend::console_kbd;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex;

/// The driver's `mode` parameter: `ignore_doubled` takes a doubled write
/// without applying it, `fail_writes` refuses every write.
#[derive(Debug)]
struct FakeMode {
    mode: Mutex<FbMode>,
    ignore_doubled: Mutex<bool>,
    fail_writes: Mutex<bool>,
}

impl FakeMode {
    fn new(m: FbMode) -> Arc<Self> {
        Arc::new(Self {
            mode: Mutex::new(m),
            ignore_doubled: Mutex::new(false),
            fail_writes: Mutex::new(false),
        })
    }

    fn get(&self) -> FbMode {
        *self.mode.lock().unwrap()
    }

    fn set(&self, m: FbMode) {
        *self.mode.lock().unwrap() = m;
    }
}

impl ModeIo for FakeMode {
    fn read(&self) -> Option<FbMode> {
        Some(self.get())
    }

    fn write(&self, m: &FbMode) -> io::Result<()> {
        if *self.fail_writes.lock().unwrap() {
            return Err(io::Error::from_raw_os_error(libc::EINVAL));
        }
        if !(*self.ignore_doubled.lock().unwrap() && !fits_console(m)) {
            self.set(*m);
        }
        Ok(())
    }
}

/// A console: `graphics` is what `KDGETMODE` would say; dropped, it goes
/// to `KD_TEXT`, which must find a mode within the console's mapping.
struct FakeConsole {
    mode: Arc<FakeMode>,
    active: bool,
    graphics: bool,
    /// The checks, in order.
    calls: Rc<RefCell<Vec<&'static str>>>,
    name: &'static str,
    events: Rc<RefCell<Vec<String>>>,
    /// The keyboard's mutes and unmutes, every console's, in order.
    kbd: Rc<RefCell<Vec<String>>>,
    muted: bool,
}

impl Console for FakeConsole {
    fn active(&self) -> bool {
        self.calls.borrow_mut().push("active");
        self.active
    }

    fn ensure_graphics(&mut self) -> bool {
        self.calls.borrow_mut().push("graphics");
        self.graphics
    }

    fn keyboard(&mut self, muted: bool) {
        if self.muted != muted {
            self.muted = muted;
            let what = if muted { "off" } else { "back" };
            self.kbd
                .borrow_mut()
                .push(format!("{} keyboard {what}", self.name));
        }
    }
}

impl Drop for FakeConsole {
    fn drop(&mut self) {
        let m = self.mode.get();
        assert!(
            fits_console(&m),
            "{}: KD_TEXT with {} rows",
            self.name,
            m.height
        );
        self.events
            .borrow_mut()
            .push(format!("{} text at {}", self.name, m.height));
    }
}

struct T {
    _dir: tempfile::TempDir,
    io: Arc<FakeMode>,
    marker: PathBuf,
    events: Rc<RefCell<Vec<String>>>,
    kbd: Rc<RefCell<Vec<String>>>,
    main: FbMode,
}

impl T {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let main = FbMode::parse("8888 1 1920 1080 7680").unwrap();
        Self {
            marker: dir.path().join("marker"),
            _dir: dir,
            io: FakeMode::new(main),
            events: Rc::default(),
            kbd: Rc::default(),
            main,
        }
    }

    fn console(&self, name: &'static str) -> FakeConsole {
        FakeConsole {
            mode: self.io.clone(),
            active: true,
            graphics: true,
            calls: Rc::default(),
            name,
            events: self.events.clone(),
            kbd: self.kbd.clone(),
            muted: false,
        }
    }

    fn io(&self) -> Arc<dyn ModeIo> {
        self.io.clone()
    }

    fn rows(&self) -> u32 {
        self.io.get().height
    }

    fn events(&self) -> Vec<String> {
        self.events.borrow().clone()
    }

    fn kbd(&self) -> Vec<String> {
        self.kbd.borrow().clone()
    }
}

/// The owner's decision of 2026-11-21: the held VT's keyboard is muted
/// for as long as the console is held, given back on every release path
/// and around a command.
#[test]
fn the_console_s_keyboard_is_muted_while_held() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    assert_eq!(t.kbd(), ["owner keyboard off"]);
    // a command run while the UI waits
    hold.console_keyboard(false);
    hold.console_keyboard(true);
    assert_eq!(
        t.kbd(),
        [
            "owner keyboard off",
            "owner keyboard back",
            "owner keyboard off"
        ]
    );
    // F12, a core, the exit, SIGUSR1 (acquire releases first)
    hold.release();
    assert_eq!(t.kbd()[3..], ["owner keyboard back"]);
    assert_eq!(t.events(), ["owner text at 1080"]);
    // not held: nothing to mute
    hold.console_keyboard(true);
    assert_eq!(t.kbd().len(), 4);
    // dropped while held
    hold.hold_console(t.console("again"));
    drop(hold);
    assert_eq!(t.kbd()[4..], ["again keyboard off", "again keyboard back"]);
}

/// A console kept in graphics mode (Main's mode cannot be written back)
/// still has its keyboard back, before a second console mutes it.
#[test]
fn a_console_kept_in_graphics_mode_has_its_keyboard_back() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("first"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    *t.io.fail_writes.lock().unwrap() = true;
    hold.release();
    assert!(hold.holds_console());
    assert_eq!(t.kbd(), ["first keyboard off", "first keyboard back"]);
    hold.hold_console(t.console("second"));
    assert_eq!(t.kbd()[2..], ["second keyboard off"]);
    *t.io.fail_writes.lock().unwrap() = false;
    t.io.set(t.main);
    with_pages(|p| *p = None);
    drop(hold);
    assert_eq!(t.kbd()[3..], ["second keyboard back"]);
}

/// The review's N5 case: the first console, forgotten in graphics mode,
/// has its keyboard back before the second one is muted.
#[test]
fn a_forgotten_console_s_keyboard_comes_back_before_the_next_mute() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("first"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    hold.hold_console(t.console("second"));
    assert_eq!(
        t.kbd(),
        [
            "first keyboard off",
            "first keyboard back",
            "second keyboard off"
        ]
    );
    hold.release();
    assert_eq!(t.kbd()[3..], ["second keyboard back"]);
}

#[test]
fn the_console_size_is_the_driver_s_8_mib_less_its_header() {
    let m = |w: u32, h: u32| FbMode {
        format: FbFormat::Rgb8888,
        rb: true,
        width: w,
        height: h,
        stride: w * 4,
    };
    assert!(fits_console(&m(1920, 1080)));
    assert!(!fits_console(&m(1920, 2160)));
    assert!(fits_console(&m(960, 1080)));
    assert!(!fits_console(&m(2048, 1024)));
}

#[test]
fn two_pages_only_while_the_console_is_in_graphics_mode() {
    let t = T::new();
    let mut hold: Hold<FakeConsole> = Hold::default();
    // no console held
    assert!(!hold.enter_pages(t.io(), &t.marker, t.main));
    // held, but the VT is in text mode (an event script switched it)
    let mut text = t.console("owner");
    text.graphics = false;
    hold.hold_console(text);
    assert!(!hold.enter_pages(t.io(), &t.marker, t.main));
    assert_eq!(t.rows(), 1080);
    assert!(!t.marker.exists());
    assert!(!pages_on());
    // the review's N1 (a): in graphics mode, but another VT is active (a
    // command switched VTs): fbcon would redraw that one at 2160 rows
    let mut behind = t.console("owner");
    behind.active = false;
    hold.hold_console(behind);
    assert!(!hold.enter_pages(t.io(), &t.marker, t.main));
    assert_eq!(t.rows(), 1080);
    assert!(!pages_on());
}

/// The review's R1: graphics mode is set before the active VT is checked
/// (once in graphics mode in front, the VT cannot be switched away).
#[test]
fn graphics_mode_comes_before_the_check_of_the_active_vt() {
    let t = T::new();
    let mut hold = Hold::default();
    let console = t.console("owner");
    let calls = console.calls.clone();
    hold.hold_console(console);
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    assert_eq!(*calls.borrow(), ["graphics", "active"]);
}

/// The review's R3: a console kept in graphics mode (Main's mode could not
/// be written back) is still held for the display's guard.
#[test]
fn a_console_kept_in_graphics_mode_stays_held() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    assert!(console_held());
    *t.io.fail_writes.lock().unwrap() = true;
    drop(hold);
    assert!(console_held());
    // a display guard closing now leaves the console alone
    set_console_managed();
    assert!(!crate::core::backend::fbdev::gives_console_back());
    set_test_console_managed(None);
    with_pages(|p| *p = None);
    // given back normally: no longer held
    *t.io.fail_writes.lock().unwrap() = false;
    t.io.set(t.main);
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    drop(hold);
    assert!(!console_held());
}

/// The review's N5: a console taken while one is held and two pages are on
/// does not give the first one back to text.
#[test]
fn a_second_console_does_not_give_the_first_back_at_2160_rows() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("first"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    hold.hold_console(t.console("second"));
    assert!(t.events().is_empty());
    hold.release();
    assert_eq!(t.events(), ["second text at 1080"]);
}

#[test]
fn main_s_mode_goes_back_before_the_console_returns_to_text() {
    let t = T::new();
    // released explicitly (a core launch, Main's F12, exit)
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    assert!(pages_on());
    assert_eq!(t.rows(), 2160);
    assert_eq!(
        fs::read_to_string(&t.marker).unwrap(),
        t.main.line() + &t.main.doubled().line()
    );
    // (entered once)
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    hold.release();
    assert_eq!(t.events(), ["owner text at 1080"]);
    assert!(!t.marker.exists());
    assert!(!pages_on());
    // dropped while on (the owner dropped)
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    drop(hold);
    assert_eq!(t.events().len(), 2);
    assert_eq!(t.rows(), 1080);
    // only the mode, the console kept (a command, taken again while ours)
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    assert!(hold.leave_pages());
    assert_eq!(t.rows(), 1080);
    assert_eq!(t.events().len(), 2);
    assert!(hold.holds_console());
}

#[test]
fn a_mode_the_driver_does_not_apply_leaves_one_page() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    // written, but read back as Main's
    *t.io.ignore_doubled.lock().unwrap() = true;
    assert!(!hold.enter_pages(t.io(), &t.marker, t.main));
    assert!(!pages_on());
    assert!(!t.marker.exists());
    assert_eq!(t.rows(), 1080);
    // refused
    *t.io.ignore_doubled.lock().unwrap() = false;
    *t.io.fail_writes.lock().unwrap() = true;
    assert!(!hold.enter_pages(t.io(), &t.marker, t.main));
    assert!(!pages_on());
    assert_eq!(t.rows(), 1080);
    drop(hold);
    assert_eq!(t.events(), ["owner text at 1080"]);
}

/// The review's F3: Main's mode cannot be written back: the console stays
/// in graphics mode (no `KD_TEXT` at 2160 rows), the record stays for a
/// later release.
#[test]
fn the_console_stays_in_graphics_mode_while_the_mode_is_too_large() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    *t.io.fail_writes.lock().unwrap() = true;
    assert!(!hold.leave_pages());
    hold.release();
    assert!(hold.holds_console());
    assert!(pages_on());
    assert!(t.marker.exists());
    assert!(t.events().is_empty());
    // the driver takes it again: released normally
    *t.io.fail_writes.lock().unwrap() = false;
    hold.release();
    assert_eq!(t.events(), ["owner text at 1080"]);
    assert!(!pages_on());
    // dropped while the write fails: the console is left in graphics mode
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    *t.io.fail_writes.lock().unwrap() = true;
    drop(hold);
    assert_eq!(t.events().len(), 1);
    with_pages(|p| *p = None);
}

/// The review's F4: Main set its own mode since (a core's console, F9):
/// it is kept, not overwritten with ours.
#[test]
fn a_mode_main_set_since_is_kept() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    let mains = FbMode::parse("8888 1 1280 720 5120").unwrap();
    t.io.set(mains);
    hold.release();
    assert_eq!(t.io.get(), mains);
    assert_eq!(t.events(), ["owner text at 720"]);
    assert!(!t.marker.exists());
}

/// The display's console guard as fbdev's `create` takes it and its drop
/// gives it back ([`takes_console`], [`gives_console_back`]).
///
/// [`takes_console`]: crate::core::backend::fbdev::takes_console
/// [`gives_console_back`]: crate::core::backend::fbdev::gives_console_back
struct DisplayGuard(Option<FakeConsole>);

impl DisplayGuard {
    fn open(t: &T) -> Self {
        Self(crate::core::backend::fbdev::takes_console().then(|| t.console("display")))
    }
}

impl Drop for DisplayGuard {
    fn drop(&mut self) {
        if let Some(c) = self.0.take() {
            if crate::core::backend::fbdev::gives_console_back() {
                drop(c);
            } else {
                std::mem::forget(c);
            }
        }
    }
}

/// The review's F1: after a first acquisition that failed, the display
/// opened with the VT in text mode (and hid fbcon itself, the owner
/// holding nothing); the owner then took the screen and doubled the mode
/// while the display stayed open; the display closes. Its guard giving
/// back the text mode it saw would do it at 2160 rows.
#[test]
fn the_display_leaves_the_console_to_the_screen_owner() {
    let t = T::new();
    // as `es_main::PlatformState::new` sets it with a screen owner
    set_console_managed();
    // 1. the owner's first acquisition failed: nothing held
    let mut hold: Hold<FakeConsole> = Hold::default();
    // 2. the display opens: fbcon hidden by its own guard meanwhile
    let display = DisplayGuard::open(&t);
    assert!(display.0.is_some());
    // 3. the owner takes the screen while the display is open
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    // a display opened now takes no guard
    let second = DisplayGuard::open(&t);
    assert!(second.0.is_none());
    // 4. the displays close (recreated after the acquisition)
    drop(display);
    drop(second);
    assert!(t.events().is_empty());
    hold.release();
    assert_eq!(t.events(), ["owner text at 1080"]);
    // without a screen owner, the display's guard gives the console back
    set_test_console_managed(Some(false));
    drop(DisplayGuard::open(&t));
    assert_eq!(t.events().len(), 2);
    set_test_console_managed(None);
}

#[test]
fn the_display_declining_page_1_brings_main_s_mode_back() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    decline_pages();
    assert_eq!(t.rows(), 1080);
    assert!(!pages_on());
    // nothing left to give back
    assert!(hold.leave_pages());
    hold.release();
    assert_eq!(t.events(), ["owner text at 1080"]);
}

/// A keyboard in `K_UNICODE` that takes any mode.
struct UnicodeKbd;

impl console_kbd::KbdIo for UnicodeKbd {
    fn get(&mut self) -> io::Result<libc::c_int> {
        Ok(crate::core::sys::kd::K_UNICODE)
    }

    fn set(&mut self, _: libc::c_int) -> io::Result<()> {
        Ok(())
    }
}

/// The panic hook: installed, it gives Main's mode back before the
/// previous hook (the logger) runs, and without logging.
#[test]
fn a_panic_gives_main_s_mode_back() {
    // (`core::log`'s test takes the panic hook down: not in between)
    let _lock = crate::core::test_lock::lock();
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    install_crash_cleanup();
    let mut kbd = console_kbd::KbdMute::new(console_kbd::Tty::Vt(1), None);
    assert!(kbd.save(&mut UnicodeKbd));
    kbd.mute(&mut UnicodeKbd);
    console_kbd::take_emergency_set();
    let r = std::panic::catch_unwind(|| panic!("a test panic, expected"));
    assert!(r.is_err());
    // the console's keyboard back too
    assert_eq!(
        console_kbd::take_emergency_set(),
        Some((console_kbd::Tty::Vt(1), crate::core::sys::kd::K_UNICODE))
    );
    assert_eq!(t.rows(), 1080);
    assert!(!pages_on());
    assert!(!t.marker.exists());
    // the console then goes back to text at 1080 rows
    drop(hold);
    assert_eq!(t.events(), ["owner text at 1080"]);
}

#[test]
fn a_killed_run_s_two_pages_are_undone_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let (mode, marker) = (dir.path().join("mode"), dir.path().join("marker"));
    let main = FbMode::parse("8888 1 1920 1080 7680").unwrap();
    main.write(&mode).unwrap();
    // nothing left
    recover_pages(&mode, &marker);
    assert_eq!(FbMode::read(&mode), Some(main));
    // killed with two pages: Main's mode back
    main.doubled().write(&mode).unwrap();
    fs::write(&marker, main.line()).unwrap();
    recover_pages(&mode, &marker);
    assert_eq!(FbMode::read(&mode), Some(main));
    assert!(!marker.exists());
    // Main set another mode since (F9, a core): kept
    let other = FbMode::parse("8888 1 1280 720 5120").unwrap();
    other.write(&mode).unwrap();
    fs::write(&marker, main.line()).unwrap();
    recover_pages(&mode, &marker);
    assert_eq!(FbMode::read(&mode), Some(other));
    assert!(!marker.exists());
}

/// Main's 1080p mode with a stride reaching the rasterizer's memory (the
/// write-combined window, `compositor::fast`).
fn wide(main: FbMode) -> FbMode {
    FbMode {
        stride: 435_200,
        ..main
    }
}

/// The wide mode is on only while the window is mapped, under the record
/// and the marker, and Main's mode is back before anything else happens.
#[test]
fn a_wide_mode_is_on_only_while_mapping() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    let wide = wide(t.main);
    let io = t.io();
    let seen = hold.with_mode(&io, &t.marker, t.main, wide, || {
        // recorded for a crash and a kill meanwhile
        assert_eq!(kept_mode(), Some(t.main));
        assert_eq!(
            fs::read_to_string(&t.marker).unwrap(),
            t.main.line() + &wide.line()
        );
        t.io.get()
    });
    assert_eq!(seen, Some(wide));
    assert_eq!(t.io.get(), t.main);
    assert!(!pages_on());
    assert!(!t.marker.exists());
    // the two pages after it, as before
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    assert_eq!(t.rows(), 2160);
    // never while the two pages are on
    assert_eq!(hold.with_mode(&io, &t.marker, t.main, wide, || ()), None);
    hold.release();
    assert_eq!(t.events(), ["owner text at 1080"]);
}

/// The console's rules of the two pages hold for the wide mode: held, in
/// graphics mode, in front; a mode the driver does not apply is undone.
#[test]
fn a_wide_mode_needs_the_console_held_in_graphics_mode() {
    let t = T::new();
    let io = t.io();
    let wide = wide(t.main);
    let mut hold = Hold::default();
    assert_eq!(hold.with_mode(&io, &t.marker, t.main, wide, || ()), None);
    let mut c = t.console("text");
    c.graphics = false;
    hold.hold_console(c);
    assert_eq!(hold.with_mode(&io, &t.marker, t.main, wide, || ()), None);
    let mut c = t.console("behind");
    c.active = false;
    hold.hold_console(c);
    assert_eq!(hold.with_mode(&io, &t.marker, t.main, wide, || ()), None);
    assert_eq!(t.io.get(), t.main);
    assert!(!t.marker.exists());
    // taken but not applied: Main's mode, the closure not run
    hold.hold_console(t.console("owner"));
    *t.io.ignore_doubled.lock().unwrap() = true;
    assert_eq!(hold.with_mode(&io, &t.marker, t.main, wide, || ()), None);
    assert_eq!(t.io.get(), t.main);
    assert!(!pages_on());
    assert!(!t.marker.exists());
    drop(hold);
}

/// A wide mode the driver would not take back is recorded (the console
/// stays in graphics mode) but is not the two pages: they are refused
/// until Main's mode is back, then entered as before.
#[test]
fn a_wide_mode_not_written_back_is_not_two_pages() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    let io = t.io();
    let wide = wide(t.main);
    let r = hold.with_mode(&io, &t.marker, t.main, wide, || {
        *t.io.fail_writes.lock().unwrap() = true;
    });
    assert_eq!(r, Some(()));
    assert_eq!(t.io.get(), wide);
    assert!(!pages_on());
    assert!(mode_kept());
    assert_eq!(kept_mode(), Some(t.main));
    assert!(t.marker.exists());
    // neither the two pages nor another wide mode while it stays
    assert!(!hold.enter_pages(t.io(), &t.marker, t.main));
    assert!(!pages_on());
    assert_eq!(hold.with_mode(&io, &t.marker, t.main, wide, || ()), None);
    assert_eq!(t.io.get(), wide);
    // the driver takes writes again: Main's mode first, then two pages
    *t.io.fail_writes.lock().unwrap() = false;
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    assert!(pages_on());
    assert_eq!(t.rows(), 2160);
    hold.release();
    assert_eq!(t.events(), ["owner text at 1080"]);
    assert!(!mode_kept());
}

/// A run killed while the wide mode was on: its marker names it, the next
/// start writes Main's mode back.
#[test]
fn a_killed_run_s_wide_mode_is_undone_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let (mode, marker) = (dir.path().join("mode"), dir.path().join("marker"));
    let main = FbMode::parse("8888 1 1920 1080 7680").unwrap();
    wide(main).write(&mode).unwrap();
    fs::write(&marker, main.line() + &wide(main).line()).unwrap();
    recover_pages(&mode, &marker);
    assert_eq!(FbMode::read(&mode), Some(main));
    assert!(!marker.exists());
    // a marker naming the wide mode, the driver doubled: not ours, kept
    main.doubled().write(&mode).unwrap();
    fs::write(&marker, main.line() + &wide(main).line()).unwrap();
    recover_pages(&mode, &marker);
    assert_eq!(FbMode::read(&mode), Some(main.doubled()));
    assert!(!marker.exists());
    // an unreadable marker goes
    fs::write(&marker, "?").unwrap();
    recover_pages(&mode, &marker);
    assert!(!marker.exists());
}

#[test]
fn a_mode_written_by_someone_else_is_noticed() {
    assert!(!rewritten(u32::MAX, Some(7)));
    assert!(!rewritten(7, Some(7)));
    assert!(!rewritten(7, None));
    assert!(rewritten(7, Some(8)));
}
