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
//! * a light gun without udev's gun rules (MiSTer Linux, a PC): the input
//!   device's `uevent` (`/sys/class/input/eventN/device/uevent`: its USB
//!   ids, name, `UNIQ` and absolute axes, one read), matched against the
//!   guns of Batocera's rules and Main_MiSTer's quirks
//!   ([`super::light_guns`]); read only for a node udev does not mark a
//!   gun, and not at all on a Batocera installation, which has the rules,
//!   see [`gun_node`].
//! * the parent: the device's sysfs directory and its ancestors, the first
//!   one whose `subsystem` is `bluetooth`, else `usb`
//!   (`udev_device_get_parent_with_subsystem_devtype`).
//! * the battery: a `power_supply` directory of the device's ancestors (the
//!   HID drivers of wireless pads register one there).
//!
//! Every function is called on demand (a hotplug, the controller menu),
//! never per frame. Tests point [`set_test_root`] at a fake tree.

use std::path::{Path, PathBuf};

use super::light_guns::{self, GunKind, GunMatch, InputDevice, MainQuirk};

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

#[cfg(test)]
thread_local! {
    /// How many nodes had their input device read (tests).
    static ID_READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// How many nodes had their input device read on this thread (tests): a
/// gun scan reads them only where Batocera's udev rules are missing.
#[cfg(test)]
pub(crate) fn id_read_count() -> u32 {
    ID_READS.with(std::cell::Cell::get)
}

/// The input device of an event node, from its `uevent` (one small read
/// of the kernel's text: USB ids, name, `UNIQ`, absolute axes).
fn input_device(devnode: &str) -> Option<InputDevice> {
    #[cfg(test)]
    ID_READS.with(|c| c.set(c.get() + 1));
    let uevent = class_dir(&root(), devnode)?.join("device/uevent");
    Some(InputDevice::parse(&std::fs::read_to_string(uevent).ok()?))
}

/// What makes an event node a light gun (see [`gun_node`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GunNode {
    /// udev marks it `ID_INPUT_GUN` (Batocera's rules), with whether it
    /// needs the Sinden border (`ID_INPUT_GUN_NEED_BORDERS`).
    Udev { need_borders: bool },
    /// A node of a gun of [`super::light_guns`] (its ids or name), without
    /// udev's gun rules: one of the raw nodes (keyboard, mouse, joystick)
    /// of the gun.
    Known(GunMatch),
}

impl GunNode {
    /// Whether the gun needs the Sinden border.
    #[must_use]
    pub fn need_borders(self) -> bool {
        match self {
            Self::Udev { need_borders } => need_borders,
            Self::Known(found) => found.family.need_borders,
        }
    }
}

/// Whether an event node belongs to a light gun, and how it is known
/// (Batocera's `ID_INPUT_GUN` and `ID_INPUT_GUN_NEED_BORDERS`).
///
/// Without Batocera's udev rules (MiSTer Linux, a PC; not on a Batocera
/// installation, whose rules merge a gun's raw nodes into one virtual
/// gun), a node whose input device is a gun of [`super::light_guns`] (by
/// Main_MiSTer's ids or Batocera's names) belongs to that gun: one small
/// read per node (its `uevent`), at a gun scan. A raw gun has several
/// such nodes: the gun manager keeps one gun per USB device
/// ([`usb_device`], [`GunMatch::aims`]).
///
/// A Batocera installation has the rules, so the devices are not read
/// there at all (an atomic load per node instead of a read, at every
/// scan).
#[must_use]
pub fn gun_node(devnode: &str) -> Option<GunNode> {
    if let Some(props) = udev_properties(devnode)
        && udev_flag(&props, "ID_INPUT_GUN")
    {
        return Some(GunNode::Udev {
            need_borders: udev_flag(&props, "ID_INPUT_GUN_NEED_BORDERS"),
        });
    }
    if crate::core::installation::is_batocera() {
        return None;
    }
    let device = input_device(devnode)?;
    light_guns::find(&device, crate::core::system_conf::get).map(GunNode::Known)
}

/// A gun Main_MiSTer sets up as a light gun: what it is, its quirk and
/// the USB vendor and product ids Main names its input maps after
/// (`input_<vid>_<pid>_v3.map`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainGun {
    pub kind: GunKind,
    pub quirk: MainQuirk,
    pub ids: (u16, u16),
}

/// The gun Main_MiSTer sees in an event node's device, if it gives it a
/// light gun quirk ([`GunMatch::main_quirk`]). One small read, made only
/// when asked (a light gun game launched on a MiSTer).
#[must_use]
pub fn main_gun(devnode: &str) -> Option<MainGun> {
    let device = input_device(devnode)?;
    let found = light_guns::find(&device, crate::core::system_conf::get)?;
    Some(MainGun {
        kind: found.family.kind,
        quirk: found.main_quirk()?,
        ids: (device.vendor, device.product),
    })
}

