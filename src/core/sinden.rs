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
    /// The key file's mode was warned about (once a run).
    mode_warned: bool,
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
        s.mode_warned = false;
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
        let path = key_file_path();
        warn_once_on_key_file_mode(&path);
        Ok((
            sinden_driver::keys::load(&path)?,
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

/// The keys are the user's: a key file other users of the board can read
/// is a leak (the handshake strings are what the gun answers to).
/// Returns the warning for such a file, `None` when only its owner can
/// read and write it, when it is not there, or when its mode cannot be
/// read. Never names the keys, only the file.
fn key_file_mode_warning(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let mode = std::fs::metadata(path).ok()?.mode() & 0o777;
    (mode & 0o077 != 0).then(|| {
        format!(
            "Sinden key file {} can be read by other users (mode {mode:04o}): chmod 600 it",
            path.display()
        )
    })
}

/// Logs [`key_file_mode_warning`] once a run.
fn warn_once_on_key_file_mode(path: &Path) {
    let Some(warning) = key_file_mode_warning(path) else {
        return;
    };
    if !STATE.with(|s| std::mem::replace(&mut s.borrow_mut().mode_warned, true)) {
        log::warn!("{warning}");
    }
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

    /// A key file of made-up keys of the right lengths (not the gun's),
    /// readable by its owner alone; returns the two values.
    fn write_test_keys(home: &TempHome) -> (String, String) {
        let dir = home.es_dir().join("sinden");
        std::fs::create_dir_all(&dir).unwrap();
        let k1: String = (0..73u8).map(|i| char::from(b'a' + i % 26)).collect();
        let k2: String = (0..70u8).map(|i| char::from(b'0' + i % 10)).collect();
        let path = dir.join("sinden.keys");
        std::fs::write(&path, format!("K1={k1}\nK2={k2}\n")).unwrap();
        set_mode(&path, 0o600);
        (k1, k2)
    }

    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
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
    fn a_key_file_other_users_can_read_is_warned_about() {
        let home = TempHome::new();
        write_test_keys(&home);
        let path = key_file_path();
        assert_eq!(key_file_mode_warning(&path), None);
        for mode in [0o640, 0o604, 0o666] {
            set_mode(&path, mode);
            let warning = key_file_mode_warning(&path).unwrap();
            assert!(
                warning.contains(&format!("{mode:04o}")) && warning.contains("chmod 600"),
                "{warning}"
            );
        }
        std::fs::remove_file(&path).unwrap();
        assert_eq!(key_file_mode_warning(&path), None);
    }

    /// The handshake's strings never reach the log (nor a message): only
    /// the file is named.
    #[test]
    fn the_keys_are_never_logged_and_the_mode_is_warned_about_once() {
        let home = TempHome::new();
        let (k1, k2) = write_test_keys(&home);
        set_mode(&key_file_path(), 0o644);
        set_test_spawner(Some(no_thread));
        let guns = [PathBuf::from("/sys/a")];

        crate::core::log::init();
        crate::core::log::open();
        assert_eq!(sync(&guns, Path::new("/")), None);
        sync(&[], Path::new("/"));
        assert_eq!(sync(&guns, Path::new("/")), None);
        crate::core::log::flush();
        let log = std::fs::read_to_string(crate::core::log::get_log_path()).unwrap_or_default();
        crate::core::log::close();

        assert_eq!(log.matches("chmod 600").count(), 1, "{log}");
        assert!(!log.contains(&k1) && !log.contains(&k2));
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
