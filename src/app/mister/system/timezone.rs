//! The time zone of MiSTer Linux.
//!
//! `/etc/localtime` is a symbolic link to `/media/fat/linux/timezone`, a
//! copy of a `/usr/share/zoneinfo/posix/<Region>/<City>` file, so the
//! choice lives on the SD card and survives Linux updates. The Scripts'
//! `timezone.sh` lists the regions (the top-level directories) and the
//! zones under one, then copies the chosen file; it never stores the
//! zone's name. This module does the same natively, without a shell:
//!
//! * [`regions`], [`zones`]: the picker's lists, read when it opens (the
//!   root file system is in RAM after the first read).
//! * [`apply`]: copies the zone file atomically to `linux/timezone`
//!   (1 to 3 KB), only when it differs.
//! * [`current_zone`]: the name of the zone in use, found by comparing
//!   `linux/timezone` with the zone files of the same size.
//! * [`reload_local_time`]: makes MiSTerStation's own C library read the
//!   new zone (Main_MiSTer, linked with glibc, re-reads `/etc/localtime`
//!   by itself when its inode changes: `localtime()` calls `tzset`).
//!
//! Automatic detection over HTTP (`timezone.sh`'s ip-api.com query) is
//! left out, as the study recommends (plain HTTP, privacy).
//!
//! Cost: nothing until the picker opens; then one directory listing per
//! level, and for [`current_zone`] one `stat` per zone file (about 600,
//! RAM-cached) plus a read of the few files of the same size, then one
//! `stat` while `linux/timezone` is unchanged. Run them on the menu's
//! worker.

use std::io;
use std::path::{Path, PathBuf};

use super::Roots;
use super::atomic::write_atomic;

/// The zone files, under `/`.
pub const ZONEINFO_DIR: &str = "usr/share/zoneinfo/posix";
/// The zone in use, under the SD card (`/media/fat`).
pub const TIMEZONE_FILE: &str = "linux/timezone";
/// The link to [`TIMEZONE_FILE`], under `/`.
pub const LOCALTIME: &str = "etc/localtime";

/// Magic of compiled zone files (`tzfile(5)`).
const TZIF_MAGIC: &[u8] = b"TZif";
/// Zone files are small; anything larger is not one.
const MAX_ZONE_SIZE: u64 = 64 * 1024;
/// Deepest zone name (`America/Argentina/Buenos_Aires` has three parts).
const MAX_DEPTH: usize = 3;

fn zoneinfo(roots: &Roots) -> PathBuf {
    roots.root.join(ZONEINFO_DIR)
}

/// `linux/timezone` on the SD card.
pub fn timezone_file(roots: &Roots) -> PathBuf {
    roots.media_fat.join(TIMEZONE_FILE)
}

/// Whether the data is a compiled zone file.
pub fn is_tzif(data: &[u8]) -> bool {
    data.starts_with(TZIF_MAGIC)
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort_by(|a, b| {
        a.to_ascii_lowercase()
            .cmp(&b.to_ascii_lowercase())
            .then(a.cmp(b))
    });
    v
}

fn visible(name: &str) -> bool {
    !name.starts_with('.')
}

/// The regions: the top-level directories of the zone files (`Africa`,
/// `America`... `Etc`, `US`), sorted. Top-level files (`UTC`, `GB`,
/// `posixrules`) are not offered, as in `timezone.sh`; `Etc/UTC` is.
pub fn regions(roots: &Roots) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(zoneinfo(roots)) else {
        return Vec::new();
    };
    sorted(
        entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| visible(n))
            .collect(),
    )
}

/// The zones of `region`, relative to it (`Paris`,
/// `Argentina/Buenos_Aires`), sorted: every file (or link to a file)
/// below it.
pub fn zones(roots: &Roots, region: &str) -> Vec<String> {
    let mut out = Vec::new();
    if valid_part(region) {
        walk(&zoneinfo(roots).join(region), "", 1, &mut out);
    }
    sorted(out)
}

fn walk(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let Ok(name) = e.file_name().into_string() else {
            continue;
        };
        if !visible(&name) {
            continue;
        }
        let path = e.path();
        let rel = format!("{prefix}{name}");
        if path.is_dir() {
            if depth < MAX_DEPTH {
                walk(&path, &format!("{rel}/"), depth + 1, out);
            }
        } else if path.is_file() {
            out.push(rel);
        }
    }
}

