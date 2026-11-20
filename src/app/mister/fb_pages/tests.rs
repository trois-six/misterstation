//! The two-page mode against a fake driver parameter and a fake console:
//! the board test's rules (2026-11-20), checked at every step the console
//! goes back to text.

use super::*;
use crate::app::mister::command::FbFormat;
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
    graphics: bool,
    name: &'static str,
    events: Rc<RefCell<Vec<String>>>,
}

impl Console for FakeConsole {
    fn ensure_graphics(&mut self) -> bool {
        self.graphics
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
            main,
        }
    }

    fn console(&self, name: &'static str) -> FakeConsole {
        FakeConsole {
            mode: self.io.clone(),
            graphics: true,
            name,
            events: self.events.clone(),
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
    assert_eq!(fs::read_to_string(&t.marker).unwrap(), t.main.line());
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

/// The review's F1: after a first acquisition that failed, the display
/// opened with the VT in text mode; the owner then took the screen and
/// doubled the mode while the display stayed open; the display closes.
/// A display guard of its own would put back the text mode it saw: at
/// 2160 rows. With a screen owner, the display takes no guard.
#[test]
fn the_display_leaves_the_console_to_the_screen_owner() {
    let t = T::new();
    set_test_console_managed(Some(true));
    // 1. the owner's first acquisition failed: nothing held
    let mut hold: Hold<FakeConsole> = Hold::default();
    // 2. the display opens (fbdev's `create`): a guard only without an
    // owner managing the console
    let display = (!console_managed()).then(|| t.console("display"));
    // 3. the owner takes the screen while the display is open
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    // 4. the display closes (recreated after the acquisition)
    drop(display);
    assert!(t.events().is_empty());
    hold.release();
    assert_eq!(t.events(), ["owner text at 1080"]);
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

/// The panic hook: installed, it gives Main's mode back before the
/// previous hook (the logger) runs, and without logging.
#[test]
fn a_panic_gives_main_s_mode_back() {
    let t = T::new();
    let mut hold = Hold::default();
    hold.hold_console(t.console("owner"));
    assert!(hold.enter_pages(t.io(), &t.marker, t.main));
    install_crash_cleanup();
    let r = std::panic::catch_unwind(|| panic!("a test panic, expected"));
    assert!(r.is_err());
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

#[test]
fn a_mode_written_by_someone_else_is_noticed() {
    assert!(!rewritten(u32::MAX, Some(7)));
    assert!(!rewritten(7, Some(7)));
    assert!(!rewritten(7, None));
    assert!(rewritten(7, Some(8)));
}
