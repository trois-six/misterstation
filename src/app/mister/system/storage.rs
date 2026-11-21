//! Drives: the list the storage menu shows, ejecting a drive, mount
//! events, and Main_MiSTer's SD/USB storage switch.
//!
//! * [`drives`]: the SD card, the USB drives `usbmount` mounts on
//!   `/media/usb0..7`, and the network shares on `/media/fat/cifs*` and
//!   `/media/network`, from `/proc/self/mounts`, with their size
//!   (`statvfs`: on a network share it goes to the server, so call it on
//!   the menu's worker).
//! * [`DriveMonitor`]: what the storage menu opens: a worker that posts
//!   the list, then sleeps in `poll(POLLPRI)` on `/proc/self/mounts` (the
//!   kernel flags it when a mount is added or removed) and posts a new
//!   list after each change. One fd, no uevent socket, no timer.
//! * [`eject`]: `sync()` then `umount2()`; refuses the SD card and the
//!   drive Main uses as its root (unmounting it would break Main), and
//!   reports a busy drive (a file is open on it). An ejected game drive's
//!   merge is forgotten, as Batocera's eject does.
//! * [`main_storage`] and [`switch_main_storage`]: Main's System Settings
//!   "Storage: SD card / USB" and "Switch to USB / SD card"
//!   (`setStorage` in `file_io.cpp`): write the 4-byte `int` of
//!   `/media/fat/config/device.bin`, then reload the menu core
//!   (`load_core menu.rbf`), which restarts Main; Main then looks for its
//!   root (`FindStorage`) and reads `MiSTer.ini`, `config/` and the cores
//!   from the USB drive. MiSTerStation takes the screen back as after a
//!   core.
//!
//! Cost: nothing until the storage menu opens; then one thread, one fd on
//! `/proc/self/mounts` (re-read, 1 to 2 KB from RAM, only when it
//! changes), one `statvfs` per drive per change. A switch writes 4 bytes.

use std::fs::File;
use std::io::{self, Read, Seek};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};

use super::info::{MountEntry, StorageKind, parse_mounts};
use super::worker::{Ready, Source, Waker, Worker};
use super::{Roots, main_root_dir};
use crate::app::mister::command::{Command, CommandWriter};
use crate::app::mister::game_drives;
use crate::app::mister::{MisterError, paths};

/// Main's storage setting, under the SD card (`CONFIG_DIR"/device.bin"`,
/// always read and written with the SD card as root).
pub const DEVICE_BIN: &str = "config/device.bin";

/// The menu core Main reloads after a storage switch.
pub const MENU_RBF: &str = "menu.rbf";

/// Number of USB drives Main considers for its root (`isUSBMounted`).
const ROOT_USB_COUNT: usize = 4;

/// One drive of the storage menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    pub kind: StorageKind,
    /// Mount point in the real layout (`/media/usb0`).
    pub mount_point: String,
    /// Mounted device or share (`/dev/sda1`, `//nas/games`).
    pub source: String,
    /// File system (`exfat`, `vfat`, `cifs`...).
    pub fs_type: String,
    /// Size and free space (`f_bsize * f_bavail`, as Main shows it);
    /// `None` when `statvfs` failed (a share whose server is gone).
    pub space: Option<(u64, u64)>,
    /// Main's root (`getRootDir()`): never ejected.
    pub main_root: bool,
}

impl Drive {
    /// Whether the storage menu offers to eject it: USB drives and
    /// network shares, except Main's root.
    pub fn ejectable(&self) -> bool {
        self.kind != StorageKind::Sd && !self.main_root
    }
}

/// The kind of a mount point the storage menu shows: `/media/fat`,
/// `/media/usbN`, `/media/network`, `/media/fat/cifs*`.
pub fn drive_kind(mount_point: &str) -> Option<StorageKind> {
    let usb = mount_point
        .strip_prefix("/media/usb")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()));
    if mount_point == paths::MEDIA_FAT {
        Some(StorageKind::Sd)
    } else if usb {
        Some(StorageKind::Usb)
    } else if mount_point == "/media/network"
        || mount_point
            .strip_prefix("/media/fat/")
            .is_some_and(|rest| rest.starts_with("cifs") && !rest.contains('/'))
    {
        Some(StorageKind::Network)
    } else {
        None
    }
}

