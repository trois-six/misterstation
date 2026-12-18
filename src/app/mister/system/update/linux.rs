//! The Linux image and bootloader update (cargo feature
//! `mister-linux-update`).
//!
//! What Downloader does (study, "Updates", `linux_updater.py` and the
//! release's `updateboot`), done natively and with every dangerous step
//! guarded:
//!
//! 1. The release offered by the first database with a `linux` entry
//!    (`url`, `hash`, `size`, `version`) is installed when its version
//!    (last 6 characters) differs from `/MiSTer.version`.
//! 2. **Preconditions**, all checked before anything is written, and the
//!    disk ones again right before the bootloader write: free space for
//!    the archive and its unpacked files plus a margin, about 80 MiB of
//!    available memory (the LZMA2 dictionary is 64 MiB), `/media/fat`
//!    mounted from the boot disk's first partition, the bootloader
//!    partition (`p3` on the old layout, else `p2`) a block device of type
//!    `0xA2` in the disk's MBR and large enough.
//! 3. The archive is downloaded to `/media/fat/linux.7z` (MD5 and size
//!    checked), then read once: every member's CRC is verified (7-Zip's
//!    `t`) while `files/linux/*` is unpacked into `/media/fat/linux.update`.
//!    Any error removes the staging folder and stops; nothing installed
//!    was touched.
//! 4. The user files Downloader carries over (`hostname`, `hosts`,
//!    `interfaces`, `resolv.conf`, `dhcpcd.conf`, `fstab` from
//!    `/media/fat/linux/`) are copied into the new image through a loop
//!    mount; a failure stops here too.
//! 5. Only then: the new image becomes `linux/linux.img.new`, the other
//!    release files replace those of `linux/` (each through a temporary
//!    file; `gamecontrollerdb/` is kept), the kernel replaced is kept as
//!    `zImage_dtb.prev`.
//! 6. The bootloader: the saved u-boot environment (sector 1 of the disk)
//!    is zeroed and `uboot.img` written to its partition, synchronously,
//!    each read back and compared.
//! 7. The previous image is kept as `linux/linux.img.prev`, the new one
//!    renamed to `linux/linux.img`, the folder synced. The caller restarts
//!    through init.
//!
//! If power is lost between the two renames of step 7, `linux/linux.img`
//! is missing: renaming `linux.img.prev` (or `linux.img.new`) back on a PC
//! makes the card boot again. Only a failed bootloader write can make the
//! card unbootable (then it must be rewritten from a PC).

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::fetch::{self, Fetcher};
use super::importer::Progress;
use super::json::Json;

/// The files Downloader copies from `/media/fat/linux/` into a new image.
pub const USER_FILES: [(&str, &str); 6] = [
    ("hostname", "etc/hostname"),
    ("hosts", "etc/hosts"),
    ("interfaces", "etc/network/interfaces"),
    ("resolv.conf", "etc/resolv.conf"),
    ("dhcpcd.conf", "etc/dhcpcd.conf"),
    ("fstab", "etc/fstab"),
];

/// Memory the extraction needs: the 64 MiB LZMA2 dictionary and buffers.
pub const MEMORY_NEEDED: u64 = 80 * 1024 * 1024;

/// Free space kept on the card beyond the archive and its files.
pub const SPACE_MARGIN: u64 = 64 * 1024 * 1024;

/// Before the archive's real sizes are known, its unpacked files are
/// assumed to take this many times its size (release 260912: 3.2).
pub const UNPACKED_ESTIMATE: u64 = 4;

/// The MBR partition type of the Cyclone V preloader/u-boot partition.
pub const UBOOT_PARTITION_TYPE: u8 = 0xA2;

/// A release from a database's `linux` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub url: String,
    pub hash: String,
    pub size: u64,
    /// The last 6 characters of `version`, as compared with
    /// `/MiSTer.version`.
    pub version: String,
}

impl Release {
    /// `None` when a field is missing or the URL is not one a database
    /// file may have ([`super::db::is_url_valid`]).
    pub fn from_json(linux: &Json) -> Option<Self> {
        let version = linux.str_of("version")?;
        let chars: Vec<char> = version.chars().collect();
        Some(Self {
            url: linux
                .str_of("url")
                .filter(|u| super::db::is_url_valid(u))?
                .to_owned(),
            hash: linux.str_of("hash")?.to_owned(),
            size: linux.get("size")?.as_i64()?.max(0) as u64,
            version: chars[chars.len().saturating_sub(6)..].iter().collect(),
        })
    }
}

/// Where things are (all injectable for tests).
#[derive(Debug, Clone)]
pub struct LinuxSetup {
    /// `/media/fat`.
    pub media_fat: PathBuf,
    /// `/` (`/MiSTer.version`).
    pub root: PathBuf,
    /// `/proc/meminfo`.
    pub meminfo: PathBuf,
    /// `/proc/mounts`.
    pub mounts: PathBuf,
    /// The boot disk (`/dev/mmcblk0`), its partitions are `<disk>pN`.
    pub disk: PathBuf,
    /// `/tmp`: the image mount point and the reboot flag.
    pub tmp: PathBuf,
}

impl LinuxSetup {
    pub fn system() -> Self {
        Self {
            media_fat: PathBuf::from("/media/fat"),
            root: PathBuf::from("/"),
            meminfo: PathBuf::from("/proc/meminfo"),
            mounts: PathBuf::from("/proc/mounts"),
            disk: PathBuf::from("/dev/mmcblk0"),
            tmp: PathBuf::from("/tmp"),
        }
    }

