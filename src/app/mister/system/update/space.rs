//! Free space: Downloader's reservation before installing, and the
//! free space snapshot its `balanced` file checking compares.
//!
//! * Before a database's files are fetched, their sizes rounded up to the
//!   partition's block size are reserved on the partition they go to; if
//!   a partition would keep `minimum_system_free_space_mb` (the system
//!   partition, 512 MB by default) or `minimum_external_free_space_mb`
//!   (128 MB) or less, nothing of that database is installed.
//! * After a run, `previous_free_space.json` records the free bytes of the
//!   mounted storage paths (`/media/fat`, `/media/usbN`,
//!   `/media/fat/cifs`); with `file_checking = balanced` Downloader skips
//!   unchanged databases only when no partition gained more than 128 KiB
//!   (files removed by the user) and no external one lost more.

use std::collections::{BTreeMap, HashMap};

use super::paths::{PathPkg, STORAGE_PRIORITY_SEQUENCE};

/// `statvfs`: available bytes and fragment size.
pub trait SpaceProbe: Send + Sync {
    fn stat(&self, path: &str) -> Option<(u64, u64)>;
}

/// The real file systems.
pub struct Statvfs;

impl SpaceProbe for Statvfs {
    fn stat(&self, path: &str) -> Option<(u64, u64)> {
        let c = std::ffi::CString::new(path).ok()?;
        // SAFETY: `c` is a valid C string and `s` a writable statvfs.
        unsafe {
            let mut s: libc::statvfs = std::mem::zeroed();
            if libc::statvfs(c.as_ptr(), &mut s) != 0 {
                return None;
            }
            #[allow(clippy::unnecessary_cast)]
            Some((s.f_bavail as u64 * s.f_frsize as u64, s.f_frsize as u64))
        }
    }
}

/// A partition's state during a run.
#[derive(Debug, Clone)]
struct Partition {
    available: u64,
    min_space: u64,
    block: u64,
    reserved: u64,
}

/// Size on disk of `size` bytes with `block`-byte blocks.
pub fn size_on_disk(size: u64, block: u64) -> u64 {
    if block == 0 || size.is_multiple_of(block) {
        size
    } else {
        (size / block + 1) * block
    }
}

/// Reservations of one run.
pub struct Reservation<'a> {
    probe: &'a dyn SpaceProbe,
    partitions: HashMap<String, Partition>,
    base_path: String,
    base_system_path: String,
    min_system_mb: i64,
    min_external_mb: i64,
    /// `SKIP_FREE_SPACE_CHECKS` (Downloader's PC launcher skips them).
    pub skip: bool,
}

impl<'a> Reservation<'a> {
    pub fn new(
        probe: &'a dyn SpaceProbe,
        base_path: &str,
        base_system_path: &str,
        min_system_mb: i64,
        min_external_mb: i64,
    ) -> Self {
        Self {
            probe,
            partitions: HashMap::new(),
            base_path: base_path.to_owned(),
            base_system_path: base_system_path.to_owned(),
            min_system_mb,
            min_external_mb,
            skip: false,
        }
    }

    fn partition_of(&self, pkg: &PathPkg) -> String {
        if let Some(d) = &pkg.drive
            && !d.is_empty()
        {
            return d.clone();
        }
        let full = pkg.full_path();
        STORAGE_PRIORITY_SEQUENCE
            .iter()
            .find(|p| full.starts_with(*p))
            .map(|p| (*p).to_owned())
            .unwrap_or_else(|| self.base_path.clone())
    }

    /// Reserves the space of `pkgs`; `Err` lists the partitions that would
    /// get full, with the bytes asked of each (nothing is reserved then).
    pub fn reserve(&mut self, pkgs: &[&PathPkg]) -> Result<(), Vec<(String, u64)>> {
        if self.skip {
            return Ok(());
        }
        let mut wanted: BTreeMap<String, u64> = BTreeMap::new();
        for pkg in pkgs {
            let path = self.partition_of(pkg);
            if !self.partitions.contains_key(&path) {
                // a partition that cannot be measured is not limited
                let (available, block) = self.probe.stat(&path).unwrap_or((u64::MAX / 2, 0));
                let min_mb = if path == self.base_system_path {
                    self.min_system_mb
                } else {
                    self.min_external_mb
                };
                self.partitions.insert(
                    path.clone(),
                    Partition {
                        available,
                        min_space: min_mb.max(0) as u64 * 1024 * 1024,
                        block,
                        reserved: 0,
                    },
                );
            }
            let p = &self.partitions[&path];
            *wanted.entry(path).or_default() += size_on_disk(pkg.size().max(0) as u64, p.block);
        }
        let full: Vec<(String, u64)> = wanted
            .iter()
            .filter(|(path, size)| {
                let p = &self.partitions[*path];
                let remaining = p.available as i128 - p.reserved as i128 - **size as i128;
                remaining <= p.min_space as i128
            })
            .map(|(p, s)| (p.clone(), *s))
            .collect();
        if !full.is_empty() {
            return Err(full);
        }
        for (path, size) in wanted {
            self.partitions.get_mut(&path).expect("measured").reserved += size;
        }
        Ok(())
    }
}

