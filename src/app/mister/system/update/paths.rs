//! Where a database entry is installed: the SD card, the system folder,
//! or an external drive (Downloader's "storage priority").
//!
//! From Downloader's README (`storage_priority`) and
//! `docs/custom-databases.md` ("External Paths"):
//!
//! * Entries are relative to `base_path` (`/media/fat`), except `"path":
//!   "system"` ones, relative to `base_system_path` (also `/media/fat`
//!   unless configured).
//! * `"path": "pext"` entries ("potentially external") may go to an
//!   external drive: the connected drives are `/media/usb0..5` and
//!   `/media/fat/cifs` (in that priority order) as listed in
//!   `/proc/mounts`. With `prefer_sd`, a pext path `a/b/...` goes to the
//!   first drive that already has the folder `a/b`; with
//!   `prefer_external`, to the first drive when none has it; with `off`,
//!   always to the SD card.
//! * A pext folder with one component (`games`) is a "parent": it stays on
//!   the SD card and is created on each drive used below it. A pext file
//!   needs at least three components.
//!
//! Every path is a string, as Downloader stores them (drive + `/` +
//! relative path).

use std::collections::HashMap;

use super::config::{Config, StoragePriority};
use super::json::Json;

/// `._downloader_in_progress`: the suffix of a file being downloaded over
/// an existing one.
pub const SUFFIX_IN_PROGRESS: &str = "._downloader_in_progress";

/// The drives Downloader considers, in priority order (`/media/fat`
/// last).
pub const STORAGE_PRIORITY_SEQUENCE: [&str; 8] = [
    "/media/usb0",
    "/media/usb1",
    "/media/usb2",
    "/media/usb3",
    "/media/usb4",
    "/media/usb5",
    "/media/fat/cifs",
    "/media/fat",
];

/// How an entry's location was decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Standard,
    System,
    Pext,
}

/// Where a pext entry went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PextKind {
    /// On an external drive.
    External,
    /// On the SD card (no drive had the folder).
    Standard,
    /// A one-component folder (`games`), kept on the SD card.
    Parent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pext {
    pub kind: PextKind,
    /// The first path component.
    pub parent: String,
    pub drive: String,
    pub other_drives: Vec<String>,
    /// A two-component folder (`games/NES`).
    pub is_subfolder: bool,
}

/// An entry with its location (Downloader's `PathPackage`).
#[derive(Debug, Clone, PartialEq)]
pub struct PathPkg {
    pub rel_path: String,
    /// The drive (`/media/fat`, `/media/usb0`...); `None` for an absolute
    /// path.
    pub drive: Option<String>,
    pub desc: Json,
    pub is_folder: bool,
    pub kind: Kind,
    pub pext: Option<Pext>,
}

impl PathPkg {
    pub fn full_path(&self) -> String {
        match &self.drive {
            Some(d) => format!("{d}/{}", self.rel_path),
            None => self.rel_path.clone(),
        }
    }

    /// The relative parent folder (`""` at the top).
    pub fn parent(&self) -> &str {
        match self.rel_path.rfind('/') {
            Some(i) => &self.rel_path[..i],
            None => "",
        }
    }

    pub fn is_pext_external(&self) -> bool {
        self.pext
            .as_ref()
            .is_some_and(|p| p.kind == PextKind::External)
    }

    pub fn is_pext_standard(&self) -> bool {
        self.pext
            .as_ref()
            .is_some_and(|p| p.kind == PextKind::Standard)
    }

    pub fn is_pext_parent(&self) -> bool {
        self.pext
            .as_ref()
            .is_some_and(|p| p.kind == PextKind::Parent)
    }

    pub fn is_pext_external_subfolder(&self) -> bool {
        self.is_folder
            && self
                .pext
                .as_ref()
                .is_some_and(|p| p.kind == PextKind::External && p.is_subfolder)
    }

    /// Where the download goes before it replaces the file: the entry's
    /// `tmp` (`MiSTer.new`), else `<file>._downloader_in_progress`.
    /// Downloader writes a new file (one that did not exist) in place; it
    /// always goes through the temporary name here, so a partial download
    /// never has the final name.
    pub fn temp_path(&self) -> String {
        match self.desc.str_of("tmp").filter(|t| is_sibling_name(t)) {
            Some(tmp) => self.sibling(tmp),
            None => format!("{}{SUFFIX_IN_PROGRESS}", self.full_path()),
        }
    }

