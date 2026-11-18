//! What Batocera asks libudev about an input device (wheel and gun
//! properties, the USB or Bluetooth parent that orders the players), read
//! from sysfs and udev's database instead: no libudev, no enumeration of
//! every input device, only the files of the device asked about.
//!
//! * udev's properties of `/dev/input/eventN`: `/sys/class/input/eventN/dev`
//!   gives `major:minor`, and udev keeps the device's properties in
//!   `/run/udev/data/c<major>:<minor>` (`E:KEY=VALUE` lines). Batocera's
//!   own rules set `ID_INPUT_WHEEL`, `ID_INPUT_GUN` and
//!   `ID_INPUT_GUN_NEED_BORDERS`; without them (or without udev) nothing is
//!   found and the device is a plain pad.
//! * the parent: the device's sysfs directory and its ancestors, the first
//!   one whose `subsystem` is `bluetooth`, else `usb`
//!   (`udev_device_get_parent_with_subsystem_devtype`).
//! * the battery: a `power_supply` directory of the device's ancestors (the
//!   HID drivers of wireless pads register one there).
//!
//! Every function is called on demand (a hotplug, the controller menu),
//! never per frame. Tests point [`set_test_root`] at a fake tree.

use std::path::{Path, PathBuf};

#[cfg(test)]
thread_local! {
    static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Tests: the directory standing for `/` (`None`: a directory that does
/// not exist, so a test never reads the machine's devices).
#[cfg(test)]
pub(crate) fn set_test_root(root: Option<PathBuf>) {
    TEST_ROOT.with(|r| *r.borrow_mut() = root);
}

/// `/`, or the tests' fake tree.
fn root() -> PathBuf {
    #[cfg(test)]
    {
        TEST_ROOT
            .with(|r| r.borrow().clone())
            .unwrap_or_else(|| PathBuf::from("/nonexistent-test-root"))
    }
    #[cfg(not(test))]
    {
        PathBuf::from("/")
    }
}

/// `eventN` of `/dev/input/eventN` (Batocera only considers these nodes).
fn event_name(devnode: &str) -> Option<&str> {
    let name = devnode.strip_prefix("/dev/input/")?;
    (name.starts_with("event") && !name.contains('/')).then_some(name)
}

/// The sysfs directory of an event node (`/sys/class/input/eventN`).
fn class_dir(root: &Path, devnode: &str) -> Option<PathBuf> {
    Some(root.join("sys/class/input").join(event_name(devnode)?))
}

/// `/sys/class/input` (the event nodes' directory names).
pub fn class_input_dir() -> PathBuf {
    root().join("sys/class/input")
}

/// udev's database entry of an event node: its `E:KEY=VALUE` lines.
pub fn udev_properties(devnode: &str) -> Option<String> {
    let root = root();
    let dev = std::fs::read_to_string(class_dir(&root, devnode)?.join("dev")).ok()?;
    let data = root.join("run/udev/data").join(format!("c{}", dev.trim()));
    std::fs::read_to_string(data).ok()
}

/// The value of property `key` in udev's database entry `props`.
pub fn udev_property<'a>(props: &'a str, key: &str) -> Option<&'a str> {
    props.lines().find_map(|line| {
        let (k, v) = line.strip_prefix("E:")?.split_once('=')?;
        (k == key).then_some(v)
    })
}

/// Whether a property is set to `1` (Batocera compares the first
/// character: `strncmp(value, "1", 1)`).
pub fn udev_flag(props: &str, key: &str) -> bool {
    udev_property(props, key).is_some_and(|v| v.starts_with('1'))
}

/// `InputConfig::isWheel(path)`: udev gives the device `ID_INPUT_WHEEL=1`.
pub fn is_wheel(devnode: &str) -> bool {
    udev_properties(devnode).is_some_and(|p| udev_flag(&p, "ID_INPUT_WHEEL"))
}