/// Whether an event node belongs to a light gun, and then whether it
/// needs the Sinden border ([`gun_node`]).
#[must_use]
pub fn gun(devnode: &str) -> Option<bool> {
    gun_node(devnode).map(GunNode::need_borders)
}

/// What orders, tints and names a gun ([`gun_identity`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GunIdentity {
    /// The gun's sysfs path, which orders the guns: `VIRTUAL_SYSPATH` (the
    /// device behind a virtual gun) when udev gives it, else the node's.
    pub syspath: String,
    /// `ID_INPUT_GUN_COLOR` (`red`, `blue`, `black`).
    pub color: Option<&'static str>,
    /// The name Batocera's virtual gun has for a raw Sinden, which tells
    /// the models apart (their own names do not).
    pub name: Option<&'static str>,
}

/// A gun's path, color and name, read once when the gun is found (udev's
/// entry of its node and, for a raw gun, its `uevent`).
#[must_use]
pub fn gun_identity(devnode: &str) -> GunIdentity {
    let root = root();
    let mut identity = GunIdentity::default();
    if let Some(dir) = class_dir(&root, devnode)
        && let Ok(real) = std::fs::canonicalize(dir)
    {
        identity.syspath = real.to_string_lossy().into_owned();
    }
    if let Some(props) = udev_properties(devnode)
        && udev_flag(&props, "ID_INPUT_GUN")
    {
        identity.color = udev_property(&props, "ID_INPUT_GUN_COLOR")
            .and_then(|color| ["red", "blue", "black"].into_iter().find(|c| *c == color));
        if let Some(path) = udev_property(&props, "VIRTUAL_SYSPATH").filter(|p| !p.is_empty()) {
            path.clone_into(&mut identity.syspath);
        }
    } else if let Some(device) = input_device(devnode)
        && light_guns::is_sinden_ids(device.vendor, device.product)
    {
        // Batocera's `virtual-sindenlightgun-add`
        let (name, color) = match device.product {
            0x0f01 => ("Sinden lightgun BLUE", Some("blue")),
            0x0f02 => ("Sinden lightgun RED", Some("red")),
            0x0f38 => ("Sinden lightgun BLACK", Some("black")),
            // another id for a second gun of the same color
            _ => ("Sinden lightgun P2", None),
        };
        identity.name = Some(name);
        identity.color = color;
    }
    identity
}