    /// The entry's `backup` (`.MiSTer.old`), where the replaced file is
    /// copied.
    pub fn backup_path(&self) -> Option<String> {
        let b = self.desc.str_of("backup").filter(|b| is_sibling_name(b))?;
        Some(self.sibling(b))
    }

    /// `name` in the entry's folder.
    ///
    /// Downloader bug fixed: `tmp` and `backup` were paths relative to the
    /// drive, unchecked, so a database could have any file truncated and
    /// deleted (`tmp`, on a hash mismatch) or replaced by the file it
    /// updates (`backup`), `linux/` and `../` included. They are now bare
    /// file names next to the entry ([`is_sibling_name`]), which is where
    /// Distribution's (`MiSTer.new` and `.MiSTer.old` for the top-level
    /// `MiSTer`) always were.
    fn sibling(&self, name: &str) -> String {
        let full = self.full_path();
        let dir = full.rfind('/').map_or("", |i| &full[..i]);
        format!("{dir}/{name}")
    }

    pub fn size(&self) -> i64 {
        self.desc.get("size").and_then(Json::as_i64).unwrap_or(0)
    }

    pub fn hash(&self) -> &str {
        self.desc.str_of("hash").unwrap_or("")
    }
}

/// Whether an entry's `tmp` or `backup` is a bare file name: not empty,
/// not `.` or `..`, no `/`, `\` or NUL.
pub fn is_sibling_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

/// The connected external drives (Downloader's
/// `ExternalDrivesRepository`): `/media/usb*` and `/media/fat/cifs*`
/// mount points of `mounts_text`, in [`STORAGE_PRIORITY_SEQUENCE`] order,
/// mapped through `map` (identity on the device, a fake tree in tests).
pub fn connected_drives(mounts_text: &str, map: &dyn Fn(&str) -> String) -> Vec<String> {
    let mut mounted: Vec<&str> = Vec::new();
    for line in mounts_text.lines() {
        let mut it = line.trim().split(' ');
        let (Some(_), Some(mp)) = (it.next(), it.next()) else {
            continue;
        };
        if mp.starts_with("/media/usb") || mp.starts_with("/media/fat/cifs") {
            mounted.push(mp);
        }
    }
    STORAGE_PRIORITY_SEQUENCE
        .iter()
        .filter(|d| mounted.contains(d))
        .map(|d| map(d))
        .collect()
}

/// An error deciding a location (the entry then goes to the SD card and
/// the error is logged, as Downloader does).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoragePriorityError(pub String);

/// Decides locations for one database configuration.
pub struct TargetPaths<'a> {
    config: &'a Config,
    /// Connected drives except the base paths.
    drives: Vec<String>,
    /// `a/b` to (drive, kind, other drives), decided once per run.
    cache: HashMap<String, (String, PextKind, Vec<String>)>,
    is_dir: &'a dyn Fn(&str) -> bool,
}

impl<'a> TargetPaths<'a> {
    /// `drives`: the connected drives; `is_dir` probes a drive's folder.
    pub fn new(config: &'a Config, drives: &[String], is_dir: &'a dyn Fn(&str) -> bool) -> Self {
        let drives = drives
            .iter()
            .filter(|d| **d != config.base_path && **d != config.base_system_path)
            .cloned()
            .collect();
        Self {
            config,
            drives,
            cache: HashMap::new(),
            is_dir,
        }
    }