/// The drives of a `/proc/self/mounts` text, in mount order, without
/// `statvfs`: the SD card first, then each USB drive and share once (the
/// last mount on a mount point is the visible one).
pub fn mounted_drives(mounts: &str) -> Vec<(StorageKind, MountEntry)> {
    let entries = parse_mounts(mounts);
    let mut out: Vec<(StorageKind, MountEntry)> = Vec::new();
    for (i, m) in entries.iter().enumerate() {
        let Some(kind) = drive_kind(&m.mount_point) else {
            continue;
        };
        let hidden = entries[i + 1..]
            .iter()
            .any(|later| later.mount_point == m.mount_point);
        if !hidden {
            out.push((kind, m.clone()));
        }
    }
    out.sort_by_key(|(kind, _)| *kind != StorageKind::Sd);
    out
}

/// `statvfs`: total and available bytes.
pub(super) fn space(path: &Path) -> io::Result<(u64, u64)> {
    let buf = rustix::fs::statvfs(path)?;
    let (frsize, bsize) = (buf.f_frsize, buf.f_bsize);
    Ok((
        buf.f_blocks
            .saturating_mul(if frsize != 0 { frsize } else { bsize }),
        buf.f_bavail.saturating_mul(bsize),
    ))
}

fn read_mounts(roots: &Roots) -> String {
    std::fs::read_to_string(roots.proc_dir.join("self/mounts")).unwrap_or_default()
}

/// The drives, from a `/proc/self/mounts` text (see [`mounted_drives`]),
/// with their space. Blocks on unreachable shares: call it on a worker.
pub fn drives_from(roots: &Roots, mounts: &str) -> Vec<Drive> {
    let root = main_root_dir(roots);
    mounted_drives(mounts)
        .into_iter()
        .map(|(kind, m)| {
            let path = roots.map(&m.mount_point);
            Drive {
                kind,
                space: space(&path).ok(),
                main_root: path == root,
                mount_point: m.mount_point,
                source: m.source,
                fs_type: m.fs_type,
            }
        })
        .collect()
}

/// The drives now (reads `/proc/self/mounts`).
pub fn drives(roots: &Roots) -> Vec<Drive> {
    drives_from(roots, &read_mounts(roots))
}

/// `/proc/self/mounts`, opened to be polled: `POLLPRI` (with `POLLERR`)
/// when the mount table changed since the last poll.
pub struct MountWatch {
    file: File,
    text: String,
}

impl MountWatch {
    pub fn open(roots: &Roots) -> io::Result<Self> {
        Ok(Self {
            file: File::open(roots.proc_dir.join("self/mounts"))?,
            text: String::new(),
        })
    }

    /// The fd to poll for `POLLPRI` ([`Source::priority`]).
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }

    /// Reads the table again from the start; returns whether it changed
    /// since the last read.
    pub fn reread(&mut self) -> io::Result<bool> {
        let mut text = String::with_capacity(self.text.len().max(1024));
        self.file.rewind()?;
        self.file.read_to_string(&mut text)?;
        let changed = text != self.text;
        self.text = text;
        Ok(changed)
    }

    /// The text of the last [`Self::reread`].
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// What the storage menu opens: posts the drive list, then a new one
/// after each mount or unmount. Dropping it stops the worker.
pub struct DriveMonitor {
    worker: Worker<Vec<Drive>>,
}

