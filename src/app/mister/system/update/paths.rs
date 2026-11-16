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

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::config::{Config, StoragePriority};
use super::db;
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
        match self.desc.str_of("tmp").filter(|t| self.is_aux_name(t)) {
            Some(tmp) => self.sibling(tmp),
            None => format!("{}{SUFFIX_IN_PROGRESS}", self.full_path()),
        }
    }

    /// The entry's `backup` (`.MiSTer.old`), where the replaced file is
    /// copied.
    pub fn backup_path(&self) -> Option<String> {
        let b = self.desc.str_of("backup").filter(|b| self.is_aux_name(b))?;
        Some(self.sibling(b))
    }

    /// [`is_aux_name`] under the rules of the most trusted database: the
    /// entry's own database was checked with the entry
    /// ([`db::check_file_no_url`]); this keeps a name that did not go
    /// through that check from naming another file.
    fn is_aux_name(&self, name: &str) -> bool {
        is_aux_name(
            super::config::DISTRIBUTION_MISTER_DB_ID,
            &self.rel_path,
            name,
        )
    }

    /// `name` in the entry's folder.
    ///
    /// Downloader bug fixed: `tmp` and `backup` were paths relative to the
    /// drive, unchecked, so a database could have any file truncated and
    /// deleted (`tmp`, on a hash mismatch) or replaced by the file it
    /// updates (`backup`), `linux/` and `../` included. They are now
    /// file names next to the entry, made from its own ([`is_aux_name`]), which is where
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

/// Whether `name` may be the `tmp` or `backup` of the entry `rel_path` of
/// database `db_id`:
///
/// * a bare file name ([`is_sibling_name`]);
/// * made from the entry's own file name: `<file>.<suffix>` or
///   `.<file>.<suffix>`, as Distribution's `MiSTer.new` and `.MiSTer.old`
///   are for `MiSTer`;
/// * a path where the database may install a file
///   ([`db::validate_path`]), except Distribution's `MiSTer.new` and
///   `.MiSTer.old` for its own `MiSTer` (`MiSTer.new` is refused to every
///   database as an entry, and no entry may start with `.` at the top).
///
/// Downloader bug fixed: a bare file name could still be any file next to
/// the entry, so a top-level entry of a third-party database could name
/// `MiSTer`, `menu.rbf`, `MiSTer.ini` or `downloader.ini` as its `backup`
/// (the file it updates then copied over that one) or its `tmp` (deleted
/// after a failed download). A database's `tmp` and `backup` now only
/// reach files it could install itself.
pub fn is_aux_name(db_id: &str, rel_path: &str, name: &str) -> bool {
    if !is_sibling_name(name) {
        return false;
    }
    let (dir, file) = match rel_path.rfind('/') {
        Some(i) => (&rel_path[..=i], &rel_path[i + 1..]),
        None => ("", rel_path),
    };
    let own = !file.is_empty()
        && name
            .strip_prefix('.')
            .unwrap_or(name)
            .strip_prefix(file)
            .and_then(|rest| rest.strip_prefix('.'))
            .is_some_and(|suffix| !suffix.is_empty());
    if !own {
        return false;
    }
    if db::validate_path(db_id, &format!("{dir}{name}")).is_ok() {
        return true;
    }
    db_id == super::config::DISTRIBUTION_MISTER_DB_ID
        && rel_path.eq_ignore_ascii_case("MiSTer")
        && (name.eq_ignore_ascii_case("MiSTer.new") || name.eq_ignore_ascii_case(".MiSTer.old"))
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

/// What the updater is about to do at a path ([`RealLocations::allows`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// A file or folder written, replaced or created.
    Write,
    /// A file or folder removed.
    Remove,
}

impl Op {
    fn verb(self) -> &'static str {
        match self {
            Op::Write => "writing",
            Op::Remove => "removing",
        }
    }
}

/// A folder's real location, resolved once per run.
struct Folder {
    /// `None`: a link on its path cannot be followed (dangling, loop).
    real: Option<PathBuf>,
    /// The real location is the path itself: no link on the way.
    direct: bool,
}