/// The USB device an event node belongs to: its sysfs directory (the
/// ancestor holding `idVendor`), the same for all the nodes of a device
/// (a gun's keyboard, mouse and joystick), and where the Sinden driver
/// finds the gun's serial port. Stats only, no read.
#[must_use]
pub fn usb_device(devnode: &str) -> Option<PathBuf> {
    let real = std::fs::canonicalize(class_dir(&root(), devnode)?).ok()?;
    real.ancestors()
        .find(|d| d.join("idVendor").is_file())
        .map(Path::to_path_buf)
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

    /// `eventN`'s input device directory (made by [`add_event`]), linked
    /// as the node's `device`.
    fn input_dir(root: &Path, n: u32) -> std::path::PathBuf {
        let event = std::fs::canonicalize(root.join(format!("sys/class/input/event{n}"))).unwrap();
        let input = event.parent().unwrap().to_path_buf();
        if !event.join("device").exists() {
            std::os::unix::fs::symlink(&input, event.join("device")).unwrap();
        }
        input
    }

    /// Sets `KEY=value` in `eventN`'s input device `uevent`.
    fn set_uevent(root: &Path, n: u32, key: &str, value: &str) {
        let path = input_dir(root, n).join("uevent");
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let prefix = format!("{key}=");
        let mut lines: Vec<String> = old
            .lines()
            .filter(|l| !l.starts_with(&prefix))
            .map(str::to_owned)
            .collect();
        lines.push(format!("{key}={value}"));
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    }

    /// Gives `eventN` (made by [`add_event`]) the USB ids of its input
    /// device (`PRODUCT=` of its `uevent`, as the kernel writes it) and
    /// its USB device (the port directory: all the nodes of a port).
    pub fn set_input_ids(root: &Path, n: u32, vendor: u16, product: u16) {
        set_uevent(root, n, "PRODUCT", &format!("3/{vendor:x}/{product:x}/111"));
        let input = input_dir(root, n);
        let port = input.ancestors().nth(3).unwrap();
        std::fs::write(port.join("idVendor"), format!("{vendor:04x}\n")).unwrap();
        std::fs::write(port.join("idProduct"), format!("{product:04x}\n")).unwrap();
    }

    /// Gives `eventN` (made by [`add_event`]) absolute X and Y axes, or
    /// none (`ABS=` of its input device's `uevent`).
    pub fn set_abs_xy(root: &Path, n: u32, abs_xy: bool) {
        set_uevent(root, n, "ABS", if abs_xy { "3" } else { "4" });
    }

    /// Gives `eventN` (made by [`add_event`]) its input device's name
    /// (`NAME=` of its `uevent`).
    pub fn set_name(root: &Path, n: u32, name: &str) {
        set_uevent(root, n, "NAME", &format!("\"{name}\""));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gun_is_udevs_or_known_by_its_ids_or_name() {
        let _lock = crate::core::test_lock::lock();
        let tree = tempfile::tempdir().unwrap();
        // Batocera's virtual gun, a plain gun, a raw Sinden (no rules), a pad
        fake::add_event(
            tree.path(),
            1,
            false,
            "usb1/1-1",
            "E:ID_INPUT_GUN=1\nE:ID_INPUT_GUN_NEED_BORDERS=1\n",
            None,
        );
        fake::add_event(
            tree.path(),
            2,
            false,
            "usb1/1-2",
            "E:ID_INPUT_GUN=1\n",
            None,
        );
        fake::add_event(tree.path(), 3, false, "usb1/1-3", "E:ID_INPUT=1\n", None);
        fake::set_input_ids(tree.path(), 3, 0x16c0, 0x0f38);
        fake::add_event(tree.path(), 4, false, "usb1/1-4", "E:ID_INPUT=1\n", None);
        fake::set_input_ids(tree.path(), 4, 0x16c0, 0x0487);
        // a GunCon 2 and an AE lightgun's node, by their ids and name
        fake::add_event(tree.path(), 5, false, "usb1/1-5", "E:ID_INPUT=1\n", None);
        fake::set_input_ids(tree.path(), 5, 0x0b9a, 0x016a);
        fake::add_event(tree.path(), 6, false, "usb1/1-6", "", None);
        fake::set_input_ids(tree.path(), 6, 0x2341, 0x8037);
        fake::set_name(tree.path(), 6, "Arduino LLC Arduino Micro Mouse");
        set_test_root(Some(tree.path().to_path_buf()));

        crate::core::installation::set_batocera_for_test(false);
        assert_eq!(gun("/dev/input/event1"), Some(true));
        assert_eq!(gun("/dev/input/event2"), Some(false));
        // a gun udev knows: no device read at all
        assert_eq!(id_read_count(), 0);
        assert_eq!(gun("/dev/input/event3"), Some(true));
        assert_eq!(gun("/dev/input/event4"), None);
        assert_eq!(gun("/dev/input/event5"), Some(false));
        assert_eq!(gun("/dev/input/event6"), Some(false));
        assert_eq!(gun("/dev/input/event9"), None);
        assert_eq!(id_read_count(), 5);
        // Batocera merges the raw nodes into its virtual gun, and its rules
        // mark it: no node's device is read there
        crate::core::installation::set_batocera_for_test(true);
        assert_eq!(gun("/dev/input/event3"), None);
        assert_eq!(gun("/dev/input/event5"), None);
        assert_eq!(gun("/dev/input/event1"), Some(true));
        assert_eq!(id_read_count(), 5);
        crate::core::installation::set_batocera_for_test(false);

        // the USB device groups a device's nodes; the axes pick the gun's
        let port =
            std::fs::canonicalize(tree.path().join("sys/devices/platform/usb1/1-3")).unwrap();
        assert_eq!(usb_device("/dev/input/event3"), Some(port));
        assert_eq!(usb_device("/dev/input/event1"), None);
        assert_eq!(usb_device("/dev/input/event9"), None);
        let aims = |n: u32| match gun_node(&format!("/dev/input/event{n}")) {
            Some(GunNode::Known(found)) => found.aims,
            other => panic!("{other:?}"),
        };
        assert!(!aims(3));
        fake::set_abs_xy(tree.path(), 3, true);
        assert!(aims(3));
        fake::set_abs_xy(tree.path(), 3, false);
        assert!(!aims(3));

        // what Main_MiSTer sets up: the GunCon and the Sinden, not the AE
        // lightgun (Main has no quirk for it) nor the pad
        assert_eq!(
            main_gun("/dev/input/event5"),
            Some(MainGun {
                kind: GunKind::GunCon2,
                quirk: MainQuirk::LightgunCrt,
                ids: (0x0b9a, 0x016a),
            })
        );
        assert_eq!(main_gun("/dev/input/event3").unwrap().kind, GunKind::Sinden);
        assert_eq!(main_gun("/dev/input/event6"), None);
        assert_eq!(main_gun("/dev/input/event4"), None);
        assert_eq!(main_gun("/dev/input/event9"), None);
        set_test_root(None);
    }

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
