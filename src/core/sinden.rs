//! Native Sinden light gun driver (not part of ES; Batocera's
//! EmulationStation relies on Sinden's own driver, run as a service).
//!
//! The driver itself is the private `sinden-driver` crate (see
//! `docs/porting/sinden.md`): the serial link, the V4L2
//! camera, the border detection and the aim, one thread per gun. This
//! module is MiSTerStation's integration: where the configuration is
//! (under the ES folder) and the driver threads following the gun
//! manager's scans.
//!
//! # Lifecycle
//!
//! Nothing runs while no Sinden is plugged: the gun manager's scan
//! (start, hotplug) recognises a Sinden by its USB identifiers and calls
//! [`sync`] with the guns present; the driver's service is created then,
//! a driver thread is started per new gun (two at most) and stopped (its
//! stop event, then joined) when its gun goes. The threads are not
//! stopped when a game starts: the games need the gun. A thread that
//! ended (handshake refused, camera missing) is not restarted until its
//! gun is plugged again.
//!
//! # Joystick mode on a MiSTer
//!
//! On a MiSTer the guns are driven in joystick mode (`Joystick` = 1)
//! unless the user's file sets `Joystick`: Main_MiSTer's input maps for a
//! Sinden (`mister::light_gun`) and MrLightgun's MiSTer guide assume it.
//! Elsewhere the file (or Sinden's default, mouse mode) decides; a
//! Batocera installation never starts this driver. The mode each gun was
//! started in ([`mode`]) keys the Main_MiSTer maps of a light gun launch
//! (`gun_manager::main_guns`).

use std::cell::RefCell;
use std::convert::Infallible;
use std::path::{Path, PathBuf};

use sinden_driver::config::GunSettings;
use sinden_driver::{Config, MAX_GUNS, Service};

use crate::core::input_manager::light_guns::SindenMode;

#[derive(Default)]
struct State {
    /// Created at the first Sinden.
    service: Option<Service>,
    /// The mode each driven gun was started in (its USB device), from the
    /// configuration read when it started.
    modes: Vec<(PathBuf, SindenMode)>,
    #[cfg(test)]
    spawner: Option<sinden_driver::Spawner>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// `~/.emulationstation/sinden/sinden.config`: Sinden's
/// `LightgunMono.exe.config` format.
#[must_use]
pub fn config_path() -> PathBuf {
    PathBuf::from(crate::core::paths::user_es()).join("sinden/sinden.config")
}

/// Tests: starts drivers with `spawner` instead of threads.
#[cfg(test)]
pub(crate) fn set_test_spawner(spawner: Option<sinden_driver::Spawner>) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.spawner = spawner;
        s.service = None;
        s.modes.clear();
    });
}

/// Tests: the guns whose driver was started and whose gun is still
/// present, with their player.
#[cfg(test)]
pub(crate) fn driven() -> Vec<(PathBuf, usize)> {
    STATE
        .with(|s| s.borrow().service.as_ref().map(Service::driven))
        .unwrap_or_default()
}

/// Follows the Sinden guns present (their USB devices, `root` standing
/// for `/` in sysfs): stops the drivers of the guns gone and starts one
/// for each new gun.
pub fn sync(present: &[PathBuf], root: &Path) {
    // taken out of the state: stopping a driver joins its thread
    let service = STATE.with(|s| s.borrow_mut().service.take());
    if service.is_none() && present.is_empty() {
        return;
    }
    let mut service = service.unwrap_or_else(new_service);
    let before = service.driven();
    // each player's mode, when the configuration is read (a new gun)
    let mut joystick: Option<[bool; MAX_GUNS]> = None;
    let Ok(()) = service.sync(present, root, || {
        let config = load_config(&config_path(), crate::app::mister::framebuffer::is_mister());
        joystick = Some(std::array::from_fn(|player| {
            GunSettings::from_config(&config, player).joystick
        }));
        Ok::<_, Infallible>(config)
    });
    let driven = service.driven();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.modes
            .retain(|(gun, _)| driven.iter().any(|(g, _)| g == gun));
        if let Some(joystick) = joystick {
            for (gun, player) in driven.iter().filter(|d| !before.contains(d)) {
                let mode = if joystick[*player] {
                    SindenMode::Joystick
                } else {
                    SindenMode::MouseKeyboard
                };
                log::info!("Sinden gun {}: {mode:?} mode", player + 1);
                s.modes.push((gun.clone(), mode));
            }
        }
        s.service = Some(service);
    });
}

/// The mode the driver set on the Sinden whose USB device is `usb`, while
/// it drives it (`None` otherwise).
#[must_use]
pub fn mode(usb: &Path) -> Option<SindenMode> {
    STATE.with(|s| {
        s.borrow()
            .modes
            .iter()
            .find(|(gun, _)| gun == usb)
            .map(|&(_, mode)| mode)
    })
}

/// The drivers' configuration: the file at `path`, in joystick mode on a
/// MiSTer (`mister`) unless the file sets `Joystick`.
fn load_config(path: &Path, mister: bool) -> Config {
    let mut config = Config::load(path);
    if mister && config.own("Joystick").is_none() {
        config.set("Joystick", "1");
    }
    config
}

