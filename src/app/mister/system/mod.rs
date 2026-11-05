//! Native MiSTer Linux system integration (not part of ES): the
//! foundations of the Batocera-style system menus described in
//! `docs/research/mister-system.md` ("Proposed design").
//!
//! Compiled only with the cargo feature `mister-system` (and in test
//! builds), and active only when [`enabled`] says so: MiSTer mode
//! (`MiSTer_fb` driver present) and the `MiSTerSystemMenus` setting on.
//!
//! Nothing here runs by itself. There is no thread, socket, timer or file
//! read until a system menu calls one of these APIs, and each menu closes
//! what it opened when it is popped:
//!
//! * [`worker`]: the per-menu worker thread that sleeps in `poll(2)` until
//!   one of its event sources (or the stop `eventfd`) is ready, and posts
//!   results the GUI picks up in `update()`.
//! * [`root_rw`]: temporary read-write remount of the read-only root
//!   (`/` is `linux/linux.img`, loop-mounted `ro`), reference-counted,
//!   restoring only what it changed.
//! * [`atomic`]: the strict atomic file writer (temporary file, `fsync`,
//!   `rename`, directory `fsync`) used for every system file.
//! * [`info`]: system information (versions, CPU, memory, storage,
//!   uptime, display...), read on demand.
//! * [`ini`]: `MiSTer.ini` as Main_MiSTer parses it (`cfg.cpp`), with its
//!   option table and the alternative INI files; read-only for now.
//! * [`input_map`]: controller mappings shared with Main_MiSTer (its
//!   binary `config/inputs/*.map` files, device ids, conversion from and
//!   to ES input configurations).
//! * [`net`]: network status (interfaces, addresses, link state, gateway,
//!   DNS) and a netlink listener for change events, opened only while a
//!   network menu is open.
//! * [`output`]: typed audio and video output settings of `MiSTer.ini`;
//!   [`ini`] also edits the file without reformatting it.
//! * [`timezone`], [`uboot`] (MAC address), [`storage`] (drives, eject,
//!   Main's storage switch), [`time`] (clock, NTP, RTC).
//! * [`services`], [`security`], [`cifs`], [`persist`]: services,
//!   passwords, network shares and the settings re-applied after Linux
//!   updates; [`input_map`]: controller mappings shared with Main.
//! * [`wpa`]: wpa_supplicant control client, first-time Wi-Fi configuration
//!   and daemon start, and the Wi-Fi menu's worker.
//! * [`netconfig`]: static IP, DNS and hostname (`dhcpcd.conf`, `hostname`,
//!   `hosts` and their `/media/fat/linux/` copies), dhcpcd reload.
//!
//! The volume mapping of this wave (ES's "SYSTEM VOLUME" onto Main's
//! `volume` FIFO command) lives in `src/app/volume_control.rs`; its
//! `Volume.dat` is read from [`main_root_dir`]`/config`.
//!
//! Every path is injectable through [`Roots`], so the tests run on fake
//! `/proc`, `/sys` and `/media/fat` trees.

pub mod atomic;
pub mod bluetooth;
pub mod cifs;
pub mod dbus;
pub mod info;
pub mod ini;
pub mod input_map;
pub mod net;
pub mod netconfig;
pub mod output;
pub mod persist;
pub mod root_rw;
pub mod security;
pub mod services;
pub mod storage;
pub mod time;
pub mod timezone;
pub mod uboot;
pub mod update;
pub mod worker;
pub mod wpa;

use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::app::mister::framebuffer;
use crate::core::settings;

/// The setting (in `es_settings.cfg`) that turns the system menus on.
pub const SETTING: &str = "MiSTerSystemMenus";

/// Whether the system menus are shown: MiSTer mode and the
/// [`SETTING`] on. The main menu calls this once when it is built (the
/// only cost when the setting is off). The framebuffer driver is detected
/// once per process ([`framebuffer::is_mister`]): one setting lookup per
/// call after that.
pub fn enabled() -> bool {
    settings::get_bool(SETTING) && framebuffer::is_mister()
}