/// The device's sysfs directory and its ancestors, from the device up.
fn ancestors(root: &Path, devnode: &str) -> Vec<PathBuf> {
    let Some(dir) = class_dir(root, devnode) else {
        return Vec::new();
    };
    let Ok(real) = std::fs::canonicalize(dir) else {
        return Vec::new();
    };
    let sys = std::fs::canonicalize(root.join("sys")).unwrap_or_else(|_| root.join("sys"));
    real.ancestors()
        .take_while(|p| p.starts_with(&sys) && *p != sys)
        .map(Path::to_path_buf)
        .collect()
}

/// The name of the subsystem of a sysfs device directory.
fn subsystem(dir: &Path) -> Option<String> {
    let link = std::fs::read_link(dir.join("subsystem")).ok()?;
    Some(link.file_name()?.to_string_lossy().into_owned())
}

/// `getDeviceParentSyspath(path)`: the sysfs path of the Bluetooth parent
/// of the device, else of its USB parent, else empty. It does not change
/// when the pad is plugged again in the same port (unlike `eventN`), so
/// Batocera sorts and remembers the players by it.
pub fn parent_sys_path(devnode: &str) -> String {
    let root = root();
    let chain = ancestors(&root, devnode);
    let find = |name: &str| {
        chain
            .iter()
            .find(|dir| subsystem(dir).as_deref() == Some(name))
    };
    let Some(parent) = find("bluetooth").or_else(|| find("usb")) else {
        return String::new();
    };
    // as `/sys/...`, whatever the root
    let sys = std::fs::canonicalize(root.join("sys")).unwrap_or_else(|_| root.join("sys"));
    match parent.strip_prefix(&sys) {
        Ok(rest) => format!("/sys/{}", rest.display()),
        Err(_) => parent.display().to_string(),
    }
}

/// The "level" of a charging battery: not shown (no level is below 0),
/// but a battery all the same.
pub const BATTERY_CHARGING: i32 = -2;