/// Every zone as `Region/City`, sorted.
pub fn all_zones(roots: &Roots) -> Vec<String> {
    let mut out = Vec::new();
    for region in regions(roots) {
        out.extend(
            zones(roots, &region)
                .into_iter()
                .map(|z| format!("{region}/{z}")),
        );
    }
    out
}

fn valid_part(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".." && !part.contains(['/', '\0']) && visible(part)
}

/// Whether `zone` is a `Region/City` name (what `timezone.sh` accepts:
/// at least one `/`), with no empty, `.` or `..` part.
pub fn is_valid_zone(zone: &str) -> bool {
    zone.contains('/') && zone.split('/').all(valid_part)
}

/// Reads a zone file, checking it is one.
fn read_zone(roots: &Roots, zone: &str) -> io::Result<Vec<u8>> {
    if !is_valid_zone(zone) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid time zone name '{zone}'"),
        ));
    }
    let path = zoneinfo(roots).join(zone);
    let meta = std::fs::metadata(&path)?;
    if !meta.is_file() || meta.len() > MAX_ZONE_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a zone file", path.display()),
        ));
    }
    let data = std::fs::read(&path)?;
    if !is_tzif(&data) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a zone file", path.display()),
        ));
    }
    Ok(data)
}

/// Makes `zone` (`Europe/Paris`) the time zone: its file is copied to
/// `linux/timezone` atomically, unless that already holds the same zone.
/// Returns whether it was written. Call [`reload_local_time`] afterwards
/// (on the GUI thread).
pub fn apply(roots: &Roots, zone: &str) -> io::Result<bool> {
    let data = read_zone(roots, zone)?;
    let target = timezone_file(roots);
    if std::fs::read(&target).is_ok_and(|current| current == data) {
        return Ok(false);
    }
    last_zone::forget();
    write_atomic(&target, &data, None)?;
    last_zone::forget();
    log::info!("MiSTer: time zone set to {zone}");
    Ok(true)
}

/// The zone `linux/timezone` holds, `Region/City`: the first zone (in
/// [`all_zones`] order) whose file has the same content. `None` without
/// the file (Linux then uses UTC) or when it matches no zone file.
///
/// Performance (wave 6, I): the search (about 600 zone files, two `stat`s
/// each to list them and one to compare sizes, 30 directory listings and
/// as many allocations) runs again only when `linux/timezone` changed:
/// the answer is remembered with the file's identity (device, inode,
/// size, modification time; one `stat` per call) and forgotten by
/// [`apply`]. The zone files are on the read-only root, which only a
/// reboot replaces. One entry (a path and a zone name, about 100 bytes),
/// only once DATE & TIME was opened.
pub fn current_zone(roots: &Roots) -> Option<String> {
    let file = timezone_file(roots);
    let stamp = FileStamp::of(&file)?;
    if let Some(zone) = last_zone::get(&file, stamp) {
        return zone;
    }
    let zone = find_current_zone(roots);
    last_zone::set(file, stamp, zone.clone());
    zone
}

/// [`current_zone`]'s search, every time.
pub fn find_current_zone(roots: &Roots) -> Option<String> {
    let current = std::fs::read(timezone_file(roots)).ok()?;
    let len = current.len() as u64;
    let base = zoneinfo(roots);
    all_zones(roots).into_iter().find(|zone| {
        let path = base.join(zone);
        std::fs::metadata(&path).is_ok_and(|m| m.len() == len)
            && std::fs::read(&path).is_ok_and(|d| d == current)
    })
}

/// What identifies a version of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: i64,
    mtime_nsec: i64,
}

impl FileStamp {
    fn of(path: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(path).ok()?;
        Some(Self {
            dev: m.dev(),
            ino: m.ino(),
            len: m.len(),
            mtime: m.mtime(),
            mtime_nsec: m.mtime_nsec(),
        })
    }
}