    fn partition(&self, n: u32) -> PathBuf {
        let mut s = self.disk.as_os_str().to_owned();
        s.push(format!("p{n}"));
        PathBuf::from(s)
    }

    fn linux_dir(&self) -> PathBuf {
        self.media_fat.join("linux")
    }
}

/// What the dangerous steps need from the system, mockable in tests.
pub trait System: Send + Sync {
    /// Whether `path` is a block device.
    fn is_block_device(&self, path: &Path) -> bool {
        std::fs::metadata(path).is_ok_and(|m| m.file_type().is_block_device())
    }
    /// Whether the file system mounted at `mount_point` is the one of the
    /// block device `device` (its `st_dev` is the device's `st_rdev`).
    fn is_mounted_from(&self, mount_point: &Path, device: &Path) -> bool {
        match (std::fs::metadata(mount_point), std::fs::metadata(device)) {
            (Ok(m), Ok(d)) => d.file_type().is_block_device() && m.dev() == d.rdev(),
            _ => false,
        }
    }
    /// Available bytes on the file system of `path`.
    fn available_space(&self, path: &Path) -> Option<u64>;
    /// Copies `files` (`(source, path inside the image)`) into the ext4
    /// image `image`.
    fn copy_into_image(
        &self,
        image: &Path,
        mount_point: &Path,
        files: &[(PathBuf, &str)],
    ) -> io::Result<()>;
}

/// Reads a release archive.
pub trait Extractor: Send + Sync {
    /// The total size of the members under `prefix`.
    fn unpacked_size(&self, archive: &Path, prefix: &str) -> io::Result<u64>;
    /// Verifies every member and writes those under `prefix` below `dest`
    /// (the prefix removed).
    fn extract(
        &self,
        archive: &Path,
        prefix: &str,
        dest: &Path,
        cancel: &AtomicBool,
    ) -> io::Result<()>;
}

/// Why the update did not happen (nothing was changed) or failed.
#[derive(Debug)]
pub enum LinuxError {
    UpToDate,
    /// A precondition does not hold: nothing was written.
    Refused(String),
    /// Download, verification or extraction failed: nothing installed was
    /// touched.
    Failed(String),
    /// Something failed after files were replaced (the message says what
    /// to do).
    Critical(String),
    Cancelled,
}

impl std::fmt::Display for LinuxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinuxError::UpToDate => f.write_str("Linux is up to date"),
            LinuxError::Refused(s) => write!(f, "Linux update refused: {s}"),
            LinuxError::Failed(s) => write!(f, "Linux update failed: {s}"),
            LinuxError::Critical(s) => write!(f, "Linux update failed after changing files: {s}"),
            LinuxError::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for LinuxError {}

/// `MemAvailable` of `/proc/meminfo`, in bytes.
pub fn mem_available(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// The u-boot partition's number: 3 on the old layout (when `p3` is a
/// block device), else 2.
fn uboot_partition(setup: &LinuxSetup, sys: &dyn System) -> u32 {
    if sys.is_block_device(&setup.partition(3)) {
        3
    } else {
        2
    }
}

/// Checks the disk for the bootloader write: `/media/fat` comes from its
/// first partition, the u-boot partition is a block device of type
/// `0xA2` in the MBR and holds `needed` bytes. Returns the partition.
///
/// The kernel mounts `/media/fat` itself (`root=/dev/mmcblk0p1` on its
/// command line, the root file system being the loop-mounted
/// `linux/linux.img`), so `/proc/mounts` names its source `/dev/root`,
/// not `/dev/mmcblk0p1`: a source of another name is the first partition
/// when the mount's device number is that partition's (seen on the board,
/// 2026-12-18: the check refused every MiSTer).
pub fn check_boot_disk(
    setup: &LinuxSetup,
    sys: &dyn System,
    needed: u64,
) -> Result<PathBuf, String> {
    let mounts =
        std::fs::read_to_string(&setup.mounts).map_err(|e| format!("cannot read mounts: {e}"))?;
    let fat = setup.media_fat.to_string_lossy();
    let p1 = setup.partition(1).to_string_lossy().into_owned();
    let source = mounts
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            Some((it.next()?, it.next()?))
        })
        .find(|(_, mp)| *mp == fat)
        .map(|(src, _)| src.to_owned());
    if source.as_deref() != Some(p1.as_str())
        && !(source.is_some() && sys.is_mounted_from(&setup.media_fat, &setup.partition(1)))
    {
        return Err(format!(
            "{fat} is not mounted from {p1} (found {})",
            source.as_deref().unwrap_or("nothing")
        ));
    }
    if !sys.is_block_device(&setup.disk) {
        return Err(format!("{} is not a block device", setup.disk.display()));
    }
    let n = uboot_partition(setup, sys);
    let part = setup.partition(n);
    if !sys.is_block_device(&part) {
        return Err(format!("{} is not a block device", part.display()));
    }
    let mut mbr = [0u8; 512];
    File::open(&setup.disk)
        .and_then(|mut f| f.read_exact(&mut mbr))
        .map_err(|e| format!("cannot read the MBR of {}: {e}", setup.disk.display()))?;
    if mbr[510] != 0x55 || mbr[511] != 0xAA {
        return Err(format!("{} has no MBR", setup.disk.display()));
    }
    let entry = 446 + 16 * (n as usize - 1);
    if mbr[entry + 4] != UBOOT_PARTITION_TYPE {
        return Err(format!(
            "partition {n} has type {:#04x}, not the u-boot type {UBOOT_PARTITION_TYPE:#04x}",
            mbr[entry + 4]
        ));
    }
    let sectors = u32::from_le_bytes([
        mbr[entry + 12],
        mbr[entry + 13],
        mbr[entry + 14],
        mbr[entry + 15],
    ]) as u64;
    if sectors * 512 < needed {
        return Err(format!(
            "partition {n} holds {} bytes, u-boot needs {needed}",
            sectors * 512
        ));
    }
    Ok(part)
}

