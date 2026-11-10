//! Game drives: what Batocera's storage requests need on MiSTer
//! (`Window::processStorageRequest`, `ApiSystem::mergeDrive`,
//! `ignoreDevicePermanently` and `prepareDrive`, done by
//! `batocera-storage-manager` there).
//!
//! * [`detect`]: the drives to ask about. A USB drive `usbmount` mounted
//!   on `/media/usbN` with a games folder of MiSTer's layout (`games/`,
//!   or a system's folder at its top) that was neither merged nor ignored
//!   gives a [`MergeRequest`] (Batocera's `REQUEST_MERGE`; never Main's
//!   root drive, always merged when Main's storage is USB); a USB disk
//!   with nothing mounted and no file system MiSTer mounts (no vfat,
//!   exfat, ext or ntfs in its partitions or on the whole disk) gives a
//!   [`FormatRequest`] (`REQUEST_FORMAT`). The device's model and size
//!   come from sysfs, its id from the file system
//!   ([`fs_probe`](crate::app::mister::fs_probe)) or, for a disk to
//!   format, from its USB serial number.
//! * [`merge`] and [`ignore`]: the choice kept in `game_drives.cfg`
//!   (see [`game_drives`]); a drive without an id is merged until it is
//!   unplugged.
//! * [`prepare`]: FORMAT & MERGE. The disk is checked twice (when asked
//!   and right before writing): a USB disk (`sdX`, on a USB bus in
//!   sysfs), not the SD card, not the drive of `/media/fat`, nothing of it
//!   mounted, the same size as when asked; it is then opened with
//!   `O_EXCL` (the kernel refuses while a partition is in use), erased
//!   and formatted as exFAT with `games/<folder>` for every system
//!   ([`exfat`](super::exfat)), its partition table read again
//!   (`BLKRRPART`) so `usbmount` mounts it, and its file system id
//!   recorded as merged.
//!
//! Cost: called on mount table changes and block device arrivals only
//! (the watch is in `guis::mister::game_drives`); one read of
//! `/proc/self/mounts`, one 4 KiB read per USB drive, a few sysfs files
//! per drive, one listing of each new drive's top folder.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use super::Roots;
use super::exfat;
use crate::app::mister::game_drives::{self, Choice, Choices, Layout};
use crate::app::mister::{fs_probe, mounts};

/// The game drives' layout of `roots`.
pub fn layout(roots: &Roots) -> Layout {
    Layout {
        root: roots.root.clone(),
        proc_dir: roots.proc_dir.clone(),
        media: roots.media.clone(),
        fat: roots.media_fat.clone(),
    }
}

/// Batocera's `REQUEST_MERGE`: a mounted drive with games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeRequest {
    /// The partition (`/dev/sda1`).
    pub device: String,
    pub model: String,
    /// Its size, as `lsblk` shows it (`29.8G`).
    pub size: String,
    /// `/media/usb0`.
    pub mount: String,
    /// The file system id; `None`: the YES / NO box, merged for this
    /// session only.
    pub id: Option<String>,
}

/// Batocera's `REQUEST_FORMAT`: a disk without a usable file system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatRequest {
    /// The disk (`/dev/sdb`).
    pub device: String,
    pub model: String,
    pub size: String,
    /// Its USB serial number; `None`: the two-button box.
    pub id: Option<String>,
    /// `sdb`.
    pub disk: String,
    /// Its size in bytes when it was found.
    pub bytes: u64,
}

/// A storage request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Merge(MergeRequest),
    Format(FormatRequest),
}

impl Request {
    /// What tells the same drive from another while it stays plugged in.
    pub fn key(&self) -> String {
        match self {
            Request::Merge(m) => format!("merge\t{}\t{}", m.mount, m.device),
            Request::Format(f) => format!("format\t{}\t{}", f.device, f.bytes),
        }
    }
}

/// What [`detect`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Detection {
    /// The merged storages mounted ([`game_drives::merged_keys`]).
    pub storages: Vec<String>,
    /// The drives to ask about.
    pub requests: Vec<Request>,
    /// The keys of every drive that could be asked about now (asked or
    /// not): the others were unplugged.
    pub present: Vec<String>,
    /// The mounted USB devices (`/dev/sda1`).
    pub mounted: Vec<String>,
}

