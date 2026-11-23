//! Native Sinden light gun driver (not part of ES; Batocera's
//! EmulationStation relies on Sinden's own driver, run as a service).
//!
//! The driver itself is the `sinden-driver` crate (a private git
//! dependency, see `docs/porting/sinden.md`): the serial link, the V4L2
//! camera, the border detection and the aim, one thread per gun. This
//! module is MiSTerStation's integration: where the key file and the
//! configuration are (under the ES folder), the driver threads following
//! the gun manager's scans, and the message shown when the key file is
//! not usable.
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

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use sinden_driver::{Config, KeyError, Keys, Service};

#[derive(Default)]
struct State {
    /// Created at the first Sinden.
    service: Option<Service>,
    /// The key file's error was shown (once a run).
    key_error_shown: bool,
    #[cfg(test)]
    spawner: Option<sinden_driver::Spawner>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// `~/.emulationstation/sinden/sinden.keys`: the handshake's strings,
/// which the user provides (see `docs/porting/sinden.md`).
#[must_use]
pub fn key_file_path() -> PathBuf {
    PathBuf::from(crate::core::paths::user_es()).join("sinden/sinden.keys")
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
        s.key_error_shown = false;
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
/// for each new gun. Returns a message to show when a driver cannot
/// start (no usable key file), once a run.
pub fn sync(present: &[PathBuf], root: &Path) -> Option<String> {
    // taken out of the state: stopping a driver joins its thread
    let service = STATE.with(|s| s.borrow_mut().service.take());
    if service.is_none() && present.is_empty() {
        return None;
    }
    let mut service = service.unwrap_or_else(new_service);
    let setup = || -> Result<(Keys, Config), KeyError> {
        Ok((
            sinden_driver::keys::load(&key_file_path())?,
            Config::load(&config_path()),
        ))
    };
    let result = service.sync(present, root, setup);
    STATE.with(|s| s.borrow_mut().service = Some(service));
    let error = result.err()?;
    log::error!("{error}");
    let first = STATE.with(|s| !std::mem::replace(&mut s.borrow_mut().key_error_shown, true));
    first.then(|| error.to_string())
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

    /// A key file of made-up keys of the right lengths (not the gun's).
    fn write_test_keys(home: &TempHome) {
        let dir = home.es_dir().join("sinden");
        std::fs::create_dir_all(&dir).unwrap();
        let k1: String = (0..73u8).map(|i| char::from(b'a' + i % 26)).collect();
        let k2: String = (0..70u8).map(|i| char::from(b'0' + i % 10)).collect();
        std::fs::write(dir.join("sinden.keys"), format!("K1={k1}\nK2={k2}\n")).unwrap();
    }

    #[test]
    fn the_files_are_under_the_es_folder() {
        let home = TempHome::new();
        assert_eq!(key_file_path(), home.es_dir().join("sinden/sinden.keys"));
        assert_eq!(config_path(), home.es_dir().join("sinden/sinden.config"));
    }

    #[test]
    fn nothing_is_created_while_no_sinden_is_plugged() {
        let _home = TempHome::new();
        set_test_spawner(Some(no_thread));
        assert_eq!(sync(&[], Path::new("/")), None);
        assert!(STATE.with(|s| s.borrow().service.is_none()));
        set_test_spawner(None);
    }

    #[test]
    fn without_a_key_file_nothing_starts_and_it_is_said_once() {
        let _home = TempHome::new();
        set_test_spawner(Some(no_thread));
        let guns = [PathBuf::from("/sys/devices/usb1/1-1")];
        let message = sync(&guns, Path::new("/")).unwrap();
        assert!(message.contains("sinden.keys") && message.contains("stays off"));
        assert!(driven().is_empty());
        assert_eq!(sync(&guns, Path::new("/")), None);
        assert!(driven().is_empty());
        set_test_spawner(None);
    }

    #[test]
    fn drivers_follow_the_guns_present() {
        let home = TempHome::new();
        write_test_keys(&home);
        set_test_spawner(Some(no_thread));
        let (a, b, c) = (
            PathBuf::from("/sys/a"),
            PathBuf::from("/sys/b"),
            PathBuf::from("/sys/c"),
        );
        assert_eq!(sync(&[a.clone(), b.clone()], Path::new("/")), None);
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
    fn a_real_driver_thread_stops_with_its_gun() {
        // no serial port in this tree: the thread looks for one until
        // stopped, and stopping joins it at once
        let home = TempHome::new();
        write_test_keys(&home);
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