/// Writes `data` at `offset` of `device` synchronously, then reads it
/// back from the device and compares.
pub fn write_verified(device: &Path, offset: u64, data: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_SYNC)
        .open(device)?;
    f.seek(SeekFrom::Start(offset))?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    let mut r = File::open(device)?;
    // drop the buffer cache so the read comes from the device
    // (`BLKFLSBUF`; refused on regular files, which is fine)
    let _ = crate::core::sys::block::flush_buffers(&r);
    r.seek(SeekFrom::Start(offset))?;
    let mut back = vec![0u8; data.len()];
    r.read_exact(&mut back)?;
    if back != data {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "read-back differs",
        ));
    }
    Ok(())
}

/// Copies `from` to `to` through `<to>.tmp`, synced, then renamed.
fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    let mut tmp = to.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        let mut src = File::open(from)?;
        let mut dst = File::create(&tmp)?;
        io::copy(&mut src, &mut dst)?;
        dst.sync_all()?;
    }
    std::fs::rename(&tmp, to)
}

fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

/// Copies the release's `files/linux` (unpacked in `staging`) into
/// `linux/`, except the image and `gamecontrollerdb/`.
fn install_release_files(staging: &Path, linux: &Path) -> io::Result<()> {
    fn walk(src: &Path, dst: &Path, top: bool) -> io::Result<()> {
        for e in std::fs::read_dir(src)? {
            let e = e?;
            let name = e.file_name();
            if top && (name == "linux.img" || name == "gamecontrollerdb") {
                continue;
            }
            let (s, d) = (e.path(), dst.join(&name));
            if e.file_type()?.is_dir() {
                std::fs::create_dir_all(&d)?;
                walk(&s, &d, false)?;
            } else {
                replace_file(&s, &d)?;
            }
        }
        Ok(())
    }
    std::fs::create_dir_all(linux)?;
    walk(staging, linux, true)
}

/// The result of a completed update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxUpdated {
    pub previous: String,
    pub version: String,
    pub uboot_written: bool,
}

