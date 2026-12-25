//! `mister::disk_layout`: not an ES file (platform layer).
//!
//! The drive a disk image belongs in, for the cores whose drives share
//! extensions: a `.dsk` of the Apple Lisa is a Sony floppy or a `ProFile`
//! hard disk, a `.po`, `.2mg`, `.dsk` or `.woz` of the Apple `IIgs` a 5.25"
//! disk, a 3.5" disk or a hard disk. A `<slot>` knows the extension only;
//! the core's own menu leaves the choice to the user, and Main_MiSTer
//! refuses an `IIgs` image mounted in a drive of another kind
//! (`support/iigs/iigs_fmt.cpp`).
//!
//! The drive is the first of its kind in the core's menu (its `CONF_STR`):
//!
//! | Core | Hard disk | 3.5" (Lisa: Sony, lower Twiggy) | 5.25" |
//! |---|---|---|---|
//! | `Apple-Lisa` | `S0` | `S1` | |
//! | `Apple-IIgs` | `S0` | `S2` | `S3` |
//!
//! Told by the size and the header (`WOZ`'s `INFO`, `2IMG`, `DiskCopy`
//! 4.2). An image that cannot be read or is of no known layout keeps its
//! slot, and so does a slot naming another drive than those above (a
//! user's own `es_systems.cfg`).
//!
//! Cost: at the launch of a game of these two cores only, one `stat` and
//! one read of 84 bytes.

use std::io::Read;
use std::path::Path;

/// Bytes the headers need: `DiskCopy` 4.2's.
const HEADER: usize = 84;

/// The Lisa's floppy images: 400K and 800K Sony disks and 851K Twiggy
/// disks, plain, with their tags, and each in a `DiskCopy` 4.2 file. None is
/// a multiple of [`PROFILE_BLOCK`].
const LISA_FLOPPIES: [u64; 10] = [
    409_600, 409_684, 419_284, 819_200, 819_284, 838_484, 871_424, 871_508, 891_932, 892_928,
];
/// A `ProFile` block: 512 bytes and a 20-byte tag.
const PROFILE_BLOCK: u64 = 532;

const DISK_140K: u64 = 143_360;
const DISK_400K: u64 = 409_600;
const DISK_800K: u64 = 819_200;
/// A raw 5.25" nibble image (35 tracks of 6656 bytes).
const NIBBLES: u64 = 232_960;

/// The drive of an image, from its lowercase extension, its size and its
/// first bytes.
type Probe = fn(&str, u64, &[u8]) -> Option<u32>;

