use std::collections::VecDeque;
use std::sync::Mutex;

use super::*;
use crate::app::guis::gui_settings::test_util::Env;
use crate::app::guis::mister::system_screen::test_util::*;
use crate::app::hasher::cheevos::DiscId;
use crate::app::hasher::cheevos::console::{PLAYSTATION, SATURN};
use crate::app::mister::system::disc::layout::{Layout, TrackMode};
use crate::test_support::pump_until;

#[derive(Default)]
struct Fake {
    probes: Mutex<VecDeque<Probe>>,
    calls: Mutex<Vec<String>>,
    /// No system plays the discs.
    no_system: bool,
    play_error: Mutex<Option<PlayError>>,
    rip_error: Mutex<Option<RipError>>,
}

impl Fake {
    fn call(&self, c: String) {
        self.calls.lock().unwrap().push(c);
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl Backend for Fake {
    fn devices(&self) -> Vec<PathBuf> {
        vec![PathBuf::from("/dev/sr0")]
    }

    fn probe(&self, device: &Path) -> io::Result<Probe> {
        self.call(format!("probe {}", device.display()));
        Ok(self
            .probes
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Probe::NoDisc))
    }

    fn system_for(&self, disc: &Disc) -> Option<(DiscSystem, String)> {
        if self.no_system {
            return None;
        }
        let spec = MisterSpec {
            rbf: Some("_Console/PSX".into()),
            ..MisterSpec::default()
        };
        Some((
            DiscSystem {
                name: disc.systems()[0].to_owned(),
                folder: PathBuf::from("/media/fat/games/PSX"),
                spec,
                choice: GameChoice::default(),
            },
            disc.default_title(),
        ))
    }

    fn play(&self, disc: &Disc, system: &DiscSystem) -> Result<(), PlayError> {
        self.call(format!("play {} on {}", disc.stem(), system.name));
        self.play_error.lock().unwrap().take().map_or(Ok(()), Err)
    }

    fn rip(
        &self,
        disc: &Disc,
        rip: &Rip,
        _cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<PathBuf, RipError> {
        self.call(format!(
            "rip {} to {}",
            disc.stem(),
            rip.destination().display()
        ));
        progress(MB, 2 * MB);
        match self.rip_error.lock().unwrap().take() {
            Some(e) => Err(e),
            None => Ok(rip.cue_path()),
        }
    }

    fn reload(&self) {
        self.call("reload".into());
    }
}

fn game(console: u16, serial: &str, leadout: u32) -> Probe {
    Probe::Disc(Box::new(Disc {
        device: PathBuf::from("/dev/sr0"),
        layout: Layout::new(&[(1, 0, TrackMode::Mode2)], leadout).unwrap(),
        id: DiscId {
            console,
            serial: Some(serial.to_owned()),
            label: None,
            hash: None,
        },
    }))
}

fn start_fake(mode: Mode, fake: Fake, probes: Vec<Probe>) -> Arc<Fake> {
    settings::set_string(disc::SETTING, mode.as_setting());
    *fake.probes.lock().unwrap() = probes.into();
    let fake = Arc::new(fake);
    start_with(fake.clone());
    fake
}

fn idle() -> bool {
    with_state(|s| !s.scanning).unwrap_or(true)
}

/// A disc change uevent of `sr0`.
const MEDIA_CHANGE: &[u8] =
    b"change@/devices/x/block/sr0\0ACTION=change\0SUBSYSTEM=block\0DEVNAME=sr0\0DEVTYPE=disk\0DISK_MEDIA_CHANGE=1\0";

#[test]
fn off_nothing_is_looked_at() {
    let _env = Env::new();
    let fake = start_fake(
        Mode::Off,
        Fake::default(),
        vec![game(PLAYSTATION, "SLUS-00594", 100)],
    );
    assert!(!is_disc_change(MEDIA_CHANGE));
    assert!(!take_event());
    on_uevent();
    assert!(idle());
    assert!(fake.calls().is_empty());
    stop();
}

#[test]
fn disc_changes_of_optical_drives() {
    let _env = Env::new();
    let _fake = start_fake(Mode::Ask, Fake::default(), vec![]);
    pump_until(idle);
    assert!(is_disc_change(MEDIA_CHANGE));
    assert!(take_event());
    assert!(!take_event());
    assert!(is_disc_change(
        b"add@/x/sr1\0ACTION=add\0SUBSYSTEM=block\0DEVNAME=sr1\0DEVTYPE=disk\0"
    ));
    assert!(is_disc_change(
        b"change@/x/sr0\0ACTION=change\0SUBSYSTEM=block\0DEVNAME=sr0\0DISK_EJECT_REQUEST=1\0"
    ));
    // other devices, other changes
    for datagram in [
        &b"change@/x/sda\0ACTION=change\0SUBSYSTEM=block\0DEVNAME=sda\0DISK_MEDIA_CHANGE=1\0"[..],
        b"change@/x/sr0\0ACTION=change\0SUBSYSTEM=block\0DEVNAME=sr0\0",
        b"remove@/x/sr0\0ACTION=remove\0SUBSYSTEM=block\0DEVNAME=sr0\0",
        b"change@/x/sr0\0ACTION=change\0SUBSYSTEM=scsi\0DEVNAME=sr0\0DISK_MEDIA_CHANGE=1\0",
        b"add@/x/srx\0ACTION=add\0SUBSYSTEM=block\0DEVNAME=srx\0",
    ] {
        assert!(!is_disc_change(datagram));
    }
    take_event();
    stop();
}

#[test]
fn ask_offers_a_disc_once_while_it_stays() {
    let _env = Env::new();
    let fake = start_fake(
        Mode::Ask,
        Fake::default(),
        vec![game(PLAYSTATION, "SLUS-00594", 100)],
    );
    pump_until(|| top_message().is_some());
    assert_eq!(
        top_message().unwrap(),
        "PLAYSTATION DISC\nPlayStation disc SLUS-00594"
    );
    press_button("CANCEL");
    assert!(top_message().is_none());

    // the same disc again (queued uevents): not offered again
    *fake.probes.lock().unwrap() = vec![game(PLAYSTATION, "SLUS-00594", 100)].into();
    on_uevent();
    pump_until(|| idle() && fake.calls().len() == 2);
    assert!(top_message().is_none());

    // taken out, put back: offered again, and launched
    *fake.probes.lock().unwrap() = vec![Probe::NoDisc, game(PLAYSTATION, "SLUS-00594", 100)].into();
    on_uevent();
    pump_until(|| idle() && fake.calls().len() == 3);
    on_uevent();
    pump_until(|| top_message().is_some());
    press_button("LAUNCH");
    assert_eq!(fake.calls().last().unwrap(), "play SLUS-00594 on psx");
    stop();
}

#[test]
fn auto_launches_and_errors_are_shown() {
    let _env = Env::new();
    let fake = Fake::default();
    *fake.play_error.lock().unwrap() = Some(PlayError::Serve("no FUSE".into()));
    let fake = start_fake(Mode::Auto, fake, vec![game(SATURN, "T-12705H", 100)]);
    pump_until(|| top_message().is_some());
    assert_eq!(fake.calls()[1], "play T-12705H on saturn");
    assert_eq!(top_message().unwrap(), "THE DISC CANNOT BE READ:\nno FUSE");
    press_button("OK");

    // a missing core
    *fake.play_error.lock().unwrap() = Some(PlayError::Launch(mister::MisterError::CoreNotFound(
        "_Console/Saturn".into(),
    )));
    *fake.probes.lock().unwrap() = vec![game(SATURN, "T-1", 101)].into();
    on_uevent();
    pump_until(|| top_message().is_some());
    assert_eq!(top_message().unwrap(), "CORE IS MISSING");
    press_button("OK");

    // turned off: forgotten, and the changes dropped
    set_mode(Mode::Off);
    assert_eq!(settings::get_string(disc::SETTING), "off");
    assert!(!is_disc_change(MEDIA_CHANGE));
    // on again: the drives are looked at
    *fake.probes.lock().unwrap() = vec![Probe::Unknown(7)].into();
    let before = fake.calls().len();
    set_mode(Mode::Ask);
    pump_until(|| idle() && fake.calls().len() == before + 1);
    assert!(top_message().is_none());
    stop();
}

#[test]
fn no_system_for_the_disc() {
    let _env = Env::new();
    let fake = Fake {
        no_system: true,
        ..Fake::default()
    };
    let fake = start_fake(Mode::Ask, fake, vec![game(PLAYSTATION, "SLUS-00594", 100)]);
    pump_until(|| idle() && fake.calls().len() == 1);
    window::update(16);
    assert!(top_message().is_none());
    stop();
}

#[test]
fn copy_to_library() {
    let _env = Env::new();
    let fake = start_fake(
        Mode::Ask,
        Fake::default(),
        vec![game(PLAYSTATION, "SLUS-00594", 100)],
    );
    pump_until(|| top_message().is_some());
    press_button("COPY TO LIBRARY");
    pump_until(|| fake.calls().contains(&"reload".to_owned()));
    assert_eq!(
        fake.calls()[1],
        "rip SLUS-00594 to /media/fat/games/PSX/PlayStation disc SLUS-00594"
    );

    // a failed copy says why
    *fake.rip_error.lock().unwrap() = Some(RipError::NoSpace {
        needed: 700 * MB,
        available: 10 * MB,
    });
    *fake.probes.lock().unwrap() = vec![Probe::NoDisc, game(PLAYSTATION, "SLUS-00594", 100)].into();
    on_uevent();
    pump_until(idle);
    on_uevent();
    pump_until(|| top_message().is_some());
    press_button("COPY TO LIBRARY");
    pump_until(|| top_message().is_some_and(|m| m.starts_with("NOT ENOUGH FREE SPACE")));
    assert_eq!(
        top_message().unwrap(),
        "NOT ENOUGH FREE SPACE TO COPY THIS DISC: 700 MB NEEDED, 10 MB AVAILABLE."
    );
    press_button("OK");
    stop();
}

#[test]
fn messages_of_a_failed_copy() {
    let _env = Env::new();
    assert_eq!(
        progress_text(280 * MB, 663 * MB),
        "COPYING THE DISC 42% (280 / 663 MB)"
    );
    assert_eq!(progress_text(0, 0), "COPYING THE DISC 100% (0 / 0 MB)");
    assert_eq!(
        error_text(&RipError::Exists(PathBuf::from("/g/PSX/Game"))),
        "\"Game\" IS ALREADY IN THE LIBRARY."
    );
    assert_eq!(
        error_text(&RipError::Read {
            lba: 1234,
            error: io::Error::from_raw_os_error(libc::EIO),
        }),
        format!(
            "THE DISC COULD NOT BE READ AT SECTOR 1234:\n{}",
            io::Error::from_raw_os_error(libc::EIO)
        )
    );
    assert!(
        error_text(&RipError::Io {
            what: "write x".into(),
            error: io::Error::from_raw_os_error(libc::ENOSPC),
        })
        .starts_with("THE DISC COULD NOT BE COPIED:\nwrite x: ")
    );
    assert_eq!(error_text(&RipError::Cancelled), "COPY CANCELLED");
}

#[test]
fn a_scan_ending_after_off_is_forgotten() {
    let _env = Env::new();
    let fake = start_fake(Mode::Ask, Fake::default(), vec![]);
    pump_until(|| idle() && fake.calls().len() == 1);
    set_mode(Mode::Off);
    on_probe(game(PLAYSTATION, "SLUS-00594", 100));
    assert_eq!(with_state(|s| s.offered), Some(None));
    // on again with the same disc in the drive: offered
    *fake.probes.lock().unwrap() = vec![game(PLAYSTATION, "SLUS-00594", 100)].into();
    set_mode(Mode::Ask);
    pump_until(|| top_message().is_some());
    press_button("CANCEL");
    stop();
}