/// The last answer of [`current_zone`].
mod last_zone {
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, PoisonError};

    use super::FileStamp;

    type Entry = (PathBuf, FileStamp, Option<String>);
    static LAST: Mutex<Option<Entry>> = Mutex::new(None);

    pub(super) fn get(file: &Path, stamp: FileStamp) -> Option<Option<String>> {
        let last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        let (f, s, zone) = last.as_ref()?;
        (f == file && *s == stamp).then(|| zone.clone())
    }

    pub(super) fn set(file: PathBuf, stamp: FileStamp, zone: Option<String>) {
        *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some((file, stamp, zone));
    }

    pub(super) fn forget() {
        *LAST.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// Whether `/etc/localtime` points to `linux/timezone` (as on MiSTer
/// Linux images); when it does not, a change applies to nothing.
pub fn localtime_linked(roots: &Roots) -> bool {
    std::fs::read_link(roots.root.join(LOCALTIME))
        .is_ok_and(|target| roots.map(&target.to_string_lossy()) == timezone_file(roots))
}

unsafe extern "C" {
    /// `tzset(3)`, in both glibc and musl.
    fn tzset();
}

/// The values of `TZ` [`reload_local_time`] alternates between on musl:
/// both name `/etc/localtime`.
const TZ_LOCALTIME: [&str; 2] = [":/etc/localtime", "/etc/localtime"];

/// Makes the C library's local time (`localtime_r`, used by
/// `core::utils::time_util`) follow a new `/etc/localtime`.
///
/// glibc re-reads the file in `tzset()` when its inode or modification
/// time changed. musl (the DE10-Nano build) caches the zone until the
/// `TZ` variable changes, so on musl `TZ` alternates between two
/// spellings of `/etc/localtime`; a `TZ` set by the user to anything else
/// is left alone (the file is not used then).
///
/// Call it on the GUI thread, right after [`apply`]: changing the
/// environment is not thread-safe (Rust's `set_var` contract), so no
/// other thread may read the environment at that moment; the system
/// menus' workers never do.
pub fn reload_local_time() {
    if cfg!(target_env = "musl") {
        let current = std::env::var_os("TZ");
        let next = match current.as_ref().and_then(|v| v.to_str()) {
            None => Some(TZ_LOCALTIME[0]),
            Some(v) if v == TZ_LOCALTIME[0] => Some(TZ_LOCALTIME[1]),
            Some(v) if v == TZ_LOCALTIME[1] => Some(TZ_LOCALTIME[0]),
            Some(_) => None,
        };
        if let Some(next) = next {
            // SAFETY: see the function documentation: called on the GUI
            // thread while no other thread reads the environment.
            unsafe { std::env::set_var("TZ", next) };
        }
    }
    // SAFETY: plain libc call without arguments.
    unsafe { tzset() };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal TZif header (version 2), distinct per zone.
    fn tzif(tag: &str) -> Vec<u8> {
        let mut d = b"TZif2".to_vec();
        d.extend_from_slice(&[0; 15]);
        d.extend_from_slice(tag.as_bytes());
        d
    }

    fn fake(base: &Path) -> Roots {
        let r = Roots::under(base);
        let z = zoneinfo(&r);
        let w = |rel: &str, data: &[u8]| {
            let p = z.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, data).unwrap();
        };
        w("Europe/Paris", &tzif("CET-1CEST"));
        w("Europe/Berlin", &tzif("CET-1CES2"));
        w("Europe/London", &tzif("GMT0BST"));
        w("GB", &tzif("GMT0BST"));
        w("UTC", &tzif("UTC0"));
        w("Etc/UTC", &tzif("UTC0"));
        w("America/New_York", &tzif("EST5EDT"));
        w("America/Argentina/Buenos_Aires", &tzif("ART3"));
        w("US/Eastern", &tzif("EST5EDT"));
        w("Europe/.hidden", &tzif("x"));
        w("Europe/README", b"not a zone");
        std::fs::create_dir_all(r.media_fat.join("linux")).unwrap();
        r
    }

    #[test]
    fn lists_regions_and_zones() {
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        assert_eq!(regions(&r), ["America", "Etc", "Europe", "US"]);
        assert_eq!(zones(&r, "Europe"), ["Berlin", "London", "Paris", "README"]);
        assert_eq!(zones(&r, "America"), ["Argentina/Buenos_Aires", "New_York"]);
        assert!(zones(&r, "..").is_empty());
        assert!(zones(&r, "Nowhere").is_empty());
        assert_eq!(all_zones(&r).len(), 8);
        assert_eq!(all_zones(&r)[0], "America/Argentina/Buenos_Aires");
        // no zoneinfo at all
        let empty = Roots::under(&t.path().join("none"));
        assert!(regions(&empty).is_empty());
    }

    #[test]
    fn names() {
        assert!(is_valid_zone("Europe/Paris"));
        assert!(is_valid_zone("America/Argentina/Buenos_Aires"));
        assert!(!is_valid_zone("UTC"));
        assert!(!is_valid_zone("Europe/"));
        assert!(!is_valid_zone("/Europe/Paris"));
        assert!(!is_valid_zone("Europe/../../etc/shadow"));
        assert!(!is_valid_zone("Europe/./Paris"));
    }

    #[test]
    fn apply_and_identify() {
        // the remembered zone is process-wide
        let _lock = crate::core::test_lock::lock();
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        assert_eq!(current_zone(&r), None);
        assert!(apply(&r, "Europe/Paris").unwrap());
        assert_eq!(std::fs::read(timezone_file(&r)).unwrap(), tzif("CET-1CEST"));
        assert!(!apply(&r, "Europe/Paris").unwrap());
        assert_eq!(current_zone(&r).as_deref(), Some("Europe/Paris"));
        // identical zones: the first in list order
        apply(&r, "US/Eastern").unwrap();
        assert_eq!(current_zone(&r).as_deref(), Some("America/New_York"));
        // refused: not a zone file, bad names, missing
        assert!(apply(&r, "Europe/README").is_err());
        assert!(apply(&r, "UTC").is_err());
        assert!(apply(&r, "Europe/Nowhere").is_err());
        assert!(apply(&r, "../../etc/passwd").is_err());
        assert_eq!(current_zone(&r).as_deref(), Some("America/New_York"));
        // a file matching no zone
        std::fs::write(timezone_file(&r), tzif("custom")).unwrap();
        assert_eq!(current_zone(&r), None);
    }

    #[test]
    fn the_current_zone_is_searched_again_only_when_the_file_changes() {
        // the remembered zone is process-wide
        let _lock = crate::core::test_lock::lock();
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        apply(&r, "Europe/Paris").unwrap();
        assert_eq!(current_zone(&r), find_current_zone(&r));
        assert_eq!(current_zone(&r).as_deref(), Some("Europe/Paris"));
        // unchanged file: remembered (the zone files are not looked at)
        let zones = t.path().join(ZONEINFO_DIR);
        let moved = t.path().join("moved");
        std::fs::rename(&zones, &moved).unwrap();
        assert_eq!(find_current_zone(&r), None);
        assert_eq!(current_zone(&r).as_deref(), Some("Europe/Paris"));
        std::fs::rename(&moved, &zones).unwrap();
        // applied, or written by another program: searched again
        apply(&r, "US/Eastern").unwrap();
        assert_eq!(current_zone(&r).as_deref(), Some("America/New_York"));
        std::fs::write(timezone_file(&r), tzif("custom")).unwrap();
        assert_eq!(current_zone(&r), None);
        std::fs::remove_file(timezone_file(&r)).unwrap();
        assert_eq!(current_zone(&r), None);
        assert_eq!(current_zone(&r), find_current_zone(&r));
    }

    #[test]
    fn localtime_link() {
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        assert!(!localtime_linked(&r));
        std::fs::create_dir_all(r.root.join("etc")).unwrap();
        std::os::unix::fs::symlink("/media/fat/linux/timezone", r.root.join(LOCALTIME)).unwrap();
        assert!(localtime_linked(&r));
    }

    /// glibc: `tzset` only, the environment is not touched. (Not run on
    /// musl, where it changes `TZ` while other tests run.)
    #[cfg(not(target_env = "musl"))]
    #[test]
    fn reload_is_harmless_on_the_host() {
        // tzset changes the C library's zone under the strftime tests
        let _lock = crate::core::test_lock::lock();
        let before = std::env::var_os("TZ");
        reload_local_time();
        assert_eq!(std::env::var_os("TZ"), before);
    }
}