/// Where the system files are. [`Roots::system`] is the real layout;
/// tests use [`Roots::under`] on a fake tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roots {
    /// `/`: `/MiSTer.version`, `/etc`.
    pub root: PathBuf,
    /// `/proc`.
    pub proc_dir: PathBuf,
    /// `/sys`.
    pub sys: PathBuf,
    /// `/media`: parent of `usbN` and `network`.
    pub media: PathBuf,
    /// `/media/fat`: the SD card (Main's `getStorageDir(0)`).
    pub media_fat: PathBuf,
}

impl Roots {
    /// The real MiSTer Linux layout.
    pub fn system() -> Self {
        Self {
            root: PathBuf::from("/"),
            proc_dir: PathBuf::from("/proc"),
            sys: PathBuf::from("/sys"),
            media: PathBuf::from("/media"),
            media_fat: PathBuf::from(super::paths::MEDIA_FAT),
        }
    }

    /// The same layout under `base` (`base/proc`, `base/sys`,
    /// `base/media/fat`...).
    pub fn under(base: &Path) -> Self {
        Self {
            root: base.to_path_buf(),
            proc_dir: base.join("proc"),
            sys: base.join("sys"),
            media: base.join("media"),
            media_fat: base.join("media/fat"),
        }
    }

    /// Maps an absolute path of the real layout (as found in
    /// `/proc/self/mounts`) into these roots.
    pub fn map(&self, absolute: &str) -> PathBuf {
        let rel = |prefix: &str| {
            absolute
                .strip_prefix(prefix)
                .filter(|rest| rest.is_empty() || rest.starts_with('/'))
                .map(|rest| rest.trim_start_matches('/'))
        };
        let join = |base: &Path, rest: &str| {
            if rest.is_empty() {
                base.to_path_buf()
            } else {
                base.join(rest)
            }
        };
        if let Some(rest) = rel(super::paths::MEDIA_FAT) {
            join(&self.media_fat, rest)
        } else if let Some(rest) = rel("/media") {
            join(&self.media, rest)
        } else if let Some(rest) = rel("/proc") {
            join(&self.proc_dir, rest)
        } else if let Some(rest) = rel("/sys") {
            join(&self.sys, rest)
        } else {
            join(&self.root, absolute.trim_start_matches('/'))
        }
    }
}

/// Number of USB storages Main considers for its root (`isUSBMounted`
/// checks `/media/usb0..3`).
const ROOT_USB_COUNT: usize = 4;

/// `EXT4_SUPER_MAGIC`: Main never uses an ext2/3/4 USB drive as its root.
const EXT4_SUPER_MAGIC: i64 = 0xEF53;

/// Main_MiSTer's root directory, `getRootDir()` (`file_io.cpp`): the SD
/// card, or `/media/usbN` when `config/device.bin` selects USB storage and
/// a USB drive is mounted. `MiSTer.ini`, `config/` (`Volume.dat`...) and
/// the cores are read from there.
///
/// `FindStorage` reads `device.bin` (an `int`, 4 bytes) from the SD card
/// and, when it is not 0, uses the first of `/media/usb0..3` that
/// `isPathMounted` accepts. If none is, Main waits up to 30 s, then falls
/// back to the SD card and writes 0 to `device.bin`; by the time
/// MiSTerStation runs, the file therefore says what Main uses.
pub fn main_root_dir(roots: &Roots) -> PathBuf {
    if read_device_bin(roots) != 0 {
        for n in 0..ROOT_USB_COUNT {
            let usb = roots.media.join(format!("usb{n}"));
            if is_path_mounted(&usb, &roots.media) {
                return usb;
            }
        }
    }
    roots.media_fat.clone()
}

/// `FileLoad(CONFIG_DIR"/device.bin", &device, sizeof(int))`: up to 4
/// bytes, little-endian, missing bytes 0.
fn read_device_bin(roots: &Roots) -> i32 {
    let mut bytes = [0u8; 4];
    if let Ok(data) = std::fs::read(roots.media_fat.join("config/device.bin")) {
        let n = data.len().min(4);
        bytes[..n].copy_from_slice(&data[..n]);
    }
    i32::from_le_bytes(bytes)
}

/// `isPathMounted(n)`: a directory on another device than `/media` that is
/// not ext2/3/4.
fn is_path_mounted(path: &Path, media: &Path) -> bool {
    let (Ok(file), Ok(parent)) = (std::fs::metadata(path), std::fs::metadata(media)) else {
        return false;
    };
    if !file.is_dir() {
        return false;
    }
    if file.dev() != parent.dev() || file.ino() == parent.ino() {
        return statfs_type(path).is_ok_and(|t| t != EXT4_SUPER_MAGIC);
    }
    false
}