impl DriveMonitor {
    /// Opens `/proc/self/mounts`, then starts the worker, which posts a
    /// first list right away. `waker` is called after each post.
    pub fn start(roots: Roots, waker: Option<Waker>) -> io::Result<Self> {
        // opened before the first read so no change is missed
        let mut watch = MountWatch::open(&roots)?;
        let worker = Worker::spawn("drives", waker, move |ctx| {
            if let Err(e) = watch.reread() {
                log::error!("MiSTer: cannot read the mount table: {e}");
                return;
            }
            ctx.post(drives_from(&roots, watch.text()));
            loop {
                match ctx.wait(&[Source::priority(watch.fd())]) {
                    Ok(Ready::Stop) => return,
                    Ok(_) => {}
                    Err(e) => {
                        log::error!("MiSTer: drive monitor stopped: {e}");
                        return;
                    }
                }
                match watch.reread() {
                    Ok(true) => ctx.post(drives_from(&roots, watch.text())),
                    Ok(false) => {}
                    Err(e) => {
                        log::error!("MiSTer: cannot read the mount table: {e}");
                        return;
                    }
                }
            }
        })?;
        Ok(Self { worker })
    }

    /// The latest list posted since the last call.
    pub fn take(&self) -> Option<Vec<Drive>> {
        self.worker.take()
    }
}

impl Drop for DriveMonitor {
    /// Closing STORAGE: the worker is stopped without being waited for.
    /// Quality fix: it was joined on the UI thread, which froze while its
    /// `statvfs` of a network share whose server is gone hung (until the
    /// CIFS timeout). It ends on its own thread once that call returns;
    /// what it holds (the mount table fd, its last list) is its own.
    fn drop(&mut self) {
        drop(self.worker.stop_detached());
    }
}

/// Why a storage action failed.
#[derive(Debug)]
pub enum StorageError {
    /// Not a USB drive or share mounted where the storage menu looks.
    NotADrive(String),
    /// The SD card cannot be ejected (Main and Linux run from it).
    SdCard,
    /// The drive is Main's root (`MiSTer.ini`, `config/`, the cores).
    MainRoot(String),
    /// A file is open on the drive (`EBUSY`).
    Busy(String),
    /// "Switch to USB" without a USB drive Main would use.
    NoUsbDrive,
    /// Writing `device.bin` or talking to Main failed.
    Mister(MisterError),
    Io(io::Error),
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StorageError::NotADrive(p) => write!(f, "{p} is not a removable drive"),
            StorageError::SdCard => f.write_str("the SD card cannot be ejected"),
            StorageError::MainRoot(p) => write!(f, "{p} is MiSTer's storage"),
            StorageError::Busy(p) => write!(f, "{p} is in use"),
            StorageError::NoUsbDrive => f.write_str("no USB storage found"),
            StorageError::Mister(e) => e.fmt(f),
            StorageError::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for StorageError {}

/// Ejects the drive mounted on `mount_point` (real layout, as in
/// [`Drive::mount_point`]): flushes everything (`sync()`), then unmounts
/// it. The empty mount point stays (`usbmount` reuses it). A merged game
/// drive is merged no more (Batocera's eject).
pub fn eject(roots: &Roots, mount_point: &str) -> Result<(), StorageError> {
    let mounts = read_mounts(roots);
    let Some((kind, entry)) = mounted_drives(&mounts)
        .into_iter()
        .find(|(_, m)| m.mount_point == mount_point)
    else {
        return Err(StorageError::NotADrive(mount_point.to_owned()));
    };
    let source = entry.source;
    if kind == StorageKind::Sd {
        return Err(StorageError::SdCard);
    }
    let path = roots.map(mount_point);
    if path == main_root_dir(roots) {
        return Err(StorageError::MainRoot(mount_point.to_owned()));
    }
    rustix::fs::sync();
    if let Err(e) = rustix::mount::unmount(&path, rustix::mount::UnmountFlags::empty()) {
        let e = io::Error::from(e);
        return Err(if e.raw_os_error() == Some(libc::EBUSY) {
            StorageError::Busy(mount_point.to_owned())
        } else {
            StorageError::Io(e)
        });
    }
    log::info!("MiSTer: ejected {mount_point}");
    // Batocera: an ejected merged drive is merged no more
    if kind == StorageKind::Usb {
        forget_ejected_merge(roots, &source);
    }
    Ok(())
}

/// Batocera's eject also removes the drive from the boot configuration:
/// the game drive's merge is forgotten (asked about again when plugged in
/// again; see `game_drives::forget_merge`).
fn forget_ejected_merge(roots: &Roots, source: &str) {
    match game_drives::forget_merge(&super::game_drive::layout(roots), source) {
        Ok(true) => log::info!("MiSTer: {source} is merged no more"),
        Ok(false) => {}
        Err(e) => log::error!("MiSTer: cannot forget the merge of {source}: {e}"),
    }
}

/// A storage for Main's root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageDevice {
    Sd,
    Usb,
}