/// Installs `release`. Blocking, minutes long: call it on the update
/// thread, after the user confirmed, with no core running. The caller
/// restarts through init afterwards (`reboot_via_init`).
pub fn update(
    setup: &LinuxSetup,
    release: &Release,
    fetcher: &dyn Fetcher,
    extractor: &dyn Extractor,
    sys: &dyn System,
    progress: &dyn Progress,
    cancel: &AtomicBool,
) -> Result<LinuxUpdated, LinuxError> {
    let previous = std::fs::read_to_string(setup.root.join("MiSTer.version"))
        .unwrap_or_else(|_| "unknown".into());
    if previous == release.version {
        return Err(LinuxError::UpToDate);
    }
    let refuse = |s: String| Err(LinuxError::Refused(s));

    // ---- preconditions, nothing written yet ----
    let meminfo = std::fs::read_to_string(&setup.meminfo).unwrap_or_default();
    match mem_available(&meminfo) {
        Some(m) if m >= MEMORY_NEEDED => {}
        Some(m) => {
            return refuse(format!(
                "{} MiB of memory available, {} MiB needed (close the running core)",
                m >> 20,
                MEMORY_NEEDED >> 20
            ));
        }
        None => return refuse("the available memory is unknown".into()),
    }
    let needed = release.size + release.size * UNPACKED_ESTIMATE + SPACE_MARGIN;
    match sys.available_space(&setup.media_fat) {
        Some(free) if free >= needed => {}
        Some(free) => {
            return refuse(format!(
                "{} MiB free on the SD card, {} MiB needed",
                free >> 20,
                needed >> 20
            ));
        }
        None => return refuse("the free space is unknown".into()),
    }
    // the bootloader partition must look right before anything happens
    // (u-boot is about 500 KB; its real size is checked again later)
    if let Err(e) = check_boot_disk(setup, sys, 0) {
        return refuse(e);
    }

    // ---- download and unpack, nothing installed touched ----
    let archive = setup.media_fat.join("linux.7z");
    let staging = setup.media_fat.join("linux.update");
    progress.step("Downloading Linux");
    let mut done = 0u64;
    let total = release.size.max(1);
    let r = fetch::download_to(
        fetcher,
        &release.url,
        &archive,
        Some(&release.hash),
        Some(release.size),
        cancel,
        &mut |n| {
            done += n;
            progress.item(&release.version, (done * 100 / total) as i32);
        },
    );
    match r {
        Ok(_) => {}
        Err(fetch::FetchError::Cancelled) => return Err(LinuxError::Cancelled),
        Err(e) => return Err(LinuxError::Failed(e.to_string())),
    }
    let fail = |e: String| {
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_file(&archive);
        LinuxError::Failed(e)
    };
    let unpacked = extractor
        .unpacked_size(&archive, "files/linux/")
        .map_err(|e| fail(format!("broken archive: {e}")))?;
    let free = sys.available_space(&setup.media_fat).unwrap_or(0);
    if free < unpacked + SPACE_MARGIN {
        let _ = std::fs::remove_file(&archive);
        return refuse(format!(
            "{} MiB free on the SD card, {} MiB needed to unpack Linux",
            free >> 20,
            (unpacked + SPACE_MARGIN) >> 20
        ));
    }
    progress.step("Unpacking Linux");
    progress.item(&release.version, -1);
    let _ = std::fs::remove_dir_all(&staging);
    if let Err(e) = extractor.extract(&archive, "files/linux/", &staging, cancel) {
        if cancel.load(Ordering::Relaxed) {
            let _ = fail(String::new());
            return Err(LinuxError::Cancelled);
        }
        return Err(fail(format!("Downloaded installer 7z is broken: {e}")));
    }
    let _ = std::fs::remove_file(&archive);
    let new_image = staging.join("linux.img");
    if !new_image.is_file() {
        return Err(fail("the release has no linux.img".into()));
    }
    let linux = setup.linux_dir();
    let user_files: Vec<(PathBuf, &str)> = USER_FILES
        .iter()
        .map(|(src, dst)| (linux.join(src), *dst))
        .filter(|(src, _)| src.is_file())
        .collect();
    if !user_files.is_empty() {
        progress.step("Installing user files");
        let mount_point = setup.tmp.join("misterstation-linux-img");
        if let Err(e) = sys.copy_into_image(&new_image, &mount_point, &user_files) {
            return Err(fail(format!(
                "Could not install the user files into the new image: {e}"
            )));
        }
    }
    let uboot = staging.join("uboot.img");
    let uboot_size = std::fs::metadata(&uboot).map(|m| m.len()).unwrap_or(0);
    let uboot_part = if uboot_size > 0 {
        match check_boot_disk(setup, sys, uboot_size) {
            Ok(p) => Some(p),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&staging);
                return refuse(e);
            }
        }
    } else {
        None
    };
    if cancel.load(Ordering::Relaxed) {
        let _ = fail(String::new());
        return Err(LinuxError::Cancelled);
    }

    // ---- point of no return: files replaced ----
    progress.step("Installing Linux");
    let critical = |what: &str, e: io::Error| {
        LinuxError::Critical(format!(
            "{what}: {e}. Do not turn the MiSTer off; run the update again, or restore linux/ from a PC."
        ))
    };
    let image_new = linux.join("linux.img.new");
    std::fs::rename(&new_image, &image_new).map_err(|e| critical("moving the new image", e))?;
    let kernel = linux.join("zImage_dtb");
    if kernel.is_file() {
        replace_file(&kernel, &linux.join("zImage_dtb.prev"))
            .map_err(|e| critical("keeping the kernel", e))?;
    }
    install_release_files(&staging, &linux)
        .map_err(|e| critical("installing the release files", e))?;
    let _ = std::fs::remove_dir_all(&staging);
    sync_dir(&linux);

    let mut uboot_written = false;
    if let Some(part) = uboot_part {
        progress.step("Writing the bootloader");
        let data =
            std::fs::read(linux.join("uboot.img")).map_err(|e| critical("reading uboot.img", e))?;
        // the saved environment, then the bootloader; one retry each
        let zero = [0u8; 512];
        write_verified(&setup.disk, 512, &zero)
            .or_else(|_| write_verified(&setup.disk, 512, &zero))
            .map_err(|e| critical("erasing the saved u-boot environment", e))?;
        write_verified(&part, 0, &data)
            .or_else(|_| write_verified(&part, 0, &data))
            .map_err(|e| {
                LinuxError::Critical(format!(
                    "writing u-boot to {}: {e}. The card may not boot: write uboot.img to it from a PC before restarting.",
                    part.display()
                ))
            })?;
        uboot_written = true;
    }

    // keep the previous image, then the new one becomes the image
    let image = linux.join("linux.img");
    if image.is_file() {
        std::fs::rename(&image, linux.join("linux.img.prev"))
            .map_err(|e| critical("keeping the previous image", e))?;
        sync_dir(&linux);
    }
    std::fs::rename(&image_new, &image).map_err(|e| critical("installing the new image", e))?;
    sync_dir(&linux);
    rustix::fs::sync();
    let _ = super::store::touch(&setup.tmp.join("downloader_needs_reboot_after_linux_update"));
    super::set_reboot_pending(&setup.tmp);
    Ok(LinuxUpdated {
        previous,
        version: release.version.clone(),
        uboot_written,
    })
}

/// Frees the space of the previous image and kernel once the new ones
/// booted.
pub fn remove_previous(setup: &LinuxSetup) -> io::Result<()> {
    for name in ["linux.img.prev", "zImage_dtb.prev"] {
        let p = setup.linux_dir().join(name);
        if p.is_file() {
            std::fs::remove_file(p)?;
        }
    }
    Ok(())
}

/// The real system: `statvfs`, loop devices and `mount(2)`.
pub struct RealSystem;

