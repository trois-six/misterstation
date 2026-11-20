//! The console keyboard's mute against a fake tty: SDL's order, and what
//! MiSTer adds (the marker, the next start's recovery).

use super::*;
use std::cell::RefCell;
use std::rc::Rc;

/// `K_XLATE`: the console keyboard types the keymap's 8-bit values.
const K_XLATE: libc::c_int = 1;

/// A tty's keyboard mode, and every mode set; `fail_get` / `fail_set`
/// refuse `KDGKBMODE` / `KDSKBMODE`.
#[derive(Clone, Default)]
struct FakeKbd {
    mode: Rc<RefCell<libc::c_int>>,
    sets: Rc<RefCell<Vec<libc::c_int>>>,
    fail_get: Rc<RefCell<bool>>,
    fail_set: Rc<RefCell<bool>>,
}

impl FakeKbd {
    fn new(mode: libc::c_int) -> Self {
        let k = Self::default();
        *k.mode.borrow_mut() = mode;
        k
    }

    fn mode(&self) -> libc::c_int {
        *self.mode.borrow()
    }

    fn sets(&self) -> Vec<libc::c_int> {
        self.sets.borrow().clone()
    }
}

impl KbdIo for FakeKbd {
    fn get(&mut self) -> io::Result<libc::c_int> {
        if *self.fail_get.borrow() {
            return Err(io::Error::from_raw_os_error(libc::ENOTTY));
        }
        Ok(self.mode())
    }

    fn set(&mut self, mode: libc::c_int) -> io::Result<()> {
        if *self.fail_set.borrow() {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }
        self.sets.borrow_mut().push(mode);
        *self.mode.borrow_mut() = mode;
        Ok(())
    }
}

fn record() -> Option<(Tty, libc::c_int)> {
    decode(RECORD.with(std::cell::Cell::get))
}

/// SDL: the mode saved, `K_OFF`, the emergency cleanup registered; the
/// saved mode back on quit.
#[test]
fn the_keyboard_is_off_while_muted_and_its_mode_comes_back() {
    let mut io = FakeKbd::new(kd::K_UNICODE);
    let mut mute = KbdMute::new(Tty::Controlling, None);
    let registered = registrations();
    // not saved: nothing to mute
    mute.mute(&mut io);
    assert!(io.sets().is_empty());
    assert!(mute.save(&mut io));
    assert_eq!(mute.saved(), Some(kd::K_UNICODE));
    mute.mute(&mut io);
    assert_eq!(io.mode(), kd::K_OFF);
    assert!(mute.muted());
    assert_eq!(record(), Some((Tty::Controlling, kd::K_UNICODE)));
    assert_eq!(registrations(), registered + 1);
    // muting again changes nothing
    mute.mute(&mut io);
    assert_eq!(io.sets(), [kd::K_OFF]);
    mute.restore(&mut io);
    assert_eq!(io.mode(), kd::K_UNICODE);
    assert!(!mute.muted());
    assert_eq!(record(), None);
    // restoring again changes nothing
    mute.restore(&mut io);
    assert_eq!(io.sets(), [kd::K_OFF, kd::K_UNICODE]);
}

/// SDL saves whatever mode the keyboard has, and gives it back.
#[test]
fn any_saved_mode_comes_back() {
    let mut io = FakeKbd::new(K_XLATE);
    let mut mute = KbdMute::new(Tty::Vt(3), None);
    assert!(mute.save(&mut io));
    // (the keymap read in Unicode, as `SDL_EVDEV_kbd_init` does)
    io.set(kd::K_UNICODE).unwrap();
    mute.mute(&mut io);
    assert_eq!(record(), Some((Tty::Vt(3), K_XLATE)));
    mute.restore(&mut io);
    assert_eq!(io.mode(), K_XLATE);
}

/// Saved but not muted (the keymap read only): restoring gives the saved
/// mode back, with no record.
#[test]
fn a_saved_mode_comes_back_without_a_mute() {
    let mut io = FakeKbd::new(kd::K_UNICODE);
    let mut mute = KbdMute::new(Tty::Controlling, None);
    assert!(mute.save(&mut io));
    io.set(K_XLATE).unwrap();
    mute.restore(&mut io);
    assert_eq!(io.mode(), kd::K_UNICODE);
    assert_eq!(record(), None);
}

/// `KDGKBMODE` fails: not a console, nothing to mute.
#[test]
fn not_a_console_is_not_muted() {
    let mut io = FakeKbd::new(kd::K_UNICODE);
    *io.fail_get.borrow_mut() = true;
    let mut mute = KbdMute::new(Tty::Controlling, None);
    assert!(!mute.save(&mut io));
    mute.mute(&mut io);
    mute.restore(&mut io);
    assert!(io.sets().is_empty());
}