impl StorageDevice {
    /// The `int` of `device.bin`.
    pub fn value(self) -> i32 {
        match self {
            StorageDevice::Sd => 0,
            StorageDevice::Usb => 1,
        }
    }
}

/// Main's storage state, as its System Settings page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainStorage {
    /// `device.bin` (`getStorage(1)`): what Main looks for when it
    /// starts.
    pub configured: StorageDevice,
    /// Main's root now (`getRootDir()`).
    pub root: PathBuf,
    /// Whether the root is a USB drive (`getStorage(0)`).
    pub active: StorageDevice,
    /// The USB drive Main would use (`isUSBMounted`: the first of
    /// `/media/usb0..3` that is a mount point and not ext2/3/4).
    pub usb: Option<PathBuf>,
}

impl MainStorage {
    /// Main's label: `Storage: USB`, `No USB found, using SD card` or
    /// `Storage: SD card`.
    pub fn label(&self) -> &'static str {
        match (self.active, self.configured) {
            (StorageDevice::Usb, _) => "Storage: USB",
            (StorageDevice::Sd, StorageDevice::Usb) => "No USB found, using SD card",
            (StorageDevice::Sd, StorageDevice::Sd) => "Storage: SD card",
        }
    }

    /// What "Switch to ..." would select; `None` when Main greys it out
    /// (SD card, no USB drive). Main toggles the setting:
    /// `if (getStorage(1) || isUSBMounted()) setStorage(!getStorage(1))`.
    pub fn switch_target(&self) -> Option<StorageDevice> {
        match self.configured {
            StorageDevice::Usb => Some(StorageDevice::Sd),
            StorageDevice::Sd if self.usb.is_some() => Some(StorageDevice::Usb),
            StorageDevice::Sd => None,
        }
    }
}

/// `FileLoad(CONFIG_DIR"/device.bin", &device, sizeof(int))` from the SD
/// card: up to 4 bytes, little-endian.
pub fn read_device_bin(roots: &Roots) -> i32 {
    let mut bytes = [0u8; 4];
    if let Ok(data) = std::fs::read(roots.media_fat.join(DEVICE_BIN)) {
        let n = data.len().min(4);
        bytes[..n].copy_from_slice(&data[..n]);
    }
    i32::from_le_bytes(bytes)
}

/// The USB drive Main would use as its root.
fn usb_root(roots: &Roots) -> Option<PathBuf> {
    (0..ROOT_USB_COUNT)
        .map(|n| roots.media.join(format!("usb{n}")))
        .find(|p| super::is_path_mounted(p, &roots.media))
}

/// Main's storage state.
///
/// Performance (wave 6, I): `device.bin` is read and the USB drives
/// checked once; Main's root is derived from them as
/// [`main_root_dir`](super::main_root_dir) does (the first mounted USB
/// drive when `device.bin` is not 0, else the SD card), instead of
/// reading and checking them again.
pub fn main_storage(roots: &Roots) -> MainStorage {
    let device = read_device_bin(roots);
    let usb = usb_root(roots);
    let root = match &usb {
        Some(usb) if device != 0 => usb.clone(),
        _ => roots.media_fat.clone(),
    };
    MainStorage {
        configured: if device != 0 {
            StorageDevice::Usb
        } else {
            StorageDevice::Sd
        },
        active: if root == roots.media_fat {
            StorageDevice::Sd
        } else {
            StorageDevice::Usb
        },
        root,
        usb,
    }
}