fn new_service() -> Service {
    #[cfg(test)]
    if let Some(spawner) = STATE.with(|s| s.borrow().spawner) {
        return Service::with_spawner(spawner);
    }
    Service::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempHome;

    fn no_thread(_job: sinden_driver::Job) -> Option<std::thread::JoinHandle<()>> {
        None
    }

    #[test]
    fn the_configuration_is_under_the_es_folder() {
        let home = TempHome::new();
        assert_eq!(config_path(), home.es_dir().join("sinden/sinden.config"));
    }

    #[test]
    fn joystick_mode_by_default_on_a_mister_only() {
        use sinden_driver::config::GunSettings;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sinden.config");
        let joystick = |mister: bool| {
            let c = load_config(&path, mister);
            (
                GunSettings::from_config(&c, 0).joystick,
                GunSettings::from_config(&c, 1).joystick,
            )
        };
        // no file: joystick mode on a MiSTer, Sinden's mouse mode elsewhere
        assert_eq!(joystick(true), (true, true));
        assert_eq!(joystick(false), (false, false));
        // the user's value is kept
        let write = |keys: &str| {
            std::fs::write(&path, format!("<appSettings>{keys}</appSettings>")).unwrap();
        };
        write(r#"<add key="Joystick" value="0" />"#);
        assert_eq!(joystick(true), (false, false));
        write(r#"<add key="Joystick" value="1" />"#);
        assert_eq!(joystick(false), (true, true));
        // an empty value is unset; the second gun's own key is kept
        write(r#"<add key="Joystick" value="" /><add key="JoystickP2" value="0" />"#);
        assert_eq!(joystick(true), (true, false));
    }

    #[test]
    fn nothing_is_created_while_no_sinden_is_plugged() {
        let _home = TempHome::new();
        set_test_spawner(Some(no_thread));
        sync(&[], Path::new("/"));
        assert!(STATE.with(|s| s.borrow().service.is_none()));
        set_test_spawner(None);
    }

    #[test]
    fn drivers_follow_the_guns_present() {
        let _home = TempHome::new();
        set_test_spawner(Some(no_thread));
        let (a, b, c) = (
            PathBuf::from("/sys/a"),
            PathBuf::from("/sys/b"),
            PathBuf::from("/sys/c"),
        );
        sync(&[a.clone(), b.clone()], Path::new("/"));
        assert_eq!(driven(), [(a.clone(), 0), (b.clone(), 1)]);
        // a third gun is not driven; the first one goes
        sync(&[a.clone(), b.clone(), c.clone()], Path::new("/"));
        assert_eq!(driven().len(), 2);
        sync(std::slice::from_ref(&b), Path::new("/"));
        assert_eq!(driven(), [(b.clone(), 1)]);
        // a new gun takes the free player
        sync(&[b.clone(), c.clone()], Path::new("/"));
        assert_eq!(driven(), [(b, 1), (c, 0)]);
        sync(&[], Path::new("/"));
        assert!(driven().is_empty());
        set_test_spawner(None);
    }

    #[test]
    fn each_gun_s_mode_is_the_one_its_driver_started_in() {
        let home = TempHome::new();
        set_test_spawner(Some(no_thread));
        let dir = home.es_dir().join("sinden");
        std::fs::create_dir_all(&dir).unwrap();
        // player 1 in mouse mode, player 2 in joystick mode
        std::fs::write(
            dir.join("sinden.config"),
            r#"<appSettings><add key="Joystick" value="0" /><add key="JoystickP2" value="1" /></appSettings>"#,
        )
        .unwrap();
        let (a, b) = (PathBuf::from("/sys/a"), PathBuf::from("/sys/b"));
        assert_eq!(mode(&a), None);
        sync(&[a.clone(), b.clone()], Path::new("/"));
        assert_eq!(mode(&a), Some(SindenMode::MouseKeyboard));
        assert_eq!(mode(&b), Some(SindenMode::Joystick));
        // a changed file applies to the guns started after it
        std::fs::write(
            dir.join("sinden.config"),
            r#"<appSettings><add key="Joystick" value="1" /></appSettings>"#,
        )
        .unwrap();
        sync(std::slice::from_ref(&b), Path::new("/"));
        assert_eq!(mode(&a), None);
        assert_eq!(mode(&b), Some(SindenMode::Joystick));
        sync(&[a.clone(), b.clone()], Path::new("/"));
        assert_eq!(mode(&a), Some(SindenMode::Joystick));
        sync(&[], Path::new("/"));
        assert_eq!((mode(&a), mode(&b)), (None, None));
        set_test_spawner(None);
    }

    #[test]
    fn a_real_driver_thread_stops_with_its_gun() {
        // no serial port in this tree: the thread looks for one until
        // stopped, and stopping joins it at once
        let _home = TempHome::new();
        set_test_spawner(None);
        let root = tempfile::tempdir().unwrap();
        let gun = [PathBuf::from("/sys/none")];
        sync(&gun, root.path());
        assert_eq!(driven().len(), 1);
        let start = std::time::Instant::now();
        sync(&[], root.path());
        assert!(driven().is_empty());
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
    }
}