/// Where the updater's writes and removals really land.
///
/// Downloader bug fixed: folder links were followed wherever they led.
/// ext4 and NTFS drives and CIFS shares can hold links (exFAT and FAT
/// cannot), so a USB drive with `games/X -> /media/fat/linux` and its own
/// `.downloader_db.json` listing `games/X/zImage_dtb` had an update remove
/// (or replace) the kernel. A path whose folders go through a link is now
/// only written or removed when its real location (the links of its
/// folders resolved; the last component itself is not followed, a link
/// there is replaced: see `fetch::create_new_file`) is on a storage the
/// updater manages (the SD card, a USB drive, the CIFS share: the most
/// specific root wins), at a path a database could install there directly
/// ([`db::validate_path`], without Distribution's own exceptions:
/// `MiSTer`, `menu.rbf`... are only reached by their own path).
///
/// Free without links: one `realpath` per folder and per run, compared
/// with the path itself; the storage roots are resolved at the first use.
pub struct RealLocations {
    /// The storage roots (mapped), most specific first.
    lexical: Vec<String>,
    /// `(lexical, real)`, resolved at the first use.
    roots: Option<Vec<(String, PathBuf)>>,
    folders: HashMap<String, Folder>,
    refused: HashSet<String>,
    /// One line per refused path (also logged).
    pub warnings: Vec<String>,
}

/// Not Distribution's id: the rules every database follows.
const ANY_DB: &str = "";

/// `path` relative to `root` (`""` for the root itself), when below it.
fn below<'p>(path: &'p str, root: &str) -> Option<&'p str> {
    let rest = path.strip_prefix(root)?;
    if rest.is_empty() {
        Some(rest)
    } else {
        rest.strip_prefix('/')
    }
}

impl RealLocations {
    /// `roots`: the storages the updater manages, as the updater names
    /// them (mapped).
    pub fn new<I: IntoIterator<Item = String>>(roots: I) -> Self {
        let mut lexical: Vec<String> = Vec::new();
        for r in roots {
            let r = if r.len() > 1 {
                r.trim_end_matches('/').to_owned()
            } else {
                r
            };
            if !r.is_empty() && !lexical.contains(&r) {
                lexical.push(r);
            }
        }
        lexical.sort_by_key(|r| std::cmp::Reverse(r.len()));
        Self {
            lexical,
            roots: None,
            folders: HashMap::new(),
            refused: HashSet::new(),
            warnings: Vec::new(),
        }
    }

    /// The storages of a run: [`STORAGE_PRIORITY_SEQUENCE`] mapped, the
    /// connected drives, the base and system paths.
    pub fn for_run(config: &Config, drives: &[String], map: &dyn Fn(&str) -> String) -> Self {
        Self::new(
            STORAGE_PRIORITY_SEQUENCE
                .iter()
                .map(|r| map(r))
                .chain(drives.iter().cloned())
                .chain([config.base_path.clone(), config.base_system_path.clone()]),
        )
    }

    /// Whether `op` may be done at `path` (absolute). A refusal is logged
    /// once per path.
    pub fn allows(&mut self, path: &str, op: Op) -> bool {
        let path = if path.len() > 1 {
            path.trim_end_matches('/')
        } else {
            path
        };
        let Some(i) = path.rfind('/').filter(|&i| i > 0) else {
            return true;
        };
        let (dir, name) = (&path[..i], &path[i + 1..]);
        if self.folders.get(dir).is_some_and(|f| f.direct) {
            return true;
        }
        self.load_roots();
        let Some(real_dir) = self.real_folder(dir) else {
            return self.refuse(
                path,
                op,
                "a folder of its path is a link that cannot be followed",
            );
        };
        if self.folders.get(dir).is_some_and(|f| f.direct) {
            return true;
        }
        let real = real_dir.join(name);
        match self.storage_path(&real) {
            Some(rel) if db::validate_path(ANY_DB, rel).is_ok() => true,
            Some(_) => self.refuse(
                path,
                op,
                &format!(
                    "its real location \"{}\" is not a path a database may install",
                    real.display()
                ),
            ),
            None => self.refuse(
                path,
                op,
                &format!(
                    "its real location \"{}\" is not on a storage the updater manages",
                    real.display()
                ),
            ),
        }
    }

    fn load_roots(&mut self) {
        if self.roots.is_none() {
            self.roots = Some(
                self.lexical
                    .iter()
                    .map(|r| {
                        let real = std::fs::canonicalize(r).unwrap_or_else(|_| PathBuf::from(r));
                        (r.clone(), real)
                    })
                    .collect(),
            );
        }
    }