/// Writes `device.bin` atomically (Main's `FileSave` also writes a
/// temporary file and renames it).
pub fn write_device_bin(roots: &Roots, device: StorageDevice) -> io::Result<()> {
    super::atomic::write_atomic(
        &roots.media_fat.join(DEVICE_BIN),
        &device.value().to_le_bytes(),
        None,
    )
}

/// Main's `setStorage(target)`: writes `device.bin`, then makes Main
/// reload the menu core (it restarts and finds its new root). Refuses USB
/// without a USB drive Main would use, and does nothing without Main's
/// FIFO (so `device.bin` is not changed behind a Main that is not
/// running). Call it from the menu core only; MiSTerStation must then
/// take the screen back as after a core.
pub fn switch_main_storage(
    roots: &Roots,
    writer: &CommandWriter,
    target: StorageDevice,
) -> Result<(), StorageError> {
    if target == StorageDevice::Usb && usb_root(roots).is_none() {
        return Err(StorageError::NoUsbDrive);
    }
    if !writer.exists() {
        return Err(StorageError::Mister(MisterError::NotMister(format!(
            "{} does not exist",
            writer.path().display()
        ))));
    }
    write_device_bin(roots, target).map_err(|e| {
        StorageError::Mister(MisterError::io(
            format!("write {}", roots.media_fat.join(DEVICE_BIN).display()),
            e,
        ))
    })?;
    log::info!("MiSTer: storage set to {target:?}, reloading the menu core");
    writer
        .send(&Command::LoadCore(PathBuf::from(MENU_RBF)))
        .map_err(StorageError::Mister)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `/proc/self/mounts` of MiSTer Linux 260912 (reconstructed from its
    /// `fstab` and `usbmount` options) with USB drives (`usb0` mounted
    /// twice, an NTFS and an ext4 one) and two CIFS shares.
    const MOUNTS: &str = include_str!("../../../../tests/fixtures/mister-system/mounts");

    fn fake(base: &Path) -> Roots {
        let r = Roots::under(base);
        std::fs::create_dir_all(r.proc_dir.join("self")).unwrap();
        std::fs::write(r.proc_dir.join("self/mounts"), MOUNTS).unwrap();
        std::fs::create_dir_all(r.media_fat.join("config")).unwrap();
        for d in ["usb0", "usb1", "usb2", "network"] {
            std::fs::create_dir_all(r.media.join(d)).unwrap();
        }
        std::fs::create_dir_all(r.media_fat.join("cifs")).unwrap();
        r
    }

    #[test]
    fn kinds() {
        assert_eq!(drive_kind("/media/fat"), Some(StorageKind::Sd));
        assert_eq!(drive_kind("/media/usb7"), Some(StorageKind::Usb));
        assert_eq!(drive_kind("/media/usb"), None);
        assert_eq!(drive_kind("/media/usb_x"), None);
        assert_eq!(drive_kind("/media/network"), Some(StorageKind::Network));
        assert_eq!(drive_kind("/media/fat/cifs"), Some(StorageKind::Network));
        assert_eq!(
            drive_kind("/media/fat/cifs_games"),
            Some(StorageKind::Network)
        );
        assert_eq!(drive_kind("/media/fat/cifs/games"), None);
        assert_eq!(drive_kind("/media/fat/games"), None);
        assert_eq!(drive_kind("/"), None);
    }

    #[test]
    fn drive_list() {
        let d = mounted_drives(MOUNTS);
        let points: Vec<&str> = d.iter().map(|(_, m)| m.mount_point.as_str()).collect();
        assert_eq!(
            points,
            [
                "/media/fat",
                "/media/usb0",
                "/media/fat/cifs",
                "/media/usb1",
                "/media/usb2",
                "/media/network"
            ]
        );
        // the visible mount of usb0 is the later one
        assert_eq!(d[1].1.source, "/dev/sdb1");
        assert_eq!(d[2].1.source, "//nas/My Games");

        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        let drives = drives(&r);
        assert_eq!(drives.len(), 6);
        assert!(drives[0].main_root && !drives[0].ejectable());
        assert!(drives[0].space.is_some());
        assert_eq!(drives[1].fs_type, "exfat");
        assert!(drives[1].ejectable());
        assert!(drives.iter().all(|d| d.space.is_some()));
    }

    #[test]
    fn eject_refusals() {
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        assert!(matches!(eject(&r, "/media/fat"), Err(StorageError::SdCard)));
        assert!(matches!(
            eject(&r, "/media/usb5"),
            Err(StorageError::NotADrive(_))
        ));
        assert!(matches!(eject(&r, "/"), Err(StorageError::NotADrive(_))));
        // not root, or not a mount point here: the kernel refuses
        assert!(matches!(eject(&r, "/media/usb1"), Err(StorageError::Io(_))));
    }

    #[test]
    fn an_ejected_game_drive_is_merged_no_more() {
        let _lock = crate::core::test_lock::lock();
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        let home = tempfile::tempdir().unwrap();
        crate::core::utils::file_system_util::set_home_path(home.path().to_str().unwrap());
        std::fs::create_dir_all(r.root.join("dev")).unwrap();
        let mut sb = vec![0u8; 4096];
        sb[3..11].copy_from_slice(b"EXFAT   ");
        sb[100..104].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        std::fs::write(r.root.join("dev/sda1"), sb).unwrap();
        game_drives::remember("1234-5678", game_drives::Choice::Merge).unwrap();
        // what eject does once the drive is unmounted
        forget_ejected_merge(&r, "/dev/sda1");
        assert_eq!(game_drives::Choices::load().get("1234-5678"), None);
        crate::core::utils::file_system_util::set_home_path("");
    }

    #[test]
    fn main_storage_root_is_main_root_dir() {
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        let check = |usb: Option<&str>| {
            let s = main_storage(&r);
            assert_eq!(s.root, main_root_dir(&r));
            assert_eq!(s.usb, usb.map(|u| r.media.join(u)));
            s
        };
        assert_eq!(check(None).root, r.media_fat);
        write_device_bin(&r, StorageDevice::Usb).unwrap();
        assert_eq!(check(None).root, r.media_fat);
        // a USB drive mounted (another file system than /media: procfs)
        std::fs::remove_dir_all(r.media.join("usb1")).unwrap();
        std::os::unix::fs::symlink("/proc", r.media.join("usb1")).unwrap();
        assert_eq!(check(Some("usb1")).root, r.media.join("usb1"));
        write_device_bin(&r, StorageDevice::Sd).unwrap();
        assert_eq!(check(Some("usb1")).root, r.media_fat);
    }

    #[test]
    fn main_storage_state_and_switch() {
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        let s = main_storage(&r);
        assert_eq!(s.configured, StorageDevice::Sd);
        assert_eq!(s.active, StorageDevice::Sd);
        assert_eq!(s.root, r.media_fat);
        // the fake usbN are plain directories, not mount points
        assert_eq!(s.usb, None);
        assert_eq!(s.label(), "Storage: SD card");
        assert_eq!(s.switch_target(), None);

        write_device_bin(&r, StorageDevice::Usb).unwrap();
        assert_eq!(
            std::fs::read(r.media_fat.join(DEVICE_BIN)).unwrap(),
            [1, 0, 0, 0]
        );
        assert_eq!(read_device_bin(&r), 1);
        let s = main_storage(&r);
        assert_eq!(s.configured, StorageDevice::Usb);
        assert_eq!(s.active, StorageDevice::Sd);
        assert_eq!(s.label(), "No USB found, using SD card");
        assert_eq!(s.switch_target(), Some(StorageDevice::Sd));
        let usb = MainStorage {
            active: StorageDevice::Usb,
            root: r.media.join("usb0"),
            usb: Some(r.media.join("usb0")),
            ..s.clone()
        };
        assert_eq!(usb.label(), "Storage: USB");
        assert_eq!(usb.switch_target(), Some(StorageDevice::Sd));
        let sd_with_usb = MainStorage {
            configured: StorageDevice::Sd,
            ..usb.clone()
        };
        assert_eq!(sd_with_usb.switch_target(), Some(StorageDevice::Usb));

        // the switch needs a USB drive, then Main's FIFO
        let writer = CommandWriter::new(t.path().join("MiSTer_cmd"));
        assert!(matches!(
            switch_main_storage(&r, &writer, StorageDevice::Usb),
            Err(StorageError::NoUsbDrive)
        ));
        assert!(matches!(
            switch_main_storage(&r, &writer, StorageDevice::Sd),
            Err(StorageError::Mister(MisterError::NotMister(_)))
        ));
        // device.bin untouched without Main
        assert_eq!(read_device_bin(&r), 1);
    }

    #[test]
    fn switch_writes_device_bin_then_reloads_the_menu() {
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        write_device_bin(&r, StorageDevice::Usb).unwrap();
        let fifo = t.path().join("MiSTer_cmd");
        rustix::fs::mkfifoat(
            rustix::fs::CWD,
            &fifo,
            rustix::fs::Mode::from_raw_mode(0o600),
        )
        .unwrap();
        // Main's side: a reader that drains the FIFO
        let reader = {
            let fifo = fifo.clone();
            std::thread::spawn(move || {
                let mut f = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&fifo)
                    .unwrap();
                let mut buf = [0u8; 64];
                let n = f.read(&mut buf).unwrap();
                String::from_utf8_lossy(&buf[..n]).into_owned()
            })
        };
        // wait for the reader to open the FIFO
        let writer = CommandWriter::new(&fifo);
        let mut sent = Err(StorageError::NoUsbDrive);
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            sent = switch_main_storage(&r, &writer, StorageDevice::Sd);
            !matches!(sent, Err(StorageError::Mister(MisterError::NoReader)))
        });
        sent.unwrap();
        assert_eq!(reader.join().unwrap(), "load_core menu.rbf\n");
        assert_eq!(read_device_bin(&r), 0);
    }

    #[test]
    fn real_mount_table_is_watchable() {
        // the host's own table: opening and polling it works, and nothing
        // changes in a zero-timeout poll
        let mut w = MountWatch::open(&Roots::system()).unwrap();
        assert!(w.reread().unwrap());
        assert!(!w.reread().unwrap());
        let mut pfd = [libc::pollfd {
            fd: std::os::fd::AsRawFd::as_raw_fd(&w.fd()),
            events: libc::POLLPRI,
            revents: 0,
        }];
        assert!(crate::core::sys::poll(&mut pfd, 0).is_ok());
    }

    #[test]
    fn monitor_posts_then_sleeps() {
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        let m = DriveMonitor::start(r, None).unwrap();
        let mut list = None;
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            list = m.take();
            list.is_some()
        });
        assert_eq!(list.unwrap().len(), 6);
        // a regular file never reports POLLPRI: no second post
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(m.take().is_none());
        drop(m);
    }

    #[test]
    fn closing_does_not_wait_for_a_busy_worker() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc;
        use std::sync::{Arc, Mutex};
        use std::time::Duration;
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        // the worker stays busy after its first list, as in a statvfs of a
        // share whose server is gone
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let entered_tx = Mutex::new(entered_tx);
        let release_rx = Mutex::new(release_rx);
        let busy_ended = Arc::new(AtomicBool::new(false));
        let waker: Waker = {
            let busy_ended = busy_ended.clone();
            Arc::new(move || {
                let _ = entered_tx.lock().unwrap().send(());
                let _ = release_rx
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(300));
                busy_ended.store(true, Ordering::SeqCst);
            })
        };
        let m = DriveMonitor::start(r, Some(waker)).unwrap();
        entered_rx.recv_timeout(crate::test_support::WAIT).unwrap();
        drop(m);
        // closed while the worker is still busy: not joined
        assert!(!busy_ended.load(Ordering::SeqCst));
        release_tx.send(()).unwrap();
    }
}