/// `statfs(2)` `f_type`.
fn statfs_type(path: &Path) -> io::Result<i64> {
    let c = cstring(path)?;
    // SAFETY: `c` is a valid NUL-terminated path, `buf` a writable statfs.
    unsafe {
        let mut buf: libc::statfs = std::mem::zeroed();
        if libc::statfs(c.as_ptr(), &mut buf) != 0 {
            return Err(io::Error::last_os_error());
        }
        #[allow(clippy::unnecessary_cast)]
        Ok(buf.f_type as i64)
    }
}

/// A path as a C string.
pub(crate) fn cstring(path: &Path) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains a NUL byte"))
}

/// Reads a small text file (procfs, sysfs) whole; `None` when it cannot be
/// read. Trailing newlines are kept.
pub(crate) fn read_small(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Reads the first line of a small text file, without its newline.
pub(crate) fn read_line(path: &Path) -> Option<String> {
    let s = read_small(path)?;
    Some(s.lines().next().unwrap_or("").to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_map_real_paths_into_a_fake_tree() {
        let r = Roots::under(Path::new("/tmp/x"));
        assert_eq!(r.map("/media/fat"), PathBuf::from("/tmp/x/media/fat"));
        assert_eq!(
            r.map("/media/fat/cifs"),
            PathBuf::from("/tmp/x/media/fat/cifs")
        );
        assert_eq!(r.map("/media/usb0"), PathBuf::from("/tmp/x/media/usb0"));
        assert_eq!(r.map("/media/fatter"), PathBuf::from("/tmp/x/media/fatter"));
        assert_eq!(
            r.map("/proc/self/mounts"),
            PathBuf::from("/tmp/x/proc/self/mounts")
        );
        assert_eq!(
            r.map("/MiSTer.version"),
            PathBuf::from("/tmp/x/MiSTer.version")
        );
        let s = Roots::system();
        assert_eq!(s.map("/media/usb1"), PathBuf::from("/media/usb1"));
        assert_eq!(s.map("/etc/hostname"), PathBuf::from("/etc/hostname"));
    }

    #[test]
    fn main_root_is_the_sd_card_unless_device_bin_and_a_usb_drive() {
        let t = tempfile::tempdir().unwrap();
        let r = Roots::under(t.path());
        std::fs::create_dir_all(r.media_fat.join("config")).unwrap();
        std::fs::create_dir_all(r.media.join("usb0")).unwrap();
        // no device.bin
        assert_eq!(main_root_dir(&r), r.media_fat);
        // device.bin = 1 but usb0 is a plain directory on the same device
        std::fs::write(r.media_fat.join("config/device.bin"), 1i32.to_le_bytes()).unwrap();
        assert_eq!(read_device_bin(&r), 1);
        assert_eq!(main_root_dir(&r), r.media_fat);
        // short file: missing bytes are 0
        std::fs::write(r.media_fat.join("config/device.bin"), [2u8]).unwrap();
        assert_eq!(read_device_bin(&r), 2);
        std::fs::write(r.media_fat.join("config/device.bin"), [0u8; 4]).unwrap();
        assert_eq!(read_device_bin(&r), 0);
    }

    #[test]
    fn a_plain_directory_is_not_a_mount_point() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("usb0")).unwrap();
        assert!(!is_path_mounted(&t.path().join("usb0"), t.path()));
        assert!(!is_path_mounted(&t.path().join("usb1"), t.path()));
    }

    #[test]
    fn enabled_needs_the_setting() {
        let _lock = crate::core::test_lock::lock();
        settings::set_bool(SETTING, false);
        assert!(!enabled());
        // MiSTer mode faked: the setting decides
        framebuffer::set_test_is_mister(Some(true));
        assert!(!enabled());
        settings::set_bool(SETTING, true);
        assert!(enabled());
        framebuffer::set_test_is_mister(Some(false));
        assert!(!enabled());
        framebuffer::set_test_is_mister(None);
        settings::set_bool(SETTING, false);
    }
}