#[test]
fn a_refused_mute_leaves_no_record() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("kbd");
    let mut io = FakeKbd::new(kd::K_UNICODE);
    let mut mute = KbdMute::new(Tty::Vt(1), Some(marker.clone()));
    assert!(mute.save(&mut io));
    *io.fail_set.borrow_mut() = true;
    mute.mute(&mut io);
    assert!(!mute.muted());
    assert!(!marker.exists());
    assert_eq!(record(), None);
}

/// MiSTer: the marker holds the VT and the saved mode while muted.
#[test]
fn the_marker_notes_the_vt_while_muted() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("kbd");
    let mut io = FakeKbd::new(kd::K_UNICODE);
    let mut mute = KbdMute::new(Tty::Vt(1), Some(marker.clone()));
    assert!(mute.save(&mut io));
    mute.mute(&mut io);
    assert_eq!(fs::read_to_string(&marker).unwrap(), "1 3\n");
    mute.restore(&mut io);
    assert!(!marker.exists());
    // a mode that cannot be given back keeps it: the next start tries
    assert!(mute.save(&mut io));
    mute.mute(&mut io);
    *io.fail_set.borrow_mut() = true;
    mute.restore(&mut io);
    assert!(marker.exists());
    assert_eq!(record(), None);
}

/// SDL's `kbd_cleanup`: the saved mode back, once.
#[test]
fn the_emergency_cleanup_gives_the_saved_mode_back_once() {
    let mut io = FakeKbd::new(kd::K_UNICODE);
    let mut mute = KbdMute::new(Tty::Vt(2), None);
    take_emergency_set();
    emergency_restore();
    assert_eq!(take_emergency_set(), None, "nothing muted");
    assert!(mute.save(&mut io));
    mute.mute(&mut io);
    emergency_restore();
    assert_eq!(take_emergency_set(), Some((Tty::Vt(2), kd::K_UNICODE)));
    emergency_restore();
    assert_eq!(take_emergency_set(), None, "once");
}

#[test]
fn the_record_keeps_any_tty_and_mode() {
    for r in [
        (Tty::Controlling, 0),
        (Tty::Vt(0), kd::K_UNICODE),
        (Tty::Vt(63), kd::K_OFF),
        (Tty::Vt(u32::MAX - 2), -1),
    ] {
        assert_eq!(decode(encode(Some(r))), Some(r));
    }
    assert_eq!(decode(encode(None)), None);
}

#[test]
fn the_tty_path_is_built_without_allocating() {
    let mut buf = [0u8; 24];
    assert_eq!(Tty::Controlling.path(&mut buf), c"/dev/tty");
    assert_eq!(Tty::Vt(1).path(&mut buf), c"/dev/tty1");
    assert_eq!(Tty::Vt(0).path(&mut buf), c"/dev/tty0");
    assert_eq!(Tty::Vt(63).path(&mut buf), c"/dev/tty63");
    assert_eq!(Tty::Vt(u32::MAX).path(&mut buf), c"/dev/tty4294967295");
}

/// `SDL_GetStringBoolean`.
#[test]
fn sdl_s_hint_booleans() {
    assert!(!hint_bool(None, false));
    assert!(hint_bool(None, true));
    assert!(hint_bool(Some(""), true));
    assert!(!hint_bool(Some("0"), true));
    assert!(!hint_bool(Some("FaLsE"), true));
    assert!(hint_bool(Some("1"), false));
    assert!(hint_bool(Some("yes"), false));
}

/// MiSTer: a run killed while the keyboard was muted; the next start
/// gives the mode back if the keyboard is still off, and removes the
/// marker.
#[test]
fn a_killed_run_s_muted_keyboard_comes_back_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("kbd");
    let io = FakeKbd::new(kd::K_OFF);
    let opened = Rc::new(RefCell::new(None));
    let open = |vt| {
        *opened.borrow_mut() = Some(vt);
        Box::new(io.clone()) as Box<dyn KbdIo>
    };
    fs::write(&marker, "1 3\n").unwrap();
    recover_with(&marker, open);
    assert_eq!(*opened.borrow(), Some(1));
    assert_eq!(io.mode(), kd::K_UNICODE);
    assert!(!marker.exists());
    // the keyboard no longer off (someone set it since): left alone
    *io.mode.borrow_mut() = K_XLATE;
    fs::write(&marker, "1 3\n").unwrap();
    recover_with(&marker, |_| Box::new(io.clone()));
    assert_eq!(io.mode(), K_XLATE);
    assert!(!marker.exists());
    // a marker that does not parse: removed, nothing opened
    for bad in ["", "1", "1 3 4", "x 3", "-1 3", "1 99999999999"] {
        fs::write(&marker, bad).unwrap();
        recover_with(&marker, |_| panic!("opened for {bad:?}"));
        assert!(!marker.exists());
    }
    // no marker: nothing opened
    recover_with(&marker, |_| panic!("opened"));
}