    /// The real location of folder `dir` (which may not exist yet),
    /// cached for the run.
    fn real_folder(&mut self, dir: &str) -> Option<PathBuf> {
        if let Some(f) = self.folders.get(dir) {
            return f.real.clone();
        }
        let real = match std::fs::canonicalize(dir) {
            Ok(p) => Some(p),
            // a link that cannot be followed, or a folder to create
            Err(_) if std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink()) => {
                None
            }
            Err(_) => match dir.rfind('/') {
                Some(0) | None => Some(PathBuf::from(dir)),
                Some(i) => self.real_folder(&dir[..i]).map(|r| r.join(&dir[i + 1..])),
            },
        };
        let direct = real.as_deref().is_some_and(|r| r == self.expected(dir));
        self.folders.insert(
            dir.to_owned(),
            Folder {
                real: real.clone(),
                direct,
            },
        );
        real
    }

    /// Where `dir` is without links: below its storage's real root.
    fn expected(&self, dir: &str) -> PathBuf {
        for (lexical, real) in self.roots.iter().flatten() {
            if let Some(rest) = below(dir, lexical) {
                return real.join(rest);
            }
        }
        PathBuf::from(dir)
    }

    /// `real` relative to the most specific storage holding it.
    fn storage_path<'r>(&self, real: &'r Path) -> Option<&'r str> {
        self.roots
            .iter()
            .flatten()
            .filter(|(_, root)| real.starts_with(root))
            .max_by_key(|(_, root)| root.components().count())
            .and_then(|(_, root)| real.strip_prefix(root).ok())
            .and_then(Path::to_str)
    }

    fn refuse(&mut self, path: &str, op: Op, why: &str) -> bool {
        if self.refused.insert(format!("{} {path}", op.verb())) {
            let line = format!("Not {} \"{path}\": {why}.", op.verb());
            log::warn!("MiSTer: {line}");
            self.warnings.push(line);
        }
        false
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
        let d = parse(br#"{"tmp": "a.sh.new", "backup": ".a.sh.old"}"#).unwrap();
        let (p, _) = t.package("Scripts/a.sh", d, false);
        assert_eq!(p.temp_path(), "/media/fat/Scripts/a.sh.new");
        assert_eq!(
            p.backup_path().as_deref(),
            Some("/media/fat/Scripts/.a.sh.old")
        );
        // a name not made from the entry's, or one no database may
        // install, is ignored (SEC-1)
        let d = parse(br#"{"tmp": "a.new", "backup": "update.sh"}"#).unwrap();
        let (p, _) = t.package("Scripts/a.sh", d, false);
        assert_eq!(
            p.temp_path(),
            "/media/fat/Scripts/a.sh._downloader_in_progress"
        );
        assert_eq!(p.backup_path(), None);
        let d = parse(br#"{"tmp": "MiSTer", "backup": "MiSTer.ini"}"#).unwrap();
        let (p, _) = t.package("MiSTer.bin", d.clone(), false);
        assert_eq!(
            p.temp_path(),
            "/media/fat/MiSTer.bin._downloader_in_progress"
        );
        assert_eq!(p.backup_path(), None);
        let (p, _) = t.package("MiSTer", d, false);
        assert_eq!(p.backup_path(), None);
        assert!(is_aux_name("x", "evil.bin", "evil.bin.old"));
        assert!(!is_aux_name("x", "evil.bin", ".evil.bin.old"));
        assert!(is_aux_name("x", "a/evil.bin", ".evil.bin.old"));
        for bad in [
            "MiSTer",
            "menu.rbf",
            "MiSTer.ini",
            "downloader.ini",
            "evil.bin",
        ] {
            assert!(!is_aux_name("x", "evil.bin", bad), "{bad}");
        }
        assert!(!is_aux_name("x", "", ".old"));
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

    /// `/media/...` in a temporary tree: the SD card with `linux/`, the
    /// CIFS share, two USB drives, and folder links on `usb0`.
    fn linked_tree() -> (tempfile::TempDir, impl Fn(&str) -> String) {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().unwrap();
        let root = t.path().to_string_lossy().into_owned();
        let map = move |p: &str| format!("{root}{p}");
        for d in [
            "/media/fat/linux",
            "/media/fat/games/B",
            "/media/fat/cifs/games",
            "/media/fat/cifs/linux",
            "/media/usb0/games/NES",
            "/media/usb1/games/A/sub",
        ] {
            std::fs::create_dir_all(map(d)).unwrap();
        }
        std::fs::write(map("/media/fat/linux/zImage_dtb"), b"kernel").unwrap();
        let games = map("/media/usb0/games");
        let link = |name: &str, to: &str| symlink(to, format!("{games}/{name}")).unwrap();
        link("A", &map("/media/usb1/games/A"));
        link("B", &map("/media/fat/games/B"));
        link("C", &map("/media/fat/linux"));
        link("D", "/etc");
        link("E", &map("/media/usb1/missing"));
        // relative targets, chained
        link("F", "G");
        link("G", "../../usb1/games/A");
        link("H", "I");
        link("I", "../../fat/linux");
        link("J", &map("/media/fat/cifs/games"));
        link("K", &map("/media/fat/cifs/linux"));
        link("L", &map("/media/fat"));
        link("M", "N");
        link("N", "M");
        // a link as the last component: replaced, never followed
        symlink(
            map("/media/fat/linux/zImage_dtb"),
            format!("{games}/NES/f.nes"),
        )
        .unwrap();
        (t, map)
    }

    fn real_locations(map: &dyn Fn(&str) -> String) -> RealLocations {
        RealLocations::new(STORAGE_PRIORITY_SEQUENCE.iter().map(|r| map(r)))
    }

    #[test]
    fn folder_links_lead_only_where_a_database_may_install() {
        let (_t, map) = linked_tree();
        let mut real = real_locations(&map);
        let usb0 = |p: &str| map(&format!("/media/usb0/games/{p}"));
        for op in [Op::Write, Op::Remove] {
            for ok in [
                // no link, existing or to create
                "NES/a.nes",
                "NES/new/deeper/a.nes",
                // another drive, the card, the share
                "A/a.nes",
                "A/sub/a.nes",
                "A/new/a.nes",
                "B/a.nes",
                "F/a.nes",
                "J/a.nes",
                "L/games/a.nes",
                // the file itself is a link
                "NES/f.nes",
            ] {
                assert!(real.allows(&usb0(ok), op), "{ok} {op:?}");
            }
            for bad in [
                // the kernel's folder, directly, chained, relative
                "C/zImage_dtb",
                "C/new/a",
                "H/zImage_dtb",
                // outside the storages
                "D/passwd",
                // dangling, looping
                "E/a.nes",
                "E/new/a.nes",
                "M/a.nes",
                // `linux/` of the share (the most specific root), not
                // `cifs/linux/` of the card
                "K/a.nes",
                // Distribution's own files only by their own path
                "L/MiSTer",
                "L/linux/zImage_dtb",
            ] {
                assert!(!real.allows(&usb0(bad), op), "{bad} {op:?}");
            }
        }
        // each refusal logged once, naming the path and where it leads
        assert_eq!(real.warnings.len(), 20, "{:?}", real.warnings);
        let kernel = real
            .warnings
            .iter()
            .find(|w| w.starts_with("Not removing") && w.contains("C/zImage_dtb"))
            .unwrap();
        assert!(kernel.contains("fat/linux/zImage_dtb"), "{kernel}");
        assert!(!real.allows(&usb0("C/zImage_dtb"), Op::Remove));
        assert_eq!(real.warnings.len(), 20);
    }

    #[test]
    fn paths_without_links_cost_one_realpath_per_folder() {
        let (_t, map) = linked_tree();
        let mut real = real_locations(&map);
        for i in 0..100 {
            let p = map(&format!("/media/usb0/games/NES/{i}.nes"));
            assert!(real.allows(&p, Op::Write));
        }
        // the roots are resolved and one folder is cached
        assert!(real.roots.is_some());
        assert_eq!(real.folders.len(), 1);
        // a folder to create resolves through its existing parent
        assert!(real.allows(&map("/media/fat/games/NES/x/a.nes"), Op::Write));
        assert_eq!(real.folders.len(), 4);
        assert!(real.warnings.is_empty());
        // nothing is resolved before a path is checked
        let fresh = real_locations(&map);
        assert!(fresh.roots.is_none());
    }
}