impl System for RealSystem {
    fn available_space(&self, path: &Path) -> Option<u64> {
        use super::space::SpaceProbe;
        super::space::Statvfs
            .stat(&path.to_string_lossy())
            .map(|(a, _)| a)
    }

    fn copy_into_image(
        &self,
        image: &Path,
        mount_point: &Path,
        files: &[(PathBuf, &str)],
    ) -> io::Result<()> {
        loop_mount::copy_into_image(image, mount_point, files)
    }
}

mod loop_mount {
    //! A loop mount of an ext4 image file, natively: `LOOP_CTL_GET_FREE`,
    //! `LOOP_SET_FD`, `mount(2)`, then `umount2(2)` and `LOOP_CLR_FD`.

    use std::fs::{File, OpenOptions};
    use std::io;
    use std::path::{Path, PathBuf};

    use rustix::mount::{MountFlags, UnmountFlags, mount, unmount};

    use crate::core::sys::block;

    pub(super) fn copy_into_image(
        image: &Path,
        mount_point: &Path,
        files: &[(PathBuf, &str)],
    ) -> io::Result<()> {
        let ctl = File::open("/dev/loop-control")?;
        let n = block::loop_get_free(&ctl)?;
        let dev = PathBuf::from(format!("/dev/loop{n}"));
        let loop_dev = OpenOptions::new().read(true).write(true).open(&dev)?;
        let img = OpenOptions::new().read(true).write(true).open(image)?;
        block::loop_set_fd(&loop_dev, &img)?;
        // from here on every error goes through LOOP_CLR_FD (an early
        // return used to leak the loop device)
        let result = (|| {
            std::fs::create_dir_all(mount_point)?;
            mount(
                &dev,
                mount_point,
                "ext4",
                MountFlags::empty(),
                None::<&std::ffi::CStr>,
            )?;
            let copied = (|| {
                for (src, dst) in files {
                    let target = mount_point.join(dst);
                    if let Some(parent) = target.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    // /etc/resolv.conf is a symlink to /tmp: replace it
                    if std::fs::symlink_metadata(&target).is_ok() {
                        std::fs::remove_file(&target)?;
                    }
                    std::fs::copy(src, &target)?;
                }
                Ok(())
            })();
            rustix::fs::sync();
            match unmount(mount_point, UnmountFlags::empty()) {
                Err(e) if copied.is_ok() => Err(e.into()),
                _ => copied,
            }
        })();
        let _ = block::loop_clear_fd(&loop_dev);
        let _ = std::fs::remove_dir(mount_point);
        result
    }
}

/// The release archive reader: `sevenz-rust2` (pure Rust, LZMA2 and
/// BCJ2), one thread so the dictionary is allocated once.
#[cfg(feature = "mister-linux-update")]
pub struct SevenZip;

#[cfg(feature = "mister-linux-update")]
impl Extractor for SevenZip {
    fn unpacked_size(&self, archive: &Path, prefix: &str) -> io::Result<u64> {
        let reader = sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        Ok(reader
            .archive()
            .files
            .iter()
            .filter(|f| f.name.starts_with(prefix) && !f.is_directory)
            .map(|f| f.size)
            .sum())
    }