/// The free bytes of the mounted storage paths listed in `mounts_text`
/// (`/proc/mounts`), keyed by their real path; `map` gives where to
/// measure them.
pub fn free_spaces(
    mounts_text: &str,
    probe: &dyn SpaceProbe,
    map: &dyn Fn(&str) -> String,
) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for line in mounts_text.lines() {
        let mut it = line.split_whitespace();
        let (Some(_), Some(mp)) = (it.next(), it.next()) else {
            continue;
        };
        if STORAGE_PRIORITY_SEQUENCE.contains(&mp)
            && !out.contains_key(mp)
            && let Some((free, _)) = probe.stat(&map(mp))
        {
            out.insert(mp.to_owned(), free);
        }
    }
    out
}

/// Downloader's `balanced` resolution: `true` (check every file) when the
/// partitions changed or one gained space (or an external one lost
/// space) beyond the 128 KiB tolerance since the last run.
pub fn balanced_needs_exhaustive(
    previous: &BTreeMap<String, i64>,
    current: &BTreeMap<String, u64>,
) -> bool {
    const TOLERANCE: i64 = 128 * 1024;
    const MEDIA_FAT: &str = "/media/fat";
    if !previous.contains_key(MEDIA_FAT) || !current.contains_key(MEDIA_FAT) {
        return true;
    }
    if previous.keys().ne(current.keys()) {
        return true;
    }
    current.iter().any(|(p, &free)| {
        let prev = previous[p];
        let free = free as i64;
        free > prev + TOLERANCE || (p != MEDIA_FAT && free < prev - TOLERANCE)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::json::Json;
    use super::super::paths::Kind;
    use super::*;

    /// Fixed space per path.
    pub(crate) struct FakeSpace(pub HashMap<String, (u64, u64)>);

    impl SpaceProbe for FakeSpace {
        fn stat(&self, path: &str) -> Option<(u64, u64)> {
            self.0.get(path).copied()
        }
    }

    fn pkg(drive: &str, size: i64) -> PathPkg {
        let mut d = super::super::json::Map::new();
        d.insert("size", Json::Int(size));
        PathPkg {
            rel_path: "a".into(),
            drive: Some(drive.into()),
            desc: Json::Obj(d),
            is_folder: false,
            kind: Kind::Standard,
            pext: None,
        }
    }

    #[test]
    fn reserves_until_the_minimum() {
        let mb = 1024 * 1024;
        let probe = FakeSpace(HashMap::from([(
            "/media/fat".to_owned(),
            (600 * mb, 32768),
        )]));
        let mut r = Reservation::new(&probe, "/media/fat", "/media/fat", 512, 128);
        let a = pkg("/media/fat", 50 * 1024 * 1024 + 1);
        assert!(r.reserve(&[&a]).is_ok());
        let b = pkg("/media/fat", 40 * 1024 * 1024);
        let full = r.reserve(&[&b]).unwrap_err();
        assert_eq!(full[0].0, "/media/fat");
        // nothing was reserved by the failed call
        let c = pkg("/media/fat", 30 * 1024 * 1024);
        assert!(r.reserve(&[&c]).is_ok());
        assert_eq!(size_on_disk(1, 32768), 32768);
        assert_eq!(size_on_disk(65536, 32768), 65536);
    }

    #[test]
    fn balanced_resolution() {
        let prev = BTreeMap::from([
            ("/media/fat".to_owned(), 1_000_000i64),
            ("/media/usb0".to_owned(), 5_000_000),
        ]);
        let mut cur = BTreeMap::from([
            ("/media/fat".to_owned(), 900_000u64),
            ("/media/usb0".to_owned(), 5_000_000),
        ]);
        assert!(!balanced_needs_exhaustive(&prev, &cur));
        cur.insert("/media/fat".into(), 1_200_000);
        assert!(balanced_needs_exhaustive(&prev, &cur));
        cur.insert("/media/fat".into(), 1_000_000);
        cur.insert("/media/usb0".into(), 4_000_000);
        assert!(balanced_needs_exhaustive(&prev, &cur));
        cur.remove("/media/usb0");
        assert!(balanced_needs_exhaustive(&prev, &cur));
        assert!(balanced_needs_exhaustive(&BTreeMap::new(), &cur));
    }

    #[test]
    fn free_spaces_of_storage_mounts() {
        let probe = FakeSpace(HashMap::from([
            ("/x/media/fat".to_owned(), (10, 1)),
            ("/x/media/usb0".to_owned(), (20, 1)),
        ]));
        let mounts = "/dev/a /media/fat exfat rw 0 0\n/dev/b /media/usb0 vfat rw 0 0\n/dev/c /media/other x 0 0\n";
        let f = free_spaces(mounts, &probe, &|p| format!("/x{p}"));
        assert_eq!(f.len(), 2);
        assert_eq!(f["/media/usb0"], 20);
    }
}