/// The battery level of the device, in percent, when its driver reports
/// one: `capacity`, else `capacity_level` (`Full` 100, `High` 75,
/// `Normal` 50, `Low` 25, `Critical` 5, as `batocera-padsinfo` and
/// Batocera's rounding of SDL's power levels). `None` for wired pads and
/// unknown levels; [`BATTERY_CHARGING`] for a battery whose `status` is
/// `Charging` (Batocera's `CheckPadsBatteryLevelComponent` makes the level
/// of a charging pad `-1`, which is not shown; here it stays known as a
/// battery, so its changes are still followed).
///
/// This is what Batocera's `batocera-padsinfo` reports (the
/// `power_supply` of the device an input node belongs to), read for the
/// node asked about instead of forking the script every 15 s.
pub fn battery_level(devnode: &str) -> Option<i32> {
    let root = root();
    for dir in ancestors(&root, devnode) {
        // not above the USB or Bluetooth device (the board's own supplies)
        if matches!(subsystem(&dir).as_deref(), Some("usb" | "bluetooth")) {
            break;
        }
        let Ok(entries) = std::fs::read_dir(dir.join("power_supply")) else {
            continue;
        };
        for entry in entries.flatten() {
            let supply = entry.path();
            // Batocera bug fixed: its check made a charging pad's level
            // -1 only when the number of pads had not changed since the
            // previous check, so a pad plugged in to charge showed a level
            if std::fs::read_to_string(supply.join("status"))
                .is_ok_and(|status| status.trim() == "Charging")
            {
                return Some(BATTERY_CHARGING);
            }
            if let Ok(capacity) = std::fs::read_to_string(supply.join("capacity"))
                && let Ok(level) = capacity.trim().parse::<i32>()
            {
                return Some(level.clamp(0, 100));
            }
            if let Ok(level) = std::fs::read_to_string(supply.join("capacity_level")) {
                match level.trim() {
                    "Full" => return Some(100),
                    "High" => return Some(75),
                    "Normal" => return Some(50),
                    "Low" => return Some(25),
                    "Critical" => return Some(5),
                    _ => {}
                }
            }
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod fake {
    //! A fake sysfs and udev database for tests.
    use std::path::Path;

    /// Adds `eventN` as a device of a USB (or Bluetooth) pad under `root`:
    /// `/sys/devices/<bus>/<port>/<hid>/input/inputN/eventN`, with udev's
    /// `props` and, when given, a battery `capacity`.
    pub fn add_event(
        root: &Path,
        n: u32,
        bluetooth: bool,
        port: &str,
        props: &str,
        capacity: Option<&str>,
    ) {
        let bus = if bluetooth { "bluetooth" } else { "usb" };
        let port_dir = root.join("sys/devices/platform").join(port);
        let hid = port_dir.join(format!("hid{n}"));
        let event = hid.join(format!("input/input{n}/event{n}"));
        std::fs::create_dir_all(&event).unwrap();
        std::fs::create_dir_all(root.join("sys/bus").join(bus)).unwrap();
        std::fs::create_dir_all(root.join("sys/class/input")).unwrap();
        std::fs::create_dir_all(root.join("run/udev/data")).unwrap();
        std::os::unix::fs::symlink(root.join("sys/bus").join(bus), port_dir.join("subsystem")).ok();
        std::os::unix::fs::symlink(&event, root.join(format!("sys/class/input/event{n}"))).unwrap();
        std::fs::write(event.join("dev"), format!("13:{}\n", 64 + n)).unwrap();
        std::fs::write(root.join(format!("run/udev/data/c13:{}", 64 + n)), props).unwrap();
        if let Some(capacity) = capacity {
            let supply = hid.join("power_supply/battery0");
            std::fs::create_dir_all(&supply).unwrap();
            std::fs::write(supply.join("capacity"), capacity).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties_parent_and_battery_of_an_event_node() {
        let tree = tempfile::tempdir().unwrap();
        fake::add_event(
            tree.path(),
            3,
            false,
            "usb1/1-1",
            "E:ID_INPUT=1\nE:ID_INPUT_WHEEL=1\nE:ID_INPUT_GUN=0\n",
            None,
        );
        fake::add_event(
            tree.path(),
            4,
            true,
            "bt/hci0",
            "E:ID_INPUT_GUN=1\nE:ID_INPUT_GUN_NEED_BORDERS=1\n",
            Some("80\n"),
        );
        set_test_root(Some(tree.path().to_path_buf()));

        let props = udev_properties("/dev/input/event3").unwrap();
        assert_eq!(udev_property(&props, "ID_INPUT_WHEEL"), Some("1"));
        assert!(!udev_flag(&props, "ID_INPUT_GUN"));
        assert!(is_wheel("/dev/input/event3"));
        assert!(!is_wheel("/dev/input/event4"));
        assert_eq!(
            parent_sys_path("/dev/input/event3"),
            "/sys/devices/platform/usb1/1-1"
        );
        assert_eq!(
            parent_sys_path("/dev/input/event4"),
            "/sys/devices/platform/bt/hci0"
        );
        assert_eq!(battery_level("/dev/input/event3"), None);
        assert_eq!(battery_level("/dev/input/event4"), Some(80));

        // a charging pad shows no level (Batocera's -1, but a battery), a full or
        // discharging one does
        let status = tree
            .path()
            .join("sys/devices/platform/bt/hci0/hid4/power_supply/battery0/status");
        std::fs::write(&status, "Charging\n").unwrap();
        assert_eq!(battery_level("/dev/input/event4"), Some(BATTERY_CHARGING));
        for other in ["Discharging\n", "Full\n", "Not charging\n"] {
            std::fs::write(&status, other).unwrap();
            assert_eq!(battery_level("/dev/input/event4"), Some(80));
        }

        // not an event node, or unknown
        assert!(udev_properties("/dev/input/js0").is_none());
        assert!(!is_wheel("0000@guid"));
        assert_eq!(parent_sys_path("/dev/input/event9"), "");
        assert_eq!(battery_level("/dev/input/event9"), None);
        set_test_root(None);
    }
}