    fn extract(
        &self,
        archive: &Path,
        prefix: &str,
        dest: &Path,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        let mut reader =
            sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty())
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        reader.set_thread_count(1);
        let mut buf = vec![0u8; fetch::CHUNK];
        reader
            .for_each_entries(|entry, data| {
                let target = entry
                    .name
                    .strip_prefix(prefix)
                    .and_then(crate::core::utils::zip::sanitize_member_path)
                    .map(|rel| dest.join(rel));
                let mut out = match (&target, entry.is_directory) {
                    (Some(t), true) => {
                        std::fs::create_dir_all(t)?;
                        None
                    }
                    (Some(t), false) => {
                        if let Some(p) = t.parent() {
                            std::fs::create_dir_all(p)?;
                        }
                        Some(File::create(t)?)
                    }
                    (None, _) => None,
                };
                // every member is read to its end: its CRC is verified
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(sevenz_rust2::Error::Other("cancelled".into()));
                    }
                    let n = data.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    if let Some(o) = out.as_mut() {
                        o.write_all(&buf[..n])?;
                    }
                }
                if let Some(o) = out {
                    o.sync_all()?;
                }
                Ok(true)
            })
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::fetch::tests::MemFetcher;
    use super::super::importer::NoProgress;
    use super::*;
    use crate::core::utils::zip;
    use std::collections::HashSet;
    use std::sync::Mutex;

    /// Block devices are the paths listed; space is fixed; the image
    /// "mount" copies into `<image>.contents/`.
    struct FakeSystem {
        blocks: HashSet<PathBuf>,
        free: u64,
        copied: Mutex<Vec<String>>,
        /// `/media/fat`'s device number is the first partition's.
        fat_on_p1: bool,
    }

    impl System for FakeSystem {
        fn is_block_device(&self, path: &Path) -> bool {
            self.blocks.contains(path)
        }
        fn is_mounted_from(&self, _: &Path, _: &Path) -> bool {
            self.fat_on_p1
        }
        fn available_space(&self, _: &Path) -> Option<u64> {
            Some(self.free)
        }
        fn copy_into_image(
            &self,
            image: &Path,
            _: &Path,
            files: &[(PathBuf, &str)],
        ) -> io::Result<()> {
            let mut c = image.as_os_str().to_owned();
            c.push(".contents");
            for (src, dst) in files {
                let t = PathBuf::from(&c).join(dst);
                std::fs::create_dir_all(t.parent().unwrap())?;
                std::fs::copy(src, t)?;
                self.copied.lock().unwrap().push((*dst).to_owned());
            }
            Ok(())
        }
    }

    /// The release as a zip (the extraction logic is the same; the 7z
    /// reader itself is the crate's).
    struct ZipExtractor;

    impl Extractor for ZipExtractor {
        fn unpacked_size(&self, archive: &Path, prefix: &str) -> io::Result<u64> {
            let a = zip::Archive::open(File::open(archive)?, zip::Options::PYTHON)?;
            Ok(a.entries
                .iter()
                .filter(|e| e.name.starts_with(prefix))
                .map(|e| e.size)
                .sum())
        }
        fn extract(
            &self,
            archive: &Path,
            prefix: &str,
            dest: &Path,
            _: &AtomicBool,
        ) -> io::Result<()> {
            let mut a = zip::Archive::open(File::open(archive)?, zip::Options::PYTHON)?;
            for i in 0..a.entries.len() {
                let name = a.entries[i].name.clone();
                let mut data = Vec::new();
                a.open_entry(i)?.read_to_end(&mut data)?;
                if let Some(rel) = name
                    .strip_prefix(prefix)
                    .and_then(zip::sanitize_member_path)
                {
                    let t = dest.join(rel);
                    std::fs::create_dir_all(t.parent().unwrap())?;
                    std::fs::write(t, data)?;
                }
            }
            Ok(())
        }
    }

    struct Fixture {
        _t: tempfile::TempDir,
        setup: LinuxSetup,
        sys: FakeSystem,
        fetcher: MemFetcher,
        release: Release,
    }

    fn mbr(uboot_part: usize, kind: u8, sectors: u32) -> Vec<u8> {
        let mut d = vec![0u8; 4096];
        d[510] = 0x55;
        d[511] = 0xAA;
        let e = 446 + 16 * (uboot_part - 1);
        d[e + 4] = kind;
        d[e + 12..e + 16].copy_from_slice(&sectors.to_le_bytes());
        // a saved u-boot environment in sector 1
        d[512..1024].fill(0x5A);
        d
    }

    fn fixture(free: u64) -> Fixture {
        let t = tempfile::tempdir().unwrap();
        let b = t.path();
        let setup = LinuxSetup {
            media_fat: b.join("media/fat"),
            root: b.to_path_buf(),
            meminfo: b.join("meminfo"),
            mounts: b.join("mounts"),
            disk: b.join("mmcblk0"),
            tmp: b.join("tmp"),
        };
        std::fs::create_dir_all(setup.media_fat.join("linux")).unwrap();
        std::fs::create_dir_all(&setup.tmp).unwrap();
        std::fs::write(b.join("MiSTer.version"), "260912").unwrap();
        std::fs::write(
            &setup.meminfo,
            "MemTotal: 511000 kB\nMemAvailable: 200000 kB\n",
        )
        .unwrap();
        std::fs::write(
            &setup.mounts,
            format!(
                "{} {} exfat rw 0 0\n",
                setup.partition(1).display(),
                setup.media_fat.display()
            ),
        )
        .unwrap();
        std::fs::write(&setup.disk, mbr(2, UBOOT_PARTITION_TYPE, 2048)).unwrap();
        std::fs::write(setup.partition(2), vec![0xFFu8; 4096]).unwrap();
        let linux = setup.media_fat.join("linux");
        std::fs::write(linux.join("linux.img"), b"old image").unwrap();
        std::fs::write(linux.join("zImage_dtb"), b"old kernel").unwrap();
        std::fs::create_dir_all(linux.join("gamecontrollerdb")).unwrap();
        std::fs::write(
            linux.join("gamecontrollerdb/gamecontrollerdb_user.txt"),
            b"mine",
        )
        .unwrap();
        std::fs::write(linux.join("hostname"), b"MiSTer-livingroom").unwrap();
        let archive = zip::test_zip::entries(&[
            ("files/linux/linux.img", b"new image", true),
            ("files/linux/zImage_dtb", b"new kernel", true),
            ("files/linux/uboot.img", b"UBOOT-NEW-BYTES", false),
            (
                "files/linux/gamecontrollerdb/gamecontrollerdb.txt",
                b"db",
                false,
            ),
            ("files/linux/updateboot", b"#!/bin/sh", false),
            ("files/MiSTer", b"not extracted", false),
        ]);
        let fetcher = MemFetcher::default();
        fetcher.add("https://x/linux_release_20261012.7z", &archive);
        let release = Release {
            url: "https://x/linux_release_20261012.7z".into(),
            hash: format!("{:x}", md5::compute(&archive)),
            size: archive.len() as u64,
            version: "261012".into(),
        };
        let sys = FakeSystem {
            blocks: HashSet::from([setup.disk.clone(), setup.partition(2)]),
            free,
            copied: Mutex::new(Vec::new()),
            fat_on_p1: false,
        };
        Fixture {
            _t: t,
            setup,
            sys,
            fetcher,
            release,
        }
    }

    fn run(f: &Fixture) -> Result<LinuxUpdated, LinuxError> {
        update(
            &f.setup,
            &f.release,
            &f.fetcher,
            &ZipExtractor,
            &f.sys,
            &NoProgress,
            &AtomicBool::new(false),
        )
    }

    #[test]
    fn installs_the_release_and_writes_the_bootloader() {
        let f = fixture(1 << 30);
        let r = run(&f).unwrap();
        assert_eq!(r.version, "261012");
        assert!(r.uboot_written);
        let linux = f.setup.media_fat.join("linux");
        assert_eq!(
            std::fs::read(linux.join("linux.img")).unwrap(),
            b"new image"
        );
        assert_eq!(
            std::fs::read(linux.join("linux.img.prev")).unwrap(),
            b"old image"
        );
        assert_eq!(
            std::fs::read(linux.join("zImage_dtb")).unwrap(),
            b"new kernel"
        );
        assert_eq!(
            std::fs::read(linux.join("zImage_dtb.prev")).unwrap(),
            b"old kernel"
        );
        assert!(
            !linux.join("gamecontrollerdb/gamecontrollerdb.txt").exists(),
            "gamecontrollerdb/ is kept"
        );
        assert!(!linux.join("linux.img.new").exists());
        assert!(!f.setup.media_fat.join("linux.update").exists());
        assert!(!f.setup.media_fat.join("linux.7z").exists());
        assert_eq!(f.sys.copied.lock().unwrap().as_slice(), ["etc/hostname"]);
        let disk = std::fs::read(&f.setup.disk).unwrap();
        assert!(
            disk[512..1024].iter().all(|&b| b == 0),
            "saved environment erased"
        );
        assert_eq!(&disk[..2], &[0, 0], "the MBR is untouched");
        let part = std::fs::read(f.setup.partition(2)).unwrap();
        assert_eq!(&part[..15], b"UBOOT-NEW-BYTES");
        assert!(
            f.setup
                .tmp
                .join("downloader_needs_reboot_after_linux_update")
                .is_file()
        );
        assert!(super::super::reboot_pending());
        remove_previous(&f.setup).unwrap();
        assert!(!linux.join("linux.img.prev").exists());
    }

    fn untouched(f: &Fixture) {
        let linux = f.setup.media_fat.join("linux");
        assert_eq!(
            std::fs::read(linux.join("linux.img")).unwrap(),
            b"old image"
        );
        assert_eq!(
            std::fs::read(linux.join("zImage_dtb")).unwrap(),
            b"old kernel"
        );
        assert!(!linux.join("linux.img.prev").exists());
        assert_eq!(
            std::fs::read(f.setup.partition(2)).unwrap(),
            vec![0xFFu8; 4096]
        );
        assert!(
            std::fs::read(&f.setup.disk).unwrap()[512..1024]
                .iter()
                .all(|&b| b == 0x5A)
        );
        assert!(!f.setup.media_fat.join("linux.update").exists());
    }

    #[test]
    fn refuses_unless_every_precondition_holds() {
        // up to date
        let f = fixture(1 << 30);
        std::fs::write(f.setup.root.join("MiSTer.version"), "261012").unwrap();
        assert!(matches!(run(&f), Err(LinuxError::UpToDate)));
        // not enough space
        let f = fixture(1000);
        assert!(matches!(run(&f), Err(LinuxError::Refused(_))));
        untouched(&f);
        // not enough memory
        let f = fixture(1 << 30);
        std::fs::write(&f.setup.meminfo, "MemAvailable: 40000 kB\n").unwrap();
        assert!(matches!(run(&f), Err(LinuxError::Refused(_))));
        untouched(&f);
        // /media/fat not from the boot disk
        let f = fixture(1 << 30);
        std::fs::write(&f.setup.mounts, "/dev/sda1 /media/fat exfat rw 0 0\n").unwrap();
        assert!(matches!(run(&f), Err(LinuxError::Refused(_))));
        untouched(&f);
        // the kernel's own name of its root device, another device
        let f = fixture(1 << 30);
        std::fs::write(
            &f.setup.mounts,
            format!("/dev/root {} exfat rw 0 0\n", f.setup.media_fat.display()),
        )
        .unwrap();
        assert!(matches!(run(&f), Err(LinuxError::Refused(_))));
        untouched(&f);
        // the u-boot partition is not a block device
        let mut f = fixture(1 << 30);
        f.sys.blocks.remove(&f.setup.partition(2));
        assert!(matches!(run(&f), Err(LinuxError::Refused(_))));
        untouched(&f);
        // wrong partition type
        let f = fixture(1 << 30);
        std::fs::write(&f.setup.disk, mbr(2, 0x0B, 2048)).unwrap();
        assert!(matches!(run(&f), Err(LinuxError::Refused(_))));
        // partition too small for uboot.img (15 bytes > 0 sectors)
        let f = fixture(1 << 30);
        std::fs::write(&f.setup.disk, mbr(2, UBOOT_PARTITION_TYPE, 0)).unwrap();
        let e = run(&f);
        assert!(matches!(e, Err(LinuxError::Refused(_))), "{e:?}");
        untouched(&f);
    }

    #[test]
    fn a_bad_download_changes_nothing() {
        let mut f = fixture(1 << 30);
        f.release.hash = "00".into();
        assert!(matches!(run(&f), Err(LinuxError::Failed(_))));
        untouched(&f);
        assert!(!f.setup.media_fat.join("linux.7z").exists());
        let f = fixture(1 << 30);
        f.fetcher.add(&f.release.url, b"not a zip at all");
        let mut f = f;
        f.release.hash = format!("{:x}", md5::compute(b"not a zip at all"));
        f.release.size = 16;
        assert!(matches!(run(&f), Err(LinuxError::Failed(_))));
        untouched(&f);
    }

    /// A real MiSTer: the kernel mounted `/media/fat` from `root=`, so
    /// `/proc/mounts` says `/dev/root`; its device number is the first
    /// partition's.
    #[test]
    fn the_kernel_s_root_device_is_the_first_partition() {
        let mut f = fixture(1 << 30);
        std::fs::write(
            &f.setup.mounts,
            format!("/dev/root {} exfat rw 0 0\n", f.setup.media_fat.display()),
        )
        .unwrap();
        f.sys.fat_on_p1 = true;
        assert_eq!(
            check_boot_disk(&f.setup, &f.sys, 0),
            Ok(f.setup.partition(2))
        );
        // nothing mounted there at all: refused whatever the numbers say
        std::fs::write(&f.setup.mounts, "/dev/root / ext4 ro 0 0\n").unwrap();
        assert!(check_boot_disk(&f.setup, &f.sys, 0).is_err());
    }

    #[test]
    fn old_layout_uses_partition_3() {
        let mut f = fixture(1 << 30);
        std::fs::write(&f.setup.disk, mbr(3, UBOOT_PARTITION_TYPE, 2048)).unwrap();
        std::fs::write(f.setup.partition(3), vec![0u8; 4096]).unwrap();
        f.sys.blocks.insert(f.setup.partition(3));
        run(&f).unwrap();
        assert_eq!(
            &std::fs::read(f.setup.partition(3)).unwrap()[..15],
            b"UBOOT-NEW-BYTES"
        );
        assert_eq!(
            std::fs::read(f.setup.partition(2)).unwrap(),
            vec![0xFFu8; 4096]
        );
    }

    #[test]
    fn release_and_meminfo_parsing() {
        let j = super::super::json::parse(
            br#"{"url": "https://a/b.7z", "hash": "h", "size": 5, "version": "20261012"}"#,
        )
        .unwrap();
        assert_eq!(Release::from_json(&j).unwrap().version, "261012");
        for url in [
            "http://192.168.1.2/b.7z",
            "file:///media/fat/b.7z",
            "https://localhost/b",
        ] {
            let j = super::super::json::parse(
                format!(r#"{{"url": "{url}", "hash": "h", "size": 5, "version": "20261012"}}"#)
                    .as_bytes(),
            )
            .unwrap();
            assert_eq!(Release::from_json(&j), None, "{url}");
        }
        assert_eq!(
            mem_available("MemAvailable:   1024 kB\n"),
            Some(1024 * 1024)
        );
        assert_eq!(mem_available(""), None);
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("dev");
        std::fs::write(&p, vec![1u8; 2048]).unwrap();
        write_verified(&p, 512, &[7u8; 512]).unwrap();
        let d = std::fs::read(&p).unwrap();
        assert!(d[512..1024].iter().all(|&b| b == 7) && d[0] == 1 && d[1024] == 1);
    }

    /// With `MISTER_LINUX_RELEASE=<linux_release_*.7z>` (and optionally
    /// `MISTER_LINUX_RELEASE_EXTRACTED=<its files/linux extracted by
    /// 7-Zip>`), unpacks a real release with the 7z reader and compares.
    #[cfg(feature = "mister-linux-update")]
    #[test]
    fn unpacks_a_real_release() {
        let Some(archive) = std::env::var_os("MISTER_LINUX_RELEASE").map(PathBuf::from) else {
            eprintln!("MISTER_LINUX_RELEASE not set: real release test skipped");
            return;
        };
        let t = tempfile::tempdir().unwrap();
        let size = SevenZip.unpacked_size(&archive, "files/linux/").unwrap();
        assert!(size > 300 << 20, "{size}");
        let hwm = |s: &str| {
            s.lines()
                .find(|l| l.starts_with("VmHWM:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
                .unwrap_or(0)
        };
        let before = hwm(&std::fs::read_to_string("/proc/self/status").unwrap());
        let start = std::time::Instant::now();
        SevenZip
            .extract(&archive, "files/linux/", t.path(), &AtomicBool::new(false))
            .unwrap();
        let after = hwm(&std::fs::read_to_string("/proc/self/status").unwrap());
        eprintln!(
            "unpacked {size} bytes in {:?}, peak RSS {} KiB -> {} KiB",
            start.elapsed(),
            before,
            after
        );
        assert!(t.path().join("linux.img").is_file());
        assert!(
            !t.path().join("MiSTer").exists(),
            "only files/linux/ is unpacked"
        );
        if let Some(reference) =
            std::env::var_os("MISTER_LINUX_RELEASE_EXTRACTED").map(PathBuf::from)
        {
            for name in [
                "linux.img",
                "zImage_dtb",
                "uboot.img",
                "gamecontrollerdb/gamecontrollerdb.txt",
            ] {
                assert_eq!(
                    fetch::md5_file(&t.path().join(name)),
                    fetch::md5_file(&reference.join(name)),
                    "{name}"
                );
            }
        }
    }
}