    /// The location of `path` (a file or a folder).
    pub fn package(
        &mut self,
        path: &str,
        desc: Json,
        is_folder: bool,
    ) -> (PathPkg, Option<StoragePriorityError>) {
        let base = self.config.base_path.clone();
        let mut pkg = PathPkg {
            rel_path: path.to_owned(),
            drive: Some(base.clone()),
            desc,
            is_folder,
            kind: Kind::Standard,
            pext: None,
        };
        if path.starts_with('/') {
            pkg.drive = None;
            return (pkg, None);
        }
        if let Some(rest) = path.strip_prefix('|') {
            // a v0 path that escaped migration
            pkg.rel_path = rest.to_owned();
        }
        match pkg.desc.str_of("path") {
            Some("pext") => match self.pext_location(&pkg.rel_path, is_folder) {
                Ok((drive, pext)) => {
                    pkg.drive = Some(drive);
                    pkg.kind = Kind::Pext;
                    pkg.pext = Some(pext);
                }
                Err(e) => return (pkg, Some(e)),
            },
            Some("system") => {
                pkg.drive = Some(self.config.base_system_path.clone());
                pkg.kind = Kind::System;
            }
            _ => {}
        }
        (pkg, None)
    }

    fn pext_location(
        &mut self,
        path: &str,
        is_folder: bool,
    ) -> Result<(String, Pext), StoragePriorityError> {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let base = &self.config.base_path;
        if is_folder && parts.len() <= 1 {
            return Ok((
                base.clone(),
                Pext {
                    kind: PextKind::Parent,
                    parent: path.to_owned(),
                    drive: base.clone(),
                    other_drives: Vec::new(),
                    is_subfolder: false,
                },
            ));
        }
        if !is_folder && parts.len() <= 2 {
            return Err(StoragePriorityError(format!(
                "File Path '|{path}' is incorrect, please contact the database maintainer."
            )));
        }
        let key = format!("{}/{}", parts[0], parts[1]);
        if !self.cache.contains_key(&key) {
            let decided = self.search_drive(&key)?;
            self.cache.insert(key.clone(), decided);
        }
        let (drive, kind, others) = self.cache[&key].clone();
        Ok((
            drive.clone(),
            Pext {
                kind,
                parent: parts[0].to_owned(),
                drive,
                other_drives: others,
                is_subfolder: parts.len() == 2,
            },
        ))
    }