/// `lsblk`'s size: binary units, one decimal unless whole (`29.8G`,
/// `500G`, `512M`).
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "K", "M", "G", "T", "P"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    let tenths = (value * 10.0).round() as u64;
    if tenths.is_multiple_of(10) {
        format!("{}{}", tenths / 10, UNITS[unit])
    } else {
        format!("{}.{}{}", tenths / 10, tenths % 10, UNITS[unit])
    }
}

/// A sysfs attribute, trimmed.
fn attr(path: &Path) -> Option<String> {
    let s = fs::read_to_string(path).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

/// `/sys/class/block/<name>`, followed.
fn class_block(roots: &Roots, name: &str) -> Option<PathBuf> {
    fs::canonicalize(roots.sys.join("class/block").join(name)).ok()
}

/// The disk of a partition (`sda1` → `sda`); a disk is its own.
fn disk_of(roots: &Roots, name: &str) -> String {
    match class_block(roots, name) {
        Some(p) if p.join("partition").exists() => p
            .parent()
            .and_then(Path::file_name)
            .map_or_else(|| name.to_owned(), |n| n.to_string_lossy().into_owned()),
        _ => name.to_owned(),
    }
}

/// Vendor and model of a disk (`SanDisk Ultra`).
fn model(roots: &Roots, disk: &str) -> String {
    let dev = roots.sys.join("block").join(disk).join("device");
    let parts: Vec<String> = ["vendor", "model"]
        .iter()
        .filter_map(|f| attr(&dev.join(f)))
        .collect();
    parts.join(" ")
}

/// The size of a block device (sysfs counts 512-byte sectors).
fn device_bytes(roots: &Roots, name: &str) -> u64 {
    class_block(roots, name)
        .and_then(|p| attr(&p.join("size")))
        .and_then(|s| s.parse::<u64>().ok())
        .map_or(0, |s| s * 512)
}

/// Whether a disk sits on a USB bus.
fn is_usb_disk(roots: &Roots, disk: &str) -> bool {
    fs::canonicalize(roots.sys.join("block").join(disk))
        .is_ok_and(|p| p.to_string_lossy().contains("/usb"))
}

/// The USB serial number of a disk (`usb-<vendor>:<product>-<serial>`),
/// from the first USB device above it in sysfs.
fn usb_serial(roots: &Roots, disk: &str) -> Option<String> {
    let mut dir = fs::canonicalize(roots.sys.join("block").join(disk).join("device")).ok()?;
    while dir.pop() {
        if let Some(serial) = attr(&dir.join("serial")) {
            let vendor = attr(&dir.join("idVendor")).unwrap_or_default();
            let product = attr(&dir.join("idProduct")).unwrap_or_default();
            return Some(format!("usb-{vendor}:{product}-{serial}"));
        }
        if dir == roots.sys {
            break;
        }
    }
    None
}

/// The disk's logical sector size.
fn sector_size(roots: &Roots, disk: &str) -> u32 {
    attr(
        &roots
            .sys
            .join("block")
            .join(disk)
            .join("queue/logical_block_size"),
    )
    .and_then(|s| s.parse().ok())
    .filter(|s: &u32| s.is_power_of_two() && (512..=4096).contains(s))
    .unwrap_or(512)
}

/// Whether `source` (`/dev/sda1`) is the disk `disk` or one of its
/// partitions.
fn is_on_disk(source: &str, disk: &str) -> bool {
    source
        .strip_prefix("/dev/")
        .and_then(|n| n.strip_prefix(disk))
        .is_some_and(|rest| rest.bytes().all(|c| c.is_ascii_digit()))
}

/// Reads `len` bytes at `offset` (fewer at the end).
fn read_at(file: &File, offset: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; len];
    let mut n = 0;
    while n < len {
        match file.read_at(&mut buf[n..], offset + n as u64) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    buf.truncate(n);
    Ok(buf)
}

/// Whether the disk `file` holds a file system MiSTer mounts: on the
/// whole disk, or in a partition of its MBR (logical ones included) or
/// GPT.
pub fn has_filesystem(file: &File, sector_size: u32) -> io::Result<bool> {
    let ss = u64::from(sector_size);
    let probe = |lba: u64| -> io::Result<bool> {
        Ok(fs_probe::identify(&read_at(file, lba * ss, fs_probe::PROBE_SIZE)?).is_some())
    };
    let first = read_at(file, 0, fs_probe::PROBE_SIZE.max(sector_size as usize))?;
    if fs_probe::identify(&first).is_some() {
        return Ok(true);
    }
    if first.len() < 512 || first[510] != 0x55 || first[511] != 0xAA {
        return Ok(false);
    }
    let entry = |b: &[u8], i: usize| {
        let e = &b[446 + 16 * i..462 + 16 * i];
        (
            e[4],
            u64::from(u32::from_le_bytes(e[8..12].try_into().expect("4 bytes"))),
        )
    };
    for i in 0..4 {
        let (kind, start) = entry(&first, i);
        match kind {
            0 => {}
            0xEE => {
                // GPT: the header at LBA 1
                let h = read_at(file, ss, 512)?;
                if h.len() < 92 || &h[..8] != b"EFI PART" {
                    continue;
                }
                let at = u64::from_le_bytes(h[72..80].try_into().expect("8 bytes"));
                let count = u32::from_le_bytes(h[80..84].try_into().expect("4 bytes")).min(256);
                let size = u32::from_le_bytes(h[84..88].try_into().expect("4 bytes"));
                if !(128..=1024).contains(&size) {
                    continue;
                }
                let table = read_at(file, at * ss, (count * size) as usize)?;
                for e in table.chunks(size as usize).filter(|e| e.len() >= 48) {
                    if e[..16].iter().any(|&b| b != 0) {
                        let start = u64::from_le_bytes(e[32..40].try_into().expect("8 bytes"));
                        if probe(start)? {
                            return Ok(true);
                        }
                    }
                }
            }
            0x05 | 0x0F | 0x85 => {
                // the logical partitions: a chain of EBRs
                let mut ebr = start;
                for _ in 0..64 {
                    let b = read_at(file, ebr * ss, 512)?;
                    if b.len() < 512 || b[510] != 0x55 || b[511] != 0xAA {
                        break;
                    }
                    let (kind, rel) = entry(&b, 0);
                    if kind != 0 && probe(ebr + rel)? {
                        return Ok(true);
                    }
                    let (next_kind, next) = entry(&b, 1);
                    if next_kind == 0 || next == 0 {
                        break;
                    }
                    ebr = start + next;
                }
            }
            _ => {
                if probe(start)? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// The drives to ask about now (see the module docs). `folders`: every
/// system's games folder names; `disks`: also look for disks to format.
pub fn detect(roots: &Roots, choices: &Choices, folders: &[String], disks: bool) -> Detection {
    let layout = layout(roots);
    let text = layout.read_mounts();
    let mut out = Detection {
        storages: game_drives::merged_keys(&layout, choices, &text),
        ..Detection::default()
    };
    // Main's root drive (Main's storage on USB): merged, never asked about
    let main_root = game_drives::main_root_usb(&layout, &text);
    for usb in game_drives::usb_mounts(&text) {
        out.mounted.push(usb.source.clone());
        let id = game_drives::drive_id(&layout, &usb.source);
        let decided = main_root.as_deref() == Some(usb.mount_point.as_str())
            || match &id {
                Some(id) => choices.get(id).is_some(),
                None => game_drives::is_merged_for_session(&usb.source),
            };
        let name = usb.source.trim_start_matches("/dev/");
        let request = Request::Merge(MergeRequest {
            device: usb.source.clone(),
            model: model(roots, &disk_of(roots, name)),
            size: size_text(device_bytes(roots, name)),
            mount: usb.mount_point.clone(),
            id,
        });
        out.present.push(request.key());
        if !decided && game_drives::has_games_folder(&layout.map(&usb.mount_point), folders) {
            out.requests.push(request);
        }
    }
    if disks {
        let entries = mounts::parse_mounts(&text);
        for request in unformatted_disks(roots, &entries) {
            out.present.push(request.key());
            let ignored = matches!(&request, Request::Format(f)
                if f.id.as_deref().is_some_and(|id| choices.get(id).is_some()));
            if !ignored {
                out.requests.push(request);
            }
        }
    }
    out
}

/// The USB disks with nothing mounted and no usable file system.
fn unformatted_disks(roots: &Roots, entries: &[mounts::MountEntry]) -> Vec<Request> {
    let Ok(rd) = fs::read_dir(roots.sys.join("block")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rd
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_disk_name(n))
        .collect();
    names.sort();
    let mut out = Vec::new();
    for disk in names {
        let bytes = device_bytes(roots, &disk);
        if bytes == 0
            || !is_usb_disk(roots, &disk)
            || entries.iter().any(|m| is_on_disk(&m.source, &disk))
        {
            continue;
        }
        let device = format!("/dev/{disk}");
        let formatted = File::open(roots.map(&device))
            .and_then(|f| has_filesystem(&f, sector_size(roots, &disk)));
        match formatted {
            Ok(false) => out.push(Request::Format(FormatRequest {
                model: model(roots, &disk),
                size: size_text(bytes),
                id: usb_serial(roots, &disk),
                device,
                disk,
                bytes,
            })),
            Ok(true) => {}
            Err(e) => log::warn!("MiSTer: cannot read {device}: {e}"),
        }
    }
    out
}

/// A USB mass storage disk's name (`sda`, `sdab`).
fn is_disk_name(name: &str) -> bool {
    name.strip_prefix("sd")
        .is_some_and(|r| !r.is_empty() && r.bytes().all(|c| c.is_ascii_lowercase()))
}

/// Batocera's `mergeDrive`: the drive is merged from now on (and at the
/// next starts when it has an id).
pub fn merge(roots: &Roots, request: &MergeRequest) -> Result<(), String> {
    let text = layout(roots).read_mounts();
    if !game_drives::usb_mounts(&text)
        .iter()
        .any(|u| u.mount_point == request.mount && u.source == request.device)
    {
        return Err(format!("{} is not mounted any more", request.device));
    }
    match &request.id {
        Some(id) => game_drives::remember(id, Choice::Merge).map_err(|e| e.to_string())?,
        None => game_drives::merge_for_session(&request.device),
    }
    log::info!("MiSTer: merged {} ({})", request.device, request.mount);
    Ok(())
}

/// Batocera's `ignoreDevicePermanently`.
pub fn ignore(id: &str) -> Result<(), String> {
    game_drives::remember(id, Choice::Ignore).map_err(|e| e.to_string())?;
    log::info!("MiSTer: drive {id} ignored");
    Ok(())
}

/// Whether the disk of `request` may be erased (see the module docs).
pub fn check_formattable(roots: &Roots, request: &FormatRequest) -> Result<(), String> {
    let disk = &request.disk;
    if !is_disk_name(disk) || request.device != format!("/dev/{disk}") {
        return Err(format!("{} is not a USB disk", request.device));
    }
    if !is_usb_disk(roots, disk) {
        return Err(format!("{} is not on a USB bus", request.device));
    }
    let text = layout(roots).read_mounts();
    let entries = mounts::parse_mounts(&text);
    let main_root = game_drives::main_root_usb(&layout(roots), &text);
    if let Some(m) = entries.iter().find(|m| is_on_disk(&m.source, disk)) {
        let what = if m.mount_point == crate::app::mister::paths::MEDIA_FAT {
            "the SD card's"
        } else if main_root.as_deref() == Some(m.mount_point.as_str()) {
            "MiSTer's storage, a"
        } else {
            "a"
        };
        return Err(format!(
            "{} holds {what} mounted file system ({})",
            request.device, m.mount_point
        ));
    }
    let bytes = device_bytes(roots, disk);
    if bytes != request.bytes {
        return Err(format!("{} changed (size {bytes})", request.device));
    }
    Ok(())
}

/// Batocera's `prepareDrive`, as exFAT: erases the disk of `request`,
/// formats it with `games/<folder>` for `folders`, and merges it. Returns
/// the new file system's id.
pub fn prepare(
    roots: &Roots,
    request: &FormatRequest,
    folders: &[String],
) -> Result<String, String> {
    check_formattable(roots, request)?;
    let path = roots.map(&request.device);
    let dev = open_exclusive(&path).map_err(|e| format!("{}: {e}", request.device))?;
    // checked again with the device held
    check_formattable(roots, request)?;
    log::info!(
        "MiSTer: formatting {} ({}, {}) as exFAT",
        request.device,
        request.model,
        request.size
    );
    let formatted = exfat::format_disk(
        &dev,
        request.bytes,
        sector_size(roots, &request.disk),
        folders,
        &mut |p| log::debug!("MiSTer: format {p}%"),
    )
    .map_err(|e| format!("{}: {e}", request.device))?;
    // recorded before the kernel sees the partition, so the mount that
    // follows is a merged drive's
    game_drives::remember(&formatted.uuid, Choice::Merge).map_err(|e| e.to_string())?;
    if let Err(e) = crate::core::sys::block::reread_partitions(&dev) {
        log::warn!(
            "MiSTer: {} formatted, its partition table not read again: {e}",
            request.device
        );
    }
    log::info!(
        "MiSTer: {} formatted ({}, {} folders)",
        request.device,
        formatted.uuid,
        formatted.folders.len()
    );
    Ok(formatted.uuid)
}

/// Opens a device for writing, `O_EXCL`: a block device in use (a
/// partition mounted) is refused by the kernel. Anything but a block
/// device is refused too (outside tests, which use image files).
fn open_exclusive(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
    let file = File::options()
        .read(true)
        .write(true)
        .custom_flags(libc::O_EXCL)
        .open(path)?;
    if !cfg!(test) && !file.metadata()?.file_type().is_block_device() {
        return Err(io::Error::other("not a block device"));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn mkdir(p: &Path) {
        fs::create_dir_all(p).unwrap();
    }

    /// A fake MiSTer with a USB disk `sda` (partition `sda1`, exFAT,
    /// mounted on usb0) and a USB disk `sdb` (blank, 64 MiB).
    fn fake() -> (tempfile::TempDir, Roots) {
        let t = tempfile::tempdir().unwrap();
        let r = Roots::under(t.path());
        mkdir(&r.proc_dir.join("self"));
        fs::write(
            r.proc_dir.join("self/mounts"),
            "/dev/mmcblk0p1 /media/fat exfat rw 0 0\n/dev/sda1 /media/usb0 exfat rw 0 0\n",
        )
        .unwrap();
        // sysfs: the devices, the class and block links
        let usb = r
            .sys
            .join("devices/platform/soc/ffb40000.usb/usb1/1-1/1-1.1");
        for (disk, serial, bytes) in [("sda", "AAA", 32u64 << 30), ("sdb", "BBB", 64 << 20)] {
            let port = usb.join(format!("port-{disk}"));
            mkdir(&port);
            fs::write(port.join("serial"), format!("{serial}\n")).unwrap();
            fs::write(port.join("idVendor"), "0781\n").unwrap();
            fs::write(port.join("idProduct"), "5581\n").unwrap();
            let dev = port.join("host0/target0:0:0/0:0:0:0");
            fs::write(port.join("dummy"), "").unwrap();
            mkdir(&dev);
            fs::write(dev.join("vendor"), "SanDisk \n").unwrap();
            fs::write(dev.join("model"), "Ultra           \n").unwrap();
            let block = dev.join("block").join(disk);
            mkdir(&block.join("queue"));
            fs::write(block.join("size"), format!("{}\n", bytes / 512)).unwrap();
            fs::write(block.join("queue/logical_block_size"), "512\n").unwrap();
            symlink(&dev, block.join("device")).unwrap();
            mkdir(&r.sys.join("block"));
            mkdir(&r.sys.join("class/block"));
            symlink(&block, r.sys.join("block").join(disk)).unwrap();
            symlink(&block, r.sys.join("class/block").join(disk)).unwrap();
        }
        let part = usb.join("port-sda/host0/target0:0:0/0:0:0:0/block/sda/sda1");
        mkdir(&part);
        fs::write(part.join("partition"), "1\n").unwrap();
        fs::write(
            part.join("size"),
            format!("{}\n", (32u64 << 30) / 512 - 2048),
        )
        .unwrap();
        symlink(&part, r.sys.join("class/block/sda1")).unwrap();
        // the device nodes
        mkdir(&r.root.join("dev"));
        let mut sb = vec![0u8; 4096];
        sb[3..11].copy_from_slice(b"EXFAT   ");
        sb[100..104].copy_from_slice(&0xCAFE_F00Du32.to_le_bytes());
        fs::write(r.root.join("dev/sda1"), &sb).unwrap();
        fs::write(r.root.join("dev/sda"), vec![0u8; 8192]).unwrap();
        let sdb = File::create(r.root.join("dev/sdb")).unwrap();
        sdb.set_len(64 << 20).unwrap();
        (t, r)
    }

    #[test]
    fn sizes_like_lsblk() {
        assert_eq!(size_text(32_015_679_488), "29.8G");
        assert_eq!(size_text(500 << 30), "500G");
        assert_eq!(size_text(512 << 20), "512M");
        assert_eq!(size_text(2_000_398_934_016), "1.8T");
        assert_eq!(size_text(100), "100B");
    }

    #[test]
    fn a_drive_with_games_is_asked_about_once_decided_not() {
        let _lock = crate::core::test_lock::lock();
        let (_t, r) = fake();
        let home = tempfile::tempdir().unwrap();
        crate::core::utils::file_system_util::set_home_path(home.path().to_str().unwrap());
        let folders = vec!["NES".to_owned()];
        // no games folder: nothing to ask
        let d = detect(&r, &Choices::default(), &folders, false);
        assert!(d.requests.is_empty());
        assert_eq!(d.mounted, ["/dev/sda1"]);
        assert_eq!(d.present.len(), 1);

        mkdir(&r.media.join("usb0/games/NES"));
        let d = detect(&r, &Choices::default(), &folders, false);
        assert_eq!(
            d.requests,
            [Request::Merge(MergeRequest {
                device: "/dev/sda1".into(),
                model: "SanDisk Ultra".into(),
                size: "32G".into(),
                mount: "/media/usb0".into(),
                id: Some("CAFE-F00D".into()),
            })]
        );
        assert!(d.storages.is_empty());

        // YES: merged (and kept), not asked again
        let Request::Merge(m) = &d.requests[0] else {
            panic!()
        };
        merge(&r, m).unwrap();
        let choices = Choices::load();
        assert_eq!(choices.get("CAFE-F00D"), Some(Choice::Merge));
        let d = detect(&r, &choices, &folders, false);
        assert!(d.requests.is_empty());
        assert_eq!(d.storages, ["/media/usb0\t/dev/sda1"]);
        // IGNORE FOREVER
        ignore("CAFE-F00D").unwrap();
        let choices = Choices::load();
        assert!(detect(&r, &choices, &folders, false).requests.is_empty());
        assert!(detect(&r, &choices, &folders, false).storages.is_empty());
        // Main's storage on USB: its drive is never asked about, merged
        // even when ignored, and never offered to format
        mkdir(&r.media_fat.join("config"));
        fs::write(r.media_fat.join("config/device.bin"), 1i32.to_le_bytes()).unwrap();
        let d = detect(&r, &Choices::default(), &folders, true);
        assert!(d.requests.iter().all(|q| !matches!(q, Request::Merge(_))));
        assert_eq!(d.storages, ["/media/usb0\t/dev/sda1"]);
        let mut sda = FormatRequest {
            device: "/dev/sda".into(),
            model: String::new(),
            size: String::new(),
            id: None,
            disk: "sda".into(),
            bytes: 32 << 30,
        };
        assert!(
            check_formattable(&r, &sda)
                .unwrap_err()
                .contains("MiSTer's storage")
        );
        sda.bytes = 0;
        assert!(prepare(&r, &sda, &[]).is_err());
        fs::remove_file(r.media_fat.join("config/device.bin")).unwrap();
        // a drive gone: nothing merged
        let mut gone = m.clone();
        gone.mount = "/media/usb3".into();
        assert!(merge(&r, &gone).is_err());
        crate::core::utils::file_system_util::set_home_path("");
    }

    #[test]
    fn a_blank_usb_disk_is_offered_to_format() {
        let (_t, r) = fake();
        let d = detect(&r, &Choices::default(), &[], true);
        assert_eq!(
            d.requests,
            [Request::Format(FormatRequest {
                device: "/dev/sdb".into(),
                model: "SanDisk Ultra".into(),
                size: "64M".into(),
                id: Some("usb-0781:5581-BBB".into()),
                disk: "sdb".into(),
                bytes: 64 << 20,
            })]
        );
        // a disk with a mounted partition (sda) is never offered
        assert!(d.requests.iter().all(|q| !q.key().contains("/dev/sda\t")));
        // ignored forever: present, not asked
        let d = detect(&r, &Choices::parse("ignore usb-0781:5581-BBB"), &[], true);
        assert!(d.requests.is_empty());
        assert_eq!(d.present.len(), 2);
    }

    #[test]
    fn filesystems_found_in_partitions() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("disk");
        let f = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&p)
            .unwrap();
        f.set_len(8 << 20).unwrap();
        assert!(!has_filesystem(&f, 512).unwrap());
        // an MBR with a partition holding nothing known
        let (mbr, start, _) = exfat::mbr(16384, 512, 1);
        f.write_all_at(&mbr, 0).unwrap();
        assert!(!has_filesystem(&f, 512).unwrap());
        // FAT32 in it
        let mut b = vec![0u8; 512];
        b[0x52..0x5A].copy_from_slice(b"FAT32   ");
        b[510] = 0x55;
        b[511] = 0xAA;
        f.write_all_at(&b, start * 512).unwrap();
        assert!(has_filesystem(&f, 512).unwrap());
        // a logical partition of an extended one
        let mut ext = mbr.clone();
        ext[446 + 4] = 0x0F;
        f.write_all_at(&ext, 0).unwrap();
        f.write_all_at(&[0u8; 512], start * 512).unwrap();
        assert!(!has_filesystem(&f, 512).unwrap());
        let mut ebr = vec![0u8; 512];
        ebr[446 + 4] = 0x07;
        ebr[446 + 8..446 + 12].copy_from_slice(&64u32.to_le_bytes());
        ebr[510] = 0x55;
        ebr[511] = 0xAA;
        f.write_all_at(&ebr, start * 512).unwrap();
        let mut sb = vec![0u8; 512];
        sb[3..11].copy_from_slice(b"EXFAT   ");
        f.write_all_at(&sb, (start + 64) * 512).unwrap();
        assert!(has_filesystem(&f, 512).unwrap());
        // GPT
        let mut pmbr = mbr.clone();
        pmbr[446 + 4] = 0xEE;
        f.write_all_at(&pmbr, 0).unwrap();
        let mut h = vec![0u8; 512];
        h[..8].copy_from_slice(b"EFI PART");
        h[72..80].copy_from_slice(&2u64.to_le_bytes());
        h[80..84].copy_from_slice(&4u32.to_le_bytes());
        h[84..88].copy_from_slice(&128u32.to_le_bytes());
        f.write_all_at(&h, 512).unwrap();
        let mut e = vec![0u8; 128];
        e[0] = 1;
        e[32..40].copy_from_slice(&(start + 64).to_le_bytes());
        f.write_all_at(&e, 1024).unwrap();
        assert!(has_filesystem(&f, 512).unwrap());
    }

    #[test]
    fn format_checks_then_formats_and_merges() {
        let _lock = crate::core::test_lock::lock();
        let (_t, r) = fake();
        let home = tempfile::tempdir().unwrap();
        crate::core::utils::file_system_util::set_home_path(home.path().to_str().unwrap());
        let d = detect(&r, &Choices::default(), &[], true);
        let Request::Format(req) = d.requests[0].clone() else {
            panic!()
        };
        // never a disk with something mounted, the SD card, another size
        let mut sda = req.clone();
        sda.disk = "sda".into();
        sda.device = "/dev/sda".into();
        sda.bytes = 32 << 30;
        assert!(check_formattable(&r, &sda).unwrap_err().contains("mounted"));
        let mut mmc = req.clone();
        mmc.disk = "mmcblk0".into();
        mmc.device = "/dev/mmcblk0".into();
        assert!(check_formattable(&r, &mmc).is_err());
        let mut other = req.clone();
        other.bytes += 512;
        assert!(prepare(&r, &other, &[]).unwrap_err().contains("changed"));
        let mut odd = req.clone();
        odd.device = "/dev/sda".into();
        assert!(check_formattable(&r, &odd).is_err());

        let uuid = prepare(&r, &req, &["NES".into(), "SNES".into()]).unwrap();
        let dev = File::open(r.root.join("dev/sdb")).unwrap();
        assert!(has_filesystem(&dev, 512).unwrap());
        assert_eq!(Choices::load().get(&uuid), Some(Choice::Merge));
        crate::core::utils::file_system_util::set_home_path("");
    }
}