/// The index of the drive (`<file type="s">`) of the core `rbf` that takes
/// the image `path`, whose slot says `declared`; `declared` when the core
/// has one drive for the extension, or the image does not tell.
#[must_use]
pub fn drive_for(rbf: &str, path: &Path, declared: u32) -> u32 {
    let core = rbf.rsplit('/').next().unwrap_or(rbf);
    let (drives, probe): (&[u32], Probe) = match core {
        "Apple-Lisa" => (&[0, 1], lisa_drive),
        "Apple-IIgs" => (&[0, 2, 3], iigs_drive),
        _ => return declared,
    };
    if !drives.contains(&declared) {
        return declared;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let drive = match read_header(path) {
        Ok((size, header)) => probe(&ext, size, &header),
        Err(e) => {
            log::warn!("MiSTer: {}: {e}", path.display());
            None
        }
    };
    match drive {
        Some(drive) if drive != declared => {
            log::info!(
                "MiSTer: {} goes in drive S{drive} of {core}",
                path.display()
            );
            drive
        }
        _ => declared,
    }
}

/// The size and the first [`HEADER`] bytes (fewer in a shorter file).
fn read_header(path: &Path) -> std::io::Result<(u64, Vec<u8>)> {
    let file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let mut header = Vec::with_capacity(HEADER);
    file.take(HEADER as u64).read_to_end(&mut header)?;
    Ok((size, header))
}

fn lisa_drive(_ext: &str, size: u64, header: &[u8]) -> Option<u32> {
    if LISA_FLOPPIES.contains(&size) || disk_copy(size, header).is_some() {
        Some(1)
    } else if size > 0 && size.is_multiple_of(PROFILE_BLOCK) {
        Some(0)
    } else {
        None
    }
}

fn iigs_drive(ext: &str, size: u64, header: &[u8]) -> Option<u32> {
    const HARD_DISK: u32 = 0;
    const DISK_35: u32 = 2;
    const DISK_525: u32 = 3;
    if header.starts_with(b"WOZ1") || header.starts_with(b"WOZ2") {
        // INFO is the first chunk: its version, then the disk type
        return match (header.get(12..16)?, header.get(21)?) {
            (b"INFO", 1) => Some(DISK_525),
            (b"INFO", 2) => Some(DISK_35),
            _ => None,
        };
    }
    if header.starts_with(b"2IMG") {
        let format = le32(header, 12)?;
        let data = match le32(header, 28)? {
            0 => le32(header, 20)? * 512,
            n => n,
        };
        return match (format, data) {
            // nibbles
            (2, _) | (_, DISK_140K) => Some(DISK_525),
            (_, DISK_800K) => Some(DISK_35),
            // ProDOS order, the only one of a hard disk
            (1, _) => Some(HARD_DISK),
            _ => None,
        };
    }
    if let Some(data) = disk_copy(size, header) {
        return matches!(data, DISK_400K | DISK_800K).then_some(DISK_35);
    }
    match (ext, size) {
        ("nib", _) | (_, NIBBLES) => Some(DISK_525),
        ("po" | "do" | "dsk", DISK_140K) => Some(DISK_525),
        (_, DISK_800K) => Some(DISK_35),
        ("po" | "hdv" | "img" | "iso", n) if n > 0 && n.is_multiple_of(512) => Some(HARD_DISK),
        _ => None,
    }
}

/// The size of the disk in a `DiskCopy` 4.2 file, `None` for any other file.
fn disk_copy(size: u64, header: &[u8]) -> Option<u64> {
    if *header.first()? > 63 || header.get(82..84)? != [1, 0] {
        return None;
    }
    let be32 = |at: usize| {
        let b = header.get(at..at + 4)?.try_into().ok()?;
        Some(u64::from(u32::from_be_bytes(b)))
    };
    let (data, tags) = (be32(64)?, be32(68)?);
    (data > 0 && data.is_multiple_of(512) && HEADER as u64 + data + tags == size).then_some(data)
}

fn le32(header: &[u8], at: usize) -> Option<u64> {
    let b = header.get(at..at + 4)?.try_into().ok()?;
    Some(u64::from(u32::from_le_bytes(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sparse file of `size` bytes starting with `header`.
    fn image(dir: &Path, name: &str, header: &[u8], size: u64) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, header).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(size)
            .unwrap();
        path
    }

    fn dc42(data: u32, tags: u32) -> Vec<u8> {
        let mut h = vec![0u8; HEADER];
        h[0] = 4;
        h[1..5].copy_from_slice(b"Disk");
        h[64..68].copy_from_slice(&data.to_be_bytes());
        h[68..72].copy_from_slice(&tags.to_be_bytes());
        h[82] = 1;
        h
    }

    fn two_img(format: u32, blocks: u32, len: u32) -> Vec<u8> {
        let mut h = vec![0u8; 64];
        h[..4].copy_from_slice(b"2IMG");
        h[8] = 64;
        h[12..16].copy_from_slice(&format.to_le_bytes());
        h[20..24].copy_from_slice(&blocks.to_le_bytes());
        h[24] = 64;
        h[28..32].copy_from_slice(&len.to_le_bytes());
        h
    }

    fn woz(disk_type: u8) -> Vec<u8> {
        let mut h = b"WOZ2\xff\n\r\n\0\0\0\0INFO\x3c\0\0\0\x02".to_vec();
        h.push(disk_type);
        h
    }

    #[test]
    fn lisa_images_go_to_the_profile_or_the_floppy_drive() {
        let t = tempfile::tempdir().unwrap();
        let drive = |name: &str, header: &[u8], size: u64, declared: u32| {
            let p = image(t.path(), name, header, size);
            drive_for("_Computer/Apple-Lisa", &p, declared)
        };
        // the 5 and 10 MB ProFiles, whatever their extension
        assert_eq!(drive("a.dsk", b"", 9728 * 532, 1), 0);
        assert_eq!(drive("a.img", b"", 19456 * 532, 0), 0);
        // Sony and Twiggy disks
        for size in LISA_FLOPPIES {
            assert!(!size.is_multiple_of(PROFILE_BLOCK));
            assert_eq!(drive("f.img", b"", size, 0), 1, "{size}");
            assert_eq!(drive("f.dsk", b"", size, 1), 1, "{size}");
        }
        let sony = dc42(409_600, 9_600);
        assert_eq!(drive("f.image", &sony, 419_284, 0), 1);
        // no known layout, empty, missing: the slot as declared
        assert_eq!(drive("x.img", b"", 1000, 0), 0);
        assert_eq!(drive("x.dsk", b"", 0, 1), 1);
        let gone = t.path().join("gone.dsk");
        assert_eq!(drive_for("_Computer/Apple-Lisa", &gone, 1), 1);
        // the upper Twiggy drive a user chose
        assert_eq!(drive("t.dsk", b"", 871_424, 2), 2);
    }

    #[test]
    fn iigs_images_go_to_the_drive_of_their_kind() {
        let t = tempfile::tempdir().unwrap();
        let drive = |name: &str, header: &[u8], size: u64, declared: u32| {
            let p = image(t.path(), name, header, size);
            drive_for("_Computer/Apple-IIgs", &p, declared)
        };
        // raw images
        assert_eq!(drive("a.po", b"", DISK_800K, 0), 2);
        assert_eq!(drive("a.po", b"", DISK_140K, 0), 3);
        assert_eq!(drive("a.PO", b"", 32 << 20, 0), 0);
        assert_eq!(drive("a.hdv", b"", 32 << 20, 0), 0);
        assert_eq!(drive("a.iso", b"", 2048 * 1000, 0), 0);
        assert_eq!(drive("a.dsk", b"", DISK_800K, 3), 2);
        assert_eq!(drive("a.dsk", b"", DISK_140K, 3), 3);
        assert_eq!(drive("a.nib", b"", NIBBLES, 3), 3);
        // WOZ: the disk type
        assert_eq!(drive("a.woz", &woz(1), 250_000, 2), 3);
        assert_eq!(drive("a.woz", &woz(2), 1_200_000, 2), 2);
        assert_eq!(drive("a.woz", &woz(9), 1_200_000, 2), 2);
        assert_eq!(drive("short.woz", b"WOZ2", 4, 2), 2);
        // 2IMG: the data's size, from its blocks when it is not given
        assert_eq!(drive("a.2mg", &two_img(1, 1600, 819_200), 819_264, 0), 2);
        assert_eq!(drive("a.2mg", &two_img(1, 1600, 0), 819_264, 0), 2);
        assert_eq!(drive("a.2mg", &two_img(0, 0, 143_360), 143_424, 0), 3);
        assert_eq!(drive("a.2mg", &two_img(2, 0, 232_960), 233_024, 0), 3);
        assert_eq!(
            drive("a.2mg", &two_img(1, 65535, 0), 65535 * 512 + 64, 0),
            0
        );
        // DiskCopy 4.2
        let dc = dc42(819_200, 19_200);
        assert_eq!(drive("a.dsk", &dc, 838_484, 3), 2);
        // a size of no drive keeps the slot
        assert_eq!(drive("a.dsk", b"", 163_840, 3), 3);
        // the second 3.5" drive a user chose
        assert_eq!(drive("a.po", b"", DISK_800K, 5), 5);
    }

    #[test]
    fn other_cores_are_not_looked_at() {
        let t = tempfile::tempdir().unwrap();
        let p = image(t.path(), "a.po", b"", DISK_800K);
        assert_eq!(drive_for("_Computer/Apple-II", &p, 0), 0);
    }
}