    fn search_drive(
        &self,
        dir: &str,
    ) -> Result<(String, PextKind, Vec<String>), StoragePriorityError> {
        let base = self.config.base_path.clone();
        let with_dir = || {
            let mut found = self
                .drives
                .iter()
                .filter(|d| (self.is_dir)(&format!("{d}/{dir}")));
            let first = found.next().cloned();
            (first, found.cloned().collect::<Vec<_>>())
        };
        match &self.config.storage_priority {
            StoragePriority::Off => Ok((base, PextKind::Standard, Vec::new())),
            StoragePriority::PreferSd => match with_dir() {
                (Some(d), others) => Ok((d, PextKind::External, others)),
                (None, _) => Ok((base, PextKind::Standard, Vec::new())),
            },
            StoragePriority::PreferExternal => match with_dir() {
                (Some(d), others) => Ok((d, PextKind::External, others)),
                (None, _) => match self.drives.split_first() {
                    Some((first, rest)) => Ok((first.clone(), PextKind::External, rest.to_vec())),
                    None => Ok((base, PextKind::Standard, Vec::new())),
                },
            },
            StoragePriority::Path(p) => Err(StoragePriorityError(format!(
                "storage_priority \"{p}\" not valid!"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::config::Config;
    use super::super::json::parse;
    use super::*;
    use std::path::PathBuf;

    fn cfg(priority: StoragePriority) -> Config {
        let mut c = Config::defaults("/media/fat", PathBuf::from("/media/fat/downloader.ini"));
        c.storage_priority = priority;
        c
    }

    fn pext() -> Json {
        parse(br#"{"path": "pext"}"#).unwrap()
    }

    #[test]
    fn drives_come_from_mounts_in_priority_order() {
        let mounts = "/dev/sdb1 /media/usb1 vfat rw 0 0\n//nas/x /media/fat/cifs cifs rw 0 0\n/dev/sda1 /media/usb0 exfat rw 0 0\n/dev/mmcblk0p1 /media/fat exfat rw 0 0\n";
        assert_eq!(
            connected_drives(mounts, &|d| d.to_owned()),
            ["/media/usb0", "/media/usb1", "/media/fat/cifs"]
        );
    }

    #[test]
    fn prefer_sd_uses_a_drive_that_has_the_folder() {
        let c = cfg(StoragePriority::PreferSd);
        let drives = vec!["/media/usb0".to_owned(), "/media/usb1".to_owned()];
        let is_dir = |p: &str| p == "/media/usb1/games/NES" || p == "/media/usb0/games/NES";
        let mut t = TargetPaths::new(&c, &drives, &is_dir);
        let (p, e) = t.package("games/NES/a.nes", pext(), false);
        assert!(e.is_none());
        assert_eq!(p.full_path(), "/media/usb0/games/NES/a.nes");
        assert!(p.is_pext_external());
        assert_eq!(p.pext.as_ref().unwrap().other_drives, ["/media/usb1"]);
        let (p, _) = t.package("games/SNES/a.sfc", pext(), false);
        assert_eq!(p.full_path(), "/media/fat/games/SNES/a.sfc");
        assert!(p.is_pext_standard());
        let (p, _) = t.package("games", pext(), true);
        assert!(p.is_pext_parent());
        let (p, _) = t.package("games/NES", pext(), true);
        assert!(p.is_pext_external_subfolder());
        let (_, e) = t.package("games/a.nes", pext(), false);
        assert!(e.is_some());
    }

    #[test]
    fn prefer_external_and_off() {
        let drives = vec!["/media/usb2".to_owned()];
        let is_dir = |_: &str| false;
        let c = cfg(StoragePriority::PreferExternal);
        let mut t = TargetPaths::new(&c, &drives, &is_dir);
        assert_eq!(
            t.package("docs/A/b.pdf", pext(), false).0.full_path(),
            "/media/usb2/docs/A/b.pdf"
        );
        let c = cfg(StoragePriority::Off);
        let mut t = TargetPaths::new(&c, &drives, &is_dir);
        assert_eq!(
            t.package("docs/A/b.pdf", pext(), false).0.full_path(),
            "/media/fat/docs/A/b.pdf"
        );
    }

    #[test]
    fn system_paths_and_temp_backup() {
        let mut c = cfg(StoragePriority::Off);
        c.base_system_path = "/media/usb0".to_owned();
        let is_dir = |_: &str| false;
        let mut t = TargetPaths::new(&c, &[], &is_dir);
        let d =
            parse(br#"{"path": "system", "tmp": "MiSTer.new", "backup": ".MiSTer.old"}"#).unwrap();
        let (p, _) = t.package("MiSTer", d, false);
        assert_eq!(p.full_path(), "/media/usb0/MiSTer");
        assert_eq!(p.temp_path(), "/media/usb0/MiSTer.new");
        assert_eq!(p.backup_path().as_deref(), Some("/media/usb0/.MiSTer.old"));
        let (p, _) = t.package("a/b", Json::obj(), false);
        assert_eq!(p.temp_path(), "/media/fat/a/b._downloader_in_progress");
        assert_eq!(p.parent(), "a");
    }

    #[test]
    fn temp_and_backup_stay_next_to_the_entry() {
        let c = cfg(StoragePriority::Off);
        let is_dir = |_: &str| false;
        let mut t = TargetPaths::new(&c, &[], &is_dir);
        let d = parse(br#"{"tmp": "a.new", "backup": ".a.old"}"#).unwrap();
        let (p, _) = t.package("Scripts/a.sh", d, false);
        assert_eq!(p.temp_path(), "/media/fat/Scripts/a.new");
        assert_eq!(
            p.backup_path().as_deref(),
            Some("/media/fat/Scripts/.a.old")
        );
        // anything else than a file name is ignored
        let d = parse(br#"{"tmp": "linux/zImage_dtb", "backup": "../../etc/shadow"}"#).unwrap();
        let (p, _) = t.package("Scripts/a.sh", d, false);
        assert_eq!(
            p.temp_path(),
            "/media/fat/Scripts/a.sh._downloader_in_progress"
        );
        assert_eq!(p.backup_path(), None);
        for bad in ["", ".", "..", "a/b", "a\\b", "a\0b"] {
            assert!(!is_sibling_name(bad), "{bad:?}");
        }
        assert!(is_sibling_name(".MiSTer.old"));
    }
}
